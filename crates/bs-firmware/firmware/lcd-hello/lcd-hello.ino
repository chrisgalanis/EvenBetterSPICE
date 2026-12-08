// Text, a character of its own and a running clock on a 16x2 HD44780 LCD (4-bit wiring, RW to GND).
#include <LiquidCrystal.h>

LiquidCrystal lcd(D0, D1, D2, D3, D4, D5);  // RS, E, D4, D5, D6, D7
const byte HEART[8] = { 0b00000, 0b01010, 0b11111, 0b11111, 0b01110, 0b00100, 0b00000, 0b00000 };

void setup() {
  Serial.begin(115200);
  lcd.begin(16, 2);
  lcd.createChar(0, (uint8_t *)HEART);
  lcd.setCursor(0, 0);
  lcd.print("Hello circuit ");
  lcd.write((uint8_t)0);
  Serial.println("ready");
}

void loop() {
  lcd.setCursor(0, 1);
  lcd.print(millis() / 1000);
  lcd.print(" s");
  delay(100);
}
