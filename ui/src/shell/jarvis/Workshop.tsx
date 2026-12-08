// The workshop window: what is being improved in the app, the steps as they come, the changes, and the buttons that install or take back.
import { signal } from '@preact/signals';
import { useEffect, useRef } from 'preact/hooks';
import { tauriInvoke } from '@/agent/desktop';
import { Answer } from '@/panels/chat/Chat';
import { act, busy, watchWorkshop, work, workError } from './improve';

const STATE = { '': '', preparing: 'Getting ready', working: 'Working', ready: 'Ready to install', stopped: 'Stopped', failed: 'Did not work out', installing: 'Installing', installed: 'Installed' };
const diff = signal<string | null>(null);

async function showDiff() {
  if (diff.peek() !== null) { diff.value = null; return; }
  try { diff.value = await tauriInvoke<string>('improve_diff'); } catch (e) { workError.value = String((e as any)?.message ?? e); }
}

export function Workshop() {
  const w = work.value, list = useRef<HTMLUListElement>(null), going = busy(w);
  useEffect(() => { void watchWorkshop(); }, []);
  useEffect(() => { diff.value = null; }, [w?.state]);
  useEffect(() => { const l = list.current; if (l) l.scrollTop = l.scrollHeight; }, [w?.steps.length]);
  if (!w) return <p class="jv-away">Looking at the workshop…</p>;
  if (w.reason) return <p class="jv-away">{w.reason}</p>;
  if (!w.state) return <p class="jv-away">Nothing is being improved. Tell Jarvis what the app should be able to do, for example "learn to simulate this chip". He programs it in a copy of the app, and you decide whether it is installed.</p>;
  return (
    <div class="jv-shop">
      <p><b>{STATE[w.state]}</b> <span title={w.task}>{w.title}</span></p>
      {diff.value !== null
        ? <pre tabIndex={0} aria-label="Changes">{diff.value.split('\n').map((l, i) => <span key={i} class={/^\+(?!\+\+)/.test(l) ? 'add' : /^-(?!--)/.test(l) ? 'del' : ''}>{l + '\n'}</span>)}</pre>
        : <div class="jv-log">
          {(going || !w.text) && <ul class="chat-steps" ref={list} aria-live="polite">{w.steps.map((s, i) => <li key={i}>{s}</li>)}</ul>}
          {!going && w.text && <Answer text={w.text} />}
        </div>}
      {w.state === 'installed' && !!w.steps.length && <p>The app restarts with it now. If you cancel that, the improvement is there from the next start on.</p>}
      {workError.value && <p class="chat-err" role="alert">{workError.value}</p>}
      <footer>
        {going && <button class="jv-btn" onClick={() => void act('improve_stop')}>Stop</button>}
        {w.state === 'ready' && <button class="jv-btn pri" title="Build the app with these changes and restart it. This takes some minutes, and unsaved work is asked about" onClick={() => void act('improve_install')}>Install and restart</button>}
        {(w.state === 'stopped' || w.state === 'failed') && !!w.branch && <button class="jv-btn" onClick={() => void act('improve_start', { task: 'Go on from where it stopped.', more: true })}>Go on</button>}
        {!!w.branch && !going && <button class={'jv-btn' + (diff.value !== null ? ' on' : '')} aria-pressed={diff.value !== null} onClick={() => void showDiff()}>Show changes</button>}
        {!going && w.state !== 'installed' && <button class="jv-btn" title="Forget it. Its branch stays in git" onClick={() => void act('improve_discard')}>Discard</button>}
        {w.canUndo && <button class="jv-btn" title="Go back to the app as it was before this improvement, and restart" onClick={() => void act('improve_undo')}>Undo and restart</button>}
      </footer>
    </div>
  );
}
