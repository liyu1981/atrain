// Link maps localised into the archive SQLite database (same pattern as the
// shard tables): fetch the generated JSONL maps once, store them as tables,
// and let every view query rows instead of re-parsing JSONL per render.
//
// Schema mirrors crates/atrain-core/src/links.rs (link_commits /
// link_messages / link_mentions) so one mental model covers CLI, TUI and
// viewer. `links_meta` remembers what was ingested so repeated loads skip
// the write path.
import { withTransaction, type MemoryDatabase } from './sqlite';
import { parseJsonl } from '../hosts';

const SCHEMA = `
CREATE TABLE IF NOT EXISTS link_commits (
  sha TEXT PRIMARY KEY,
  subject TEXT NOT NULL DEFAULT '',
  date TEXT,
  parents TEXT NOT NULL DEFAULT '[]',
  messages TEXT NOT NULL DEFAULT '[]',
  committer TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS link_messages (
  session TEXT NOT NULL DEFAULT '',
  id TEXT NOT NULL,
  ts INTEGER,
  PRIMARY KEY (session, id)
);
CREATE TABLE IF NOT EXISTS link_mentions (
  session TEXT NOT NULL DEFAULT '',
  message_id TEXT NOT NULL,
  commit_sha TEXT,
  token TEXT NOT NULL DEFAULT '',
  form TEXT NOT NULL DEFAULT 'short',
  kind TEXT NOT NULL DEFAULT 'text'
);
CREATE INDEX IF NOT EXISTS link_mentions_sha ON link_mentions(commit_sha);
CREATE INDEX IF NOT EXISTS link_mentions_msg ON link_mentions(session, message_id);
CREATE TABLE IF NOT EXISTS links_meta (
  k TEXT PRIMARY KEY,
  commits INTEGER NOT NULL,
  messages INTEGER NOT NULL
);
`;

export interface LinkMentionRow {
  token: string;
  form: string;
  sha: string | null;
  kind: string;
}

export interface LinkMessageRef {
  session_id: string;
  message_id: string;
}

/** Commit row shaped like linksGraph's RawCommitLine. */
export interface LinkCommitRow {
  sha: string;
  subject: string;
  date?: string;
  parents: string[];
  messages: Array<LinkMessageRef | string>;
}

/** Mentioning-message row shaped like linksGraph's RawMessageLine. */
export interface LinkMessageRow {
  message_id: string;
  session_id?: string;
  mentions: LinkMentionRow[];
}

interface RawCommit {
  sha?: string;
  subject?: string;
  date?: string;
  parents?: string[];
  messages?: Array<LinkMessageRef | string>;
  committer?: string;
}
interface RawMessage {
  message_id?: string;
  session_id?: string;
  ts?: number;
  mentions?: LinkMentionRow[];
}

/**
 * Store the fetched maps as tables (delete + insert in one transaction) and
 * record what was ingested in `links_meta`. When the stored row counts match
 * the incoming ones the write is skipped: OPFS keeps the tables between
 * sessions, so a reload normally only reads.
 */
