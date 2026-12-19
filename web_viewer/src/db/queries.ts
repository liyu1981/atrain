// Read-only queries for the web UI. Mirrors the CLI's query/search/listing
// SQL as closely as possible (crates/atrain-core/src/query.rs, search.rs,
// listing.rs).
import type { MemoryDatabase } from './sqlite';

export interface Overview {
  shardCount: number;
  sessionCount: number;
  messageCount: number;
  partCount: number;
  eventCount: number;
  firstStartedAt: number | null;
  lastStartedAt: number | null;
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens: number;
  cacheWriteTokens: number;
  reasoningTokens: number;
  totalTokens: number;
  costUsd: number;
}

export async function getOverview(db: MemoryDatabase): Promise<Overview> {
  const counts = await db.query<{
    shards: number;
    sessions: number;
    messages: number;
    parts: number;
    events: number;
    first_started: number | null;
    last_started: number | null;
  }>(`SELECT
    (SELECT COUNT(*) FROM shards) AS shards,
    (SELECT COUNT(*) FROM sessions) AS sessions,
    (SELECT COUNT(*) FROM messages) AS messages,
    (SELECT COUNT(*) FROM parts) AS parts,
    (SELECT COUNT(*) FROM session_events) AS events,
    (SELECT MIN(started_at) FROM sessions) AS first_started,
    (SELECT MAX(started_at) FROM sessions) AS last_started`);
  // Token usage lives on assistant messages in pi/pig archives (the
  // session-level tokens_json is empty there), so sum the message columns —
  // same source as the stats view's by-model tokens. Cost is session-level
  // plus message-level, mirroring getStats.
  const tokens = await db.query<{
    input: number | null;
    output: number | null;
    cache_read: number | null;
    cache_write: number | null;
    reasoning: number | null;
    total: number | null;
    cost: number | null;
  }>(`SELECT
    COALESCE(SUM(m.input_tokens), 0) AS input,
    COALESCE(SUM(m.output_tokens), 0) AS output,
    COALESCE(SUM(m.cache_read_tokens), 0) AS cache_read,
    COALESCE(SUM(m.cache_write_tokens), 0) AS cache_write,
    COALESCE(SUM(m.reasoning_tokens), 0) AS reasoning,
    COALESCE(SUM(m.total_tokens), 0) AS total,
    (SELECT COALESCE(SUM(CAST(cost_usd AS REAL)), 0) FROM sessions)
      + (SELECT COALESCE(SUM(CAST(m2.cost_usd AS REAL)), 0) FROM messages m2) AS cost
    FROM messages m`);
  const c = counts[0];
  const t = tokens[0];
  return {
    shardCount: c?.shards ?? 0,
    sessionCount: c?.sessions ?? 0,
    messageCount: c?.messages ?? 0,
    partCount: c?.parts ?? 0,
    eventCount: c?.events ?? 0,
    firstStartedAt: c?.first_started ?? null,
    lastStartedAt: c?.last_started ?? null,
    inputTokens: t?.input ?? 0,
    outputTokens: t?.output ?? 0,
    cacheReadTokens: t?.cache_read ?? 0,
    cacheWriteTokens: t?.cache_write ?? 0,
    reasoningTokens: t?.reasoning ?? 0,
    totalTokens: t?.total ?? 0,
    costUsd: t?.cost ?? 0,
  };
}

export interface SessionSummary {
  id: string;
  shard_id: string;
  source_kind: string;
  project_id: string | null;
  title: string | null;
  cwd: string | null;
  agent: string | null;
  model_provider: string | null;
  model_id: string | null;
  started_at: number;
  ended_at: number | null;
  tokens_json: string | null;
  cost_usd: string | null;
  record_count: number;
  message_count: number;
}

export interface SessionFilter {
  source_kind?: string;
  project_id?: string;
  model_provider?: string;
  model_id?: string;
  /** Registered committer: author hash from the shard path. */
  author?: string;
}

