// Jarvis's voice: reads the answers aloud unless muted. The sound is made on this computer (src-tauri/src/speech.rs) and
// played here, sentence by sentence.
import { signal } from '@preact/signals';
import { tauriInvoke } from '@/agent/desktop';
import { rememberPref } from '@/state/ui';
import { spoken } from './spoken';

export const muted = signal(false);
rememberPref('jarvisMuted', muted, v => typeof v === 'boolean');
export const speaking = signal(false);
/** The voice is on this computer: null until asked. */
export const voice = signal<{ state: 'ready' | 'missing' | 'unsupported'; mb?: number } | null>(null);
/** 0 to 1 while the voice is downloaded, else null. */
export const loading = signal<number | null>(null);
export const speakError = signal('');

export async function checkVoice() { voice.value = await tauriInvoke<typeof voice.value>('speech_status').catch(() => null); }

let ctx: AudioContext | null = null;
/** Call from a click or a key: a web view plays sound only after one. */
export function wake() {
  if (muted.peek() || voice.peek()?.state !== 'ready') return;
  try { ctx ??= new AudioContext(); void ctx.resume().catch(() => {}); } catch { /* no sound output */ }
}

let turn = 0, playing: AudioBufferSourceNode | null = null;
/** Stop talking at once. */
export function hush() { turn++; speaking.value = false; const p = playing; playing = null; try { p?.stop(); } catch { /* ended already */ } }
export function setMuted(m: boolean) { muted.value = m; if (m) hush(); else wake(); }

async function sound(text: string): Promise<AudioBuffer | null> {
  const b = await tauriInvoke<string>('speech_say', { text });
  return b ? ctx!.decodeAudioData(Uint8Array.from(atob(b), c => c.charCodeAt(0)).buffer) : null;
}
/** Voices are recorded at different levels: the loudest point goes to 70 %, a quiet one at most to four times itself. */
const level = (buf: AudioBuffer) => { let m = 0; for (const v of buf.getChannelData(0)) m = Math.max(m, Math.abs(v)); return m ? Math.min(4, 0.7 / m) : 1; };
/** The part of a sound between its own silences, in seconds: the pause after it is ours. */
function heard(buf: AudioBuffer): [from: number, length: number] {
  const d = buf.getChannelData(0);
  let a = 0, b = d.length - 1, top = 0;
  for (const v of d) top = Math.max(top, Math.abs(v));
  while (a < b && Math.abs(d[a]) < top * 0.02) a++;
  while (b > a && Math.abs(d[b]) < top * 0.02) b--;
  const edge = 0.03 * buf.sampleRate; // soft first and last sounds stay
  a = Math.max(0, a - edge); b = Math.min(d.length, b + edge);
  return [a / buf.sampleRate, (b - a) / buf.sampleRate];
}
let free = 0; // when the last piece and its pause are over, on the sound clock
const play = (buf: AudioBuffer, pause: number) => new Promise<void>(done => {
  const s = playing = ctx!.createBufferSource();
  const g = ctx!.createGain();
  g.gain.value = level(buf); g.connect(ctx!.destination);
  s.buffer = buf; s.connect(g); s.onended = () => done();
  const [from, length] = heard(buf), at = Math.max(ctx!.currentTime, free);
  free = at + length + pause;
  s.start(at, from, length);
});

export async function speak(text: string) {
  hush();
  wake();
  if (muted.peek() || !ctx || voice.peek()?.state !== 'ready') return;
  const mine = turn, parts = spoken(text);
  if (!parts.length) return;
  speaking.value = true;
  try {
    free = 0;
    let next: Promise<AudioBuffer | null> | null = sound(parts[0].text);
    for (let i = 0; next; i++) {
      const buf: AudioBuffer | null = await next;
      if (mine !== turn) return;
      next = i + 1 < parts.length ? sound(parts[i + 1].text) : null; // made while this one plays
      next?.catch(() => {}); // reported when it is its turn
      if (buf) await play(buf, parts[i].pause);
      if (mine !== turn) return;
    }
    speakError.value = '';
  } catch (e) {
    if (mine === turn) speakError.value = String((e as Error)?.message ?? e);
  } finally {
    if (mine === turn) { speaking.value = false; playing = null; }
  }
}

export async function getVoice() {
  if (loading.peek() !== null) return;
  loading.value = 0; speakError.value = '';
  let off: (() => void) | undefined;
  try {
    const { listen } = await import('@tauri-apps/api/event');
    off = await listen<{ done: number; total: number }>('speech://progress', e => { loading.value = e.payload.done / e.payload.total; });
    await tauriInvoke('speech_install');
    await checkVoice();
    loading.value = null;
    void speak('My voice is ready.');
  } catch (e) {
    const m = String((e as Error)?.message ?? e);
    if (m !== 'cancelled') speakError.value = m;
  } finally { off?.(); loading.value = null; }
}
export const cancelVoice = () => { void tauriInvoke('speech_cancel').catch(() => {}); };
