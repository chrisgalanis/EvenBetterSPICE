// A two-tone siren on a buzzer (tone() switches the pin in an interrupt) and a lamp that the sketch dims by hand to a quarter.
#if defined(ARDUINO_ARCH_STM32)
const int BUZZER = PA8, LAMP = PC13;
#else
const int BUZZER = 8, LAMP = 13;  // ATmega328P: PB0, PB5
#endif

void setup() {
  pinMode(LAMP, OUTPUT);
}

void loop() {
  static bool high = false;
  static unsigned long next = 0;
  if (millis() >= next) {
    high = !high;
    tone(BUZZER, high ? 880 : 440);
    next += 500;
  }
  digitalWrite(LAMP, micros() % 2000 < 500);
}
