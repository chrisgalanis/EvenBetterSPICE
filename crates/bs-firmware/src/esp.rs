//! The ESP32-S3 of `crates/esp32sim` (its own boot ROM, the real bootloader, the unmodified app) with the flash of the board.
//! I2S is far too fast for a live circuit, so the samples go straight between the parts, but only when the pins the firmware
//! picked are the pins the wires on the sheet go to.
use crate::screen::Sheet;
use crate::{image, unpack, Amp, I2sRoute, Mcu, Mic, PinMode, Sound};
use esp32s3::Machine;
use esp_periph::i2s::{PcmPins, PcmSource};
use esp_periph::AnalogSource;
use esp_soc::{Soc, SocBus, Stop};

/// Every instruction takes this many clock cycles. A sketch whose loop never waits keeps both cores busy, and at one cycle each
/// it ran at 0.45 of real time (examples/speed.rs, Apple silicon). At 4 it runs at 1.6. The clock, the timers and the buses keep
/// their rates, only calculations take longer than on the real chip.
const CYCLES_PER_INSN: u32 = 4;
/// Flash and PSRAM of the XIAO ESP32-S3 Plus.
pub(crate) const FLASH_BYTES: usize = 16 << 20;
const PSRAM_BYTES: usize = 8 << 20;
const CPU_HZ: u64 = esp32s3::S3::CPU_HZ;
/// Sound the microphone keeps ready: the host delivers it in lumps.
const MIC_LEAD_S: f64 = 0.06;
/// More than this waiting is delay, not a reserve: the oldest goes.
const MIC_MAX_S: f64 = 0.25;
/// GPIO matrix output signals [BCLK, WS, data] of I2S0 and I2S1 as transmitter, and the receiver's own [BCLK, WS] and data
/// input (esp32s3 gpio_sig_map.h).
const I2S_TX: [[u32; 3]; 2] = [[22, 24, 25], [28, 29, 30]];
const I2S_RX: [([u32; 2], usize); 2] = [([26, 27], 25), ([31, 32], 30)];
/// SCL and SDA of both I2C controllers.
const I2C: std::ops::RangeInclusive<u32> = 89..=92;
/// Output selector of a pin that follows the GPIO register.
const PLAIN_GPIO: u32 = 0x100;

pub(crate) struct Esp {
    m: Box<Machine>,
    flash: Vec<(usize, Vec<u8>)>,
    mic_rate: u32,
    heard: [u64; 2],
}

impl Esp {
    /// `bootloader` and `table`: see `image::pieces`.
    pub fn new(file: &[u8], bootloader: Option<Vec<u8>>, table: Option<Vec<u8>>) -> Result<Esp, String> {
        let flash = image::pieces(file, bootloader, table)?;
        Ok(Esp { m: boot(&flash)?, flash, mic_rate: 0, heard: [0; 2] })
    }

    /// The GPIO that carries output signal `sig`.
    fn pin_with(&self, sig: u32) -> Option<u8> {
        self.m.bus.periph.gpio.func_out_sel.iter().take(49).position(|&s| s & 0x1ff == sig).map(|p| p as u8)
    }

    fn port(&self, port: usize) -> &esp_periph::i2s::I2s {
        let p = &self.m.bus.periph;
        if port == 0 {
            &p.i2s0
        } else {
            &p.i2s1
        }
    }

    fn tx_route(&self, port: usize) -> Option<I2sRoute> {
        let i2s = self.port(port);
        let [bclk, ws, data] = I2S_TX[port].map(|s| self.pin_with(s));
        (i2s.tx_running() && data.is_some()).then_some(I2sRoute { port: port as u8, tx: true, bclk, ws, data, rate: i2s.sample_rate })
    }

    fn rx_route(&self, port: usize) -> Option<I2sRoute> {
        let i2s = self.port(port);
        let ([bck, ws], input) = I2S_RX[port];
        let sel = self.m.bus.periph.gpio.func_in_sel[input];
        // bit 7: the signal comes from a pin; 0x30 and up are the constant levels
        let data = (sel & 0x80 != 0 && sel & 0x7f < 49 && i2s.rx_running()).then_some((sel & 0x7f) as u8)?;
        // a receiver that shares the transmitter's clock has no clock pins of its own
        let [bck, ws] = if i2s.rx_slave() { [I2S_TX[port][0], I2S_TX[port][1]] } else { [bck, ws] };
        Some(I2sRoute { port: port as u8, tx: false, bclk: self.pin_with(bck), ws: self.pin_with(ws), data: Some(data), rate: i2s.rx_rate().unwrap_or(0) })
    }

}

