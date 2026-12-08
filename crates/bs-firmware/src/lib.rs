#![forbid(unsafe_code)]
//! Runs compiled firmware on an emulated microcontroller that is wired to the circuit on the sheet.
//!
//! The chip is the ESP32-S3 of `crates/esp32sim` (its own boot ROM, the real bootloader, the unmodified app). This crate
//! gives it the flash of the board, the levels of the pins, a microphone and an amplifier, and takes back the pin modes,
//! the serial output and the sound. Slow signals (a button, an enable line, a PWM) go through the circuit simulation.
//! I2S does not: its clock is far too fast for a live circuit, so the samples go straight between the parts, but only when
//! the pins the firmware picked are the pins the wires on the sheet go to.
mod image;
mod screen;

use esp32s3::Machine;
use esp_periph::i2s::{PcmPins, PcmSource};
use esp_periph::AnalogSource;
use esp_soc::{Soc, SocBus, Stop};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;

pub use screen::{Kind, LostSpi, Picture, Screen, Spi, Touch};
use screen::Sheet;

/// Every instruction takes this many clock cycles. A sketch whose loop never waits keeps both cores busy, and at one cycle each
/// it ran at 0.45 of real time (examples/speed.rs, Apple silicon). At 4 it runs at 1.6. The clock, the timers and the buses keep
/// their rates, only calculations take longer than on the real chip.
const CYCLES_PER_INSN: u32 = 4;
/// Flash and PSRAM of the XIAO ESP32-S3 Plus.
const FLASH_BYTES: usize = 16 << 20;
const PSRAM_BYTES: usize = 8 << 20;
const CPU_HZ: u64 = esp32s3::S3::CPU_HZ;
/// The emulator runs in pieces this long, so an enable pin gates the sound to the millisecond.
const SLICE_S: f64 = 1e-3;
/// Sound the microphone keeps ready: the host delivers it in lumps.
const MIC_LEAD_S: f64 = 0.06;
/// More than this waiting is delay, not a reserve: the oldest goes.
const MIC_MAX_S: f64 = 0.25;
/// Sound and text kept for a host that does not fetch them.
const KEEP_AUDIO_S: usize = 1;
const KEEP_TEXT: usize = 64 << 10;
/// GPIO matrix output signals [BCLK, WS, data] of I2S0 and I2S1 as transmitter, and the receiver's own [BCLK, WS] and data
/// input (esp32s3 gpio_sig_map.h).
const I2S_TX: [[u32; 3]; 2] = [[22, 24, 25], [28, 29, 30]];
const I2S_RX: [([u32; 2], usize); 2] = [([26, 27], 25), ([31, 32], 30)];
/// SCL and SDA of both I2C controllers.
const I2C: std::ops::RangeInclusive<u32> = 89..=92;
/// Output selector of a pin that follows the GPIO register.
const PLAIN_GPIO: u32 = 0x100;

pub(crate) fn unpack(gz: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    flate2::read::GzDecoder::new(gz).read_to_end(&mut v).expect("built-in file");
    v
}

/// An I2S microphone: the GPIOs its wires go to.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Mic {
    pub bclk: u8,
    pub ws: u8,
    pub data: u8,
    /// its L/R pin is high: it talks in the right slot
    pub right: bool,
}

/// An I2S amplifier: the GPIOs its wires go to.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Amp {
    pub bclk: u8,
    pub ws: u8,
    pub data: u8,
    /// the GPIO on its shutdown pin, `None` when something else holds it
    pub enable: Option<u8>,
}

/// What is connected to the chip.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Wiring {
    /// GPIOs that have a pad on the board
    pub pins: Vec<u8>,
    pub mic: Option<Mic>,
    pub amp: Option<Amp>,
    pub screens: Vec<Screen>,
}

/// What the firmware does with a pin.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "mode")]
pub enum PinMode {
    In { pull: i8 },
    Out { high: bool },
    OpenDrain { high: bool },
    Pwm { hz: f64, duty: f64 },
    /// a peripheral such as I2S drives it
    Bus,
}

