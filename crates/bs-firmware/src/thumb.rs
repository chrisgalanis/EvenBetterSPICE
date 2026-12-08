//! ARM Cortex-M3 core (ARMv7-M Architecture Reference Manual, DDI 0403): the Thumb-2 integer instructions, exceptions, NVIC,
//! SysTick and the parts of the system control space that firmware uses. Cycle counts are the usual ones of the Cortex-M3
//! Technical Reference Manual without memory wait states.

/// Memory and peripherals. `size` is 1, 2 or 4 bytes. `None`: nothing there.
pub(crate) trait Bus {
    /// `at` is a halfword address in memory that holds code.
    fn code(&self, at: u32) -> Option<u16>;
    fn read(&mut self, at: u32, size: u32) -> Option<u32>;
    fn write(&mut self, at: u32, size: u32, v: u32) -> Option<()>;
}

/// Why the core cannot go on.
#[derive(Debug, PartialEq)]
pub(crate) enum Trap {
    Memory(u32),
    Undefined(u32),
    Breakpoint,
}
type Done<T = ()> = Result<T, Trap>;

const PENDSV: usize = 14;
const SYSTICK: usize = 15;
const SVCALL: usize = 11;
/// 16 system exceptions and the 43 interrupts of the STM32F103, rounded up.
const VECTORS: usize = 80;

pub(crate) struct Cpu {
    pub r: [u32; 16],
    /// the stack pointer that is not in r13 now
    other_sp: u32,
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
    pub q: bool,
    it: u8,
    /// number of the exception that runs, 0 for the main program
    ipsr: usize,
    primask: bool,
    faultmask: bool,
    basepri: u8,
    unprivileged: bool,
    process_stack: bool,
    vtor: u32,
    prigroup: u8,
    scr: u32,
    ccr: u32,
    shcsr: u32,
    demcr: u32,
    dwt: u32,
    prio: [u8; VECTORS],
    enabled: u128,
    pending: u128,
    active: u128,
    up: u64,
    look: bool,
    exclusive: bool,
    pub cycles: u64,
    cyccnt_at: u64,
    pub sleeping: bool,
    event: bool,
    pub reset: bool,
    /// SysTick: control, reload, and the cycle at which it last held its reload value
    tick: (u32, u32, u64),
    tick_flag: bool,
    pub tick_next: u64,
}

impl Cpu {
    pub fn new() -> Cpu {
        Cpu {
            r: [0; 16],
            other_sp: 0,
            n: false,
            z: false,
            c: false,
            v: false,
            q: false,
            it: 0,
            ipsr: 0,
            primask: false,
            faultmask: false,
            basepri: 0,
            unprivileged: false,
            process_stack: false,
            vtor: 0,
            prigroup: 0,
            scr: 0,
            ccr: 0x200,
            shcsr: 0,
            demcr: 0,
            dwt: 0x4000_0000,
            prio: [0; VECTORS],
            // the system exceptions are always on
            enabled: 0xffff,
            pending: 0,
            active: 0,
            up: 0,
            look: false,
            exclusive: false,
            cycles: 0,
            cyccnt_at: 0,
            sleeping: false,
            event: false,
            reset: false,
            tick: (0, 0, 0),
            tick_flag: false,
            tick_next: u64::MAX,
        }
    }

    /// Starts from the vector table at `at`.
    pub fn start(&mut self, bus: &mut impl Bus, at: u32) -> Done {
        let cycles = self.cycles;
        *self = Cpu::new();
        self.cycles = cycles;
        self.r[13] = bus.read(at, 4).ok_or(Trap::Memory(at))? & !3;
        self.r[14] = u32::MAX;
        let pc = bus.read(at + 4, 4).ok_or(Trap::Memory(at + 4))?;
        self.r[15] = pc & !1;
        Ok(())
    }

    // ------------------------------------------------------------------ exceptions

    /// The interrupt lines that are up. One that stays up pends again after its handler.
    pub fn wires(&mut self, up: u64) {
        let new = up & !self.up;
        self.up = up;
        if new != 0 {
            self.pending |= u128::from(new) << 16;
            self.look = true;
        }
    }

    /// The part of a priority that decides about interrupting.
    fn group(&self, p: u8) -> i32 {
        i32::from(p >> (self.prigroup + 1).min(7) << (self.prigroup + 1).min(7))
    }
    fn level_of(&self, k: usize) -> i32 {
        match k {
            2 => -2,
            3 => -1,
            _ => self.group(self.prio[k]),
        }
    }
    /// Priority of what runs now.
    fn level(&self) -> i32 {
        let mut p = 256;
        let mut a = self.active;
        while a != 0 {
            p = p.min(self.level_of(a.trailing_zeros() as usize));
            a &= a - 1;
        }
        if self.basepri != 0 {
            p = p.min(self.group(self.basepri));
        }
        if self.primask {
            p = p.min(0);
        }
        if self.faultmask {
            p = p.min(-1);
        }
        p
    }
    /// The most urgent exception that waits.
    fn waiting(&self) -> Option<usize> {
        let mut w = self.pending & self.enabled;
        let mut best: Option<usize> = None;
        while w != 0 {
            let k = w.trailing_zeros() as usize;
            w &= w - 1;
            let key = |k: usize| (self.level_of(k), self.prio[k], k);
            if best.is_none_or(|b| key(k) < key(b)) {
                best = Some(k);
            }
        }
        best
    }

    /// Takes the exception that is due, if there is one.
    pub fn service(&mut self, bus: &mut impl Bus) -> Done {
        if !self.look {
            return Ok(());
        }
        let Some(k) = self.waiting() else {
            self.look = false;
            return Ok(());
        };
        let due = self.level_of(k) < self.level();
        if self.sleeping {
            // PRIMASK keeps the handler away but not the wake-up
            let mask = std::mem::replace(&mut self.primask, false);
            let wakes = self.level_of(k) < self.level();
            self.primask = mask;
            self.sleeping = !wakes;
        }
        if !due {
            // only a change of the masks or of what is pending can alter this
            self.look = false;
            return Ok(());
        }
        self.pending &= !(1 << k);
        self.enter(bus, k)
    }

