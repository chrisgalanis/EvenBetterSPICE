//! ATmega328P and ATtiny85: the AVR core with its cycle counts, and the peripherals that Arduino code uses. Register addresses,
//! bits and vectors are those of the datasheets (DS40002061, DS40002596 and Atmel 2586Q). Addresses here are data addresses: I/O
//! address + 0x20.
//!
//! Pins: port B is 0 to 7, port C 8 to 15, port D 16 to 23, ADC6 24, ADC7 25, AREF 26.
use crate::lines::{Lines, RHYTHM_S};
use crate::screen::Sheet;
use crate::{hex, Mcu, PinMode};
use std::collections::VecDeque;

const NEVER: u64 = u64::MAX;
/// The bandgap reference.
const BANDGAP: f64 = 1.1;

// flags of SREG
const C: u8 = 1;
const Z: u8 = 2;
const N: u8 = 4;
const V: u8 = 8;
const S: u8 = 16;
const H: u8 = 32;
const T: u8 = 64;
const I: u8 = 128;

/// An interrupt: its flag and its enable bit as (address, mask), and whether the flag clears when it is served.
struct Irq {
    flag: (u16, u8),
    enable: (u16, u8),
    clears: bool,
}
const fn irq(flag: u16, fm: u8, enable: u16, em: u8, clears: bool) -> Irq {
    Irq { flag: (flag, fm), enable: (enable, em), clears }
}

/// Where a chip differs from the other.
struct Map {
    tiny: bool,
    flash: usize,
    ram_end: u16,
    eeprom: usize,
    io_end: u16,
    /// (PINx address, its first pin). DDRx and PORTx follow.
    ports: &'static [(u16, u8)],
    reset: u8,
    /// (address, mask) of the pull-up disable bit
    pud: u8,
    /// interrupts by vector number, from 1
    irqs: &'static [Irq],
    eecr: u16,
    eeprom_addr: u16,
    eedr: u16,
    clkpr: u16,
    wdt: u16,
    adcl: u16,
    adcsra: u16,
    admux: u16,
    /// pin of each ADC channel
    adc: &'static [u8],
    /// external interrupts: pin, (address, shift) of the sense bits, (address, mask) of the flag
    ext: &'static [(u8, (u16, u8), (u16, u8))],
    /// pin change: mask register, first pin, flag
    pcint: &'static [(u16, u8, (u16, u8))],
    /// flag registers that clear where a 1 is written
    flags: &'static [u16],
}

static MEGA: Map = Map {
    tiny: false,
    flash: 32 << 10,
    ram_end: 0x8ff,
    eeprom: 1024,
    io_end: 0x100,
    ports: &[(0x23, 0), (0x26, 8), (0x29, 16)],
    reset: 14,
    pud: 1 << 4,
    irqs: &[
        irq(0x3c, 1, 0x3d, 1, true),
        irq(0x3c, 2, 0x3d, 2, true),
        irq(0x3b, 1, 0x68, 1, true),
        irq(0x3b, 2, 0x68, 2, true),
        irq(0x3b, 4, 0x68, 4, true),
        irq(0x60, 0x80, 0x60, 0x40, true),
        irq(0x37, 2, 0x70, 2, true),
        irq(0x37, 4, 0x70, 4, true),
        irq(0x37, 1, 0x70, 1, true),
        irq(0x36, 0x20, 0x6f, 0x20, true),
        irq(0x36, 2, 0x6f, 2, true),
        irq(0x36, 4, 0x6f, 4, true),
        irq(0x36, 1, 0x6f, 1, true),
        irq(0x35, 2, 0x6e, 2, true),
        irq(0x35, 4, 0x6e, 4, true),
        irq(0x35, 1, 0x6e, 1, true),
        irq(0x4d, 0x80, 0x4c, 0x80, true),
        irq(0xc0, 0x80, 0xc1, 0x80, false),
        irq(0xc0, 0x20, 0xc1, 0x20, false),
        irq(0xc0, 0x40, 0xc1, 0x40, true),
        irq(0x7a, 0x10, 0x7a, 8, true),
        irq(0x3f, 0, 0x3f, 8, false),
        irq(0x50, 0x10, 0x50, 8, true),
        irq(0xbc, 0x80, 0xbc, 1, false),
    ],
    eecr: 0x3f,
    eedr: 0x40,
    eeprom_addr: 0x41,
    clkpr: 0x61,
    wdt: 0x60,
    adcl: 0x78,
    adcsra: 0x7a,
    admux: 0x7c,
    adc: &[8, 9, 10, 11, 12, 13, 24, 25],
    ext: &[(18, (0x69, 0), (0x3c, 1)), (19, (0x69, 2), (0x3c, 2))],
    pcint: &[(0x6b, 0, (0x3b, 1)), (0x6c, 8, (0x3b, 2)), (0x6d, 16, (0x3b, 4))],
    flags: &[0x35, 0x36, 0x37, 0x3b, 0x3c],
};

static TINY: Map = Map {
    tiny: true,
    flash: 8 << 10,
    ram_end: 0x25f,
    eeprom: 512,
    io_end: 0x60,
    ports: &[(0x36, 0)],
    reset: 5,
    pud: 1 << 6,
    irqs: &[
        irq(0x5a, 0x40, 0x5b, 0x40, true),
        irq(0x5a, 0x20, 0x5b, 0x20, true),
        irq(0x58, 0x40, 0x59, 0x40, true),
        irq(0x58, 4, 0x59, 4, true),
        irq(0x58, 2, 0x59, 2, true),
        irq(0x3c, 0, 0x3c, 8, false),
        irq(0x28, 0x10, 0x28, 8, true),
        irq(0x26, 0x10, 0x26, 8, true),
        irq(0x58, 0x20, 0x59, 0x20, true),
        irq(0x58, 0x10, 0x59, 0x10, true),
        irq(0x58, 8, 0x59, 8, true),
        irq(0x41, 0x80, 0x41, 0x40, true),
        irq(0x2e, 0x80, 0x2d, 0x80, false),
        irq(0x2e, 0x40, 0x2d, 0x40, false),
    ],
    eecr: 0x3c,
    eedr: 0x3d,
    eeprom_addr: 0x3e,
    clkpr: 0x46,
    wdt: 0x41,
    adcl: 0x24,
    adcsra: 0x26,
    admux: 0x27,
    adc: &[5, 2, 4, 3],
    ext: &[(2, (0x55, 0), (0x5a, 0x40))],
    pcint: &[(0x35, 0, (0x5a, 0x20))],
    flags: &[0x58, 0x5a],
};

#[derive(Clone, Copy, PartialEq)]
enum Wave {
    Normal,
    Ctc,
    Fast,
    /// counts up and down
    Phase,
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Bits8,
    /// as `Bits8`, with the finer prescaler of timer 2
    Bits8Fine,
    Bits16,
    /// timer 1 of the ATtiny85
    Tiny1,
}

/// A timer. Its registers live here, not in the I/O memory.
struct Timer {
    sort: Sort,
    /// TCCRxA and TCCRxB, for `Tiny1` GTCCR and TCCR1
    a: u8,
    b: u8,
    count: u16,
    /// compare registers A, B, and the top register (ICR1, OCR1C)
    cmp: [u16; 2],
    top: u16,
    down: bool,
    part: u32,
    /// flag register and the bits (overflow, A, B, capture) in it
    tifr: u16,
    bits: [u8; 4],
    pins: [u8; 2],
    /// clocked with 64 MHz from the PLL
    pll: bool,
}

