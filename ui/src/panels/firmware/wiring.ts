// What the sheet connects to a microcontroller that runs firmware: its pads, an I2S microphone, an I2S amplifier with its
// speaker, displays. Pure: the state comes in as arguments (tests/firmware.test.mjs).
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

export type Model = 'esp32s3' | 'atmega328p' | 'attiny85' | 'stm32f103';
/** The emulated chip for this part, by its model or its variant. */
export function chipModel(p: BscPart): Model | null {
  if (p.type !== 'mcu') return null;
  const s = `${p.p?.model ?? ''} ${p.variant ?? ''}`;
  return /ESP32-?S3/i.test(s) ? 'esp32s3' : /ATmega328/i.test(s) ? 'atmega328p' : /ATtiny85/i.test(s) ? 'attiny85' : /STM32F103/i.test(s) ? 'stm32f103' : null;
}
export const canRun = (p: BscPart) => chipModel(p) !== null;

/** Clocks to choose from in MHz: the fuses of an AVR are not in the firmware file. The first is what an Arduino build expects. */
export const CLOCKS: Partial<Record<Model, number[]>> = { atmega328p: [16, 8, 20, 12, 1], attiny85: [8, 1, 16, 16.5, 20] };
export function clockHz(p: BscPart): number | null {
  const m = chipModel(p), list = m && CLOCKS[m], f = Number(p.p?.fclk);
  return list ? (f >= 1e3 && f <= 40e6 ? f : list[0] * 1e6) : null;
}

/** Pin number in `bs-firmware` (src/avr.rs, src/stm32.rs) of a pad of the AVRs and the STM32: 16 or 8 to a port. */
function portPin(model: Model, name: string): number {
  const port = /^P([A-D])(\d+)$/i.exec(name), k = port ? port[1].toUpperCase().charCodeAt(0) - 65 : 0, n = Number(port?.[2]);
  if (model === 'stm32f103') return port ? (n < 16 ? 16 * k + n : NaN) : /^NRST$/i.test(name) ? 50 : NaN;
  if (port) return k > 0 && n < 8 ? 8 * (k - 1) + n : NaN;
  return { ADC6: 24, ADC7: 25, AREF: 26 }[name.toUpperCase()] ?? NaN;
}
/** A supply or ground pin as the live model takes it: the first of several, `VCC_4` counts as `VCC`. */
const railPin = (own: string[], re: RegExp) => own.findIndex(n => re.test(n.replace(/_\d+$/, '')));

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
type Wires = Record<string, number | null>;
export interface ScreenPart {
  id: string;
  kind: 'oled_i2c' | 'oled_spi' | 'tft' | 'lcd';
  pins: { vdd: number; gnd: number; led: number };
  /** pin name to GPIO, null when no pad is on it */
  wires: Wires;
  /** pins that touch nothing */
  open: string[];
  /** pins that must be low or on a pad and are neither */
  notLow: string[];
  addr: number;
  /** the module has a touch controller */
  touch: boolean;
}
export interface Wired { pads: Pad[]; vdd: number; gnd: number; mic: MicPart | null; amp: AmpPart | null; screens: ScreenPart[] }

const SPI_PINS = ['CS', 'RESET', 'DC', 'SDI', 'SCK'], TOUCH_PINS = ['T_CLK', 'T_CS', 'T_DIN', 'T_DO', 'T_IRQ'];
/** Which display a part is, by its variant or its pins. */
export function screenKind(p: BscPart): ScreenPart['kind'] | null {
  if (p.type === 'display') return ({ oled_i2c: 'oled_i2c', oled_spi: 'oled_spi', tft_spi: 'tft', hd44780: 'lcd' } as const)[p.variant ?? 'hd44780'] ?? null;
  if (p.type !== 'chip') return null;
  const n = names(p);
  return /ILI9341|MSP2807/i.test(String(p.p?.model ?? '')) && SPI_PINS.every(x => n.includes(x)) ? 'tft' : null;
}