    fn psr(&self) -> u32 {
        u32::from(self.n) << 31 | u32::from(self.z) << 30 | u32::from(self.c) << 29 | u32::from(self.v) << 28 | u32::from(self.q) << 27
            | u32::from(self.it & 3) << 25 | 1 << 24 | u32::from(self.it >> 2) << 10 | self.ipsr as u32
    }
    fn set_flags(&mut self, v: u32) {
        (self.n, self.z, self.c, self.v, self.q) = (v >> 31 != 0, v >> 30 & 1 != 0, v >> 29 & 1 != 0, v >> 28 & 1 != 0, v >> 27 & 1 != 0);
    }
    /// r13 is the process stack pointer now.
    fn on_process(&self) -> bool {
        self.process_stack && self.ipsr == 0
    }

    fn enter(&mut self, bus: &mut impl Bus, k: usize) -> Done {
        let process = self.on_process();
        let pad = self.r[13] & 4 != 0 && self.ccr & 0x200 != 0;
        let sp = (self.r[13] - if pad { 4 } else { 0 }).wrapping_sub(32);
        let psr = self.psr() | u32::from(pad) << 9;
        for (i, v) in [self.r[0], self.r[1], self.r[2], self.r[3], self.r[12], self.r[14], self.r[15], psr].into_iter().enumerate() {
            self.store(bus, sp.wrapping_add(4 * i as u32), 4, v)?;
        }
        self.r[13] = sp;
        self.r[14] = if self.ipsr != 0 { 0xffff_fff1 } else if process { 0xffff_fffd } else { 0xffff_fff9 };
        if process {
            std::mem::swap(&mut self.r[13], &mut self.other_sp);
        }
        self.ipsr = k;
        self.active |= 1 << k;
        (self.it, self.exclusive, self.look) = (0, false, true);
        let to = self.fetch32(bus, self.vtor.wrapping_add(4 * k as u32))?;
        self.r[15] = to & !1;
        self.cycles += 12;
        Ok(())
    }

    fn leave(&mut self, bus: &mut impl Bus, code: u32) -> Done {
        self.active &= !(1 << self.ipsr);
        self.pending |= (u128::from(self.up) << 16) & 1 << self.ipsr;
        if self.ipsr != 2 {
            self.faultmask = false;
        }
        self.ipsr = 0;
        self.process_stack = false;
        if code & 15 == 13 {
            self.process_stack = true;
            std::mem::swap(&mut self.r[13], &mut self.other_sp);
        }
        let sp = self.r[13];
        let mut f = [0; 8];
        for (i, v) in f.iter_mut().enumerate() {
            *v = self.fetch32(bus, sp.wrapping_add(4 * i as u32))?;
        }
        self.r[..4].copy_from_slice(&f[..4]);
        (self.r[12], self.r[14], self.r[15]) = (f[4], f[5], f[6] & !1);
        self.r[13] = (sp + 32) + if f[7] >> 9 & 1 != 0 { 4 } else { 0 };
        self.set_flags(f[7]);
        self.it = (f[7] >> 25 & 3 | f[7] >> 8 & 0xfc) as u8;
        self.ipsr = (f[7] & 0x1ff) as usize % VECTORS;
        (self.exclusive, self.look) = (false, true);
        self.cycles += 10;
        if self.scr & 2 != 0 && self.ipsr == 0 {
            self.sleeping = true;
        }
        Ok(())
    }

    // ------------------------------------------------------------------ SysTick and the system control space

    /// SysTick and the debug cycle counter run on from `cycles`. Call when `cycles` reaches `tick_next`.
    pub fn tick(&mut self) {
        if self.cycles < self.tick_next {
            return;
        }
        let (control, reload, _) = self.tick;
        let period = (u64::from(reload) + 1) * self.tick_unit();
        while self.tick_next <= self.cycles {
            self.tick.2 = self.tick_next;
            self.tick_next += period;
        }
        self.tick_flag = true;
        if control & 2 != 0 {
            self.pending |= 1 << SYSTICK;
            self.look = true;
        }
    }
    fn tick_unit(&self) -> u64 {
        if self.tick.0 & 4 != 0 {
            1
        } else {
            8
        }
    }
    fn tick_value(&self) -> u32 {
        if self.tick.0 & 1 == 0 || self.tick_next == u64::MAX {
            return 0;
        }
        ((self.tick_next.saturating_sub(self.cycles)) / self.tick_unit()).min(u64::from(self.tick.1)) as u32
    }
    fn tick_start(&mut self) {
        self.tick_next = if self.tick.0 & 1 != 0 && self.tick.1 != 0 { self.cycles + (u64::from(self.tick.1) + 1) * self.tick_unit() } else { u64::MAX };
    }

