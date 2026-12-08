// The floating windows over the schematic: a title bar to drag, a corner to resize, and the same panels the Classic layout docks.
import { AnalysisView } from '@/panels/analysis/AnalysisView';
import { analysisOut } from '@/panels/scope/popout';
import { DockBody, DockTools } from '@/panels/scope/Dock';
import { Inspector } from '@/panels/inspector/Inspector';
import { Library } from '@/panels/library/Library';
import { Measurements } from '@/panels/measurements/Measurements';
import { PanelBoundary } from '@/shell/ErrorBoundary';
import { Icon } from '@/shell/icons';
import { Workshop } from './Workshop';
import { WINDOWS, open, front, closeWindow, place, type Place, type WindowId } from './windows';

function Content({ id }: { id: WindowId }) {
  switch (id) {
    case 'analysis': return analysisOut.value ? <p class="jv-away">The analysis is in a window of its own.</p> : <div class="split-an"><AnalysisView /></div>;
    case 'inspector': return <div class="side"><section class="panel insp-panel"><Inspector /></section></div>;
    case 'measurements': return <div class="side"><Measurements /></div>;
    case 'library': return <Library />;
    case 'workshop': return <Workshop />;
    default: return <section class="scope"><div class="dock-body"><DockBody of={id} /></div></section>;
  }
}

/** Drag from a pointerdown: `move` gets the distance so far. */
function drag(e: PointerEvent, move: (dx: number, dy: number) => void) {
  if (e.button) return;
  const el = e.currentTarget as HTMLElement, x = e.clientX, y = e.clientY;
  el.setPointerCapture(e.pointerId);
  const on = (m: PointerEvent) => move(m.clientX - x, m.clientY - y);
  const off = () => { el.removeEventListener('pointermove', on); el.removeEventListener('pointerup', off); el.removeEventListener('pointercancel', off); };
  el.addEventListener('pointermove', on); el.addEventListener('pointerup', off); el.addEventListener('pointercancel', off);
  e.preventDefault();
}

function Win({ id, at, z }: { id: WindowId; at: Place; z: number }) {
  const t = WINDOWS[id].title;
  const nudge = (e: KeyboardEvent) => {
    const d = { ArrowLeft: [-16, 0], ArrowRight: [16, 0], ArrowUp: [0, -16], ArrowDown: [0, 16] }[e.key];
    if (!d || e.target !== e.currentTarget) return;
    e.preventDefault(); e.stopPropagation();
    place(id, e.shiftKey ? { ...at, w: at.w + d[0], h: at.h + d[1] } : { ...at, x: at.x + d[0], y: at.y + d[1] });
  };
  return (
    <section class={`jv-win jv-hud jv-w-${id}`} aria-label={t} style={{ left: at.x + 'px', top: at.y + 'px', width: at.w + 'px', height: at.h + 'px', zIndex: z }} onPointerDownCapture={() => front(id)}>
      <header tabIndex={0} aria-label={`${t}: arrow keys move the window, with Shift they resize it`} onKeyDown={nudge} onPointerDown={e => { if (!(e.target as HTMLElement).closest('button')) drag(e, (dx, dy) => place(id, { ...at, x: at.x + dx, y: at.y + dy })); }}>
        <b>{t}</b>
        {!['analysis', 'inspector', 'measurements', 'library', 'workshop'].includes(id) && <DockTools of={id as 'scope'} />}
        <button class="jv-x" title={`Close (or say "close the ${t.toLowerCase()}")`} aria-label={`Close ${t}`} onClick={() => closeWindow(id)}><Icon name="close" size={14} /></button>
      </header>
      <div class="jv-in"><PanelBoundary name={id} label={t}><Content id={id} /></PanelBoundary></div>
      <i class="jv-size" aria-hidden="true" onPointerDown={e => drag(e, (dx, dy) => place(id, { ...at, w: at.w + dx, h: at.h + dy }))} />
    </section>
  );
}

// rendered in one fixed order, so that bringing a window to the front does not move (and restart) what is in it
export function Windows() {
  const l = open.value;
  return <>{[...l].sort((a, b) => (a.id < b.id ? -1 : 1)).map(w => <Win key={w.id} id={w.id} at={w.at} z={10 + l.indexOf(w)} />)}</>;
}
