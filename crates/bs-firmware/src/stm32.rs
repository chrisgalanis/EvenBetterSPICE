//! STM32F103C8: the Cortex-M3 of `thumb.rs` with the memories and peripherals around it (reference manual RM0008). The crystal on
//! PD0 and PD1 is 8 MHz, as on every small board with this chip.
//!
//! Pins: port A is 0 to 15, port B 16 to 31, port C 32 to 47, PD0 48, PD1 49, NRST 50.
use crate::lines::{Lines, RHYTHM_S};
use crate::screen::Sheet;
use crate::thumb::{Bus, Cpu, Trap};
use crate::{hex, Mcu, PinMode};
use std::collections::{HashMap, VecDeque};

const NEVER: u64 = u64::MAX;
const FLASH: u32 = 0x0800_0000;
/// The data sheet promises 64 KB and the size register says so, but the chips have 128, and Arduino's EEPROM library uses the end.
const FLASH_BYTES: usize = 128 << 10;
const RAM: u32 = 0x2000_0000;
const RAM_BYTES: usize = 20 << 10;
const NRST: u8 = 50;
const CRYSTAL_HZ: f64 = 8e6;
const LSI_HZ: f64 = 40e3;
/// Where bootloaders of small boards put the program.
const STARTS: [usize; 5] = [0, 0x800, 0x1000, 0x2000, 0x5000];

const fn pa(n: u8) -> u8 {
    n
}
const fn pb(n: u8) -> u8 {
    16 + n
}

fn after(now: u64, cycles: f64) -> u64 {
    now + (cycles as u64).max(1)
}

// ---------------------------------------------------------------------- timers

const CR1: usize = 0;
const SMCR: usize = 2;
const DIER: usize = 3;
const SR: usize = 4;
const EGR: usize = 5;
const CCMR: usize = 6;
const CCER: usize = 8;
const CNT: usize = 9;
const PSC: usize = 10;
const ARR: usize = 11;
const RCR: usize = 12;
const CCR: usize = 13;
const BDTR: usize = 17;

/// TIM1 to TIM4. `pos` counts ticks through one period: 0 to ARR, and back for the centre-aligned modes.
#[derive(Default)]
struct Timer {
    r: [u32; 20],
    pos: u64,
    /// cycle at which `pos` was right
    at: u64,
    psc: u32,
    arr: u32,
    repeat: u32,
    /// CPU cycles of one clock of the timer
    clock: u64,
}

impl Timer {
    fn new(clock: u64) -> Timer {
        let mut t = Timer { arr: 0xffff, clock, ..Default::default() };
        t.r[ARR] = 0xffff;
        t
    }
    fn centred(&self) -> bool {
        self.r[CR1] & 0x60 != 0
    }
    fn runs(&self) -> bool {
        // in the encoder modes the pins clock it
        self.r[CR1] & 1 != 0 && self.arr != 0 && !matches!(self.r[SMCR] & 7, 1..=3)
    }
    fn period(&self) -> u64 {
        if self.centred() {
            2 * u64::from(self.arr)
        } else {
            u64::from(self.arr) + 1
        }
    }
    fn unit(&self) -> u64 {
        self.clock * (u64::from(self.psc) + 1)
    }
    fn count(&self) -> u32 {
        let (p, top) = (self.pos, u64::from(self.arr));
        (if self.centred() && p > top { 2 * top - p } else if !self.centred() && self.r[CR1] & 0x10 != 0 { top.saturating_sub(p) } else { p }) as u32
    }
    fn set_count(&mut self, v: u32) {
        let v = v & 0xffff;
        self.pos = u64::from(if !self.centred() && self.r[CR1] & 0x10 != 0 { self.arr.saturating_sub(v) } else { v });
    }
    /// The mode bits of channel `c`: CCxS in the lowest two, OCxM in bits 4 to 6.
    fn channel(&self, c: usize) -> u32 {
        self.r[CCMR + c / 2] >> (8 * (c & 1)) & 0xff
    }
    /// Ticks until compare `c` matches next.
    fn until(&self, c: usize) -> Option<u64> {
        let (v, top, p) = (u64::from(self.r[CCR + c]), u64::from(self.arr), self.period());
        if v > top || self.channel(c) & 3 != 0 {
            return None;
        }
        let wait = |at: u64| (at + p - self.pos % p - 1) % p + 1;
        Some(if self.centred() { wait(v).min(wait((p - v) % p)) } else if self.r[CR1] & 0x10 != 0 { wait(top - v) } else { wait(v) })
    }
    fn update(&mut self) {
        (self.psc, self.arr) = (self.r[PSC], self.r[ARR]);
    }
    /// Counts on to cycle `now`.
    fn sync(&mut self, now: u64) {
        if !self.runs() {
            self.at = now;
            return;
        }
        let ticks = (now - self.at) / self.unit();
        if ticks == 0 {
            return;
        }
        self.at += ticks * self.unit();
        for c in 0..4 {
            if self.until(c).is_some_and(|d| d <= ticks) {
                self.r[SR] |= 2 << c;
            }
        }
        let p = self.period();
        let wraps = (self.pos + ticks) / p;
        self.pos = (self.pos + ticks) % p;
        if wraps > 0 && self.r[CR1] & 2 == 0 {
            let due = wraps > u64::from(self.repeat);
            self.repeat = if due { self.r[RCR] } else { self.repeat - wraps as u32 };
            if due {
                self.r[SR] |= 1;
                self.update();
                if self.r[CR1] & 8 != 0 {
                    self.r[CR1] &= !1;
                    self.pos = 0;
                }
            }
        }
    }
    /// Cycle of the next interrupt.
    fn next(&self) -> u64 {
        if !self.runs() || self.r[DIER] & 0x1f == 0 {
            return NEVER;
        }
        let mut d = if self.r[DIER] & 1 != 0 { Some(self.period() - self.pos % self.period()) } else { None };
        for c in 0..4 {
            if self.r[DIER] >> (c + 1) & 1 != 0 {
                d = [d, self.until(c)].into_iter().flatten().min();
            }
        }
        d.map_or(NEVER, |d| self.at + d * self.unit())
    }
    /// What the timer puts on the pin of channel `c`, or on that of its complement. `None`: the channel is off.
    fn output(&self, c: usize, complement: bool, hz: f64) -> Option<PinMode> {
        let on = self.r[CCER] >> (4 * c) & 15;
        if on & (if complement { 4 } else { 1 }) == 0 || self.channel(c) & 3 != 0 {
            return None;
        }
        let top = f64::from(self.arr) + if self.centred() { 0.0 } else { 1.0 };
        let share = (f64::from(self.r[CCR + c]) / top.max(1.0)).min(1.0);
        let (mut duty, mut slower) = (share, 1.0);
        match self.channel(c) >> 4 & 7 {
            3 => (duty, slower) = (0.5, 2.0),
            5 => duty = 1.0,
            6 => {}
            7 => duty = 1.0 - share,
            _ => duty = 0.0,
        }
        if self.r[CR1] & 1 == 0 && duty > 0.0 && duty < 1.0 {
            duty = f64::from(duty > 0.5);
        }
        if complement != (on & (if complement { 8 } else { 2 }) != 0) {
            duty = 1.0 - duty;
        }
        Some(if duty <= 0.0 || duty >= 1.0 { PinMode::Out { high: duty >= 1.0 } } else { PinMode::Pwm { hz: hz / (self.unit() * self.period()) as f64 / slower, duty } })
    }
}

// ---------------------------------------------------------------------- serial buses

struct Uart {
    sr: u32,
    brr: u32,
    cr: [u32; 4],
    sending: Option<u8>,
    waiting: Option<u8>,
    due: u64,
    got: u8,
    typed: VecDeque<u8>,
    next_in: u64,
}

impl Uart {
    fn new() -> Uart {
        Uart { sr: 0xc0, brr: 0, cr: [0; 4], sending: None, waiting: None, due: NEVER, got: 0, typed: VecDeque::new(), next_in: NEVER }
    }
    fn byte_time(&self, clock: u64) -> f64 {
        (clock * 10 * u64::from(self.brr.max(16))) as f64
    }
}

