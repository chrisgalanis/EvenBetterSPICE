// A moving wave on an SSD1306 OLED (128x64). The ATtiny85 has no I2C controller, so the sketch moves the two wires itself.
const int SDA_PIN = 0, SCL_PIN = 2;  // PB0, PB2

// low: drive the wire. High: let go, the pull-up of the display lifts it.
void wire(int pin, bool high) {
  if (high) DDRB &= ~(1 << pin);
  else DDRB |= 1 << pin;
}

bool send(byte b) {
  for (int i = 0; i < 8; i++, b <<= 1) {
    wire(SDA_PIN, b & 0x80);
    wire(SCL_PIN, HIGH);
    wire(SCL_PIN, LOW);
  }
  wire(SDA_PIN, HIGH);
  wire(SCL_PIN, HIGH);
  bool ok = !(PINB & (1 << SDA_PIN));
  wire(SCL_PIN, LOW);
  return ok;
}

bool start(byte kind) {
  wire(SDA_PIN, LOW);
  wire(SCL_PIN, LOW);
  return send(0x3C << 1) && send(kind);
}

void stop() {
  wire(SDA_PIN, LOW);
  wire(SCL_PIN, HIGH);
  wire(SDA_PIN, HIGH);
}

// charge pump on, columns and pages left to right and top to bottom, display on
const byte SETUP[] PROGMEM = { 0x8D, 0x14, 0x20, 0x00, 0xA1, 0xC8, 0x21, 0, 127, 0x22, 0, 7, 0xAF };

void setup() {
  PORTB &= ~(1 << SDA_PIN | 1 << SCL_PIN);
  start(0x00);
  for (byte i = 0; i < sizeof SETUP; i++) send(pgm_read_byte(&SETUP[i]));
  stop();
}

void loop() {
  static byte shift = 0;
  start(0x40);
  for (byte page = 0; page < 8; page++)
    for (byte x = 0; x < 128; x++) {
      byte t = (x + shift) & 63, y = t < 32 ? t + 16 : 79 - t;
      send(y / 8 == page ? 1 << (y & 7) : 0);
    }
  stop();
  shift++;
}
