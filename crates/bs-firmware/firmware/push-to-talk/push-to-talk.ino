// Push to talk on a XIAO ESP32-S3 Plus with an INMP441 microphone and a MAX98357A amplifier.
// Hold the button to record (up to 4 s), release it to hear the recording.
#include <ESP_I2S.h>

const int BUTTON = D1;   // to GND, internal pull-up
const int AMP_SD = D2;   // amplifier on while high
const int MIC_DATA = D4, BCLK = D8, WS = D9, AMP_DATA = D10;
const int RATE = 16000, CHUNK = 256;
const size_t MAX_SAMPLES = RATE * 4;

I2SClass i2s;
int16_t *recording;

void setup() {
  Serial.begin(115200);
  pinMode(BUTTON, INPUT_PULLUP);
  pinMode(AMP_SD, OUTPUT);
  digitalWrite(AMP_SD, LOW);
  recording = (int16_t *)malloc(MAX_SAMPLES * sizeof(int16_t));
  i2s.setPins(BCLK, WS, AMP_DATA, MIC_DATA);
  // the INMP441 sends 24 bits in 32-bit slots, on the left slot when its L/R pin is low
  if (!recording || !i2s.begin(I2S_MODE_STD, RATE, I2S_DATA_BIT_WIDTH_32BIT, I2S_SLOT_MODE_STEREO)) {
    Serial.println("start failed");
    while (true) delay(1000);
  }
  Serial.println("ready: hold the button and talk");
}

void loop() {
  static int32_t frames[CHUNK * 2];
  if (digitalRead(BUTTON) == HIGH) { delay(5); return; }

  Serial.println("recording");
  size_t n = 0;
  int peak = 0;
  while (digitalRead(BUTTON) == LOW && n + CHUNK <= MAX_SAMPLES) {
    size_t got = i2s.readBytes((char *)frames, sizeof(frames)) / 8;
    for (size_t i = 0; i < got; i++) {
      int16_t s = frames[2 * i] >> 16;
      recording[n++] = s;
      peak = max(peak, abs((int)s));
    }
  }
  Serial.printf("playing %u samples, peak %d\n", (unsigned)n, peak);
  digitalWrite(AMP_SD, HIGH);
  for (size_t at = 0; at < n; at += CHUNK) {
    size_t len = min((size_t)CHUNK, n - at);
    for (size_t i = 0; i < len; i++) frames[2 * i] = frames[2 * i + 1] = (int32_t)recording[at + i] << 16;
    i2s.write((uint8_t *)frames, len * 8);
  }
  memset(frames, 0, sizeof(frames));
  for (int i = 0; i < 8; i++) i2s.write((uint8_t *)frames, sizeof(frames));  // let the last samples out
  digitalWrite(AMP_SD, LOW);
  Serial.println("ready");
  while (digitalRead(BUTTON) == LOW) delay(5);
}
