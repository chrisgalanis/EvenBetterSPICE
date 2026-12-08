// The windows of the Jarvis layout: which are open, where they are and which one is in front. A window opens when the user or
// Jarvis asks for it. The Analysis window is open exactly while the view mode is "split", as everything that shows a result sets that.
import { signal, computed, effect } from '@preact/signals';
import { jarvis, paneHook, scopeTab, viewMode } from '@/state/ui';
import { dockExtra } from '@/panels/dock-state';
import { focusBar } from './bar';

export const WINDOWS = {
  scope: { title: 'Oscilloscope', w: 620, h: 300 }, bode: { title: 'Bode plot', w: 560, h: 340 }, fft: { title: 'Spectrum', w: 560, h: 320 },
  logic: { title: 'Logic analyzer', w: 640, h: 300 }, analysis: { title: 'Analysis', w: 820, h: 480 }, firmware: { title: 'Firmware', w: 760, h: 300 },
  inspector: { title: 'Inspector', w: 340, h: 440 }, measurements: { title: 'Measurements', w: 380, h: 320 }, library: { title: 'Parts library', w: 340, h: 520 },
  diagnostics: { title: 'Diagnostics', w: 480, h: 260 }, console: { title: 'Console', w: 520, h: 260 }, activity: { title: 'Activity', w: 440, h: 300 },
  modules: { title: 'Modules', w: 620, h: 300 }, guide: { title: 'User guide', w: 520, h: 560 }, workshop: { title: 'Workshop', w: 560, h: 380 },
} as const;
export type WindowId = keyof typeof WINDOWS;
export const isWindow = (s: string): s is WindowId => Object.hasOwn(WINDOWS, s);

export interface Place { x: number; y: number; w: number; h: number }
/** The open windows from back to front. Places are px inside the stage. */
export const open = signal<{ id: WindowId; at: Place }[]>([]);
/** The room the windows have, measured by the stage. */
export const stage = signal({ w: 1000, h: 600 });
/** The parts as places on the stage. Jarvis.tsx sets it, so that this file needs no circuit. */
export const drawn: { parts: () => Place[] } = { parts: () => [] };
/** Where the user put a window: it opens there again. */
const last = new Map<WindowId, Place>();
const GAP = 12, MIN_W = 260, MIN_H = 140;

/** A place inside the stage: never bigger than it, and with the title bar in reach. */
export function inside(p: Place, s: { w: number; h: number }): Place {
  const w = Math.max(Math.min(MIN_W, s.w), Math.min(p.w, s.w - 2 * GAP)), h = Math.max(Math.min(MIN_H, s.h), Math.min(p.h, s.h - 2 * GAP));
  return { w, h, x: Math.max(0, Math.min(p.x, s.w - w)), y: Math.max(0, Math.min(p.y, s.h - h)) };
}
const meet = (a: Place, b: Place) => Math.max(0, Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x)) * Math.max(0, Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y));

/** Where a new window goes: the spot where it covers the least of the other windows, then of the parts on the schematic, the right side first. */
export function freePlace(size: { w: number; h: number }, others: Place[], s: { w: number; h: number }, parts: Place[] = []): Place {
  const { w, h } = inside({ x: 0, y: 0, ...size }, s);
  const xs = [s.w - w - GAP, GAP, Math.round((s.w - w) / 2)], ys = [GAP, s.h - h - GAP, Math.round((s.h - h) / 2)];
  const spots = xs.flatMap(x => ys.map(y => ({ x: Math.max(0, x), y: Math.max(0, y), w, h })));
  const cost = (p: Place) => 10 * others.reduce((a, o) => a + meet(p, o), 0) + parts.reduce((a, o) => a + meet(p, o), 0);
  return spots.reduce((best, p) => (cost(p) < cost(best) ? p : best));
}

export function front(id: WindowId) {
  const l = open.peek(), i = l.findIndex(w => w.id === id);
  if (i >= 0 && i < l.length - 1) open.value = [...l.slice(0, i), ...l.slice(i + 1), l[i]];
}
export function openWindow(id: WindowId) {
  if (id === 'analysis') viewMode.value = 'split';
  if (open.peek().some(w => w.id === id)) { front(id); return; }
  const at = last.has(id) ? inside(last.get(id)!, stage.peek()) : freePlace(WINDOWS[id], open.peek().map(w => w.at), stage.peek(), drawn.parts());
  open.value = [...open.peek(), { id, at }];
}
export function closeWindow(id: WindowId) {
  const w = open.peek().find(x => x.id === id);
  if (!w) return;
  open.value = open.peek().filter(x => x !== w);
  if (id === 'analysis' && viewMode.peek() !== 'schematic') viewMode.value = 'schematic';
  if (id === 'guide' && dockExtra.peek() === 'guide') dockExtra.value = 'none';
}
export const closeAll = () => { for (const w of open.peek()) closeWindow(w.id); };
export function place(id: WindowId, at: Place) {
  const p = inside(at, stage.peek());
  last.set(id, p);
  open.value = open.peek().map(w => (w.id === id ? { id, at: p } : w));
}
export const isOpen = (id: WindowId) => computed(() => open.value.some(w => w.id === id));

/** Commands, the editor and agents still ask for panes, dock tabs and view modes: in this layout those are windows. */
export function installWindows() {
  const tab = (): WindowId | 'chat' => { const d = dockExtra.peek(); return d === 'none' ? scopeTab.peek() : d; };
  const show = (t: WindowId | 'chat') => { if (t === 'chat') focusBar(); else openWindow(t); };
  paneHook.show = p => {
    if (p === 'lib') openWindow('library');
    else if (p === 'side') openWindow('inspector');
    else queueMicrotask(() => show(tab())); // the caller sets the tab before or after it asks for the dock
  };
  paneHook.toggle = p => {
    const t = p === 'lib' ? 'library' : p === 'side' ? 'inspector' : tab();
    if (t !== 'chat' && open.peek().some(w => w.id === t)) closeWindow(t); else show(t);
  };
  effect(() => {
    const m = viewMode.value;
    if (!jarvis.value) return;
    if (m === 'analysis') viewMode.value = 'split';
    else if (m === 'split') openWindow('analysis');
    else closeWindow('analysis');
  });
  // the guide's own code picks the dock tab without asking for the dock
  effect(() => { if (jarvis.value && dockExtra.value === 'guide') openWindow('guide'); });
  effect(() => { const s = stage.value; const l = open.peek(); if (l.some(w => { const p = inside(w.at, s); return p.x !== w.at.x || p.y !== w.at.y || p.w !== w.at.w || p.h !== w.at.h; })) open.value = l.map(w => ({ id: w.id, at: inside(w.at, s) })); });
}
