//! The compiled display examples (firmware/oled-counter, touch-paint, lcd-hello): what their libraries draw reaches the glass,
//! and a finger on it reaches the firmware.
use bs_firmware::{Chip, Kind, Picture, PinMode, Screen, Spi, Touch, Wiring};

fn start(bin: &[u8], pins: &[u8], kind: Kind) -> Chip {
    let mut c = Chip::new(bin, None, None).unwrap();
    c.set_wiring(Wiring { pins: pins.to_vec(), screens: vec![Screen { id: "DS1".into(), kind }], ..Default::default() });
    c
}

/// Runs until `text` was printed. The last picture, if one changed.
fn until(c: &mut Chip, text: &str) -> Option<Picture> {
    let (mut said, mut last) = (String::new(), None);
    for _ in 0..400 {
        c.run(0.01);
        let r = c.take();
        assert_eq!(r.fault, None);
        said += &r.usb;
        last = c.pictures().pop().map(|p| p.1).or(last);
        if said.contains(text) {
            return last;
        }
    }
    panic!("no {text:?} in {said}");
}

fn later(c: &mut Chip, seconds: f64) -> Option<Picture> {
    c.run(seconds);
    assert_eq!(c.take().fault, None);
    c.pictures().pop().map(|p| p.1)
}

fn pixels(p: Option<Picture>) -> (usize, usize, u8, Vec<u16>) {
    match p {
        Some(Picture::Pixels { w, h, turn, rgb565 }) => (w, h, turn, rgb565),
        _ => panic!("no pixels"),
    }
}

#[test]
fn oled_shows_the_counter() {
    let bin = include_bytes!("../firmware/oled-counter/oled-counter.bin");
    let mut c = start(bin, &[2, 5, 6], Kind::OledI2c { sda: 5, scl: 6, addr: 0x3c });
    until(&mut c, "display ready");
    let (w, h, _, first) = pixels(later(&mut c, 0.3));
    assert_eq!((w, h), (128, 64));
    // the frame around the picture, and nothing else in the corner
    assert!((0..128).all(|x| first[x] == 0xffff && first[63 * 128 + x] == 0xffff));
    assert!((2..7).all(|x| first[3 * 128 + x] == 0));
    let (_, _, _, second) = pixels(later(&mut c, 1.0));
    assert_ne!(first, second, "it counts");
    c.run(0.01);
    assert_eq!(c.take().pins[&5], PinMode::OpenDrain { high: true }, "the bus rests high");
}

#[test]
fn oled_on_other_wires_is_not_found() {
    let bin = include_bytes!("../firmware/oled-counter/oled-counter.bin");
    let mut c = start(bin, &[], Kind::OledI2c { sda: 6, scl: 5, addr: 0x3c });
    until(&mut c, "no display at 0x3C");
    assert_eq!(c.take().i2c, [(5, 6)]);
}

fn tft() -> Kind {
    Kind::Tft { spi: Spi { clk: 7, mosi: 9, dc: 3, cs: Some(4), reset: Some(2) }, touch: Some(Touch { clk: 7, mosi: 9, miso: 8, cs: Some(1), irq: Some(44) }) }
}

#[test]
fn paint_follows_the_finger() {
    let mut c = start(include_bytes!("../firmware/touch-paint/touch-paint.bin"), &[44], tft());
    let (w, h, turn, p) = pixels(until(&mut c, "ready: touch the screen"));
    assert_eq!((w, h, turn), (320, 240, 3));
    let at = |p: &[u16], x: usize, y: usize| p[y * 320 + x];
    assert_eq!([30, 90, 150, 210].map(|y| at(&p, 20, y)), [0xf800, 0x07e0, 0x001f, 0xffff]);
    assert_eq!(at(&p, 200, 150), 0);

    c.touch("DS1", Some((200, 150)));
    let p = pixels(later(&mut c, 0.2)).3;
    assert_eq!(at(&p, 200, 150), 0xf800, "red where the finger is");
    assert_eq!(at(&p, 230, 150), 0);
    c.touch("DS1", None);
    later(&mut c, 0.05); // the dot it was drawing
    assert!(later(&mut c, 0.2).is_none(), "nothing is drawn without a finger");
    c.touch("DS1", Some((20, 150)));
    later(&mut c, 0.2);
    c.touch("DS1", Some((100, 100)));
    assert_eq!(at(&pixels(later(&mut c, 0.2)).3, 100, 100), 0x001f, "blue after a tap on blue");
}

#[test]
fn a_wrong_clock_wire_leaves_the_tft_dark() {
    let Kind::Tft { spi, touch } = tft() else { unreachable!() };
    let mut c = start(include_bytes!("../firmware/touch-paint/touch-paint.bin"), &[], Kind::Tft { spi: Spi { clk: 10, ..spi }, touch });
    for _ in 0..100 {
        c.run(0.01);
    }
    let lost = c.take().lost_spi.unwrap();
    assert_eq!((lost.clk, lost.mosi), (Some(7), Some(9)));
    assert!(c.pictures().iter().all(|(_, p)| matches!(p, Picture::Pixels { rgb565, .. } if rgb565.iter().all(|&c| c == 0))));
}

#[test]
fn lcd_shows_text_and_its_own_character() {
    let d = [None, None, None, None, Some(3), Some(4), Some(5), Some(6)];
    let mut c = start(include_bytes!("../firmware/lcd-hello/lcd-hello.bin"), &[], Kind::Lcd { rs: 1, e: 2, rw: None, d });
    until(&mut c, "ready");
    let Some(Picture::Text { on, codes, own }) = later(&mut c, 1.5) else { panic!() };
    assert!(on);
    assert_eq!(&codes[..16], b"Hello circuit \0 ");
    assert!(codes[16..].starts_with(b"1 s") || codes[16..].starts_with(b"2 s"), "{:?}", String::from_utf8_lossy(&codes[16..]));
    assert_eq!(own[1], 0b01010);
}
