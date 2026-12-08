// What the Chat tab tells Claude about the circuit: the selected parts with every pin, net, value and live reading, then
// the rest of the sheet as a part list and a net list. Pure: the state comes in as arguments (tests/chat.test.mjs).
import type { BscDoc, BscPart, Diag } from '@/engine/types';
import { pkey, sheetPinAt } from '@/engine/types';
import type { Topology } from '@/engine/topology';
import { engv } from '@/engine/format';
import { pinNames } from '@/editor/symbols/pins';
import { netName } from '@/editor/netname';
import { valueText } from '@/editor/geometry';
import { selectionPoints } from '@/editor/docops';

export interface ChatCircuit {
  doc: BscDoc;
  topo: Topology;
  selection: string[];
  /** pin voltages and the currents into the pins, null when there is no live result */
  reading: (id: string) => { pinV: number[]; pinI: number[] } | null;
  /** the modules the user has opened to get to this sheet */
  sheets?: string[];
  diags?: Diag[];
}

/** Parts and net members listed before the rest is only counted. */
const MAX_PARTS = 400, MAX_MEMBERS = 60;

/** Pin names as the schematic draws them. A custom symbol's `symPins` hold pad numbers: the name is in the symbol. */
export function partPins(p: BscPart, doc: BscDoc): string[] {
  const own = Array.isArray(p.symPins) ? p.symPins as (string | string[])[] : [];
  const drawn = (doc.symbols as Record<string, { pins?: { number: string; name: string }[] }> | undefined)?.[String(p.symbol)]?.pins ?? [];
  const device = pinNames(p.type, p.variant, p.p);
  return p.pins.map((_, i) => {
    const pad = [own[i]].flat()[0];
    return String(drawn.find(q => q.number === pad)?.name || device[i] || pad || i + 1);
  });
}

/** What the question is about, as shown in the tab: the selected parts and modules, and the nets of selected wires and flags. */
export function subjects(doc: BscDoc, topo: Topology, selection: string[]): { parts: string[]; nets: string[]; modules: string[] } {
  const ids = new Set(doc.parts.map(p => p.id)), nets = new Set<string>(), parts: string[] = [], modules: string[] = [];
  for (const id of selection) {
    if (ids.has(id)) { parts.push(id); continue; }
    if (id.startsWith('sh:')) { const sh = doc.sheets?.find(s => `sh:${s.id}` === id); if (sh) modules.push(sh.name || sh.id); continue; }
    const at = selectionPoints(doc, [id])[0], n = at && topo.netOf.get(pkey(at[0], at[1]));
    if (n !== undefined) nets.add(netName(topo, n));
  }
  return { parts, nets: [...nets], modules };
}

export function circuitText({ doc, topo, selection, reading, sheets = [], diags = [] }: ChatCircuit): string {
  const about = subjects(doc, topo, selection), picked = new Set(about.parts);
  const real = doc.parts.map((p, i) => ({ p, i })).filter(x => x.p.type !== 'gnd');
  const nets = (i: number) => topo.pinNets[i] ?? [];
  const kind = (p: BscPart) => [p.type + (p.variant ? `/${p.variant}` : ''), valueText(p)].filter(Boolean).join(' ');

  // every connection point by net
  const members = new Map<number, string[]>();
  const join = (n: number | undefined, s: string) => { if (n !== undefined) { const l = members.get(n); if (l) l.push(s); else members.set(n, [s]); } };
  for (const { p, i } of real) { const names = partPins(p, doc); nets(i).forEach((n, k) => join(n, `${p.id}.${names[k]}`)); }
  for (const sh of doc.sheets ?? []) for (const pin of sh.pins ?? []) { const at = sheetPinAt(sh, pin); join(topo.netOf.get(pkey(at[0], at[1])), `module ${sh.name || sh.id}.${pin.name}`); }

  // a big sheet: the selected parts and what they touch first
  const near = new Set(real.filter(x => picked.has(x.p.id)).flatMap(x => nets(x.i)).filter(n => n !== 0 || !topo.hasGround));
  const rank = (x: { p: BscPart; i: number }) => (picked.has(x.p.id) ? 0 : nets(x.i).some(n => near.has(n)) ? 1 : 2);
  const listed = real.length <= MAX_PARTS ? real : [...real].sort((a, b) => rank(a) - rank(b)).slice(0, Math.max(MAX_PARTS, picked.size));

  const out: string[] = [`Circuit: ${doc.name || 'untitled'}`];
  if (doc.description) out.push(`Description: ${doc.description}`);
  if (sheets.length) out.push(`This is the inside of module ${sheets.join(' / ')}.`);
  const names = [...about.parts, ...about.modules.map(m => `module ${m}`), ...about.nets.map(n => `net ${n}`)];
  out.push(`Selected by the user: ${names.length ? names.join(', ') : 'nothing, the question is about the whole circuit'}`);

  const open = new Set(topo.openPins.map(o => `${o.part}:${o.pin}`));
  const chosen = listed.filter(x => picked.has(x.p.id));
  if (chosen.length) out.push('', 'SELECTED PARTS (pin: net, live voltage to ground, current into the pin)');
  for (const { p, i } of chosen) {
    out.push(`${p.id}: ${kind(p)}${p.p && Object.keys(p.p).length ? ` ${JSON.stringify(p.p)}` : ''}`);
    const r = reading(p.id), pins = partPins(p, doc);
    nets(i).forEach((n, k) => {
      const live = r && isFinite(r.pinV[k]) ? `, ${engv(r.pinV[k], 'V')}, ${engv(r.pinI[k] ?? 0, 'A')}` : '';
      out.push(`  ${pins[k]}: ${open.has(`${p.id}:${k}`) ? 'not connected' : netName(topo, n) + live}`);
    });
  }

  const rest = listed.filter(x => !picked.has(x.p.id));
  if (rest.length) out.push('', chosen.length ? 'OTHER PARTS' : 'PARTS', ...rest.map(({ p }) => `${p.id}: ${kind(p)}`));
  if (listed.length < real.length) out.push(`(${real.length - listed.length} more parts are not listed)`);

  const shown = new Set(listed.flatMap(x => nets(x.i)));
  out.push('', 'NETS (everything joined to each)');
  for (const [n, m] of members) {
    if (!shown.has(n) || (m.length < 2 && !topo.netNames.has(n))) continue;
    out.push(`${netName(topo, n)}: ${m.slice(0, MAX_MEMBERS).join(', ')}${m.length > MAX_MEMBERS ? ` and ${m.length - MAX_MEMBERS} more` : ''}`);
  }
  if (diags.length) out.push('', 'DIAGNOSTICS OF THE APP', ...diags.slice(0, 20).map(d => `${d.severity} ${d.code}: ${d.message}`));
  return out.join('\n');
}

