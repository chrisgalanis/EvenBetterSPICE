# Example firmware (`crates/bs-firmware/firmware/`)

Each folder holds a sketch and the files built from it: `<name>.bin` for the ESP32-S3 and `<name>-<chip>.hex` for the others. Load one in the Firmware tab, or build it again with `arduino-cli compile -b <board> <folder>`. The licences of the code inside are in `LICENSES.txt`.

| Chip | Board | Built with |
|---|---|---|
| ESP32-S3 | `esp32:esp32:XIAO_ESP32S3_Plus` | arduino-esp32 4.0.0 |
| ATmega328P, 16 MHz | `arduino:avr:uno` | Arduino AVR Boards 1.8.8, avr-gcc 9.5 |
| ATtiny85, 8 MHz | `attiny:avr:ATtinyX5:cpu=attiny85,clock=internal8` | [damellis/attiny](https://github.com/damellis/attiny) 1.0.2, avr-gcc 9.5 |
| STM32F103C8 | `STMicroelectronics:stm32:GenF1:pnum=BLUEPILL_F103C8` | STM32duino 3.1.0 |

`touch-paint` for the STM32 needs an empty file `wiring_private.h` in the include path, because Adafruit ILI9341 asks for one that the STM32 core does not have.

## ESP32-S3

| Folder | What it does | Pads of the XIAO ESP32-S3 Plus |
|---|---|---|
| `push-to-talk/` | Hold the button to record, release it to hear the recording. | Button D1, amplifier SD D2, microphone data D4, BCLK D8, WS D9, amplifier data D10 |
| `oled-counter/` | A counter on an SSD1306 OLED. The button adds ten. | SDA D4, SCL D5, button D1 |
| `touch-paint/` | Paint on an ILI9341 touch screen. Tap a colour on the left to change it. | CS D3, DC D2, RESET D1, T_CS D0, T_IRQ D7, SCK and T_CLK D8, SDO and T_DO D9, SDI and T_DIN D10, LED to 3V3 |
| `lcd-hello/` | Text, a heart and the seconds on a 16x2 character LCD. | RS D0, E D1, D4 to D7 on D2 to D5, RW and V0 to GND |

## ATmega328P, ATtiny85 and STM32F103

Buttons go to GND. The ATmega328P and the ATtiny85 need the clock above in the Firmware tab.

| Folder | What it does | ATmega328P | STM32F103C8 | ATtiny85 |
|---|---|---|---|---|
| `knob-lamp/` | A potentiometer dims a lamp, a button turns it on and off. | Knob PC0, lamp PB1, button PD2 | Knob PA0, lamp PA8, button PB12 | Knob PB2, lamp PB1, button PB0 |
| `siren/` | Two tones on a buzzer, and a lamp dimmed by the program. | Buzzer PB0, lamp PB5 | Buzzer PA8, lamp PC13 | |
| `oled-counter/` | As above. | SDA PC4, SCL PC5, button PD2 | SDA PB7, SCL PB6, button PA1 | |
| `tiny-oled/` | A moving wave on an SSD1306 OLED. | | | SDA PB0, SCL PB2 |
| `touch-paint/` | As above. | CS PB2, DC PB1, RESET PB0, T_CS PD7, T_IRQ PD2, SCK PB5, SDO PB4, SDI PB3 | CS PA4, DC PA3, RESET PA2, T_CS PB0, T_IRQ PB1, SCK PA5, SDO PA6, SDI PA7 | |
| `lcd-hello/` | As above. | RS PB4, E PB3, D4 to D7 on PD5, PD4, PD3, PD2 | RS PB12, E PB13, D4 to D7 on PB14, PB15, PA8, PB5 | |