/// One I2S direction as the firmware set it up.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct I2sRoute {
    pub port: u8,
    /// sends to an amplifier (true) or receives from a microphone
    pub tx: bool,
    pub bclk: Option<u8>,
    pub ws: Option<u8>,
    pub data: Option<u8>,
    pub rate: u32,
}

/// Sound for the host's speaker.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    pub rate: u32,
    pub samples: Vec<i16>,
}

/// What happened since the last `take`.
#[derive(Debug, Default)]
pub struct Report {
    /// emulated seconds since power-up
    pub time: f64,
    /// counts up each time a pin's mode changes (see `set_input`)
    pub seq: u64,
    pub pins: BTreeMap<u8, PinMode>,
    pub usb: String,
    pub uart0: String,
    pub i2s: Vec<I2sRoute>,
    /// (SDA, SCL) of the I2C controllers in use
    pub i2c: Vec<(u8, u8)>,
    /// SPI traffic since the last report that reached no display
    pub lost_spi: Option<LostSpi>,
    pub sound: Sound,
    pub resets: u32,
    /// why the chip stopped for good
    pub fault: Option<String>,
}

pub struct Chip {
    m: Box<Machine>,
    flash: Vec<(usize, Vec<u8>)>,
    wiring: Wiring,
    mic_rate: u32,
    pins: BTreeMap<u8, PinMode>,
    /// `seq` at which each pin last changed its mode
    changed: BTreeMap<u8, u64>,
    levels: BTreeMap<u8, bool>,
    seq: u64,
    heard: [u64; 2],
    sound: Sound,
    text: [Vec<u8>; 2],
    resets: u32,
    fault: Option<String>,
    powered: bool,
    sheet: Sheet,
}

impl Chip {
    /// A chip with `file` in its flash, powered up. `bootloader` and `table`: see `image::pieces`.
    pub fn new(file: &[u8], bootloader: Option<Vec<u8>>, table: Option<Vec<u8>>) -> Result<Chip, String> {
        let flash = image::pieces(file, bootloader, table)?;
        Ok(Chip {
            m: boot(&flash)?,
            flash,
            wiring: Wiring::default(),
            mic_rate: 0,
            pins: BTreeMap::new(),
            changed: BTreeMap::new(),
            levels: BTreeMap::new(),
            seq: 0,
            heard: [0; 2],
            sound: Sound::default(),
            text: Default::default(),
            resets: 0,
            fault: None,
            powered: true,
            sheet: Sheet::default(),
        })
    }

    /// Power off and on again: RAM and peripherals start fresh, what the firmware wrote to flash is kept.
    pub fn restart(&mut self) -> Result<(), String> {
        let kept = std::mem::take(&mut self.m.bus.flash);
        self.m = boot(&[])?;
        self.m.bus.set_flash_size(FLASH_BYTES);
        self.m.write_flash(0, &kept)?;
        self.fresh();
        Ok(())
    }

    /// As `restart`, with the flash as it was first written.
    pub fn reflash(&mut self) -> Result<(), String> {
        self.m = boot(&self.flash)?;
        self.fresh();
        Ok(())
    }

    /// Puts the displays of the wiring on the chip's pins, blank as after power-up.
    fn plug_in(&mut self) {
        self.sheet = Sheet::new(&self.wiring.screens);
        self.m.bus.clear_i2c_devices();
        self.m.bus.board = self.sheet.board();
        self.m.bus.attach_board_devices();
    }

    fn fresh(&mut self) {
        self.plug_in();
        self.mic_rate = 0;
        self.heard = [0; 2];
        self.levels.clear();
        self.fault = None;
        self.seq += 1;
        for (pin, mode) in self.pins.iter_mut() {
            *mode = PinMode::In { pull: 0 };
            self.changed.insert(*pin, self.seq);
        }
    }

    /// Supply voltage of the chip. Below the brown-out level it stands still and starts again when the supply is back.
    pub fn set_supply(&mut self, volts: f64) -> Result<(), String> {
        if self.powered && volts < 2.5 {
            self.powered = false;
        } else if !self.powered && volts > 2.8 {
            self.powered = true;
            self.restart()?;
        }
        Ok(())
    }

