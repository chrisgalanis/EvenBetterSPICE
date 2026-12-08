// A knob sets how bright a lamp is, a button (to GND, on an interrupt) turns it on and off. "+" and "-" on the serial port do the
// same as the knob. The ATtiny85 has no serial port.
#if defined(__AVR_ATtiny85__)
const int KNOB = A1, LAMP = 1, BUTTON = 0;  // PB2, PB1, PB0
#elif defined(ARDUINO_ARCH_STM32)
const int KNOB = PA0, LAMP = PA8, BUTTON = PB12;
#else
const int KNOB = A0, LAMP = 9, BUTTON = 2;  // ATmega328P: PC0, PB1, PD2
#endif
volatile bool on = true;

#if defined(__AVR_ATtiny85__)
#include <avr/interrupt.h>
ISR(PCINT0_vect) {
  if (digitalRead(BUTTON) == LOW) on = !on;
}
#else
void pressed() {
  on = !on;
}
#endif

void setup() {
  pinMode(BUTTON, INPUT_PULLUP);
  pinMode(LAMP, OUTPUT);
#if defined(__AVR_ATtiny85__)
  PCMSK |= 1 << PCINT0;
  GIMSK |= 1 << PCIE;
#else
  Serial.begin(115200);
  Serial.println("ready: type + or -");
  attachInterrupt(digitalPinToInterrupt(BUTTON), pressed, FALLING);
#endif
}

void loop() {
  static int more = 0;
  int level = constrain(analogRead(KNOB) / 4 + more, 0, 255);
  analogWrite(LAMP, on ? level : 0);
#if !defined(__AVR_ATtiny85__)
  int c = Serial.read();
  if (c == '+') more += 32;
  if (c == '-') more -= 32;
  static int last = -1;
  int shown = on ? level : 0;
  if (shown != last) {
    Serial.print("lamp ");
    Serial.println(shown);
    last = shown;
  }
#endif
  delay(20);
}
