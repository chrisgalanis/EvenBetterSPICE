// The Firmware tab: what the sheet connects to the chip, what it says about wrong wires, pin modes for the live model
// (panels/firmware/wiring.ts). Run: node --test ui/tests/firmware.test.mjs
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
const here = path.dirname(fileURLToPath(import.meta.url));
const vite = await createServer({ root: path.join(here, '..'), appType: 'custom', logLevel: 'silent', server: { middlewareMode: true, hmr: false, ws: false }, optimizeDeps: { noDiscovery: true } });
after(() => vite.close());
const { wiring, forChip, problems, liveMode, fullScaleVolts, storedPath, fullPath, screenProblems, brightness, touchable, canRun, chipModel, clockHz } = await vite.ssrLoadModule('/src/panels/firmware/wiring.ts');
const { pinNames } = await vite.ssrLoadModule('/src/editor/symbols/pins.ts');
const { rgba } = await vite.ssrLoadModule('/src/panels/firmware/picture.ts');
const { screenRect, glassOf, pointOn } = await vite.ssrLoadModule('/src/state/screens.ts');
const { buildTopology } = await vite.ssrLoadModule('/src/engine/topology.ts');

// every pin sits on a point of its own, labels of the same name join them
const U1 = { '3V3': '3V3', GND: '0', D1: 'BTN', D2: 'AMP_SD', D4: 'DOUT', D8: 'BCLK', D9: 'WS', D10: 'DIN', D5: '' };
const U2 = { VDD: '3V3', GND: '0', SCK: 'BCLK', WS: 'WS', SD: 'DOUT', 'L/R': '0' };
const U3 = { VIN: '3V3', GND: '0', SD: 'AMP_SD', DIN: 'DIN', LRC: 'WS', BCLK: 'BCLK', GAIN: '', 'OUT+': 'P', 'OUT-': 'N' };
const OLED = { GND: '0', VCC: '3V3', SCL: 'BTN', SDA: 'DOUT' };
const TFT = { VCC: '3V3', GND: '0', CS: 'BTN', RESET: '3V3', DC: 'AMP_SD', SDI: 'DIN', SCK: 'BCLK', LED: '3V3', SDO: 'WS', T_CLK: 'BCLK', T_CS: 'DOUT', T_DIN: 'DIN', T_DO: 'WS', T_IRQ: '' };
function sheet(change = {}) {
  const parts = [], labels = [];
  const put = (id, type, pins, p, y) => {
    const at = Object.values({ ...pins, ...change[id] }).map((net, k) => {
      const q = [k * 4, y];
      if (net === '0') parts.push({ id: `G${id}${k}`, type: 'gnd', pins: [q] }); else if (net) labels.push({ name: net, at: q });
      return q;
    });
    parts.push({ id, type, variant: type === 'display' ? 'oled_i2c' : type === 'speaker' || type === 'res' ? undefined : 'generic', pins: at, p: { ...p, pinout: Object.keys(pins).map(n => `${n}:l`).join(' ') }, symbol: 'drawn', symPins: Object.keys(pins) });
  };
  put('U1', 'mcu', U1, { model: 'XIAO ESP32-S3 Plus' }, 0);
  put('U2', 'chip', U2, { model: 'INMP441' }, 10);
  put('U3', 'chip', U3, { model: 'MAX98357A' }, 20);
  put('LS1', 'speaker', { a: 'P', b: 'N' }, { z: 8 }, 30);
  if (change.DS1) put('DS1', 'display', OLED, { addr: 0x3d }, 50);
  if (change.DS2) put('DS2', 'chip', TFT, { model: 'MSP2807' }, 60);
  if (change.R1) put('R1', 'res', { a: '', b: '' }, { r: 1e5 }, 40);
  const doc = { bsc: 1, name: 't', sim: {}, probes: [], parts, wires: [], labels, symbols: { drawn: { id: 'drawn', pins: [{ number: 'OUT+', name: '+' }] } } };
  return wiring(doc, buildTopology(doc), 'U1');
}
const fine = { mic: 3.3, amp: 3.3, sd: 3.3 };