    pub fn powered(&self) -> bool {
        self.powered
    }

    pub fn set_wiring(&mut self, w: Wiring) {
        if w == self.wiring {
            return;
        }
        if w.mic != self.wiring.mic {
            self.mic_rate = 0;
        }
        let screens = w.screens != self.wiring.screens;
        self.wiring = w;
        if screens {
            self.plug_in();
        }
    }

    /// Voltage on a pin, measured in the circuit when the circuit had the pin modes of report `seen`. A level from before
    /// the firmware changed the pin (a button read right after its pull-up was turned on) is ignored: until the circuit has
    /// caught up, the chip's own pulls decide.
    pub fn set_input(&mut self, pin: u8, volts: f64, seen: u64) {
        let driven = matches!(self.pins.get(&pin), Some(PinMode::Out { .. } | PinMode::Pwm { .. } | PinMode::Bus));
        // a display's own output is faster than the circuit
        let driven = driven || self.sheet.outputs().iter().any(|&(p, _)| p == pin);
        if driven || self.changed.get(&pin).is_some_and(|&at| at > seen) || !volts.is_finite() {
            return;
        }
        self.m.bus.analog_set(pin, AnalogSource::Const(volts as f32));
        // 0.25 / 0.75 of a 3.3 V supply (esp32-s3 datasheet, VIL and VIH); in between the last level stays
        let was = self.levels.get(&pin).copied();
        let level = if volts > 2.475 {
            true
        } else if volts < 0.825 {
            false
        } else {
            was.unwrap_or(volts > 1.65)
        };
        if was != Some(level) {
            self.levels.insert(pin, level);
            self.m.bus.gpio_set_input(pin, level);
        }
    }

    /// Sound the microphone hears: mono samples at `rate`.
    pub fn hear(&mut self, rate: u32, samples: &[i16]) -> Result<(), String> {
        let Some(mic) = self.wiring.mic.clone() else { return Ok(()) };
        let bank = self.m.bus.attach_pcm_sources().ok_or("no I2S")?;
        if self.mic_rate != rate || bank.inputs.is_empty() {
            let pins = PcmPins::I2s { bclk: mic.bclk, ws: mic.ws, data: mic.data };
            bank.inputs = vec![Some(PcmSource::new(rate, pins)?)];
            self.mic_rate = rate;
        }
        let Some(source) = bank.inputs[0].as_mut() else { return Ok(()) };
        let waiting = source.queued_frames() as f64 / f64::from(rate);
        if waiting > MIC_MAX_S {
            source.clear();
        }
        if waiting == 0.0 || waiting > MIC_MAX_S {
            source.push(&vec![[0; 2]; (MIC_LEAD_S * f64::from(rate)) as usize]);
        }
        let frames: Vec<[i16; 2]> = samples.iter().map(|&s| if mic.right { [0, s] } else { [s, 0] }).collect();
        source.push(&frames);
        Ok(())
    }

    /// Text typed into the serial monitor.
    pub fn type_text(&mut self, uart0: bool, text: &str) {
        if uart0 {
            self.m.bus.uart_input(0, text.as_bytes());
        } else {
            self.m.bus.serial_input(text.as_bytes());
        }
    }

