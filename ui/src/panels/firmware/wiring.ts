// What the sheet connects to a microcontroller that runs firmware: its pads, an I2S microphone, an I2S amplifier with its
// speaker. Pure: the state comes in as arguments (tests/firmware.test.mjs).
import type { BscDoc, BscPart } from '@/engine/types';
import type { Topology } from '@/engine/topology';
import { pinNames } from '@/editor/symbols/pins';

/** Arduino pin names of the Seeed XIAO ESP32-S3 boards (arduino-esp32, variants/XIAO_ESP32S3_Plus/pins_arduino.h). */
const XIAO_S3: Record<string, number> = {
  D0: 1, D1: 2, D2: 3, D3: 4, D4: 5, D5: 6, D6: 43, D7: 44, D8: 7, D9: 8, D10: 9,
  D11: 38, D12: 39, D13: 40, D14: 41, D15: 42, D16: 10, D17: 13, D18: 12, D19: 11,
};

/** The model's own pin names: a drawn symbol may shorten them (OUT+ as +). */
const names = (p: BscPart) => { const n = pinNames(p.type, p.variant, p.p); return p.pins.map((_, i) => String(n[i] ?? '')); };

/** The emulator has this part's chip. */
export const canRun = (p: BscPart) => p.type === 'mcu' && /ESP32-?S3/i.test(String(p.p?.model ?? ''));

export interface Pad { pin: number; name: string; gpio: number }
export interface MicPart { id: string; pins: { vdd: number; gnd: number }; wires: { bclk: number | null; ws: number | null; data: number | null }; right: boolean }
export interface AmpPart {
  id: string;
  pins: { vdd: number; gnd: number; sd: number };
  wires: { bclk: number | null; ws: number | null; data: number | null };
  /** the GPIO on the shutdown pin, null when no pad is */
  enable: number | null;
  sdOpen: boolean;
  gainDb: number;
  speaker: string | null;
}
export interface Wired { pads: Pad[]; vdd: number; gnd: number; mic: MicPart | null; amp: AmpPart | null }

export function wiring(doc: BscDoc, topo: Topology, id: string): Wired | null {
  const u = doc.parts.findIndex(p => p.id === id);
  if (u < 0 || !canRun(doc.parts[u])) return null;
  const own = names(doc.parts[u]), nets = topo.pinNets[u] ?? [];
  const xiao = /XIAO/i.test(String(doc.parts[u].p?.model ?? ''));
  const pads: Pad[] = [];
  own.forEach((name, pin) => {
    const gpio = (xiao ? XIAO_S3[name] : undefined) ?? Number(/^(?:GP)?IO(\d+)$/i.exec(name)?.[1] ?? NaN);
    if (gpio >= 0 && gpio < 49) pads.push({ pin, name, gpio });
  });
  const open = new Set(topo.openPins.map(o => `${o.part}:${o.pin}`));
  const padOn = (net: number | undefined) => (net === undefined ? null : pads.find(p => nets[p.pin] === net && !open.has(`${id}:${p.pin}`))?.gpio ?? null);

  const out: Wired = { pads, vdd: own.findIndex(n => /^(3V3|VDD|VCC)$/i.test(n)), gnd: own.findIndex(n => /^(GND|VSS)$/i.test(n)), mic: null, amp: null };
  doc.parts.forEach((p, i) => {
    if (p.type !== 'chip') return;
    const n = names(p).map(s => s.toUpperCase()), net = topo.pinNets[i] ?? [];
    const find = (...of: string[]) => n.findIndex(s => of.includes(s));
    const gpio = (pin: number) => (pin < 0 || open.has(`${p.id}:${pin}`) ? null : padOn(net[pin]));
    const bclk = find('SCK', 'BCLK'), ws = find('WS', 'LRC', 'LRCL', 'LRCLK'), gnd = find('GND'), vdd = find('VIN', 'VDD', '3V', '3V3');
    const outs = [find('OUT+'), find('OUT-')], din = find('DIN'), lr = find('L/R', 'SEL'), dout = find('SD', 'DOUT');
    if (bclk < 0 || ws < 0) return;
    if (din >= 0 && outs[0] >= 0 && outs[1] >= 0) {
      if (out.amp) return;
      const sd = find('SD', 'SD_MODE'), gain = find('GAIN', 'GAIN_SLOT');
      const ends = [net[outs[0]], net[outs[1]]];
      const speaker = doc.parts.find((q, k) => q.type === 'speaker' && ends[0] !== ends[1] && ends.every(e => (topo.pinNets[k] ?? []).includes(e)))?.id ?? null;
      out.amp = {
        id: p.id, pins: { vdd, gnd, sd }, wires: { bclk: gpio(bclk), ws: gpio(ws), data: gpio(din) },
        enable: gpio(sd), sdOpen: sd < 0 || open.has(`${p.id}:${sd}`), gainDb: gainOf(doc, topo, net[gain], net[vdd], net[gnd], gain < 0 || open.has(`${p.id}:${gain}`)), speaker,
      };
    } else if (dout >= 0 && lr >= 0) {
      if (!out.mic) out.mic = { id: p.id, pins: { vdd, gnd }, wires: { bclk: gpio(bclk), ws: gpio(ws), data: gpio(dout) }, right: net[lr] !== net[gnd] && net[lr] === net[vdd] };
    }
  });
  return out;
}

