//! Displays on the sheet: which GPIOs they are wired to, their controllers, and the picture on the glass.
//!
//! A controller gets only what the firmware sends on the pins it is wired to. SSD1306 and ILI9341 come from the emulator
//! (`esp_soc::devices`), the HD44780 and the XPT2046 touch controller are here.
use esp_periph::i2c::I2cDevice;
use esp_soc::board::{BoardModel, SpiPins, VirtualCycle};
use esp_soc::devices::ssd1306::{Ssd1306, Ssd1306Shared, Ssd1306State};
use esp_soc::devices::DcsPanel;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::rc::Rc;

/// The GPIOs of a display on SPI. `cs` and `reset` are `None` when something else holds them (chip select at ground).
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Spi {
    pub clk: u8,
    pub mosi: u8,
    pub dc: u8,
    pub cs: Option<u8>,
    pub reset: Option<u8>,
}

/// The GPIOs of an XPT2046 touch controller.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Touch {
    pub clk: u8,
    pub mosi: u8,
    pub miso: u8,
    pub cs: Option<u8>,
    pub irq: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    OledI2c {
        sda: u8,
        scl: u8,
        addr: u8,
    },
    OledSpi(Spi),
    Tft {
        spi: Spi,
        touch: Option<Touch>,
    },
    /// data pins D0 to D7; 4-bit wiring leaves the first four out
    Lcd {
        rs: u8,
        e: u8,
        rw: Option<u8>,
        d: [Option<u8>; 8],
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Screen {
    pub id: String,
    #[serde(flatten)]
    pub kind: Kind,
}

/// What a display shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Picture {
    /// RGB565, rows from the top, as the module is held for this picture: `turn` quarter turns clockwise from upright
    Pixels { w: usize, h: usize, turn: u8, rgb565: Vec<u16> },
    /// 2 rows of 16 character codes and the 8 characters the firmware drew itself (8 rows of 5 bits each)
    Text { on: bool, codes: Vec<u8>, own: Vec<u8> },
}

const TFT: (usize, usize) = (240, 320);

/// HD44780 character LCD, write side: `LiquidCrystal` and most drivers never read it.
struct Lcd {
    dd: [u8; 80],
    cg: [u8; 64],
    ac: u8,
    to_cg: bool,
    inc: bool,
    shift_on_write: bool,
    on: bool,
    wide: bool,
    two_lines: bool,
    shift: i32,
    high: Option<u8>,
    version: u64,
}

impl Lcd {
    fn new() -> Lcd {
        Lcd { dd: [b' '; 80], cg: [0; 64], ac: 0, to_cg: false, inc: true, shift_on_write: false, on: false, wide: true, two_lines: false, shift: 0, high: None, version: 0 }
    }
    /// E fell with `bits` on D7 to D0.
    fn latch(&mut self, rs: bool, bits: u8) {
        if self.wide {
            return self.byte(rs, bits);
        }
        match self.high.take() {
            None => self.high = Some(bits & 0xf0),
            Some(h) => self.byte(rs, h | bits >> 4),
        }
    }
    fn step(&mut self, up: bool) {
        let last = if self.two_lines { [0x27, 0x67] } else { [0x4f, 0x4f] };
        let next = if self.two_lines { [0x40, 0x00] } else { [0, 0] };
        self.ac = match (up, self.ac) {
            (true, a) if a == last[0] => next[0],
            (true, a) if a == last[1] => next[1],
            (true, a) => (a + 1) & 0x7f,
            (false, 0) => last[1],
            (false, 0x40) if self.two_lines => last[0],
            (false, a) => a - 1,
        };
    }
    fn cell(&self, a: u8) -> usize {
        let a = usize::from(a);
        if self.two_lines && a >= 0x40 {
            40 + (a - 0x40) % 40
        } else if self.two_lines {
            a % 40
        } else {
            a % 80
        }
    }
    fn byte(&mut self, rs: bool, b: u8) {
        self.version += 1;
        if rs {
            if self.to_cg {
                self.cg[usize::from(self.ac & 63)] = b & 31;
                self.ac = if self.inc { self.ac + 1 } else { self.ac.wrapping_sub(1) } & 63;
                return;
            }
            let at = self.cell(self.ac);
            self.dd[at] = b;
            self.step(self.inc);
            if self.shift_on_write {
                self.shift += if self.inc { 1 } else { -1 };
            }
            return;
        }
        match b {
            0x80.. => (self.ac, self.to_cg) = (b & 0x7f, false),
            0x40.. => (self.ac, self.to_cg) = (b & 0x3f, true),
            0x20.. => {
                self.wide = b & 0x10 != 0;
                self.two_lines = b & 8 != 0;
                self.high = None;
            }
            0x10.. if b & 8 != 0 => self.shift += if b & 4 != 0 { -1 } else { 1 },
            0x10.. => self.step(b & 4 != 0),
            0x08.. => self.on = b & 4 != 0,
            0x04.. => (self.inc, self.shift_on_write) = (b & 2 != 0, b & 1 != 0),
            0x02.. => (self.ac, self.to_cg, self.shift) = (0, false, 0),
            1 => {
                self.dd = [b' '; 80];
                (self.ac, self.to_cg, self.shift, self.inc) = (0, false, 0, true);
            }
            0 => {}
        }
    }
    fn picture(&self) -> Picture {
        let row = |start: usize| (0..16).map(move |k| start + (k + self.shift).rem_euclid(40) as usize);
        // a one-line display leaves the second row empty
        let codes = row(0).map(|i| self.dd[i]).chain(row(40).map(|i| if self.two_lines { self.dd[i] } else { b' ' })).collect();
        Picture::Text { on: self.on, codes, own: self.cg.to_vec() }
    }
}

