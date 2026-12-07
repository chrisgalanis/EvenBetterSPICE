// Claude's answers as text blocks: paragraphs, lists, **bold** and `code`. Nothing else is read, and nothing becomes HTML.
export interface Span { kind: 'text' | 'b' | 'code'; text: string }
export interface Block { kind: 'p' | 'ul' | 'ol'; lines: Span[][] }

export function spans(s: string): Span[] {
  return s.split(/(\*\*[^*]+\*\*|`[^`]+`)/).filter(Boolean).map(t =>
    /^\*\*[^*]+\*\*$/.test(t) ? { kind: 'b', text: t.slice(2, -2) } : /^`[^`]+`$/.test(t) ? { kind: 'code', text: t.slice(1, -1) } : { kind: 'text', text: t });
}

export function blocks(text: string): Block[] {
  const out: Block[] = [];
  let fresh = true;
  for (const raw of text.split('\n')) {
    const line = raw.trim();
    if (!line) { fresh = true; continue; }
    const ul = /^[-*•]\s+(.*)$/.exec(line), ol = /^\d+[.)]\s+(.*)$/.exec(line);
    const kind = ul ? 'ul' : ol ? 'ol' : 'p', last = out[out.length - 1];
    const item = spans((ul ?? ol)?.[1] ?? line);
    // a list goes on over blank lines, a paragraph does not
    if (last?.kind === kind && (kind !== 'p' || !fresh)) last.lines.push(item); else out.push({ kind, lines: [item] });
    fresh = false;
  }
  return out;
}