export async function listSessions(
  db: MemoryDatabase,
  opts: {
    limit?: number;
    offset?: number;
    filter?: SessionFilter;
  } = {},
): Promise<{ rows: SessionSummary[]; total: number }> {
  const limit = Math.min(opts.limit ?? 50, 500);
  const offset = opts.offset ?? 0;
  const where: string[] = [];
  const args: unknown[] = [];
  const f = opts.filter ?? {};
  for (const key of ['source_kind', 'project_id', 'model_provider', 'model_id'] as const) {
    const v = f[key];
    if (v) {
      where.push(`${key} = ?`);
      args.push(v);
    }
  }
  if (f.author) {
    // Author hash is the path component after `shards/`.
    where.push(
      `id IN (SELECT s2.id FROM sessions s2 JOIN shards sh ON sh.shard_id = s2.shard_id
               WHERE substr(sh.path, 15, instr(substr(sh.path, 15), '/') - 1) = ?)`,
    );
    args.push(f.author);
  }
  const whereSql = where.length ? `WHERE ${where.join(' AND ')}` : '';
  const totalRows = await db.query<{ n: number }>(
    `SELECT COUNT(*) AS n FROM sessions ${whereSql}`,
    args,
  );
  const rows = await db.query<SessionSummary>(
    `SELECT id, shard_id, source_kind, project_id, title, cwd, agent,
            model_provider, model_id, started_at, ended_at, tokens_json,
            cost_usd, record_count, message_count
     FROM sessions ${whereSql}
     ORDER BY started_at DESC, id DESC
     LIMIT ? OFFSET ?`,
    [...args, limit, offset],
  );
  return { rows, total: totalRows[0]?.n ?? 0 };
}

export async function getFilterOptions(db: MemoryDatabase): Promise<{
  source_kinds: string[];
  projects: string[];
  providers: string[];
}> {
  const distinct = async (col: string): Promise<string[]> => {
    const rows = await db.query<{ v: string }>(
      `SELECT DISTINCT ${col} AS v FROM sessions WHERE ${col} IS NOT NULL AND ${col} != '' ORDER BY v`,
    );
    return rows.map((r) => r.v);
  };
  return {
    source_kinds: await distinct('source_kind'),
    projects: await distinct('project_id'),
    providers: await distinct('model_provider'),
  };
}

export interface MessageRow {
  id: string;
  session_id: string;
  external_id: string | null;
  seq: number;
  parent_id: string | null;
  role: string;
  timestamp: number;
  model_provider: string | null;
  model_id: string | null;
  stop_reason: string | null;
  duration_ms: number | null;
  input_tokens: number | null;
  output_tokens: number | null;
  cache_read_tokens: number | null;
  cache_write_tokens: number | null;
  reasoning_tokens: number | null;
  total_tokens: number | null;
  cost_usd: string | null;
  response_id: string | null;
  metadata_json: string | null;
}

export interface PartRecordRow {
  id: string;
  message_id: string;
  session_id: string;
  seq: number;
  kind: string;
  text: string | null;
  media_id: string | null;
  tool_call_id: string | null;
  tool_name: string | null;
  tool_args_json: string | null;
  is_error: number | null;
  duration_ms: number | null;
  metadata_json: string | null;
}

export interface EventRow {
  id: string;
  session_id: string;
  seq: number;
  type: string;
  timestamp: number;
  data_json: string;
}

export interface SessionDetail {
  session: SessionSummary & {
    external_id: string | null;
    parent_session_id: string | null;
    root_session_id: string | null;
    raw_path: string | null;
    raw_hash: string | null;
    session_hash: string;
    imported_at: number;
  };
  messages: Array<MessageRow & { parts: PartRecordRow[] }>;
  events: EventRow[];
}