    fn system_read(&mut self, at: u32) -> u32 {
        let words = |m: u128, n: u32| (m >> (16 + 32 * n)) as u32;
        match at {
            0xe000_1000 => self.dwt,
            0xe000_1004 if self.dwt & 1 != 0 => self.cycles.wrapping_sub(self.cyccnt_at) as u32,
            0xe000_1004 => self.cyccnt_at as u32,
            0xe000_e010 => self.tick.0 | u32::from(std::mem::take(&mut self.tick_flag)) << 16,
            0xe000_e014 => self.tick.1,
            0xe000_e018 => self.tick_value(),
            0xe000_e01c => 9000,
            0xe000_e100..=0xe000_e107 => words(self.enabled, (at & 4) >> 2),
            0xe000_e180..=0xe000_e187 => words(self.enabled, (at & 4) >> 2),
            0xe000_e200..=0xe000_e207 => words(self.pending, (at & 4) >> 2),
            0xe000_e280..=0xe000_e287 => words(self.pending, (at & 4) >> 2),
            0xe000_e300..=0xe000_e307 => words(self.active, (at & 4) >> 2),
            0xe000_e400..=0xe000_e43f => self.prio_word(16 + (at - 0xe000_e400) as usize),
            0xe000_ed00 => 0x411f_c231,
            0xe000_ed04 => {
                let w = self.waiting().unwrap_or(0) as u32;
                self.ipsr as u32 | w << 12 | u32::from(self.pending >> 16 != 0) << 22 | ((self.pending >> SYSTICK & 1) as u32) << 26 | ((self.pending >> PENDSV & 1) as u32) << 28
            }
            0xe000_ed08 => self.vtor,
            0xe000_ed0c => 0xfa05_0000 | u32::from(self.prigroup) << 8,
            0xe000_ed10 => self.scr,
            0xe000_ed14 => self.ccr,
            0xe000_ed18..=0xe000_ed23 => self.prio_word(4 + (at - 0xe000_ed18) as usize),
            0xe000_ed24 => self.shcsr,
            0xe000_edfc => self.demcr,
            // DBGMCU_IDCODE: a medium-density STM32F1
            0xe004_2000 => 0x2003_6410,
            _ => 0,
        }
    }
    fn prio_word(&self, k: usize) -> u32 {
        (0..4).fold(0, |w, i| w | u32::from(self.prio.get(k + i).copied().unwrap_or(0)) << (8 * i))
    }
    fn set_prio(&mut self, k: usize, size: u32, v: u32) {
        for i in 0..size as usize {
            if let Some(p) = self.prio.get_mut(k + i) {
                // the STM32F1 has the upper four bits
                *p = (v >> (8 * i)) as u8 & 0xf0;
            }
        }
    }
    fn system_write(&mut self, at: u32, size: u32, v: u32) {
        let bits = |v: u32, n: u32| u128::from(v) << (16 + 32 * n);
        let n = (at & 4) >> 2;
        self.look = true;
        match at {
            0xe000_1000 => {
                if (self.dwt ^ v) & 1 != 0 {
                    self.cyccnt_at = self.cycles.wrapping_sub(self.cyccnt_at);
                }
                self.dwt = 0x4000_0000 | v & 0xfff_ffff;
            }
            0xe000_1004 => self.cyccnt_at = if self.dwt & 1 != 0 { self.cycles.wrapping_sub(u64::from(v)) } else { u64::from(v) },
            0xe000_e010 => {
                let was = self.tick.0;
                self.tick.0 = v & 7;
                if (was ^ v) & 5 != 0 {
                    self.tick_start();
                }
            }
            0xe000_e014 => {
                let stood = self.tick.1 == 0;
                self.tick.1 = v & 0xff_ffff;
                if stood {
                    self.tick_start();
                }
            }
            0xe000_e018 => {
                self.tick_flag = false;
                self.tick_start();
            }
            0xe000_e100..=0xe000_e107 => self.enabled |= bits(v, n),
            0xe000_e180..=0xe000_e187 => self.enabled &= !bits(v, n),
            0xe000_e200..=0xe000_e207 => self.pending |= bits(v, n),
            0xe000_e280..=0xe000_e287 => self.pending = self.pending & !bits(v, n) | u128::from(self.up) << 16 & bits(v, n),
            0xe000_e400..=0xe000_e43f => self.set_prio(16 + (at - 0xe000_e400) as usize, size, v),
            0xe000_ef00 => self.pending |= 1 << (16 + (v & 0x1ff) % 64),
            0xe000_ed04 => {
                for (bit, k) in [(28, PENDSV), (26, SYSTICK), (31, 2)] {
                    if v >> bit & 1 != 0 {
                        self.pending |= 1 << k;
                    }
                }
                for (bit, k) in [(27, PENDSV), (25, SYSTICK)] {
                    if v >> bit & 1 != 0 {
                        self.pending &= !(1 << k);
                    }
                }
            }
            0xe000_ed08 => self.vtor = v & 0x3fff_ff80,
            0xe000_ed0c if v >> 16 == 0x5fa => {
                self.prigroup = (v >> 8 & 7) as u8;
                self.reset |= v & 5 != 0;
            }
            0xe000_ed10 => self.scr = v,
            0xe000_ed14 => self.ccr = v,
            0xe000_ed18..=0xe000_ed23 => self.set_prio(4 + (at - 0xe000_ed18) as usize, size, v),
            0xe000_ed24 => self.shcsr = v,
            0xe000_edfc => self.demcr = v,
            _ => {}
        }
    }

    // ------------------------------------------------------------------ memory

    fn load(&mut self, bus: &mut impl Bus, at: u32, size: u32) -> Done<u32> {
        if at >> 20 == 0xe00 {
            let w = self.system_read(at & !3) >> (8 * (at & 3));
            return Ok(if size == 4 { w } else { w & ((1 << (8 * size)) - 1) });
        }
        bus.read(at, size).ok_or(Trap::Memory(at))
    }
    fn store(&mut self, bus: &mut impl Bus, at: u32, size: u32, v: u32) -> Done {
        if at >> 20 == 0xe00 {
            self.system_write(at, size, v);
            return Ok(());
        }
        bus.write(at, size, v).ok_or(Trap::Memory(at))
    }
    fn fetch32(&mut self, bus: &mut impl Bus, at: u32) -> Done<u32> {
        self.load(bus, at, 4)
    }

    // ------------------------------------------------------------------ arithmetic

