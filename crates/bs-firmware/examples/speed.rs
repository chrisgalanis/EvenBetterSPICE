// How much faster than real time a firmware file runs: cargo run --release -p bs-firmware --example speed -- file.bin
fn main() {
    let file = std::env::args().nth(1).expect("a .bin file");
    let mut chip = bs_firmware::Chip::new(&std::fs::read(&file).expect("read"), None, None).expect("firmware");
    chip.run(2.0);
    let t0 = std::time::Instant::now();
    chip.run(2.0);
    println!("{:.2} x real time", 2.0 / t0.elapsed().as_secs_f64());
}