export async function ingestLinks(
  db: MemoryDatabase,
  commitText: string | null,
  messageText: string | null,
  metaKey: string,
): Promise<void> {
  await db.exec(SCHEMA);
  const messageKeyColumns = await db.query<{ name: string; pk: number }>(
    'PRAGMA table_info(link_messages)',
  );
  if (
    messageKeyColumns.length > 0 &&
    !(
      messageKeyColumns.some((c) => c.name === 'session' && c.pk === 1) &&
      messageKeyColumns.some((c) => c.name === 'id' && c.pk === 2)
    )
  ) {
    await db.exec('DROP TABLE IF EXISTS link_mentions; DROP TABLE IF EXISTS link_messages; DROP TABLE IF EXISTS links_meta;');
    await db.exec(SCHEMA);
  }
  // Existing OPFS databases predate committer-aware filtering.
  const columns = await db.query<{ name: string }>('PRAGMA table_info(link_commits)');
  if (!columns.some((column) => column.name === 'committer')) {
    await db.exec("ALTER TABLE link_commits ADD COLUMN committer TEXT NOT NULL DEFAULT ''");
  }
  const commitRows = parseJsonl<RawCommit>(commitText ?? '');
  const messageRows = parseJsonl<RawMessage>(messageText ?? '');
  const meta = await db.query<{ commits: number; messages: number }>(
    'SELECT commits, messages FROM links_meta WHERE k = ?',
    [metaKey],
  );
  if (
    meta.length > 0 &&
    meta[0].commits === commitRows.length &&
    meta[0].messages === messageRows.length
  ) {
    return;
  }
  await withTransaction(db, async () => {
    await db.exec('DELETE FROM link_mentions');
    await db.exec('DELETE FROM link_messages');
    await db.exec('DELETE FROM link_commits');
    const insCommit = await db.prepare(
      'INSERT OR REPLACE INTO link_commits (sha, subject, date, parents, messages, committer) VALUES (?, ?, ?, ?, ?, ?)',
    );
    for (const c of commitRows) {
      if (typeof c.sha !== 'string') continue;
      await insCommit.query([
        c.sha,
        c.subject ?? '',
        c.date ?? null,
        JSON.stringify(c.parents ?? []),
        JSON.stringify(c.messages ?? []),
        c.committer ?? '',
      ]);
    }
    const insMessage = await db.prepare(
      'INSERT OR REPLACE INTO link_messages (id, session, ts) VALUES (?, ?, ?)',
    );
    const insMention = await db.prepare(
      'INSERT INTO link_mentions (session, message_id, commit_sha, token, form, kind) VALUES (?, ?, ?, ?, ?, ?)',
    );
    for (const m of messageRows) {
      if (typeof m.message_id !== 'string') continue;
      await insMessage.query([m.message_id, m.session_id ?? '', m.ts ?? null]);
      for (const x of m.mentions ?? []) {
        await insMention.query([
          m.session_id ?? '',
          m.message_id,
          x.sha ?? null,
          x.token ?? '',
          x.form ?? 'short',
          x.kind ?? 'text',
        ]);
      }
    }
    await db.run('INSERT OR REPLACE INTO links_meta (k, commits, messages) VALUES (?, ?, ?)', [
      metaKey,
      commitRows.length,
      messageRows.length,
    ]);
  });
}

/** Commit rows (parents/messages decoded from their JSON columns). */
export async function linkCommitRows(db: MemoryDatabase): Promise<LinkCommitRow[]> {
  const rows = await db.query<{
    sha: string;
    subject: string;
    date: string | null;
    parents: string;
    messages: string;
  }>('SELECT sha, subject, date, parents, messages FROM link_commits');
  return rows.map((r) => ({
    sha: r.sha,
    subject: r.subject,
    date: r.date ?? undefined,
    parents: safeJsonArray(r.parents),
    messages: safeJsonMessages(r.messages),
  }));
}

/** Mentioning-message rows with their mentions grouped in. */
export async function linkMessageRows(db: MemoryDatabase): Promise<LinkMessageRow[]> {
  const msgs = await db.query<{ id: string; session: string; ts: number | null }>(
    'SELECT id, session, ts FROM link_messages',
  );
  const mentions = await db.query<{
    session: string;
    message_id: string;
    token: string;
    form: string;
    sha: string | null;
    kind: string;
  }>('SELECT session, message_id, token, form, commit_sha AS sha, kind FROM link_mentions ORDER BY session, message_id, token');
  const byMessage = new Map<string, LinkMentionRow[]>();
  for (const m of mentions) {
    const key = `${m.session}\0${m.message_id}`;
    const list = byMessage.get(key) ?? [];
    list.push({ token: m.token, form: m.form, sha: m.sha, kind: m.kind });
    byMessage.set(key, list);
  }
  return msgs.map((m) => ({
    message_id: m.id,
    session_id: m.session || undefined,
    mentions: byMessage.get(`${m.session}\0${m.id}`) ?? [],
  }));
}

function safeJsonArray(raw: string): string[] {
  try {
    const v: unknown = JSON.parse(raw);
    return Array.isArray(v) ? (v.filter((x): x is string => typeof x === 'string')) : [];
  } catch {
    return [];
  }
}

function safeJsonMessages(raw: string): Array<LinkMessageRef | string> {
  try {
    const value: unknown = JSON.parse(raw);
    if (!Array.isArray(value)) return [];
    return value.filter(
      (item): item is LinkMessageRef | string =>
        typeof item === 'string' ||
        (typeof item === 'object' &&
          item !== null &&
          typeof (item as LinkMessageRef).session_id === 'string' &&
          typeof (item as LinkMessageRef).message_id === 'string'),
    );
  } catch {
    return [];
  }
}
