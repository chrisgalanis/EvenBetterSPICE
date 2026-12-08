# Compiled firmware on an emulated chip (`crates/bs-firmware/`)

Runs the file of a firmware build, unchanged, on an emulated microcontroller. `Chip` takes pin voltages, serial text, the sound a microphone hears and a finger on a touch screen, and reports what the firmware did: a mode for each pin, serial text, the sound sent to an amplifier and the pictures on the displays. The desktop app runs it for the Firmware tab (`src-tauri/src/firmware.rs`). Test it with `cargo test -p bs-firmware`.

| Chip | File | How it runs |
|---|---|---|
| ESP32-S3 | .bin | [esp32sim](../esp32sim/README.md): the chip's boot ROM, the bootloader, then the app. |
| ATmega328P, ATtiny85 | .hex or .bin | `src/avr.rs`. The fuses are not in the file, so the caller gives the clock. |
| STM32F103 | .hex or .bin | `src/thumb.rs` (the Cortex-M3) and `src/stm32.rs`. An 8 MHz crystal is assumed. |

I2S clocks run at megahertz, far beyond the live view, so on the ESP32-S3 sound skips it: the chip takes it from the microphone part and hands its own to the amplifier part. This works only when the GPIOs the firmware chose are the ones the parts are wired to.

Displays work the same way: an SSD1306 OLED on I2C or SPI, an ILI9341 TFT with or without XPT2046 touch, and an HD44780 character LCD on 4 or 8 data lines. The bytes go straight to the display the GPIOs are wired to.

A pin that the program switches in a steady rhythm (`tone()`, a servo, a lamp dimmed by hand) is reported as PWM.

Every instruction of the ESP32-S3 takes 4 clock cycles. The clock, the timers and the buses keep their rates, so a sketch that never waits still runs in real time, but long calculations take longer than on the real chip. `cargo run --release -p bs-firmware --example speed -- file [chip]` prints how fast a file runs.

Not there yet: Wi-Fi and Bluetooth, e-paper, other display chips, LCDs on an I2C backpack, capacitive touch, reading an LCD back, and the right channel of a stereo output. On the STM32F103: USB, CAN, DMA driven by a timer, and injected or timer-started ADC conversions. Sound and I2S work on the ESP32-S3 only.

## Files

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest. |

## Folders

| Folder | What it holds |
|---|---|
| `src/` | The library: the chips, their displays and the readers of .bin and .hex files. |
| `tests/` | Tests that boot the examples. |
| `examples/` | A speed measurement. |
| `firmware/` | Example firmware for the tests and for trying the Firmware tab, each with its source. |
| `rom/` | The boot ROM, the bootloader and the partition table. |

| In `rom/` | What it is |
|---|---|
| `esp32s3_rev0_rom.elf.gz` | The chip's boot ROM, from [espressif/esp-rom-elfs](https://github.com/espressif/esp-rom-elfs) (Apache-2.0, `LICENSE-esp-rom-elfs`). |
| `esp32s3_bootloader.bin.gz`, `default_partitions.bin.gz` | Bootloader (ESP-IDF, Apache-2.0) and partition table of arduino-esp32, used when the .bin has none. |
