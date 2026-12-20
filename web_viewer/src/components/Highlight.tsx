// Case-insensitive substring highlighting for the in-message find box:
// `highlightText` splits a string and wraps matches in <mark>, so it can be
// dropped inside any <pre>/text node without breaking whitespace layout.
import type { ReactNode } from 'react';

const MARK_CLASS = 'rounded-sm bg-amber-300/70 px-0.5 text-inherit dark:bg-amber-400/50';

export function highlightText(text: string, query: string): ReactNode {
  const needle = query.trim().toLowerCase();
  if (!needle) return text;
  const lower = text.toLowerCase();
  const nodes: ReactNode[] = [];
  let i = 0;
  for (let key = 0; ; ) {
    const at = lower.indexOf(needle, i);
    if (at < 0) {
      if (i < text.length) nodes.push(text.slice(i));
      break;
    }
    if (at > i) nodes.push(text.slice(i, at));
    nodes.push(
      <mark key={key++} className={MARK_CLASS}>
        {text.slice(at, at + needle.length)}
      </mark>,
    );
    i = at + needle.length;
  }
  return nodes;
}

/** Number of case-insensitive occurrences of `query` in `text`. */
export function countOccurrences(text: string, query: string): number {
  const needle = query.trim().toLowerCase();
  if (!needle) return 0;
  const lower = text.toLowerCase();
  let n = 0;
  let i = lower.indexOf(needle);
  while (i >= 0) {
    n += 1;
    i = lower.indexOf(needle, i + needle.length);
  }
  return n;
}