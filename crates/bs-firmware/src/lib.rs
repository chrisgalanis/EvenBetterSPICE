#![forbid(unsafe_code)]
//! Runs compiled firmware on an emulated microcontroller that is wired to the circuit on the sheet.
//!
//! `Chip` gives the microcontroller the levels of its pins, displays, a microphone and an amplifier, and takes back the pin
//! modes, the serial output, the pictures and the sound. Slow signals (a button, an enable line, a PWM) go through the circuit
//! simulation, the bytes of fast buses straight between the parts. The chips themselves: `esp.rs`, `avr.rs`, `stm32.rs`.
mod avr;
mod esp;
mod hex;
mod image;
mod lines;
mod screen;
mod stm32;
mod thumb;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;

use screen::Sheet;
pub use screen::{Kind, LostSpi, Picture, Screen, Spi, Touch};

/// The emulator runs in pieces this long, so an enable pin gates the sound to the millisecond.
const SLICE_S: f64 = 1e-3;
/// Sound and text kept for a host that does not fetch them.
const KEEP_AUDIO_S: usize = 1;
const KEEP_TEXT: usize = 64 << 10;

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

/// The microcontrollers there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    #[default]
    Esp32s3,
    Atmega328p,
    Attiny85,
    Stm32f103,
}

/// One emulated microcontroller. Pins go by the numbers of `Wiring`.
pub(crate) trait Mcu {
    /// Power off and on again. What the firmware wrote to flash or EEPROM is kept.
    fn restart(&mut self) -> Result<(), String>;
    /// As `restart`, with the memory as it was first written.
    fn reflash(&mut self) -> Result<(), String>;
    fn plug_in(&mut self, sheet: &Sheet);
    /// Supply voltage below which the chip stands still, and above which it starts again.
    fn brown_out(&self) -> (f64, f64);
    /// Voltages up to which a pin is low, and from which it is high.
    fn thresholds(&self, vdd: f64) -> (f64, f64);
    /// The pin that holds the chip in reset while it is low.
    fn reset_pin(&self) -> Option<u8> {
        None
    }
    fn analog(&mut self, pin: u8, volts: f64, vdd: f64);
    /// Level the circuit puts on a pin, `None` when only the chip's own pulls are on it.
    fn input(&mut self, pin: u8, level: Option<bool>);
    fn mode(&self, pin: u8) -> PinMode;
    /// Runs and says how often the firmware restarted the chip, or why it cannot go on.
    fn run(&mut self, seconds: f64) -> Result<u32, String>;
    fn seconds(&self) -> f64;
    fn type_text(&mut self, uart0: bool, text: &str);
    /// New output: USB, UART
    fn text(&mut self) -> [Vec<u8>; 2];
    fn i2c(&self) -> Vec<(u8, u8)>;
    fn hear(&mut self, _mic: &Mic, _rate: u32, _samples: &[i16]) -> Result<(), String> {
        Ok(())
    }
    fn new_mic(&mut self) {}
    fn i2s(&self) -> Vec<I2sRoute> {
        Vec::new()
    }
    fn sound(&mut self, _amp: Option<&Amp>) -> Option<Sound> {
        None
    }
}

pub struct Chip {
    mcu: Box<dyn Mcu>,
    wiring: Wiring,
    pins: BTreeMap<u8, PinMode>,
    /// `seq` at which each pin last changed its mode
    changed: BTreeMap<u8, u64>,
    levels: BTreeMap<u8, bool>,
    seq: u64,
    sound: Sound,
    text: [Vec<u8>; 2],
    resets: u32,
    fault: Option<String>,
    vdd: f64,
    powered: bool,
    /// the reset pin is low
    held: bool,
    sheet: Sheet,
}

impl Chip {
    /// An ESP32-S3 with `file` in its flash, powered up. `bootloader` and `table`: see `image::pieces`.
    pub fn new(file: &[u8], bootloader: Option<Vec<u8>>, table: Option<Vec<u8>>) -> Result<Chip, String> {
        Ok(Chip::with(Box::new(esp::Esp::new(file, bootloader, table)?)))
    }

    /// A chip that needs nothing but the file, an Intel HEX or a .bin. `hz`: the clock its fuses select, for the AVRs.
    pub fn load(model: Model, file: &[u8], hz: Option<f64>) -> Result<Chip, String> {
        Ok(Chip::with(match model {
            Model::Esp32s3 => return Chip::new(file, None, None),
            Model::Atmega328p | Model::Attiny85 => Box::new(avr::Avr::new(model == Model::Attiny85, file, hz)?),
            Model::Stm32f103 => Box::new(stm32::Stm32::new(file)?),
        }))
    }

    fn with(mcu: Box<dyn Mcu>) -> Chip {
        Chip {
            mcu,
            wiring: Wiring::default(),
            pins: BTreeMap::new(),
            changed: BTreeMap::new(),
            levels: BTreeMap::new(),
            seq: 0,
            sound: Sound::default(),
            text: Default::default(),
            resets: 0,
            fault: None,
            vdd: 3.3,
            powered: true,
            held: false,
            sheet: Sheet::default(),
        }
    }

    /// Power off and on again: RAM and peripherals start fresh, what the firmware wrote to flash is kept.
    pub fn restart(&mut self) -> Result<(), String> {
        self.mcu.restart()?;
        self.fresh();
        Ok(())
    }

    /// As `restart`, with the flash as it was first written.
    pub fn reflash(&mut self) -> Result<(), String> {
        self.mcu.reflash()?;
        self.fresh();
        Ok(())
    }

