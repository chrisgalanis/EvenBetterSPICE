// The Jarvis layout: the conversation on the left, the schematic in the middle, the command bar under it, and windows on demand.
import { signal } from '@preact/signals';
import { useEffect, useLayoutEffect, useRef } from 'preact/hooks';
import * as C from '@/state/circuit';
import * as S from '@/state/sim';
import { docTitle, docSaved, layout, openMenu } from '@/state/ui';
import { DocTabs } from '../DocTabs';
import { LiveQualityBanner } from '../LiveQualityBanner';
import { LiveKickNotice } from '../LiveKickNotice';
import { CanvasSlot, badgeDiags, emptySheet } from '../CanvasSlot';
import { MenuBar } from '../MenuBar';
import { Toolbar } from '../Toolbar';
import { Icon } from '../icons';
import { eng } from '../format';
import { simTime } from '../adapters';
import { runCommand } from '../commands';
import { subjects } from '@/panels/chat/context';
import { messages, draft, asking, ready, checkReady, stop, clearChat, send } from '@/panels/chat/state';
import { Message } from '@/panels/chat/Chat';
import { Windows } from './FloatWindows';
import { drawn, openWindow, stage, isOpen } from './windows';
import { focusBar } from './bar';
import { busy as building, watchWorkshop, work } from './improve';
import { canListen, cancelListening, checkInput, listen, listening, stopListening, voiceError } from './voice';
import { cancelVoice, checkVoice, getVoice, hush, loading, muted, setMuted, speakError, speaking, voice, wake } from './speak';
import './jarvis.css';

/** Menus and toolbar for work by hand, hidden until asked for. */
const tools = signal(false);

/** The circle: still, turning while Jarvis works, bright while it listens. */
function Core({ big }: { big?: boolean }) {
  return (
    <svg class={'jv-core' + (big ? ' big' : '') + (listening.value || speaking.value ? ' hears' : asking.value ? ' works' : '')} viewBox="-50 -50 100 100" aria-hidden="true">
      <circle r="46" class="dash" /><circle r="38" class="thin" />
      <g class="turn"><path d="M0-42V-32M0 42V32" class="tick" /><path d="M-26-26 26 26M-26 26 26-26" class="spoke" /></g>
      <circle r="27" class="ring" /><circle r="14" class="eye" />
    </svg>
  );
}

function Head() {
  const faults = badgeDiags.value, bad = faults.some(d => d.severity === 'error');
  const last = messages.value[messages.value.length - 1], step = last?.steps?.[last.steps.length - 1];
  const state = listening.value ? 'Listening' : asking.value ? step || 'Thinking' : speaking.value ? 'Speaking' : emptySheet.value ? 'Ready' : S.halted.value ? 'Halted' : S.running.value ? 'Running' : 'Paused';
  return (
    <header class="jv-head">
      <Core />
      <div class="jv-name"><b>JARVIS</b><span>BetterSPICE circuit design</span></div>
      <dl>
        <div class="jv-st"><dt>Status</dt><dd aria-live="polite">{state}</dd></div>
        <div><dt>Circuit</dt><dd title={docTitle.value}>{docTitle.value}{docSaved.value ? '' : ' *'}</dd></div>
        <div><dt>Sim time</dt><dd>{eng(simTime.value, 's')}</dd></div>
      </dl>
      <div class="jv-acts">
        {(building(work.value) || work.value?.state === 'ready') && <button class="jv-btn on" title={work.value!.title} onClick={() => openWindow('workshop')}>{work.value!.state === 'ready' ? 'Improvement ready' : 'Workshop busy'}</button>}
        {!!faults.length && <button class={'jv-btn ' + (bad ? 'bad' : 'warn')} title="Open the diagnostics" onClick={() => openWindow('diagnostics')}>{faults.length} {bad ? (faults.length === 1 ? 'fault' : 'faults') : faults.length === 1 ? 'warning' : 'warnings'}</button>}
        <button class="jv-btn" disabled={!C.canUndo.value} title="Undo" aria-label="Undo" onClick={() => runCommand('edit.undo')}><Icon name="undo" size={16} /></button>
        <button class="jv-btn" disabled={!C.canRedo.value} title="Redo" aria-label="Redo" onClick={() => runCommand('edit.redo')}><Icon name="redo" size={16} /></button>
        <button class="jv-btn" disabled={emptySheet.value} title="Run or pause the live simulation" onClick={() => runCommand('sim.toggle')}><Icon name={S.running.value && !emptySheet.value ? 'pause' : 'play'} size={16} />{S.running.value && !emptySheet.value ? 'Pause' : 'Run'}</button>
        {voice.value && voice.value.state !== 'unsupported' && (
          <button class={'jv-btn' + (muted.value ? '' : ' on')} aria-pressed={!muted.value} title={muted.value ? 'Jarvis is muted. Click to let him read his answers aloud.' : 'Jarvis reads his answers aloud. Click to mute him.'} aria-label="Jarvis's voice" onClick={() => setMuted(!muted.value)}>
            <svg width="16" height="16" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d={'M2.5 7v4h3l4 3.5v-11l-4 3.5z' + (muted.value ? 'M12 7l4 4M16 7l-4 4' : 'M12 6.5a3.5 3.5 0 0 1 0 5M14 4.5a6.5 6.5 0 0 1 0 9')} /></svg>
          </button>)}
        <button class={'jv-btn' + (tools.value ? ' on' : '')} aria-pressed={tools.value} title="Show the menus and the drawing tools" onClick={() => { tools.value = !tools.value; }}>Tools</button>
      </div>
    </header>
  );
}

