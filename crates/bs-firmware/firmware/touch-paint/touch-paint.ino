// Paint with a finger on a 2.8 inch ILI9341 module with an XPT2046 touch controller. Tap a colour on the left to change it.
#include <Adafruit_ILI9341.h>
#include <XPT2046_Touchscreen.h>

#if defined(ARDUINO_ARCH_ESP32)
const int TFT_CS = D3, TFT_DC = D2, TFT_RST = D1, TOUCH_CS = D0, TOUCH_IRQ = D7;  // SCK D8, MISO D9, MOSI D10
#elif defined(ARDUINO_ARCH_STM32)
const int TFT_CS = PA4, TFT_DC = PA3, TFT_RST = PA2, TOUCH_CS = PB0, TOUCH_IRQ = PB1;  // SCK PA5, MISO PA6, MOSI PA7
#else
const int TFT_CS = 10, TFT_DC = 9, TFT_RST = 8, TOUCH_CS = 7, TOUCH_IRQ = 2;  // ATmega328P: PB2, PB1, PB0, PD7, PD2, SCK PB5, MISO PB4, MOSI PB3
#endif
const uint16_t COLOURS[] = { ILI9341_RED, ILI9341_GREEN, ILI9341_BLUE, ILI9341_WHITE };
Adafruit_ILI9341 tft(TFT_CS, TFT_DC, TFT_RST);
XPT2046_Touchscreen touch(TOUCH_CS, TOUCH_IRQ);
uint16_t colour = ILI9341_RED;

void setup() {
  Serial.begin(115200);
  tft.begin();
  tft.setRotation(1);
  touch.begin();
  touch.setRotation(1);
  tft.fillScreen(ILI9341_BLACK);
  for (int i = 0; i < 4; i++) tft.fillRect(0, i * 60, 40, 60, COLOURS[i]);
  tft.setTextColor(ILI9341_YELLOW);
  tft.setTextSize(2);
  tft.setCursor(60, 10);
  tft.print("Paint with the mouse");
  Serial.println("ready: touch the screen");
}

void loop() {
  if (!touch.touched()) return;
  TS_Point p = touch.getPoint();
  int x = constrain(map(p.x, 200, 3700, 0, 319), 0, 319), y = constrain(map(p.y, 240, 3800, 0, 239), 0, 239);
  if (x < 40) colour = COLOURS[y / 60];
  else tft.fillCircle(max(x, 44), y, 4, colour);
  Serial.print("touch ");
  Serial.print(x);
  Serial.print(' ');
  Serial.println(y);
}
