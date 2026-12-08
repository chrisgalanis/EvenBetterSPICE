// How much faster than real time a firmware file runs: cargo run --release -p bs-firmware --example speed -- file [chip]
// The chip is esp32s3 (the default), atmega328p, attiny85 or stm32f103.
use bs_firmware::{Chip, Model};

fn main() {
    let file = std::env::args().nth(1).expect("a .bin or .hex file");
    let model = match std::env::args().nth(2).as_deref() {
        None | Some("esp32s3") => Model::Esp32s3,
        Some("atmega328p") => Model::Atmega328p,
        Some("attiny85") => Model::Attiny85,
        Some("stm32f103") => Model::Stm32f103,
        Some(other) => panic!("no such chip: {other}"),
    };
    let mut chip = Chip::load(model, &std::fs::read(&file).expect("read"), None).expect("firmware");
    chip.run(2.0);
    let t0 = std::time::Instant::now();
    chip.run(2.0);
    println!("{:.2} x real time", 2.0 / t0.elapsed().as_secs_f64());
}
