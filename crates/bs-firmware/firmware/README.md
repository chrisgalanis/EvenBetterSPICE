# Example firmware (`crates/bs-firmware/firmware/`)

Each folder holds a sketch and the .bin built from it with arduino-esp32 4.0.0 (LGPL-2.1). Load the .bin in the Firmware tab, or build it again: `arduino-cli compile -b esp32:esp32:XIAO_ESP32S3_Plus <folder>`. The licences of the display libraries inside are in `LICENSES.txt`.

| Folder | What it does | Pads of the XIAO ESP32-S3 Plus |
|---|---|---|
| `push-to-talk/` | Hold the button to record, release it to hear the recording. | Button D1, amplifier SD D2, microphone data D4, BCLK D8, WS D9, amplifier data D10 |
| `oled-counter/` | A counter on an SSD1306 OLED. The button adds ten. | SDA D4, SCL D5, button D1 |
| `touch-paint/` | Paint on an ILI9341 touch screen. Tap a colour on the left to change it. | CS D3, DC D2, RESET D1, T_CS D0, T_IRQ D7, SCK and T_CLK D8, SDO and T_DO D9, SDI and T_DIN D10, LED to 3V3 |
| `lcd-hello/` | Text, a heart and the seconds on a 16x2 character LCD. | RS D0, E D1, D4 to D7 on D2 to D5, RW and V0 to GND |
