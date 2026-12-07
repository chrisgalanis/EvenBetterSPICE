// The Chat tab: what Claude is told about the circuit (panels/chat/context.ts) and how its answers are laid out
// (panels/chat/format.ts). Run: node --test ui/tests/chat.test.mjs
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
const here = path.dirname(fileURLToPath(import.meta.url));
const vite = await createServer({ root: path.join(here, '..'), appType: 'custom', logLevel: 'silent', server: { middlewareMode: true, hmr: false, ws: false }, optimizeDeps: { noDiscovery: true } });
after(() => vite.close());
const { circuitText, promptText, subjects } = await vite.ssrLoadModule('/src/panels/chat/context.ts');
const { blocks } = await vite.ssrLoadModule('/src/panels/chat/format.ts');
const { buildTopology } = await vite.ssrLoadModule('/src/engine/topology.ts');

// V1 feeds R1, R1 feeds OUT, C1 from OUT to ground, U1 has one pin on OUT and one open
const doc = {
  bsc: 1, name: 'rc', sim: {}, probes: [],
  parts: [
    { id: 'V1', type: 'vdc', pins: [[0, 0], [0, 4]], p: { v: 5 } },
    { id: 'R1', type: 'res', pins: [[0, 0], [4, 0]], p: { r: 4700 } },
    { id: 'C1', type: 'cap', pins: [[4, 0], [4, 4]], p: { c: 1e-7 } },
    { id: 'U1', type: 'chip', variant: 'generic', pins: [[8, 0], [8, 2]], symbol: 'mic', symPins: ['9', ['4', '5']], p: { model: 'INMP441' } },
    { id: 'G1', type: 'gnd', pins: [[0, 4]] },
  ],
  wires: [[4, 0, 8, 0], [0, 4, 4, 4]], labels: [{ name: 'OUT', at: [4, 0] }],
  symbols: { mic: { id: 'mic', pins: [{ number: '9', name: 'SCK' }, { number: '4', name: 'L/R' }] } },
};
const topo = buildTopology(doc);
const text = (selection, reading = () => null, d = doc) => circuitText({ doc: d, topo: d === doc ? topo : buildTopology(d), selection, reading });

test('a selected part: its value, each pin by name with its net and readings, and who shares the net', () => {
  const t = text(['R1'], id => (id === 'R1' ? { pinV: [5, 3.3], pinI: [0.001, -0.001] } : null));
  assert.match(t, /Selected by the user: R1\n/);
  assert.match(t, /R1: res 4\.7\skΩ \{"r":4700\}/);
  assert.match(t, /: OUT, 3\.3\sV, [-−]1\smA/);
  assert.match(t, /^OUT: R1\.\S+, C1\.\S+, U1\.SCK$/m);
  assert.match(t, /OTHER PARTS\nV1: /);
});

test('a pin that goes nowhere is said to be not connected', () => {
  const t = text(['U1']);
  assert.match(t, /SCK: OUT\n/);
  assert.match(t, /L\/R: not connected/);
});

test('a selected wire or label is asked about as its net; nothing selected is the whole circuit', () => {
  assert.deepEqual(subjects(doc, topo, ['w:4,0,8,0', 'l:OUT@4,0']), { parts: [], nets: ['OUT'], modules: [] });
  assert.match(text([]), /the question is about the whole circuit/);
});

test('a big sheet keeps the selected part and its neighbours, and counts what it leaves out', () => {
  const parts = Array.from({ length: 900 }, (_, i) => ({ id: `R${i}`, type: 'res', pins: [[i * 2, 0], [i * 2 + 2, 0]], p: { r: 1 } }));
  const t = text(['R800'], () => null, { ...doc, parts, wires: [], labels: [] });
  for (const id of ['R799', 'R800', 'R801']) assert.match(t, new RegExp(`^${id}: res`, 'm'));
  assert.match(t, /\(500 more parts are not listed\)/);
});

test('the prompt: circuit, what was said before (not the failed answers), then the question', () => {
  const p = promptText('CIRCUIT', [{ role: 'user', text: 'why?', about: ['R1'] }, { role: 'claude', text: 'Because.' }, { role: 'claude', text: '', error: 'x' }], 'and C1?');
  assert.equal(p, '<circuit>\nCIRCUIT\n</circuit>\n\n<conversation>\nUser (with R1 selected): why?\n\nYou: Because.\n</conversation>\n\nand C1?');
});

test('answers: paragraphs, lists, bold and code; HTML stays text', () => {
  const b = blocks('**R1** limits `OUT`.\n\n- one\n- two\n\n1. a\n\n<img onerror=x>');
  assert.deepEqual(b.map(x => [x.kind, x.lines.length]), [['p', 1], ['ul', 2], ['ol', 1], ['p', 1]]);
  assert.deepEqual(b[0].lines[0].map(s => s.kind), ['b', 'text', 'code', 'text']);
  assert.deepEqual(b[3].lines[0], [{ kind: 'text', text: '<img onerror=x>' }]);
});