function Talk() {
  const list = useRef<HTMLDivElement>(null), atEnd = useRef(true);
  const msgs = messages.value;
  useEffect(() => { const l = list.current; if (l && (atEnd.current || msgs[msgs.length - 1]?.role === 'user')) l.scrollTop = l.scrollHeight; }, [msgs]);
  return (
    <aside class="jv-talk jv-hud" aria-label="Conversation">
      <header><b>Conversation</b><button class="linkbtn" onClick={clearChat}>Clear</button></header>
      <div class="chat-list" ref={list} aria-live="polite" onScroll={e => { const l = e.currentTarget; atEnd.current = l.scrollHeight - l.scrollTop - l.clientHeight < 30; }}>
        {msgs.map((m, i) => <Message key={i} m={m} writing={!!asking.value && i === msgs.length - 1} />)}
      </div>
    </aside>
  );
}

const IDEAS = ['I want to make a circuit of a blinking LED', 'Design a 5 V power supply from a 12 V input', 'I want to make a vibrating alarm wristband'];

function Bar() {
  const about = subjects(C.doc.value, C.topology.value, C.selection.value), names = [...about.parts, ...about.modules, ...about.nets];
  const busy = !!asking.value, fresh = emptySheet.value && !messages.value.length;
  const go = (t: string) => { void send(t); };
  // what Jarvis offers comes before the ready-made ones
  const last = messages.value[messages.value.length - 1], offered = last?.role === 'claude' && !busy ? last.choices ?? [] : [];
  const quick = offered.length ? offered : names.length ? ['What does this do?', 'Why is it connected like this?', 'Suggest a better value']
    : emptySheet.value ? [] : ['Explain this circuit', 'Check the design', isOpen('scope').value ? 'Close the oscilloscope' : 'Open the oscilloscope'];
  const mic = () => { if (listening.peek()) stopListening(); else { hush(); wake(); listen(t => { draft.value = t; }, t => go(t)); } };
  return (
    <form class={'jv-bar' + (fresh ? ' fresh' : '')} onSubmit={e => { e.preventDefault(); go(draft.value); }}>
      {fresh && <div class="jv-chips">{IDEAS.map(q => <button key={q} type="button" onClick={() => { draft.value = q; focusBar(); }}>{q}</button>)}</div>}
      {!fresh && (names.length > 0 || (!busy && quick.length > 0)) && (
        <div class="jv-chips">
          {names.length > 0 && <span class="jv-target" title={names.join(', ')}><b>{names.slice(0, 6).join(', ')}{names.length > 6 ? ` and ${names.length - 6} more` : ''}</b><button type="button" aria-label="Clear the selection" onClick={() => C.select([])}><Icon name="close" size={12} /></button></span>}
          {!busy && quick.map(q => <button key={q} type="button" class={offered.length ? 'offer' : ''} onClick={() => go(q)}>{q}</button>)}
        </div>
      )}
      <div class="jv-line jv-hud">
        <button type="button" class={'jv-mic' + (listening.value ? ' on' : '')} disabled={!canListen() || busy} aria-pressed={listening.value} aria-label={listening.value ? 'Stop listening and send' : 'Speak'}
          title={canListen() ? 'Speak. Your words are sent when you stop talking.' : 'This system has no speech recognition for the app.'} onClick={mic}>
          <svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="6.5" y="1.8" width="5" height="9" rx="2.5" /><path d="M3.5 8.5a5.5 5.5 0 0 0 11 0M9 14v2.5" /></svg>
        </button>
        <textarea rows={1} aria-label="Tell Jarvis what to do" value={draft.value}
          placeholder={listening.value ? 'Listening…' : names.length ? 'Ask about the selected parts, or say what to change' : emptySheet.value ? 'I want to make a circuit of a…' : 'Ask, change the design or open a window'}
          onInput={e => { draft.value = e.currentTarget.value; }}
          onKeyDown={e => {
            if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); go(draft.value); }
            else if (e.key === 'Escape') { e.stopPropagation(); if (listening.peek()) { cancelListening(); draft.value = ''; } else e.currentTarget.blur(); }
          }} />
        {listening.value && <span class="jv-wave" aria-hidden="true">{Array.from({ length: 7 }, (_, i) => <i key={i} style={{ animationDelay: `${-i * 0.17}s` }} />)}</span>}
        {busy ? <button class="jv-btn" type="button" onClick={stop}>Stop</button> : <button class="jv-btn pri" type="submit" disabled={!draft.value.trim()}>Send</button>}
      </div>
      {loading.value !== null
        ? <p class="jv-fine" role="status">Getting Jarvis's voice: {Math.round(loading.value * 100)} %. <button type="button" class="linkbtn" onClick={cancelVoice}>Cancel</button></p>
        : voice.value?.state === 'missing' && !muted.value && <p class="jv-fine">Jarvis can read his answers aloud. His voice is a free download of {voice.value.mb} MB from GitHub and runs on this computer. <button type="button" class="linkbtn" onClick={() => void getVoice()}>Download</button> <button type="button" class="linkbtn" onClick={() => setMuted(true)}>No, stay silent</button></p>}
      {speakError.value && <p class="chat-err" role="alert">{speakError.value}</p>}
      {voiceError.value && <p class="chat-err" role="alert">{voiceError.value}</p>}
      {ready.value === false
        ? <p class="chat-err">Jarvis uses Claude Code, which was not found on this computer. Install it from claude.com/claude-code and sign in. <button type="button" class="linkbtn" onClick={() => void checkReady()}>Look again</button></p>
        : fresh && <p class="jv-fine">What you say and the open circuit go to Claude through the Claude Code on this computer, and count toward your Claude usage. Voice is turned into text by your system, which may use its maker's servers. <button type="button" class="linkbtn" onClick={() => { layout.value = 'classic'; }}>Classic layout</button></p>}
    </form>
  );
}

