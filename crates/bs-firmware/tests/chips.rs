//! The compiled examples on the STM32F103, the ATmega328P and the ATtiny85: pins, interrupts, ADC, PWM, serial port and displays.
use bs_firmware::{Chip, Kind, Model, Picture, PinMode, Report, Screen, Spi, Touch, Wiring};

const STM: Model = Model::Stm32f103;

macro_rules! example {
    ($name:literal, $chip:literal) => {
        include_bytes!(concat!("../firmware/", $name, "/", $name, "-", $chip, ".hex"))
    };
}

fn start(model: Model, file: &[u8], pins: &[u8], kind: Option<Kind>) -> Chip {
    let mut c = Chip::load(model, file, None).unwrap();
    let screens = kind.map(|kind| Screen { id: "DS1".into(), kind }).into_iter().collect();
    c.set_wiring(Wiring { pins: pins.to_vec(), screens, ..Default::default() });
    c
}

/// Runs with fixed voltages on some pins.
fn run(c: &mut Chip, seconds: f64, volts: &[(u8, f64)]) -> Report {
    let (mut said, mut seq) = (String::new(), 0);
    for _ in 0..(seconds / 0.01).round() as usize {
        for &(p, v) in volts {
            c.set_input(p, v, seq);
        }
        c.run(0.01);
        let r = c.take();
        assert_eq!(r.fault, None);
        (said, seq) = (said + &r.uart0, r.seq);
    }
    Report { uart0: said, ..c.take() }
}

fn picture(c: &mut Chip, seconds: f64) -> Option<(usize, usize, Vec<u16>)> {
    run(c, seconds, &[]);
    match c.pictures().pop() {
        Some((_, Picture::Pixels { w, h, rgb565, .. })) => Some((w, h, rgb565)),
        _ => None,
    }
}

/// The knob sets the PWM, a press on the interrupt pin turns it off, and typed text changes it.
fn knob_lamp(mut c: Chip, vdd: f64, [knob, lamp, button]: [u8; 3], serial: bool) {
    c.set_supply(vdd).unwrap();
    let duty = |r: &Report| match r.pins[&lamp] {
        PinMode::Pwm { duty, hz } if (400.0..1100.0).contains(&hz) => duty,
        PinMode::Out { high } => f64::from(u8::from(high)),
        ref other => panic!("{other:?}"),
    };
    let near = |r: &Report, want: f64| assert!((duty(r) - want).abs() < 0.01, "{} instead of {want}", duty(r));
    let r = run(&mut c, 0.3, &[(knob, 0.252 * vdd), (button, vdd)]);
    near(&r, 0.25);
    assert_eq!(r.pins[&button], PinMode::In { pull: 1 });
    if serial {
        assert!(r.uart0.starts_with("ready: type + or -\r\n") && r.uart0.ends_with("lamp 64\r\n"), "{:?}", r.uart0);
    }
    near(&run(&mut c, 0.2, &[(knob, 0.752 * vdd), (button, vdd)]), 0.75);
    near(&run(&mut c, 0.1, &[(knob, 0.752 * vdd), (button, 0.0)]), 0.0);
    near(&run(&mut c, 0.1, &[(knob, 0.752 * vdd), (button, vdd)]), 0.0);
    run(&mut c, 0.05, &[(knob, 0.752 * vdd), (button, 0.0)]);
    near(&run(&mut c, 0.1, &[(knob, 0.752 * vdd), (button, vdd)]), 0.75);
    if serial {
        c.type_text(true, "--");
        let r = run(&mut c, 0.2, &[(knob, 0.752 * vdd), (button, vdd)]);
        assert!(r.uart0.ends_with("lamp 128\r\n"), "{:?}", r.uart0);
    }
}