/// XPT2046: a control byte (start bit, channel), then 12 bits on MISO after one busy clock. The next control byte may go out
/// while the last bits come in.
#[derive(Default)]
struct Xpt2046 {
    at: Option<(u16, u16)>,
    reply: u16,
}

impl Xpt2046 {
    fn byte(&mut self, tx: u8) -> u8 {
        let out = (self.reply >> 8) as u8;
        self.reply <<= 8;
        if tx & 0x80 != 0 {
            // 12 bits behind the busy clock: bits 14 to 3 of the next 16 clocks
            self.reply = self.sample(tx >> 4 & 7) << 3;
        }
        out
    }
    /// Raw values as the common 2.4 and 2.8 inch modules give them: the glass spans about 200 to 3700 along its long side
    /// (from the pin header down) and 240 to 3800 along its short side (from right to left).
    fn sample(&self, channel: u8) -> u16 {
        let Some((x, y)) = self.at else { return if channel == 4 { 4095 } else { 0 } };
        let span = |v: usize, max: usize, lo: usize, hi: usize| (lo + v.min(max) * (hi - lo) / max) as u16;
        match channel {
            1 => span(usize::from(y), TFT.1 - 1, 200, 3700),
            5 => span(TFT.0 - 1 - usize::from(x).min(TFT.0 - 1), TFT.0 - 1, 240, 3800),
            3 => 1200, // Z1
            4 => 2200, // Z2
            _ => 0,
        }
    }
}

enum Glass {
    Oled { state: Ssd1306Shared, spi: Option<Ssd1306> },
    Tft { panel: Box<DcsPanel>, touch: Xpt2046 },
    Lcd(Box<Lcd>),
}

type Stamp = (u64, u8, bool, bool, bool);

struct Panel {
    screen: Screen,
    glass: Glass,
    /// stamp of the picture given last
    shown: Option<Stamp>,
}

impl Panel {
    fn new(screen: Screen) -> Panel {
        let glass = match &screen.kind {
            Kind::OledI2c { .. } => Glass::Oled { state: Ssd1306Shared::default(), spi: None },
            Kind::OledSpi(_) => {
                let state = Ssd1306Shared::default();
                Glass::Oled { spi: Some(Ssd1306::new(state.clone())), state }
            }
            Kind::Tft { .. } => Glass::Tft { panel: Box::new(DcsPanel::new(TFT.0, TFT.1)), touch: Xpt2046::default() },
            Kind::Lcd { .. } => Glass::Lcd(Box::new(Lcd::new())),
        };
        Panel { screen, glass, shown: None }
    }

    /// Changes with everything that changes the picture.
    fn stamp(&self) -> Stamp {
        match &self.glass {
            Glass::Oled { state, .. } => (state.lock().map_or(0, |s| s.version), 0, true, false, false),
            Glass::Tft { panel: p, .. } => (p.pixels_written, p.madctl, p.on, p.sleeping, p.inverted),
            Glass::Lcd(l) => (l.version, 0, true, false, false),
        }
    }

