import { Fragment } from 'react';

/**
 * Render an FTS5 `snippet()` string where matches are wrapped in `[...]`.
 * Escape sequences are not produced by SQLite, so the markers are literal.
 */
export function HighlightSnippet({ text }: { text: string }) {
  const parts: React.ReactNode[] = [];
  let i = 0;
  let key = 0;
  while (i < text.length) {
    const start = text.indexOf('[', i);
    const end = start >= 0 ? text.indexOf(']', start + 1) : -1;
    if (start < 0 || end < 0) {
      parts.push(<Fragment key={key++}>{text.slice(i)}</Fragment>);
      break;
    }
    if (start > i) parts.push(<Fragment key={key++}>{text.slice(i, start)}</Fragment>);
    parts.push(<mark key={key++}>{text.slice(start + 1, end)}</mark>);
    i = end + 1;
  }
  return <span>{parts}</span>;
}
