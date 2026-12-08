# Compiled firmware on an emulated chip (`crates/bs-firmware/`)

Runs the .bin file of a firmware build, unchanged, on an emulated ESP32-S3 ([esp32sim](../esp32sim/README.md)): the chip's boot ROM, the bootloader, then the app. `Chip` takes pin voltages, serial text and the sound a microphone hears and a finger on a touch screen, and reports what the firmware did: a mode for each pin, serial text, the sound sent to an amplifier and the pictures on the displays. The desktop app runs it for the Firmware tab (`src-tauri/src/firmware.rs`). Test it with `cargo test -p bs-firmware`.

I2S clocks run at megahertz, far beyond the live view, so sound skips it: the chip takes it from the microphone part and hands its own to the amplifier part. This works only when the GPIOs the firmware chose are the ones the parts are wired to.

Displays work the same way: an SSD1306 OLED on I2C or SPI, an ILI9341 TFT with or without XPT2046 touch, and an HD44780 character LCD on 4 or 8 data lines. The bytes go straight to the display the GPIOs are wired to.

Every instruction takes 4 clock cycles. The clock, the timers and the buses keep their rates, so a sketch that never waits still runs in real time, but long calculations take longer than on the real chip. `cargo run --release -p bs-firmware --example speed -- file.bin` prints how fast a file runs.

Not there yet: Wi-Fi and Bluetooth, e-paper, other display chips, LCDs on an I2C backpack, capacitive touch, reading an LCD back, the right channel of a stereo output, and chips other than the ESP32-S3.

## Files

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest. |

## Folders

| Folder | What it holds |
|---|---|
| `src/` | The library: the chip, its displays and the reader of .bin files. |
| `tests/` | Tests that boot the examples. |
| `examples/` | A speed measurement. |
| `firmware/` | Example firmware for the tests and for trying the Firmware tab, each with its source. |
| `rom/` | The boot ROM, the bootloader and the partition table. |

| In `rom/` | What it is |
|---|---|
| `esp32s3_rev0_rom.elf.gz` | The chip's boot ROM, from [espressif/esp-rom-elfs](https://github.com/espressif/esp-rom-elfs) (Apache-2.0, `LICENSE-esp-rom-elfs`). |
| `esp32s3_bootloader.bin.gz`, `default_partitions.bin.gz` | Bootloader (ESP-IDF, Apache-2.0) and partition table of arduino-esp32, used when the .bin has none. |