    /// Run for `seconds` of the chip's time.
    pub fn run(&mut self, seconds: f64) {
        let mut left = seconds;
        while left > 1e-9 && self.powered && self.fault.is_none() {
            let dt = left.min(SLICE_S);
            left -= dt;
            for (pin, level) in self.sheet.outputs() {
                self.m.bus.gpio_set_input(pin, level);
            }
            self.m.max_cycles = self.m.bus.cycles() + (dt * CPU_HZ as f64) as u64;
            loop {
                match self.m.run(u64::MAX) {
                    Stop::SwReset => {
                        self.m.reboot();
                        self.resets += 1;
                    }
                    Stop::Halted | Stop::MaxInsns => break,
                    Stop::Unimplemented(pc, op) => {
                        self.fault = Some(format!("The firmware used an instruction the emulator does not have ({op:#x} at {pc:#x})."));
                        break;
                    }
                    other => {
                        self.fault = Some(format!("The emulator stopped: {other:?}"));
                        break;
                    }
                }
            }
            self.read_pins();
            self.take_sound();
        }
        let console = &mut self.m.console;
        console.all.clear();
        for (kept, new) in self.text.iter_mut().zip([&mut console.usb, &mut console.uart0]) {
            kept.append(new);
            let over = kept.len().saturating_sub(KEEP_TEXT);
            kept.drain(..over);
        }
    }

    fn read_pins(&mut self) {
        for i in 0..self.wiring.pins.len() {
            let pin = self.wiring.pins[i];
            let mode = self.mode_of(pin);
            if self.pins.get(&pin) == Some(&mode) {
                continue;
            }
            // a level change of an output is not a new mode, the levels of the other pins stay valid
            self.pins.insert(pin, mode);
            self.seq += 1;
            self.changed.insert(pin, self.seq);
            if self.levels.remove(&pin).is_some() {
                self.m.bus.gpio_release_input(pin);
            }
        }
    }

    fn mode_of(&self, pin: u8) -> PinMode {
        let bus = &self.m.bus;
        let Some(s) = bus.gpio_state(pin) else { return PinMode::In { pull: 0 } };
        if let Some((hz, duty)) = bus.pwm_output(pin) {
            return PinMode::Pwm { hz, duty: f64::from(duty) / 65535.0 };
        }
        let sel = bus.periph.gpio.func_out_sel[pin as usize] & 0x1ff;
        if I2C.contains(&sel) {
            // the lines rest high between two messages
            return PinMode::OpenDrain { high: true };
        }
        if sel != PLAIN_GPIO {
            return PinMode::Bus;
        }
        if s.output_enable {
            // GPIO_PINn_PAD_DRIVER
            return if bus.periph.gpio.pin[pin as usize] & 4 != 0 { PinMode::OpenDrain { high: s.output } } else { PinMode::Out { high: s.output } };
        }
        PinMode::In { pull: i8::from(s.pull_up) - i8::from(s.pull_down) }
    }

    /// The GPIO that carries output signal `sig`.
    fn pin_with(&self, sig: u32) -> Option<u8> {
        self.m.bus.periph.gpio.func_out_sel.iter().take(49).position(|&s| s & 0x1ff == sig).map(|p| p as u8)
    }

    fn i2s(&self, port: usize) -> &esp_periph::i2s::I2s {
        let p = &self.m.bus.periph;
        if port == 0 {
            &p.i2s0
        } else {
            &p.i2s1
        }
    }

    fn tx_route(&self, port: usize) -> Option<I2sRoute> {
        let i2s = self.i2s(port);
        let [bclk, ws, data] = I2S_TX[port].map(|s| self.pin_with(s));
        (i2s.tx_running() && data.is_some()).then_some(I2sRoute { port: port as u8, tx: true, bclk, ws, data, rate: i2s.sample_rate })
    }

    fn rx_route(&self, port: usize) -> Option<I2sRoute> {
        let i2s = self.i2s(port);
        let ([bck, ws], input) = I2S_RX[port];
        let sel = self.m.bus.periph.gpio.func_in_sel[input];
        // bit 7: the signal comes from a pin; 0x30 and up are the constant levels
        let data = (sel & 0x80 != 0 && sel & 0x7f < 49 && i2s.rx_running()).then_some((sel & 0x7f) as u8)?;
        // a receiver that shares the transmitter's clock has no clock pins of its own
        let [bck, ws] = if i2s.rx_slave() { [I2S_TX[port][0], I2S_TX[port][1]] } else { [bck, ws] };
        Some(I2sRoute { port: port as u8, tx: false, bclk: self.pin_with(bck), ws: self.pin_with(ws), data: Some(data), rate: i2s.rx_rate().unwrap_or(0) })
    }