#[derive(Default)]
struct Spi {
    cr1: u32,
    cr2: u32,
    rx: u16,
    rxne: bool,
    overrun: bool,
    sending: Option<u16>,
    waiting: Option<u16>,
    due: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Turn {
    /// nothing moves
    Rest,
    Start,
    Address(u8),
    Send(u8),
    Receive,
    Stop,
}

struct I2c {
    cr1: u32,
    cr2: u32,
    oar: [u32; 2],
    dr: u8,
    sr1: u32,
    sr2: u32,
    ccr: u32,
    trise: u32,
    turn: Turn,
    due: u64,
    waiting: Option<u8>,
    /// byte that came while the last one was not read
    behind: Option<u8>,
    /// SR1 was read: the next access clears SB or ADDR
    armed: bool,
    /// the last byte was not acknowledged: no more come
    ended: bool,
    received: u32,
}

impl I2c {
    fn new() -> I2c {
        I2c { cr1: 0, cr2: 0, oar: [0; 2], dr: 0, sr1: 0, sr2: 0, ccr: 0, trise: 2, turn: Turn::Rest, due: NEVER, waiting: None, behind: None, armed: false, ended: false, received: 0 }
    }
}

const SB: u32 = 1;
const ADDR: u32 = 2;
const BTF: u32 = 4;
const RXNE: u32 = 0x40;
const TXE: u32 = 0x80;
const AF: u32 = 0x400;
const START: u32 = 0x100;
const STOP: u32 = 0x200;
const ACK: u32 = 0x400;

#[derive(Default)]
struct Adc {
    r: [u32; 20],
    /// conversions of the sequence that are left, and the place in it
    left: u32,
    place: u32,
    due: u64,
}

#[derive(Clone, Copy, Default)]
struct Dma {
    ccr: u32,
    left: u32,
    start: u32,
    par: u32,
    mar: u32,
    done: u32,
}

// ---------------------------------------------------------------------- the chip around the core

struct Soc {
    flash: Vec<u8>,
    ram: Vec<u8>,
    lines: Lines,
    seen: u64,
    volts: [f64; 64],
    vdd: f64,
    now: u64,
    next: u64,
    /// an interrupt, a DMA request or `next` may have changed
    stir: bool,
    /// the clocks changed
    rate: bool,
    hclk: f64,
    /// CPU cycles of one clock of APB1 and APB2
    apb: [u64; 2],
    rcc: [u32; 16],
    /// CRL, CRH and ODR of each port
    cr: [[u32; 2]; 5],
    odr: [u16; 5],
    afio: [u32; 8],
    /// IMR, EMR, RTSR, FTSR, SWIER, PR
    exti: [u32; 6],
    tims: [Timer; 4],
    uarts: [Uart; 3],
    out: Vec<u8>,
    spis: [Spi; 2],
    i2cs: [I2c; 2],
    adcs: [Adc; 2],
    dma: [Dma; 7],
    dma_isr: u32,
    /// unlock steps of the flash, its SR, CR, AR and ACR
    unlock: u8,
    fl: [u32; 4],
    /// prescaler, reload, unlocked
    dog: (u32, u32, bool),
    bites: u64,
    bitten: bool,
    rtc: [u32; 4],
    /// RTC counter, the cycle it is from, prescaler, flags and enables, alarm
    clock: (u32, u64, u32, u32, u32),
    crc: u32,
    /// registers of everything else
    rest: HashMap<u32, u32>,
}

impl Soc {
    fn new(flash: Vec<u8>) -> Soc {
        Soc {
            flash,
            ram: vec![0; RAM_BYTES],
            lines: Lines::default(),
            seen: 0,
            volts: [0.0; 64],
            vdd: 3.3,
            now: 0,
            next: NEVER,
            stir: true,
            rate: true,
            hclk: 8e6,
            apb: [1, 1],
            rcc: [0; 16],
            cr: [[0x4444_4444; 2]; 5],
            odr: [0; 5],
            afio: [0; 8],
            exti: [0; 6],
            tims: [1, 1, 1, 1].map(Timer::new),
            uarts: [0; 3].map(|_| Uart::new()),
            out: Vec::new(),
            spis: [0; 2].map(|_| Spi { due: NEVER, ..Default::default() }),
            i2cs: [I2c::new(), I2c::new()],
            adcs: [0; 2].map(|_| Adc { due: NEVER, ..Default::default() }),
            dma: Default::default(),
            dma_isr: 0,
            unlock: 0,
            fl: [0, 0x80, 0, 0x10],
            dog: (0, 0xfff, false),
            bites: NEVER,
            bitten: false,
            rtc: [0; 4],
            clock: (0, 0, 0x8000, 0x20, u32::MAX),
            crc: u32::MAX,
            rest: HashMap::new(),
        }
    }

    /// After a reset. `why`: the flags of RCC_CSR.
    fn reset(&mut self, why: u32) {
        let flash = std::mem::take(&mut self.flash);
        let lines = std::mem::take(&mut self.lines);
        let (volts, vdd, now, out) = (self.volts, self.vdd, self.now, std::mem::take(&mut self.out));
        let typed = std::mem::take(&mut self.uarts[0].typed);
        *self = Soc { lines, volts, vdd, now, out, ..Soc::new(flash) };
        self.uarts[0].typed = typed;
        self.rcc[0] = 0x83;
        self.rcc[5] = 0x14;
        self.rcc[9] = why;
        self.lines.release();
        self.seen = self.lines.levels();
        for t in &mut self.tims {
            t.at = now;
        }
        self.clock.1 = now;
        for p in 0..4 {
            self.drive(p);
        }
    }

    // ------------------------------------------------------------------ clocks

