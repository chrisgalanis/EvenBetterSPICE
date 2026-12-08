// Firmware: run a compiled .bin or .hex on the microcontroller of the circuit, talk to it and hear it.
import { signal } from '@preact/signals';
import { useEffect, useRef } from 'preact/hooks';
import * as C from '@/state/circuit';
import * as S from '@/state/sim';
import { canRun, chipModel, clockHz, CLOCKS, wiring } from './wiring';
import * as F from './state';
import { liveScreens, pointOn, screenClock } from '@/state/screens';
import './firmware.css';

const picked = signal<string | null>(null);
const port = signal<'usb' | 'uart0'>('usb');
const line = signal('');

const Meter = ({ v, label }: { v: number; label: string }) => (
  <span class="fw-meter" role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(v * 100)}><i style={{ width: `${Math.min(100, Math.sqrt(v) * 100)}%` }} /></span>
);

function Screen({ id }: { id: string }) {
  const ref = useRef<HTMLCanvasElement>(null), down = useRef(false);
  useEffect(() => {
    let seen = -1, raf = 0;
    const tick = () => {
      raf = requestAnimationFrame(tick);
      const c = ref.current, from = liveScreens.get(id)?.picture;
      if (!c || !from?.width || seen === screenClock.n) return;
      seen = screenClock.n;
      if (c.width !== from.width || c.height !== from.height) { c.width = from.width; c.height = from.height; }
      // whole dots when enlarged, smooth when made smaller
      c.style.imageRendering = c.clientWidth >= c.width && c.clientHeight >= c.height ? 'pixelated' : 'auto';
      c.getContext('2d')!.drawImage(from, 0, 0);
    };
    tick();
    return () => { cancelAnimationFrame(raf); if (down.current) liveScreens.get(id)?.touch?.(null); };
  }, [id]);
  const move = (e: PointerEvent) => {
    const c = ref.current!, b = c.getBoundingClientRect();
    // the picture keeps its shape, so there can be empty bands beside or above it
    const k = Math.min(b.width / c.width, b.height / c.height), w = c.width * k, h = c.height * k;
    const u = (e.clientX - b.left - (b.width - w) / 2) / w, v = (e.clientY - b.top - (b.height - h) / 2) / h;
    if (u >= 0 && u <= 1 && v >= 0 && v <= 1) { down.current = true; liveScreens.get(id)?.touch?.(pointOn(c, u, v)); }
  };
  const up = () => { if (down.current) { down.current = false; liveScreens.get(id)?.touch?.(null); } };
  return (
    <figure class="fw-screen">
      <canvas ref={ref} role="img" aria-label={`Screen of ${id}`}
        onPointerDown={e => { if (e.button !== 0 || !liveScreens.get(id)?.touch) return; e.currentTarget.setPointerCapture(e.pointerId); move(e); }}
        onPointerMove={e => { if (down.current) move(e); }} onPointerUp={up} onPointerCancel={up} onLostPointerCapture={up} />
      <figcaption>{id}</figcaption>
    </figure>
  );
}

/** `usb`: the chip has a USB serial port besides its UART. */
function Serial({ usb }: { usb: boolean }) {
  const box = useRef<HTMLPreElement>(null), atEnd = useRef(true);
  const from = usb ? port.value : 'uart0', text = F.serial.value[from], on = !!F.active.value;
  useEffect(() => { const b = box.current; if (b && atEnd.current) b.scrollTop = b.scrollHeight; }, [text]);
  return (
    <div class="fw-serial">
      <div class="fw-row">
        <b>Serial monitor</b>
        {usb && <select class="input" aria-label="Serial port" value={port.value} onChange={e => { port.value = e.currentTarget.value as 'usb' | 'uart0'; }}>
          <option value="usb">USB</option>
          <option value="uart0">UART0</option>
        </select>}
        <button class="linkbtn" onClick={() => { F.serial.value = { ...F.serial.peek(), [from]: '' }; }}>Clear</button>
      </div>
      <pre ref={box} tabIndex={0} aria-label="Serial output" onScroll={e => { const b = e.currentTarget; atEnd.current = b.scrollHeight - b.scrollTop - b.clientHeight < 20; }}>{text}</pre>
      <form class="fw-row" onSubmit={e => { e.preventDefault(); F.type(line.value + '\n', from === 'uart0'); line.value = ''; }}>
        <input class="input" aria-label="Text for the firmware" placeholder="Send text to the firmware" disabled={!on} value={line.value} onInput={e => { line.value = e.currentTarget.value; }} />
        <button class="btn2 sm" type="submit" disabled={!on}>Send</button>
      </form>
    </div>
  );
}

