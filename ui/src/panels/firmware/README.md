# Firmware panel (`ui/src/panels/firmware/`)

The Firmware tab of the bottom dock (`../scope/Dock.tsx`), in the desktop app only. It runs a compiled .bin on a microcontroller of the sheet. The chip is emulated in `crates/bs-firmware`, behind the commands of `src-tauri/src/firmware.rs`. Every 15 ms the page hands over the pin voltages of the live circuit and the microphone's sound, and gets pin modes (written to the live part as `fw_<pin>`, never to the document), serial text and sound back.

## Files

| File | What it does |
|---|---|
| `Firmware.tsx` | The `Firmware` component: file, Start, Stop, Reset, sound, what is wrong, serial monitor. |
| `audio.ts` | `Audio`: this computer's microphone and speaker. The worklet is `ui/public/mic-worklet.js`. |
| `firmware.css` | Its styles. |
| `state.ts` | `choose()`, `start()`, `stop()` and the loop between chip, circuit and sound. |
| `wiring.ts` | What the sheet connects to the chip, what keeps the sound from working, the amplifier's gain. Pure. |