test('finds the microphone, the amplifier and the speaker', () => {
  const w = sheet();
  assert.deepEqual(w.pads.map(p => `${p.name}=${p.gpio}`), ['D1=2', 'D2=3', 'D4=5', 'D8=7', 'D9=8', 'D10=9', 'D5=6']);
  assert.deepEqual(forChip(w), { pins: [2, 3, 5, 7, 8, 9, 6], screens: [], mic: { bclk: 7, ws: 8, data: 5, right: false }, amp: { bclk: 7, ws: 8, data: 9, enable: 3 } });
  assert.equal(w.amp.speaker, 'LS1');
  assert.deepEqual(problems(w, [], fine), []);
  assert.equal(sheet({ U2: { 'L/R': '3V3' } }).mic.right, true);
});

test('gain follows the GAIN pin', () => {
  const gain = (net, r) => sheet({ U3: { GAIN: net }, ...(r ? { R1: { a: net, b: r } } : {}) }).amp.gainDb;
  assert.deepEqual([gain(''), gain('0'), gain('3V3'), gain('G', '0'), gain('G', '3V3')], [9, 12, 6, 15, 3]);
  // 2.1 dBV + 9 dB = 3.589 V rms
  assert.ok(Math.abs(fullScaleVolts(9) - 5.076) < 0.01);
});

test('says which wire is wrong', () => {
  const tx = { port: 0, tx: true, bclk: 7, ws: 8, data: 9, rate: 16000 }, rx = { ...tx, tx: false, data: 6 };
  assert.deepEqual(problems(sheet(), [tx, rx], fine), ['U2 data is wired to D4, but the firmware uses D5.']);
  const loose = sheet({ U2: { SD: '' } });
  assert.equal(forChip(loose).mic, null);
  assert.deepEqual(problems(loose, [], fine), ['U2 data: not wired to the microcontroller.']);
  assert.deepEqual(problems(sheet({ LS1: { b: 'X' } }), [], fine), ['No speaker between the outputs of U3.']);
  assert.deepEqual(problems(sheet({ U3: { SD: '' } }), [], fine), ['U3 SD is open, so the amplifier stays off.']);
  assert.deepEqual(problems(sheet(), [], { mic: 0, amp: 1, sd: 0 }), ['U2 has no supply (0.0 V).', 'U3 has no supply (1.0 V).']);
});

test('pads, supply and clock of the AVRs and the STM32', () => {
  const chip = (variant, p = {}) => {
    const part = { id: 'U1', type: 'mcu', variant, p, pins: [] }, n = pinNames('mcu', variant, p);
    part.pins = n.map((_, k) => [4 * k, 0]);
    const doc = { bsc: 1, name: 't', sim: {}, probes: [], parts: [part], wires: [], labels: [], symbols: {} };
    const w = wiring(doc, buildTopology(doc), 'U1');
    return { part, gpio: Object.fromEntries(w.pads.map(x => [x.name, x.gpio])), rails: [n[w.vdd], n[w.gnd]], count: w.pads.length };
  };
  const mega = chip('atmega328p_tqfp32'), tiny = chip('attiny85_dip8', { fclk: 1e6 }), stm = chip('stm32f103c8_lqfp48');
  const { PB0, PB7, PC0, PC6, PD0, PD7, ADC7, AREF } = mega.gpio;
  assert.deepEqual([PB0, PB7, PC0, PC6, PD0, PD7, ADC7, AREF, mega.count], [0, 7, 8, 14, 16, 23, 25, 26, 26]);
  assert.deepEqual(tiny.gpio, { PB0: 0, PB1: 1, PB2: 2, PB3: 3, PB4: 4, PB5: 5 });
  assert.deepEqual([stm.gpio.PA0, stm.gpio.PB0, stm.gpio.PC13, stm.gpio.PD1, stm.gpio.NRST, stm.count], [0, 16, 45, 49, 50, 38]);
  assert.deepEqual([mega.rails, tiny.rails, stm.rails], [['VCC_4', 'GND_3'], ['VCC', 'GND'], ['VDD_1', 'VSSA']]);
  assert.deepEqual([mega, tiny, stm].map(c => [chipModel(c.part), clockHz(c.part)]), [['atmega328p', 16e6], ['attiny85', 1e6], ['stm32f103', null]]);
  assert.equal(canRun({ id: 'U2', type: 'mcu', variant: 'generic', p: {}, pins: [] }), false);
});