export async function getSession(
  db: MemoryDatabase,
  sessionId: string,
): Promise<SessionDetail | null> {
  const sessions = await db.query<SessionDetail['session']>(
    `SELECT id, shard_id, source_kind, project_id, external_id, parent_session_id,
            root_session_id, title, cwd, agent, model_provider, model_id,
            started_at, ended_at, tokens_json, cost_usd, raw_path, raw_hash,
            record_count, message_count, session_hash, imported_at
     FROM sessions WHERE id = ?`,
    [sessionId],
  );
  if (!sessions[0]) return null;
  const messages = await db.query<MessageRow>(
    `SELECT * FROM messages WHERE session_id = ? ORDER BY seq, id`,
    [sessionId],
  );
  const parts = await db.query<PartRecordRow>(
    `SELECT * FROM parts WHERE session_id = ? ORDER BY message_id, seq, id`,
    [sessionId],
  );
  const events = await db.query<EventRow>(
    `SELECT * FROM session_events WHERE session_id = ? ORDER BY seq, id`,
    [sessionId],
  );
  const byMessage = new Map<string, PartRecordRow[]>();
  for (const p of parts) {
    const list = byMessage.get(p.message_id) ?? [];
    list.push(p);
    byMessage.set(p.message_id, list);
  }
  return {
    session: sessions[0],
    messages: messages.map((m) => ({ ...m, parts: byMessage.get(m.id) ?? [] })),
    events,
  };
}

export interface SearchRequest {
  query: string;
  source_kind?: string;
  session_id?: string;
  role?: string;
  kind?: string;
  /** Registered committer: author hash from the shard path. */
  author?: string;
  limit?: number;
  offset?: number;
}

export interface SearchHit {
  part_id: string;
  session_id: string;
  session_title: string | null;
  source_kind: string | null;
  message_id: string | null;
  role: string | null;
  kind: string | null;
  tool_name: string | null;
  timestamp: number | null;
  snippet: string;
  rank: number;
}

/**
 * Quote each whitespace-separated token so FTS5 treats the input as literal
 * words instead of a query expression. Without this, `sk-or-` parses `-` as
 * an operator and unknown words as column names ("no such column: or").
 * A trailing `*` keeps prefix-search semantics (`"sk-"*`).
 */
export function sanitizeFtsQuery(q: string): string {
  return q
    .trim()
    .split(/\s+/)
    .map((t) => {
      const star = t.length > 1 && t.endsWith('*');
      const core = (star ? t.slice(0, -1) : t).replaceAll('"', '""');
      return `"${core}"${star ? '*' : ''}`;
    })
    .join(' ');
}

export async function searchParts(
  db: MemoryDatabase,
  req: SearchRequest,
): Promise<SearchHit[]> {
  if (!req.query.trim()) return [];
  const limit = Math.min(req.limit ?? 20, 1000);
  const offset = req.offset ?? 0;
  const matchAll = req.query.trim() === '*';
  let where = matchAll ? '1=1' : 'parts_fts MATCH ?';
  const args: unknown[] = matchAll ? [] : [sanitizeFtsQuery(req.query)];
  if (req.source_kind) {
    where += ' AND s.source_kind = ?';
    args.push(req.source_kind);
  }
  if (req.author) {
    where +=
      ` AND s.id IN (SELECT s2.id FROM sessions s2 JOIN shards sh ON sh.shard_id = s2.shard_id
                      WHERE substr(sh.path, 15, instr(substr(sh.path, 15), '/') - 1) = ?)`;
    args.push(req.author);
  }
  if (req.session_id) {
    where += ' AND p.session_id = ?';
    args.push(req.session_id);
  }
  if (req.role) {
    where += ' AND m.role = ?';
    args.push(req.role);
  }
  if (req.kind) {
    where += ' AND p.kind = ?';
    args.push(req.kind);
  }
  const sql = `SELECT f.part_id,
                f.session_id,
                s.title AS session_title,
                s.source_kind,
                p.message_id,
                m.role,
                p.kind,
                p.tool_name,
                m.timestamp,
                snippet(parts_fts, 3, '[', ']', '…', 16) AS snippet,
                bm25(parts_fts) AS rank
         FROM parts_fts f
         JOIN parts p ON p.id = f.part_id AND p.session_id = f.session_id
         LEFT JOIN messages m ON m.id = p.message_id AND m.session_id = p.session_id
         LEFT JOIN sessions s ON s.id = f.session_id
         WHERE ${where}
         ORDER BY rank LIMIT ? OFFSET ?`;
  return db.query<SearchHit>(sql, [...args, limit, offset]);
}

export interface Stats {
  bySource: Array<{ source_kind: string; sessions: number; messages: number; cost: number }>;
  byModel: Array<{
    model_id: string | null;
    provider: string | null;
    sessions: number;
    messages: number;
    cost: number;
    total_tokens: number;
  }>;
  byDay: Array<{ day: string; sessions: number; messages: number; cost: number }>;
}

