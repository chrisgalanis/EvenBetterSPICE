// The live view's "New" look (View > Live look): voltage colours on one absolute scale and current dots whose size
// and brightness carry the amount. Pure functions, shared by the Canvas2D layer, the GPU layer and the tests.
// The "Classic" look is the editor's own code and does not use this file.

export type LiveLook = 'classic' | 'new';

/* ------------------------------------------------------------ voltage colours ("round four" scale)
 * A port of the reference generator (design-previews/voltage-scale): one continuous path per sign in OKLCH,
 * lightness falls with |V| so a lighter wire always means a smaller voltage. Positive: pale yellow at 1 mV, lime,
 * the app green #22C55E exactly at 48 V, teal, the blue #3B82F6 at 100 V, deeper blue to 1 kV. Negative: pale rose,
 * the red #EF4444 at -48 V, crimson, purple at -100 V, deeper to -1 kV. Out of gamut lowers chroma only. The light
 * theme squeezes lightness into a darker range and darkens further until each colour has 3:1 on #FAFAFA. */

const hx = (h: string) => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16) / 255);
const lin = (c: number) => c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
const gam = (c: number) => c <= 0.0031308 ? 12.92 * c : 1.055 * Math.pow(c, 1 / 2.4) - 0.055;
const DEG = Math.PI / 180;
/** Python's round(): half to even (the reference page is made in Python) */
function pyRound(x: number): number { const r = Math.round(x); return Math.abs(x % 1) === 0.5 && r % 2 !== 0 ? r - 1 : r; }
const pyMod = (a: number, m: number) => ((a % m) + m) % m;