    fn clocks(&mut self) {
        let c = self.rcc[1];
        let sys = match c & 3 {
            1 => CRYSTAL_HZ,
            2 => {
                let from = match c >> 16 & 3 {
                    0 | 2 => 4e6,
                    1 => CRYSTAL_HZ,
                    _ => CRYSTAL_HZ / 2.0,
                };
                from * f64::from(((c >> 18 & 15) + 2).min(16))
            }
            _ => 8e6,
        };
        let h = c >> 4 & 15;
        self.hclk = sys / if h < 8 { 1.0 } else { [2.0, 4.0, 8.0, 16.0, 64.0, 128.0, 256.0, 512.0][h as usize - 8] };
        let apb = |bits: u32| if bits < 4 { 1 } else { 2u64 << (bits - 4) };
        self.apb = [apb(c >> 8 & 7), apb(c >> 11 & 7)];
        for (i, t) in self.tims.iter_mut().enumerate() {
            t.sync(self.now);
            // behind a divided bus the timers get twice the bus clock
            t.clock = (self.apb[usize::from(i == 0)] / 2).max(1);
        }
        self.rate = true;
        self.stir = true;
    }
    fn rcc_write(&mut self, k: usize, v: u32) {
        self.rcc[k] = v;
        match k {
            0 => {
                // an oscillator that is on is ready
                let ready = (v & 0x0101_0001) << 1;
                self.rcc[0] = v & 0x010d_00f9 | ready;
            }
            1 => {
                let usable = [true, self.rcc[0] & 0x2_0000 != 0, self.rcc[0] & 0x200_0000 != 0, false][(v & 3) as usize];
                let sw = if usable { v & 3 } else { self.rcc[1] >> 2 & 3 };
                self.rcc[1] = v & !15 | sw | sw << 2;
                self.clocks();
                // SW is what the firmware wrote
                self.rcc[1] = self.rcc[1] & !3 | v & 3;
            }
            2 => self.rcc[2] = v & 0x1f00,
            8 => self.rcc[8] = v & 0x8305 | (v & 1) << 1,
            9 => self.rcc[9] = if v & 1 << 24 != 0 { 0 } else { v & 0xfc00_0000 } | v & 1 | (v & 1) << 1,
            // peripherals in reset
            3 | 4 => {
                let has = |b: u32| v >> b & 1 != 0;
                let fresh = |s: &mut Soc, i: usize| {
                    let t = Timer::new(s.tims[i].clock);
                    s.tims[i] = Timer { at: s.now, ..t };
                };
                if k == 3 {
                    if has(11) {
                        fresh(self, 0);
                    }
                    if has(12) {
                        self.spis[0] = Spi { due: NEVER, ..Default::default() };
                    }
                    for (i, b) in [9, 10].into_iter().enumerate() {
                        if has(b) {
                            self.adcs[i] = Adc { due: NEVER, ..Default::default() };
                        }
                    }
                } else {
                    (0..3).filter(|&b| has(b)).for_each(|b| fresh(self, b as usize + 1));
                    if has(14) {
                        self.spis[1] = Spi { due: NEVER, ..Default::default() };
                    }
                    for i in 0..2 {
                        if has(21 + i) {
                            self.i2cs[i as usize] = I2c::new();
                        }
                    }
                }
                for (i, (reg, b)) in [(3, 14), (4, 17), (4, 18)].into_iter().enumerate() {
                    if k == reg && has(b) {
                        let typed = std::mem::take(&mut self.uarts[i].typed);
                        self.uarts[i] = Uart { typed, ..Uart::new() };
                    }
                }
                self.stir = true;
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ pins

    /// The four bits that set a pin up: MODE, then CNF.
    fn setup(&self, pin: u8) -> u32 {
        let n = u32::from(pin & 15);
        self.cr[usize::from(pin >> 4)][(n >> 3) as usize] >> (4 * (n & 7)) & 15
    }
    /// The debug port has PA13 to PA15, PB3 and PB4 until the firmware takes them.
    fn debug_pins(&self) -> u64 {
        let swd = 1 << pa(13) | 1 << pa(14);
        let jtag = 1 << pa(15) | 1 << pb(3) | 1 << pb(4);
        match self.afio[1] >> 24 & 7 {
            0 | 1 => swd | jtag,
            2 => swd,
            _ => 0,
        }
    }
    /// Puts port `p` on its lines.
    fn drive(&mut self, p: usize) {
        let odr = self.odr[p];
        let (mut on, mut up, mut digital) = (0u64, 0u64, 0u64);
        for n in 0..16 {
            let s = self.cr[p][n >> 3] >> (4 * (n & 7)) & 15;
            let high = odr >> n & 1;
            let b = 1u64 << n;
            match (s & 3, s >> 2) {
                (0, 2) if high != 0 => up |= b,
                (1..=3, 0) => on |= b,
                (1..=3, 1) if high == 0 => on |= b,
                _ => {}
            }
            if s & 3 != 0 && s >> 2 >= 2 {
                digital |= b;
            }
        }
        let (at, taken) = (16 * p, self.debug_pins());
        let mask = 0xffffu64 << at;
        let l = &mut self.lines;
        l.enabled = l.enabled & !mask | on << at & !taken;
        l.pulled = l.pulled & !mask | up << at & !taken;
        l.output = l.output & !mask | u64::from(odr) << at;
        l.owned = l.owned & !mask | digital << at;
        l.now = self.now;
        l.settle();
        self.sense();
    }
    /// Levels changed: external interrupts, captures, encoders.
    fn sense(&mut self) {
        let now = self.lines.levels();
        let diff = now ^ self.seen;
        if diff == 0 {
            return;
        }
        self.seen = now;
        for n in 0..16 {
            let port = self.afio[2 + n / 4] >> (4 * (n & 3)) & 15;
            let pin = 16 * port as usize + n;
            if pin < 64 && diff >> pin & 1 != 0 {
                let sel = if now >> pin & 1 != 0 { self.exti[2] } else { self.exti[3] };
                if sel >> n & 1 != 0 && (self.exti[0] | self.exti[1]) >> n & 1 != 0 {
                    self.exti[5] |= 1 << n;
                    self.stir = true;
                }
            }
        }
        for i in 0..4 {
            if self.tims[i].r[CR1] & 1 == 0 {
                continue;
            }
            for c in 0..4 {
                let Some(pin) = self.timer_pin(i, c) else { continue };
                if diff >> pin & 1 != 0 {
                    self.capture(i, c, now >> pin & 1 != 0);
                }
            }
        }
    }
    /// The pin of channel `c` of TIM(i+1) with the remapping of AFIO.
    fn timer_pin(&self, i: usize, c: usize) -> Option<u8> {
        let m = self.afio[1];
        match i {
            0 => (m >> 6 & 3 != 3).then_some(pa(8 + c as u8)),
            1 => Some(match (m >> 8 & 3, c) {
                (1 | 3, 0) => pa(15),
                (1 | 3, 1) => pb(3),
                (2 | 3, 2) => pb(10),
                (2 | 3, 3) => pb(11),
                _ => pa(c as u8),
            }),
            2 => match (m >> 10 & 3, c) {
                (3, _) => Some(32 + 6 + c as u8),
                (2, 0 | 1) => Some(pb(4 + c as u8)),
                (_, 0 | 1) => Some(pa(6 + c as u8)),
                _ => Some(pb(c as u8 - 2)),
            },
            _ => Some(pb(6 + c as u8)),
        }
    }
    fn complement_pin(&self, c: usize) -> Option<u8> {
        match self.afio[1] >> 6 & 3 {
            0 => [pb(13), pb(14), pb(15)].get(c).copied(),
            1 => [pa(7), pb(0), pb(1)].get(c).copied(),
            _ => None,
        }
    }
    fn capture(&mut self, i: usize, input: usize, high: bool) {
        let (now, pins) = (self.now, [self.timer_pin(i, 0), self.timer_pin(i, 1)]);
        let levels = self.seen;
        let t = &mut self.tims[i];
        let mode = t.r[SMCR] & 7;
        if let (1..=3, 0 | 1, [Some(a), Some(b)]) = (mode, input, pins) {
            // mode 1 counts the edges of the second input, 2 those of the first, 3 both
            if mode == 3 || mode == 2 && input == 0 || mode == 1 && input == 1 {
                let inverted = (t.r[CCER] >> 1 ^ t.r[CCER] >> 5) & 1 != 0;
                let same = (levels >> a & 1) == (levels >> b & 1);
                let up = (same != (input == 0)) != inverted;
                let n = u64::from(t.arr) + 1;
                t.pos = if up { (t.pos + 1) % n } else { (t.pos + n - 1) % n };
            }
        }
        t.sync(now);
        for c in 0..4 {
            let from = match t.channel(c) & 3 {
                1 => c,
                2 => c ^ 1,
                _ => continue,
            };
            let e = t.r[CCER] >> (4 * c) & 3;
            if from == input && e & 1 != 0 && high != (e & 2 != 0) {
                t.r[SR] |= if t.r[SR] >> (c + 1) & 1 != 0 { 0x200 << c } else { 0 } | 2 << c;
                t.r[CCR + c] = t.count();
                self.stir = true;
            }
        }
    }
    /// SCK, MISO, MOSI
    fn spi_pins(&self, i: usize) -> [u8; 3] {
        match (i, self.afio[1] & 1) {
            (0, 0) => [pa(5), pa(6), pa(7)],
            (0, _) => [pb(3), pb(4), pb(5)],
            _ => [pb(13), pb(14), pb(15)],
        }
    }
    /// SDA, SCL
    fn i2c_pins(&self, i: usize) -> (u8, u8) {
        match (i, self.afio[1] & 2) {
            (0, 0) => (pb(7), pb(6)),
            (0, _) => (pb(9), pb(8)),
            _ => (pb(11), pb(10)),
        }
    }
    fn tx_pin(&self, i: usize) -> u8 {
        match i {
            0 if self.afio[1] & 4 != 0 => pb(6),
            0 => pa(9),
            1 => pa(2),
            _ if self.afio[1] >> 4 & 3 == 1 => 32 + 10,
            _ => pb(10),
        }
    }

    // ------------------------------------------------------------------ what takes time

    /// Everything that is due at `now`.
    fn events(&mut self) {
        let now = self.now;
        self.stir = true;
        self.lines.now = now;
        for t in &mut self.tims {
            if t.next() <= now {
                t.sync(now);
            }
        }
        for i in 0..3 {
            let clock = self.apb[usize::from(i == 0)];
            let u = &mut self.uarts[i];
            if u.due <= now {
                self.out.extend(u.sending.take());
                u.sending = u.waiting.take();
                u.sr |= 0x80;
                u.due = if u.sending.is_some() { after(now, u.byte_time(clock)) } else { NEVER };
                if u.sending.is_none() {
                    u.sr |= 0x40;
                }
            }
            if u.next_in <= now {
                u.next_in = NEVER;
                if let (true, Some(b)) = (u.cr[1] & 4 != 0, u.typed.front().copied()) {
                    // the host does not type over what the firmware has not read yet
                    if u.sr & 0x20 == 0 {
                        u.typed.pop_front();
                        (u.got, u.sr) = (b, u.sr | 0x20);
                    }
                    u.next_in = if u.typed.is_empty() { NEVER } else { after(now, u.byte_time(clock)) };
                }
            }
        }
        for i in 0..2 {
            if self.spis[i].due <= now {
                self.spi_done(i);
            }
            if self.i2cs[i].due <= now {
                self.i2c_done(i);
            }
            if self.adcs[i].due <= now {
                self.adc_done(i);
            }
        }
        if self.bites <= now {
            self.bitten = true;
            self.bites = NEVER;
        }
        self.sense();
    }
    fn schedule(&mut self) {
        let mut n = self.bites.min(self.rtc_next());
        for t in &self.tims {
            n = n.min(t.next());
        }
        for u in &self.uarts {
            n = n.min(u.due).min(u.next_in);
        }
        for i in 0..2 {
            n = n.min(self.spis[i].due).min(self.i2cs[i].due).min(self.adcs[i].due);
        }
        self.next = n;
    }

    fn type_in(&mut self) {
        for (i, u) in self.uarts.iter_mut().enumerate() {
            if u.next_in == NEVER && !u.typed.is_empty() && u.cr[1] & 0x2004 == 0x2004 {
                u.next_in = after(self.now, u.byte_time(self.apb[usize::from(i == 0)]));
                self.stir = true;
            }
        }
    }

    fn spi_go(&mut self, i: usize) {
        let s = &mut self.spis[i];
        if s.sending.is_none() && s.cr1 & 0x40 != 0 {
            s.sending = s.waiting.take();
            if s.sending.is_some() {
                let bits = if s.cr1 & 0x800 != 0 { 16 } else { 8 };
                s.due = after(self.now, (bits * (2 << (s.cr1 >> 3 & 7)) * self.apb[1 - i]) as f64);
            }
        }
    }
    fn spi_done(&mut self, i: usize) {
        let [clk, miso, mosi] = self.spi_pins(i);
        let s = &mut self.spis[i];
        s.due = NEVER;
        let Some(v) = s.sending.take() else { return };
        // a pin the firmware did not give to the SPI carries nothing
        let af = |soc: &Soc, p: u8| if soc.setup(p) & 3 != 0 && soc.setup(p) >> 2 >= 2 && soc.debug_pins() >> p & 1 == 0 { 1u64 << p } else { 0 };
        let wide = s.cr1 & 0x800 != 0;
        let lsb = s.cr1 & 0x80 != 0;
        let (c, m) = (af(self, clk), af(self, mosi));
        let turn = |b: u8| if lsb { b.reverse_bits() } else { b };
        let mut one = |b: u8| if c == 0 { 0xff } else { turn(self.lines.spi_byte(c, m, Some(miso), turn(b))) };
        let got = if wide { u16::from(one((v >> 8) as u8)) << 8 | u16::from(one(v as u8)) } else { u16::from(one(v as u8)) };
        let s = &mut self.spis[i];
        s.overrun |= s.rxne;
        if !s.rxne {
            s.rx = got;
        }
        s.rxne = true;
        self.spi_go(i);
    }

    fn i2c_bit(&self, i: usize) -> f64 {
        let c = &self.i2cs[i];
        let n = u64::from(c.ccr & 0xfff).max(1) * if c.ccr & 0x8000 == 0 { 2 } else if c.ccr & 0x4000 == 0 { 3 } else { 25 };
        (n * self.apb[0]) as f64
    }
    /// Starts what the registers ask for, when nothing moves.
    fn i2c_go(&mut self, i: usize) {
        let (bit, now) = (self.i2c_bit(i), self.now);
        let c = &mut self.i2cs[i];
        if c.turn != Turn::Rest || c.cr1 & 1 == 0 {
            return;
        }
        let master = c.sr2 & 1 != 0;
        let waits = c.sr1 & (SB | ADDR) != 0;
        let sends = c.sr2 & 4 != 0;
        if let (true, false, Some(b)) = (master && sends, waits, c.waiting) {
            c.waiting = None;
            c.sr1 |= TXE;
            (c.turn, c.due) = (Turn::Send(b), after(now, 9.0 * bit));
        } else if c.cr1 & STOP != 0 && master && !waits {
            (c.turn, c.due) = (Turn::Stop, after(now, bit));
        } else if c.cr1 & START != 0 && !waits {
            (c.turn, c.due) = (Turn::Start, after(now, bit));
        } else if master && !sends && !waits && !c.ended && c.behind.is_none() && c.sr2 & 0x100 != 0 {
            (c.turn, c.due) = (Turn::Receive, after(now, 9.0 * bit));
        }
        self.stir = true;
    }
    fn i2c_done(&mut self, i: usize) {
        let (sda, scl) = self.i2c_pins(i);
        let wired = |s: &Soc, p: u8| s.setup(p) >> 2 == 3 && s.setup(p) & 3 != 0;
        let wired = wired(self, sda) && wired(self, scl);
        let l = &mut self.lines;
        let c = &mut self.i2cs[i];
        c.due = NEVER;
        match std::mem::replace(&mut c.turn, Turn::Rest) {
            Turn::Rest => {}
            Turn::Start => {
                c.cr1 &= !START;
                c.sr1 = c.sr1 & !(TXE | BTF) | SB;
                // bit 8 here (the PEC in SR2) says that a receiver was addressed
                c.sr2 = c.sr2 & !0x104 | 3;
                (c.ended, c.received, c.waiting) = (false, 0, None);
            }
            Turn::Address(a) => {
                if wired && l.i2c_address(sda, scl, a) {
                    c.sr1 |= ADDR | if a & 1 == 0 { TXE } else { 0 };
                    c.sr2 |= if a & 1 == 0 { 4 } else { 0x100 };
                } else {
                    c.sr1 |= AF;
                }
            }
            Turn::Send(b) => {
                if !l.i2c_write(b) {
                    c.sr1 |= AF;
                    c.waiting = None;
                } else if c.waiting.is_none() {
                    c.sr1 |= BTF;
                }
            }
            Turn::Receive => {
                let b = l.i2c_read();
                c.received += 1;
                let ack = c.cr1 & ACK != 0 || c.cr1 & 0x800 != 0 && c.received == 1;
                c.ended = !ack;
                if c.sr1 & RXNE != 0 {
                    c.behind = Some(b);
                    c.sr1 |= BTF;
                } else {
                    c.dr = b;
                    c.sr1 |= RXNE;
                }
            }
            Turn::Stop => {
                l.i2c_stop();
                c.cr1 &= !STOP;
                c.sr1 &= !(TXE | BTF);
                c.sr2 = 0;
            }
        }
        self.i2c_go(i);
    }

    fn adc_go(&mut self, i: usize) {
        // sample time of the channel and 12.5 clocks for the bits
        let ch = self.adc_channel(i);
        let div = 2.0 * (f64::from(self.rcc[1] >> 14 & 3) + 1.0) * self.apb[1] as f64;
        let a = &mut self.adcs[i];
        let smp = if ch < 10 { a.r[4] >> (3 * ch) & 7 } else { a.r[3] >> (3 * (ch - 10)) & 7 };
        let clocks = [1.5, 7.5, 13.5, 28.5, 41.5, 55.5, 71.5, 239.5][smp as usize] + 12.5;
        a.r[0] |= 0x10;
        a.due = after(self.now, clocks * div);
        self.stir = true;
    }
    fn adc_channel(&self, i: usize) -> u32 {
        let (a, n) = (&self.adcs[i], self.adcs[i].place as usize);
        // SQR3 has places 1 to 6, SQR2 7 to 12, SQR1 13 to 16
        (a.r[13 - n / 6] >> (5 * (n % 6)) & 31).min(17)
    }
    fn adc_start(&mut self, i: usize) {
        let a = &mut self.adcs[i];
        a.place = 0;
        a.left = if a.r[1] & 0x100 != 0 { (a.r[11] >> 20 & 15) + 1 } else { 1 };
        self.adc_go(i);
    }
    fn adc_done(&mut self, i: usize) {
        let ch = self.adc_channel(i) as u8;
        let volts = match ch {
            0..=7 => self.volts[usize::from(pa(ch))],
            8 | 9 => self.volts[usize::from(pb(ch - 8))],
            10..=15 => self.volts[usize::from(32 + ch - 10)],
            // the temperature sensor at 25 degrees, and the reference
            16 => 1.43,
            _ => 1.20,
        };
        let a = &mut self.adcs[i];
        let v = (volts / self.vdd.max(0.1) * 4096.0).clamp(0.0, 4095.0) as u32;
        a.r[19] = if a.r[2] & 0x800 != 0 { v << 4 } else { v };
        a.due = NEVER;
        a.left -= 1;
        a.place += 1;
        let more = a.left > 0;
        let dma = a.r[2] & 0x100 != 0 && i == 0;
        if !more || dma {
            a.r[0] |= 2;
        }
        if more {
            self.adc_go(i);
        } else if a.r[2] & 2 != 0 {
            self.adc_start(i);
        }
    }

    fn rtc_hz(&self) -> f64 {
        if self.rcc[8] & 0x8000 == 0 {
            return 0.0;
        }
        [0.0, 32768.0, LSI_HZ, CRYSTAL_HZ / 128.0][(self.rcc[8] >> 8 & 3) as usize] / f64::from(self.clock.2)
    }
    /// CPU cycles of one count of the RTC.
    fn rtc_unit(&self) -> Option<u64> {
        let hz = self.rtc_hz();
        (hz > 0.0).then(|| ((self.hclk / hz) as u64).max(1))
    }
    fn rtc_sync(&mut self) {
        let Some(unit) = self.rtc_unit() else {
            self.clock.1 = self.now;
            return;
        };
        let n = (self.now - self.clock.1) / unit;
        if n > 0 {
            let was = self.clock.0;
            self.clock.0 = was.wrapping_add(n as u32);
            self.clock.1 += n * unit;
            self.rtc[1] |= 1;
            if self.clock.4.wrapping_sub(was).wrapping_sub(1) < n as u32 {
                self.rtc[1] |= 2;
            }
        }
    }
    fn rtc_next(&self) -> u64 {
        match self.rtc_unit() {
            Some(u) if self.rtc[0] & 3 != 0 => self.clock.1 + u,
            _ => NEVER,
        }
    }

    // ------------------------------------------------------------------ interrupts and DMA

    /// Moves what the peripherals ask for.
    fn serve(&mut self) {
        for _ in 0..1 << 16 {
            let mut asks = 0u32;
            for (i, (tx, rx)) in [(4, 5), (7, 6), (2, 3)].into_iter().enumerate() {
                let u = &self.uarts[i];
                asks |= u32::from(u.cr[3] & 0x80 != 0 && u.sr & 0x80 != 0 && u.cr[1] & 8 != 0) << (tx - 1);
                asks |= u32::from(u.cr[3] & 0x40 != 0 && u.sr & 0x20 != 0) << (rx - 1);
            }
            for (i, (rx, tx)) in [(2, 3), (4, 5)].into_iter().enumerate() {
                let s = &self.spis[i];
                asks |= u32::from(s.cr2 & 2 != 0 && s.waiting.is_none() && s.cr1 & 0x40 != 0) << (tx - 1) | u32::from(s.cr2 & 1 != 0 && s.rxne) << (rx - 1);
            }
            for (i, (tx, rx)) in [(6, 7), (4, 5)].into_iter().enumerate() {
                let c = &self.i2cs[i];
                let on = c.cr2 & 0x800 != 0;
                asks |= u32::from(on && c.sr1 & TXE != 0 && c.sr1 & ADDR == 0 && c.sr2 & 4 != 0) << (tx - 1) | u32::from(on && c.sr1 & RXNE != 0) << (rx - 1);
            }
            asks |= u32::from(self.adcs[0].r[2] & 0x100 != 0 && self.adcs[0].r[0] & 2 != 0);
            let mut moved = false;
            for k in 0..7 {
                let d = self.dma[k];
                if d.ccr & 1 != 0 && d.left > 0 && (d.ccr & 0x4000 != 0 || asks >> k & 1 != 0) {
                    self.transfer(k);
                    moved = true;
                    break;
                }
            }
            if !moved {
                return;
            }
        }
    }
    fn transfer(&mut self, k: usize) {
        let d = self.dma[k];
        let (ps, ms) = (1u32 << (d.ccr >> 8 & 3).min(2), 1u32 << (d.ccr >> 10 & 3).min(2));
        let p = d.par + if d.ccr & 0x40 != 0 { d.done * ps } else { 0 };
        let m = d.mar + if d.ccr & 0x80 != 0 { d.done * ms } else { 0 };
        let (from, fs, to, ts) = if d.ccr & 0x10 != 0 { (m, ms, p, ps) } else { (p, ps, m, ms) };
        let ok = self.read(from, fs).and_then(|v| self.write(to, ts, if ts == 4 { v } else { v & ((1 << (8 * ts)) - 1) }));
        let d = &mut self.dma[k];
        if ok.is_none() {
            d.ccr &= !1;
            self.dma_isr |= 9 << (4 * k);
            return;
        }
        d.done += 1;
        d.left -= 1;
        let mut f = if d.done == d.start / 2 { 5 } else { 0 };
        if d.left == 0 {
            f |= 3;
            if d.ccr & 0x20 != 0 {
                (d.left, d.done) = (d.start, 0);
            }
        }
        self.dma_isr |= f << (4 * k);
    }
    /// The interrupt lines that are up.
    fn interrupts(&mut self) -> u64 {
        self.rtc_sync();
        let mut m = 0u64;
        let mut up = |n: usize, yes: bool| m |= u64::from(yes) << n;
        let r = self.rtc[0] & self.rtc[1] & 3;
        up(3, r != 0);
        let e = self.exti[0] & self.exti[5];
        (0..5).for_each(|n| up(6 + n, e >> n & 1 != 0));
        up(23, e & 0x3e0 != 0);
        up(40, e & 0xfc00 != 0);
        up(41, self.rtc[0] & self.rtc[1] & 2 != 0 && self.exti[0] >> 17 & 1 != 0);
        for (k, d) in self.dma.iter().enumerate() {
            up(11 + k, self.dma_isr >> (4 * k) & d.ccr & 0xe != 0);
        }
        up(18, self.adcs.iter().any(|a| a.r[0] & 2 != 0 && a.r[1] & 0x20 != 0));
        let t: [u32; 4] = std::array::from_fn(|i| self.tims[i].r[SR] & self.tims[i].r[DIER]);
        up(25, t[0] & 1 != 0);
        up(27, t[0] & 0x1e != 0);
        (1..4).for_each(|i| up(27 + i, t[i] & 0x1f != 0));
        for (i, c) in self.i2cs.iter().enumerate() {
            let buffers = if c.cr2 & 0x400 != 0 { RXNE | TXE } else { 0 };
            up(31 + 2 * i, c.cr2 & 0x200 != 0 && c.sr1 & (SB | ADDR | BTF | buffers) != 0);
            up(32 + 2 * i, c.cr2 & 0x100 != 0 && c.sr1 & 0xff00 != 0);
        }
        for (i, s) in self.spis.iter().enumerate() {
            up(35 + i, s.cr2 & 0x80 != 0 && s.waiting.is_none() || s.cr2 & 0x40 != 0 && s.rxne || s.cr2 & 0x20 != 0 && s.overrun);
        }
        for (i, u) in self.uarts.iter().enumerate() {
            up(37 + i, u.cr[1] & u.sr & 0xf0 != 0);
        }
        m
    }

    // ------------------------------------------------------------------ registers

    fn load(&mut self, at: u32) -> u32 {
        let k = (at >> 2 & 0xff) as usize;
        match at >> 10 {
            0x10_0000..=0x10_0002 => self.tim_read((at >> 10 & 3) as usize + 1, k),
            0x10_004b => self.tim_read(0, k),
            0x10_000a => self.rtc_read(k),
            0x10_000c => [0, self.dog.0, self.dog.1, 0].get(k).copied().unwrap_or(0),
            0x10_000e => self.spi_read(1, k),
            0x10_004c => self.spi_read(0, k),
            0x10_0011 | 0x10_0012 => self.uart_read((at >> 10 & 3) as usize, k),
            0x10_004e => self.uart_read(0, k),
            0x10_0015 | 0x10_0016 => self.i2c_read((at >> 10 & 3) as usize - 1, k),
            0x10_0040 => self.afio.get(k).copied().unwrap_or(0),
            0x10_0041 => self.exti.get(k).copied().unwrap_or(0),
            g @ 0x10_0042..=0x10_0046 => {
                let p = (g - 0x10_0042) as usize;
                match k {
                    0 | 1 => self.cr[p][k],
                    2 if p < 4 => {
                        let mut v = (self.lines.levels() >> (16 * p)) as u32 & 0xffff;
                        for n in 0..16 {
                            // an analog pin reads low
                            if self.cr[p][n >> 3] >> (4 * (n & 7)) & 15 == 0 {
                                v &= !(1 << n);
                            }
                        }
                        v
                    }
                    3 => u32::from(self.odr[p]),
                    _ => 0,
                }
            }
            0x10_0049 | 0x10_004a => {
                let i = (at >> 10 & 1) as usize ^ 1;
                let v = self.adcs[i].r.get(k).copied().unwrap_or(0);
                if k == 19 {
                    self.adcs[i].r[0] &= !2;
                    self.stir = true;
                }
                v
            }
            0x10_0080 => match k {
                0 => self.dma_isr,
                1 => 0,
                _ => {
                    let Some(d) = self.dma.get((k - 2) / 5) else { return 0 };
                    [d.ccr, d.left, d.par, d.mar, 0][(k - 2) % 5]
                }
            },
            0x10_0084 => self.rcc.get(k).copied().unwrap_or(0),
            0x10_0088 => [self.fl[3] | (self.fl[3] & 0x10) << 1, 0, 0, self.fl[0], self.fl[1], self.fl[2], 0, 0x03ff_fffc, u32::MAX].get(k).copied().unwrap_or(0),
            0x10_008c if k == 0 => self.crc,
            _ => self.rest.get(&at).copied().unwrap_or(0),
        }
    }

    fn save(&mut self, at: u32, v: u32) {
        let k = (at >> 2 & 0xff) as usize;
        match at >> 10 {
            0x10_0000..=0x10_0002 => self.tim_write((at >> 10 & 3) as usize + 1, k, v),
            0x10_004b => self.tim_write(0, k, v),
            0x10_000a => self.rtc_write(k, v),
            0x10_000c => self.dog_write(k, v),
            0x10_000e => self.spi_write(1, k, v),
            0x10_004c => self.spi_write(0, k, v),
            0x10_0011 | 0x10_0012 => self.uart_write((at >> 10 & 3) as usize, k, v),
            0x10_004e => self.uart_write(0, k, v),
            0x10_0015 | 0x10_0016 => self.i2c_write((at >> 10 & 3) as usize - 1, k, v),
            0x10_0040 => {
                if let Some(r) = self.afio.get_mut(k) {
                    *r = v;
                }
                if k == 1 {
                    (0..2).for_each(|p| self.drive(p));
                }
            }
            0x10_0041 => {
                match k {
                    4 => self.exti[5] |= v & !self.exti[4] & self.exti[0],
                    5 => {
                        self.exti[5] &= !v;
                        self.exti[4] &= !v;
                    }
                    _ => {}
                }
                if k < 5 {
                    self.exti[k] = v & 0x7_ffff;
                }
                self.stir = true;
            }
            g @ 0x10_0042..=0x10_0046 => {
                let p = (g - 0x10_0042) as usize;
                let odr = &mut self.odr[p];
                match k {
                    0 | 1 => self.cr[p][k] = v,
                    3 => *odr = v as u16,
                    4 => *odr = *odr & !((v >> 16) as u16) | v as u16,
                    5 => *odr &= !(v as u16),
                    _ => return,
                }
                if p < 4 {
                    self.drive(p);
                }
            }
            0x10_0049 | 0x10_004a => self.adc_write((at >> 10 & 1) as usize ^ 1, k, v),
            0x10_0080 => {
                self.stir = true;
                if k == 1 {
                    // clearing the global flag clears the other three
                    for n in 0..7 {
                        let f = v >> (4 * n) & 15;
                        self.dma_isr &= !((if f & 1 != 0 { 15 } else { f }) << (4 * n));
                        if self.dma_isr >> (4 * n) & 14 == 0 {
                            self.dma_isr &= !(1 << (4 * n));
                        }
                    }
                } else if k >= 2 {
                    let Some(d) = self.dma.get_mut((k - 2) / 5) else { return };
                    match (k - 2) % 5 {
                        0 => {
                            if v & !d.ccr & 1 != 0 {
                                (d.start, d.done) = (d.left, 0);
                            }
                            d.ccr = v & 0x7fff;
                        }
                        1 => d.left = v & 0xffff,
                        2 => d.par = v,
                        3 => d.mar = v,
                        _ => {}
                    }
                }
            }
            0x10_0084 if k < 16 => self.rcc_write(k, v),
            0x10_0088 => self.flash_write(k, v),
            0x10_008c => match k {
                0 => {
                    self.crc ^= v;
                    for _ in 0..32 {
                        self.crc = self.crc << 1 ^ if self.crc >> 31 != 0 { 0x04c1_1db7 } else { 0 };
                    }
                }
                2 if v & 1 != 0 => self.crc = u32::MAX,
                _ => {}
            },
            _ => {
                self.rest.insert(at, v);
            }
        }
    }

    fn tim_read(&mut self, i: usize, k: usize) -> u32 {
        let t = &mut self.tims[i];
        t.sync(self.now);
        if (CCR..CCR + 4).contains(&k) && t.channel(k - CCR) & 3 != 0 {
            t.r[SR] &= !(2 << (k - CCR));
            self.stir = true;
        }
        if k == CNT {
            return t.count();
        }
        // the direction bit shows which way it counts
        let down = k == CR1 && t.centred() && t.pos >= u64::from(t.arr);
        t.r.get(k).copied().unwrap_or(0) | u32::from(down) << 4
    }
    fn tim_write(&mut self, i: usize, k: usize, v: u32) {
        let t = &mut self.tims[i];
        t.sync(self.now);
        self.stir = true;
        match k {
            CR1 => {
                let n = t.count();
                t.r[CR1] = v & 0x3ff;
                t.set_count(n);
            }
            // flags clear where a 0 is written
            SR => t.r[SR] &= v,
            EGR => {
                t.r[SR] |= v & 0x1e;
                if v & 1 != 0 {
                    t.update();
                    (t.pos, t.at, t.repeat) = (0, self.now, t.r[RCR]);
                    if t.r[CR1] & 6 == 0 {
                        t.r[SR] |= 1;
                    }
                }
            }
            CNT => {
                t.set_count(v);
                t.at = self.now;
            }
            ARR => {
                let n = t.count();
                t.r[ARR] = v & 0xffff;
                if t.r[CR1] & 0x80 == 0 {
                    t.arr = v & 0xffff;
                    // above the new top it would run on to 65535 first
                    t.set_count(if n > t.arr { 0 } else { n });
                }
            }
            _ if k < 20 => t.r[k] = v & 0xffff,
            _ => {}
        }
    }

    fn uart_read(&mut self, i: usize, k: usize) -> u32 {
        let u = &mut self.uarts[i];
        match k {
            0 => u.sr,
            1 => {
                u.sr &= !0x3f;
                self.stir = true;
                let b = u.got;
                if u.next_in == NEVER {
                    self.type_in();
                }
                u32::from(b)
            }
            2 => u.brr,
            3..=5 => u.cr[k - 2],
            _ => 0,
        }
    }
    fn uart_write(&mut self, i: usize, k: usize, v: u32) {
        let clock = self.apb[usize::from(i == 0)];
        let now = self.now;
        let u = &mut self.uarts[i];
        self.stir = true;
        match k {
            0 => u.sr &= v | !0x60,
            1 if u.cr[1] & 0x2008 == 0x2008 => {
                u.sr &= !0x40;
                if u.sending.is_none() {
                    u.sending = Some(v as u8);
                    u.due = after(now, u.byte_time(clock));
                } else {
                    u.waiting = Some(v as u8);
                    u.sr &= !0x80;
                }
            }
            2 => u.brr = v & 0xffff,
            3..=5 => {
                u.cr[k - 2] = v & 0x3fff;
                self.type_in();
            }
            _ => {}
        }
    }

    fn spi_read(&mut self, i: usize, k: usize) -> u32 {
        let s = &mut self.spis[i];
        match k {
            0 => s.cr1,
            1 => s.cr2,
            2 => {
                let v = u32::from(s.rxne) | u32::from(s.waiting.is_none()) << 1 | u32::from(s.overrun) << 6 | u32::from(s.sending.is_some()) << 7;
                // reading DR and then SR ends an overrun, and DR was read when RXNE is down
                s.overrun &= s.rxne;
                v
            }
            3 => {
                s.rxne = false;
                self.stir = true;
                u32::from(s.rx)
            }
            4 => 7,
            _ => 0,
        }
    }
    fn spi_write(&mut self, i: usize, k: usize, v: u32) {
        let s = &mut self.spis[i];
        self.stir = true;
        match k {
            0 => {
                s.cr1 = v & 0xffff;
                self.spi_go(i);
            }
            1 => s.cr2 = v & 0xff,
            3 => {
                s.waiting = Some(if s.cr1 & 0x800 != 0 { v as u16 } else { v as u16 & 0xff });
                self.spi_go(i);
            }
            _ => {}
        }
    }

    fn i2c_read(&mut self, i: usize, k: usize) -> u32 {
        let c = &mut self.i2cs[i];
        match k {
            0 => c.cr1,
            1 => c.cr2,
            2 | 3 => c.oar[k - 2],
            4 => {
                c.sr1 &= !RXNE;
                let v = c.dr;
                if let Some(b) = c.behind.take() {
                    c.dr = b;
                    c.sr1 = c.sr1 & !BTF | RXNE;
                }
                self.i2c_go(i);
                u32::from(v)
            }
            5 => {
                c.armed = true;
                c.sr1
            }
            6 => {
                let v = c.sr2 & 0xff;
                if std::mem::take(&mut c.armed) && c.sr1 & ADDR != 0 {
                    c.sr1 &= !ADDR;
                    self.i2c_go(i);
                }
                v
            }
            7 => c.ccr,
            8 => c.trise,
            _ => 0,
        }
    }
    fn i2c_write(&mut self, i: usize, k: usize, v: u32) {
        let (bit, now) = (self.i2c_bit(i), self.now);
        let c = &mut self.i2cs[i];
        self.stir = true;
        match k {
            0 if v & 0x8000 != 0 => self.i2cs[i] = I2c { cr1: 0x8000, ..I2c::new() },
            0 => {
                c.cr1 = v & 0xffff;
                if v & 1 == 0 {
                    (c.sr1, c.sr2, c.turn, c.due, c.waiting, c.behind) = (0, 0, Turn::Rest, NEVER, None, None);
                    c.cr1 &= !(START | STOP);
                }
                self.i2c_go(i);
            }
            1 => c.cr2 = v & 0x1fff,
            2 | 3 => c.oar[k - 2] = v,
            4 => {
                if c.sr1 & SB != 0 {
                    c.sr1 &= !SB;
                    (c.turn, c.due) = (Turn::Address(v as u8), after(now, 9.0 * bit));
                } else if c.sr2 & 4 != 0 {
                    c.sr1 &= !(TXE | BTF);
                    c.waiting = Some(v as u8);
                    self.i2c_go(i);
                }
            }
            // the error flags clear where a 0 is written
            5 => c.sr1 &= v | 0xff,
            7 => c.ccr = v & 0xcfff,
            8 => c.trise = v & 0x3f,
            _ => {}
        }
    }

    fn adc_write(&mut self, i: usize, k: usize, v: u32) {
        let a = &mut self.adcs[i];
        self.stir = true;
        match k {
            0 => a.r[0] &= v,
            2 => {
                let was = std::mem::replace(&mut a.r[2], v & !0x40_000c);
                // a second ADON starts a conversion when nothing else changes, SWSTART with the software trigger too
                let again = was & v & 1 != 0 && (was ^ v) & !0x40_000c == 0 && v & 0x50_000c == 0;
                if v & 1 == 0 {
                    a.due = NEVER;
                } else if again || v & 0x40_0000 != 0 {
                    self.adc_start(i);
                }
            }
            19 => {}
            _ if k < 20 => a.r[k] = v,
            _ => {}
        }
    }

    fn flash_write(&mut self, k: usize, v: u32) {
        match k {
            0 => self.fl[3] = v & 0x1f,
            1 => {
                self.unlock = match (self.unlock, v) {
                    (0, 0x4567_0123) => 1,
                    (1, 0xcdef_89ab) => {
                        self.fl[1] &= !0x80;
                        0
                    }
                    _ => 0,
                }
            }
            3 => self.fl[0] &= !v,
            4 if self.fl[1] & 0x80 == 0 => {
                self.fl[1] = v & 0x16b7;
                if v & 0x40 != 0 {
                    let page = (self.fl[2].wrapping_sub(FLASH) as usize) & !1023;
                    if v & 4 != 0 {
                        self.flash.fill(0xff);
                    } else if let (true, Some(p)) = (v & 2 != 0, self.flash.get_mut(page..page + 1024)) {
                        p.fill(0xff);
                    }
                    self.fl[0] |= 0x20;
                    self.fl[1] &= !0x40;
                }
            }
            5 => self.fl[2] = v,
            _ => {}
        }
    }

    fn dog_write(&mut self, k: usize, v: u32) {
        match (k, v & 0xffff) {
            (0, 0x5555) => self.dog.2 = true,
            (0, key @ (0xaaaa | 0xcccc)) => {
                self.dog.2 = false;
                if key == 0xcccc || self.bites != NEVER {
                    let s = f64::from(4u32 << self.dog.0.min(6)) * f64::from(self.dog.1 + 1) / LSI_HZ;
                    self.bites = after(self.now, s * self.hclk);
                    self.stir = true;
                }
            }
            (1, v) if self.dog.2 => self.dog.0 = v & 7,
            (2, v) if self.dog.2 => self.dog.1 = v & 0xfff,
            _ => {}
        }
    }

    fn rtc_read(&mut self, k: usize) -> u32 {
        self.rtc_sync();
        let c = self.clock.0;
        match k {
            0 => self.rtc[0],
            1 => self.rtc[1] | 0x28,
            6 => c >> 16,
            7 => c & 0xffff,
            _ => 0,
        }
    }
    fn rtc_write(&mut self, k: usize, v: u32) {
        self.rtc_sync();
        self.stir = true;
        let v = v & 0xffff;
        let c = &mut self.clock;
        match k {
            0 => self.rtc[0] = v & 7,
            1 => self.rtc[1] = self.rtc[1] & v & 15 | v & 0x10,
            2 => c.2 = (c.2 - 1) & 0xffff | (v & 15) << 16,
            3 => c.2 = (c.2 - 1) & 0xf_0000 | v,
            6 => c.0 = c.0 & 0xffff | v << 16,
            7 => c.0 = c.0 & 0xffff_0000 | v,
            8 => c.4 = c.4 & 0xffff | v << 16,
            9 => c.4 = c.4 & 0xffff_0000 | v,
            _ => {}
        }
        if matches!(k, 2 | 3) {
            c.2 += 1;
        }
    }
}

fn fetch(mem: &[u8], at: u32, size: u32) -> Option<u32> {
    let b = mem.get(at as usize..at as usize + size as usize)?;
    Some(match *b {
        [a] => u32::from(a),
        [a, b] => u32::from(u16::from_le_bytes([a, b])),
        [a, b, c, d] => u32::from_le_bytes([a, b, c, d]),
        _ => return None,
    })
}

impl Bus for Soc {
    fn code(&self, at: u32) -> Option<u16> {
        // 0 shows the flash
        let mem = match at >> 24 {
            0 | 8 => &self.flash,
            0x20 => &self.ram,
            _ => return None,
        };
        let at = (at & 0xff_ffff) as usize;
        let b = mem.get(at..at + 2)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }
    fn read(&mut self, at: u32, size: u32) -> Option<u32> {
        match at >> 24 {
            0x20 => fetch(&self.ram, at - RAM, size),
            0 | 8 => fetch(&self.flash, at & 0xff_ffff, size),
            0x40 if at < 0x4003_0000 => {
                let v = self.load(at & !3) >> (8 * (at & 3));
                Some(if size == 4 { v } else { v & ((1 << (8 * size)) - 1) })
            }
            0x22 | 0x23 | 0x42 | 0x43 => {
                let (word, bit) = banded(at);
                Some(self.read(word, 4)? >> bit & 1)
            }
            0x1f => match at & !3 {
                // the flash size in KB, the serial number, the option bytes
                0x1fff_f7e0 => Some((0xffff_0040u32) >> (8 * (at & 3))),
                a @ 0x1fff_f7e8..=0x1fff_f7f0 => Some([0x0042_5350, 0x4943_4500, 0x0000_0001][(a as usize - 0x1fff_f7e8) / 4] >> (8 * (at & 3))),
                0x1fff_f800 => Some(0x00ff_5aa5 >> (8 * (at & 3))),
                0x1fff_f000..=0x1fff_f80f => Some(u32::MAX >> (32 - 8 * size)),
                _ => None,
            },
            _ => None,
        }
    }
    fn write(&mut self, at: u32, size: u32, v: u32) -> Option<()> {
        match at >> 24 {
            0x20 => {
                let a = (at - RAM) as usize;
                self.ram.get_mut(a..a + size as usize)?.copy_from_slice(&v.to_le_bytes()[..size as usize]);
            }
            0x40 if at < 0x4003_0000 => self.save(at & !3, v << (8 * (at & 3))),
            0x22 | 0x23 | 0x42 | 0x43 => {
                let (word, bit) = banded(at);
                let was = self.read(word, 4)?;
                self.write(word, 4, was & !(1 << bit) | (v & 1) << bit)?;
            }
            0 | 8 => {
                // programming: only with PG on, by halfwords, on erased flash
                let a = (at & 0xff_ffff) as usize;
                let cell = self.flash.get_mut(a..a + 2)?;
                let new = (v as u16).to_le_bytes();
                if self.fl[1] & 0x81 != 1 || size != 2 || cell != [0xff, 0xff] && new != [0, 0] {
                    self.fl[0] |= 4;
                } else {
                    cell.copy_from_slice(&new);
                    self.fl[0] |= 0x20;
                }
            }
            _ => return None,
        }
        Some(())
    }
}

/// The word and bit that an address in a bit-band region stands for.
fn banded(at: u32) -> (u32, u32) {
    let byte = (at & 0xf000_0000) + (at >> 5 & 0xf_ffff);
    (byte & !3, 8 * (byte & 3) + (at >> 2 & 7))
}

// ---------------------------------------------------------------------- as a microcontroller of the sheet

pub(crate) struct Stm32 {
    soc: Soc,
    cpu: Cpu,
    image: Vec<u8>,
    /// where the program begins in the flash
    start: u32,
    /// seconds at cycle `.1`, and the clock since then
    time: (f64, u64, f64),
}

impl Stm32 {
    pub fn new(file: &[u8]) -> Result<Stm32, String> {
        let image = hex::flash(file, FLASH, FLASH_BYTES)?;
        // a vector table: the stack in the RAM, then the first instruction in the flash
        let word = |at| fetch(&image, at, 4).unwrap_or(0);
        let start = STARTS.into_iter().map(|s| s as u32).find(|&s| word(s) & 0xffff_0000 == RAM && word(s + 4) >> 16 == FLASH >> 16 && word(s + 4) & 1 != 0);
        let start = start.ok_or("This is not firmware for an STM32F103C8: there is no vector table at its start.")?;
        let mut s = Stm32 { soc: Soc::new(image.clone()), cpu: Cpu::new(), image, start, time: (0.0, 0, 8e6) };
        s.boot(0x0c00_0000)?;
        Ok(s)
    }

    fn boot(&mut self, why: u32) -> Result<(), String> {
        self.soc.now = self.cpu.cycles;
        self.soc.reset(why);
        self.cpu.start(&mut self.soc, FLASH + self.start).map_err(|t| self.explain(&t))?;
        self.soc.clocks();
        Ok(())
    }

    fn explain(&self, t: &Trap) -> String {
        let pc = self.cpu.r[15];
        match t {
            Trap::Memory(at) => format!("The firmware used the address {at:#010x}, where this chip has nothing (near {pc:#010x})."),
            Trap::Undefined(op) => format!("The firmware ran into something that is no instruction ({op:#x}, near {pc:#010x})."),
            Trap::Breakpoint => format!("The firmware stopped at a breakpoint (near {pc:#010x})."),
        }
    }

    fn at_rate(&mut self) {
        let (t, at, hz) = self.time;
        self.time = (t + (self.cpu.cycles - at) as f64 / hz, self.cpu.cycles, self.soc.hclk);
        self.soc.rate = false;
        self.soc.lines.slowest = (RHYTHM_S * self.soc.hclk) as u64;
    }
}

impl Mcu for Stm32 {
    fn restart(&mut self) -> Result<(), String> {
        self.soc.uarts[0].typed.clear();
        self.soc.rcc[8] = 0;
        self.boot(0x0c00_0000)
    }
    fn reflash(&mut self) -> Result<(), String> {
        self.soc.flash.clone_from(&self.image);
        self.restart()
    }
    fn plug_in(&mut self, sheet: &Sheet) {
        self.soc.lines.plug_in(sheet);
        self.soc.seen = self.soc.lines.levels();
    }
    fn brown_out(&self) -> (f64, f64) {
        (1.88, 2.0)
    }
    fn thresholds(&self, vdd: f64) -> (f64, f64) {
        (0.35 * vdd, 0.65 * vdd)
    }
    fn reset_pin(&self) -> Option<u8> {
        Some(NRST)
    }
    fn analog(&mut self, pin: u8, volts: f64, vdd: f64) {
        self.soc.vdd = vdd;
        self.soc.volts[usize::from(pin & 63)] = volts;
    }
    fn input(&mut self, pin: u8, level: Option<bool>) {
        self.soc.now = self.cpu.cycles;
        self.soc.lines.now = self.cpu.cycles;
        self.soc.lines.give(pin, level);
        self.soc.sense();
    }
    fn mode(&self, pin: u8) -> PinMode {
        let s = &self.soc;
        if pin == NRST {
            return PinMode::In { pull: 1 };
        }
        if s.debug_pins() >> pin & 1 != 0 {
            // SWCLK has a pull-down, the others pull-ups
            return PinMode::In { pull: if pin == pa(14) { -1 } else { 1 } };
        }
        let setup = s.setup(pin);
        let high = s.odr[usize::from(pin >> 4)] >> (pin & 15) & 1 != 0;
        match (setup & 3, setup >> 2) {
            (0, 2) => return PinMode::In { pull: if high { 1 } else { -1 } },
            (0, _) => return PinMode::In { pull: 0 },
            (_, 0) => {
                return match s.lines.beat(pin, self.cpu.cycles) {
                    Some((period, duty)) => PinMode::Pwm { hz: s.hclk / period, duty },
                    None => PinMode::Out { high },
                }
            }
            (_, 1) => return PinMode::OpenDrain { high },
            _ => {}
        }
        for (i, t) in s.tims.iter().enumerate() {
            if i == 0 && t.r[BDTR] & 0x8000 == 0 {
                continue;
            }
            for c in 0..4 {
                let out = if s.timer_pin(i, c) == Some(pin) { t.output(c, false, s.hclk) } else { None };
                let out = out.or_else(|| if i == 0 && s.complement_pin(c) == Some(pin) { t.output(c, true, s.hclk) } else { None });
                if let Some(m) = out {
                    return m;
                }
            }
        }
        for i in 0..2 {
            let (sda, scl) = s.i2c_pins(i);
            if s.i2cs[i].cr1 & 1 != 0 && (pin == sda || pin == scl) {
                return PinMode::OpenDrain { high: true };
            }
            let [clk, _, mosi] = s.spi_pins(i);
            if s.spis[i].cr1 & 0x40 != 0 && (pin == clk || pin == mosi) {
                return PinMode::Bus;
            }
        }
        if (0..3).any(|i| s.uarts[i].cr[1] & 8 != 0 && s.tx_pin(i) == pin) {
            return PinMode::Out { high: true };
        }
        PinMode::In { pull: 0 }
    }
    fn run(&mut self, seconds: f64) -> Result<u32, String> {
        let mut resets = 0;
        let target = self.seconds() + seconds;
        let mut end = 0;
        loop {
            if self.soc.rate {
                self.at_rate();
                end = 0;
            }
            if end == 0 {
                end = self.time.1 + ((target - self.time.0) * self.time.2).max(0.0) as u64;
            }
            let (cpu, soc) = (&mut self.cpu, &mut self.soc);
            if cpu.cycles >= end {
                return Ok(resets);
            }
            soc.now = cpu.cycles;
            cpu.tick();
            if cpu.cycles >= soc.next {
                soc.events();
            }
            if soc.stir {
                soc.stir = false;
                soc.serve();
                cpu.wires(soc.interrupts());
                soc.schedule();
                soc.stir = false;
            }
            let done = if cpu.sleeping {
                let n = cpu.service(soc);
                if cpu.sleeping {
                    cpu.cycles = end.min(cpu.tick_next).min(soc.next).max(cpu.cycles + 1);
                }
                n
            } else {
                cpu.service(soc).and_then(|()| cpu.step(soc))
            };
            if let Err(t) = done {
                return Err(self.explain(&t));
            }
            if self.cpu.reset || self.soc.bitten {
                let why = if self.soc.bitten { 0x2400_0000 } else { 0x1400_0000 };
                self.boot(why)?;
                resets += 1;
            }
        }
    }
    fn seconds(&self) -> f64 {
        self.time.0 + (self.cpu.cycles - self.time.1) as f64 / self.time.2
    }
    fn type_text(&mut self, _uart0: bool, text: &str) {
        // the port that listens
        let on = self.soc.uarts.iter().position(|u| u.cr[1] & 0x2004 == 0x2004).unwrap_or(0);
        self.soc.uarts[on].typed.extend(text.bytes());
        self.soc.now = self.cpu.cycles;
        self.soc.type_in();
    }
    fn text(&mut self) -> [Vec<u8>; 2] {
        [Vec::new(), std::mem::take(&mut self.soc.out)]
    }
    fn i2c(&self) -> Vec<(u8, u8)> {
        (0..2).filter(|&i| self.soc.i2cs[i].cr1 & 1 != 0).map(|i| self.soc.i2c_pins(i)).collect()
    }
}
