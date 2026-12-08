// What the workshop is doing (src-tauri/src/improve.rs): a Claude Code that programs what the app cannot do yet, in a copy of its source.
// When it is done, Jarvis says so in the conversation. Installing is a click in the workshop window, never a tool.
import { effect, signal } from '@preact/signals';
import * as C from '@/state/circuit';
import { isDesktop, tauriInvoke } from '@/agent/desktop';
import { asking, messages } from '@/panels/chat/state';
import { speak } from './speak';
import { openWindow } from './windows';

export interface Work { reason: string | null; state: '' | 'preparing' | 'working' | 'ready' | 'stopped' | 'failed' | 'installing' | 'installed'; title: string; task: string; branch: string; text: string; steps: string[]; canUndo: boolean }
export const work = signal<Work | null>(null);
export const workError = signal('');
export const busy = (w: Work | null) => !!w && ['preparing', 'working', 'installing'].includes(w.state);

/** What Jarvis says when the work ends, null for a change that needs no word. */
export function news(before: Work | null, now: Work): { text: string; say: string } | null {
  if (!busy(before) || busy(now) || before!.state === 'installing') return null;
  if (now.state === 'ready') return { text: `**The improvement is ready.** It is not in the app yet: press Install and restart in the workshop window.\n\n${now.text}`, say: 'The improvement is ready. Have a look at it in the workshop, and press install when you want it.' };
  if (now.state === 'failed') return { text: `**The improvement did not work out.** Nothing in the app was changed.\n\n${now.text}`, say: "I'm afraid that improvement did not work out. The app is as it was." };
  return null;
}

const waiting = signal<{ text: string; say: string }[]>([]);
function took(now: Work) {
  const n = news(work.peek(), now);
  work.value = now;
  if (n) waiting.value = [...waiting.peek(), n];
}
// the last message belongs to the answer being written, also for what its end still adds to it: the news comes after that
effect(() => { if (waiting.value.length && !asking.value) setTimeout(tell); });
function tell() {
  const l = waiting.peek();
  if (!l.length || asking.peek()) return;
  waiting.value = [];
  messages.value = [...messages.peek(), ...l.map(n => ({ role: 'claude' as const, text: n.text }))];
  openWindow('workshop');
  void speak(l[l.length - 1].say);
}

export async function act(cmd: 'improve_start' | 'improve_stop' | 'improve_discard' | 'improve_install' | 'improve_undo', args: Record<string, unknown> = {}) {
  workError.value = '';
  try { await tauriInvoke(cmd, cmd === 'improve_install' || cmd === 'improve_undo' ? { open: C.filePath.peek(), ...args } : args); } catch (e) { workError.value = String((e as any)?.message ?? e); }
}

let begun = false;
/** Once per page: listens to the workshop, and tells what a restart for an improvement brought. */
export async function watchWorkshop() {
  if (begun || !isDesktop()) return;
  begun = true;
  try {
    const { listen } = await import('@tauri-apps/api/event');
    await listen<Work>('improve://state', e => took(e.payload));
    const back = await tauriInvoke<{ ok: boolean; text: string } | null>('improve_alive');
    work.value = await tauriInvoke<Work>('improve_status');
    if (back) waiting.value = [back.ok ? { text: `**The improvement is installed.**\n\n${back.text}`, say: "I'm back, with the improvement installed." } : { text: back.text, say: 'The improved version did not start, so I went back to the earlier one.' }];
  } catch (e) { begun = false; console.warn('workshop', e); }
}