    fn picture(&self) -> Picture {
        match &self.glass {
            Glass::Oled { state, .. } => {
                let s = state.lock().unwrap_or_else(|e| e.into_inner());
                Picture::Pixels { w: 128, h: usize::from(s.rows), turn: 0, rgb565: s.rgb565(128) }
            }
            Glass::Tft { panel, .. } => tft_picture(panel),
            Glass::Lcd(l) => l.picture(),
        }
    }

    /// The picture, when it is not the one given last.
    fn fresh(&mut self) -> Option<Picture> {
        let now = self.stamp();
        (self.shown.replace(now) != Some(now)).then(|| self.picture())
    }

    fn touch_pins(&self) -> Option<&Touch> {
        match &self.screen.kind {
            Kind::Tft { touch, .. } => touch.as_ref(),
            _ => None,
        }
    }
}

/// Quarter turns clockwise that make what the firmware draws upright.
fn turn(p: &DcsPanel) -> u8 {
    match (p.madctl & 0x20 != 0, p.madctl & 0x80 != 0) {
        (false, false) => 0,
        (true, true) => 1,
        (false, true) => 2,
        (true, false) => 3,
    }
}

fn size(turn: u8) -> (usize, usize) {
    if matches!(turn, 0 | 2) {
        TFT
    } else {
        (TFT.1, TFT.0)
    }
}

/// The glass of an ILI9341 module, turned the way the firmware draws on it (landscape or upside down), as one would hold it.
fn tft_picture(p: &DcsPanel) -> Picture {
    let turn = turn(p);
    let (w, h) = size(turn);
    let mut out = vec![0; w * h];
    if p.on && !p.sleeping {
        for y in 0..h {
            for x in 0..w {
                let (gx, gy) = unturn(x, y, turn);
                // the module's columns run from right to left, and its colour filter is blue first
                let mut c = p.gram[gy * TFT.0 + TFT.0 - 1 - gx];
                if p.inverted {
                    c = !c;
                }
                if p.madctl & 8 == 0 {
                    c = c << 11 | c & 0x07e0 | c >> 11;
                }
                out[y * w + x] = c;
            }
        }
    }
    Picture::Pixels { w, h, turn, rgb565: out }
}

/// From a point of the turned picture to the upright glass.
fn unturn(x: usize, y: usize, turn: u8) -> (usize, usize) {
    match turn {
        1 => (y, TFT.1 - 1 - x),
        2 => (TFT.0 - 1 - x, TFT.1 - 1 - y),
        3 => (TFT.0 - 1 - y, x),
        _ => (x, y),
    }
}

type Panels = Rc<RefCell<Vec<Panel>>>;

/// SPI traffic no display on the sheet listens to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct LostSpi {
    pub clk: Option<u8>,
    pub mosi: Option<u8>,
}

/// The displays, kept by the chip and seen by the emulator as its board.
#[derive(Clone, Default)]
pub(crate) struct Sheet {
    panels: Panels,
    lost: Rc<RefCell<Option<LostSpi>>>,
}

