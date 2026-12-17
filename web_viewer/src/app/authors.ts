// Registered committers: the `[[authors]]` entries of `atrain/atrain.toml`.
// The committer dimension is strictly registered-only — shard author hashes
// without a manifest entry are excluded everywhere (and `atrain doctor`
// warns about them). The viewer only ever sees the raw toml text, so this
// is a deliberately small line-oriented parser for the author blocks.
export interface AuthorEntry {
  name: string;
  email: string;
  hash: string;
}

/** Display label per the committer plan: `name <email> (hash7)`. */
export function authorLabel(a: AuthorEntry): string {
  return `${a.name} <${a.email}> (${a.hash.slice(0, 7)})`;
}

/** Parse `[[authors]]` blocks out of raw atrain.toml text (null-safe). */
export function parseAuthors(toml: string | null | undefined): AuthorEntry[] {
  if (!toml) return [];
  const out: AuthorEntry[] = [];
  let current: AuthorEntry | null = null;
  const flush = () => {
    if (current && current.hash) out.push(current);
    current = null;
  };
  for (const raw of toml.split('\n')) {
    const line = raw.trim();
    if (line.startsWith('#') || line === '') continue;
    if (line === '[[authors]]') {
      flush();
      current = { name: '', email: '', hash: '' };
      continue;
    }
    // Any other table header ends the current author block.
    if (line.startsWith('[')) {
      flush();
      continue;
    }
    if (!current) continue;
    const eq = line.indexOf('=');
    if (eq < 0) continue;
    const key = line.slice(0, eq).trim();
    const value = line.slice(eq + 1).trim().replace(/^"|"$/g, '');
    if (key === 'name') current.name = value;
    else if (key === 'email') current.email = value;
    else if (key === 'hash') current.hash = value;
  }
  flush();
  return out;
}