impl Timer {
    fn new(sort: Sort, tifr: u16, bits: [u8; 4], pins: [u8; 2]) -> Timer {
        Timer { sort, a: 0, b: 0, count: 0, cmp: [0; 2], top: if sort == Sort::Tiny1 { 0xff } else { 0 }, down: false, part: 0, tifr, bits, pins, pll: false }
    }
    /// CPU cycles per count, 0 when it stands still.
    fn divider(&self) -> u32 {
        let b = usize::from(self.b & 7);
        match self.sort {
            Sort::Bits8 | Sort::Bits16 => [0, 1, 8, 64, 256, 1024, 0, 0][b],
            Sort::Bits8Fine => [0, 1, 8, 32, 64, 128, 256, 1024][b],
            Sort::Tiny1 => (1 << (self.b & 15)) >> 1,
        }
    }
    fn wave(&self) -> (Wave, u16) {
        let [a, _] = self.cmp;
        match self.sort {
            Sort::Bits8 | Sort::Bits8Fine => match self.b >> 1 & 4 | self.a & 3 {
                1 => (Wave::Phase, 0xff),
                2 => (Wave::Ctc, a),
                3 => (Wave::Fast, 0xff),
                5 => (Wave::Phase, a),
                7 => (Wave::Fast, a),
                _ => (Wave::Normal, 0xff),
            },
            Sort::Bits16 => match self.b >> 1 & 12 | self.a & 3 {
                1 => (Wave::Phase, 0xff),
                2 => (Wave::Phase, 0x1ff),
                3 => (Wave::Phase, 0x3ff),
                4 => (Wave::Ctc, a),
                5 => (Wave::Fast, 0xff),
                6 => (Wave::Fast, 0x1ff),
                7 => (Wave::Fast, 0x3ff),
                8 | 10 => (Wave::Phase, self.top),
                9 | 11 => (Wave::Phase, a),
                12 => (Wave::Ctc, self.top),
                14 => (Wave::Fast, self.top),
                15 => (Wave::Fast, a),
                _ => (Wave::Normal, 0xffff),
            },
            Sort::Tiny1 if self.b & 0x40 != 0 || self.a & 0x40 != 0 => (Wave::Fast, self.top),
            Sort::Tiny1 if self.b & 0x80 != 0 => (Wave::Ctc, self.top),
            Sort::Tiny1 => (Wave::Normal, 0xff),
        }
    }
    /// Flags that come up while `cycles` pass.
    fn advance(&mut self, cycles: u32, mult: u32) -> u8 {
        let div = self.divider();
        if div == 0 {
            return 0;
        }
        self.part += cycles * mult;
        if self.part < div {
            return 0;
        }
        let (wave, top) = self.wave();
        let last = if self.sort == Sort::Bits16 { 0xffff } else { 0xff };
        let [tov, fa, fb, cap] = self.bits;
        let mut f = 0;
        while self.part >= div {
            self.part -= div;
            if wave == Wave::Phase {
                if self.count >= top {
                    self.down = true;
                } else if self.count == 0 {
                    self.down = false;
                }
                self.count = if self.down { self.count.saturating_sub(1) } else { self.count + 1 };
                if self.count == 0 {
                    f |= tov;
                }
            } else if self.count == top || self.count == last {
                if self.sort == Sort::Bits16 && self.b & 0x10 != 0 && self.count == top {
                    f |= cap;
                }
                if wave != Wave::Ctc || self.count == last && top != last {
                    f |= tov;
                }
                self.count = 0;
            } else {
                self.count += 1;
            }
            if self.count == self.cmp[0] {
                f |= fa;
            }
            if self.count == self.cmp[1] {
                f |= fb;
            }
        }
        f
    }
    /// Frequency and duty of compare output `ch`, when the timer drives the pin.
    fn output(&self, ch: usize, hz: f64) -> Option<(f64, f64)> {
        let com = if self.sort == Sort::Tiny1 && ch == 0 { self.b >> 4 & 3 } else if self.sort == Sort::Tiny1 { self.a >> 4 & 3 } else { self.a >> (6 - 2 * ch) & 3 };
        let (wave, top) = self.wave();
        let div = self.divider();
        if com == 0 || div == 0 {
            return None;
        }
        let clock = if self.pll { 64e6 } else { hz } / f64::from(div);
        let (top, cmp) = (f64::from(top), f64::from(self.cmp[ch]));
        let duty = |d: f64| if com == 3 { 1.0 - d.min(1.0) } else { d.min(1.0) };
        match (wave, com) {
            (_, 1) if wave != Wave::Phase || ch == 0 => Some((clock / (2.0 * (top + 1.0)), 0.5)),
            (Wave::Fast, _) if self.sort == Sort::Tiny1 => Some((clock / (top + 1.0), duty(cmp / (top + 1.0)))),
            (Wave::Fast, _) => Some((clock / (top + 1.0), duty((cmp + 1.0) / (top + 1.0)))),
            (Wave::Phase, _) if top > 0.0 => Some((clock / (2.0 * top), duty(cmp / top))),
            _ => None,
        }
    }
}

/// A register that does more than keep its value.
#[derive(Clone, Copy, PartialEq)]
enum Reg {
    Plain,
    Pin(u8),
    Port,
    TimerA(u8),
    TimerB(u8),
    Count(u8),
    /// timer, 0 or 1 = compare A or B, 2 = top
    Cmp(u8, u8),
    /// the upper byte of the 16-bit register below it
    High,
    Flags,
    Sreg,
    Mcucr,
    Spsr,
    Spdr,
    Ucsra,
    Ucsrb,
    Udr,
    Twcr,
    Adcsra,
    Adcl,
    Acsr,
    Eecr,
    Clkpr,
    Wdt,
    Usicr,
    Usisr,
    Usidr,
    Pllcsr,
}

/// Things that finish later.
#[derive(Clone, Copy, PartialEq)]
enum Later {
    Spi,
    Uart,
    Receive,
    Twi,
    Adc,
    Eeprom,
    Watchdog,
}

pub(crate) struct Avr {
    map: &'static Map,
    image: Vec<u8>,
    flash: Vec<u16>,
    eeprom: Vec<u8>,
    /// registers, I/O and RAM by data address
    d: Vec<u8>,
    regs: [Reg; 256],
    sreg: u8,
    pc: u16,
    /// CPU cycles and base clock ticks since power-up
    cycles: u64,
    base: u64,
    hz: f64,
    sleeping: bool,
    /// the instruction after SEI and RETI runs before an interrupt
    shadow: bool,
    /// an interrupt may be due
    look: bool,
    reset: bool,
    fault: Option<String>,
    timers: Vec<Timer>,
    temp: u8,
    lines: Lines,
    seen: u64,
    volts: [f64; 32],
    vdd: f64,
    later: Vec<(u64, Later)>,
    next: u64,
    spi_in: u8,
    spsr_read: bool,
    sending: Option<u8>,
    waiting: Option<u8>,
    out: Vec<u8>,
    typed: VecDeque<u8>,
    /// byte on the I2C bus: None before the address
    twi: Option<bool>,
    twi_next: (u8, u8),
    adc_first: bool,
    usi_out: u8,
}