export type ToolUsageRow = { tool: string; calls: number; errors: number };

/**
 * Stats for the stats view. Cost and tokens are recorded per assistant message
 * in pi/pig archives (session-level cost_usd/tokens_json are often empty), so
 * — like the TUI rollups — each model's cost is session-level + message-level,
 * and tokens come from the messages.
 */
export async function getStats(db: MemoryDatabase): Promise<Stats> {
  const bySource = await db.query<Stats['bySource'][number]>(
    `SELECT source_kind, COUNT(*) AS sessions, SUM(message_count) AS messages,
            SUM(CAST(cost_usd AS REAL)) AS cost
     FROM sessions GROUP BY source_kind ORDER BY sessions DESC`,
  );
  const byModel = await db.query<Stats['byModel'][number]>(
    `SELECT model_id, model_provider AS provider, COUNT(*) AS sessions,
            SUM(message_count) AS messages,
            SUM(CAST(cost_usd AS REAL)) AS cost,
            0 AS total_tokens
     FROM sessions GROUP BY model_id, model_provider ORDER BY sessions DESC`,
  );
  const byDay = await db.query<Stats['byDay'][number]>(
    `SELECT date(started_at / 1000, 'unixepoch') AS day, COUNT(*) AS sessions,
            SUM(message_count) AS messages,
            SUM(CAST(cost_usd AS REAL)) AS cost
     FROM sessions GROUP BY day ORDER BY day`,
  );

  // Message-level cost/tokens per group key (joined through the session, as
  // the TUI rollups do), added on top of the session-level sums above.
  const msgBySource = await db.query<{ key: string; cost: number }>(
    `SELECT s.source_kind AS key, COALESCE(SUM(CAST(m.cost_usd AS REAL)), 0) AS cost
     FROM messages m JOIN sessions s ON s.id = m.session_id
     GROUP BY s.source_kind`,
  );
  const msgByModel = await db.query<{ key: string; cost: number; tokens: number }>(
    `SELECT COALESCE(s.model_id, '') || '|' || COALESCE(s.model_provider, '') AS key,
            COALESCE(SUM(CAST(m.cost_usd AS REAL)), 0) AS cost,
            COALESCE(SUM(m.total_tokens), 0) AS tokens
     FROM messages m JOIN sessions s ON s.id = m.session_id
     GROUP BY s.model_id, s.model_provider`,
  );
  const msgByDay = await db.query<{ key: string; cost: number }>(
    `SELECT date(m.timestamp / 1000, 'unixepoch') AS key,
            COALESCE(SUM(CAST(m.cost_usd AS REAL)), 0) AS cost
     FROM messages m GROUP BY key`,
  );
  const add = <T extends { cost: number }>(
    rows: T[],
    msg: { key: string; cost: number }[],
    key: (r: T) => string,
  ) => {
    const byKey = new Map(msg.map((r) => [r.key, r.cost]));
    for (const r of rows) r.cost += byKey.get(key(r)) ?? 0;
  };
  add(bySource, msgBySource, (r) => (r as Stats['bySource'][number]).source_kind);
  const modelKey = (r: Stats['byModel'][number]) => `${r.model_id ?? ''}|${r.provider ?? ''}`;
  add(byModel, msgByModel, modelKey);
  const tokensByKey = new Map(msgByModel.map((r) => [r.key, r.tokens]));
  for (const r of byModel) r.total_tokens += tokensByKey.get(modelKey(r)) ?? 0;
  add(byDay, msgByDay, (r) => (r as Stats['byDay'][number]).day);

  return { bySource, byModel, byDay };
}

/** Tool-call counts and errors per tool (mirrors atrain-core's tool_usage). */
export async function getToolUsage(db: MemoryDatabase): Promise<ToolUsageRow[]> {
  return db.query<ToolUsageRow>(
    `SELECT COALESCE(tool_name, '(none)') AS tool, COUNT(*) AS calls,
            COALESCE(SUM(CASE WHEN is_error = 1 THEN 1 ELSE 0 END), 0) AS errors
     FROM parts WHERE kind = 'tool_call'
     GROUP BY tool_name ORDER BY calls DESC, tool`,
  );
}