    /// Puts the displays of the wiring on the chip's pins, blank as after power-up.
    fn plug_in(&mut self) {
        self.sheet = Sheet::new(&self.wiring.screens);
        self.mcu.plug_in(&self.sheet);
    }

    fn fresh(&mut self) {
        self.plug_in();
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
        let (off, on) = self.mcu.brown_out();
        self.vdd = volts;
        if self.powered && volts < off {
            self.powered = false;
        } else if !self.powered && volts > on {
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
            self.mcu.new_mic();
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
        // before the chip ran, nobody knows what its pins do (a reset pin without its pull-up floats low)
        let Some(mode) = self.pins.get(&pin) else { return };
        let driven = matches!(mode, PinMode::Out { .. } | PinMode::Pwm { .. } | PinMode::Bus);
        // a display's own output and an I2C bus are faster than the circuit
        let driven = driven || self.sheet.outputs().iter().any(|&(p, _)| p == pin) || self.sheet.on_i2c(pin);
        if driven || self.changed.get(&pin).is_some_and(|&at| at > seen) || !volts.is_finite() {
            return;
        }
        self.mcu.analog(pin, volts, self.vdd);
        // between the two thresholds the last level stays
        let (low, high) = self.mcu.thresholds(self.vdd);
        let was = self.levels.get(&pin).copied();
        let level = if volts > high {
            true
        } else if volts < low {
            false
        } else {
            was.unwrap_or(volts > (low + high) / 2.0)
        };
        if was != Some(level) {
            self.levels.insert(pin, level);
            self.mcu.input(pin, Some(level));
            if self.mcu.reset_pin() == Some(pin) && self.held == level {
                self.held = !level;
                if self.held {
                    // all pins are inputs now, and the program starts over when the pin comes up
                    if let Err(e) = self.restart() {
                        self.fault = Some(e);
                    }
                    self.read_pins();
                    self.levels.insert(pin, level);
                }
            }
        }
    }

    /// Sound the microphone hears: mono samples at `rate`.
    pub fn hear(&mut self, rate: u32, samples: &[i16]) -> Result<(), String> {
        match &self.wiring.mic {
            Some(mic) => self.mcu.hear(mic, rate, samples),
            None => Ok(()),
        }
    }

    /// Text typed into the serial monitor.
    pub fn type_text(&mut self, uart0: bool, text: &str) {
        self.mcu.type_text(uart0, text);
    }

    /// Run for `seconds` of the chip's time.
    pub fn run(&mut self, seconds: f64) {
        let mut left = seconds;
        while left > 1e-9 && self.powered && !self.held && self.fault.is_none() {
            let dt = left.min(SLICE_S);
            left -= dt;
            for (pin, level) in self.sheet.outputs() {
                self.mcu.input(pin, Some(level));
            }
            match self.mcu.run(dt) {
                Ok(n) => self.resets += n,
                Err(e) => self.fault = Some(e),
            }
            self.read_pins();
            if let Some(s) = self.mcu.sound(self.wiring.amp.as_ref()) {
                self.keep_sound(s);
            }
        }
        for (kept, mut new) in self.text.iter_mut().zip(self.mcu.text()) {
            kept.append(&mut new);
            let over = kept.len().saturating_sub(KEEP_TEXT);
            kept.drain(..over);
        }
    }

    fn read_pins(&mut self) {
        for i in 0..self.wiring.pins.len() {
            let pin = self.wiring.pins[i];
            let mut mode = self.mcu.mode(pin);
            // software that clocks a bus by hand: the circuit sees the line at rest, as with the chip's own controllers
            if self.sheet.on_i2c(pin) && !matches!(mode, PinMode::Bus) {
                mode = PinMode::OpenDrain { high: true };
            } else if self.sheet.on_spi(pin) && matches!(mode, PinMode::Out { .. }) {
                mode = PinMode::Bus;
            }
            if self.pins.get(&pin) == Some(&mode) {
                continue;
            }
            // a level change of an output is not a new mode, the levels of the other pins stay valid
            self.pins.insert(pin, mode);
            self.seq += 1;
            self.changed.insert(pin, self.seq);
            if self.levels.remove(&pin).is_some() {
                self.mcu.input(pin, None);
            }
        }
    }

    fn keep_sound(&mut self, new: Sound) {
        if self.sound.rate != new.rate {
            self.sound = Sound { rate: new.rate, samples: Vec::new() };
        }
        self.sound.samples.extend(new.samples);
        let over = self.sound.samples.len().saturating_sub(new.rate as usize * KEEP_AUDIO_S);
        self.sound.samples.drain(..over);
    }

    /// The pictures that changed since the last call, by display.
    pub fn pictures(&self) -> Vec<(String, Picture)> {
        self.sheet.pictures()
    }

    /// A finger on display `id` at a point of its picture, `None` when it is lifted.
    pub fn touch(&self, id: &str, at: Option<(u16, u16)>) {
        self.sheet.touch(id, at);
    }

    pub fn take(&mut self) -> Report {
        let [usb, uart0] = std::mem::take(&mut self.text).map(whole_utf8);
        self.text = [usb.1, uart0.1];
        Report {
            time: self.mcu.seconds(),
            seq: self.seq,
            pins: self.pins.clone(),
            usb: usb.0,
            uart0: uart0.0,
            i2s: self.mcu.i2s(),
            i2c: self.mcu.i2c(),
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
