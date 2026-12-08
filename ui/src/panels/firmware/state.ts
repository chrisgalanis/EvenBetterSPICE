// Running firmware: the loop that carries pins, serial text and sound between the emulated chip (src-tauri/src/firmware.rs),
// the live circuit and this computer's microphone and speaker. One chip at a time. It goes on while the tab is closed.
import { signal } from '@preact/signals';
import * as C from '@/state/circuit';
import * as S from '@/state/sim';
import { rememberPref } from '@/state/ui';
import { tauriInvoke } from '@/agent/desktop';
import { Audio, type Source } from './audio';
import { paint, type Picture } from './picture';
import { liveScreens, screenClock } from '@/state/screens';
import { brightness, chipModel, clockHz, forChip, fullPath, fullScaleVolts, liveMode, problems, screenProblems, storedPath, touchable, wiring, type PinMode, type Route, type ScreenLive, type Wired } from './wiring';

interface Report {
  time: number; seq: number; pins: Record<string, PinMode>; usb: string; uart0: string; i2s: Route[]; rate: number; sound: number[];
  resets: number; fault: string | null; powered: boolean; slow: boolean;
  i2c: [number, number][]; lostSpi: { clk: number | null; mosi: number | null } | null; screens?: [string, Picture][];
}
const EVERY_MS = 15, PICTURE_MS = 35, KEEP_TEXT = 40000;

/** The part whose firmware runs. */
export const active = signal<string | null>(null);
export const starting = signal(false);
export const error = signal('');
export const micError = signal('');
/** Chip state for the status line, refreshed about 5 times a second. */
export const status = signal<{ time: number; powered: boolean; slow: boolean; resets: number; fault: string | null } | null>(null);
export const hints = signal<string[]>([]);
/** Displays of the running firmware, for the tab. */
export const screenIds = signal<string[]>([]);
export const level = signal<{ mic: number; out: number }>({ mic: 0, out: 0 });
export const serial = signal<{ usb: string; uart0: string }>({ usb: '', uart0: '' });
export const source = signal<Source>('mic');
export const volume = signal(0.8);
rememberPref('firmwareSource', source, v => ['mic', 'tone', 'silence'].includes(v as string));
rememberPref('firmwareVolume', volume, v => typeof v === 'number' && v >= 0 && v <= 1);

interface Run { run: number; id: string; key: string; tab: number; audio: Audio; typed: string; typedUart0: boolean; reset: boolean; pads: Wired['pads']; fingers: [string, [number, number] | null][] }
let now: Run | null = null;
const message = (e: unknown) => String((e as any)?.message ?? e);

export async function choose(id: string) {
  const file = await tauriInvoke<string | null>('pick_firmware');
  if (!file || !C.partById(id)) return;
  if (now?.id === id) stop();
  S.setParam(id, 'firmware', storedPath(file, C.filePath.peek()));
  await start(id);
}

/** `quiet`: started by an agent, which never turns on this computer's microphone. The microphone part hears the test tone. */
export async function start(id: string, quiet = false) {
  if (quiet && source.peek() === 'mic') source.value = 'tone';
  if (starting.peek()) return;
  stop();
  const part = C.partById(id), w = wiring(C.doc.peek(), C.topology.peek(), id), file = String(part?.p?.firmware ?? '');
  if (!part || !w || !file) return;
  starting.value = true;
  error.value = '';
  serial.value = { usb: '', uart0: '' };
  // made here, while the click still counts as permission to play sound
  const audio = new Audio(), tab = C.activeDoc.peek(), key = S.enginePartId(id);
  audio.setVolume(volume.peek());
  try {
    const run = await tauriInvoke<number>('firmware_start', { path: fullPath(file, C.filePath.peek()), model: chipModel(part), hz: clockHz(part), wiring: forChip(w) });
    now = { run, id, key, tab, audio, typed: '', typedUart0: false, reset: false, pads: w.pads, fingers: [] };
    active.value = id;
    if (w.mic) void listen(now);
    void loop(now);
  } catch (e) {
    audio.close();
    error.value = message(e);
  } finally { starting.value = false; }
}

async function listen(r: Run) {
  micError.value = '';
  try { await r.audio.listen(source.peek()); } catch (e) { if (now === r) micError.value = message(e); }
}