/** List applied shards (for the dashboard/archive view). */
export async function listShards(
  db: MemoryDatabase,
): Promise<
  Array<{
    shard_id: string;
    path: string;
    bytes: number;
    record_count: number;
    session_count: number;
    created_at: number;
  }>
> {
  return db.query(
    `SELECT shard_id, path, bytes, record_count, session_count, created_at
     FROM shards ORDER BY shard_id`,
  );
}

/** One committer row: sealed session and message counts per author hash. */
export interface CommitterStatRow {
  hash: string;
  sessions: number;
  messages: number;
}

/** Committer rollup derived from shard paths (like the Rust `committer_rollup`). */
export async function getCommitStats(db: MemoryDatabase): Promise<CommitterStatRow[]> {
  const paths = await db.query<{ path: string }>(
    'SELECT sh.path AS path FROM sessions s JOIN shards sh ON sh.shard_id = s.shard_id',
  );
  const msgPaths = await db.query<{ path: string }>(
    `SELECT sh.path AS path FROM messages m
     JOIN sessions s ON s.id = m.session_id
     JOIN shards sh ON sh.shard_id = s.shard_id`,
  );
  const hashOf = (path: string): string | null => {
    const comps = path.split('/');
    const pos = comps.indexOf('shards');
    return pos >= 0 ? (comps[pos + 1] ?? null) : null;
  };
  const sessions = new Map<string, number>();
  for (const { path } of paths) {
    const h = hashOf(path);
    if (h) sessions.set(h, (sessions.get(h) ?? 0) + 1);
  }
  const messages = new Map<string, number>();
  for (const { path } of msgPaths) {
    const h = hashOf(path);
    if (h) messages.set(h, (messages.get(h) ?? 0) + 1);
  }
  const hashes = [...new Set([...sessions.keys(), ...messages.keys()])].sort();
  return hashes.map((hash) => ({
    hash,
    sessions: sessions.get(hash) ?? 0,
    messages: messages.get(hash) ?? 0,
  }));
}

/** Commit shas authored by one registered committer. */
export async function getCommitsByCommitter(
  db: MemoryDatabase,
  hash: string,
): Promise<string[]> {
  const rows = await db.query<{ sha: string }>(
    'SELECT sha FROM link_commits WHERE committer = ?',
    [hash],
  );
  return rows.map((r) => r.sha);
}

/** One row of the web-only `media` table (from media.index.jsonl). */
export interface MediaEntryRow {
  id: string;
  media_type: string;
  raw_size: number;
  pack: string;
  offset: number;
  length: number;
}

/** Look up where a media blob lives; null when the archive has no entry. */
export async function getMediaEntry(
  db: MemoryDatabase,
  id: string,
): Promise<MediaEntryRow | null> {
  const rows = await db.query<MediaEntryRow>(
    'SELECT id, media_type, raw_size, pack, offset, length FROM media WHERE id = ?',
    [id],
  );
  return rows[0] ?? null;
}

/** One timeline session row: session basics + committer from the shard path. */
export interface TimelineSessionRow {
  id: string;
  title: string | null;
  source_kind: string;
  started_at: number;
  ended_at: number | null;
  /** Committer hash directory under `atrain/shards/`; null when absent. */
  committer: string | null;
}

/**
 * All sessions with their registered-committer attribution (the committer
 * directory of the shard path, same derivation as `getCommitStats`).
 */
export async function getTimelineSessions(db: MemoryDatabase): Promise<TimelineSessionRow[]> {
  const rows = await db.query<{
    id: string;
    title: string | null;
    source_kind: string;
    started_at: number;
    ended_at: number | null;
    path: string;
  }>(
    `SELECT s.id, s.title, s.source_kind, s.started_at, s.ended_at, sh.path AS path
     FROM sessions s JOIN shards sh ON sh.shard_id = s.shard_id
     ORDER BY s.started_at`,
  );
  const hashOf = (path: string): string | null => {
    const comps = path.split('/');
    const pos = comps.indexOf('shards');
    return pos >= 0 ? (comps[pos + 1] ?? null) : null;
  };
  return rows.map((r) => ({ ...r, committer: hashOf(r.path) }));
}
