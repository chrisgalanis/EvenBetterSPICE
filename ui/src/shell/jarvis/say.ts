// Short spoken commands that need no AI: "open the oscilloscope", "close everything", "pause", "save". They work at once and
// without sending anything. Only a sentence that is nothing but such a command counts, everything else goes to Jarvis.
import type { WindowId } from './windows';

export type Said = { do: 'open'; windows: WindowId[] } | { do: 'close'; windows: WindowId[] } | { do: 'closeAll' } | { do: 'run'; command: string; reply: string };

const NAMES: [RegExp, WindowId][] = [
  [/^(oscilloscope|scope|waveforms?)$/, 'scope'], [/^(bode( plot)?|frequency response)$/, 'bode'], [/^(fft|spectrum( analy[sz]er)?)$/, 'fft'],
  [/^logic( analy[sz]er)?$/, 'logic'], [/^(analysis|results)$/, 'analysis'], [/^(firmware|serial monitor)$/, 'firmware'],
  [/^(inspector|properties|parameters)$/, 'inspector'], [/^(measurements?|readings)$/, 'measurements'], [/^((parts?|component) library|library|parts)$/, 'library'],
  [/^(diagnostics|errors|warnings|faults)$/, 'diagnostics'], [/^console$/, 'console'], [/^(activity|activity log|history)$/, 'activity'],
  [/^modules?$/, 'modules'], [/^workshop$/, 'workshop'], [/^((user )?guide|manual|help)$/, 'guide'],
];
const RUN: [RegExp, string, string][] = [
  [/^(undo( that| it)?|take that back)$/, 'edit.undo', 'Undone.'], [/^redo( that| it)?$/, 'edit.redo', 'Done again.'],
  [/^save( it| this| the (circuit|file|project))?$/, 'file.save', 'Saving.'],
  [/^(zoom to fit|fit|fit the (circuit|schematic|view)|show (me )?the (whole )?(circuit|schematic))$/, 'view.fit', 'Here is the whole circuit.'],
  [/^(new (circuit|sheet|project)|start over on a new sheet)$/, 'file.new', 'A new sheet. What shall we build?'],
  [/^(run|start|resume|play)( it| the simulation| the circuit)?$/, 'run', 'Running.'], [/^(pause|stop|freeze)( it| the simulation| the circuit)?$/, 'pause', 'Paused.'],
];

export function said(text: string): Said | null {
  let t = text.trim().toLowerCase().replace(/[.!?]+$/, '').replace(/\s+/g, ' ');
  t = t.replace(/^(hey |ok |okay )?jarvis,? /, '').replace(/^(please|can you|could you|would you)( please)? /, '').replace(/,? (please|jarvis|for me|now)$/, '');
  for (const [re, command, reply] of RUN) if (re.test(t)) return { do: 'run', command, reply };
  if (/^(close|hide|clear) (everything|all( (the )?windows)?|the windows)$/.test(t)) return { do: 'closeAll' };
  const m = /^(open|show|display|bring up|pop up|pull up|close|hide)( me| up)? (.+)$/.exec(t);
  if (!m) return null;
  const windows: WindowId[] = [];
  for (const part of m[3].split(/,? and |, /)) {
    const name = part.replace(/^(the|a|an|my) /, '').replace(/ (window|panel|tab|view)$/, '');
    const hit = NAMES.find(([re]) => re.test(name));
    if (!hit) return null;
    windows.push(hit[1]);
  }
  return { do: /^(close|hide)$/.test(m[1]) ? 'close' : 'open', windows };
}
