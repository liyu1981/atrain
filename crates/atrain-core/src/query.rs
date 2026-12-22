//! Local query layer (doc/plan.md section 5.2).
//!
//! `<repo_root>/.atrain/query.db` is a **derived, disposable** SQLite
//! projection of the archive. It is never committed and can always be
//! rebuilt from shards (`rebuild`). Applying a shard is idempotent: the
//! `shards` table tracks applied shard IDs and file hashes, so re-applying
//! the same shard is a no-op and a conflicting shard is an error.
//!
//! The FTS5 table is a P1 placeholder; search features (P4) build on it.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

/// Re-exported so downstream crates can type connections without depending
/// on rusqlite directly.
pub use rusqlite::Connection as QueryConnection;

use crate::archive;
use crate::catalog;
use crate::config::Repo;
use crate::error::{Error, Result};
use crate::model::{Record, normalize_model_fields};
use crate::util::now_epoch_ms;

/// Query schema version. Bump on breaking query-schema changes; older DBs
/// are rebuilt rather than migrated. v3 scopes message and part keys by
/// session because adapter message IDs may repeat across sessions. v4
/// normalizes legacy raw-JSON model fields during projection.
pub const QUERY_SCHEMA_VERSION: i64 = 4;

pub struct QueryDb {
    conn: Connection,
}

/// Result of applying one shard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// Shard was new and has been applied.
    Applied,
    /// Shard was already applied with the same file hash: no-op.
    AlreadyApplied,
}

