// Chat: select parts on the schematic and ask Claude about them, for example why they are connected the way they are.
import { useEffect, useRef } from 'preact/hooks';
import * as C from '@/state/circuit';
import { editor } from '@/shell/adapters';
import { jarvis } from '@/state/ui';
import { splitSay, subjects, type ChatMessage } from './context';
import { blocks, type Span } from './format';
import { messages, draft, asking, ready, checkReady, ask, stop, clearChat, canTakeBack, takeBack } from './state';
import './chat.css';

const Line = ({ of }: { of: Span[] }) => <>{of.map((s, i) => s.kind === 'b' ? <b key={i}>{s.text}</b> : s.kind === 'code' ? <code key={i}>{s.text}</code> : s.text)}</>;

export function Answer({ text }: { text: string }) {
  return <>{blocks(text).map((b, i) => {
    if (b.kind === 'p') return <p key={i}>{b.lines.map((l, k) => <>{k > 0 && <br />}<Line of={l} /></>)}</p>;
    const items = b.lines.map((l, k) => <li key={k}><Line of={l} /></li>);
    return b.kind === 'ul' ? <ul key={i}>{items}</ul> : <ol key={i}>{items}</ol>;
  })}</>;
}

/** Selects the parts a question was about, those that are still on the sheet. */
function show(ids: string[]) {
  const here = ids.filter(id => C.partById(id));
  if (here.length) { C.select(here); editor.focus(here); }
}

export function Message({ m, writing }: { m: ChatMessage; writing: boolean }) {
  if (m.role === 'user') return (
    <div class="chat-q">
      {!!m.about?.length && <button class="chat-about" title="Select these parts again" onClick={() => show(m.about!)}>{m.about.join(', ')}</button>}
      <div>{m.text}</div>
    </div>
  );
  return (
    <div class="chat-a">
      {!!m.steps?.length && <details class="chat-steps" open={writing}><summary>{m.steps.length} {m.steps.length === 1 ? 'step' : 'steps'}</summary><ul>{m.steps.map((s, i) => <li key={i}>{s}</li>)}</ul></details>}
      <Answer text={writing && jarvis.value ? splitSay(m.text).text : m.text} />
      {writing && !m.text && !m.steps?.length && <p class="chat-note">{jarvis.value ? 'Jarvis' : 'Claude'} is thinking…</p>}
      {m.stopped && <p class="chat-note">Stopped.</p>}
      {m.undone && <p class="chat-note">These changes were undone.</p>}
      {m.error && <p class="chat-err" role="alert">{m.error}</p>}
      {canTakeBack(m) && <button class="linkbtn" onClick={() => void takeBack(m)}>{m.made ? 'Undo these changes' : 'Undo the firmware changes'}</button>}
    </div>
  );
}

export function Chat() {
  const list = useRef<HTMLDivElement>(null), atEnd = useRef(true);
  const msgs = messages.value, busy = !!asking.value;
  const about = subjects(C.doc.value, C.topology.value, C.selection.value);
  const names = [...about.parts, ...about.modules, ...about.nets];
  useEffect(() => { if (!ready.peek()) void checkReady(); }, []);
  useEffect(() => { const l = list.current; if (l && atEnd.current) l.scrollTop = l.scrollHeight; }, [msgs]);
  const send = (q: string) => { atEnd.current = true; void ask(q); };
  const quick = names.length > 1 ? ['Why are these connected like this?', 'What does each connection do?', 'Is anything wired wrong here?']
    : names.length ? ['Why is this connected like this?', 'What does this do in the circuit?', 'Is anything wired wrong here?']
      : ['How does this circuit work?', 'Is anything wired wrong here?'];
  return (
    <div class="chat">
      <div class="chat-list" ref={list} aria-live="polite" onScroll={e => { const l = e.currentTarget; atEnd.current = l.scrollHeight - l.scrollTop - l.clientHeight < 30; }}>
        {!msgs.length && (
          <div class="chat-start">
            <p>Select parts on the schematic, then ask why they are connected the way they are.</p>
            {ready.value === false
              ? <p class="chat-err">The chat uses Claude Code, which was not found on this computer. Install it from claude.com/claude-code and sign in. <button class="linkbtn" onClick={() => void checkReady()}>Look again</button></p>
              : <p class="chat-note">Asking sends your question and this circuit to Claude, through the Claude Code on this computer and its sign-in. It counts toward your Claude usage.</p>}
          </div>
        )}
        {msgs.map((m, i) => <Message key={i} m={m} writing={busy && i === msgs.length - 1} />)}
      </div>
      <form class="chat-ask" onSubmit={e => { e.preventDefault(); send(draft.value); }}>
        <div class="chat-bar">
          <span class="chat-sel" title={names.join(', ')}>{names.length ? <>About <b>{names.slice(0, 8).join(', ')}{names.length > 8 ? ` and ${names.length - 8} more` : ''}</b></> : 'About the whole circuit (nothing selected)'}</span>
          {!busy && quick.map(q => <button key={q} type="button" class="chip" onClick={() => send(q)}>{q}</button>)}
          {!!msgs.length && <button type="button" class="linkbtn chat-clear" onClick={clearChat}>Clear chat</button>}
        </div>
        <div class="chat-row">
          <textarea class="input" rows={2} aria-label="Question for Claude" placeholder="Ask about the selected parts. Enter sends, Shift+Enter starts a new line" value={draft.value}
            onInput={e => { draft.value = e.currentTarget.value; }}
            onKeyDown={e => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); send(draft.value); } }} />
          {busy ? <button class="btn2" type="button" onClick={stop}>Stop</button> : <button class="btn2 pri" type="submit" disabled={!draft.value.trim()}>Ask</button>}
        </div>
      </form>
    </div>
  );
}