/** MAX98357A gain by its GAIN pin (datasheet 19-6779, table 8). */
function gainOf(doc: BscDoc, topo: Topology, gain: number, vdd: number, gnd: number, open: boolean): number {
  if (open) return 9;
  if (gain === gnd) return 12;
  if (gain === vdd) return 6;
  for (let k = 0; k < doc.parts.length; k++) {
    const n = topo.pinNets[k] ?? [];
    if (doc.parts[k].type !== 'res' || !n.includes(gain)) continue;
    if (n.includes(gnd)) return 15;
    if (n.includes(vdd)) return 3;
  }
  return 9;
}

/** The wiring as `firmware_start` and `firmware_sync` take it: a part counts when all three I2S wires reach the chip. */
export function forChip(w: Wired) {
  const all = (x: { bclk: number | null; ws: number | null; data: number | null } | undefined) => (x && x.bclk !== null && x.ws !== null && x.data !== null ? x : null);
  const mic = all(w.mic?.wires), amp = all(w.amp?.wires);
  return { pins: w.pads.map(p => p.gpio), mic: mic && { ...mic, right: w.mic!.right }, amp: amp && { ...amp, enable: w.amp!.enable } };
}

export interface Route { port: number; tx: boolean; bclk: number | null; ws: number | null; data: number | null; rate: number }
export type PinMode = { mode: 'in'; pull: number } | { mode: 'out' | 'open_drain'; high: boolean } | { mode: 'pwm'; hz: number; duty: number } | { mode: 'bus' };

/** `fw_<pin>` parameters of the live model (crates/bs-engine models_b.rs `firmware_mode`). Bus signals are far faster than
 *  the live view, so their pins rest low there. */
export function liveMode(name: string, m: PinMode): [string, number][] {
  const k = `fw_${name}`;
  switch (m.mode) {
    case 'in': return [[k, m.pull > 0 ? 1 : m.pull < 0 ? 2 : 0]];
    case 'out': return [[k, m.high ? 4 : 3]];
    case 'open_drain': return [[k, m.high ? 6 : 5]];
    case 'pwm': return [[`${k}_hz`, m.hz], [`${k}_duty`, m.duty], [k, 7]];
    case 'bus': return [[k, 3]];
  }
}

/** Peak output volts of the amplifier for a full-scale sample: dBV = dBFS + 2.1 + gain (MAX98357A datasheet). */
export const fullScaleVolts = (gainDb: number) => Math.SQRT2 * 10 ** ((2.1 + gainDb) / 20);

/** What keeps the sound from working, in the order to fix it. */
export function problems(w: Wired, routes: Route[], v: { mic: number | null; amp: number | null; sd: number | null }): string[] {
  const out: string[] = [];
  const pad = (g: number | null) => (g === null ? 'no pad' : w.pads.find(p => p.gpio === g)?.name ?? `GPIO${g}`);
  const check = (id: string, wires: MicPart['wires'], tx: boolean, label: [string, string, string]) => {
    const keys = ['bclk', 'ws', 'data'] as const;
    const loose = keys.filter(k => wires[k] === null).map(k => `${id} ${label[keys.indexOf(k)]}`);
    if (loose.length) { out.push(`${loose.join(', ')}: not wired to the microcontroller.`); return; }
    const mine = routes.filter(r => r.tx === tx);
    if (!mine.length || mine.some(r => keys.every(k => r[k] === wires[k]))) return;
    for (const k of keys) if (mine[0][k] !== wires[k]) out.push(`${id} ${label[keys.indexOf(k)]} is wired to ${pad(wires[k])}, but the firmware uses ${pad(mine[0][k])}.`);
  };
  if (w.mic) {
    check(w.mic.id, w.mic.wires, false, ['clock', 'word select', 'data']);
    if (v.mic !== null && v.mic < 1.6) out.push(`${w.mic.id} has no supply (${v.mic.toFixed(1)} V).`);
  }
  if (w.amp) {
    check(w.amp.id, w.amp.wires, true, ['clock', 'word select', 'data']);
    if (v.amp !== null && v.amp < 2.5) out.push(`${w.amp.id} has no supply (${v.amp.toFixed(1)} V).`);
    if (w.amp.sdOpen) out.push(`${w.amp.id} SD is open, so the amplifier stays off.`);
    else if (w.amp.enable === null && v.sd !== null && v.sd < 0.16) out.push(`${w.amp.id} SD is low, so the amplifier is off.`);
    if (!w.amp.speaker) out.push(`No speaker between the outputs of ${w.amp.id}.`);
  }
  return out;
}

/** Keeps the path short and portable when the firmware lies in or under the circuit's own folder. */
export function storedPath(file: string, circuit: string | null): string {
  const dir = circuit?.replace(/[^\\/]*$/, '') ?? '';
  return dir && file.startsWith(dir) ? file.slice(dir.length) : file;
}
export function fullPath(stored: string, circuit: string | null): string {
  return /^([\\/]|[A-Za-z]:)/.test(stored) ? stored : (circuit?.replace(/[^\\/]*$/, '') ?? '') + stored;
}