impl Avr {
    pub fn new(tiny: bool, file: &[u8], hz: Option<f64>) -> Result<Avr, String> {
        let map = if tiny { &TINY } else { &MEGA };
        let image = hex::flash(file, 0, map.flash)?;
        let mut a = Avr {
            map,
            flash: Vec::new(),
            eeprom: vec![0xff; map.eeprom],
            d: Vec::new(),
            regs: registers(map),
            sreg: 0,
            pc: 0,
            cycles: 0,
            base: 0,
            hz: hz.filter(|h| (1e3..=40e6).contains(h)).unwrap_or(if tiny { 8e6 } else { 16e6 }),
            sleeping: false,
            shadow: false,
            look: false,
            reset: false,
            fault: None,
            timers: Vec::new(),
            temp: 0,
            lines: Lines::default(),
            seen: 0,
            volts: [0.0; 32],
            vdd: 5.0,
            later: Vec::new(),
            next: NEVER,
            spi_in: 0,
            spsr_read: false,
            sending: None,
            waiting: None,
            out: Vec::new(),
            typed: VecDeque::new(),
            twi: None,
            twi_next: (0, 0),
            adc_first: true,
            usi_out: 0,
            image,
        };
        a.lines.slowest = (RHYTHM_S * a.hz) as u64;
        a.burn();
        a.boot(1);
        Ok(a)
    }

