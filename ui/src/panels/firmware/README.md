# Firmware panel (`ui/src/panels/firmware/`)

The Firmware tab of the bottom dock (`../scope/Dock.tsx`), in the desktop app only. It runs a compiled .bin or .hex on a microcontroller of the sheet. The chip is emulated in `crates/bs-firmware`, behind the commands of `src-tauri/src/firmware.rs`. Every 15 ms the page hands over the pin voltages of the live circuit and the microphone's sound, and gets pin modes (written to the live part as `fw_<pin>`, never to the document), serial text and sound back.

## Files

| File | What it does |
|---|---|
| `Firmware.tsx` | The `Firmware` component: file, Start, Stop, Reset, clock, sound, what is wrong, displays, serial monitor. |
| `agent.ts` | The firmware tools of Jarvis and other agents: source files and builds (`src-tauri/src/sketch.rs`), and a watched run with button presses. |
| `audio.ts` | `Audio`: this computer's microphone and speaker. The worklet is `ui/public/mic-worklet.js`. |
| `firmware.css` | Its styles. |
| `picture.ts` | Paints what a display shows on a canvas: pixels or the characters of an LCD. |
| `state.ts` | `choose()`, `start()`, `stop()` and the loop between chip, circuit, sound and displays. The pictures go to `ui/src/state/screens.ts`, where the editor takes them. |
| `wiring.ts` | Which chip a part is and its clock, what the sheet connects to the chip, what keeps sound, displays and touch from working, the amplifier's gain, the backlight. Pure. |
