// The Jarvis layout (shell/jarvis): short commands, where windows open, the steps of an answer, and the contrast of its colours.
// Run: node --test ui/tests/jarvis.test.mjs
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer } from 'vite';
const here = path.dirname(fileURLToPath(import.meta.url));
const vite = await createServer({ root: path.join(here, '..'), appType: 'custom', logLevel: 'silent', server: { middlewareMode: true, hmr: false, ws: false }, optimizeDeps: { noDiscovery: true } });
after(() => vite.close());
const { said } = await vite.ssrLoadModule('/src/shell/jarvis/say.ts');
const W = await vite.ssrLoadModule('/src/shell/jarvis/windows.ts');
const { addStep, splitSay } = await vite.ssrLoadModule('/src/panels/chat/context.ts');
const { spoken, PAUSE } = await vite.ssrLoadModule('/src/shell/jarvis/spoken.ts');
const L = await vite.ssrLoadModule('/src/editor/looks.ts');

test('short commands open and close windows, alone or together', () => {
  assert.deepEqual(said('Jarvis, open the oscilloscope and the inspector please.'), { do: 'open', windows: ['scope', 'inspector'] });
  assert.deepEqual(said('can you show me the logic analyser?'), { do: 'open', windows: ['logic'] });
  assert.deepEqual(said('Close the firmware window'), { do: 'close', windows: ['firmware'] });
  assert.deepEqual(said('close everything'), { do: 'closeAll' });
  assert.equal(said('Pause the simulation').command, 'pause');
  assert.equal(said('undo that').command, 'edit.undo');
});

test('a sentence that is more than a command goes to Claude', () => {
  for (const t of ['open the oscilloscope and make it blink faster', 'show me how the timer works', 'I want to make a circuit of a blinking LED', 'run it from a 9 V battery', 'open the switch', 'save power in this circuit', ''])
    assert.equal(said(t), null, t);
});

test('every window has a name the bar understands', () => {
  for (const [id, w] of Object.entries(W.WINDOWS)) assert.deepEqual(said(`open the ${w.title}`), { do: 'open', windows: [id] }, w.title);
});

test('a new window takes free room, and stays inside a small stage', () => {
  const s = { w: 1000, h: 650 }, a = W.freePlace({ w: 620, h: 300 }, [], s), b = W.freePlace({ w: 340, h: 520 }, [a], s);
  assert.ok(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y, 'no overlap');
  const part = { x: 600, y: 20, w: 380, h: 200 };
  assert.ok(W.freePlace({ w: 400, h: 250 }, [], s, [part]).y >= 220, 'beside the parts when there is room');
  const p = W.inside({ x: 900, y: -50, w: 820, h: 480 }, { w: 600, h: 300 });
  assert.ok(p.x >= 0 && p.y >= 0 && p.x + p.w <= 600 && p.y + p.h <= 300, JSON.stringify(p));
});

test('a window opens where the user put it, else where there is room', () => {
  W.stage.value = { w: 1000, h: 650 };
  W.openWindow('scope'); W.place('scope', { x: 40, y: 50, w: 500, h: 250 }); W.closeWindow('scope'); W.openWindow('scope');
  assert.deepEqual(W.open.value[0].at, { x: 40, y: 50, w: 500, h: 250 });
  W.openWindow('logic'); W.openWindow('scope');
  assert.deepEqual(W.open.value.map(w => w.id), ['logic', 'scope'], 'asking again brings it to the front');
  W.closeAll();
  assert.equal(W.open.value.length, 0);
});

test('the steps of an answer: named for a person, the same one only once in a row', () => {
  let s = [];
  for (const t of ['get_circuit', 'check_drawing', 'apply', 'place_part', 'simulate', 'get_circuit']) s = addStep(s, t);
  assert.deepEqual(s, ['Reading the circuit', 'Editing the circuit', 'Simulating', 'Reading the circuit']);
});

const said1 = x => spoken(x).map(p => p.text);
test('what is read aloud: no markdown, units as words, names as people say them', () => {
  assert.deepEqual(said1('I changed **R2** from 68\u202fkΩ to `31.6 kΩ`. It blinks at 1.97 Hz.\n\n- LED peak: 11.4 mA\n- C1: 10 µF'),
    ['I changed R2 from 68 kilohms to 31.6 kilohms.', 'It blinks at 1.97 hertz.', 'L E D peak: 11.4 milliamps.', 'C1: 10 microfarads.']);
  assert.deepEqual(said1('From 1 V to −3 V at ±20 %'), ['From 1 volt to minus 3 volts at plus or minus 20 percent.']);
  assert.deepEqual(said1('10–20 mH'), ['10 to 20 millihenries.']);
  assert.deepEqual(said1('An LM317 (e.g. from TI) or a 555.'), ['An L M 3 1 7, for example from TI, or a 5 5 5.']);
  assert.deepEqual(said1('  \n- \n'), []);
  assert.ok(said1('word '.repeat(300)).every(s => s.length <= 301));
});