export function oklab(h: string): number[] {
  const [r, g, b] = hx(h).map(lin);
  const l = Math.pow(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b, 1 / 3);
  const m = Math.pow(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b, 1 / 3);
  const s = Math.pow(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b, 1 / 3);
  return [0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s, 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s];
}
function oklch(h: string): number[] { const [L, a, b] = oklab(h); return [L, Math.hypot(a, b), pyMod(Math.atan2(b, a) * (180 / Math.PI), 360)]; }
function rgbOf(L: number, C: number, H: number): number[] {
  const a = C * Math.cos(H * DEG), b = C * Math.sin(H * DEG);
  const l = Math.pow(L + 0.3963377774 * a + 0.2158037573 * b, 3), m = Math.pow(L - 0.1055613458 * a - 0.0638541728 * b, 3);
  const s = Math.pow(L - 0.0894841775 * a - 1.2914855480 * b, 3);
  return [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s];
}
/** OKLCH to [r, g, b] 0..255; out of gamut lowers chroma, never lightness or hue */
function lch(L: number, C: number, H: number): number[] {
  while (C > 0 && rgbOf(L, C, H).some(c => c < -1e-4 || c > 1 + 1e-4)) C -= 0.002;
  return rgbOf(L, Math.max(C, 0), H).map(c => pyRound(Math.max(0, Math.min(1, gam(Math.max(0, c)))) * 255));
}
const lum8 = (c: number[]) => { const [r, g, b] = c.map(v => lin(v / 255)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
/** WCAG contrast of two [r, g, b] 0..255 colours */
export function contrast(p: number[], q: number[]): number { const x = lum8(p), y = lum8(q); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); }
export const LIGHT_CANVAS = [250, 250, 250];
/** the canvas the light-branch colours are tuned against: the light theme's #FAFAFA, or the Gray theme's darker canvas
 *  (0.8.2). setLightCanvas() is called with the canvas of the theme in use; the light tables are rebuilt when it changes. */
let lightCanvas = LIGHT_CANVAS;

const GREEN = oklch('#22C55E'), YELLOW = oklch('#FFE14D'), BLUE = oklch('#3B82F6'), RED = oklch('#EF4444');
const lg = Math.log10;
type Knot = [number, number, number, number]; // log10|V|, L, C, hue
/** the reference paths, copied from the generator */
export const POS: Knot[] = [[lg(1e-3), 0.92, 0.165, YELLOW[2]], [lg(1), 0.80, 0.19, 125], [lg(48), GREEN[0], GREEN[1], GREEN[2]],
  [lg(70), 0.665, 0.15, 205], [lg(100), BLUE[0], BLUE[1], BLUE[2]], [lg(1000), 0.47, 0.20, 266]];
export const NEG: Knot[] = [[lg(1e-3), 0.91, 0.085, 12], [lg(1), 0.76, 0.17, 20], [lg(48), RED[0], RED[1], RED[2]],
  [lg(70), 0.585, 0.24, 0], [lg(100), 0.55, 0.25, 322 - 360], [lg(1000), 0.44, 0.20, 315 - 360]];
/** The Jarvis layout's paths: cyan for positive, the orange of its alerts for negative. The voltages of the knots are the same. */
const at = (path: Knot[], lch: [number, number, number][]): Knot[] => path.map((k, i) => [k[0], ...lch[i]]);
const HUD_POS = at(POS, [[0.95, 0.05, 200], [0.88, 0.12, 205], [0.80, 0.14, 215], [0.75, 0.15, 225], [0.70, 0.16, 238], [0.58, 0.19, 258]]);
const HUD_NEG = at(NEG, [[0.94, 0.05, 80], [0.84, 0.14, 72], [0.74, 0.17, 58], [0.70, 0.18, 48], [0.66, 0.19, 40], [0.56, 0.20, 30]]);
const HUD_ZERO = [62, 112, 124];
let hud = false;
/** Draw the dark voltage colours in the Jarvis palette (or back in the usual one). */
export function setHudColours(on: boolean) {
  if (on === hud) return;
  hud = on;
  luts[0] = luts[1] = null;
}
function interp(path: Knot[], k: number, x: number): number {
  if (x <= path[0][0]) return path[0][k];
  for (let i = 0; i + 1 < path.length; i++) {
    const x0 = path[i][0], x1 = path[i + 1][0];
    if (x <= x1) return path[i][k] + (path[i + 1][k] - path[i][k]) * (x - x0) / (x1 - x0);
  }
  return path[path.length - 1][k];
}
/** exact colour at x = log10|V| (clamped to 1 mV .. 1 kV), [r, g, b] 0..255 */
function colourAt(x: number, positive: boolean, light: boolean): number[] {
  const own = hud && !light, path = positive ? (own ? HUD_POS : POS) : own ? HUD_NEG : NEG;
  let L = interp(path, 1, x);
  const C = interp(path, 2, x), H = pyMod(interp(path, 3, x), 360);
  if (!light) return lch(L, C, H);
  L = 0.34 + (L - 0.44) * (0.62 - 0.34) / (0.92 - 0.44);
  let c = lch(L, C, H);
  while (contrast(c, lightCanvas) < 3.0 && L > 0.2) { L -= 0.005; c = lch(L, C, H); }
  return c;
}
/** exact colour of a node voltage (no table), [r, g, b] 0..255; |V| below 1 mV takes the 1 mV colour */
export function voltRgbExact(v: number, light = false): number[] {
  return colourAt(lg(Math.max(Math.abs(v), 1e-3)), v > 0, light);
}

/* lookup table: knots of the paths sit exactly on entries (so 48 V and 100 V are exact), LUT_DENSITY entries per
 * decade in between, four times that in the short 48-70 V and 70-100 V spans where the hue turns fastest (the table
 * is within one 8-bit step of the exact colour almost everywhere). Built lazily, about 4 ms per sign and theme. */
export const LUT_DENSITY = 256;
const KX = POS.map(p => p[0]);
const SEG_N = KX.slice(1).map((x, i) => { const d = x - KX[i]; return Math.max(64, Math.ceil(d * LUT_DENSITY * (d < 0.5 ? 4 : 1))); });
const SEG_OFF = SEG_N.reduce<number[]>((a, n) => (a.push(a[a.length - 1] + n), a), [0]);
export const LUT_SIZE = SEG_OFF[SEG_OFF.length - 1] + 1;
/** log10|V| of each table entry */
export const LUT_X: number[] = (() => {
  const xs: number[] = [];
  SEG_N.forEach((n, k) => { for (let j = 0; j < n; j++) xs.push(KX[k] + (KX[k + 1] - KX[k]) * j / n); });
  xs.push(KX[KX.length - 1]);
  return xs;
})();
/** packed 0xRRGGBB per entry: [dark pos, dark neg, light pos, light neg] */
const luts: (Int32Array | null)[] = [null, null, null, null];
function lut(positive: boolean, light: boolean): Int32Array {
  const k = (light ? 2 : 0) + (positive ? 0 : 1);
  let t = luts[k];
  if (!t) {
    t = new Int32Array(LUT_SIZE);
    for (let i = 0; i < LUT_SIZE; i++) { const c = colourAt(LUT_X[i], positive, light); t[i] = (c[0] << 16) | (c[1] << 8) | c[2]; }
    luts[k] = t;
  }
  return t;
}
/** table index of x = log10|V| (nearest entry) */
export function lutIndex(x: number): number {
  if (!(x > KX[0])) return 0;
  for (let k = 0; k < SEG_N.length; k++) {
    if (x <= KX[k + 1]) return SEG_OFF[k] + Math.round((x - KX[k]) / (KX[k + 1] - KX[k]) * SEG_N[k]);
  }
  return LUT_SIZE - 1;
}
/** the neutral grey at 0 V (the default theme greys, as on the reference page) */
export const ZERO_DARK = [122, 122, 122], ZERO_LIGHT = [154, 154, 154];
let zeroLight = ZERO_LIGHT;
/** Tune the light-branch voltage colours and the 0 V grey to this canvas colour [r, g, b]. The 0 V grey keeps the
 *  contrast it has on #FAFAFA (#9A9A9A, a quiet neutral): on a darker canvas it is darkened to match. */
export function setLightCanvas(canvas: number[]) {
  if (canvas.length < 3 || canvas.every((v, i) => v === lightCanvas[i])) return;
  lightCanvas = canvas.slice(0, 3);
  luts[2] = luts[3] = null;
  const want = contrast(ZERO_LIGHT, LIGHT_CANVAS);
  let g = ZERO_LIGHT[0];
  while (g > 60 && contrast([g, g, g], lightCanvas) < want) g--;
  zeroLight = [g, g, g];
}
/** the neutral grey at 0 V for this base (dark or light) */
export const zeroFor = (light: boolean) => (light ? zeroLight : hud ? HUD_ZERO : ZERO_DARK);
/** below this |V| the wire blends from the neutral grey (0 V) to the 1 mV colour, linear in |V| */
export const V_FLOOR = 1e-3;
const BLEND_STEPS = 64;
/** Colour of a node voltage for the New look, packed 0xRRGGBB. `zero` is the theme's neutral grey [r, g, b]
 *  (the colour at exactly 0 V); non-finite voltages are the caller's (unknown) case. */
export function voltPacked(v: number, light: boolean, zero: number[]): number {
  const a = Math.abs(v);
  if (a >= V_FLOOR) return lut(v > 0, light)[lutIndex(lg(a))];
  const t = Math.round(a / V_FLOOR * BLEND_STEPS) / BLEND_STEPS;
  const p = lut(v > 0, light)[0], c1 = [(p >> 16) & 255, (p >> 8) & 255, p & 255];
  const c = [0, 1, 2].map(i => Math.round(zero[i] + (c1[i] - zero[i]) * t));
  return (c[0] << 16) | (c[1] << 8) | c[2];
}
export const unpack = (p: number) => [(p >> 16) & 255, (p >> 8) & 255, p & 255];
export const packedCss = (p: number) => '#' + p.toString(16).padStart(6, '0');

/* ------------------------------------------------------------ current dots
 * Size and brightness carry the amount: a small faint dot at 1 uA up to a long bright dash at 20 A (log scale).
 * Speed stays nearly even and only gets clearly faster from about 1 A. A dot never moves more than DOT_CAP per frame
 * (0.4 of the spacing), so a fast current never looks like it runs backwards. */
export const DOT_SPACING = 28;              // px between dots along a wire (constant: a change of current never shifts them)
export const DOT_CAP = 0.4 * DOT_SPACING;   // px per frame at most
export const I_MIN = 1e-9;                  // no dots below this (as Classic)
export const I_LO = 1e-6, I_HI = 20;        // smallest and largest look
export const DOT_BINS = 8;                  // the canvas draws the dots in this many size / brightness bins
const I_DECADES = lg(I_HI / I_LO);
export const SPEED_BASE = 50;               // px/s at 1 uA and below (speed multiplier 1)
export const SPEED_TILT = 0.03;             // gentle rise per decade below 1 A (1.5x from 1 uA to 1 A)
export const I_FAST = 1;                    // above about this current the dots get clearly faster
export const FAST_POW = 0.7;

/** 0 at 1 uA and below, 1 at 20 A and above, linear in decades */
export function dotLevel(i: number): number {
  const a = Math.abs(i);
  if (!(a > 0)) return 0;
  return Math.max(0, Math.min(1, lg(a / I_LO) / I_DECADES));
}
export interface DotShape { length: number; width: number; alpha: number }
/** dash length (px, a round dot at level 0), stroke width (px) and opacity for a level 0..1 */
export function dotShape(level: number): DotShape {
  return { length: 3.4 + 10.6 * level, width: 3.4, alpha: 0.45 + 0.55 * level };
}
/** bin 0..DOT_BINS-1 of a current, and the level each bin is drawn at */
export function dotBin(i: number): number { return Math.round(dotLevel(i) * (DOT_BINS - 1)); }
export const binLevel = (b: number) => b / (DOT_BINS - 1);
/** dot speed in px/s at speed multiplier 1 (before the per-frame cap) */
export function dotSpeed(i: number): number {
  const a = Math.abs(i);
  if (!(a > 0) || !isFinite(a)) return 0;
  const dec = Math.max(0, lg(a / I_LO));
  return SPEED_BASE * Math.pow(10, SPEED_TILT * Math.min(dec, 6)) * Math.sqrt(1 + Math.pow(a / I_FAST, 2 * FAST_POW));
}
/** signed movement along the wire for one frame of dt seconds with speed multiplier m, capped at DOT_CAP */
export function dotStep(i: number, dt: number, m: number): number {
  if (!i || !isFinite(i)) return 0;
  return Math.sign(i) * Math.min(DOT_CAP, dotSpeed(i) * m * dt);
}
/** dot core and outline colours: [core, outline] */
export const DOT_INK_DARK = ['#FFFFFF', '#0B0B0B'], DOT_INK_LIGHT = ['#1A1A1A', '#FFFFFF'];
