// What Jarvis says aloud: no markdown, units as words, names as people say them, and a pause after every piece. The voices
// themselves pause for only 0.1 to 0.2 s between sentences, which sounds rushed, so the pauses are made here.
const PREFIX: Record<string, string> = { p: 'pico', n: 'nano', u: 'micro', 'µ': 'micro', 'μ': 'micro', m: 'milli', k: 'kilo', M: 'mega', G: 'giga' };
const UNIT: Record<string, [one: string, more: string]> = {
  V: ['volt', 'volts'], A: ['amp', 'amps'], W: ['watt', 'watts'], F: ['farad', 'farads'], H: ['henry', 'henries'], Hz: ['hertz', 'hertz'], s: ['second', 'seconds'],
  'Ω': ['ohm', 'ohms'], Wh: ['watt hour', 'watt hours'], Ah: ['amp hour', 'amp hours'],
};
const words = (n: string, p: string, u: string) => `${n} ${(PREFIX[p] ?? '') + UNIT[u][n === '1' ? 0 : 1]}`.replace('kiloohm', 'kilohm').replace('megaohm', 'megohm');

const digits = (d: string) => d.split('').join(' ');

/** Pauses in seconds: a comma between two long clauses, a sentence, a paragraph or list item. */
export const PAUSE = { clause: 0.14, sentence: 0.34, paragraph: 0.55 };
export interface Piece { text: string; pause: number }
/** A clause this short is not worth a breath. */
const CLAUSE = 28, LONGEST = 300;

function readable(text: string): string {
  return text
    .replace(/\*\*|`/g, '').replace(/\u2126/g, 'Ω').replace(/[\u00a0\u202f\u2009]/g, ' ').replace(/^\s*(?:[-*•]|\d+\.)\s+/gm, '')
    .replace(/\be\.g\.,?/g, 'for example').replace(/\bi\.e\.,?/g, 'that is').replace(/\betc\./g, 'and so on').replace(/\bvs\./g, 'versus')
    .replace(/[−–](?=\d)/g, (_, i: number, all: string) => (/\d\s?$/.test(all.slice(0, i)) ? ' to ' : 'minus '))
    .replace(/(\d+(?:[.,]\d+)?)\s?([pnuµμmkMG]?)(Hz|Wh|Ah|[VAWFHsΩ])(?![\w])/g, (_, n, p, u) => words(n, p, u))
    .replace(/(\d)\s?°C/g, '$1 degrees').replace(/(\d)\s?%/g, '$1 percent').replace(/(\d)\s?dB\b/g, '$1 decibels')
    // part numbers digit by digit: LM317, NE555, 2N3904, a 555
    .replace(/\b(\d?)([A-Z]{1,4})(\d{3,5})([A-Z]{0,2})\b/g, (_, a, b, c, d) => [a, b.split('').join(' '), digits(c), d.split('').join(' ')].filter(Boolean).join(' '))
    .replace(/\b555\b/g, '5 5 5').replace(/\bLED(s?)\b/g, 'L E D$1').replace(/\bGND\b/g, 'ground')
    .replace(/\s\/\s/g, ' divided by ').replace(/±\s?/g, 'plus or minus ').replace(/\s?≈\s?/g, ' about ').replace(/\s?×\s?/g, ' times ').replace(/\s?(→|->)\s?/g, ' to ').replace(/\s=\s/g, ' equals ')
    // asides and dashes are heard as commas
    .replace(/\s*\(([^()]*)\)(?=\s*[.,;:!?])/g, ', $1').replace(/\s*\(([^()]*)\)/g, ', $1,').replace(/\s+[-–—]\s+|—/g, ', ').replace(/_/g, ' ');
}

/** A sentence at the commas between long clauses. The comma stays, so that the voice does not fall as at an end. */
function clauses(s: string): string[] {
  const out: string[] = [];
  let from = 0;
  for (const m of s.matchAll(/[,;:]\s+/g)) {
    const end = m.index + 1;
    if (end - from >= CLAUSE && s.length - end >= CLAUSE) { out.push(s.slice(from, end).replace(/[;:]$/, ',')); from = end + m[0].length - 1; }
  }
  return [...out, s.slice(from)].flatMap(c => {
    const l: string[] = [];
    while (c.length > LONGEST) { const i = c.lastIndexOf(' ', LONGEST), cut = i > 0 ? i : LONGEST; l.push(c.slice(0, cut)); c = c.slice(cut).trim(); }
    return [...l, c];
  });
}

export function spoken(text: string): Piece[] {
  const out: Piece[] = [];
  for (const line of readable(text).split(/\n+/)) {
    for (const s of line.split(/(?<=[.!?])\s+/)) {
      if (!/[\p{L}\p{N}]/u.test(s)) continue;
      for (const c of clauses(s.trim())) out.push({ text: c, pause: PAUSE.clause });
      const last = out[out.length - 1];
      last.pause = PAUSE.sentence;
      if (!/[.!?]$/.test(last.text)) last.text = last.text.replace(/[,;:]$/, '') + '.';
    }
    if (out.length) out[out.length - 1].pause = PAUSE.paragraph;
  }
  return out;
}
