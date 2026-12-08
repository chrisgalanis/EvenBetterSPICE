// The conversation of the Chat tab and of the Jarvis layout: kept while the app runs, never saved. In the Jarvis layout Claude
// may change the circuit (`design`), and short commands such as "open the oscilloscope" are done here without it.
import { signal } from '@preact/signals';
import * as C from '@/state/circuit';
import * as S from '@/state/sim';
import { isDesktop, tauriInvoke } from '@/agent/desktop';
import { jarvis, followAI } from '@/state/ui';
import { runCommand } from '@/shell/commands';
import { said } from '@/shell/jarvis/say';
import { hush, speak, wake } from '@/shell/jarvis/speak';
import { WINDOWS, openWindow, closeWindow, closeAll } from '@/shell/jarvis/windows';
import { addStep, splitSay, circuitText, promptText, subjects, type ChatMessage } from './context';

export const messages = signal<ChatMessage[]>([]);
export const draft = signal('');
/** The question being answered, '' when none. */
export const asking = signal('');
/** Claude Code is on this computer (null: not looked yet). */
export const ready = signal<boolean | null>(null);

export async function checkReady() { ready.value = await tauriInvoke<boolean>('chat_ready').catch(() => false); }

const setLast = (m: Partial<ChatMessage>) => { const l = messages.peek(); messages.value = [...l.slice(0, -1), { ...l[l.length - 1], ...m }]; };

const lastOf = () => messages.peek()[messages.peek().length - 1];

let listening: Promise<unknown> | null = null;
function listen() {
  return listening ??= import('@tauri-apps/api/event').then(({ listen }) => Promise.all([
    listen<{ id: string; text: string }>('chat://text', e => { if (e.payload.id === asking.peek()) setLast({ text: lastOf().text + e.payload.text }); }),
    // what Jarvis says between two tools joins the steps: the answer at the end stands on its own
    listen<{ id: string; tool: string }>('chat://tool', e => { if (e.payload.id === asking.peek()) setLast({ text: '', steps: addStep(lastOf().steps ?? [], e.payload.tool, splitSay(lastOf().text).text) }); }),
  ])).catch(e => { listening = null; throw e; });
}

/** What the user typed or said in the Jarvis layout: a short command is done at once, the rest goes to Claude. */
export async function send(text: string) {
  const t = text.trim(), s = t && said(t);
  if (!t) return;
  hush(); wake();
  if (!s) return ask(t);
  if (asking.peek()) return; // Claude is at work on the same circuit: Stop comes first
  const names = (l: (keyof typeof WINDOWS)[]) => l.map(w => WINDOWS[w].title).join(', ');
  let reply: string;
  if (s.do === 'closeAll') { closeAll(); reply = 'All windows closed.'; }
  else if (s.do === 'open') { s.windows.forEach(openWindow); reply = `${names(s.windows)} open.`; }
  else if (s.do === 'close') { s.windows.forEach(closeWindow); reply = `${names(s.windows)} closed.`; }
  else {
    reply = s.reply;
    if (s.command === 'run') S.play(); else if (s.command === 'pause') S.pause();
    else if (s.command === 'edit.undo' && !C.canUndo.peek()) reply = 'There is nothing to undo.';
    else if (s.command === 'edit.redo' && !C.canRedo.peek()) reply = 'There is nothing to redo.';
    else runCommand(s.command);
  }
  draft.value = '';
  messages.value = [...messages.peek(), { role: 'user', text: t }, { role: 'claude', text: reply }];
  void speak(reply);
}

/** Whether the changes of an answer are still the last ones, so that they can be taken back together. */
export const canTakeBack = (m: ChatMessage) => (!!m.made || (!!m.files && asking.value !== m.files)) && (!m.made || (C.activeDoc.value === m.made.tab && (C.doc.value, C.undoDepth() === m.made.depth)));
export async function takeBack(m: ChatMessage) {
  if (!canTakeBack(m)) return;
  const now = (more: Partial<ChatMessage>) => { messages.value = messages.peek().map(x => (x === m ? { ...m, ...more } : x)); };
  // the files first: they stay as they are when one was changed by hand, and then the circuit does too
  if (m.files) {
    try { await tauriInvoke('sketch_undo', { answer: m.files }); } catch (e) { now({ error: String((e as any)?.message ?? e) }); return; }
    (await import('@/panels/firmware/state')).stop(); // the chip would go on with the firmware that was taken back
  }
  for (let i = 0; i < (m.made?.n ?? 0); i++) C.undo();
  now({ made: undefined, files: undefined, error: undefined, undone: true });
}
/** The answer `id` has changed firmware files. */
export function changedFiles(id: string) { if (asking.peek() === id && lastOf().files !== id) setLast({ files: id }); }

let began: { tab: number; depth: number; parts: number } | null = null;
/** An answer ended or was stopped: its changes can be taken back, and a circuit that grew is shown whole. */
function ended() {
  const b = began;
  began = null;
  if (!b) return;
  const same = C.activeDoc.peek() === b.tab, n = C.undoDepth() - b.depth;
  // in a new project there is no earlier state to go back to: the files alone must not go
  if (!same && lastOf().steps?.includes('Starting the project')) setLast({ files: undefined });
  if (same && n > 0) setLast({ made: { tab: b.tab, depth: C.undoDepth(), n } });
  // after the layout has settled: the bar gets its buttons back, which changes the room for the canvas
  if (!same || C.doc.peek().parts.length > b.parts) setTimeout(() => runCommand('view.fit'), 120);
}

export async function ask(question: string) {
  const q = question.trim();
  if (!q || asking.peek() || !isDesktop()) return;
  const id = crypto.randomUUID();
  asking.value = id;
  const doc = C.doc.peek(), topo = C.topology.peek(), selection = C.selection.peek();
  const f = S.readoutFrame.peek();
  const circuit = circuitText({ doc, topo, selection, reading: p => S.partReading(p, f), sheets: C.sheetPath.peek().map(s => s.name || s.id), diags: S.diags.peek() });
  const prompt = promptText(circuit, messages.peek(), q);
  const about = subjects(doc, topo, selection);
  messages.value = [...messages.peek(), { role: 'user', text: q, about: [...about.parts, ...about.modules, ...about.nets] }, { role: 'claude', text: '' }];
  draft.value = '';
  const design = jarvis.peek();
  if (design) followAI.value = true;
  began = design ? { tab: C.activeDoc.peek(), depth: C.undoDepth(), parts: doc.parts.length } : null;
  try {
    await listen();
    const text = await tauriInvoke<string>('chat_ask', { id, prompt, design });
    if (asking.peek() === id) {
      const a = design ? splitSay(text) : { text, say: '', choices: [] };
      setLast({ text: a.text || a.say, choices: a.choices });
      if (design) void speak(a.say || a.text);
    }
  } catch (e) {
    if (asking.peek() === id) setLast({ error: String((e as any)?.message ?? e) });
  } finally {
    if (asking.peek() === id) {
      asking.value = '';
      ended();
    }
  }
}

export function stop() {
  hush();
  const id = asking.peek();
  if (!id) return;
  asking.value = '';
  setLast({ stopped: true });
  ended();
  tauriInvoke('sketch_stop').catch(e => console.warn('sketch_stop', e));
  tauriInvoke('chat_stop', { id }).catch(e => console.warn('chat_stop', e));
}

export function clearChat() { stop(); messages.value = []; }
