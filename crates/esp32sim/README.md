# ESP32-S3 emulator (`crates/esp32sim/`)

A copy of the crates that [mikroverk/esp32sim](https://github.com/mikroverk/esp32sim) 0.4.0 (commit `50efed94549a6abed64fd161f4b1232a82b5ee82`, MIT) needs to emulate an ESP32-S3. It is copied because `deny.toml` allows no git dependencies and the crates are not on crates.io. Only `src/` and `Cargo.toml` of each crate are here: no tests, tools or other chips. The folder is a workspace of its own, so the root workspace's lints and tests leave it alone. [bs-firmware](../bs-firmware/README.md) uses it.

Changed from upstream (marked `BetterSPICE` in the source):

- `esp-periph/src/i2s/rx.rs`: an I2S receiver that shares the transmitter's clock (full duplex, as Arduino's `I2SClass` sets it up) runs at the transmitter's rate. Upstream refuses it.
- `esp32s3/src/bus/dma.rs`: such a receiver gets its sound from a source wired to the transmitter's clock pins.

## Folders

| Folder | What it holds |
|---|---|
| `emu-core/` | Devices and buses that do not depend on a chip. |
| `esp-periph/` | Espressif's peripherals. `LICENSE-ADC` covers its ADC tables. |
| `esp-soc/` | What the ESP32 chips share: flash, boot, console. |
| `esp32s3/` | The ESP32-S3. |
| `xtensa-lx7/` | The processor core: interpreter and just-in-time compiler. |
