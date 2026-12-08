# Emulated chip tests (`crates/bs-firmware/tests/`)

Run with `cargo test -p bs-firmware`.

## Files

| File | What it checks |
|---|---|
| `push_to_talk.rs` | Boots the example, presses its button, talks and listens. |
| `displays.rs` | Boots the display examples, looks at their pictures and touches the screen. |
| `chips.rs` | Runs the examples on the ATmega328P, the ATtiny85 and the STM32F103: knob, button, lamp, displays, touch, serial text, reset pin and wrong files. |