    fn nz(&mut self, r: u32) {
        (self.n, self.z) = (r >> 31 != 0, r == 0);
    }
    /// a + b + carry with all flags.
    fn add(&mut self, a: u32, b: u32, carry: bool, s: bool) -> u32 {
        let (x, c1) = a.overflowing_add(b);
        let (r, c2) = x.overflowing_add(u32::from(carry));
        if s {
            self.nz(r);
            self.c = c1 || c2;
            self.v = (a ^ r) & (b ^ r) & 0x8000_0000 != 0;
        }
        r
    }
    /// A shift by 0 to 255 places, and the bit that fell out last.
    fn shift(v: u32, kind: u32, by: u32, carry: bool) -> (u32, bool) {
        if by == 0 {
            return (v, carry);
        }
        match kind {
            0 => (v.checked_shl(by).unwrap_or(0), by <= 32 && (u64::from(v) << by) >> 32 & 1 != 0),
            1 => (v.checked_shr(by).unwrap_or(0), by <= 32 && v >> (by - 1) & 1 != 0),
            2 => {
                let by = by.min(32);
                ((i64::from(v as i32) >> by) as u32, i64::from(v as i32) >> (by - 1) & 1 != 0)
            }
            _ => {
                let r = v.rotate_right(by & 31);
                (r, r >> 31 != 0)
            }
        }
    }
    /// A shift as an instruction encodes it: 0 means 32 places, or RRX.
    fn shift_imm(&self, v: u32, kind: u32, by: u32) -> (u32, bool) {
        match (kind, by) {
            (1 | 2, 0) => Self::shift(v, kind, 32, self.c),
            (3, 0) => (v >> 1 | u32::from(self.c) << 31, v & 1 != 0),
            _ => Self::shift(v, kind, by, self.c),
        }
    }
    fn condition(&self, cond: u32) -> bool {
        let yes = match cond >> 1 {
            0 => self.z,
            1 => self.c,
            2 => self.n,
            3 => self.v,
            4 => self.c && !self.z,
            5 => self.n == self.v,
            6 => self.n == self.v && !self.z,
            _ => return true,
        };
        yes != (cond & 1 != 0)
    }
    /// A register as an operand: the PC reads 4 ahead of the instruction.
    fn reg(&self, k: u32, pc: u32) -> u32 {
        if k == 15 {
            pc + 4
        } else {
            self.r[k as usize]
        }
    }
    fn set(&mut self, k: u32, v: u32) {
        self.r[k as usize] = if k == 13 { v & !3 } else { v };
    }
    /// A jump to an address with the Thumb bit, or out of an exception.
    fn jump(&mut self, bus: &mut impl Bus, to: u32) -> Done {
        self.cycles += 2;
        if to >> 28 == 15 && self.ipsr != 0 {
            return self.leave(bus, to);
        }
        if to & 1 == 0 {
            return Err(Trap::Memory(to));
        }
        self.r[15] = to & !1;
        Ok(())
    }

    // ------------------------------------------------------------------ instructions

    pub fn step(&mut self, bus: &mut impl Bus) -> Done {
        let pc = self.r[15];
        let op = u32::from(bus.code(pc).ok_or(Trap::Memory(pc))?);
        let long = op >> 11 >= 0x1d;
        let low = if long { u32::from(bus.code(pc + 2).ok_or(Trap::Memory(pc + 2))?) } else { 0 };
        self.r[15] = pc + if long { 4 } else { 2 };
        self.cycles += 1;
        let inside = self.it & 15 != 0;
        if inside {
            let run = self.condition(u32::from(self.it >> 4));
            self.it = if self.it & 7 == 0 { 0 } else { self.it & 0xe0 | self.it << 1 & 0x1f };
            if !run {
                return Ok(());
            }
        }
        if long {
            self.long(bus, op, low, pc)
        } else {
            self.short(bus, op, pc, !inside)
        }
    }