export function Firmware() {
  const doc = C.doc.value, chips = doc.parts.filter(canRun), on = F.active.value;
  const id = on ?? [C.selection.value.find(s => chips.some(p => p.id === s)), picked.value, chips[0]?.id].find(s => s && chips.some(p => p.id === s));
  const part = chips.find(p => p.id === id);
  if (!id || (!part && !on)) return (
    <div class="fw-none">
      <p>This sheet has no microcontroller that can run firmware.</p>
      <p>Place a <b>XIAO ESP32-S3 Plus</b> from the parts library, or a microcontroller with the variant ATmega328P, ATtiny85 or STM32F103C8. Wire it up, then load the .bin or .hex file your build made.</p>
    </div>
  );
  const file = String(part?.p?.firmware ?? ''), w = part ? wiring(doc, C.topology.value, id) : null, st = F.status.value;
  const screens = F.screenIds.value, model = part ? chipModel(part) : null, clocks = model && CLOCKS[model], hz = part ? clockHz(part) : null;
  const code = !!String(part?.p?.code ?? '').trim();
  const state = F.starting.value ? 'Starting…' : !on ? 'Stopped' : !st ? 'Starting…' : st.fault ? 'Stopped by a fault' : !st.powered ? `${id} has no power` : `Running, ${st.time.toFixed(1)} s`;
  return (
    <div class={'fw' + (screens.length ? ' with-screens' : '') + (model === 'attiny85' ? ' no-serial' : '')}>
      <div class="fw-side">
        <div class="fw-row">
          {chips.length > 1 && !on
            ? <select class="input" aria-label="Microcontroller" value={id} onChange={e => { picked.value = e.currentTarget.value; C.select([e.currentTarget.value]); }}>{chips.map(p => <option key={p.id} value={p.id}>{p.id}</option>)}</select>
            : <b>{id}</b>}
          <span class="fw-file" title={file}>{file ? file.split(/[\\/]/).pop() : 'No firmware loaded'}</span>
          <button class={'btn2 sm' + (file ? '' : ' pri')} disabled={F.starting.value || !part || code} onClick={() => { F.choose(id).catch(e => { F.error.value = String(e?.message ?? e); }); }}>{file ? 'Change…' : 'Load firmware…'}</button>
        </div>
        <div class="fw-row">
          {on ? <button class="btn2 sm" onClick={F.stop}>Stop</button> : <button class="btn2 sm pri" disabled={!file || code || F.starting.value} onClick={() => void F.start(id)}>Start</button>}
          <button class="btn2 sm" disabled={!on} title="Power the chip off and on again" onClick={F.restart}>Reset</button>
          <span class="fw-state" role="status">{state}</span>
        </div>
        {!!clocks && hz !== null && (
          <div class="fw-row">
            <label title="The fuses set this on the real chip. Choose the clock your firmware was built for.">Clock <select class="input" disabled={!!on} value={hz} onChange={e => S.setParam(id, 'fclk', +e.currentTarget.value)}>
              {[...new Set([...clocks.map(m => m * 1e6), hz])].map(f => <option key={f} value={f}>{f / 1e6} MHz</option>)}
            </select></label>
          </div>
        )}
        {code && <p class="fw-warn">{id} also has a program in its Code tab, and that one drives the pins. Delete it there to run firmware.</p>}
        {F.error.value && <p class="fw-err" role="alert">{F.error.value}</p>}
        {st?.fault && <p class="fw-err" role="alert">{st.fault}</p>}
        {on && !S.running.value && <p class="fw-warn">The live view is paused, so the firmware does not see button presses. <button class="linkbtn" onClick={S.play}>Run it</button></p>}
        {st?.slow && <p class="fw-warn">This computer can't keep up with the chip, so the sound may stutter.</p>}
        {w?.mic && (
          <div class="fw-row">
            <label>{w.mic.id} hears <select class="input" value={F.source.value} onChange={e => F.setSource(e.currentTarget.value as 'mic')}>
              <option value="mic">this computer's microphone</option>
              <option value="tone">a 440 Hz test tone</option>
              <option value="silence">nothing</option>
            </select></label>
            <Meter v={F.level.value.mic} label="Microphone level" />
          </div>
        )}
        {F.micError.value && <p class="fw-err" role="alert">{F.micError.value}</p>}
        {w?.amp && (
          <div class="fw-row">
            <label>{w.amp.speaker ?? w.amp.id} plays at <input type="range" min={0} max={1} step={0.01} value={F.volume.value} onInput={e => F.setVolume(+e.currentTarget.value)} /></label>
            <Meter v={F.level.value.out} label="Speaker level" />
          </div>
        )}
        {F.hints.value.map(h => <p key={h} class="fw-warn">{h}</p>)}
        {!on && !!file && !!w?.mic && F.source.value === 'mic' && <p class="fw-note">Start turns on this computer's microphone. The sound stays on this computer. Use headphones if the circuit whistles.</p>}
      </div>
      {!!screens.length && <div class="fw-screens">{screens.map(s => <Screen key={s} id={s} />)}</div>}
      {model !== 'attiny85' && <Serial usb={model === 'esp32s3' || !model} />}
    </div>
  );
}
