// The firmware tools of Jarvis and other agents: the sketches beside the circuit (src-tauri/src/sketch.rs), and running the result.
import * as C from '@/state/circuit';
import * as S from '@/state/sim';
import { tauriInvoke } from '@/agent/desktop';
import { asking, changedFiles } from '@/panels/chat/state';
import * as F from './state';
import { canRun, chipModel, clockHz, wiring, type Model } from './wiring';

type Args = Record<string, any>;
const wait = (ms: number) => new Promise(ok => setTimeout(ok, ms));

/** Boards whose name follows from the part. The others have cores by several makers: the agent or the user says which. */
export const board = (model: Model | null, hz: number): string | null =>
  model === 'esp32s3' ? 'esp32:esp32:XIAO_ESP32S3_Plus' : model !== 'atmega328p' ? null : hz === 8e6 ? 'arduino:avr:pro:cpu=8MHzatmega328' : hz === 16e6 ? 'arduino:avr:uno' : null;

function chip(id: unknown) {
  const all = C.doc.peek().parts.filter(canRun), p = id ? all.find(x => x.id === id) : all.length === 1 ? all[0] : undefined;
  if (p) return p;
  throw new Error(!all.length ? 'This sheet has no microcontroller that can run firmware. Place a XIAO ESP32-S3 Plus, or an mcu with the variant ATmega328P, ATtiny85 or STM32F103C8.'
    : `Give id: the microcontroller. On this sheet: ${all.map(x => x.id).join(', ')}.`);
}
const circuit = () => C.filePath.peek() ?? '';
const boardOf = (p: ReturnType<typeof chip>) => board(chipModel(p), clockHz(p) ?? 0);
/** Changes made for the answer being written can be taken back with it. */
const forAnswer = (author: string) => (author === 'ai:Jarvis' && asking.peek()) || null;

export async function project(a: Args) {
  const found = C.doc.peek().parts.some(canRun) ? chip(a.id) : null;
  const r = await tauriInvoke<Args>('sketch_project', { circuit: circuit() });
  return { ...r, chip: found && {
    id: found.id, model: chipModel(found), board: boardOf(found), loaded: found.p?.firmware ?? null, running: F.active.peek() === found.id,
    pads: Object.fromEntries((wiring(C.doc.peek(), C.topology.peek(), found.id)?.pads ?? []).map(p => [p.name, p.gpio])),
  } };
}

export const read = async (a: Args) => ({ path: a.path, text: await tauriInvoke<string>('sketch_read', { circuit: circuit(), file: String(a.path ?? '') }) });

export async function write(a: Args, author: string) {
  const answer = forAnswer(author);
  const r = await tauriInvoke<Args>('sketch_write', { circuit: circuit(), file: String(a.path ?? ''), text: a.text ?? null, edits: a.edits ?? null, answer });
  if (answer) changedFiles(answer);
  return r;
}

/** `load` puts the built file into the part, as an edit of the agent. */
export async function build(a: Args, author: string, load: (id: string, file: string) => void) {
  const path = circuit(), tab = C.activeDoc.peek(), part = a.load === false && !a.id && a.board ? null : chip(a.id), answer = forAnswer(author);
  const name = a.board ?? (part && boardOf(part));
  if (!name) throw new Error('Give board: the board name of arduino-cli, for example STMicroelectronics:stm32:GenF1:pnum=BLUEPILL_F103C8.');
  let sketch = a.sketch;
  if (!sketch) {
    const all = (await tauriInvoke<Args>('sketch_project', { circuit: path })).sketches as string[];
    if (all.length !== 1) throw new Error(all.length ? `Give sketch: ${all.join(' or ')}.` : 'There is no sketch yet. Write one with firmware_write: <name>/<name>.ino.');
    sketch = all[0];
  }
  const r = await tauriInvoke<Args>('sketch_build', { circuit: path, build: { sketch, board: name, name: a.name ?? 'sim', defines: a.defines ?? {} }, answer });
  if (!r.ok) return r;
  if (answer) changedFiles(answer);
  if (a.load === false || !part) return { ...r, loaded: false };
  if (C.activeDoc.peek() !== tab || circuit() !== path || !C.partById(part.id)) return { ...r, loaded: false, note: 'The user switched to another circuit, so the result was not loaded.' };
  if (F.active.peek() === part.id) F.stop();
  if (part.p?.firmware !== r.firmware) load(part.id, r.firmware);
  return { ...r, loaded: true };
}