export function stop() {
  const r = now;
  if (!r) return;
  now = null;
  r.audio.close();
  tauriInvoke('firmware_stop', { run: r.run }).catch(e => console.warn('firmware_stop', e));
  // the pins go back to the modes written in the part
  if (C.activeDoc.peek() === r.tab) for (const p of r.pads) S.pressParam(r.key, `fw_${p.name}`, -1);
  liveScreens.clear(); screenClock.n++;
  active.value = null; screenIds.value = []; status.value = null; hints.value = []; level.value = { mic: 0, out: 0 }; micError.value = '';
}

export function restart() { if (now) now.reset = true; }
export function setSource(s: Source) { source.value = s; if (now) void listen(now); }
export function setVolume(v: number) { volume.value = v; now?.audio.setVolume(v); }
export function type(text: string, uart0: boolean) { if (now) { now.typed += text; now.typedUart0 = uart0; } }

const add = (old: string, more: string) => (more ? (old + more.replace(/\r\n/g, '\n')).slice(-KEEP_TEXT) : old);
const peak = (x: ArrayLike<number>) => { let m = 0; for (let i = 0; i < x.length; i++) m = Math.max(m, Math.abs(x[i])); return m; };

async function loop(r: Run) {
  let doc = C.doc.peek(), topo = C.topology.peek(), w = wiring(doc, topo, r.id), sent = '', engine = S.liveDoc(), engineT = 0;
  // modes the circuit has been told, and from which frame on it shows them
  let told: Record<string, string> = {};
  const due: { seq: number; frame: number }[] = [];
  let frames = 0, seen = 0, shown = 0, micPeak = 0, outPeak = 0, routes: Route[] = [];
  let asked = 0, lost: Report['lostSpi'] = null, modes: Record<string, PinMode> = {};
  const pictures = new Map<string, Picture>(), light = new Map<string, number>(), panels = new Map<string, HTMLCanvasElement>();
  const offFrame = S.frame.subscribe(() => { frames++; });
  try {
    while (now === r) {
      if (C.activeDoc.peek() !== r.tab) { stop(); return; }
      S.keepGoing();
      // inside another module the sheet on screen does not have the part: the chip runs on with the last voltages
      const here = S.enginePartId(r.id) === r.key;
      if (here && (doc !== C.doc.peek() || topo !== C.topology.peek())) {
        doc = C.doc.peek(); topo = C.topology.peek();
        if (!C.partById(r.id)) { stop(); return; }
        w = wiring(doc, topo, r.id) ?? w;
      }
      const input: Record<string, unknown> = { seen };
      let ampV: number | null = null, sdV: number | null = null, micV: number | null = null;
      if (here && w) {
        const f = S.frame.peek(), v = (id: string) => (f ? S.partReading(id, f)?.pinV : undefined);
        const own = v(r.id), across = (p: number[] | undefined, a: number, b: number) => (p && a >= 0 && b >= 0 && isFinite(p[a] - p[b]) ? p[a] - p[b] : null);
        if (own) {
          const g = own[w.gnd] ?? 0, vdd = across(own, w.vdd, w.gnd);
          if (vdd !== null) input.vdd = vdd;
          input.volts = w.pads.filter(p => isFinite(own[p.pin])).map(p => [p.gpio, own[p.pin] - g]);
        }
        if (w.mic) micV = across(v(w.mic.id), w.mic.pins.vdd, w.mic.pins.gnd);
        if (w.amp) { const p = v(w.amp.id); ampV = across(p, w.amp.pins.vdd, w.amp.pins.gnd); sdV = across(p, w.amp.pins.sd, w.amp.pins.gnd); }
        const wires = forChip(w), text = JSON.stringify(wires);
        if (text !== sent) { input.wiring = wires; sent = text; lost = null; }
        r.pads = w.pads;
      }
      if (w?.mic) {
        const pcm = r.audio.take();
        if (micV !== null && micV < 1.6) pcm.fill(0);
        micPeak = Math.max(micPeak, peak(pcm) / 32768);
        input.mic = Array.from(pcm); input.micRate = r.audio.rate;
      }
      const t0 = performance.now();
      if (w?.screens.length && t0 - asked >= PICTURE_MS) { input.screens = true; asked = t0; }
      if (r.fingers.length) {
        // a tap shorter than one turn still goes down first and up the next time
        const up = r.fingers.findIndex(([, at], k) => k > 0 && (at === null) !== (r.fingers[0][1] === null));
        input.touch = r.fingers.splice(0, up < 0 ? r.fingers.length : up).slice(-1);
      }
      if (r.typed) { input.text = r.typed; input.textUart0 = r.typedUart0; r.typed = ''; }
      if (r.reset) { input.reset = true; r.reset = false; told = {}; lost = null; }
      const rep = await tauriInvoke<Report>('firmware_sync', { run: r.run, input });
      if (now !== r) return;
      routes = rep.i2s;
      modes = rep.pins;
      lost = rep.lostSpi ?? lost;
      // live readings of a display: its supply, backlight pin and contrast
      const look = (id: string, p: { vdd: number; gnd: number; led: number }): ScreenLive => {
        const f = S.frame.peek(), v = f && S.partReading(id, f)?.pinV, x = f?.extra?.[id] as Record<string, number> | undefined;
        const diff = (a: number) => (v && a >= 0 && p.gnd >= 0 && isFinite(v[a] - v[p.gnd]) ? v[a] - v[p.gnd] : null);
        return { vdd: diff(p.vdd), led: diff(p.led), contrast: typeof x?.contrast === 'number' ? x.contrast : null };
      };
      for (const [id, p] of rep.screens ?? []) { pictures.set(id, p); light.delete(id); }
      if (here && w) {
        for (const s of w.screens) {
          const p = pictures.get(s.id);
          if (!p) continue;
          const b = rep.powered ? Math.round(brightness(s, look(s.id, s.pins), modes) * 20) / 20 : 0;
          if (light.get(s.id) === b && liveScreens.has(s.id)) continue;
          light.set(s.id, b);
          let c = panels.get(s.id);
          if (!c) { c = document.createElement('canvas'); panels.set(s.id, c); }
          paint(c, p, b);
          liveScreens.set(s.id, { picture: c, touch: touchable(s) ? at => { r.fingers.push([s.id, at]); } : undefined });
          screenClock.n++;
        }
        for (const id of [...liveScreens.keys()]) if (!w.screens.some(s => s.id === id)) liveScreens.delete(id);
      } else if (liveScreens.size) liveScreens.clear();
      if (liveScreens.size !== screenIds.peek().length || screenIds.peek().some(id => !liveScreens.has(id))) screenIds.value = [...liveScreens.keys()];

      // a new or restarted engine has forgotten the modes
      if (engine !== S.liveDoc() || S.time.peek() < engineT) { engine = S.liveDoc(); told = {}; }
      engineT = S.time.peek();
      let changed = false;
      for (const p of r.pads) {
        const mode = rep.powered ? rep.pins[p.gpio] ?? { mode: 'in', pull: 0 } as PinMode : { mode: 'in', pull: 0 } as PinMode, text = JSON.stringify(mode);
        if (told[p.name] === text) continue;
        told[p.name] = text; changed = true;
        for (const [k, v] of liveMode(p.name, mode)) S.pressParam(r.key, k, v);
      }
      // two frames on, the voltages are those with the new modes (the first may have been on its way already)
      if (changed) due.push({ seq: rep.seq, frame: frames + 2 });
      else if (!due.length) seen = rep.seq;
      while (due.length && frames >= due[0].frame) seen = due.shift()!.seq;

      if (rep.usb || rep.uart0) serial.value = { usb: add(serial.peek().usb, rep.usb), uart0: add(serial.peek().uart0, rep.uart0) };
      if (rep.sound.length && w?.amp) {
        const on = w.amp.speaker && !w.amp.sdOpen && (ampV === null || ampV >= 2.5) && (w.amp.enable !== null || sdV === null || sdV >= 0.16);
        const rail = ampV ?? 5, k = fullScaleVolts(w.amp.gainDb) / 32768;
        // the bridge output reaches the supply and no further: 1 on this computer's speaker is 5.5 V, the chip's highest supply
        const x = Float32Array.from(rep.sound, s => (on ? Math.max(-rail, Math.min(rail, s * k)) / 5.5 : 0));
        outPeak = Math.max(outPeak, peak(x));
        r.audio.play(rep.rate, x);
      }
      const t = performance.now();
      if (t - shown > 200) {
        shown = t;
        status.value = { time: rep.time, powered: rep.powered, slow: rep.slow, resets: rep.resets, fault: rep.fault };
        level.value = { mic: micPeak, out: outPeak };
        micPeak = outPeak = 0;
        if (w) { const h = [...problems(w, routes, { mic: micV, amp: ampV, sd: sdV }), ...w.screens.flatMap(s => screenProblems(w!, s, look(s.id, s.pins), rep.i2c, lost))]; if (h.join() !== hints.peek().join()) hints.value = h; }
      }
      await new Promise(ok => setTimeout(ok, EVERY_MS));
    }
  } catch (e) {
    if (now === r) { stop(); error.value = message(e); }
  } finally { offFrame(); }
}