/// Outcome of applying a single shard, including duplicate-session
/// conflicts detected across shards (P6-4). The materializer reports
/// duplicates instead of silently dropping them.
#[derive(Debug, Clone)]
pub struct ShardApplyReport {
    pub outcome: ApplyOutcome,
    /// Session ids that already existed in the query DB from a different
    /// shard (last shard in sort order wins via INSERT OR REPLACE).
    pub duplicate_sessions: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RebuildStats {
    pub shards_applied: u64,
    pub sessions: u64,
    pub messages: u64,
    pub parts: u64,
    /// Sessions detected in more than one shard during this rebuild.
    pub duplicate_sessions: Vec<String>,
}

impl QueryDb {
    /// Open (creating if needed) and migrate the query DB at `path`.
    pub fn open(path: &Path) -> Result<QueryDb> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)
            .map_err(|e| Error::Config(format!("cannot open query db {}: {e}", path.display())))?;
        conn.busy_timeout(std::time::Duration::from_secs(30))
            .map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")
            .map_err(rusqlite_err)?;
        migrate(&conn)?;
        Ok(QueryDb { conn })
    }

    /// Delete and recreate the query DB, replaying every shard in the index.
    pub fn rebuild(repo: &Repo) -> Result<RebuildStats> {
        Self::rebuild_with_progress(repo, None)
    }

    /// Like [`rebuild`](Self::rebuild), but reports progress per shard to
    /// `sink`.
    pub fn rebuild_with_progress(
        repo: &Repo,
        mut sink: Option<&mut dyn crate::progress::ProgressSink>,
    ) -> Result<RebuildStats> {
        let path = repo.query_db_path();
        if path.exists() {
            std::fs::remove_file(&path)?;
            // WAL/SHM files go with it.
            for suffix in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
            }
        }
        let mut db = QueryDb::open(&path)?;
        let index = catalog::read_entries::<catalog::ShardIndexEntry>(&repo.index_path())?;
        let mut index = catalog::dedupe_index(index)?;
        index.sort_by(|a, b| a.shard_id.cmp(&b.shard_id));

        let mut stats = RebuildStats::default();
        let total = index.len() as u64;
        for (idx, entry) in index.iter().enumerate() {
            if let Some(sink) = sink.as_deref_mut() {
                sink.report(&crate::progress::Progress {
                    op: "rebuild",
                    item: entry.shard_id.clone(),
                    done: idx as u64 + 1,
                    total: Some(total),
                });
            }
            let shard_path = repo.root.join(&entry.path);
            let report = db.apply_shard(repo, &shard_path, Some(&entry.file_sha256))?;
            stats
                .duplicate_sessions
                .extend(report.duplicate_sessions.clone());
            if report.outcome == ApplyOutcome::Applied {
                stats.shards_applied += 1;
                stats.sessions += entry.session_count;
            }
        }
        // Re-apply annotations from the catalog (they are not in shards).
        crate::annotations::sync(repo, &db.conn)?;

        // Count rows for reporting.
        stats.messages = db
            .conn
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get::<_, i64>(0))
            .map_err(rusqlite_err)? as u64;
        stats.parts = db
            .conn
            .query_row("SELECT COUNT(*) FROM parts", [], |r| r.get::<_, i64>(0))
            .map_err(rusqlite_err)? as u64;
        Ok(stats)
    }

    /// Apply one shard file idempotently. When `expected_file_hash` is given
    /// (from the shard index), a mismatch is an integrity error.
    pub fn apply_shard(
        &mut self,
        repo: &Repo,
        shard_path: &Path,
        expected_file_hash: Option<&str>,
    ) -> Result<ShardApplyReport> {
        let (records, info) = archive::read_shard(repo, shard_path)?;
        if let Some(h) = expected_file_hash
            && info.file_sha256 != h
        {
            return Err(Error::Integrity(format!(
                "{}: file hash {} != index {}",
                shard_path.display(),
                info.file_sha256,
                h
            )));
        }

        // Single-writer local DB with a 30 s busy timeout; a deferred
        // transaction is sufficient here (doc/plan.md section 8.11).
        let tx = self.conn.transaction().map_err(rusqlite_err)?;
        let existing: Option<String> = tx
            .query_row(
                "SELECT file_sha256 FROM shards WHERE shard_id = ?1",
                params![info.shard_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(rusqlite_err)?;
        if let Some(prev) = existing {
            if prev != info.file_sha256 {
                return Err(Error::Integrity(format!(
                    "query db already has shard {} with a different file hash",
                    info.shard_id
                )));
            }
            return Ok(ShardApplyReport {
                outcome: ApplyOutcome::AlreadyApplied,
                duplicate_sessions: Vec::new(),
            });
        }

        let now = now_epoch_ms();
        tx.execute(
            "INSERT INTO shards (shard_id, path, record_codec, logical_sha256, file_sha256,
                bytes, uncompressed_bytes, record_count, session_count,
                session_first_started_at, session_last_started_at, created_at, applied_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                info.shard_id,
                info.path,
                info.record_codec,
                info.logical_sha256,
                info.file_sha256,
                info.bytes as i64,
                info.uncompressed_bytes as i64,
                info.record_count as i64,
                info.session_count as i64,
                info.session_first_started_at,
                info.session_last_started_at,
                info.created_at,
                now,
            ],
        )
        .map_err(rusqlite_err)?;

        let duplicate_sessions = match insert_records(&tx, &records, &info.shard_id) {
            Ok(dups) => dups,
            Err(e) => {
                // Roll back explicitly so the shard row is not left behind.
                let _ = tx.rollback();
                return Err(e);
            }
        };
        tx.commit().map_err(rusqlite_err)?;
        Ok(ShardApplyReport {
            outcome: ApplyOutcome::Applied,
            duplicate_sessions,
        })
    }

    /// Open a plain read/write connection to the repo's query DB,
    /// auto-materializing it when missing (decisions.md: the query DB is
    /// derived and disposable). Used by the CLI listing/search commands.
    pub fn connect(repo: &Repo) -> Result<Connection> {
        if !repo.query_db_path().exists() {
            QueryDb::rebuild(repo)?;
        }
        let conn = Connection::open(repo.query_db_path())
            .map_err(|e| Error::Config(format!("cannot open query db: {e}")))?;
        conn.busy_timeout(std::time::Duration::from_secs(30))
            .map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
        Ok(conn)
    }

    /// Row counts for `atrain status`.
    pub fn counts(&self) -> Result<QueryCounts> {
        let q = |sql: &str| -> Result<u64> {
            self.conn
                .query_row(sql, [], |r| r.get::<_, i64>(0))
                .map(|v| v as u64)
                .map_err(rusqlite_err)
        };
        Ok(QueryCounts {
            shards: q("SELECT COUNT(*) FROM shards")?,
            sessions: q("SELECT COUNT(*) FROM sessions")?,
            messages: q("SELECT COUNT(*) FROM messages")?,
            parts: q("SELECT COUNT(*) FROM parts")?,
            session_events: q("SELECT COUNT(*) FROM session_events")?,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueryCounts {
    pub shards: u64,
    pub sessions: u64,
    pub messages: u64,
    pub parts: u64,
    pub session_events: u64,
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(rusqlite_err)?;
    if version > QUERY_SCHEMA_VERSION {
        return Err(Error::Config(format!(
            "query db schema version {version} is newer than this tool ({}); rebuild with `atrain cache rebuild`",
            QUERY_SCHEMA_VERSION
        )));
    }
    if version > 0 && version < QUERY_SCHEMA_VERSION {
        return Err(Error::Config(format!(
            "query db is schema v{version}; run `atrain cache rebuild` to upgrade"
        )));
    }
    if version == 0 {
        conn.execute_batch(
            "
            CREATE TABLE query_meta (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE shards (
                shard_id                 TEXT PRIMARY KEY,
                path                     TEXT NOT NULL,
                record_codec             TEXT NOT NULL,
                logical_sha256           TEXT NOT NULL,
                file_sha256              TEXT NOT NULL,
                bytes                    INTEGER NOT NULL,
                uncompressed_bytes       INTEGER NOT NULL,
                record_count             INTEGER NOT NULL,
                session_count            INTEGER NOT NULL,
                session_first_started_at INTEGER NOT NULL,
                session_last_started_at  INTEGER NOT NULL,
                created_at               INTEGER NOT NULL,
                applied_at               INTEGER NOT NULL
            );
            CREATE TABLE sessions (
                id              TEXT PRIMARY KEY,
                shard_id        TEXT NOT NULL,
                source_kind     TEXT NOT NULL,
                project_id      TEXT,
                external_id     TEXT,
                parent_session_id TEXT,
                root_session_id TEXT,
                title           TEXT,
                cwd             TEXT,
                agent           TEXT,
                model_provider  TEXT,
                model_id        TEXT,
                started_at      INTEGER NOT NULL,
                ended_at        INTEGER,
                tokens_json     TEXT,
                cost_usd        TEXT,
                raw_path        TEXT,
                raw_hash        TEXT,
                record_count    INTEGER NOT NULL,
                message_count   INTEGER NOT NULL,
                session_hash    TEXT NOT NULL,
                imported_at     INTEGER NOT NULL,
                metadata_json   TEXT
            );
            CREATE INDEX idx_sessions_shard ON sessions(shard_id);
            CREATE INDEX idx_sessions_started ON sessions(started_at);
            CREATE TABLE session_events (
                id         TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                seq        INTEGER NOT NULL,
                type       TEXT NOT NULL,
                timestamp  INTEGER NOT NULL,
                data_json  TEXT NOT NULL
            );
            CREATE INDEX idx_events_session ON session_events(session_id, seq);
            CREATE TABLE messages (
                id              TEXT NOT NULL,
                session_id      TEXT NOT NULL,
                external_id     TEXT,
                seq             INTEGER NOT NULL,
                parent_id       TEXT,
                role            TEXT NOT NULL,
                timestamp       INTEGER NOT NULL,
                model_provider  TEXT,
                model_id        TEXT,
                stop_reason     TEXT,
                duration_ms     INTEGER,
                input_tokens    INTEGER,
                output_tokens   INTEGER,
                cache_read_tokens  INTEGER,
                cache_write_tokens INTEGER,
                reasoning_tokens   INTEGER,
                total_tokens       INTEGER,
                cost_usd        TEXT,
                response_id     TEXT,
                metadata_json   TEXT,
                PRIMARY KEY (session_id, id)
            );
            CREATE INDEX idx_messages_session ON messages(session_id, seq, id);
            CREATE TABLE parts (
                id             TEXT NOT NULL,
                message_id     TEXT NOT NULL,
                session_id     TEXT NOT NULL,
                seq            INTEGER NOT NULL,
                kind           TEXT NOT NULL,
                text           TEXT,
                media_id       TEXT,
                tool_call_id   TEXT,
                tool_name      TEXT,
                tool_args_json TEXT,
                is_error       INTEGER,
                duration_ms    INTEGER,
                metadata_json  TEXT,
                PRIMARY KEY (session_id, id)
            );
            CREATE INDEX idx_parts_message ON parts(session_id, message_id, seq);
            CREATE INDEX idx_parts_session ON parts(session_id);
            CREATE VIRTUAL TABLE parts_fts USING fts5(
                part_id UNINDEXED,
                session_id UNINDEXED,
                tool_name,
                text
            );
            ",
        )
        .map_err(rusqlite_err)?;
    }
    conn.execute_batch(&format!("PRAGMA user_version = {QUERY_SCHEMA_VERSION};"))
        .map_err(rusqlite_err)?;
    conn.execute(
        "INSERT INTO query_meta (key, value) VALUES ('schema_version', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![QUERY_SCHEMA_VERSION.to_string()],
    )
    .map_err(rusqlite_err)?;
    Ok(())
}

/// Extract the system prompt a message carries in its `extra` map.
///
/// Pi keeps the system prompt in a `sections` object (`preamble`, `tools`,
/// `rules`, …) with `content` empty, so the canonical message has no text of
/// its own. This joins the section texts (deterministic key order) so the
/// prompt can be projected as a searchable text part by the query layer.
/// Returns `None` when the message carries no usable `sections`.
fn system_prompt_text(extra: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    use serde_json::Value;
    let sections = extra.get("sections")?;
    let mut parts: Vec<String> = Vec::new();
    match sections {
        Value::Object(map) => {
            for v in map.values() {
                match v {
                    Value::String(s) if !s.is_empty() => parts.push(s.clone()),
                    Value::Null => {}
                    other => parts.push(other.to_string()),
                }
            }
        }
        Value::String(s) if !s.is_empty() => parts.push(s.clone()),
        _ => {}
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

fn insert_records(
    tx: &rusqlite::Transaction<'_>,
    records: &[Record],
    shard_id: &str,
) -> Result<Vec<String>> {
    let now = now_epoch_ms();
    let mut duplicates = Vec::new();

    // Per-session rollups: record count, message count, session hash. The
    // hash matches the staged fragment hash because shard streams preserve
    // each session's records contiguously and in order.
    let mut stats: std::collections::BTreeMap<String, (u64, u64, String)> = Default::default();
    let mut per_session: std::collections::BTreeMap<String, Vec<Record>> = Default::default();
    for record in records {
        if let Some(sid) = record.session_id() {
            per_session
                .entry(sid.to_string())
                .or_default()
                .push(record.clone());
        }
    }
    for (sid, recs) in &per_session {
        let message_count = recs
            .iter()
            .filter(|r| matches!(r, Record::Message(_)))
            .count() as u64;
        let hash = crate::canonical::session_hash(recs)?;
        stats.insert(sid.clone(), (recs.len() as u64, message_count, hash));
    }

    for record in records {
        match record {
            Record::Session(s) => {
                // P6-4: report a session that already lives in another shard
                // instead of silently replacing it.
                let prev_shard: Option<String> = tx
                    .query_row(
                        "SELECT shard_id FROM sessions WHERE id = ?1",
                        params![s.id],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(rusqlite_err)?;
                if let Some(prev) = prev_shard
                    && prev != shard_id
                {
                    duplicates.push(s.id.clone());
                }
                let (record_count, message_count, session_hash) =
                    stats.get(&s.id).cloned().unwrap_or((0, 0, String::new()));
                let (model_provider, model_id) =
                    normalize_model_fields(s.model_provider.as_deref(), s.model_id.as_deref());
                tx.execute(
                    "INSERT OR REPLACE INTO sessions (
                        id, shard_id, source_kind, project_id, external_id,
                        parent_session_id, root_session_id, title, cwd, agent,
                        model_provider, model_id, started_at, ended_at,
                        tokens_json, cost_usd, raw_path, raw_hash,
                        record_count, message_count, session_hash, imported_at, metadata_json
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
                    params![
                        s.id,
                        shard_id,
                        s.source_kind,
                        s.project_id,
                        s.external_id,
                        s.parent_session_id,
                        s.root_session_id,
                        s.title,
                        s.cwd,
                        s.agent,
                        model_provider,
                        model_id,
                        s.started_at,
                        s.ended_at,
                        s.tokens.as_ref().map(|t| serde_json::to_string(t).unwrap_or_default()),
                        s.cost,
                        s.raw_path,
                        s.raw_hash,
                        record_count as i64,
                        message_count as i64,
                        session_hash,
                        now,
                        Option::<String>::None,
                    ],
                )
                .map_err(rusqlite_err)?;
            }
            Record::SessionEvent(e) => {
                tx.execute(
                    "INSERT OR REPLACE INTO session_events (id, session_id, seq, type, timestamp, data_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        e.id,
                        e.session_id,
                        e.seq as i64,
                        e.event_type,
                        e.timestamp,
                        e.data.to_string(),
                    ],
                )
                .map_err(rusqlite_err)?;
            }
            Record::Message(m) => {
                let tokens = m.tokens.as_ref();
                let (model_provider, model_id) =
                    normalize_model_fields(m.model_provider.as_deref(), m.model_id.as_deref());
                tx.execute(
                    "INSERT OR REPLACE INTO messages (
                        id, session_id, external_id, seq, parent_id, role, timestamp,
                        model_provider, model_id, stop_reason, duration_ms,
                        input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                        reasoning_tokens, total_tokens, cost_usd, response_id, metadata_json
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
                    params![
                        m.id,
                        m.session_id,
                        m.external_id,
                        m.seq as i64,
                        m.parent_id,
                        m.role,
                        m.timestamp,
                        model_provider,
                        model_id,
                        m.stop_reason,
                        m.duration_ms,
                        tokens.and_then(|t| t.input.map(|v| v as i64)),
                        tokens.and_then(|t| t.output.map(|v| v as i64)),
                        tokens.and_then(|t| t.cache_read.map(|v| v as i64)),
                        tokens.and_then(|t| t.cache_write.map(|v| v as i64)),
                        tokens.and_then(|t| t.reasoning.map(|v| v as i64)),
                        tokens.and_then(|t| t.total.map(|v| v as i64)),
                        m.cost,
                        m.response_id,
                        if m.metadata.is_empty() {
                            None
                        } else {
                            Some(serde_json::to_string(&m.metadata)?)
                        },
                    ],
                )
                .map_err(rusqlite_err)?;
                // Project the system prompt (kept in `extra.sections` with an
                // empty `content`) as a synthesized text part so it is visible
                // in the detail view and searchable. The canonical record is
                // unchanged — this is a query-layer projection only, and the
                // deterministic id keeps re-application idempotent.
                if let Some(text) = system_prompt_text(&m.extra) {
                    let part_id = format!("{}:system-prompt", m.id);
                    tx.execute(
                        "INSERT OR REPLACE INTO parts (
                            id, message_id, session_id, seq, kind, text, media_id,
                            tool_call_id, tool_name, tool_args_json, is_error, duration_ms, metadata_json
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, NULL, NULL, NULL, NULL, NULL, NULL)",
                        params![part_id, m.id, m.session_id, 0_i64, "text", text],
                    )
                    .map_err(rusqlite_err)?;
                    tx.execute(
                        "INSERT INTO parts_fts (part_id, session_id, tool_name, text)
                         VALUES (?1, ?2, '', ?3)",
                        params![part_id, m.session_id, text],
                    )
                    .map_err(rusqlite_err)?;
                }
            }
            Record::Part(p) => {
                tx.execute(
                    "INSERT OR REPLACE INTO parts (
                        id, message_id, session_id, seq, kind, text, media_id,
                        tool_call_id, tool_name, tool_args_json, is_error, duration_ms, metadata_json
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        p.id,
                        p.message_id,
                        p.session_id,
                        p.seq as i64,
                        p.kind.as_str(),
                        p.text,
                        p.media_id,
                        p.tool_call_id,
                        p.tool_name,
                        p.arguments.as_ref().map(|a| a.to_string()),
                        p.is_error.map(|b| b as i64),
                        p.duration_ms,
                        if p.metadata.is_empty() {
                            None
                        } else {
                            Some(serde_json::to_string(&p.metadata)?)
                        },
                    ],
                )
                .map_err(rusqlite_err)?;
                // Index searchable text and tool name (P4-1). Tool calls with
                // no text still become findable via their tool name.
                let text = p.text.as_deref().unwrap_or("");
                let tool_name = p.tool_name.as_deref().unwrap_or("");
                if !text.is_empty() || !tool_name.is_empty() {
                    tx.execute(
                        "INSERT INTO parts_fts (part_id, session_id, tool_name, text)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![p.id, p.session_id, tool_name, text],
                    )
                    .map_err(rusqlite_err)?;
                }
            }
            // part_chunk and media_ref are not projected in the P1 query
            // schema; they live in the archive and are reassembled on demand.
            Record::PartChunk(_)
            | Record::MediaRef(_)
            | Record::ShardHeader(_)
            | Record::ShardFooter(_) => {}
        }
    }
    // Session counts describe the session as a whole, not this shard: a
    // session can be sealed incrementally (a later shard holds only its new
    // records) and messages dedupe by id, so recount from the tables once
    // the inserts landed. Otherwise applying a delta shard would shrink the
    // session's message_count to just that shard's records.
    let touched: std::collections::BTreeSet<&str> =
        records.iter().filter_map(|r| r.session_id()).collect();
    for sid in touched {
        tx.execute(
            "UPDATE sessions SET
                message_count = (SELECT COUNT(*) FROM messages WHERE session_id = ?1),
                record_count = 1
                    + (SELECT COUNT(*) FROM messages WHERE session_id = ?1)
                    + (SELECT COUNT(*) FROM parts WHERE session_id = ?1)
                    + (SELECT COUNT(*) FROM session_events WHERE session_id = ?1)
             WHERE id = ?1",
            params![sid],
        )
        .map_err(rusqlite_err)?;
    }
    Ok(duplicates)
}

pub(crate) fn rusqlite_err(e: rusqlite::Error) -> Error {
    Error::Config(format!("query db: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive;
    use crate::model::{MessageRecord, RECORD_VERSION, SessionRecord};
    use crate::staging::SessionFragment;
    use serde_json::Map;

    fn init_repo(dir: &Path) -> Repo {
        std::fs::create_dir_all(dir.join("atrain")).unwrap();
        std::fs::write(
            dir.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        Repo::open(dir).unwrap()
    }

    fn fragment(id: &str, started: i64) -> SessionFragment {
        SessionFragment {
            session_id: id.into(),
            records: vec![
                Record::Session(SessionRecord {
                    v: RECORD_VERSION,
                    id: id.into(),
                    source_id: "src".into(),
                    source_kind: "pi".into(),
                    project_id: None,
                    external_id: Some(format!("ext-{id}")),
                    parent_session_id: None,
                    root_session_id: None,
                    title: Some(format!("session {id}")),
                    cwd: Some("/home/dev/proj".into()),
                    agent: None,
                    model_provider: Some("example".into()),
                    model_id: Some("model-x".into()),
                    started_at: started,
                    ended_at: Some(started + 500),
                    tokens: None,
                    cost: Some("0.002".into()),
                    raw_path: None,
                    raw_hash: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Message(MessageRecord {
                    v: RECORD_VERSION,
                    id: format!("{id}-m0"),
                    session_id: id.into(),
                    external_id: None,
                    seq: 0,
                    parent_id: None,
                    role: "user".into(),
                    timestamp: started,
                    model_provider: None,
                    model_id: None,
                    stop_reason: None,
                    duration_ms: None,
                    tokens: None,
                    cost: None,
                    response_id: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Part(crate::model::PartRecord {
                    v: RECORD_VERSION,
                    id: format!("{id}-m0-p0"),
                    message_id: format!("{id}-m0"),
                    session_id: id.into(),
                    seq: 0,
                    kind: crate::model::PartKind::Text,
                    text: Some(format!("hello from {id}")),
                    media_id: None,
                    tool_call_id: None,
                    tool_name: None,
                    arguments: None,
                    is_error: None,
                    duration_ms: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
            ],
        }
    }

    #[test]
    fn apply_is_idempotent_and_rebuildable() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();

        // Seal two sessions into one shard and index it.
        let frags = vec![fragment("s1", 100), fragment("s2", 200)];
        let written = archive::write_shard(&repo, "00000000", &frags).unwrap();
        catalog::append_entries(
            &repo.index_path(),
            &[catalog::ShardIndexEntry::from_written(&written[0])],
        )
        .unwrap();

        let mut db = QueryDb::open(&repo.query_db_path()).unwrap();
        let path = repo.root.join(&written[0].path);
        assert_eq!(
            db.apply_shard(&repo, &path, Some(&written[0].file_sha256))
                .unwrap()
                .outcome,
            ApplyOutcome::Applied
        );
        // Applying twice is a no-op.
        assert_eq!(
            db.apply_shard(&repo, &path, Some(&written[0].file_sha256))
                .unwrap()
                .outcome,
            ApplyOutcome::AlreadyApplied
        );
        let counts = db.counts().unwrap();
        assert_eq!(counts.shards, 1);
        assert_eq!(counts.sessions, 2);
        assert_eq!(counts.messages, 2);
        assert_eq!(counts.parts, 2);

        // Delete the DB and rebuild: identical counts.
        drop(db);
        let stats = QueryDb::rebuild(&repo).unwrap();
        assert_eq!(stats.shards_applied, 1);
        assert_eq!(stats.sessions, 2);
        assert_eq!(stats.messages, 2);
        assert_eq!(stats.parts, 2);
    }

    #[test]
    fn session_counts_cover_every_shard_of_a_session() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();

        // Shard 1 seals the session whole: header + 1 message + 1 part.
        let w1 = archive::write_shard(&repo, "00000000", &[fragment("s1", 100)]).unwrap();
        // Shard 2 seals only the delta — what a later `seal` writes after
        // the session grew: header + one new message + its part.
        let mut delta = fragment("s1", 100);
        delta.records.push(Record::Message(MessageRecord {
            v: RECORD_VERSION,
            id: "s1-m1".into(),
            session_id: "s1".into(),
            external_id: None,
            seq: 1,
            parent_id: None,
            role: "assistant".into(),
            timestamp: 150,
            model_provider: None,
            model_id: None,
            stop_reason: None,
            duration_ms: None,
            tokens: None,
            cost: None,
            response_id: None,
            metadata: Map::new(),
            extra: Map::new(),
        }));
        delta.records.push(Record::Part(crate::model::PartRecord {
            v: RECORD_VERSION,
            id: "s1-m1-p0".into(),
            message_id: "s1-m1".into(),
            session_id: "s1".into(),
            seq: 0,
            kind: crate::model::PartKind::Text,
            text: Some("second answer".into()),
            media_id: None,
            tool_call_id: None,
            tool_name: None,
            arguments: None,
            is_error: None,
            duration_ms: None,
            metadata: Map::new(),
            extra: Map::new(),
        }));
        let w2 = archive::write_shard(&repo, "00000001", &[delta]).unwrap();
        for w in [&w1[0], &w2[0]] {
            catalog::append_entries(
                &repo.index_path(),
                &[catalog::ShardIndexEntry::from_written(w)],
            )
            .unwrap();
        }

        let mut db = QueryDb::open(&repo.query_db_path()).unwrap();
        for w in [&w1[0], &w2[0]] {
            let path = repo.root.join(&w.path);
            let report = db.apply_shard(&repo, &path, Some(&w.file_sha256)).unwrap();
            assert_eq!(report.outcome, ApplyOutcome::Applied);
        }
        // The session now lives in two shards; that is reported, not hidden.
        drop(db);

        // The session row describes the whole session, not the shard that
        // was applied last: messages dedupe by id, so the counts are the
        // union of everything in the DB.
        let conn = QueryDb::connect(&repo).unwrap();
        let (messages, records): (i64, i64) = conn
            .query_row(
                "SELECT message_count, record_count FROM sessions WHERE id = 's1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(messages, 2, "both messages must be counted");
        assert_eq!(records, 1 + 2 + 2, "header + 2 messages + 2 parts");

        // And a rebuild reaches the same numbers.
        drop(conn);
        QueryDb::rebuild(&repo).unwrap();
        let conn = QueryDb::connect(&repo).unwrap();
        let (messages, records): (i64, i64) = conn
            .query_row(
                "SELECT message_count, record_count FROM sessions WHERE id = 's1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(messages, 2);
        assert_eq!(records, 5);
    }

    #[test]
    fn apply_normalizes_legacy_raw_json_model_fields() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();

        let mut frag = fragment("s-legacy", 100);
        if let Record::Session(s) = &mut frag.records[0] {
            s.source_kind = "opencode".into();
            s.model_provider = None;
            s.model_id =
                Some(r#"{"id":"mimo-v2.5","providerID":"opencode-go","variant":"default"}"#.into());
        }
        if let Record::Message(m) = &mut frag.records[1] {
            m.model_provider = Some(r#"{"id":"stealth"#.into());
            m.model_id = Some(r#"ox-alpha","providerID":"openrouter","variant":"default"}"#.into());
        }
        let written = archive::write_shard(&repo, "00000000", &[frag]).unwrap();
        let mut db = QueryDb::open(&repo.query_db_path()).unwrap();
        db.apply_shard(&repo, &repo.root.join(&written[0].path), None)
            .unwrap();

        let (provider, model_id): (Option<String>, Option<String>) = db
            .conn
            .query_row(
                "SELECT model_provider, model_id FROM sessions WHERE id = 's-legacy'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(provider.as_deref(), Some("opencode-go"));
        assert_eq!(model_id.as_deref(), Some("mimo-v2.5"));

        let (provider, model_id): (Option<String>, Option<String>) = db
            .conn
            .query_row(
                "SELECT model_provider, model_id FROM messages WHERE id = 's-legacy-m0'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(provider.as_deref(), Some("openrouter"));
        assert_eq!(model_id.as_deref(), Some("stealth/ox-alpha"));
    }

    #[test]
    fn conflicting_shard_hash_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let written = archive::write_shard(&repo, "00000000", &[fragment("s1", 100)]).unwrap();
        let mut db = QueryDb::open(&repo.query_db_path()).unwrap();
        let path = repo.root.join(&written[0].path);
        db.apply_shard(&repo, &path, None).unwrap();
        let err = db.apply_shard(&repo, &path, Some("deadbeef")).unwrap_err();
        assert!(matches!(err, Error::Integrity(_)), "{err}");
    }

    #[test]
    fn corrupt_shard_is_not_partially_applied() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let written = archive::write_shard(&repo, "00000000", &[fragment("s1", 100)]).unwrap();
        let path = repo.root.join(&written[0].path);
        // Corrupt the file.
        let mut bytes = std::fs::read(&path).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        std::fs::write(&path, &bytes).unwrap();

        let mut db = QueryDb::open(&repo.query_db_path()).unwrap();
        assert!(db.apply_shard(&repo, &path, None).is_err());
        // Nothing was applied.
        assert_eq!(db.counts().unwrap().shards, 0);
    }

    #[test]
    fn fts_placeholder_indexes_part_text() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let written = archive::write_shard(&repo, "00000000", &[fragment("s1", 100)]).unwrap();
        let mut db = QueryDb::open(&repo.query_db_path()).unwrap();
        db.apply_shard(&repo, &repo.root.join(&written[0].path), None)
            .unwrap();
        let hits: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM parts_fts WHERE parts_fts MATCH 'hello'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hits, 1);
    }

    #[test]
    fn system_prompt_text_joins_sections() {
        let mut extra = Map::new();
        extra.insert(
            "sections".into(),
            serde_json::json!({"preamble": "You are helpful.", "tools": "<tools>read</tools>"}),
        );
        // Deterministic (alphabetical) key order: preamble, tools.
        assert_eq!(
            system_prompt_text(&extra).as_deref(),
            Some("You are helpful.\n\n<tools>read</tools>")
        );

        // No sections -> None.
        assert_eq!(system_prompt_text(&Map::new()), None);
        // Empty sections object -> None.
        let mut empty = Map::new();
        empty.insert("sections".into(), serde_json::json!({}));
        assert_eq!(system_prompt_text(&empty), None);
        // A bare string is used directly.
        let mut s = Map::new();
        s.insert("sections".into(), serde_json::json!("plain prompt"));
        assert_eq!(system_prompt_text(&s).as_deref(), Some("plain prompt"));
    }

    #[test]
    fn system_message_sections_project_as_searchable_part() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();

        // A session whose system message carries the prompt in `extra.sections`.
        let sid = "sys-s";
        let started = 100i64;
        let mut sys_extra = Map::new();
        sys_extra.insert(
            "sections".into(),
            serde_json::json!({"preamble": "You are an expert coding assistant."}),
        );
        let frag = SessionFragment {
            session_id: sid.into(),
            records: vec![
                Record::Session(SessionRecord {
                    v: RECORD_VERSION,
                    id: sid.into(),
                    source_id: "src".into(),
                    source_kind: "pi".into(),
                    project_id: None,
                    external_id: None,
                    parent_session_id: None,
                    root_session_id: None,
                    title: None,
                    cwd: None,
                    agent: None,
                    model_provider: None,
                    model_id: None,
                    started_at: started,
                    ended_at: None,
                    tokens: None,
                    cost: None,
                    raw_path: None,
                    raw_hash: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Message(MessageRecord {
                    v: RECORD_VERSION,
                    id: format!("{sid}-sys"),
                    session_id: sid.into(),
                    external_id: None,
                    seq: 0,
                    parent_id: None,
                    role: "system".into(),
                    timestamp: started,
                    model_provider: None,
                    model_id: None,
                    stop_reason: None,
                    duration_ms: None,
                    tokens: None,
                    cost: None,
                    response_id: None,
                    metadata: Map::new(),
                    extra: sys_extra,
                }),
            ],
        };
        let written = archive::write_shard(&repo, "00000000", &[frag]).unwrap();
        let mut db = QueryDb::open(&repo.query_db_path()).unwrap();
        db.apply_shard(&repo, &repo.root.join(&written[0].path), None)
            .unwrap();

        // The prompt is projected as a text part with a deterministic id.
        let (text, kind): (String, String) = db
            .conn
            .query_row(
                "SELECT text, kind FROM parts WHERE id = ?1",
                params![format!("{sid}-sys:system-prompt")],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(kind, "text");
        assert_eq!(text, "You are an expert coding assistant.");

        // And it is searchable via FTS.
        let hits: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM parts_fts WHERE parts_fts MATCH 'expert'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hits, 1);

        // Re-applying the shard is a no-op (idempotent).
        assert_eq!(
            db.apply_shard(&repo, &repo.root.join(&written[0].path), None)
                .unwrap()
                .outcome,
            ApplyOutcome::AlreadyApplied
        );
    }
}