export async function run(a: Args) {
  const part = chip(a.id), seconds = Math.min(120, Math.max(0.5, Number(a.seconds) || 4));
  const presses = ((a.press ?? []) as Args[]).map(p => {
    const b = C.partById(String(p.id));
    if (b?.type !== 'sw' || !/^push_/.test(b.variant || '')) throw new Error(`${p.id} is not a push button of this sheet.`);
    return { key: S.enginePartId(b.id), at: Number(p.at) || 0, end: (Number(p.at) || 0) + (Number(p.for) || 0.3), down: -1, done: false };
  });
  if (!part.p?.firmware) throw new Error(`${part.id} has no firmware yet: call firmware_build.`);
  if (String(part.p?.code ?? '').trim()) throw new Error(`${part.id} also has a program in its Code tab, and that one drives the pins. Remove its \`code\` parameter to run firmware.`);
  if (!S.running.peek()) S.play();
  const on = a.restart === false && F.active.peek() === part.id;
  if (!on) {
    await F.start(part.id, true);
    if (F.active.peek() !== part.id) throw new Error(F.error.peek() || 'The firmware did not start.');
  }
  const before = on ? { ...F.serial.peek() } : { usb: '', uart0: '' };
  if (a.type) F.type(String(a.type), chipModel(part) !== 'esp32s3');
  // by the chip's own clock, which stands still with the window
  const first = on ? F.status.peek()?.time ?? 0 : 0, limit = performance.now() + (seconds * 4 + 10) * 1000;
  let seen = performance.now(), from = F.status.peek()?.time ?? 0;
  const clock = () => { const t = F.status.peek()?.time ?? 0; if (t !== from) { from = t; seen = performance.now(); } return t - first + (t ? Math.min(0.25, (performance.now() - seen) / 1000) : 0); };
  let frames = 0;
  const off = S.frame.subscribe(() => { frames++; });
  try {
    while (F.active.peek() === part.id && performance.now() < limit) {
      const t = clock();
      for (const p of presses) {
        if (p.done || t < p.at) continue;
        if (p.down < 0) { p.down = frames; S.pressParam(p.key, 'state', 1); }
        // in a window that draws slowly the press lasts until the circuit has shown it
        else if (t >= p.end && frames >= p.down + 4) { p.done = true; S.pressParam(p.key, 'state', 0); }
      }
      if ((t >= seconds && !presses.some(p => p.at < seconds && !p.done)) || F.status.peek()?.fault) break;
      await wait(20);
    }
  } finally { off(); for (const p of presses) if (p.down >= 0 && !p.done) S.pressParam(p.key, 'state', 0); }
  const st = F.status.peek(), text = F.serial.peek();
  const more = (k: 'usb' | 'uart0') => (text[k].startsWith(before[k]) ? text[k].slice(before[k].length) : text[k]).slice(-6000);
  return {
    id: part.id, running: F.active.peek() === part.id, time: st?.time ?? 0, powered: st?.powered ?? false, resets: st?.resets ?? 0, fault: st?.fault ?? null, slow: st?.slow ?? false,
    error: F.error.peek() || undefined, hints: F.hints.peek(), serial: more('usb'), uart0: more('uart0'), displays: F.screenIds.peek(),
    ...(wiring(C.doc.peek(), C.topology.peek(), part.id)?.mic ? { microphone: F.source.peek() === 'mic' ? "this computer's" : `${F.source.peek()}. The user can choose this computer's microphone in the firmware window.` } : {}),
  };
}