impl Sheet {
    pub fn new(screens: &[Screen]) -> Sheet {
        Sheet { panels: Rc::new(RefCell::new(screens.iter().cloned().map(Panel::new).collect())), lost: Rc::default() }
    }
    pub fn board(&self) -> Box<dyn BoardModel> {
        Box::new(SheetBoard { sheet: self.clone(), levels: 0 })
    }
    /// The pictures that changed since the last call.
    pub fn pictures(&self) -> Vec<(String, Picture)> {
        self.panels.borrow_mut().iter_mut().filter_map(|p| p.fresh().map(|x| (p.screen.id.clone(), x))).collect()
    }
    pub fn lost(&self) -> Option<LostSpi> {
        self.lost.borrow_mut().take()
    }
    /// A finger at a point of the picture last given, or lifted.
    pub fn touch(&self, id: &str, at: Option<(u16, u16)>) {
        for p in self.panels.borrow_mut().iter_mut().filter(|p| p.screen.id == id) {
            if let Glass::Tft { panel, touch } = &mut p.glass {
                let turn = turn(panel);
                let (w, h) = size(turn);
                touch.at = at.map(|(x, y)| {
                    let (gx, gy) = unturn(usize::from(x).min(w - 1), usize::from(y).min(h - 1), turn);
                    (gx as u16, gy as u16)
                });
            }
        }
    }
    pub fn kinds(&self) -> Vec<Kind> {
        self.panels.borrow().iter().map(|p| p.screen.kind.clone()).collect()
    }
    /// The pin is SDA or SCL of a display.
    pub fn on_i2c(&self, pin: u8) -> bool {
        self.panels.borrow().iter().any(|p| matches!(p.screen.kind, Kind::OledI2c { sda, scl, .. } if pin == sda || pin == scl))
    }
    /// The pin clocks or feeds a display on SPI.
    pub fn on_spi(&self, pin: u8) -> bool {
        self.panels.borrow().iter().any(|p| matches!(&p.screen.kind, Kind::OledSpi(s) | Kind::Tft { spi: s, .. } if pin == s.clk || pin == s.mosi))
    }
    /// Levels the displays put on the chip's pins: the touch interrupt, low while a finger is down.
    pub fn outputs(&self) -> Vec<(u8, bool)> {
        self.panels.borrow().iter().filter_map(|p| match &p.glass {
            Glass::Tft { touch, .. } => Some((p.touch_pins()?.irq?, touch.at.is_none())),
            _ => None,
        }).collect()
    }
}

/// An SSD1306 that answers only on its own two wires.
struct OnWires(Ssd1306, (u8, u8));

impl I2cDevice for OnWires {
    fn pins(&self) -> Option<(u8, u8)> {
        Some(self.1)
    }
    fn start(&mut self, read: bool) -> bool {
        self.0.start(read)
    }
    fn write(&mut self, b: u8) -> bool {
        self.0.write(b)
    }
    fn read(&mut self) -> u8 {
        self.0.read()
    }
}

struct SheetBoard {
    sheet: Sheet,
    /// output levels of the GPIOs
    levels: u64,
}

impl SheetBoard {
    fn high(&self, pin: u8) -> bool {
        self.levels >> pin & 1 != 0
    }
}