impl Mcu for Esp {
    fn restart(&mut self) -> Result<(), String> {
        let kept = std::mem::take(&mut self.m.bus.flash);
        self.m = boot(&[])?;
        self.m.bus.set_flash_size(FLASH_BYTES);
        self.m.write_flash(0, &kept)?;
        (self.mic_rate, self.heard) = (0, [0; 2]);
        Ok(())
    }
    fn reflash(&mut self) -> Result<(), String> {
        self.m = boot(&self.flash)?;
        (self.mic_rate, self.heard) = (0, [0; 2]);
        Ok(())
    }
    fn plug_in(&mut self, sheet: &Sheet) {
        self.m.bus.clear_i2c_devices();
        self.m.bus.board = sheet.board();
        self.m.bus.attach_board_devices();
    }
    fn brown_out(&self) -> (f64, f64) {
        (2.5, 2.8)
    }
    fn thresholds(&self, _vdd: f64) -> (f64, f64) {
        // 0.25 / 0.75 of a 3.3 V supply (esp32-s3 datasheet, VIL and VIH)
        (0.825, 2.475)
    }
    fn analog(&mut self, pin: u8, volts: f64, _vdd: f64) {
        self.m.bus.analog_set(pin, AnalogSource::Const(volts as f32));
    }
    fn input(&mut self, pin: u8, level: Option<bool>) {
        match level {
            Some(l) => self.m.bus.gpio_set_input(pin, l),
            None => self.m.bus.gpio_release_input(pin),
        }
    }
    fn type_text(&mut self, uart0: bool, text: &str) {
        if uart0 {
            self.m.bus.uart_input(0, text.as_bytes());
        } else {
            self.m.bus.serial_input(text.as_bytes());
        }
    }
    fn run(&mut self, seconds: f64) -> Result<u32, String> {
        let mut resets = 0;
        self.m.max_cycles = self.m.bus.cycles() + (seconds * CPU_HZ as f64) as u64;
        loop {
            match self.m.run(u64::MAX) {
                Stop::SwReset => {
                    self.m.reboot();
                    resets += 1;
                }
                Stop::Halted | Stop::MaxInsns => return Ok(resets),
                Stop::Unimplemented(pc, op) => return Err(format!("The firmware used an instruction the emulator does not have ({op:#x} at {pc:#x}).")),
                other => return Err(format!("The emulator stopped: {other:?}")),
            }
        }
    }
    fn text(&mut self) -> [Vec<u8>; 2] {
        let console = &mut self.m.console;
        console.all.clear();
        [std::mem::take(&mut console.usb), std::mem::take(&mut console.uart0)]
    }
    fn seconds(&self) -> f64 {
        self.m.seconds()
    }
    fn mode(&self, pin: u8) -> PinMode {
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

    fn hear(&mut self, mic: &Mic, rate: u32, samples: &[i16]) -> Result<(), String> {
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
    fn new_mic(&mut self) {
        self.mic_rate = 0;
    }
    fn i2s(&self) -> Vec<I2sRoute> {
        (0..2).flat_map(|p| [self.tx_route(p), self.rx_route(p)]).flatten().collect()
    }
    /// The new samples of the port whose pins go to the amplifier, silence while its enable pin is low.
    fn sound(&mut self, amp: Option<&Amp>) -> Option<Sound> {
        let mut out = None;
        for port in 0..2 {
            let i2s = self.port(port);
            let (total, have) = (i2s.frames_out, i2s.pcm.len());
            let new = (total.saturating_sub(self.heard[port]) as usize).min(have);
            self.heard[port] = total;
            if new == 0 {
                continue;
            }
            let Some(amp) = amp else { continue };
            let Some(r) = self.tx_route(port) else { continue };
            if (r.bclk, r.ws, r.data) != (Some(amp.bclk), Some(amp.ws), Some(amp.data)) {
                continue;
            }
            let on = amp.enable.is_none_or(|p| matches!(self.mode(p), PinMode::Out { high: true }));
            out = Some(Sound { rate: r.rate, samples: if on { self.port(port).pcm[have - new..].to_vec() } else { vec![0; new] } });
        }
        out
    }
    /// SDA and SCL of each I2C controller the firmware set up.
    fn i2c(&self) -> Vec<(u8, u8)> {
        [(90, 89), (92, 91)].iter().filter_map(|&(sda, scl)| Some((self.pin_with(sda)?, self.pin_with(scl)?))).collect()
    }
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