test('pauses: short between long clauses, longer after a sentence, longest after a paragraph', () => {
  assert.deepEqual(spoken('The LED now blinks twice as fast, because I lowered the timing resistor. Yes, done.\nShall I go on?'), [
    { text: 'The L E D now blinks twice as fast,', pause: PAUSE.clause }, { text: 'because I lowered the timing resistor.', pause: PAUSE.sentence },
    { text: 'Yes, done.', pause: PAUSE.paragraph }, { text: 'Shall I go on?', pause: PAUSE.paragraph }]);
});

test('the spoken part of an answer is heard, not shown, also while it is being written', () => {
  assert.deepEqual(splitSay('R2 is **31.6 kΩ**.\n\n<say>Done, it blinks faster.</say>'), { text: 'R2 is **31.6 kΩ**.', say: 'Done, it blinks faster.', choices: [] });
  for (const t of ['Done.\n<', 'Done.\n<sa', 'Done.\n<say', 'Done.\n<say>It bli']) assert.equal(splitSay(t).text, 'Done.', t);
  assert.deepEqual(splitSay('a < b'), { text: 'a < b', say: '', choices: [] });
});

test('an answer can offer choices, and what was said on the way joins the steps', () => {
  const a = splitSay('Battery or USB?\n<choices>\nGo ahead\n- Use a battery\n</choices>\n<say>Your call.</say>');
  assert.deepEqual(a, { text: 'Battery or USB?', say: 'Your call.', choices: ['Go ahead', 'Use a battery'] });
  for (const t of ['Ok.\n<ch', 'Ok.\n<choices>\nGo']) assert.equal(splitSay(t).text, 'Ok.', t);
  assert.deepEqual(addStep(addStep([], 'firmware_write'), 'firmware_build', 'Now I build it. '), ['Changing the firmware', 'Now I build it.', 'Building the firmware']);
});

const css = readFileSync(path.join(here, '../src/styles/tokens.css'), 'utf8');
const block = sel => {
  const i = css.indexOf(sel); assert.ok(i >= 0, `no block ${sel}`);
  return Object.fromEntries([...css.slice(css.indexOf('{', i) + 1, css.indexOf('}', i)).matchAll(/(--[\w-]+):\s*([^;]+);/g)].map(m => [m[1], m[2].trim()]));
};
const t = { ...block(':root {'), ...block(':root[data-ground="dark"][data-theme="jarvis"]') };
const val = k => { let v = t[k]; for (let i = 0; i < 4 && /^var\(/.test(v); i++) v = t[v.match(/var\((--[\w-]+)\)/)[1]]; return v; };
const hex = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16));
const ratio = (a, b) => L.contrast(hex(val(a)), hex(val(b)));

test('the colours are readable: text AA on ground and panels, parts and traces 3:1', () => {
  for (const bg of ['--ground', '--surface']) for (const k of ['--text', '--muted', '--faint', '--accent-text', '--ok', '--warn', '--danger']) assert.ok(ratio(k, bg) >= 4.5, `${k} on ${bg}: ${ratio(k, bg).toFixed(2)}`);
  assert.ok(ratio('--on-accent', '--accent') >= 4.5, 'button label');
  assert.ok(ratio('--sch-body', '--sch-bg') >= 3 && ratio('--label', '--sch-bg') >= 4.5, 'schematic');
  for (let i = 1; i <= 6; i++) assert.ok(ratio(`--tr${i}`, '--scope-bg') >= 3, `trace ${i}`);
});

test('the end of an improvement is told, its installing is not', async () => {
  const { news } = await vite.ssrLoadModule('/src/shell/jarvis/improve.ts');
  const w = state => ({ reason: null, state, title: 't', task: 't', branch: 'b', text: 'It can zoom.', steps: [], canUndo: false });
  assert.match(news(w('working'), w('ready')).text, /not in the app yet[^]*It can zoom/);
  assert.match(news(w('preparing'), w('failed')).say, /as it was/);
  for (const [a, b] of [[null, 'ready'], ['ready', 'ready'], ['working', 'working'], ['working', 'stopped'], ['installing', 'ready'], ['installing', 'installed']])
    assert.equal(news(a && w(a), w(b)), null, `${a} to ${b}`);
});