const lit = { vdd: 3.3, led: 3.3, contrast: null };
test('finds displays and the touch pins', () => {
  const w = sheet({ DS1: {}, DS2: {} });
  assert.deepEqual(forChip(w).screens, [
    { id: 'DS1', kind: 'oled_i2c', sda: 5, scl: 2, addr: 0x3d },
    { id: 'DS2', kind: 'tft', spi: { clk: 7, mosi: 9, dc: 3, cs: 2, reset: null }, touch: { clk: 7, mosi: 9, miso: 8, cs: 5, irq: null } },
  ]);
  assert.deepEqual(w.screens.map(touchable), [false, true]);
  assert.deepEqual(w.screens.flatMap(s => screenProblems(w, s, lit, [[5, 2]], null)), []);
  assert.equal(forChip(sheet({ DS2: { CS: '0' } })).screens[0].spi.cs, null);
});

test('says why a display stays dark', () => {
  const say = (change, v = lit, i2c = [], lost = null) => { const w = sheet(change); return w.screens.flatMap(s => screenProblems(w, s, v, i2c, lost)); };
  assert.deepEqual(say({ DS1: { SDA: '' } }), ['DS1 SDA: not wired to the microcontroller.']);
  assert.deepEqual(say({ DS1: {} }, lit, [[2, 5]]), ['DS1 SDA is wired to D4, but the firmware uses D1.', 'DS1 SCL is wired to D1, but the firmware uses D4.']);
  assert.deepEqual(say({ DS2: {} }, lit, [], { clk: 7, mosi: 9 }), ['DS2 is not selected: the firmware does not use D1 as its CS pin.']);
  assert.deepEqual(say({ DS2: { CS: '' } }), ['DS2 CS is not low. Connect it to GND or to a pad.']);
  assert.deepEqual(forChip(sheet({ DS2: { CS: '3V3' } })).screens, []);
  assert.deepEqual(say({ DS2: { T_DO: '', LED: '' } }), ['DS2 LED is open, so the backlight is off.', 'DS2 touch does not work: T_DO not wired to the microcontroller.']);
  assert.deepEqual(say({ DS1: {} }, { ...lit, vdd: 0 }), ['DS1 has no supply (0.0 V).']);
});

test('backlight and supply', () => {
  const tft = sheet({ DS2: {} }).screens[0], byPad = sheet({ DS2: { LED: 'BTN' } }).screens[0];
  assert.deepEqual([brightness(tft, lit, {}), brightness(tft, { ...lit, led: 0 }, {}), brightness(tft, { ...lit, vdd: 0 }, {})], [1, 0, 0]);
  assert.equal(brightness(byPad, lit, { 2: { mode: 'pwm', hz: 5000, duty: 0.3 } }), 0.3);
});

test('picture bytes, its place and the finger', () => {
  // red and half green, low byte first
  assert.deepEqual([...rgba(btoa(String.fromCharCode(0x00, 0xf8, 0x00, 0x04)), 1)], [255, 0, 0, 255, 0, 130, 0, 255]);
  const body = [0, 0, 100, 100], above = screenRect(128, 64, body, null, []);
  assert.deepEqual(above, [-70, -170, 170, -50]);
  assert.deepEqual(screenRect(128, 64, body, null, [[0, -100, 10, -90]]), [-70, 150, 170, 270]);
  assert.deepEqual(glassOf({ body: [-10, -15, 12, 15], pins: [{ side: 'l' }] }), [-5, -13, 11, 14]);
  assert.equal(glassOf({ body: [-10, -15, 12, 15], pins: [{ side: 'r' }] }), null);
  assert.deepEqual([pointOn({ width: 320, height: 240 }, 0.5, 0.5), pointOn({ width: 320, height: 240 }, 1.2, -1)], [[160, 120], [319, 0]]);
});

test('pin modes and paths', () => {
  assert.deepEqual(liveMode('D1', { mode: 'in', pull: 1 }), [['fw_D1', 1]]);
  assert.deepEqual(liveMode('D2', { mode: 'out', high: true }), [['fw_D2', 4]]);
  assert.deepEqual(liveMode('D3', { mode: 'pwm', hz: 1000, duty: 0.25 }), [['fw_D3_hz', 1000], ['fw_D3_duty', 0.25], ['fw_D3', 7]]);
  assert.equal(storedPath('/a/b/build/x.bin', '/a/b/c.bsc'), 'build/x.bin');
  assert.equal(fullPath('build/x.bin', '/a/b/c.bsc'), '/a/b/build/x.bin');
  assert.equal(storedPath('/z/x.bin', '/a/b/c.bsc'), '/z/x.bin');
  assert.equal(fullPath('C:\\fw\\x.bin', 'C:\\c.bsc'), 'C:\\fw\\x.bin');
});