    /// 16-bit instructions. `s`: they set the flags, as they do outside an IT block.
    fn short(&mut self, bus: &mut impl Bus, op: u32, pc: u32, s: bool) -> Done {
        let lo = |at: u32| op >> at & 7;
        let (rd, rn) = (lo(0), lo(3));
        let imm5 = op >> 6 & 31;
        match op >> 11 {
            0..=2 => {
                let (v, c) = self.shift_imm(self.r[rn as usize], op >> 11 & 3, imm5);
                self.set(rd, v);
                if s {
                    self.nz(v);
                    self.c = c;
                }
            }
            3 => {
                let (a, b) = (self.r[rn as usize], if op & 0x400 != 0 { lo(6) } else { self.r[lo(6) as usize] });
                let v = if op & 0x200 != 0 { self.add(a, !b, true, s) } else { self.add(a, b, false, s) };
                self.set(rd, v);
            }
            4..=7 => {
                let (d, k) = (lo(8), op & 0xff);
                let a = self.r[d as usize];
                match op >> 11 & 3 {
                    0 => {
                        self.set(d, k);
                        if s {
                            self.nz(k);
                        }
                    }
                    1 => {
                        self.add(a, !k, true, true);
                    }
                    2 => {
                        let v = self.add(a, k, false, s);
                        self.set(d, v);
                    }
                    _ => {
                        let v = self.add(a, !k, true, s);
                        self.set(d, v);
                    }
                }
            }
            8 if op & 0x400 == 0 => self.alu(op >> 6 & 15, rd, rn, s),
            8 => {
                let (d, m) = (op >> 4 & 8 | rd, op >> 3 & 15);
                let b = self.reg(m, pc);
                match op >> 8 & 3 {
                    0 => {
                        let v = self.reg(d, pc).wrapping_add(b);
                        if d == 15 {
                            return self.jump(bus, v | 1);
                        }
                        self.set(d, v);
                    }
                    1 => {
                        self.add(self.reg(d, pc), !b, true, true);
                    }
                    2 if d == 15 => return self.jump(bus, b | 1),
                    2 => self.set(d, b),
                    _ => {
                        if op & 0x80 != 0 {
                            self.r[14] = self.r[15] | 1;
                        }
                        return self.jump(bus, b);
                    }
                }
            }
            9 => {
                let v = self.load(bus, ((pc + 4) & !3) + 4 * (op & 0xff), 4)?;
                self.set(lo(8), v);
                self.cycles += 1;
            }
            10 | 11 => {
                let at = self.r[rn as usize].wrapping_add(self.r[lo(6) as usize]);
                self.cycles += 1;
                match op >> 9 & 7 {
                    n @ 0..=2 => return self.store(bus, at, [4, 2, 1][n as usize], self.r[rd as usize]),
                    3 => self.r[rd as usize] = self.load(bus, at, 1)? as i8 as u32,
                    n @ 4..=6 => self.r[rd as usize] = self.load(bus, at, [4, 2, 1][n as usize - 4])?,
                    _ => self.r[rd as usize] = self.load(bus, at, 2)? as i16 as u32,
                }
            }
            12..=17 => {
                let size = [4, 1, 2][(op >> 12) as usize - 6];
                let at = self.r[rn as usize].wrapping_add(imm5 * size);
                self.cycles += 1;
                if op & 0x800 == 0 {
                    return self.store(bus, at, size, self.r[rd as usize]);
                }
                self.r[rd as usize] = self.load(bus, at, size)?;
            }
            18 | 19 => {
                let at = self.r[13].wrapping_add(4 * (op & 0xff));
                self.cycles += 1;
                if op & 0x800 == 0 {
                    return self.store(bus, at, 4, self.r[lo(8) as usize]);
                }
                self.r[lo(8) as usize] = self.load(bus, at, 4)?;
            }
            20 => self.r[lo(8) as usize] = ((pc + 4) & !3) + 4 * (op & 0xff),
            21 => self.r[lo(8) as usize] = self.r[13].wrapping_add(4 * (op & 0xff)),
            22 | 23 => return self.misc(bus, op, pc),
            24 | 25 => {
                let (n, list) = (lo(8), op & 0xff);
                let at = self.r[n as usize];
                let store = op & 0x800 == 0;
                self.multiple(bus, at, list, store)?;
                if store || list >> n & 1 == 0 {
                    self.r[n as usize] = at.wrapping_add(4 * list.count_ones());
                }
            }
            26 | 27 => match op >> 8 & 15 {
                14 => return Err(Trap::Undefined(op)),
                15 => {
                    self.pending |= 1 << SVCALL;
                    self.look = true;
                }
                cond => {
                    if self.condition(cond) {
                        self.r[15] = (pc + 4).wrapping_add(((op as u8 as i8 as i32) << 1) as u32);
                        self.cycles += 2;
                    }
                }
            },
            28 => {
                self.r[15] = (pc + 4).wrapping_add(((op << 21) as i32 >> 20) as u32);
                self.cycles += 2;
            }
            _ => return Err(Trap::Undefined(op)),
        }
        Ok(())
    }

    fn alu(&mut self, op: u32, rd: u32, rm: u32, s: bool) {
        let (a, b) = (self.r[rd as usize], self.r[rm as usize]);
        let by_reg = |kind| Self::shift(a, kind, b & 0xff, self.c);
        let v = match op {
            0 | 8 => a & b,
            1 => a ^ b,
            n @ (2..=4 | 7) => {
                let (v, c) = by_reg(if n == 7 { 3 } else { n - 2 });
                if s {
                    self.c = c;
                }
                v
            }
            5 => {
                self.r[rd as usize] = self.add(a, b, self.c, s);
                return;
            }
            6 => {
                self.r[rd as usize] = self.add(a, !b, self.c, s);
                return;
            }
            9 => {
                self.r[rd as usize] = self.add(!b, 0, true, s);
                return;
            }
            10 | 11 => {
                self.add(a, if op == 10 { !b } else { b }, op == 10, true);
                return;
            }
            12 => a | b,
            13 => a.wrapping_mul(b),
            14 => a & !b,
            _ => !b,
        };
        if s || op == 8 {
            self.nz(v);
        }
        if op != 8 {
            self.r[rd as usize] = v;
        }
    }

    /// 1011 xxxx xxxx xxxx
    fn misc(&mut self, bus: &mut impl Bus, op: u32, pc: u32) -> Done {
        let (rd, m) = (op & 7, (op >> 3 & 7) as usize);
        match op >> 8 & 15 {
            0 => {
                let k = 4 * (op & 0x7f);
                self.r[13] = if op & 0x80 != 0 { self.r[13].wrapping_sub(k) } else { self.r[13].wrapping_add(k) };
            }
            1 | 3 | 9 | 11 => {
                if (self.r[rd as usize] == 0) != (op & 0x800 != 0) {
                    self.r[15] = pc + 4 + (op >> 2 & 0x3e | op >> 3 & 0x40);
                    self.cycles += 2;
                }
            }
            2 => {
                let v = self.r[m];
                self.r[rd as usize] = match op >> 6 & 3 {
                    0 => v as i16 as u32,
                    1 => v as i8 as u32,
                    2 => v & 0xffff,
                    _ => v & 0xff,
                };
            }
            4 | 5 => {
                let list = op & 0xff | (op >> 8 & 1) << 14;
                let at = self.r[13].wrapping_sub(4 * list.count_ones());
                self.multiple(bus, at, list, true)?;
                self.r[13] = at;
            }
            6 if op & 0xffe8 == 0xb660 => {
                let on = op & 0x10 != 0;
                if op & 2 != 0 {
                    self.primask = on;
                }
                if op & 1 != 0 {
                    self.faultmask = on;
                }
                self.look = true;
            }
            10 => {
                let v = self.r[m];
                self.r[rd as usize] = match op >> 6 & 3 {
                    0 => v.swap_bytes(),
                    1 => v.swap_bytes().rotate_left(16),
                    3 => (v as u16).swap_bytes() as i16 as u32,
                    _ => return Err(Trap::Undefined(op)),
                };
            }
            12 | 13 => {
                let list = op & 0xff | (op >> 8 & 1) << 15;
                let at = self.r[13];
                self.r[13] = at.wrapping_add(4 * list.count_ones());
                self.multiple(bus, at, list, false)?;
            }
            14 => return Err(Trap::Breakpoint),
            15 if op & 15 != 0 => self.it = op as u8,
            15 => self.hint(op >> 4 & 15),
            _ => return Err(Trap::Undefined(op)),
        }
        Ok(())
    }