export function wiring(doc: BscDoc, topo: Topology, id: string): Wired | null {
  const u = doc.parts.findIndex(p => p.id === id);
  if (u < 0 || !canRun(doc.parts[u])) return null;
  const own = names(doc.parts[u]), nets = topo.pinNets[u] ?? [];
  const model = chipModel(doc.parts[u])!, xiao = /XIAO/i.test(String(doc.parts[u].p?.model ?? ''));
  const pads: Pad[] = [];
  own.forEach((name, pin) => {
    const gpio = model !== 'esp32s3' ? portPin(model, name) : (xiao ? XIAO_S3[name] : undefined) ?? Number(/^(?:GP)?IO(\d+)$/i.exec(name)?.[1] ?? NaN);
    if (gpio >= 0 && gpio < (model === 'esp32s3' ? 49 : 51)) pads.push({ pin, name, gpio });
  });
  const open = new Set(topo.openPins.map(o => `${o.part}:${o.pin}`));
  const padOn = (net: number | undefined) => (net === undefined ? null : pads.find(p => nets[p.pin] === net && !open.has(`${id}:${p.pin}`))?.gpio ?? null);

  const out: Wired = { pads, vdd: railPin(own, /^(3V3|VDD|VCC)$/i), gnd: railPin(own, /^(GND|VSSA?)$/i), mic: null, amp: null, screens: [] };
  doc.parts.forEach((p, i) => {
    const kind = screenKind(p);
    if (kind) {
      const n = names(p), net = topo.pinNets[i] ?? [], at = (x: string) => n.indexOf(x);
      const loose = n.filter((_, k) => open.has(`${p.id}:${k}`));
      const wires = Object.fromEntries(n.map((x, k) => [x, loose.includes(x) ? null : padOn(net[k])]));
      if (!Object.values(wires).some(g => g !== null)) return;
      const ground = net[Math.max(at('GND'), at('VSS'))];
      const notLow = ['CS', 'T_CS', 'RW'].filter(x => at(x) >= 0 && wires[x] === null && net[at(x)] !== ground);
      out.screens.push({
        id: p.id, kind, pins: { vdd: Math.max(at('VCC'), at('VDD')), gnd: Math.max(at('GND'), at('VSS')), led: at('LED') }, wires, open: loose, notLow,
        addr: Number(p.p?.addr ?? 0x3c) || 0x3c, touch: TOUCH_PINS.every(x => n.includes(x)),
      });
      return;
    }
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

/** The pins a display cannot work without. */
const needs = (s: ScreenPart): string[] => ({ oled_i2c: ['SDA', 'SCL'], oled_spi: ['D0', 'D1', 'DC'], tft: ['SCK', 'SDI', 'DC'], lcd: ['RS', 'E', 'D4', 'D5', 'D6', 'D7'] })[s.kind];
const TOUCH_NEEDS = ['T_CLK', 'T_DIN', 'T_DO'];

function screenWires(s: ScreenPart) {
  const { id, kind, wires: g, addr } = s;
  if (kind === 'oled_i2c') return { id, kind, sda: g.SDA, scl: g.SCL, addr };
  if (kind === 'oled_spi') return { id, kind, clk: g.D0, mosi: g.D1, dc: g.DC, cs: g.CS, reset: g.RES };
  if (kind === 'lcd') return { id, kind, rs: g.RS, e: g.E, rw: g.RW, d: [0, 1, 2, 3, 4, 5, 6, 7].map(k => g[`D${k}`]) };
  const finger = touchable(s) ? { clk: g.T_CLK, mosi: g.T_DIN, miso: g.T_DO, cs: g.T_CS, irq: g.T_IRQ } : null;
  return { id, kind, spi: { clk: g.SCK, mosi: g.SDI, dc: g.DC, cs: g.CS, reset: g.RESET }, touch: finger };
}
/** The finger reaches the firmware. */
export const touchable = (s: ScreenPart) => s.touch && !s.notLow.includes('T_CS') && TOUCH_NEEDS.every(k => s.wires[k] !== null);

export interface ScreenLive { vdd: number | null; led: number | null; contrast: number | null }
/** Brightness of the picture, 0 to 1: the supply, and the backlight of a TFT. `modes`: what the firmware does with its pins. */
export function brightness(s: ScreenPart, v: ScreenLive, modes: Record<string, PinMode>): number {
  if (v.vdd !== null && v.vdd < 2.5) return 0;
  if (s.kind === 'lcd') return v.contrast !== null && v.contrast < 0.2 ? 0 : 1;
  if (s.kind !== 'tft') return 1;
  const g = s.wires.LED, m = g === null || g === undefined ? undefined : modes[g];
  if (m?.mode === 'pwm') return m.duty;
  if (m?.mode === 'out') return m.high ? 1 : 0;
  return v.led === null || v.led > 2.5 ? 1 : 0;
}

/** What keeps a display dark or a finger from working. `i2c`: (SDA, SCL) pairs in use, `lost`: SPI traffic no display heard. */
export function screenProblems(w: Wired, s: ScreenPart, v: ScreenLive, i2c: [number, number][], lost: { clk: number | null; mosi: number | null } | null): string[] {
  const out: string[] = [], pad = padName(w);
  const loose = needs(s).filter(k => s.wires[k] === null);
  if (loose.length) return [`${s.id} ${loose.join(', ')}: not wired to the microcontroller.`];
  for (const k of s.notLow) if (k !== 'T_CS') out.push(`${s.id} ${k} is not low. Connect it to GND or to a pad.`);
  if (v.vdd !== null && v.vdd < 2.5) out.push(`${s.id} has no supply (${v.vdd.toFixed(1)} V).`);
  const differ = (pin: string, used: number | null) => { if (used !== null && used !== s.wires[pin]) out.push(`${s.id} ${pin} is wired to ${pad(s.wires[pin])}, but the firmware uses ${pad(used)}.`); };
  if (s.kind === 'oled_i2c' && i2c.length && !i2c.some(([d, c]) => d === s.wires.SDA && c === s.wires.SCL)) { differ('SDA', i2c[0][0]); differ('SCL', i2c[0][1]); }
  if ((s.kind === 'tft' || s.kind === 'oled_spi') && lost) {
    const [clk, data] = s.kind === 'tft' ? ['SCK', 'SDI'] : ['D0', 'D1'];
    differ(clk, lost.clk); differ(data, lost.mosi);
    if (lost.clk === s.wires[clk] && lost.mosi === s.wires[data] && s.wires.CS !== null) out.push(`${s.id} is not selected: the firmware does not use ${pad(s.wires.CS)} as its CS pin.`);
  }
  if (s.kind === 'tft' && s.open.includes('LED')) out.push(`${s.id} LED is open, so the backlight is off.`);
  if (s.kind === 'lcd' && v.contrast !== null && v.contrast < 0.2) out.push(`${s.id} V0 is too high for any contrast. Connect it to GND or a potentiometer.`);
  if (s.touch && !touchable(s)) out.push(`${s.id} touch does not work: ${[...TOUCH_NEEDS, 'T_CS'].filter(k => s.wires[k] === null && (k !== 'T_CS' || s.notLow.includes(k))).join(', ')} not wired to the microcontroller.`);
  return out;
}

const padName = (w: Wired) => (g: number | null) => (g === null ? 'no pad' : w.pads.find(p => p.gpio === g)?.name ?? `GPIO${g}`);

/** The wiring as `firmware_start` and `firmware_sync` take it: a part counts when all three I2S wires reach the chip. */
export function forChip(w: Wired) {
  const all = (x: { bclk: number | null; ws: number | null; data: number | null } | undefined) => (x && x.bclk !== null && x.ws !== null && x.data !== null ? x : null);
  const mic = all(w.mic?.wires), amp = all(w.amp?.wires);
  const screens = w.screens.filter(s => !needs(s).some(k => s.wires[k] === null) && !s.notLow.some(k => k !== 'T_CS')).map(screenWires);
  return { pins: w.pads.map(p => p.gpio), screens, mic: mic && { ...mic, right: w.mic!.right }, amp: amp && { ...amp, enable: w.amp!.enable } };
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
  const pad = padName(w);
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