fn oled_counter(model: Model, file: &[u8], sda: u8, scl: u8) {
    let mut c = start(model, file, &[sda], Some(Kind::OledI2c { sda, scl, addr: 0x3c }));
    let r = run(&mut c, 0.1, &[]);
    assert_eq!((r.uart0.as_str(), r.pins[&sda]), ("display ready\r\n", PinMode::OpenDrain { high: true }));
    let (w, h, first) = picture(&mut c, 0.5).unwrap();
    assert_eq!((w, h), (128, 64));
    assert!((0..128).all(|x| first[x] == 0xffff && first[63 * 128 + x] == 0xffff), "the frame");
    assert!((2..7).all(|x| first[3 * 128 + x] == 0));
    assert_ne!(first, picture(&mut c, 1.5).unwrap().2, "it counts");
    // on other wires nobody answers
    let mut c = start(model, file, &[], Some(Kind::OledI2c { sda: scl, scl: sda, addr: 0x3c }));
    let r = run(&mut c, 0.5, &[]);
    assert_eq!((r.uart0.as_str(), r.i2c), ("no display at 0x3C\r\n", vec![(sda, scl)]));
}

fn touch_paint(model: Model, file: &[u8], spi: Spi, touch: Touch) {
    let mut c = start(model, file, &[], Some(Kind::Tft { spi, touch: Some(touch) }));
    let r = run(&mut c, 3.0, &[]);
    assert_eq!(r.uart0, "ready: touch the screen\r\n");
    let at = |p: &[u16], x: usize, y: usize| p[y * 320 + x];
    let (w, h, p) = picture(&mut c, 0.1).unwrap();
    assert_eq!((w, h), (320, 240));
    assert_eq!([30, 90, 150, 210].map(|y| at(&p, 20, y)), [0xf800, 0x07e0, 0x001f, 0xffff]);
    c.touch("DS1", Some((200, 150)));
    let p = picture(&mut c, 0.3).unwrap().2;
    assert_eq!((at(&p, 200, 150), at(&p, 230, 150)), (0xf800, 0), "red where the finger is");
    c.touch("DS1", None);
    picture(&mut c, 0.1);
    assert!(picture(&mut c, 0.2).is_none(), "nothing is drawn without a finger");
}

fn lcd_hello(model: Model, file: &[u8], rs: u8, e: u8, d: [u8; 4]) {
    let [a, b, x, y] = d.map(Some);
    let mut c = start(model, file, &[], Some(Kind::Lcd { rs, e, rw: None, d: [None, None, None, None, a, b, x, y] }));
    run(&mut c, 2.5, &[]);
    let Some((_, Picture::Text { on, codes, own })) = c.pictures().pop() else { panic!("no text") };
    assert!(on && codes[..16] == *b"Hello circuit \0 " && codes[16..].starts_with(b"2 s"), "{codes:?}");
    assert_eq!(own[1], 0b01010);
}

#[test]
fn stm32_knob_lamp() {
    knob_lamp(start(STM, example!("knob-lamp", "stm32f103"), &[0, 8, 28], None), 3.3, [0, 8, 28], true);
}

#[test]
fn stm32_oled() {
    oled_counter(STM, example!("oled-counter", "stm32f103"), 23, 22);
}

#[test]
fn stm32_touch_screen() {
    let touch = Touch { clk: 5, mosi: 7, miso: 6, cs: Some(16), irq: Some(17) };
    touch_paint(STM, example!("touch-paint", "stm32f103"), Spi { clk: 5, mosi: 7, dc: 3, cs: Some(4), reset: Some(2) }, touch);
}

#[test]
fn stm32_lcd() {
    lcd_hello(STM, example!("lcd-hello", "stm32f103"), 28, 29, [30, 31, 8, 21]);
}

#[test]
fn the_reset_pin_holds_and_restarts_the_chip() {
    let mut c = start(STM, example!("knob-lamp", "stm32f103"), &[8, 50], None);
    assert!(run(&mut c, 0.1, &[(50, 3.3)]).uart0.starts_with("ready"));
    assert_eq!(run(&mut c, 0.1, &[(50, 0.0)]).uart0, "");
    assert!(run(&mut c, 0.1, &[(50, 3.3)]).uart0.starts_with("ready"));
}

#[test]
fn files_for_other_chips_are_refused() {
    let no = |m, f: &[u8]| Chip::load(m, f, None).err().unwrap();
    assert!(no(STM, &[0; 100]).contains("not firmware for an STM32F103"));
    assert!(no(Model::Attiny85, example!("knob-lamp", "stm32f103")).contains("flash"));
    assert!(no(STM, b"\x7fELF").contains(".elf"));
}

const MEGA: Model = Model::Atmega328p;

