# Emulated chip source (`crates/bs-firmware/src/`)

What the crate does and what is missing: [the crate's README](../README.md).

## Files

| File | What it does |
|---|---|
| `lib.rs` | `Chip`, `Wiring`, `PinMode`, `Report`: run the chip and trade pins, text and sound with it. |
| `esp.rs` | The ESP32-S3, on top of `crates/esp32sim`. |
| `avr.rs` | The ATmega328P and the ATtiny85: core, cycle counts and peripherals. |
| `thumb.rs` | The Cortex-M3 core: Thumb-2 instructions, exceptions, SysTick and the NVIC. |
| `stm32.rs` | The peripherals of the STM32F103. |
| `lines.rs` | The pins of the AVRs and the STM32: levels, buses clocked by hand, and outputs switched in a rhythm. |
| `hex.rs` | Reads Intel HEX and .bin files for the AVRs and the STM32. |
| `screen.rs` | `Screen`, `Picture`: the displays, how they are wired and what they show. |
| `image.rs` | `pieces()`: turns a merged or an app-only .bin into what goes where in flash, and says what is wrong with a file that is not one. |
