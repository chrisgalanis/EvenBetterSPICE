// Voice input: the speech recognition of the web view (on a Mac that is Apple's). The words appear in the command bar while they
// are spoken and are sent when the speaker stops. The microphone is on only from the click until then.
import { signal } from '@preact/signals';

export const listening = signal(false);
export const voiceError = signal('');

interface Recognition extends EventTarget { lang: string; interimResults: boolean; continuous: boolean; start(): void; stop(): void; abort(): void; onresult: ((e: any) => void) | null; onerror: ((e: any) => void) | null; onend: (() => void) | null }
const Api = (): (new () => Recognition) | undefined => typeof window === 'undefined' ? undefined : (window as any).SpeechRecognition ?? (window as any).webkitSpeechRecognition;
export const canListen = () => !!Api();

const WHY: Record<string, string> = {
  'not-allowed': 'BetterSPICE may not use the microphone or speech recognition. Allow both in the system settings under Privacy.',
  'service-not-allowed': 'Speech recognition is off. Turn on Dictation in the system settings under Keyboard, then try again.',
  'audio-capture': 'No microphone was found.', network: 'Speech recognition needs the internet for this language.',
  'language-not-supported': 'Speech recognition does not know this language.', 'no-speech': 'I did not hear anything.',
};

let now: Recognition | null = null;
/** Listen once. `heard` gets the words so far, `done` the whole sentence. */
export function listen(heard: (text: string) => void, done: (text: string) => void) {
  const R = Api();
  if (!R || now) return;
  const r = now = new R();
  let text = '';
  r.lang = navigator.language || 'en-US'; r.interimResults = true; r.continuous = false;
  r.onresult = e => { text = Array.from(e.results as ArrayLike<any>, (x: any) => x[0].transcript).join(' ').replace(/\s+/g, ' ').trim(); heard(text); };
  r.onerror = e => { if (e.error !== 'aborted') voiceError.value = WHY[e.error] ?? `Voice input stopped (${e.error}).`; };
  r.onend = () => { if (now === r) now = null; listening.value = false; if (text && !voiceError.peek()) done(text); };
  voiceError.value = '';
  try { r.start(); listening.value = true; } catch (e) { now = null; voiceError.value = `Voice input did not start (${String((e as Error)?.message ?? e)}).`; }
}
/** The click that ends it: what was said so far is sent. */
export function stopListening() { now?.stop(); }
/** Throw the words away (Esc, or the layout closes). */
export function cancelListening() { const r = now; if (!r) return; r.onend = null; r.onresult = null; now = null; listening.value = false; r.abort(); }