    fn hint(&mut self, n: u32) {
        match n {
            2 if std::mem::take(&mut self.event) => {}
            2 | 3 => (self.sleeping, self.look) = (true, true),
            4 => self.event = true,
            _ => {}
        }
    }

    /// Registers of `list` to or from memory, lowest first. The PC comes last and jumps.
    fn multiple(&mut self, bus: &mut impl Bus, mut at: u32, list: u32, store: bool) -> Done {
        self.cycles += u64::from(list.count_ones());
        for k in 0..16 {
            if list >> k & 1 == 0 {
                continue;
            }
            if store {
                self.store(bus, at, 4, self.r[k])?;
            } else {
                let v = self.load(bus, at, 4)?;
                if k == 15 {
                    return self.jump(bus, v);
                }
                self.r[k] = v;
            }
            at = at.wrapping_add(4);
        }
        Ok(())
    }

    /// 32-bit instructions: the two halfwords.
    fn long(&mut self, bus: &mut impl Bus, a: u32, b: u32, pc: u32) -> Done {
        match a >> 11 & 3 {
            1 if a & 0x400 != 0 => Err(Trap::Undefined(a << 16 | b)),
            1 if a & 0x200 != 0 => {
                let (v, c) = self.shift_imm(self.r[(b & 15) as usize], b >> 4 & 3, b >> 10 & 0x1c | b >> 6 & 3);
                self.process(a, b, v, c)
            }
            1 if a & 0x40 == 0 => {
                let (n, store) = (a & 15, a & 0x10 == 0);
                let down = a & 0x100 != 0;
                let len = 4 * b.count_ones();
                let base = self.r[n as usize];
                let at = if down { base.wrapping_sub(len) } else { base };
                let after = if down { at } else { base.wrapping_add(len) };
                if !store && a & 0x20 != 0 {
                    // before the jump: returning from an exception reads the stack pointer
                    self.set(n, after);
                }
                self.multiple(bus, at, b, store)?;
                if store && a & 0x20 != 0 {
                    self.set(n, after);
                }
                Ok(())
            }
            1 => self.dual(bus, a, b, pc),
            2 if b & 0x8000 != 0 => self.branch(bus, a, b, pc),
            2 if a & 0x200 == 0 => {
                let k = a << 1 & 0x800 | b >> 4 & 0x700 | b & 0xff;
                let (v, c) = match k >> 8 {
                    0 => (k & 0xff, self.c),
                    1 => ((k & 0xff) * 0x1_0001, self.c),
                    2 => ((k & 0xff) * 0x100_0100, self.c),
                    3 => ((k & 0xff) * 0x101_0101, self.c),
                    _ => {
                        let v = (k & 0x7f | 0x80).rotate_right(k >> 7);
                        (v, v >> 31 != 0)
                    }
                };
                self.process(a, b, v, c)
            }
            2 => self.plain(a, b, pc),
            _ if a & 0x600 == 0 => self.single(bus, a, b, pc),
            _ if a & 0x700 == 0x200 => self.by_register(a, b),
            _ if a & 0x700 == 0x300 => self.multiply(a, b),
            _ => Err(Trap::Undefined(a << 16 | b)),
        }
    }

    /// Data processing with a ready second operand and its carry.
    fn process(&mut self, a: u32, b: u32, y: u32, carry: bool) -> Done {
        let (op, s, n, d) = (a >> 5 & 15, a & 0x10 != 0, a & 15, b >> 8 & 15);
        let x = self.r[n as usize];
        let v = match op {
            0 => x & y,
            1 => x & !y,
            2 if n == 15 => y,
            2 => x | y,
            3 if n == 15 => !y,
            3 => x | !y,
            4 => x ^ y,
            8 => self.add(x, y, false, s),
            10 => self.add(x, y, self.c, s),
            11 => self.add(x, !y, self.c, s),
            13 => self.add(x, !y, true, s),
            14 => self.add(!x, y, true, s),
            _ => return Err(Trap::Undefined(a << 16 | b)),
        };
        if s && op < 8 {
            self.nz(v);
            self.c = carry;
        }
        // with the PC as target only the flags count (TST, TEQ, CMN, CMP)
        if d != 15 {
            self.set(d, v);
        }
        Ok(())
    }

    /// Plain 12 and 16-bit immediates, bit fields, saturation.
    fn plain(&mut self, a: u32, b: u32, pc: u32) -> Done {
        let (n, d) = (a & 15, b >> 8 & 15);
        let k = a << 1 & 0x800 | b >> 4 & 0x700 | b & 0xff;
        let x = if n == 15 { (pc + 4) & !3 } else { self.r[n as usize] };
        let (lsb, last) = (b >> 10 & 0x1c | b >> 6 & 3, b & 31);
        let v = match a >> 4 & 31 {
            0 => x.wrapping_add(k),
            10 => x.wrapping_sub(k),
            4 => k | n << 12,
            12 => self.r[d as usize] & 0xffff | (k | n << 12) << 16,
            op @ (16 | 18 | 24 | 26) => {
                let y = self.shift_imm_signed(x, op & 2 != 0, lsb);
                let (low, high) = if op < 24 { (-(1i64 << last), (1i64 << last) - 1) } else { (0, (1i64 << last) - 1) };
                let r = i64::from(y).clamp(low, high);
                self.q |= r != i64::from(y);
                r as u32
            }
            20 => ((x << (31 - (lsb + last).min(31))) as i32 >> (31 - last)) as u32,
            28 => x << (31 - (lsb + last).min(31)) >> (31 - last),
            22 => {
                if last < lsb {
                    return Err(Trap::Undefined(a << 16 | b));
                }
                let mask = (u32::MAX >> (31 - (last - lsb))) << lsb;
                let from = if n == 15 { 0 } else { x << lsb };
                self.r[d as usize] & !mask | from & mask
            }
            _ => return Err(Trap::Undefined(a << 16 | b)),
        };
        self.set(d, v);
        Ok(())
    }
    fn shift_imm_signed(&self, x: u32, right: bool, by: u32) -> i32 {
        if right {
            self.shift_imm(x, 2, by).0 as i32
        } else {
            (x << by) as i32
        }
    }

