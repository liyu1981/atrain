// Apply a WASM-decoded shard projection (crates/atrain-wasm) into the query
// DB, mirroring crates/atrain-core/src/query.rs :: apply_shard/insert_records.
import type { MemoryDatabase } from './sqlite';
import { withTransaction } from './sqlite';
import { META_SCHEMA_VERSION_SQL, QUERY_SCHEMA_VERSION, SCHEMA_SQL } from './schema';

export interface ShardRow {
  shard_id: string;
  record_codec: string;
  logical_sha256: string;
  file_sha256: string;
  bytes: number;
  uncompressed_bytes: number;
  record_count: number;
  session_count: number;
  session_first_started_at: number;
  session_last_started_at: number;
  created_at: number;
}

export interface SessionRow {
  id: string;
  source_kind: string;
  project_id: string | null;
  external_id: string | null;
  parent_session_id: string | null;
  root_session_id: string | null;
  title: string | null;
  cwd: string | null;
  agent: string | null;
  model_provider: string | null;
  model_id: string | null;
  started_at: number;
  ended_at: number | null;
  tokens_json: string | null;
  cost_usd: string | null;
  raw_path: string | null;
  raw_hash: string | null;
  record_count: number;
  message_count: number;
  session_hash: string;
}

export interface EventRow {
  id: string;
  session_id: string;
  seq: number;
  type: string;
  timestamp: number;
  data_json: string;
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

export interface PartRow {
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

export interface FtsRow {
  part_id: string;
  session_id: string;
  tool_name: string;
  text: string;
}

export interface ShardProjection {
  shard: ShardRow;
  sessions: SessionRow[];
  events: EventRow[];
  messages: MessageRow[];
  parts: PartRow[];
  fts: FtsRow[];
  touched_sessions: string[];
}

export type ApplyOutcome = 'applied' | 'already_applied';

export interface ApplyReport {
  outcome: ApplyOutcome;
  duplicate_sessions: string[];
}

/** Create the query schema if the DB is empty. Idempotent. */
export async function ensureSchema(db: MemoryDatabase): Promise<void> {
  await db.exec(SCHEMA_SQL);
  await db.exec(META_SCHEMA_VERSION_SQL);
}

/** Verify the DB's recorded schema version matches what we project. */
export async function checkSchemaVersion(db: MemoryDatabase): Promise<void> {
  const rows = await db.query<{ value: string }>(
    "SELECT value FROM query_meta WHERE key = 'schema_version'",
  );
  const version = rows[0] ? Number(rows[0].value) : 0;
  if (version !== QUERY_SCHEMA_VERSION) {
    throw new Error(
      `query db is schema v${version}; expected v${QUERY_SCHEMA_VERSION} (rebuild required)`,
    );
  }
}

/**
 * Apply one projected shard exactly like `QueryDb::apply_shard`:
 * idempotent on (shard_id, file_sha256); a different hash for an existing
 * shard id is an integrity error.
 */
export async function applyProjectedShard(
  db: MemoryDatabase,
  projection: ShardProjection,
  meta: { path: string; appliedAt?: number },
): Promise<ApplyReport> {
  const shard = projection.shard;
  await ensureSchema(db);

  const existing = await db.query<{ file_sha256: string }>(
    'SELECT file_sha256 FROM shards WHERE shard_id = ?',
    [shard.shard_id],
  );
  if (existing[0]) {
    if (existing[0].file_sha256 !== shard.file_sha256) {
      throw new Error(
        `query db already has shard ${shard.shard_id} with a different file hash`,
      );
    }
    return { outcome: 'already_applied', duplicate_sessions: [] };
  }

  const duplicateSessions: string[] = [];
  await withTransaction(db, async () => {
    const appliedAt = meta.appliedAt ?? Date.now();
    await db.run(
      `INSERT INTO shards (shard_id, path, record_codec, logical_sha256, file_sha256,
         bytes, uncompressed_bytes, record_count, session_count,
         session_first_started_at, session_last_started_at, created_at, applied_at)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
      [
        shard.shard_id,
        meta.path,
        shard.record_codec,
        shard.logical_sha256,
        shard.file_sha256,
        shard.bytes,
        shard.uncompressed_bytes,
        shard.record_count,
        shard.session_count,
        shard.session_first_started_at,
        shard.session_last_started_at,
        shard.created_at,
        appliedAt,
      ],
    );

    const insertSession = await db.prepare(
      `INSERT OR REPLACE INTO sessions (
        id, shard_id, source_kind, project_id, external_id,
        parent_session_id, root_session_id, title, cwd, agent,
        model_provider, model_id, started_at, ended_at,
        tokens_json, cost_usd, raw_path, raw_hash,
        record_count, message_count, session_hash, imported_at, metadata_json
      ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL)`,
    );
    const selectPrevShard = await db.prepare('SELECT shard_id FROM sessions WHERE id = ?');
    for (const s of projection.sessions) {
      // Report a session that already lives in another shard (P6-4).
      const prev = await selectPrevShard.query<{ shard_id: string }>([s.id]);
      if (prev[0] && prev[0].shard_id !== shard.shard_id) {
        duplicateSessions.push(s.id);
      }
      await insertSession.run([
        s.id,
        shard.shard_id,
        s.source_kind,
        s.project_id,
        s.external_id,
        s.parent_session_id,
        s.root_session_id,
        s.title,
        s.cwd,
        s.agent,
        s.model_provider,
        s.model_id,
        s.started_at,
        s.ended_at,
        s.tokens_json,
        s.cost_usd,
        s.raw_path,
        s.raw_hash,
        s.record_count,
        s.message_count,
        s.session_hash,
        appliedAt,
      ]);
    }
    insertSession.finalize();
    selectPrevShard.finalize();

    const insertEvent = await db.prepare(
      'INSERT OR REPLACE INTO session_events (id, session_id, seq, type, timestamp, data_json) VALUES (?, ?, ?, ?, ?, ?)',
    );
    for (const e of projection.events) {
      await insertEvent.run([e.id, e.session_id, e.seq, e.type, e.timestamp, e.data_json]);
    }
    insertEvent.finalize();

    const insertMessage = await db.prepare(
      `INSERT OR REPLACE INTO messages (
        id, session_id, external_id, seq, parent_id, role, timestamp,
        model_provider, model_id, stop_reason, duration_ms,
        input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
        reasoning_tokens, total_tokens, cost_usd, response_id, metadata_json
      ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
    );
    for (const m of projection.messages) {
      await insertMessage.run([
        m.id,
        m.session_id,
        m.external_id,
        m.seq,
        m.parent_id,
        m.role,
        m.timestamp,
        m.model_provider,
        m.model_id,
        m.stop_reason,
        m.duration_ms,
        m.input_tokens,
        m.output_tokens,
        m.cache_read_tokens,
        m.cache_write_tokens,
        m.reasoning_tokens,
        m.total_tokens,
        m.cost_usd,
        m.response_id,
        m.metadata_json,
      ]);
    }
    insertMessage.finalize();

    const insertPart = await db.prepare(
      `INSERT OR REPLACE INTO parts (
        id, message_id, session_id, seq, kind, text, media_id,
        tool_call_id, tool_name, tool_args_json, is_error, duration_ms, metadata_json
      ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
    );
    for (const p of projection.parts) {
      await insertPart.run([
        p.id,
        p.message_id,
        p.session_id,
        p.seq,
        p.kind,
        p.text,
        p.media_id,
        p.tool_call_id,
        p.tool_name,
        p.tool_args_json,
        p.is_error,
        p.duration_ms,
        p.metadata_json,
      ]);
    }
    insertPart.finalize();

    const insertFts = await db.prepare(
      'INSERT INTO parts_fts (part_id, session_id, tool_name, text) VALUES (?, ?, ?, ?)',
    );
    for (const f of projection.fts) {
      await insertFts.run([f.part_id, f.session_id, f.tool_name, f.text]);
    }
    insertFts.finalize();

    const recount = await db.prepare(
      `UPDATE sessions SET
         message_count = (SELECT COUNT(*) FROM messages WHERE session_id = ?1),
         record_count = 1
           + (SELECT COUNT(*) FROM messages WHERE session_id = ?1)
           + (SELECT COUNT(*) FROM parts WHERE session_id = ?1)
           + (SELECT COUNT(*) FROM session_events WHERE session_id = ?1)
       WHERE id = ?1`,
    );
    for (const sid of projection.touched_sessions) {
      await recount.run([sid]);
    }
    recount.finalize();
  });

  return { outcome: 'applied', duplicate_sessions: duplicateSessions };
}

/**
 * Remove every row a projected shard contributed (shard, its sessions, and
 * their events/messages/parts/FTS rows). Used when a local folder's shard
 * changed hash: the old projection must go before the new bytes are
 * projected, or applyProjectedShard would reject the differing file hash.
 * No-op when the shard is not in the DB.
 */
export async function removeProjectedShard(db: MemoryDatabase, shardId: string): Promise<void> {
  await withTransaction(db, async () => {
    const sessionsOfShard = 'SELECT id FROM sessions WHERE shard_id = ?';
    // FTS rows carry no shard id; part_id matches parts.id of the shard's
    // sessions. UNINDEXED columns still filter (full-scan) in FTS5.
    await db.run(
      `DELETE FROM parts_fts WHERE part_id IN (
         SELECT id FROM parts WHERE session_id IN (${sessionsOfShard})
       )`,
      [shardId],
    );
    await db.run(
      `DELETE FROM session_events WHERE session_id IN (${sessionsOfShard})`,
      [shardId],
    );
    await db.run(`DELETE FROM messages WHERE session_id IN (${sessionsOfShard})`, [shardId]);
    await db.run(`DELETE FROM parts WHERE session_id IN (${sessionsOfShard})`, [shardId]);
    await db.run('DELETE FROM sessions WHERE shard_id = ?', [shardId]);
    await db.run('DELETE FROM shards WHERE shard_id = ?', [shardId]);
  });
}
