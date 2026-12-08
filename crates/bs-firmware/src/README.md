# Emulated chip source (`crates/bs-firmware/src/`)

What the crate does and what is missing: [the crate's README](../README.md).

## Files

| File | What it does |
|---|---|
| `lib.rs` | `Chip`, `Wiring`, `PinMode`, `Report`: run the chip and trade pins, text and sound with it. |
| `screen.rs` | `Screen`, `Picture`: the displays, how they are wired and what they show. |
| `image.rs` | `pieces()`: turns a merged or an app-only .bin into what goes where in flash, and says what is wrong with a file that is not one. |
