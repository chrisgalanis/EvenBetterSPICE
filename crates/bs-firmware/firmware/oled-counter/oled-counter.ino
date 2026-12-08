// A counter on an SSD1306 OLED (128x64, I2C). The button adds ten.
#include <Adafruit_SSD1306.h>

// button to GND, internal pull-up
#if defined(ARDUINO_ARCH_ESP32)
const int BUTTON = D1;
#elif defined(ARDUINO_ARCH_STM32)
const int BUTTON = PA1;  // SDA PB7, SCL PB6
#else
const int BUTTON = 2;  // ATmega328P: PD2, SDA PC4, SCL PC5
#endif
Adafruit_SSD1306 oled(128, 64, &Wire, -1);
int count = 0;

void setup() {
  Serial.begin(115200);
  pinMode(BUTTON, INPUT_PULLUP);
#if defined(ARDUINO_ARCH_ESP32)
  Wire.begin(D4, D5);  // SDA, SCL
#else
  Wire.begin();
#endif
  Wire.beginTransmission(0x3C);
  if (Wire.endTransmission() != 0 || !oled.begin(SSD1306_SWITCHCAPVCC, 0x3C)) {
    Serial.println("no display at 0x3C");
    while (true) delay(1000);
  }
  Serial.println("display ready");
}

void loop() {
  static bool was = HIGH;
  bool now = digitalRead(BUTTON);
  if (was == HIGH && now == LOW) count += 10;
  was = now;
  oled.clearDisplay();
  oled.drawRect(0, 0, 128, 64, SSD1306_WHITE);
  oled.setTextColor(SSD1306_WHITE);
  oled.setTextSize(1);
  oled.setCursor(8, 8);
  oled.print("EvenBetterSPICE");
  oled.setTextSize(3);
  oled.setCursor(8, 28);
  oled.print(count / 10);
  oled.display();
  count++;
  delay(50);
}
