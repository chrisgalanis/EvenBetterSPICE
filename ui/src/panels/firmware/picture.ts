// The picture of a display as `firmware_sync` sends it, painted on a canvas.
export interface Picture {
  /** RGB565, low byte first, as base64 */
  pixels?: { w: number; h: number; turn: number; rgb565: string };
  text?: { on: boolean; codes: number[]; own: number[] };
}

/** RGB565 to RGBA bytes, dimmed to `light`. */
export function rgba(base64: string, light: number): Uint8ClampedArray<ArrayBuffer> {
  const b = atob(base64), out = new Uint8ClampedArray(b.length * 2);
  for (let i = 0, o = 0; i < b.length; i += 2, o += 4) {
    const c = b.charCodeAt(i) | b.charCodeAt(i + 1) << 8, r = c >> 11, g = c >> 5 & 63, bl = c & 31;
    out[o] = (r << 3 | r >> 2) * light; out[o + 1] = (g << 2 | g >> 4) * light; out[o + 2] = (bl << 3 | bl >> 2) * light; out[o + 3] = 255;
  }
  return out;
}

// a character cell is 5 by 8 dots with a gap of one
const DOT = 4, CELL = [6 * DOT, 9 * DOT], EDGE = 2 * DOT;

export function paint(c: HTMLCanvasElement, p: Picture, light: number) {
  const size = (w: number, h: number) => { if (c.width !== w || c.height !== h) { c.width = w; c.height = h; } };
  if (p.pixels) {
    const { w, h, rgb565 } = p.pixels;
    size(w, h);
    c.getContext('2d')!.putImageData(new ImageData(rgba(rgb565, light), w, h), 0, 0);
    return;
  }
  if (!p.text) return;
  size(16 * CELL[0] + 2 * EDGE, 2 * CELL[1] + 2 * EDGE);
  const x = c.getContext('2d')!;
  x.fillStyle = '#9dbb2f'; x.fillRect(0, 0, c.width, c.height);
  x.font = `600 ${7.5 * DOT}px 'JetBrains Mono', monospace`; x.textAlign = 'center'; x.textBaseline = 'middle';
  for (let k = 0; k < 32; k++) {
    const cx = EDGE + (k & 15) * CELL[0], cy = EDGE + (k >> 4) * CELL[1], code = p.text.codes[k];
    x.fillStyle = 'rgba(30, 45, 0, 0.07)'; x.fillRect(cx, cy, 5 * DOT, 8 * DOT);
    if (!p.text.on || light < 0.05) continue;
    x.fillStyle = '#1e2d00';
    if (code < 16) {
      for (let r = 0; r < 8; r++) for (let d = 0; d < 5; d++) if (p.text.own[(code & 7) * 8 + r] >> (4 - d) & 1) x.fillRect(cx + d * DOT, cy + r * DOT, DOT - 0.5, DOT - 0.5);
    } else {
      // the ROM of the common version: ASCII with a yen sign and arrows, a degree sign and a full block that sketches use
      const ch = ({ 0x5c: '¥', 0x7e: '→', 0x7f: '←', 0xdf: '°', 0xff: '█' } as Record<number, string>)[code] ?? (code > 32 && code < 126 ? String.fromCharCode(code) : code === 32 || code === 160 ? '' : '?');
      if (ch) x.fillText(ch, cx + 2.5 * DOT, cy + 4 * DOT + 1);
    }
  }
}