/** The parts in view as boxes on the stage, from their pins: a new window looks for room beside them. */
drawn.parts = () => {
  const v = C.view.peek(), s = stage.peek(), k = 20 * v.zoom, pad = 1.5 * k;
  return C.doc.peek().parts.filter(p => p.pins.length).map(p => {
    const x = p.pins.map(q => s.w / 2 + (q[0] - v.cx) * k), y = p.pins.map(q => s.h / 2 + (q[1] - v.cy) * k), x0 = Math.min(...x) - pad, y0 = Math.min(...y) - pad;
    return { x: x0, y: y0, w: Math.max(...x) + pad - x0, h: Math.max(...y) + pad - y0 };
  });
};

export function Jarvis() {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => { void checkReady(); void checkVoice(); void checkInput(); void watchWorkshop(); focusBar(); return () => { cancelListening(); hush(); }; }, []);
  useLayoutEffect(() => {
    const el = box.current!, read = () => { stage.value = { w: el.clientWidth, h: el.clientHeight }; };
    read();
    const o = new ResizeObserver(read);
    o.observe(el);
    return () => o.disconnect();
  }, []);
  // the canvas and the toolbar measure themselves on a window resize
  const wide = !!messages.value.length, byHand = tools.value || !!openMenu.value;
  useEffect(() => { window.dispatchEvent(new Event('resize')); }, [wide, byHand]);
  // the conversation takes a quarter of the window: show the whole circuit in what is left
  const was = useRef(wide);
  useEffect(() => { if (was.current !== wide && !emptySheet.peek()) setTimeout(() => runCommand('view.fit'), 60); was.current = wide; }, [wide]);
  return (
    <div class={'jv' + (wide ? ' talks' : '')}>
      <Head />
      {byHand && <div class="jv-tools"><MenuBar /><Toolbar /></div>}
      <div class="jv-main">
        {wide && <Talk />}
        <div class="jv-mid">
          <div class="jv-stage jv-hud">
            <div class="center-sch"><DocTabs /><LiveQualityBanner /><LiveKickNotice /><CanvasSlot /></div>
            {emptySheet.value && C.tool.value.kind === 'select' && <div class="jv-empty"><Core big /><b>{asking.value ? 'Working on it' : 'What shall we build?'}</b></div>}
            <div class="jv-wins" ref={box}><Windows /></div>
          </div>
          <Bar />
        </div>
      </div>
    </div>
  );
}