impl BoardModel for SheetBoard {
    fn name(&self) -> &'static str {
        "sheet"
    }
    fn uses_spi_pins(&self) -> bool {
        true
    }
    fn i2c_devices(&mut self) -> Vec<(u8, u8, Box<dyn I2cDevice>)> {
        let panels = self.sheet.panels.borrow();
        let mut out: Vec<(u8, u8, Box<dyn I2cDevice>)> = Vec::new();
        for p in panels.iter() {
            if let (Kind::OledI2c { sda, scl, addr }, Glass::Oled { state, .. }) = (&p.screen.kind, &p.glass) {
                for bus in 0..2 {
                    out.push((bus, *addr, Box::new(OnWires(Ssd1306::new(state.clone()), (*sda, *scl)))));
                }
            }
        }
        out
    }
    fn gpio_output_at(&mut self, _cycle: VirtualCycle, changes: &[(u8, bool)], _enabled: u64, _output: u64) {
        let panels = self.sheet.panels.clone();
        for &(pin, level) in changes {
            let was = self.high(pin);
            self.levels = self.levels & !(1 << pin) | u64::from(level) << pin;
            if was == level {
                continue;
            }
            for p in panels.borrow_mut().iter_mut() {
                match (&p.screen.kind, &mut p.glass) {
                    (Kind::Tft { spi, .. }, Glass::Tft { panel, .. }) if spi.reset == Some(pin) && !level => panel.reset(),
                    (Kind::OledSpi(spi), Glass::Oled { state, spi: Some(d) }) if spi.reset == Some(pin) && !level => {
                        let (gram, version) = state.lock().map(|s| (s.gram, s.version)).unwrap_or(([[0; 128]; 8], 0));
                        if let Ok(mut s) = state.lock() {
                            *s = Ssd1306State { gram, version: version + 1, ..Default::default() };
                        }
                        *d = Ssd1306::new(state.clone());
                    }
                    (Kind::Lcd { rs, e, rw, d }, Glass::Lcd(lcd)) if *e == pin && !level && !rw.is_some_and(|p| self.high(p)) => {
                        let bits = d.iter().enumerate().fold(0, |b, (k, p)| b | u8::from(p.is_some_and(|p| self.high(p))) << k);
                        lcd.latch(self.high(*rs), bits);
                    }
                    _ => {}
                }
            }
        }
    }
    fn spi_transfer_pins(&mut self, _host: u8, pins: SpiPins, tx: &[u8], rx_len: usize) -> Vec<u8> {
        let mut rx = vec![0xff; rx_len];
        let on = |mask: u64, pin: u8| mask >> pin & 1 != 0;
        let mut heard = false;
        for p in self.sheet.panels.borrow_mut().iter_mut() {
            let touch_pins = p.touch_pins().cloned();
            match (&p.screen.kind, &mut p.glass) {
                (Kind::OledSpi(s), Glass::Oled { spi: Some(d), .. }) if on(pins.sclk, s.clk) && on(pins.mosi, s.mosi) && s.cs.is_none_or(|c| on(pins.cs, c)) => {
                    heard = true;
                    d.start(false);
                    d.write(if self.levels >> s.dc & 1 != 0 { 0x40 } else { 0 });
                    tx.iter().for_each(|&b| {
                        d.write(b);
                    });
                }
                (Kind::Tft { spi: s, .. }, Glass::Tft { panel, touch }) => {
                    if on(pins.sclk, s.clk) && on(pins.mosi, s.mosi) && s.cs.is_none_or(|c| on(pins.cs, c)) {
                        heard = true;
                        panel.dc = self.levels >> s.dc & 1 != 0;
                        tx.iter().for_each(|&b| panel.byte(b));
                    }
                    let Some(t) = touch_pins else { continue };
                    if on(pins.sclk, t.clk) && on(pins.mosi, t.mosi) && t.cs.is_none_or(|c| on(pins.cs, c)) {
                        heard = true;
                        // both directions at once, or the answer behind the question
                        let lag = if rx_len > 0 && rx_len != tx.len() { tx.len() } else { 0 };
                        for k in 0..(lag + rx_len).max(tx.len()) {
                            let out = touch.byte(tx.get(k).copied().unwrap_or(0));
                            if pins.miso == Some(t.miso) && k >= lag && k - lag < rx_len {
                                rx[k - lag] = out;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if !heard && !tx.is_empty() {
            let first = |m: u64| (m != 0).then(|| m.trailing_zeros() as u8);
            *self.sheet.lost.borrow_mut() = Some(LostSpi { clk: first(pins.sclk), mosi: first(pins.mosi) });
        }
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lcd_takes_the_four_bit_start_up_of_liquidcrystal() {
        let mut l = Lcd::new();
        for b in [0x30, 0x30, 0x30, 0x20] {
            l.latch(false, b);
        }
        let mut send = |rs: bool, b: u8| {
            l.latch(rs, b & 0xf0);
            l.latch(rs, b << 4);
        };
        for b in [0x28, 0x0c, 0x01, 0x06] {
            send(false, b);
        }
        b"Hi".iter().for_each(|&b| send(true, b));
        send(false, 0x40);
        (1..=8).for_each(|b| send(true, b));
        send(false, 0x80 | 0x42);
        send(true, 0);
        let Picture::Text { on, codes, own } = l.picture() else { panic!() };
        assert!(on);
        assert_eq!(&codes[..3], b"Hi ");
        assert_eq!(&codes[16..20], [b' ', b' ', 0, b' ']);
        assert_eq!(&own[..9], [1, 2, 3, 4, 5, 6, 7, 8, 0]);
        // scrolled left by one, as scrollDisplayLeft does
        l.latch(false, 0x10);
        l.latch(false, 0x80);
        let Picture::Text { codes, .. } = l.picture() else { panic!() };
        assert_eq!(codes[0], b'i');
    }

    #[test]
    fn turning_back_hits_the_same_spot() {
        assert_eq!(unturn(0, 0, 3), (239, 0));
        assert_eq!(unturn(319, 239, 1), (239, 0));
        assert_eq!(unturn(0, 0, 2), (239, 319));
    }

    #[test]
    fn touch_answers_twelve_bits_behind_the_busy_clock() {
        let mut t = Xpt2046 { at: Some((239, 319)), reply: 0 };
        t.byte(0x91);
        let got = u16::from(t.byte(0)) << 8 | u16::from(t.byte(0xd1));
        assert_eq!(got >> 3, 3700);
        let got = u16::from(t.byte(0)) << 8 | u16::from(t.byte(0));
        assert_eq!(got >> 3, 240);
    }
}
