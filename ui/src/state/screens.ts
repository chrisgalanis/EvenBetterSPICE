// Pictures of displays that running firmware draws on: made by panels/firmware, drawn on the schematic by the editor.
export interface LiveScreen {
  picture: HTMLCanvasElement;
  /** a finger at a point of the picture, null when it is lifted; missing on a display without touch */
  touch?: (at: [number, number] | null) => void;
}
/** By part id of the sheet on screen. */
export const liveScreens = new Map<string, LiveScreen>();
/** Counts up with every new picture, so the canvas knows it has to draw. */
export const screenClock = { n: 0 };

/** A place on the shown picture (0 to 1 each way) in its pixels, kept inside. */
export const pointOn = (c: { width: number; height: number }, u: number, v: number): [number, number] =>
  [Math.max(0, Math.min(c.width - 1, Math.floor(u * c.width))), Math.max(0, Math.min(c.height - 1, Math.floor(v * c.height)))];

type Rect = [number, number, number, number];
const hits = (a: Rect, b: Rect) => a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1];

/** Room for a picture inside a symbol, in its grid units: a wide body with pins on the left only, like the touch module's. */
export function glassOf(sym: { body: Rect; pins: { side?: string }[] }): Rect | null {
  const [x0, y0, x1, y1] = sym.body;
  return x1 - x0 >= 16 && y1 - y0 >= 16 && sym.pins.every(p => p.side === 'l') ? [x0 + 5, y0 + 2, x1 - 1, y1 - 1] : null;
}

/** Where a picture goes on the schematic: in the free `glass` of its symbol, else beside the part on the first side (above,
 *  below, right, left) with room. All in world px. */
export function screenRect(w: number, h: number, body: Rect, glass: Rect | null, taken: Rect[]): Rect {
  const fit = (bw: number, bh: number): [number, number] => { const k = Math.min(bw / w, bh / h); return [w * k, h * k]; };
  if (glass) {
    const [pw, ph] = fit(glass[2] - glass[0], glass[3] - glass[1]), x = (glass[0] + glass[2] - pw) / 2, y = (glass[1] + glass[3] - ph) / 2;
    return [x, y, x + pw, y + ph];
  }
  const [pw, ph] = fit(240, w > h ? 180 : 240), cx = (body[0] + body[2]) / 2, cy = (body[1] + body[3]) / 2;
  // clear of the pins: they are up to two grid units long
  const away = 50;
  const sides: Rect[] = [
    [cx - pw / 2, body[1] - away - ph, cx + pw / 2, body[1] - away], [cx - pw / 2, body[3] + away, cx + pw / 2, body[3] + away + ph],
    [body[2] + away, cy - ph / 2, body[2] + away + pw, cy + ph / 2], [body[0] - away - pw, cy - ph / 2, body[0] - away, cy + ph / 2],
  ];
  return sides.find(s => !taken.some(t => hits(s, t))) ?? sides[0];
}
