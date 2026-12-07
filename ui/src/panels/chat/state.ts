// The Chat tab's conversation: kept while the app runs, shared with the pop-out dock, never saved.
import { signal } from '@preact/signals';
import * as C from '@/state/circuit';
import * as S from '@/state/sim';
import { isDesktop, tauriInvoke } from '@/agent/desktop';
import { circuitText, promptText, subjects, type ChatMessage } from './context';

export const messages = signal<ChatMessage[]>([]);
export const draft = signal('');
/** The question being answered, '' when none. */
export const asking = signal('');
/** Claude Code is on this computer (null: not looked yet). */
export const ready = signal<boolean | null>(null);

export async function checkReady() { ready.value = await tauriInvoke<boolean>('chat_ready').catch(() => false); }

const setLast = (m: Partial<ChatMessage>) => { const l = messages.peek(); messages.value = [...l.slice(0, -1), { ...l[l.length - 1], ...m }]; };

let listening: Promise<unknown> | null = null;
function listen() {
  return listening ??= import('@tauri-apps/api/event').then(({ listen }) => listen<{ id: string; text: string }>('chat://text', e => {
    if (e.payload.id === asking.peek()) setLast({ text: messages.peek()[messages.peek().length - 1].text + e.payload.text });
  })).catch(e => { listening = null; throw e; });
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
  try {
    await listen();
    const text = await tauriInvoke<string>('chat_ask', { id, prompt });
    if (asking.peek() === id) setLast({ text });
  } catch (e) {
    if (asking.peek() === id) setLast({ error: String((e as any)?.message ?? e) });
  } finally {
    if (asking.peek() === id) asking.value = '';
  }
}

export function stop() {
  const id = asking.peek();
  if (!id) return;
  asking.value = '';
  setLast({ stopped: true });
  tauriInvoke('chat_stop', { id }).catch(e => console.warn('chat_stop', e));
}

export function clearChat() { stop(); messages.value = []; }
