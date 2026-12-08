// What Jarvis says aloud for an answer on the screen: no markdown, units as words, cut into sentences so that the first one
// can start while the next ones are made.
const PREFIX: Record<string, string> = { p: 'pico', n: 'nano', u: 'micro', 'µ': 'micro', 'μ': 'micro', m: 'milli', k: 'kilo', M: 'mega', G: 'giga' };
const UNIT: Record<string, [one: string, more: string]> = {
  V: ['volt', 'volts'], A: ['amp', 'amps'], W: ['watt', 'watts'], F: ['farad', 'farads'], H: ['henry', 'henries'], Hz: ['hertz', 'hertz'], s: ['second', 'seconds'],
  'Ω': ['ohm', 'ohms'], Wh: ['watt hour', 'watt hours'], Ah: ['amp hour', 'amp hours'],
};
const words = (n: string, p: string, u: string) => `${n} ${(PREFIX[p] ?? '') + UNIT[u][n === '1' ? 0 : 1]}`.replace('kiloohm', 'kilohm').replace('megaohm', 'megohm');

export function spoken(text: string): string[] {
  const t = text
    .replace(/\*\*|`/g, '').replace(/\u2126/g, 'Ω').replace(/[   ]/g, ' ').replace(/^\s*(?:[-*•]|\d+\.)\s+/gm, '')
    .replace(/[−–](?=\d)/g, (_, i: number, all: string) => (/[\d]\s?$/.test(all.slice(0, i)) ? ' to ' : 'minus '))
    .replace(/(\d+(?:[.,]\d+)?)\s?([pnuµμmkMG]?)(Hz|Wh|Ah|[VAWFHsΩ])(?![\w])/g, (_, n, p, u) => words(n, p, u))
    .replace(/(\d)\s?°C/g, '$1 degrees').replace(/(\d)\s?%/g, '$1 percent').replace(/(\d)\s?dB\b/g, '$1 decibels')
    .replace(/\s\/\s/g, ' divided by ').replace(/±\s?/g, 'plus or minus ').replace(/\s?≈\s?/g, ' about ').replace(/\s?[×]\s?/g, ' times ').replace(/\s?(→|->)\s?/g, ' to ').replace(/\s=\s/g, ' equals ').replace(/_/g, ' ');
  const out: string[] = [];
  for (const line of t.split(/\n+/)) for (const s of line.split(/(?<=[.!?])\s+/)) {
    // a very long sentence at its commas
    let rest = s.trim();
    while (rest.length > 300) {
      const i = rest.lastIndexOf(', ', 300), cut = i > 60 ? i + 1 : rest.lastIndexOf(' ', 300) > 0 ? rest.lastIndexOf(' ', 300) : 300;
      out.push(rest.slice(0, cut).trim()); rest = rest.slice(cut).trim();
    }
    if (/[\p{L}\p{N}]/u.test(rest)) out.push(/[.!?:;,]$/.test(rest) ? rest : rest + '.');
  }
  return out;
}
