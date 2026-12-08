//! The pins of a small microcontroller: what is on each line, and the displays that listen to them. The chip's own SPI and I2C
//! controllers hand over whole bytes. A bus that software clocks by hand is read bit by bit.
use crate::screen::{Kind, Sheet};
use std::collections::BTreeMap;
use esp_periph::i2c::I2cDevice;
use esp_soc::board::{BoardModel, SpiPins};

struct Wire {
    sda: u8,
    scl: u8,
    addr: u8,
    dev: Box<dyn I2cDevice>,
    /// bits of the byte on the line, and how many came
    shift: u8,
    bits: u8,
    /// what the byte is
    phase: Phase,
    /// the display holds SDA low
    low: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Address,
    Write,
    Read,
}

/// SPI clocked by hand: the last bits on `mosi`.
struct HandSpi {
    clk: u8,
    mosi: u8,
    cs: Option<u8>,
    shift: u8,
    bits: u8,
}

/// The rhythm of an output that the program itself switches (a tone, a servo, a lamp dimmed by hand), in clock cycles.
#[derive(Clone, Copy, Default)]
struct Beat {
    rise: u64,
    fall: u64,
    period: u64,
    /// periods in a row of about this length
    same: u8,
    /// period and duty as reported: they stay until they are off by 2 %
    told: (f64, f64),
}

/// The longest period that counts as a rhythm: a servo's is 20 ms. Slower outputs are followed edge by edge.
pub(crate) const RHYTHM_S: f64 = 0.025;
/// So many equal periods make a rhythm.
const STEADY: u8 = 3;

#[derive(Default)]
pub(crate) struct Lines {
    /// clock cycle of the next change, and the longest period that counts as a rhythm
    pub now: u64,
    pub slowest: u64,
    beats: BTreeMap<u8, Beat>,
    /// pins the chip drives, the levels it drives, and the pins with a pull-up
    pub enabled: u64,
    pub output: u64,
    pub pulled: u64,
    /// pins the circuit (or a display) sets, and to what
    given: u64,
    given_high: u64,
    /// pins an SPI controller of the chip owns: no clocking by hand there
    pub owned: u64,
    levels: u64,
    board: Option<Box<dyn BoardModel>>,
    wires: Vec<Wire>,
    spi: Vec<HandSpi>,
    /// I2C lines rest high: the display module has the pull-ups
    rest: u64,
    /// the device the chip's I2C controller talks to
    talking: Option<usize>,
}

const fn bit(pin: u8) -> u64 {
    1 << pin
}

impl Lines {
    pub fn plug_in(&mut self, sheet: &Sheet) {
        let mut board = sheet.board();
        self.wires.clear();
        self.spi.clear();
        self.rest = 0;
        for (bus, addr, dev) in board.i2c_devices() {
            let (0, Some((sda, scl))) = (bus, dev.pins()) else { continue };
            self.rest |= bit(sda) | bit(scl);
            self.wires.push(Wire { sda, scl, addr, dev, shift: 0, bits: 0, phase: Phase::Idle, low: false });
        }
        for k in sheet.kinds() {
            let s = match k {
                Kind::OledSpi(s) | Kind::Tft { spi: s, .. } => s,
                _ => continue,
            };
            if !self.spi.iter().any(|h| (h.clk, h.mosi, h.cs) == (s.clk, s.mosi, s.cs)) {
                self.spi.push(HandSpi { clk: s.clk, mosi: s.mosi, cs: s.cs, shift: 0, bits: 0 });
            }
        }
        self.board = Some(board);
        self.talking = None;
        self.levels = 0;
        self.settle();
    }

    /// After a reset of the chip: what the circuit does stays.
    pub fn release(&mut self) {
        (self.enabled, self.output, self.pulled, self.owned) = (0, 0, 0, 0);
        self.talking = None;
        self.beats.clear();
        self.settle();
    }

    pub fn give(&mut self, pin: u8, level: Option<bool>) {
        self.given = self.given & !bit(pin) | if level.is_some() { bit(pin) } else { 0 };
        self.given_high = self.given_high & !bit(pin) | if level == Some(true) { bit(pin) } else { 0 };
        self.settle();
    }

    /// The levels on all lines.
    pub fn levels(&self) -> u64 {
        self.levels
    }
    pub fn high(&self, pin: u8) -> bool {
        self.levels & bit(pin) != 0
    }

    /// New levels after a change of the drive masks or an input.
    pub fn settle(&mut self) {
        loop {
            let undriven = self.given & self.given_high | !self.given & (self.pulled | self.rest);
            let mut now = self.enabled & self.output | !self.enabled & undriven;
            for w in self.wires.iter().filter(|w| w.low) {
                now &= !bit(w.sda);
            }
            let diff = now ^ self.levels;
            if diff == 0 {
                return;
            }
            let was = std::mem::replace(&mut self.levels, now);
            let mut changes = Vec::with_capacity(4);
            let mut d = diff;
            while d != 0 {
                let p = d.trailing_zeros() as u8;
                d &= d - 1;
                changes.push((p, now & bit(p) != 0));
            }
            for &(p, high) in changes.iter().filter(|c| self.enabled & bit(c.0) != 0) {
                self.beats.entry(p).or_default().edge(self.now, high);
            }
            if let Some(b) = &mut self.board {
                b.gpio_output_at(0, &changes, self.enabled, self.output);
            }
            self.hand_spi(was, now);
            for w in &mut self.wires {
                w.step(was, now);
            }
        }
    }