    fn branch(&mut self, bus: &mut impl Bus, a: u32, b: u32, pc: u32) -> Done {
        let (s, j1, j2) = (a >> 10 & 1, b >> 13 & 1, b >> 11 & 1);
        if b & 0x1000 != 0 {
            // B.W and BL: 25 bits
            let (i1, i2) = (1 ^ j1 ^ s, 1 ^ j2 ^ s);
            let off = s << 24 | i1 << 23 | i2 << 22 | (a & 0x3ff) << 12 | (b & 0x7ff) << 1;
            if b & 0x4000 != 0 {
                self.r[14] = self.r[15] | 1;
            }
            self.r[15] = (pc + 4).wrapping_add(((off << 7) as i32 >> 7) as u32);
            self.cycles += 2;
            return Ok(());
        }
        if b & 0x4000 != 0 {
            return Err(Trap::Undefined(a << 16 | b));
        }
        if a >> 7 & 7 != 7 {
            if self.condition(a >> 6 & 15) {
                let off = s << 20 | j2 << 19 | j1 << 18 | (a & 0x3f) << 12 | (b & 0x7ff) << 1;
                self.r[15] = (pc + 4).wrapping_add(((off << 11) as i32 >> 11) as u32);
                self.cycles += 2;
            }
            return Ok(());
        }
        match a >> 4 & 0x7f {
            0x38 | 0x39 => self.to_special(b & 0xff, self.r[(a & 15) as usize], b >> 10 & 3),
            0x3a => self.hint(b & 0xff),
            0x3b => {
                if b >> 4 & 15 == 2 {
                    self.exclusive = false;
                }
            }
            0x3e | 0x3f => {
                let v = self.special(b & 0xff);
                self.set(b >> 8 & 15, v);
            }
            _ => return Err(Trap::Undefined(a << 16 | b)),
        }
        let _ = bus;
        Ok(())
    }

    fn special(&self, n: u32) -> u32 {
        let process = self.on_process();
        match n {
            0..=3 => self.psr() & (if n & 1 != 0 { 0x1ff } else { 0 } | 0xf800_0000),
            5 | 6 => self.psr() & if n == 5 { 0x1ff } else { 0 },
            7 => self.psr() & 0x1ff,
            8 => if process { self.other_sp } else { self.r[13] },
            9 => if process { self.r[13] } else { self.other_sp },
            16 => u32::from(self.primask),
            17 | 18 => u32::from(self.basepri),
            19 => u32::from(self.faultmask),
            20 => u32::from(self.unprivileged) | u32::from(self.process_stack) << 1,
            _ => 0,
        }
    }
    fn to_special(&mut self, n: u32, v: u32, mask: u32) {
        let process = self.on_process();
        let privileged = self.ipsr != 0 || !self.unprivileged;
        match n {
            0..=3 if mask & 2 != 0 => self.set_flags(v),
            _ if !privileged => {}
            8 if process => self.other_sp = v & !3,
            8 => self.r[13] = v & !3,
            9 if process => self.r[13] = v & !3,
            9 => self.other_sp = v & !3,
            16 => self.primask = v & 1 != 0,
            17 => self.basepri = v as u8 & 0xf0,
            18 => {
                let p = v as u8 & 0xf0;
                if p != 0 && (self.basepri == 0 || p < self.basepri) {
                    self.basepri = p;
                }
            }
            19 => self.faultmask = v & 1 != 0,
            20 => {
                self.unprivileged = v & 1 != 0;
                if self.ipsr == 0 && self.process_stack != (v & 2 != 0) {
                    self.process_stack = v & 2 != 0;
                    std::mem::swap(&mut self.r[13], &mut self.other_sp);
                }
            }
            _ => {}
        }
        self.look = true;
    }

    /// LDRD, STRD, exclusive access and table jumps.
    fn dual(&mut self, bus: &mut impl Bus, a: u32, b: u32, pc: u32) -> Done {
        let (n, t, t2, load) = (a & 15, b >> 12, b >> 8 & 15, a & 0x10 != 0);
        let k = 4 * (b & 0xff);
        self.cycles += 2;
        if a & 0x120 == 0 {
            let x = self.reg(n, pc);
            if a & 0x80 == 0 {
                // LDREX and STREX
                return self.alone(bus, load, x.wrapping_add(k), 4, t, t2);
            }
            return match (b >> 4 & 15, load) {
                (w @ (0 | 1), true) => {
                    let size = 1 + w;
                    let off = self.load(bus, x.wrapping_add(self.r[(b & 15) as usize].wrapping_mul(size)), size)?;
                    self.r[15] = pc + 4 + 2 * off;
                    Ok(())
                }
                (w @ (4 | 5), _) => self.alone(bus, load, x, w - 3, t, b & 15),
                _ => Err(Trap::Undefined(a << 16 | b)),
            };
        }
        let x = if n == 15 { (pc + 4) & !3 } else { self.r[n as usize] };
        let moved = if a & 0x80 != 0 { x.wrapping_add(k) } else { x.wrapping_sub(k) };
        let at = if a & 0x100 != 0 { moved } else { x };
        if load {
            let v = (self.load(bus, at, 4)?, self.load(bus, at.wrapping_add(4), 4)?);
            self.set(t, v.0);
            self.set(t2, v.1);
        } else {
            self.store(bus, at, 4, self.r[t as usize])?;
            self.store(bus, at.wrapping_add(4), 4, self.r[t2 as usize])?;
        }
        if a & 0x20 != 0 {
            self.set(n, moved);
        }
        Ok(())
    }
    fn alone(&mut self, bus: &mut impl Bus, load: bool, at: u32, size: u32, t: u32, d: u32) -> Done {
        if load {
            let v = self.load(bus, at, size)?;
            self.set(t, v);
            self.exclusive = true;
        } else {
            let ok = std::mem::take(&mut self.exclusive);
            if ok {
                self.store(bus, at, size, self.r[t as usize])?;
            }
            self.set(d, u32::from(!ok));
        }
        Ok(())
    }