export interface ChatMessage { role: 'user' | 'claude'; text: string; about?: string[]; error?: string; stopped?: boolean; undone?: boolean;
  /** answers the user can click */
  choices?: string[];
  /** what Jarvis did and said on the way, in order */
  steps?: string[];
  /** the answer that changed firmware files, by its id in src-tauri/src/sketch.rs */
  files?: string;
  /** the undo steps it made: `n` of them, the last at `depth` of the circuit in tab `tab` */
  made?: { tab: number; depth: number; n: number } }

/** The whole prompt: the circuit as it is now, the conversation so far (its last 30 messages), the question. */
export function promptText(circuit: string, before: ChatMessage[], question: string): string {
  const said = before.filter(m => m.text).slice(-30).map(m => (m.role === 'user' ? `User${m.about?.length ? ` (with ${m.about.join(', ')} selected)` : ''}: ` : 'You: ') + m.text + (m.undone ? '\n(The user undid these changes.)' : ''));
  return [`<circuit>\n${circuit}\n</circuit>`, said.length ? `<conversation>\n${said.join('\n\n')}\n</conversation>` : '', question].filter(Boolean).join('\n\n');
}

/** An answer of Jarvis ends with what he says aloud, in <say>: that is heard, the rest is read. While it is being written the tag may be half there. */
export function splitSay(text: string): { text: string; say: string; choices: string[] } {
  // answers the user can click, one to a line
  const c = /<choices>([\s\S]*?)<\/choices>/.exec(text);
  const choices = (c?.[1] ?? '').split('\n').map(l => l.replace(/^\s*[-*]\s+/, '').trim()).filter(Boolean).slice(0, 4);
  text = text.replace(/<choices>[\s\S]*?(?:<\/choices>|$)/g, '').replace(/<c(?:h(?:o(?:i(?:c(?:e(?:s)?)?)?)?)?)?$/, '');
  const m = /<say>([\s\S]*?)(?:<\/say>|$)/.exec(text);
  return { text: text.replace(/<say>[\s\S]*?(?:<\/say>|$)/g, '').replace(/<(?:s(?:a(?:y)?)?)?$/, '').trimEnd(), say: m ? m[1].trim() : '', choices };
}

const STEPS: [string, RegExp][] = [
  ['Improving the app', /^improve_/], ['Making a new part', /^create_/],
  ['Looking it up on the web', /^Web(Search|Fetch)$/], ['Starting the project', /^new_project$/], ['Looking for the project', /^list_projects$/], ['Saving', /^save_circuit$/],
  ['Reading the firmware', /^firmware_(project|read)$/], ['Changing the firmware', /^firmware_write$/], ['Building the firmware', /^firmware_build$/], ['Running the firmware', /^firmware_run$/],
  ['Reading the circuit', /^(get_circuit|get_diags|screenshot|check_drawing)$/], ['Looking up parts', /^(list_parts|parts_|model_info|symbols_list|list_examples)/],
  ['Editing the circuit', /^(apply|add_|place_part|move|open_circuit|open_example)/], ['Changing parts', /^(set_param|delete)$/], ['Simulating', /^(simulate|run_analysis|tolerance|temp_sweep|run_live)$/],
  ['Measuring', /^(measure|get_)/], ['Arranging the view', /./],
];
/** The steps with one more tool call, named for a person. The same step in a row is one. */
export function addStep(steps: string[], tool: string, said = ''): string[] {
  if (said.trim()) steps = [...steps, said.trim()];
  const s = STEPS.find(([, re]) => re.test(tool))![0];
  return steps[steps.length - 1] === s ? steps : [...steps, s];
}
