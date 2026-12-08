# Compiled firmware on an emulated chip (`crates/bs-firmware/`)

Runs the .bin file of a firmware build, unchanged, on an emulated ESP32-S3 ([esp32sim](../esp32sim/README.md)): the chip's boot ROM, the bootloader, then the app. `Chip` takes pin voltages, serial text and the sound a microphone hears, and reports what the firmware did: a mode for each pin, serial text and the sound sent to an amplifier. The desktop app runs it for the Firmware tab (`src-tauri/src/firmware.rs`). Test it with `cargo test -p bs-firmware`.

I2S clocks run at megahertz, far beyond the live view, so sound goes straight from the microphone part to the chip and on to the amplifier part. It does so only when the GPIOs the firmware chose are the ones the parts are wired to.

Not there yet: Wi-Fi and Bluetooth, displays, the right channel of a stereo output, and chips other than the ESP32-S3.

## Files

| File | What it does |
|---|---|
| `src/lib.rs` | `Chip`, `Wiring`, `PinMode`, `Report`: run the chip and trade pins, text and sound with it. |
| `src/image.rs` | `pieces()`: turns a merged or an app-only .bin into what goes where in flash, and says what is wrong with a file that is not one. |
| `tests/push_to_talk.rs` | Boots the example, presses its button, talks and listens. |
| `firmware/push-to-talk/` | The example: source and the .bin built from it (arduino-esp32 4.0.0, LGPL-2.1). Build it with `arduino-cli compile -b esp32:esp32:XIAO_ESP32S3_Plus firmware/push-to-talk`. |
| `rom/esp32s3_rev0_rom.elf.gz` | The chip's boot ROM, from [espressif/esp-rom-elfs](https://github.com/espressif/esp-rom-elfs) (Apache-2.0, `LICENSE-esp-rom-elfs`). |
| `rom/esp32s3_bootloader.bin.gz`, `rom/default_partitions.bin.gz` | Bootloader (ESP-IDF, Apache-2.0) and partition table of arduino-esp32, used when the .bin has none. |