    fn single(&mut self, bus: &mut impl Bus, a: u32, b: u32, pc: u32) -> Done {
        let (n, t, load) = (a & 15, b >> 12, a & 0x10 != 0);
        let Some(&size) = [1, 2, 4].get((a >> 5 & 3) as usize) else { return Err(Trap::Undefined(a << 16 | b)) };
        self.cycles += 1;
        let k12 = b & 0xfff;
        let mut back = None;
        let at = if n == 15 {
            let base = (pc + 4) & !3;
            if a & 0x80 != 0 {
                base + k12
            } else {
                base.wrapping_sub(k12)
            }
        } else if a & 0x80 != 0 {
            self.r[n as usize].wrapping_add(k12)
        } else if b & 0x800 != 0 {
            let x = self.r[n as usize];
            let moved = if b & 0x200 != 0 { x.wrapping_add(b & 0xff) } else { x.wrapping_sub(b & 0xff) };
            if b & 0x100 != 0 {
                back = Some(moved);
            }
            if b & 0x400 != 0 {
                moved
            } else {
                x
            }
        } else {
            self.r[n as usize].wrapping_add(self.r[(b & 15) as usize] << (b >> 4 & 3))
        };
        if !load {
            self.store(bus, at, size, self.r[t as usize])?;
            if let Some(m) = back {
                self.set(n, m);
            }
            return Ok(());
        }
        if t == 15 && size != 4 {
            // a preload hint
            return Ok(());
        }
        let v = self.load(bus, at, size)?;
        if let Some(m) = back {
            self.set(n, m);
        }
        if t == 15 {
            return self.jump(bus, v);
        }
        let v = match (a & 0x100 != 0, size) {
            (true, 1) => v as i8 as u32,
            (true, 2) => v as i16 as u32,
            _ => v,
        };
        self.set(t, v);
        Ok(())
    }

    fn by_register(&mut self, a: u32, b: u32) -> Done {
        let (x, d, y) = (self.r[(a & 15) as usize], b >> 8 & 15, self.r[(b & 15) as usize]);
        let v = match (a >> 4 & 15, b >> 4 & 15) {
            (op @ 0..=7, 0) => {
                let (v, c) = Self::shift(x, op >> 1, y & 0xff, self.c);
                if op & 1 != 0 {
                    self.nz(v);
                    self.c = c;
                }
                v
            }
            (op @ (0 | 1 | 4 | 5), rot @ 8..=11) if a & 15 == 15 => {
                let v = y.rotate_right(8 * (rot & 3));
                match op {
                    0 => v as i16 as u32,
                    1 => v & 0xffff,
                    4 => v as i8 as u32,
                    _ => v & 0xff,
                }
            }
            (9, 8) => y.swap_bytes(),
            (9, 9) => y.swap_bytes().rotate_left(16),
            (9, 10) => y.reverse_bits(),
            (9, 11) => (y as u16).swap_bytes() as i16 as u32,
            (11, 8) => y.leading_zeros(),
            _ => return Err(Trap::Undefined(a << 16 | b)),
        };
        self.set(d, v);
        Ok(())
    }

    fn multiply(&mut self, a: u32, b: u32) -> Done {
        let (x, y) = (self.r[(a & 15) as usize], self.r[(b & 15) as usize]);
        let (hi, lo) = (b >> 8 & 15, b >> 12);
        let wide = u64::from(self.r[hi as usize]) << 32 | u64::from(self.r[lo as usize]);
        let signed = (i64::from(x as i32) * i64::from(y as i32)) as u64;
        let unsigned = u64::from(x) * u64::from(y);
        self.cycles += 2;
        let r = match (a >> 4 & 15, b >> 4 & 15) {
            (0, 0) => {
                let add = if lo == 15 { 0 } else { self.r[lo as usize] };
                self.set(hi, x.wrapping_mul(y).wrapping_add(add));
                return Ok(());
            }
            (0, 1) => {
                self.set(hi, self.r[lo as usize].wrapping_sub(x.wrapping_mul(y)));
                return Ok(());
            }
            (9, 15) => {
                self.cycles += 4;
                self.set(hi, if y == 0 { 0 } else { (x as i32).wrapping_div(y as i32) as u32 });
                return Ok(());
            }
            (11, 15) => {
                self.cycles += 4;
                self.set(hi, x.checked_div(y).unwrap_or(0));
                return Ok(());
            }
            (8, 0) => signed,
            (10, 0) => unsigned,
            (12, 0) => wide.wrapping_add(signed),
            (14, 0) => wide.wrapping_add(unsigned),
            _ => return Err(Trap::Undefined(a << 16 | b)),
        };
        self.set(lo, r as u32);
        self.set(hi, (r >> 32) as u32);
        Ok(())
    }
}
