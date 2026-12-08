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
const { wiring, forChip, problems, liveMode, fullScaleVolts, storedPath, fullPath } = await vite.ssrLoadModule('/src/panels/firmware/wiring.ts');
const { buildTopology } = await vite.ssrLoadModule('/src/engine/topology.ts');

// every pin sits on a point of its own, labels of the same name join them
const U1 = { '3V3': '3V3', GND: '0', D1: 'BTN', D2: 'AMP_SD', D4: 'DOUT', D8: 'BCLK', D9: 'WS', D10: 'DIN', D5: '' };
const U2 = { VDD: '3V3', GND: '0', SCK: 'BCLK', WS: 'WS', SD: 'DOUT', 'L/R': '0' };
const U3 = { VIN: '3V3', GND: '0', SD: 'AMP_SD', DIN: 'DIN', LRC: 'WS', BCLK: 'BCLK', GAIN: '', 'OUT+': 'P', 'OUT-': 'N' };
function sheet(change = {}) {
  const parts = [], labels = [];
  const put = (id, type, pins, p, y) => {
    const at = Object.values({ ...pins, ...change[id] }).map((net, k) => {
      const q = [k * 4, y];
      if (net === '0') parts.push({ id: `G${id}${k}`, type: 'gnd', pins: [q] }); else if (net) labels.push({ name: net, at: q });
      return q;
    });
    parts.push({ id, type, variant: type === 'speaker' || type === 'res' ? undefined : 'generic', pins: at, p: { ...p, pinout: Object.keys(pins).map(n => `${n}:l`).join(' ') }, symbol: 'drawn', symPins: Object.keys(pins) });
  };
  put('U1', 'mcu', U1, { model: 'XIAO ESP32-S3 Plus' }, 0);
  put('U2', 'chip', U2, { model: 'INMP441' }, 10);
  put('U3', 'chip', U3, { model: 'MAX98357A' }, 20);
  put('LS1', 'speaker', { a: 'P', b: 'N' }, { z: 8 }, 30);
  if (change.R1) put('R1', 'res', { a: '', b: '' }, { r: 1e5 }, 40);
  const doc = { bsc: 1, name: 't', sim: {}, probes: [], parts, wires: [], labels, symbols: { drawn: { id: 'drawn', pins: [{ number: 'OUT+', name: '+' }] } } };
  return wiring(doc, buildTopology(doc), 'U1');
}
const fine = { mic: 3.3, amp: 3.3, sd: 3.3 };

test('finds the microphone, the amplifier and the speaker', () => {
  const w = sheet();
  assert.deepEqual(w.pads.map(p => `${p.name}=${p.gpio}`), ['D1=2', 'D2=3', 'D4=5', 'D8=7', 'D9=8', 'D10=9', 'D5=6']);
  assert.deepEqual(forChip(w), { pins: [2, 3, 5, 7, 8, 9, 6], mic: { bclk: 7, ws: 8, data: 5, right: false }, amp: { bclk: 7, ws: 8, data: 9, enable: 3 } });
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

test('pin modes and paths', () => {
  assert.deepEqual(liveMode('D1', { mode: 'in', pull: 1 }), [['fw_D1', 1]]);
  assert.deepEqual(liveMode('D2', { mode: 'out', high: true }), [['fw_D2', 4]]);
  assert.deepEqual(liveMode('D3', { mode: 'pwm', hz: 1000, duty: 0.25 }), [['fw_D3_hz', 1000], ['fw_D3_duty', 0.25], ['fw_D3', 7]]);
  assert.equal(storedPath('/a/b/build/x.bin', '/a/b/c.bsc'), 'build/x.bin');
  assert.equal(fullPath('build/x.bin', '/a/b/c.bsc'), '/a/b/build/x.bin');
  assert.equal(storedPath('/z/x.bin', '/a/b/c.bsc'), '/z/x.bin');
  assert.equal(fullPath('C:\\fw\\x.bin', 'C:\\c.bsc'), 'C:\\fw\\x.bin');
});
