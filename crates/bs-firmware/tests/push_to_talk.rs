//! The compiled push-to-talk example (firmware/push-to-talk) on the wiring of its circuit: hold the button while a tone
//! plays, release it and hear the tone again.
use bs_firmware::{Amp, Chip, Mic, PinMode, Wiring};

const BUTTON: u8 = 2; // D1
const AMP_SD: u8 = 3; // D2
const RATE: u32 = 48_000;

fn wiring() -> Wiring {
    Wiring {
        pins: vec![1, BUTTON, AMP_SD, 4, 5, 6, 7, 8, 9],
        mic: Some(Mic { bclk: 7, ws: 8, data: 5, right: false }),
        amp: Some(Amp { bclk: 7, ws: 8, data: 9, enable: Some(AMP_SD) }),
        ..Default::default()
    }
}

struct Run {
    chip: Chip,
    said: String,
    heard: Vec<i16>,
    rate: u32,
    n: usize,
}

impl Run {
    fn new(w: Wiring) -> Run {
        let mut chip = Chip::new(include_bytes!("../firmware/push-to-talk/push-to-talk.bin"), None, None).unwrap();
        chip.set_wiring(w);
        Run { chip, said: String::new(), heard: Vec::new(), rate: 0, n: 0 }
    }
    /// `seconds` with the button at `volts`, in the 20 ms pieces the app uses, a 440 Hz tone at the microphone.
    fn go(&mut self, seconds: f64, volts: f64) {
        for _ in 0..(seconds / 0.02).round() as usize {
            let piece = RATE as usize / 50;
            let tone: Vec<i16> = (0..piece).map(|i| (12_000.0 * (std::f64::consts::TAU * 440.0 * (self.n + i) as f64 / f64::from(RATE)).sin()) as i16).collect();
            self.n += piece;
            self.chip.hear(RATE, &tone).unwrap();
            self.chip.set_input(BUTTON, volts, u64::MAX);
            self.chip.run(0.02);
            let r = self.chip.take();
            assert_eq!(r.fault, None);
            self.said += &r.usb;
            self.heard.extend(r.sound.samples);
            self.rate = r.sound.rate;
        }
    }
}

/// Length in seconds and frequency of the sound in `s`.
fn tone(s: &[i16], rate: u32) -> (f64, f64) {
    let loud = |x: &i16| x.unsigned_abs() > 100;
    let (Some(a), Some(b)) = (s.iter().position(loud), s.iter().rposition(loud)) else { return (0.0, 0.0) };
    let s = &s[a..=b];
    let secs = s.len() as f64 / f64::from(rate);
    (secs, s.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count() as f64 / 2.0 / secs)
}

#[test]
fn the_recording_comes_back_out_of_the_speaker() {
    let mut r = Run::new(wiring());
    r.go(1.5, 3.3);
    assert!(r.said.contains("ready: hold the button"), "{}", r.said);
    assert_eq!(r.chip.take().pins[&BUTTON], PinMode::In { pull: 1 });
    r.go(1.0, 0.0);
    assert!(r.said.contains("recording"));
    assert_eq!(tone(&r.heard, r.rate).0, 0.0, "the amplifier is off while recording");
    r.go(2.0, 3.3);
    assert!(r.said.contains("playing"), "{}", r.said);
    let (secs, hz) = tone(&r.heard, r.rate);
    assert_eq!(r.rate, 16_000);
    assert!((0.8..1.1).contains(&secs), "{secs} s");
    assert!((hz - 440.0).abs() < 3.0, "{hz} Hz");
    assert_eq!(r.chip.take().pins[&AMP_SD], PinMode::Out { high: false });
}

#[test]
fn a_wrong_wire_means_silence_and_the_report_says_which_pins_the_firmware_uses() {
    let mut w = wiring();
    w.mic.as_mut().unwrap().data = 6; // microphone on D5 instead of D4
    let mut r = Run::new(w);
    r.go(1.5, 3.3);
    r.go(0.5, 0.0);
    r.go(0.6, 3.3);
    assert!(r.said.contains("peak 0"), "{}", r.said);
    let rx = r.chip.take().i2s.into_iter().find(|x| !x.tx).unwrap();
    assert_eq!((rx.bclk, rx.ws, rx.data, rx.rate), (Some(7), Some(8), Some(5), 16_000));
}

#[test]
fn a_level_from_before_the_pull_up_is_not_a_button_press() {
    let mut chip = Chip::new(include_bytes!("../firmware/push-to-talk/push-to-talk.bin"), None, None).unwrap();
    chip.set_wiring(wiring());
    let mut said = String::new();
    // the circuit has not seen any pin mode yet and gives 0 V on the open button
    for _ in 0..100 {
        chip.set_input(BUTTON, 0.0, 0);
        chip.run(0.02);
        said += &chip.take().usb;
    }
    assert!(said.contains("ready: hold the button") && !said.contains("recording"), "{said}");
}

#[test]
fn losing_the_supply_restarts_the_firmware() {
    let mut r = Run::new(wiring());
    r.go(1.5, 3.3);
    r.chip.set_supply(0.0).unwrap();
    let t = r.chip.take().time;
    r.chip.run(0.1);
    assert_eq!(r.chip.take().time, t);
    r.chip.set_supply(3.3).unwrap();
    r.said.clear();
    r.go(1.5, 3.3);
    assert!(r.said.contains("ready: hold the button"), "{}", r.said);
}