    /// Period in cycles and duty of an output that switches in a steady rhythm.
    pub fn beat(&self, pin: u8, now: u64) -> Option<(f64, f64)> {
        let b = self.beats.get(&pin)?;
        let alive = now.saturating_sub(b.rise) < 2 * b.period;
        (b.same >= STEADY && b.period <= self.slowest && alive).then_some(b.told)
    }

    fn selects(&self) -> u64 {
        self.enabled & !self.output
    }

    fn hand_spi(&mut self, was: u64, now: u64) {
        let mut done = Vec::new();
        for h in &mut self.spi {
            if h.cs.is_some_and(|c| now & bit(c) != 0) {
                h.bits = 0;
            } else if self.owned & bit(h.clk) == 0 && self.enabled & bit(h.clk) != 0 && now & !was & bit(h.clk) != 0 {
                h.shift = h.shift << 1 | u8::from(now & bit(h.mosi) != 0);
                h.bits += 1;
                if h.bits == 8 {
                    h.bits = 0;
                    done.push((h.clk, h.mosi, h.shift));
                }
            }
        }
        done.dedup();
        for (clk, mosi, byte) in done {
            self.spi_byte(bit(clk), bit(mosi), None, byte);
        }
    }

    /// A byte the chip's SPI controller sends, and what comes back.
    pub fn spi_byte(&mut self, sclk: u64, mosi: u64, miso: Option<u8>, tx: u8) -> u8 {
        let pins = SpiPins { sclk, mosi, miso, cs: self.selects() };
        self.board.as_mut().and_then(|b| b.spi_transfer_pins(0, pins, &[tx], 1).first().copied()).unwrap_or(0xff)
    }

    /// The chip's I2C controller on (sda, scl) sends an address byte. True: somebody answers.
    pub fn i2c_address(&mut self, sda: u8, scl: u8, byte: u8) -> bool {
        let found = self.wires.iter().position(|w| (w.sda, w.scl, w.addr) == (sda, scl, byte >> 1));
        self.talking = found.filter(|&k| self.wires[k].dev.start(byte & 1 != 0));
        self.talking.is_some()
    }
    pub fn i2c_write(&mut self, byte: u8) -> bool {
        self.talking.is_some_and(|k| self.wires[k].dev.write(byte))
    }
    pub fn i2c_read(&mut self) -> u8 {
        self.talking.map_or(0xff, |k| self.wires[k].dev.read())
    }
    pub fn i2c_stop(&mut self) {
        if let Some(k) = self.talking.take() {
            self.wires[k].dev.stop();
        }
    }
}

impl Beat {
    fn edge(&mut self, now: u64, high: bool) {
        if !high {
            self.fall = now;
            return;
        }
        let period = now - self.rise;
        // an interrupt that came late moves an edge a little
        self.same = if period.abs_diff(self.period) <= period / 16 { self.same.saturating_add(1) } else { 0 };
        let now_is = (period as f64, self.fall.saturating_sub(self.rise) as f64 / period.max(1) as f64);
        if self.same < STEADY || (now_is.0 / self.told.0 - 1.0).abs() > 0.02 || (now_is.1 - self.told.1).abs() > 0.02 * now_is.1 {
            self.told = now_is;
        }
        (self.period, self.rise) = (period, now);
    }
}

impl Wire {
    fn step(&mut self, was: u64, now: u64) {
        let (sda, scl) = (bit(self.sda), bit(self.scl));
        if was & now & scl != 0 && (was ^ now) & sda != 0 {
            // SDA moves while the clock is high: start or stop
            if now & sda == 0 {
                (self.phase, self.bits) = (Phase::Address, 0);
            } else if self.phase != Phase::Idle {
                self.phase = Phase::Idle;
                self.dev.stop();
            }
            self.low = false;
            return;
        }
        if self.phase == Phase::Idle || (was ^ now) & scl == 0 {
            return;
        }
        if now & scl != 0 {
            let high = now & sda != 0;
            if self.bits == 8 && self.phase == Phase::Read {
                // the master's answer: no more bytes after a high one
                self.phase = if high { Phase::Idle } else { Phase::Read };
            } else if self.bits < 8 && self.phase != Phase::Read {
                self.shift = self.shift << 1 | u8::from(high);
            }
            self.bits += 1;
            return;
        }
        // the clock fell: the next bit may change
        match (self.bits, self.phase) {
            (8, Phase::Address) => {
                if self.shift >> 1 == self.addr && self.dev.start(self.shift & 1 != 0) {
                    self.low = true;
                } else {
                    self.phase = Phase::Idle;
                }
            }
            (8, Phase::Write) => self.low = self.dev.write(self.shift),
            (8, _) => self.low = false,
            (9, p) => {
                self.bits = 0;
                self.low = false;
                if p == Phase::Address {
                    self.phase = if self.shift & 1 != 0 { Phase::Read } else { Phase::Write };
                }
                if self.phase == Phase::Read {
                    self.shift = self.dev.read();
                    self.low = self.shift & 0x80 == 0;
                }
            }
            (n @ 1..=7, Phase::Read) => self.low = self.shift << n & 0x80 == 0,
            _ => {}
        }
    }
}