#[test]
fn atmega_knob_lamp() {
    knob_lamp(start(MEGA, example!("knob-lamp", "atmega328p"), &[8, 1, 18], None), 5.0, [8, 1, 18], true);
}

#[test]
fn atmega_oled() {
    oled_counter(MEGA, example!("oled-counter", "atmega328p"), 12, 13);
}

#[test]
fn atmega_touch_screen() {
    let touch = Touch { clk: 5, mosi: 3, miso: 4, cs: Some(23), irq: Some(18) };
    touch_paint(MEGA, example!("touch-paint", "atmega328p"), Spi { clk: 5, mosi: 3, dc: 1, cs: Some(2), reset: Some(0) }, touch);
}

#[test]
fn atmega_lcd() {
    lcd_hello(MEGA, example!("lcd-hello", "atmega328p"), 4, 3, [21, 20, 19, 18]);
}

#[test]
fn attiny_knob_lamp() {
    knob_lamp(start(Model::Attiny85, example!("knob-lamp", "attiny85"), &[2, 1, 0], None), 5.0, [2, 1, 0], false);
}

#[test]
fn attiny_oled_on_wires_moved_by_hand() {
    let mut c = start(Model::Attiny85, example!("tiny-oled", "attiny85"), &[0, 2], Some(Kind::OledI2c { sda: 0, scl: 2, addr: 0x3c }));
    let (_, _, p) = picture(&mut c, 1.0).unwrap();
    // a wave: one pixel in each column
    let lit: Vec<usize> = (0..128).map(|x| (0..64).filter(|y| p[y * 128 + x] != 0).count()).collect();
    assert!(lit.iter().filter(|&&n| n == 1).count() > 120, "{lit:?}");
    assert_ne!(p, picture(&mut c, 0.5).unwrap().2, "it moves");
}

/// `tone` and a lamp dimmed by hand reach the circuit as a rhythm, not as random samples of it.
fn siren(model: Model, file: &[u8], buzzer: u8, lamp: u8) {
    let mut c = start(model, file, &[buzzer, lamp], None);
    for (seconds, want) in [(0.25, 880.0), (0.5, 440.0), (0.5, 880.0)] {
        let r = run(&mut c, seconds, &[]);
        let (PinMode::Pwm { hz, duty }, PinMode::Pwm { hz: slow, duty: share }) = (r.pins[&buzzer], r.pins[&lamp]) else { panic!("{:?}", r.pins) };
        assert!((hz / want - 1.0).abs() < 0.03 && (duty - 0.5).abs() < 0.03, "{hz} Hz, {duty}");
        assert!((slow / 500.0 - 1.0).abs() < 0.05 && (share - 0.25).abs() < 0.03, "{slow} Hz, {share}");
    }
}

#[test]
fn tones_and_dimming_by_hand() {
    siren(STM, example!("siren", "stm32f103"), 8, 45);
    siren(MEGA, example!("siren", "atmega328p"), 0, 5);
}

/// The circuit answers some milliseconds late, as the live view does: the button's pin floats low while the chip is in reset and
/// rises with the pull-up. That is no press.
#[test]
fn a_reset_is_no_press() {
    for (model, file, vdd, [knob, lamp, button, reset]) in [(MEGA, &example!("knob-lamp", "atmega328p")[..], 5.0, [8, 1, 18, 14]), (STM, example!("knob-lamp", "stm32f103"), 3.3, [0, 8, 28, 50])] {
        let mut c = start(model, file, &[knob, lamp, button, reset], None);
        c.set_supply(vdd).unwrap();
        let mut late: std::collections::VecDeque<(u64, bool)> = [(0, false); 5].into();
        let mut last = None;
        for k in 0..300 {
            let (seen, pulled) = late.pop_front().unwrap();
            let held = (100..150).contains(&k);
            for (p, v) in [(knob, 0.5 * vdd), (button, if pulled { vdd } else { 0.0 }), (reset, if held { 0.0 } else { vdd })] {
                c.set_input(p, v, seen);
            }
            c.run(0.004);
            let r = c.take();
            late.push_back((r.seq, r.pins.get(&button) == Some(&PinMode::In { pull: 1 })));
            last = Some(r);
        }
        assert!(matches!(last.unwrap().pins[&lamp], PinMode::Pwm { .. }), "{model:?}: the lamp is off");
    }
}