    fn burn(&mut self) {
        self.flash = self.image.chunks(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect();
    }

    /// Everything but flash, EEPROM and the time starts over. `cause`: the bit in MCUSR.
    fn boot(&mut self, cause: u8) {
        let m = self.map;
        self.d = vec![0; usize::from(m.ram_end) + 1];
        self.d[0x54] = cause;
        let [lo, hi] = m.ram_end.to_le_bytes();
        (self.d[0x5d], self.d[0x5e]) = (lo, hi);
        if !m.tiny {
            self.d[0xc0] = 0x20;
            self.d[0xc2] = 6;
            self.d[0xb9] = 0xf8;
            self.d[0xbb] = 0xff;
        }
        self.timers = if m.tiny {
            vec![Timer::new(Sort::Bits8, 0x58, [2, 0x10, 8, 0], [0, 1]), Timer::new(Sort::Tiny1, 0x58, [4, 0x40, 0x20, 0], [1, 4])]
        } else {
            vec![
                Timer::new(Sort::Bits8, 0x35, [1, 2, 4, 0], [22, 21]),
                Timer::new(Sort::Bits16, 0x36, [1, 2, 4, 0x20], [1, 2]),
                Timer::new(Sort::Bits8Fine, 0x37, [1, 2, 4, 0], [3, 19]),
            ]
        };
        (self.sreg, self.pc, self.sleeping, self.shadow, self.look, self.reset) = (0, 0, false, false, false, false);
        (self.sending, self.waiting, self.twi, self.adc_first) = (None, None, None, true);
        self.later.clear();
        self.next = NEVER;
        self.lines.release();
        self.seen = self.lines.levels();
    }

    fn at(&mut self, cycles: u64, what: Later) {
        self.later.retain(|l| l.1 != what);
        self.later.push((self.cycles + cycles.max(1), what));
        self.next = self.later.iter().map(|l| l.0).min().unwrap_or(NEVER);
    }
    fn drop_later(&mut self, what: Later) {
        self.later.retain(|l| l.1 != what);
        self.next = self.later.iter().map(|l| l.0).min().unwrap_or(NEVER);
    }

    fn io(&self, addr: u16) -> u8 {
        self.d[usize::from(addr)]
    }
    fn raise(&mut self, addr: u16, mask: u8) {
        self.d[usize::from(addr)] |= mask;
        self.look = true;
    }

    /// Frequency the CPU runs at now.
    fn clock(&self) -> f64 {
        self.hz / f64::from(1u32 << (self.io(self.map.clkpr) & 15).min(8))
    }

    // ------------------------------------------------------------------ pins

    /// The drive of all pins, after DDRx, PORTx or an SPI, I2C or UART enable changed.
    fn drive(&mut self) {
        let (mut on, mut out, mut pull) = (0u64, 0u64, 0u64);
        for &(a, first) in self.map.ports {
            let (ddr, port) = (u64::from(self.io(a + 1)), u64::from(self.io(a + 2)));
            on |= ddr << first;
            out |= port << first;
            pull |= (port & !ddr) << first;
        }
        if self.io(0x55) & self.map.pud != 0 {
            pull = 0;
        }
        let mut owned = 0;
        if self.map.tiny {
            match self.io(0x2d) >> 4 & 3 {
                // three wires: DO on PB1
                1 => out = out & !2 | u64::from(self.usi_out >> 7) << 1,
                // two wires: SDA on PB0 and SCL on PB2 are open drain
                2 | 3 => {
                    let low = u64::from(self.usi_out >> 7 == 0 || out & 1 == 0) | if out & 4 == 0 { 4 } else { 0 };
                    on = on & !5 | on & 5 & low;
                    pull &= !5;
                    out &= !5;
                }
                _ => {}
            }
        } else if self.io(0x4c) & 0x50 == 0x50 {
            // SPI master: SCK and MOSI carry bytes, MISO is an input
            owned = 1 << 5;
            on &= !(1 << 4);
        }
        (self.lines.enabled, self.lines.output, self.lines.pulled, self.lines.owned) = (on, out, pull, owned);
        self.lines.now = self.base;
        self.lines.settle();
        self.sense();
    }

    /// Interrupts and captures from what changed on the lines.
    fn sense(&mut self) {
        let now = self.lines.levels();
        let diff = now ^ std::mem::replace(&mut self.seen, now);
        if diff == 0 {
            return;
        }
        let m = self.map;
        for &(pin, (reg, shift), (flag, mask)) in m.ext {
            let high = now >> pin & 1 != 0;
            let hit = match self.io(reg) >> shift & 3 {
                // the low level itself is the interrupt, its flag stays down (see `due`)
                0 => {
                    self.look |= !high;
                    false
                }
                1 => true,
                2 => !high,
                _ => high,
            };
            if diff >> pin & 1 != 0 && hit {
                self.raise(flag, mask);
            }
        }
        for &(mask_reg, first, (flag, mask)) in m.pcint {
            if (diff >> first) as u8 & self.io(mask_reg) != 0 {
                self.raise(flag, mask);
            }
        }
        if !m.tiny && diff & 1 != 0 && (now & 1 != 0) == (self.timers[1].b & 0x40 != 0) {
            self.timers[1].top = self.timers[1].count;
            self.raise(0x36, 0x20);
        }
    }

    // ------------------------------------------------------------------ registers

    fn load(&mut self, addr: u16) -> u8 {
        let a = usize::from(addr);
        if addr >= 0x20 && addr < self.map.io_end {
            return self.read_io(addr);
        }
        self.d.get(a).copied().unwrap_or(0)
    }

    fn store(&mut self, addr: u16, v: u8) {
        if addr >= 0x20 && addr < self.map.io_end {
            self.write_io(addr, v);
        } else if let Some(x) = self.d.get_mut(usize::from(addr)) {
            *x = v;
        }
    }

    fn wide(&mut self, v: u16, sixteen: bool) -> u8 {
        if sixteen {
            self.temp = (v >> 8) as u8;
        }
        v as u8
    }

    fn read_io(&mut self, addr: u16) -> u8 {
        let t16 = |a: &Avr, t: u8| a.timers[usize::from(t)].sort == Sort::Bits16;
        match self.regs[usize::from(addr)] {
            Reg::Pin(first) => {
                let mask = if self.map.tiny { 0x3f } else if first == 8 { 0x7f } else { 0xff };
                (self.lines.levels() >> first) as u8 & mask
            }
            Reg::TimerA(t) => self.timers[usize::from(t)].a,
            Reg::TimerB(t) => self.timers[usize::from(t)].b,
            Reg::Count(t) => {
                let (v, w) = (self.timers[usize::from(t)].count, t16(self, t));
                self.wide(v, w)
            }
            Reg::Cmp(t, k) => {
                let x = &self.timers[usize::from(t)];
                let (v, w) = (if k == 2 { x.top } else { x.cmp[usize::from(k)] }, t16(self, t));
                self.wide(v, w)
            }
            Reg::High => self.temp,
            Reg::Sreg => self.sreg,
            Reg::Spsr => {
                self.spsr_read = self.io(addr) & 0x80 != 0;
                self.io(addr)
            }
            Reg::Spdr => {
                if std::mem::take(&mut self.spsr_read) {
                    self.d[0x4d] &= !0x80;
                }
                self.spi_in
            }
            Reg::Udr => {
                let v = self.io(addr);
                self.d[0xc0] &= !0x80;
                self.receive();
                v
            }
            Reg::Usidr => self.usi_out,
            _ => self.io(addr),
        }
    }

    fn write_io(&mut self, addr: u16, v: u8) {
        let a = usize::from(addr);
        self.look = true;
        match self.regs[a] {
            Reg::Plain => self.d[a] = v,
            Reg::Pin(_) => {
                self.d[a + 2] ^= v;
                self.drive();
            }
            Reg::Port | Reg::Mcucr => {
                self.d[a] = v;
                self.drive();
            }
            Reg::TimerA(t) => self.timers[usize::from(t)].a = v,
            Reg::TimerB(t) => self.timers[usize::from(t)].b = v,
            Reg::Count(t) => {
                let t = &mut self.timers[usize::from(t)];
                t.count = if t.sort == Sort::Bits16 { u16::from(self.temp) << 8 | u16::from(v) } else { u16::from(v) };
            }
            Reg::Cmp(t, k) => {
                let t = &mut self.timers[usize::from(t)];
                let v = if t.sort == Sort::Bits16 { u16::from(self.temp) << 8 | u16::from(v) } else { u16::from(v) };
                if k == 2 {
                    t.top = v;
                } else {
                    t.cmp[usize::from(k)] = v;
                }
            }
            Reg::High => self.temp = v,
            Reg::Flags => self.d[a] &= !v,
            Reg::Sreg => self.sreg = v,
            Reg::Spsr => self.d[a] = self.d[a] & 0xc0 | v & 1,
            Reg::Spdr => self.spi_send(v),
            Reg::Ucsra => self.d[a] = self.d[a] & !(v & 0x40) & !3 | v & 3,
            Reg::Ucsrb => {
                self.d[a] = v;
                self.receive();
            }
            Reg::Udr => {
                if self.io(0xc1) & 8 == 0 {
                } else if self.sending.is_none() {
                    self.sending = Some(v);
                    self.d[0xc0] &= !0x40;
                    self.at(self.frame(), Later::Uart);
                } else {
                    self.waiting = Some(v);
                    self.d[0xc0] &= !0x20;
                }
            }
            Reg::Twcr => self.twi_go(v),
            Reg::Adcsra => {
                let (was, flag) = (self.io(addr), self.io(addr) & 0x10 & !v);
                self.d[a] = v & !0x10 | flag | was & 0x40;
                if v & 0x80 == 0 {
                    self.d[a] &= !0x40;
                    self.adc_first = true;
                    self.drop_later(Later::Adc);
                } else if v & 0x40 != 0 && was & 0x40 == 0 {
                    self.convert();
                }
            }
            Reg::Adcl => {}
            Reg::Acsr => self.d[a] = v & !0x30 | self.d[a] & 0x30 & !(v & 0x10),
            Reg::Eecr => self.eeprom_go(v),
            Reg::Clkpr => {
                if v & 0x80 != 0 {
                    self.d[a] |= 0x80;
                } else if self.d[a] & 0x80 != 0 {
                    self.d[a] = v & 15;
                }
            }
            Reg::Wdt => {
                // WDCE is there for the timed sequence: every write counts here
                self.d[a] = v & !0x90 | self.d[a] & 0x80 & !v;
                self.watch();
            }
            Reg::Usicr => {
                self.d[a] = v & !3;
                if v & 1 != 0 {
                    // USITC toggles the clock pin PB2
                    self.d[0x38] ^= 4;
                }
                // the counter and the shift register: strobe (USICLK), or the clock pin itself
                let cs = v >> 2 & 3;
                let soft = cs == 0 && v & 2 != 0;
                let rising = self.d[0x38] & 4 != 0;
                self.drive();
                if soft || v & 1 != 0 && cs & 2 != 0 {
                    let edge = soft || if cs & 1 == 0 { rising } else { !rising };
                    self.usi_step(edge);
                }
            }
            Reg::Usisr => self.d[a] = self.d[a] & 0xe0 & !v | v & 15,
            Reg::Usidr => {
                self.usi_out = v;
                self.drive();
            }
            Reg::Pllcsr => {
                // locked at once
                self.d[a] = v & 0x86 | v >> 1 & 1;
                self.timers[1].pll = v & 4 != 0;
            }
        }
    }

    /// One clock edge of the USI: the counter counts every edge, the register shifts on one kind.
    fn usi_step(&mut self, shift: bool) {
        if shift {
            self.usi_out = self.usi_out << 1 | u8::from(self.lines.high(0));
            self.drive();
        }
        let n = self.d[0x2e] & 15;
        self.d[0x2e] = self.d[0x2e] & 0xf0 | (n + 1) & 15;
        if n == 15 {
            self.d[0x30] = self.usi_out;
            self.raise(0x2e, 0x40);
        }
    }

    fn spi_send(&mut self, v: u8) {
        let spcr = self.io(0x4c);
        if spcr & 0x50 != 0x50 {
            return;
        }
        self.spsr_read = false;
        self.d[0x4d] &= !0x80;
        self.spi_in = self.lines.spi_byte(1 << 5, 1 << 3, Some(4), v);
        let div = [4, 16, 64, 128][usize::from(spcr & 3)] >> (self.io(0x4d) & 1);
        self.at(8 * div, Later::Spi);
    }

    /// CPU cycles of one UART character.
    fn frame(&self) -> u64 {
        let ubrr = u64::from(self.io(0xc5) & 15) << 8 | u64::from(self.io(0xc4));
        let bit = (ubrr + 1) * if self.io(0xc0) & 2 != 0 { 8 } else { 16 };
        let data = 5 + u64::from(self.io(0xc2) >> 1 & 3);
        bit * (1 + data + u64::from(self.io(0xc2) & 0x20 != 0) + 1 + u64::from(self.io(0xc2) & 8 != 0))
    }

    /// The next typed character is on its way.
    fn receive(&mut self) {
        if !self.map.tiny && !self.typed.is_empty() && self.io(0xc1) & 0x10 != 0 && self.io(0xc0) & 0x80 == 0 && !self.later.iter().any(|l| l.1 == Later::Receive) {
            self.at(self.frame(), Later::Receive);
        }
    }

    fn twi_go(&mut self, v: u8) {
        let had = self.io(0xbc);
        self.d[0xbc] = v & 0x75 | if v & 0x80 == 0 { had & 0x80 } else { 0 };
        if v & 4 == 0 {
            self.twi = None;
            self.drop_later(Later::Twi);
            return;
        }
        if v & 0x80 == 0 {
            return;
        }
        let bit = 16 + 2 * u64::from(self.io(0xb8)) * 4u64.pow(u32::from(self.io(0xb9) & 3));
        let data = self.io(0xbb);
        // the status after it, and the byte that came
        let (status, clocks) = if v & 0x10 != 0 {
            self.lines.i2c_stop();
            self.twi = None;
            self.d[0xbc] &= !0x10;
            if v & 0x20 == 0 {
                self.d[0xb9] |= 0xf8;
                return;
            }
            (8, 1)
        } else if v & 0x20 != 0 {
            let again = self.twi.take().is_some();
            (if again { 0x10 } else { 8 }, 1)
        } else if matches!(self.io(0xb9) & 0xf8, 8 | 0x10) {
            let (ack, read) = (self.lines.i2c_address(12, 13, data), data & 1 != 0);
            self.twi = Some(read);
            (if read { 0x48 } else { 0x20 } - if ack { 8 } else { 0 }, 9)
        } else if self.twi == Some(true) {
            let ack = v & 0x40 != 0;
            self.twi_next.1 = self.lines.i2c_read();
            (if ack { 0x50 } else { 0x58 }, 9)
        } else if self.twi == Some(false) {
            (if self.lines.i2c_write(data) { 0x28 } else { 0x30 }, 9)
        } else {
            return;
        };
        self.twi_next.0 = status;
        self.at(clocks * bit, Later::Twi);
    }

    fn convert(&mut self) {
        let div = 1u64 << (self.io(self.map.adcsra) & 7).max(1);
        let clocks = if std::mem::take(&mut self.adc_first) { 25 } else { 13 };
        self.at(clocks * div, Later::Adc);
    }

    fn sample(&self) -> u16 {
        let (m, mux) = (self.map, self.io(self.map.admux));
        let (volts, reference) = if m.tiny {
            let pin = |k: u8| self.volts[usize::from(k)];
            let reference = match mux >> 6 | mux >> 2 & 4 {
                0 | 4 => self.vdd,
                1 | 5 => pin(0),
                2 | 3 => BANDGAP,
                _ => 2.56,
            };
            let p = |k: usize| pin(m.adc[k]);
            let v = match mux & 15 {
                k @ 0..=3 => p(usize::from(k)),
                4 | 5 => 0.0,
                6 => p(2) - p(3),
                7 => 20.0 * (p(2) - p(3)),
                8 | 9 => 0.0,
                10 => p(0) - p(1),
                11 => 20.0 * (p(0) - p(1)),
                12 => BANDGAP,
                // 300 counts of the 1.1 V reference at 25 degrees
                15 => 0.322,
                _ => 0.0,
            };
            (v, reference)
        } else {
            let reference = match mux >> 6 {
                0 => self.volts[26],
                3 => BANDGAP,
                _ => self.vdd,
            };
            let v = match mux & 15 {
                k @ 0..=7 => self.volts[usize::from(m.adc[usize::from(k)])],
                8 => 0.314,
                14 => BANDGAP,
                _ => 0.0,
            };
            (v, reference)
        };
        (volts * 1024.0 / reference.max(1e-3)).clamp(0.0, 1023.0) as u16
    }

    fn eeprom_go(&mut self, v: u8) {
        let (cr, at) = (usize::from(self.map.eecr), usize::from(self.map.eeprom_addr));
        let cell = (usize::from(self.d[at]) | usize::from(self.d[at + 1]) << 8) % self.eeprom.len();
        let (busy, armed) = (self.d[cr] & 2 != 0, self.d[cr] & 4 != 0);
        self.d[cr] = v & 0x3c | if busy { 2 } else { 0 };
        if busy {
            return;
        }
        if v & 2 != 0 && armed {
            let data = self.d[usize::from(self.map.eedr)];
            self.eeprom[cell] = match v >> 4 & 3 {
                1 => 0xff,
                2 => self.eeprom[cell] & data,
                _ => data,
            };
            self.d[cr] = self.d[cr] & !4 | 2;
            // 3.4 ms
            self.at((self.clock() * 3.4e-3) as u64, Later::Eeprom);
        } else if v & 1 != 0 {
            self.d[usize::from(self.map.eedr)] = self.eeprom[cell];
        }
    }

    /// Starts the watchdog's time again, or ends it.
    fn watch(&mut self) {
        let w = self.io(self.map.wdt);
        if w & 0x48 == 0 {
            return self.drop_later(Later::Watchdog);
        }
        let steps = u32::from(w & 7 | w >> 2 & 8).min(9);
        self.at((self.clock() * 0.016 * f64::from(1u32 << steps)) as u64, Later::Watchdog);
    }

    fn finish(&mut self) {
        while let Some(k) = self.later.iter().position(|l| l.0 <= self.cycles) {
            let (_, what) = self.later.swap_remove(k);
            match what {
                Later::Spi => self.raise(0x4d, 0x80),
                Later::Uart => {
                    self.out.extend(self.sending.take());
                    if let Some(b) = self.waiting.take() {
                        self.sending = Some(b);
                        self.raise(0xc0, 0x20);
                        self.at(self.frame(), Later::Uart);
                    } else {
                        self.raise(0xc0, 0x40);
                    }
                }
                Later::Receive => {
                    if let Some(b) = self.typed.pop_front() {
                        self.d[0xc6] = b;
                        self.raise(0xc0, 0x80);
                    }
                }
                Later::Twi => {
                    let (status, data) = self.twi_next;
                    self.d[0xb9] = self.d[0xb9] & 3 | status;
                    if matches!(status, 0x50 | 0x58) {
                        self.d[0xbb] = data;
                    }
                    self.raise(0xbc, 0x80);
                }
                Later::Adc => {
                    let (m, v) = (self.map, self.sample());
                    let v = if self.io(m.admux) & 0x20 != 0 { v << 6 } else { v };
                    let low = usize::from(m.adcl);
                    [self.d[low], self.d[low + 1]] = v.to_le_bytes();
                    self.raise(m.adcsra, 0x10);
                    // free running: auto trigger on with source 0
                    let source = self.d[if m.tiny { 0x23 } else { 0x7b }] & 7;
                    if self.io(m.adcsra) & 0x20 != 0 && source == 0 {
                        self.convert();
                    } else {
                        self.d[usize::from(m.adcsra)] &= !0x40;
                    }
                }
                Later::Eeprom => {
                    self.d[usize::from(self.map.eecr)] &= !2;
                    self.look = true;
                }
                Later::Watchdog => {
                    let w = usize::from(self.map.wdt);
                    if self.d[w] & 0x40 != 0 {
                        // interrupt first; with WDE on, the next time-out resets (see `interrupt`)
                        self.raise(self.map.wdt, 0x80);
                        self.watch();
                    } else {
                        self.reset = true;
                    }
                }
            }
        }
        self.next = self.later.iter().map(|l| l.0).min().unwrap_or(NEVER);
    }

    // ------------------------------------------------------------------ interrupts

    /// The vector of the first interrupt that is due.
    fn due(&self) -> Option<usize> {
        self.map.irqs.iter().enumerate().position(|(k, q)| {
            // the external interrupts come first in the table
            let low = self.map.ext.get(k).is_some_and(|&(pin, (reg, shift), _)| self.io(reg) >> shift & 3 == 0 && !self.lines.high(pin));
            let up = low || if q.flag.0 == self.map.eecr { self.io(q.flag.0) & 2 == 0 } else { self.io(q.flag.0) & q.flag.1 != 0 };
            up && self.io(q.enable.0) & q.enable.1 != 0
        })
    }

    fn interrupt(&mut self) -> bool {
        let Some(k) = self.due() else {
            self.look = false;
            return false;
        };
        self.sleeping = false;
        if self.sreg & I == 0 {
            return false;
        }
        let q = &self.map.irqs[k];
        if q.clears {
            self.d[usize::from(q.flag.0)] &= !q.flag.1;
            if q.flag.0 == self.map.wdt && self.io(q.flag.0) & 8 != 0 {
                self.d[usize::from(q.flag.0)] &= !0x40;
            }
        }
        self.push_pc();
        self.sreg &= !I;
        self.pc = (k as u16 + 1) * if self.map.tiny { 1 } else { 2 };
        true
    }

    // ------------------------------------------------------------------ core

    fn sp(&self) -> u16 {
        u16::from_le_bytes([self.d[0x5d], self.d[0x5e]])
    }
    fn set_sp(&mut self, v: u16) {
        [self.d[0x5d], self.d[0x5e]] = v.to_le_bytes();
    }
    fn push(&mut self, v: u8) {
        let sp = self.sp();
        self.store(sp, v);
        self.set_sp(sp.wrapping_sub(1));
    }
    fn pop(&mut self) -> u8 {
        let sp = self.sp().wrapping_add(1);
        self.set_sp(sp);
        self.load(sp)
    }
    fn push_pc(&mut self) {
        let [lo, hi] = self.pc.to_le_bytes();
        self.push(lo);
        self.push(hi);
    }
    fn pop_pc(&mut self) {
        let hi = self.pop();
        let lo = self.pop();
        self.pc = u16::from_le_bytes([lo, hi]);
    }
    fn pair(&self, r: usize) -> u16 {
        u16::from_le_bytes([self.d[r], self.d[r + 1]])
    }
    fn set_pair(&mut self, r: usize, v: u16) {
        [self.d[r], self.d[r + 1]] = v.to_le_bytes();
    }
    fn word(&self, at: u16) -> u16 {
        self.flash[usize::from(at) % self.flash.len()]
    }
    fn lpm(&self, at: u16) -> u8 {
        self.word(at >> 1).to_le_bytes()[usize::from(at & 1)]
    }
    fn flags(&mut self, mask: u8, set: u8) {
        self.sreg = self.sreg & !mask | set;
    }
    /// N, Z and S for a result, with V given.
    fn nzs(r: u8, v: bool) -> u8 {
        let n = r & 0x80 != 0;
        u8::from(r == 0) * Z | u8::from(n) * N | u8::from(v) * V | u8::from(n != v) * S
    }
    fn add(&mut self, a: u8, b: u8, carry: bool) -> u8 {
        let c = carry && self.sreg & C != 0;
        let full = u16::from(a) + u16::from(b) + u16::from(c);
        let r = full as u8;
        let half = (a & 15) + (b & 15) + u8::from(c) > 15;
        self.flags(H | S | V | N | Z | C, Self::nzs(r, (a ^ r) & (b ^ r) & 0x80 != 0) | u8::from(half) * H | u8::from(full > 255) * C);
        r
    }
    /// `keep`: with the borrow, and Z only stays set.
    fn sub(&mut self, a: u8, b: u8, keep: bool) -> u8 {
        let c = keep && self.sreg & C != 0;
        let full = i16::from(a) - i16::from(b) - i16::from(c);
        let r = full as u8;
        let half = i16::from(a & 15) - i16::from(b & 15) - i16::from(c) < 0;
        let mut f = Self::nzs(r, (a ^ b) & (a ^ r) & 0x80 != 0) | u8::from(half) * H | u8::from(full < 0) * C;
        if keep && self.sreg & Z == 0 {
            f &= !Z;
        }
        self.flags(H | S | V | N | Z | C, f);
        r
    }
    fn logic(&mut self, r: u8) -> u8 {
        self.flags(S | V | N | Z, Self::nzs(r, false));
        r
    }
    /// The result of a right shift, with the bit that fell out.
    fn shifted(&mut self, r: u8, out: bool) -> u8 {
        let n = r & 0x80 != 0;
        self.flags(S | V | N | Z | C, Self::nzs(r, n != out) | u8::from(out) * C);
        r
    }
    fn product(&mut self, p: u16, fractional: bool) {
        self.flags(C, u8::from(p & 0x8000 != 0) * C);
        let p = if fractional { p << 1 } else { p };
        self.flags(Z, u8::from(p == 0) * Z);
        self.set_pair(0, p);
    }
    /// Over the next instruction. Cycles.
    fn skip(&mut self, yes: bool) -> u32 {
        if !yes {
            return 1;
        }
        let w = self.word(self.pc);
        let two = w & 0xfe0e == 0x940e || w & 0xfe0e == 0x940c || w & 0xfc0f == 0x9000;
        self.pc = self.pc.wrapping_add(1 + u16::from(two));
        2 + u32::from(two)
    }

    fn step(&mut self) -> u32 {
        let op = self.word(self.pc);
        self.pc = self.pc.wrapping_add(1);
        let d = usize::from(op >> 4 & 31);
        let r = usize::from(op & 15 | op >> 5 & 16);
        // the upper registers and an immediate
        let (hd, k) = (16 + usize::from(op >> 4 & 15), (op >> 4 & 0xf0 | op & 15) as u8);
        match op >> 12 {
            0 => match op >> 10 & 3 {
                0 => match op >> 8 & 3 {
                    0 => {
                        if op != 0 {
                            self.illegal(op);
                        }
                        1
                    }
                    1 => {
                        let v = self.pair(usize::from(op & 15) * 2);
                        self.set_pair(usize::from(op >> 4 & 15) * 2, v);
                        1
                    }
                    2 => {
                        let p = i16::from(self.d[hd] as i8) * i16::from(self.d[16 + usize::from(op & 15)] as i8);
                        self.product(p as u16, false);
                        2
                    }
                    _ => {
                        let (a, b) = (self.d[16 + usize::from(op >> 4 & 7)], self.d[16 + usize::from(op & 7)]);
                        let (sa, sb) = (i16::from(a as i8), i16::from(b as i8));
                        match (op >> 7 & 1, op >> 3 & 1) {
                            (0, 0) => self.product(sa.wrapping_mul(i16::from(b)) as u16, false),
                            (0, _) => self.product(u16::from(a) * u16::from(b), true),
                            (_, 0) => self.product((sa * sb) as u16, true),
                            _ => self.product(sa.wrapping_mul(i16::from(b)) as u16, true),
                        }
                        2
                    }
                },
                1 => {
                    self.sub(self.d[d], self.d[r], true);
                    1
                }
                2 => {
                    self.d[d] = self.sub(self.d[d], self.d[r], true);
                    1
                }
                _ => {
                    self.d[d] = self.add(self.d[d], self.d[r], false);
                    1
                }
            },
            1 => match op >> 10 & 3 {
                0 => self.skip(self.d[d] == self.d[r]),
                1 => {
                    self.sub(self.d[d], self.d[r], false);
                    1
                }
                2 => {
                    self.d[d] = self.sub(self.d[d], self.d[r], false);
                    1
                }
                _ => {
                    self.d[d] = self.add(self.d[d], self.d[r], true);
                    1
                }
            },
            2 => {
                let (a, b) = (self.d[d], self.d[r]);
                self.d[d] = match op >> 10 & 3 {
                    0 => self.logic(a & b),
                    1 => self.logic(a ^ b),
                    2 => self.logic(a | b),
                    _ => b,
                };
                1
            }
            3 => {
                self.sub(self.d[hd], k, false);
                1
            }
            4 => {
                self.d[hd] = self.sub(self.d[hd], k, true);
                1
            }
            5 => {
                self.d[hd] = self.sub(self.d[hd], k, false);
                1
            }
            6 => {
                self.d[hd] = self.logic(self.d[hd] | k);
                1
            }
            7 => {
                self.d[hd] = self.logic(self.d[hd] & k);
                1
            }
            8 | 10 => {
                let q = op >> 8 & 0x20 | op >> 7 & 0x18 | op & 7;
                let at = self.pair(if op & 8 != 0 { 28 } else { 30 }).wrapping_add(q);
                if op & 0x200 != 0 {
                    self.store(at, self.d[d]);
                } else {
                    self.d[d] = self.load(at);
                }
                2
            }
            9 => self.nine(op, d, r),
            11 => {
                let at = 0x20 + (op >> 5 & 0x30 | op & 15);
                if op & 0x800 != 0 {
                    self.store(at, self.d[d]);
                } else {
                    self.d[d] = self.load(at);
                }
                1
            }
            12 | 13 => {
                if op & 0x1000 != 0 {
                    self.push_pc();
                }
                self.pc = self.pc.wrapping_add(((op << 4) as i16 >> 4) as u16);
                2 + u32::from(op >> 12 & 1)
            }
            14 => {
                self.d[hd] = k;
                1
            }
            _ => {
                let mask = 1u8 << (op & 7);
                match op >> 9 & 7 {
                    n @ 0..=3 => {
                        if (self.sreg & mask != 0) != (n < 2) {
                            return 1;
                        }
                        self.pc = self.pc.wrapping_add(((op << 6) as i16 >> 9) as u16);
                        2
                    }
                    4 => {
                        self.d[d] = self.d[d] & !mask | if self.sreg & T != 0 { mask } else { 0 };
                        1
                    }
                    5 => {
                        self.flags(T, u8::from(self.d[d] & mask != 0) * T);
                        1
                    }
                    n => self.skip((self.d[d] & mask != 0) == (n == 7)),
                }
            }
        }
    }

    /// Loads, stores, one-operand instructions, jumps and bit access: 1001 xxxx xxxx xxxx.
    fn nine(&mut self, op: u16, d: usize, r: usize) -> u32 {
        match op >> 8 & 15 {
            0..=3 => {
                let write = op & 0x200 != 0;
                // the pointer register, and what happens to it before and after
                let (reg, before, after) = match op & 15 {
                    0 => {
                        let at = self.word(self.pc);
                        self.pc = self.pc.wrapping_add(1);
                        if write {
                            self.store(at, self.d[d]);
                        } else {
                            self.d[d] = self.load(at);
                        }
                        return 2;
                    }
                    n @ 4..=5 if !write => {
                        let z = self.pair(30);
                        self.d[d] = self.lpm(z);
                        if n == 5 {
                            self.set_pair(30, z.wrapping_add(1));
                        }
                        return 3;
                    }
                    15 => {
                        if write {
                            self.push(self.d[d]);
                        } else {
                            self.d[d] = self.pop();
                        }
                        return 2;
                    }
                    1 => (30, 0, 1),
                    2 => (30, 1, 0),
                    9 => (28, 0, 1),
                    10 => (28, 1, 0),
                    12 => (26, 0, 0),
                    13 => (26, 0, 1),
                    14 => (26, 1, 0),
                    _ => {
                        self.illegal(op);
                        return 1;
                    }
                };
                let at = self.pair(reg).wrapping_sub(before);
                let v = if write { self.d[d] } else { self.load(at) };
                self.set_pair(reg, at.wrapping_add(after));
                if write {
                    self.store(at, v);
                } else {
                    self.d[d] = v;
                }
                2
            }
            4 | 5 => self.one(op, d),
            n @ (6 | 7) => {
                let (reg, k) = (24 + usize::from(op >> 3 & 6), op >> 2 & 0x30 | op & 15);
                let a = self.pair(reg);
                let x = if n == 6 { a.wrapping_add(k) } else { a.wrapping_sub(k) };
                // up: overflow to negative, carry out of the top. Down: the other way round.
                let (over, carry) = if n == 6 { (x & !a, a & !x) } else { (a & !x, x & !a) };
                let (neg, over) = (x & 0x8000 != 0, over & 0x8000 != 0);
                self.flags(S | V | N | Z | C, u8::from(x == 0) * Z | u8::from(neg) * N | u8::from(over) * V | u8::from(neg != over) * S | u8::from(carry & 0x8000 != 0) * C);
                self.set_pair(reg, x);
                2
            }
            n @ 8..=11 => {
                let (at, mask) = (0x20 + (op >> 3 & 31), 1u8 << (op & 7));
                match n {
                    9 | 11 => {
                        let v = self.load(at);
                        self.skip((v & mask != 0) == (n == 11))
                    }
                    _ => {
                        let i = usize::from(at);
                        // a flag register and PINx take only the one bit, the others are read and written back
                        let v = match self.regs[i] {
                            Reg::Flags | Reg::Pin(_) => 0,
                            _ => self.d[i],
                        };
                        if n == 10 {
                            self.store(at, v | mask);
                        } else if !matches!(self.regs[i], Reg::Flags | Reg::Pin(_)) {
                            self.store(at, v & !mask);
                        }
                        2
                    }
                }
            }
            _ => {
                self.product(u16::from(self.d[d]) * u16::from(self.d[r]), false);
                2
            }
        }
    }

    fn one(&mut self, op: u16, d: usize) -> u32 {
        let a = self.d[d];
        self.d[d] = match op & 15 {
            0 => {
                let r = self.logic(!a);
                self.sreg |= C;
                r
            }
            1 => self.sub(0, a, false),
            2 => a.rotate_left(4),
            3 => {
                let r = a.wrapping_add(1);
                self.flags(S | V | N | Z, Self::nzs(r, r == 0x80));
                r
            }
            5 => self.shifted(a >> 1 | a & 0x80, a & 1 != 0),
            6 => self.shifted(a >> 1, a & 1 != 0),
            7 => self.shifted(a >> 1 | self.sreg << 7, a & 1 != 0),
            10 => {
                let r = a.wrapping_sub(1);
                self.flags(S | V | N | Z, Self::nzs(r, a == 0x80));
                r
            }
            8 => return self.control(op),
            9 if matches!(op, 0x9409 | 0x9509) => {
                if op == 0x9509 {
                    self.push_pc();
                }
                self.pc = self.pair(30);
                return 2 + u32::from(op == 0x9509);
            }
            12..=15 => {
                let to = self.word(self.pc);
                self.pc = self.pc.wrapping_add(1);
                if op & 2 != 0 {
                    self.push_pc();
                }
                self.pc = to;
                return 3 + u32::from(op & 2 != 0);
            }
            _ => {
                self.illegal(op);
                a
            }
        };
        1
    }

    fn control(&mut self, op: u16) -> u32 {
        if op & 0x100 == 0 {
            let mask = 1u8 << (op >> 4 & 7);
            if op & 0x80 == 0 {
                self.shadow = mask == I && self.sreg & I == 0;
                self.look |= mask == I;
                self.sreg |= mask;
            } else {
                self.sreg &= !mask;
            }
            return 1;
        }
        match op {
            0x9508 => {
                self.pop_pc();
                4
            }
            0x9518 => {
                self.pop_pc();
                self.sreg |= I;
                (self.shadow, self.look) = (true, true);
                4
            }
            0x9588 => {
                // SE is bit 0 of SMCR, or bit 5 of the ATtiny85's MCUCR
                self.sleeping = if self.map.tiny { self.io(0x55) & 0x20 != 0 } else { self.io(0x53) & 1 != 0 };
                self.look = true;
                1
            }
            0x95a8 => {
                self.watch();
                1
            }
            0x95c8 => {
                self.d[0] = self.lpm(self.pair(30));
                3
            }
            // BREAK without a debugger, and SPM outside a boot loader
            0x9598 | 0x95e8 => 1,
            _ => {
                self.illegal(op);
                1
            }
        }
    }

    fn illegal(&mut self, op: u16) {
        self.fault = Some(format!("The firmware ran into {op:#06x} at {:#06x}, which is not an instruction. Is it built for this chip?", u32::from(self.pc.wrapping_sub(1)) * 2));
    }

    /// Power-down stops the timers: every mode but idle and ADC noise reduction.
    fn deep(&self) -> bool {
        self.sleeping && if self.map.tiny { self.io(0x55) & 0x10 != 0 } else { self.io(0x53) >> 1 & 7 > 1 }
    }
}

fn registers(m: &Map) -> [Reg; 256] {
    let mut r = [Reg::Plain; 256];
    let mut set = |list: &[(u16, Reg)]| list.iter().for_each(|&(a, k)| r[usize::from(a)] = k);
    for &(a, first) in m.ports {
        set(&[(a, Reg::Pin(first)), (a + 1, Reg::Port), (a + 2, Reg::Port)]);
    }
    for &f in m.flags {
        set(&[(f, Reg::Flags)]);
    }
    set(&[(0x5f, Reg::Sreg), (0x55, Reg::Mcucr), (m.eecr, Reg::Eecr), (m.clkpr, Reg::Clkpr), (m.wdt, Reg::Wdt)]);
    set(&[(m.adcsra, Reg::Adcsra), (m.adcl, Reg::Adcl), (m.adcl + 1, Reg::Adcl)]);
    if m.tiny {
        set(&[(0x4a, Reg::TimerA(0)), (0x53, Reg::TimerB(0)), (0x52, Reg::Count(0)), (0x49, Reg::Cmp(0, 0)), (0x48, Reg::Cmp(0, 1))]);
        set(&[(0x4c, Reg::TimerA(1)), (0x50, Reg::TimerB(1)), (0x4f, Reg::Count(1)), (0x4e, Reg::Cmp(1, 0)), (0x4b, Reg::Cmp(1, 1)), (0x4d, Reg::Cmp(1, 2))]);
        set(&[(0x2d, Reg::Usicr), (0x2e, Reg::Usisr), (0x2f, Reg::Usidr), (0x47, Reg::Pllcsr), (0x28, Reg::Acsr)]);
    } else {
        set(&[(0x44, Reg::TimerA(0)), (0x45, Reg::TimerB(0)), (0x46, Reg::Count(0)), (0x47, Reg::Cmp(0, 0)), (0x48, Reg::Cmp(0, 1))]);
        set(&[(0x80, Reg::TimerA(1)), (0x81, Reg::TimerB(1)), (0x84, Reg::Count(1)), (0x86, Reg::Cmp(1, 2)), (0x88, Reg::Cmp(1, 0)), (0x8a, Reg::Cmp(1, 1))]);
        set(&[(0x85, Reg::High), (0x87, Reg::High), (0x89, Reg::High), (0x8b, Reg::High)]);
        set(&[(0xb0, Reg::TimerA(2)), (0xb1, Reg::TimerB(2)), (0xb2, Reg::Count(2)), (0xb3, Reg::Cmp(2, 0)), (0xb4, Reg::Cmp(2, 1))]);
        set(&[(0x4c, Reg::Port), (0x4d, Reg::Spsr), (0x4e, Reg::Spdr), (0xc0, Reg::Ucsra), (0xc1, Reg::Ucsrb), (0xc6, Reg::Udr), (0xbc, Reg::Twcr), (0x50, Reg::Acsr)]);
    }
    r
}

impl Mcu for Avr {
    fn restart(&mut self) -> Result<(), String> {
        self.fault = None;
        self.typed.clear();
        self.boot(1);
        Ok(())
    }
    fn reflash(&mut self) -> Result<(), String> {
        self.burn();
        self.eeprom.fill(0xff);
        self.restart()
    }
    fn plug_in(&mut self, sheet: &Sheet) {
        self.lines.plug_in(sheet);
        self.seen = self.lines.levels();
    }
    fn brown_out(&self) -> (f64, f64) {
        (1.8, 1.9)
    }
    fn thresholds(&self, vdd: f64) -> (f64, f64) {
        (0.3 * vdd, 0.6 * vdd)
    }
    fn reset_pin(&self) -> Option<u8> {
        Some(self.map.reset)
    }
    fn analog(&mut self, pin: u8, volts: f64, vdd: f64) {
        self.vdd = vdd;
        if let Some(v) = self.volts.get_mut(usize::from(pin)) {
            *v = volts;
        }
    }
    fn input(&mut self, pin: u8, level: Option<bool>) {
        self.lines.now = self.base;
        self.lines.give(pin, level);
        self.sense();
    }
    fn mode(&self, pin: u8) -> PinMode {
        let l = &self.lines;
        let (on, high, up) = (l.enabled >> pin & 1 != 0, l.output >> pin & 1 != 0, l.pulled >> pin & 1 != 0);
        if pin == self.map.reset {
            return PinMode::In { pull: 1 };
        }
        if !self.map.tiny {
            // the UART's and the I2C controller's pins do not follow PORTx
            if pin == 17 && self.io(0xc1) & 8 != 0 {
                return PinMode::Out { high: true };
            }
            if matches!(pin, 12 | 13) && self.io(0xbc) & 4 != 0 {
                return PinMode::OpenDrain { high: true };
            }
            if matches!(pin, 3 | 5) && on && self.io(0x4c) & 0x50 == 0x50 {
                return PinMode::Bus;
            }
        }
        if !on {
            return PinMode::In { pull: i8::from(up) };
        }
        // PWM stands still with the timers
        let pwm = self.timers.iter().find_map(|t| (0..2).find_map(|c| if t.pins[c] == pin { t.output(c, self.clock()) } else { None }));
        match pwm {
            Some((_, d)) if d <= 0.0 || d >= 1.0 => PinMode::Out { high: d >= 1.0 },
            Some((hz, duty)) => PinMode::Pwm { hz, duty },
            None => match self.lines.beat(pin, self.base) {
                Some((period, duty)) => PinMode::Pwm { hz: self.hz / period, duty },
                None => PinMode::Out { high },
            },
        }
    }
    fn run(&mut self, seconds: f64) -> Result<u32, String> {
        let end = self.base + (seconds * self.hz).round() as u64;
        let mut resets = 0;
        while self.base < end {
            if self.look && !self.shadow && (self.sreg & I != 0 || self.sleeping) && self.interrupt() {
                self.pass(4);
            }
            self.shadow = false;
            let n = if self.sleeping { 1 } else { self.step() };
            self.pass(n);
            if let Some(f) = self.fault.take() {
                return Err(f);
            }
            if self.reset {
                self.boot(8);
                resets += 1;
            }
        }
        Ok(resets)
    }
    fn seconds(&self) -> f64 {
        self.base as f64 / self.hz
    }
    fn type_text(&mut self, _uart0: bool, text: &str) {
        self.typed.extend(text.bytes());
        self.receive();
    }
    fn text(&mut self) -> [Vec<u8>; 2] {
        [Vec::new(), std::mem::take(&mut self.out)]
    }
    fn i2c(&self) -> Vec<(u8, u8)> {
        if !self.map.tiny && self.io(0xbc) & 4 != 0 {
            vec![(12, 13)]
        } else {
            Vec::new()
        }
    }
}

impl Avr {
    /// `n` CPU cycles pass.
    fn pass(&mut self, n: u32) {
        self.cycles += u64::from(n);
        self.base += u64::from(n) << (self.io(self.map.clkpr) & 15).min(8);
        if !self.deep() {
            let pll = (64e6 / self.hz) as u32;
            for t in &mut self.timers {
                let f = t.advance(n, if t.pll { pll } else { 1 });
                if f != 0 {
                    self.d[usize::from(t.tifr)] |= f;
                    self.look = true;
                }
            }
        }
        if self.cycles >= self.next {
            self.finish();
        }
    }
}