    /// The new samples of the port whose pins go to the amplifier, silence while its enable pin is low.
    fn take_sound(&mut self) {
        for port in 0..2 {
            let i2s = self.i2s(port);
            let (total, have) = (i2s.frames_out, i2s.pcm.len());
            let new = (total.saturating_sub(self.heard[port]) as usize).min(have);
            self.heard[port] = total;
            if new == 0 {
                continue;
            }
            let Some(amp) = &self.wiring.amp else { continue };
            let Some(r) = self.tx_route(port) else { continue };
            if (r.bclk, r.ws, r.data) != (Some(amp.bclk), Some(amp.ws), Some(amp.data)) {
                continue;
            }
            let on = amp.enable.is_none_or(|p| matches!(self.mode_of(p), PinMode::Out { high: true }));
            let fresh: Vec<i16> = if on { self.i2s(port).pcm[have - new..].to_vec() } else { vec![0; new] };
            if self.sound.rate != r.rate {
                self.sound = Sound { rate: r.rate, samples: Vec::new() };
            }
            self.sound.samples.extend(fresh);
            let over = self.sound.samples.len().saturating_sub(r.rate as usize * KEEP_AUDIO_S);
            self.sound.samples.drain(..over);
        }
    }

    /// The pictures that changed since the last call, by display.
    pub fn pictures(&self) -> Vec<(String, Picture)> {
        self.sheet.pictures()
    }

    /// A finger on display `id` at a point of its picture, `None` when it is lifted.
    pub fn touch(&self, id: &str, at: Option<(u16, u16)>) {
        self.sheet.touch(id, at);
    }

    /// SDA and SCL of each I2C controller the firmware set up.
    fn i2c_routes(&self) -> Vec<(u8, u8)> {
        [(90, 89), (92, 91)].iter().filter_map(|&(sda, scl)| Some((self.pin_with(sda)?, self.pin_with(scl)?))).collect()
    }

    pub fn take(&mut self) -> Report {
        let [usb, uart0] = std::mem::take(&mut self.text).map(whole_utf8);
        self.text = [usb.1, uart0.1];
        Report {
            time: self.m.seconds(),
            seq: self.seq,
            pins: self.pins.clone(),
            usb: usb.0,
            uart0: uart0.0,
            i2s: (0..2).flat_map(|p| [self.tx_route(p), self.rx_route(p)]).flatten().collect(),
            i2c: self.i2c_routes(),
            lost_spi: self.sheet.lost(),
            sound: Sound { rate: self.sound.rate, samples: std::mem::take(&mut self.sound.samples) },
            resets: self.resets,
            fault: self.fault.clone(),
        }
    }
}

/// The text in `b`, and the bytes of a character that has not arrived whole.
fn whole_utf8(b: Vec<u8>) -> (String, Vec<u8>) {
    let cut = match std::str::from_utf8(&b) {
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        _ => b.len(),
    };
    (String::from_utf8_lossy(&b[..cut]).into_owned(), b[cut..].to_vec())
}

fn boot(flash: &[(usize, Vec<u8>)]) -> Result<Box<Machine>, String> {
    // a locally administered address, the same for every run
    let mut m = Box::new(esp32s3::machine([0x02, 0x42, 0x53, 0x50, 0x43, 0x45]));
    m.bus.set_flash_size(FLASH_BYTES);
    m.bus.set_psram_size(PSRAM_BYTES)?;
    m.console.capture = true;
    m.load_rom(&unpack(include_bytes!("../rom/esp32s3_rev0_rom.elf.gz")))?;
    for (at, data) in flash {
        m.write_flash(*at, data)?;
    }
    // a JIT would need macOS's allow-jit entitlement, and the interpreter is fast enough with CYCLES_PER_INSN
    for core in &mut m.cores {
        emu_core::Core::set_jit(core, false);
    }
    m.set_approximate_jit_timing(CYCLES_PER_INSN, 64)?;
    m.boot_rom();
    Ok(m)
}
