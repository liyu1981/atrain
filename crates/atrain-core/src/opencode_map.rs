//! opencode row mapping to canonical records (Phase 3, P3-3).
//!
//! Reads the allowlisted tables of an opencode database (through a
//! [`DbSnapshot`](crate::opencode::DbSnapshot) or any read-only connection)
//! and produces one [`SessionFragment`] per session.
//!
//! Reconciliation rules:
//! - Sessions come from `session` (legacy) and/or `session_v2`; when the same
//!   session id exists in both families, the v2 row wins and legacy columns
//!   only fill gaps. Each external session materializes exactly once.
//! - Messages come from `message` / `session_message`, keyed by message id;
//!   v2 wins on conflict. Parts come from `part` / `session_part`. A message
//!   present in both families yields one message record with one part set.
//! - Tool parts derive a `tool_call` part (call id, tool name, arguments)
//!   plus, when the tool state carries output, a `tool_result` part sharing
//!   the same call id. Tool call ids are preserved verbatim.
//! - Messages without part rows synthesize a single text part from their
//!   `data.text` so no content is lost.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use rusqlite::Connection;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::adapter::SourceKind;
use crate::error::{Error, Result};
use crate::ids;
use crate::model::{
    MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionRecord, Usage, parse_model,
};
use crate::opencode::{OpencodeSchema, snapshot};
use crate::staging::SessionFragment;

/// Bump when the mapper's record output changes so an unchanged opencode
/// database is re-mapped on the next scan.
pub const MAPPER_VERSION: &str = "2";

fn sql_err(what: &str) -> impl Fn(rusqlite::Error) -> Error + '_ {
    move |e| Error::Config(format!("{what}: {e}"))
}

/// Mapper bound to one opencode source.
#[derive(Debug, Clone)]
pub struct OpencodeMapper {
    source_id: Uuid,
    /// Part text longer than this is split into `part_chunk` records.
    chunk_bytes: u64,
    /// Redact secrets from text/arguments before storing (default: on).
    redact: bool,
    /// Optional cap on how many sessions to map (tests/real DBs).
    max_sessions: Option<usize>,
}

impl OpencodeMapper {
    pub fn new(source_id: Uuid) -> Self {
        Self {
            source_id,
            chunk_bytes: crate::chunks::DEFAULT_CHUNK_BYTES,
            redact: true,
            max_sessions: None,
        }
    }

    /// Limit mapping to at most `n` sessions (deterministic: by session id).
    #[must_use]
    pub fn with_max_sessions(mut self, n: usize) -> Self {
        self.max_sessions = Some(n);
        self
    }

    /// Toggle secret redaction (on by default; decisions.md keeps it on).
    #[must_use]
    pub fn with_redaction(mut self, redact: bool) -> Self {
        self.redact = redact;
        self
    }

    /// Override the payload chunk threshold (bytes of text per chunk).
    #[must_use]
    pub fn with_chunk_bytes(mut self, chunk_bytes: u64) -> Self {
        self.chunk_bytes = chunk_bytes.max(1);
        self
    }

    /// Snapshot `db`, then map every session into canonical fragments.
    pub fn map_db(&self, db: &Path) -> Result<Vec<SessionFragment>> {
        self.map_db_scoped(db, |_| true)
            .map(|(fragments, _)| fragments)
    }

    /// Read `db` directly through a read-only transaction when possible,
    /// falling back to a full snapshot only if the live database cannot be
    /// opened or locked consistently. This matches the documented `auto`
    /// snapshot mode: a 1.3 GB database should not be copied just to read a
    /// handful of rows while opencode is running normally in WAL mode.
    pub fn map_db_auto_scoped<F>(
        &self,
        db: &Path,
        include_dir: F,
    ) -> Result<(Vec<SessionFragment>, usize)>
    where
        F: Fn(&Path) -> bool,
    {
        match open_live_read(db) {
            Ok((conn, schema)) => {
                let mapped = self.map_conn_scoped(&conn, schema, include_dir);
                let _ = conn.execute_batch("ROLLBACK");
                mapped
            }
            Err(_live_err) => self.map_db_scoped(db, include_dir),
        }
    }

    /// Snapshot `db`, map only sessions whose cwd matches `include_dir`,
    /// and report how many in-database sessions were excluded. Filtering
    /// happens before messages/parts are parsed or redacted, so databases
    /// shared across many projects only pay for this repo's sessions.
    pub fn map_db_scoped<F>(
        &self,
        db: &Path,
        include_dir: F,
    ) -> Result<(Vec<SessionFragment>, usize)>
    where
        F: Fn(&Path) -> bool,
    {
        let snap = snapshot(db)?;
        let schema = crate::opencode::detect(snap.path())?;
        let conn = snap.open()?;
        self.map_conn_scoped(&conn, schema, include_dir)
    }

    /// Map sessions from an already-open (read-only) connection.
    pub fn map_conn(
        &self,
        conn: &Connection,
        schema: OpencodeSchema,
    ) -> Result<Vec<SessionFragment>> {
        self.map_conn_scoped(conn, schema, |_| true)
            .map(|(fragments, _)| fragments)
    }

    /// Like [`map_conn`](Self::map_conn), but with a session-directory
    /// filter applied before reading messages/parts.
    pub fn map_conn_scoped<F>(
        &self,
        conn: &Connection,
        schema: OpencodeSchema,
        include_dir: F,
    ) -> Result<(Vec<SessionFragment>, usize)>
    where
        F: Fn(&Path) -> bool,
    {
        let mut sessions = read_sessions(conn, schema)?;
        let before = sessions.len();
        sessions.retain(|_, row| {
            row.directory
                .as_deref()
                .is_some_and(|dir| include_dir(Path::new(dir)))
        });
        let outside = before.saturating_sub(sessions.len());
        if let Some(n) = self.max_sessions {
            let mut keys: Vec<String> = sessions.keys().cloned().collect();
            keys.sort();
            for key in keys.into_iter().skip(n) {
                sessions.remove(&key);
            }
        }
        // Push the scope filter into SQL only when sessions were excluded;
        // an unscoped map should issue one query per table family.
        let filtered = sessions.len() < before;
        let allowed_sessions: HashSet<String> = sessions.keys().cloned().collect();
        let messages = read_messages(conn, schema, filtered.then_some(&allowed_sessions))?;
        let allowed_messages: HashSet<String> =
            messages.values().flatten().map(|m| m.id.clone()).collect();
        let parts = read_parts(conn, schema, filtered.then_some(&allowed_messages))?;

        let mut out = Vec::new();
        for (ext_sid, row) in &sessions {
            out.push(self.build_fragment(ext_sid, row, &messages, &parts)?);
        }
        // Deterministic order.
        out.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        Ok((out, outside))
    }

    fn build_fragment(
        &self,
        ext_sid: &str,
        row: &OcSession,
        messages: &BTreeMap<String, Vec<OcMessage>>,
        parts: &BTreeMap<String, Vec<OcPart>>,
    ) -> Result<SessionFragment> {
        let session_uuid = ids::session_id(self.source_id, ext_sid);
        let session_id = session_uuid.to_string();

        let mut metadata: Map<String, Value> = Map::new();
        for (key, value) in &row.extra {
            if !value.is_null() {
                metadata.insert(key.clone(), value.clone());
            }
        }
        if let Some(m) = &row.metadata
            && let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(m)
            && !obj.is_empty()
        {
            metadata.insert("source_metadata".into(), Value::Object(obj));
        }

        let (model_provider, model_id) = row
            .model
            .as_deref()
            .map(parse_model)
            .unwrap_or((None, None));
        let cost = row
            .cost
            .and_then(serde_json::Number::from_f64)
            .map(|n| n.to_string());

        let session = SessionRecord {
            v: RECORD_VERSION,
            id: session_id.clone(),
            source_id: self.source_id.to_string(),
            source_kind: SourceKind::Opencode.as_str().to_string(),
            project_id: None,
            external_id: Some(ext_sid.to_string()),
            parent_session_id: row
                .parent_id
                .as_ref()
                .map(|p| ids::session_id(self.source_id, p).to_string()),
            root_session_id: None,
            title: row.title.clone(),
            cwd: row.directory.clone(),
            agent: row.agent.clone(),
            model_provider,
            model_id,
            started_at: row.time_created,
            ended_at: Some(row.time_updated),
            tokens: Some(Usage {
                input: row.tokens_input.and_then(|v| u64::try_from(v).ok()),
                output: row.tokens_output.and_then(|v| u64::try_from(v).ok()),
                cache_read: None,
                cache_write: None,
                reasoning: None,
                total: None,
            }),
            cost,
            raw_path: None,
            raw_hash: None,
            metadata,
            extra: Map::new(),
        };

        let mut records = vec![Record::Session(session)];
        for (seq, msg) in (0_u64..).zip(messages.get(ext_sid).into_iter().flatten()) {
            let msg_uuid = ids::message_id(session_uuid, &msg.id);
            let role = msg
                .role
                .clone()
                .or_else(|| {
                    msg.data
                        .get("role")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_else(|| "unknown".to_string());
            records.push(Record::Message(MessageRecord {
                v: RECORD_VERSION,
                id: msg_uuid.to_string(),
                session_id: session_id.clone(),
                external_id: Some(msg.id.clone()),
                seq,
                parent_id: None,
                role,
                timestamp: msg.time_created,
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

            let msg_parts: Vec<&OcPart> = parts.get(&msg.id).into_iter().flatten().collect();
            if msg_parts.is_empty() {
                // No part rows: keep message-level text so content survives.
                if let Some(text) = msg.data.get("text").and_then(Value::as_str) {
                    let text = if self.redact {
                        crate::redact::redact_text(text).0
                    } else {
                        text.to_string()
                    };
                    records.push(Record::Part(make_part(
                        &msg_uuid,
                        &session_id,
                        0,
                        PartKind::Text,
                        |p| p.text = Some(text),
                    )));
                }
                continue;
            }
            let mut part_seq: u64 = 0;
            for part in msg_parts {
                part_seq = build_part_records(
                    &msg_uuid,
                    &session_id,
                    part_seq,
                    part,
                    self.chunk_bytes,
                    self.redact,
                    &mut records,
                )?;
            }
        }

        if self.redact {
            redact_non_content_fields(&mut records);
        }

        Ok(SessionFragment {
            session_id,
            records,
        })
    }
}

/// Open the live database read-only and start one read transaction so
/// schema detection and every mapping query see the same SQLite snapshot.
fn open_live_read(db: &Path) -> Result<(Connection, OpencodeSchema)> {
    let conn = crate::opencode::open_readonly(db)?;
    conn.execute_batch("BEGIN")
        .map_err(sql_err("begin opencode read"))?;
    let schema = crate::opencode::detect_conn(&conn)
        .map_err(sql_err("read opencode schema"))?
        .ok_or_else(|| Error::Config(format!("{}: no recognized opencode tables", db.display())))?;
    Ok((conn, schema))
}

/// Redact the record fields not covered by the part-content pass above.
/// Paired with the mapper's inline redaction so every staged opencode
/// record is scrubbed exactly once without a second full scan in the
/// ingest pipeline.
fn redact_non_content_fields(records: &mut [Record]) {
    for r in records {
        match r {
            Record::Session(s) => {
                for field in [
                    &mut s.title,
                    &mut s.cwd,
                    &mut s.agent,
                    &mut s.model_provider,
                    &mut s.model_id,
                    &mut s.cost,
                ] {
                    if let Some(v) = field {
                        *v = crate::redact::redact_text(v).0;
                    }
                }
            }
            Record::Message(m) => {
                m.role = crate::redact::redact_text(&m.role).0;
                for field in [
                    &mut m.model_provider,
                    &mut m.model_id,
                    &mut m.stop_reason,
                    &mut m.cost,
                    &mut m.response_id,
                ] {
                    if let Some(v) = field {
                        *v = crate::redact::redact_text(v).0;
                    }
                }
            }
            Record::Part(p) => {
                for field in [&mut p.tool_name, &mut p.tool_call_id] {
                    if let Some(v) = field {
                        *v = crate::redact::redact_text(v).0;
                    }
                }
            }
            _ => {}
        }
    }
}

/// One reconciled session row (v2 wins; legacy fills gaps).
#[derive(Debug, Clone, Default)]
struct OcSession {
    title: Option<String>,
    directory: Option<String>,
    agent: Option<String>,
    model: Option<String>,
    cost: Option<f64>,
    tokens_input: Option<i64>,
    tokens_output: Option<i64>,
    parent_id: Option<String>,
    time_created: i64,
    time_updated: i64,
    /// Legacy `metadata` column (raw JSON text).
    metadata: Option<String>,
    /// v2-only columns kept for metadata passthrough.
    extra: Map<String, Value>,
}

/// One reconciled message row.
#[derive(Debug, Clone)]
struct OcMessage {
    id: String,
    /// v2 `type` column when present; legacy rows take `role` from `data`.
    role: Option<String>,
    time_created: i64,
    /// Ordering hint: v2 `seq`, else legacy rowid (insertion order).
    order: i64,
    data: Value,
}

/// One reconciled part row.
#[derive(Debug, Clone)]
struct OcPart {
    /// Kind string from the `type` column or the data JSON.
    kind: String,
    /// v2 `call_id` column, else legacy data `callID`.
    call_id: Option<String>,
    data: Value,
}

fn read_sessions(conn: &Connection, schema: OpencodeSchema) -> Result<BTreeMap<String, OcSession>> {
    let mut out: BTreeMap<String, OcSession> = BTreeMap::new();
    if schema.has_legacy() {
        let mut stmt = conn
            .prepare(
                "SELECT id, title, directory, agent, model, cost, tokens_input, tokens_output, \
                 parent_id, time_created, time_updated, metadata FROM session",
            )
            .map_err(sql_err("read session"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    OcSession {
                        title: r.get(1)?,
                        directory: r.get(2)?,
                        agent: r.get(3)?,
                        model: r.get(4)?,
                        cost: r.get(5)?,
                        tokens_input: r.get(6)?,
                        tokens_output: r.get(7)?,
                        parent_id: r.get(8)?,
                        time_created: r.get(9)?,
                        time_updated: r.get(10)?,
                        metadata: r.get(11)?,
                        extra: Map::new(),
                    },
                ))
            })
            .map_err(sql_err("read session"))?;
        for row in rows {
            let (id, s) = row.map_err(sql_err("read session"))?;
            out.insert(id, s);
        }
    }
    if schema.has_v2() {
        let mut stmt = conn
            .prepare(
                "SELECT id, title, directory, agent, model, cost, tokens_input, tokens_output, \
                 parent_id, time_created, time_updated, slug, workspace_id, fork_session_id, version \
                 FROM session_v2",
            )
            .map_err(sql_err("read session_v2"))?;
        let rows = stmt
            .query_map([], |r| {
                let mut extra = Map::new();
                for (idx, key) in [
                    (11usize, "slug"),
                    (12, "workspace_id"),
                    (13, "fork_session_id"),
                    (14, "version"),
                ] {
                    if let Ok(Some(v)) = r.get::<_, Option<String>>(idx) {
                        extra.insert(key.into(), Value::String(v));
                    }
                }
                Ok((
                    r.get::<_, String>(0)?,
                    OcSession {
                        title: r.get(1)?,
                        directory: r.get(2)?,
                        agent: r.get(3)?,
                        model: r.get(4)?,
                        cost: r.get(5)?,
                        tokens_input: r.get(6)?,
                        tokens_output: r.get(7)?,
                        parent_id: r.get(8)?,
                        time_created: r.get(9)?,
                        time_updated: r.get(10)?,
                        metadata: None,
                        extra,
                    },
                ))
            })
            .map_err(sql_err("read session_v2"))?;
        for row in rows {
            let (id, v2) = row.map_err(sql_err("read session_v2"))?;
            // v2 wins; keep legacy-only fields (notably `metadata`) when present.
            match out.get_mut(&id) {
                Some(legacy) => {
                    let mut merged = v2;
                    if merged.title.is_none() {
                        merged.title = legacy.title.clone();
                    }
                    if merged.directory.is_none() {
                        merged.directory = legacy.directory.clone();
                    }
                    if merged.agent.is_none() {
                        merged.agent = legacy.agent.clone();
                    }
                    if merged.model.is_none() {
                        merged.model = legacy.model.clone();
                    }
                    if merged.cost.is_none() {
                        merged.cost = legacy.cost;
                    }
                    if merged.tokens_input.is_none() {
                        merged.tokens_input = legacy.tokens_input;
                    }
                    if merged.tokens_output.is_none() {
                        merged.tokens_output = legacy.tokens_output;
                    }
                    if merged.parent_id.is_none() {
                        merged.parent_id = legacy.parent_id.clone();
                    }
                    merged.metadata = legacy.metadata.clone();
                    *legacy = merged;
                }
                None => {
                    out.insert(id, v2);
                }
            }
        }
    }
    Ok(out)
}

/// Maximum ids bound per `IN (...)` clause; stays well below SQLite's
/// default 999 bound-variable limit.
const FILTER_CHUNK: usize = 500;

/// Run a select whose optional `filter_column IN (...)` predicate is built
/// from `filter`. Long id sets are chunked so arbitrary session/message
/// counts stay within SQLite's bound-variable limit. `None` means no
/// predicate (scan the table); `Some(empty)` yields no rows.
fn for_each_filtered_row<F>(
    conn: &Connection,
    select: &str,
    filter_column: &str,
    tail: &str,
    filter: Option<&HashSet<String>>,
    what: &str,
    mut f: F,
) -> Result<()>
where
    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<()>,
{
    match filter {
        Some(ids) if ids.is_empty() => Ok(()),
        None => {
            let sql = format!("{select}{tail}");
            let mut stmt = conn.prepare(&sql).map_err(sql_err(what))?;
            let mut rows = stmt.query([]).map_err(sql_err(what))?;
            while let Some(row) = rows.next().map_err(sql_err(what))? {
                f(row).map_err(sql_err(what))?;
            }
            Ok(())
        }
        Some(ids) => {
            let mut ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            ids.sort_unstable();
            for chunk in ids.chunks(FILTER_CHUNK) {
                let placeholders = vec!["?"; chunk.len()].join(",");
                let sql = format!("{select} WHERE {filter_column} IN ({placeholders}){tail}");
                let mut stmt = conn.prepare(&sql).map_err(sql_err(what))?;
                let mut rows = stmt
                    .query(rusqlite::params_from_iter(chunk.iter().copied()))
                    .map_err(sql_err(what))?;
                while let Some(row) = rows.next().map_err(sql_err(what))? {
                    f(row).map_err(sql_err(what))?;
                }
            }
            Ok(())
        }
    }
}

/// Messages keyed by session id, ordered by `(time_created, id)`.
/// When `allowed_sessions` is set, only matching rows are read from SQLite
/// (and therefore only their JSON `data` columns are parsed).
fn read_messages(
    conn: &Connection,
    schema: OpencodeSchema,
    allowed_sessions: Option<&HashSet<String>>,
) -> Result<BTreeMap<String, Vec<OcMessage>>> {
    let mut by_session: BTreeMap<String, BTreeMap<String, OcMessage>> = BTreeMap::new();

    if schema.has_legacy() {
        for_each_filtered_row(
            conn,
            "SELECT id, session_id, time_created, rowid, data FROM message",
            "session_id",
            "",
            allowed_sessions,
            "read message",
            |r| {
                let session_id: String = r.get(1)?;
                let m = OcMessage {
                    id: r.get(0)?,
                    role: None,
                    time_created: r.get(2)?,
                    order: r.get(3)?,
                    data: parse_data_col(r.get::<_, String>(4)?)?,
                };
                by_session
                    .entry(session_id)
                    .or_default()
                    .insert(m.id.clone(), m);
                Ok(())
            },
        )?;
    }
    if schema.has_v2() {
        for_each_filtered_row(
            conn,
            "SELECT id, session_id, type, time_created, seq, data FROM session_message",
            "session_id",
            "",
            allowed_sessions,
            "read session_message",
            |r| {
                let session_id: String = r.get(1)?;
                let m = OcMessage {
                    id: r.get(0)?,
                    role: r.get(2)?,
                    time_created: r.get(3)?,
                    order: r.get(4)?,
                    data: parse_data_col(r.get::<_, String>(5)?)?,
                };
                // v2 wins on duplicate ids.
                by_session
                    .entry(session_id)
                    .or_default()
                    .insert(m.id.clone(), m);
                Ok(())
            },
        )?;
    }

    // Order each session's messages by (time_created, id).
    Ok(by_session
        .into_iter()
        .map(|(sid, map)| {
            let mut msgs: Vec<OcMessage> = map.into_values().collect();
            msgs.sort_by(|a, b| {
                a.time_created
                    .cmp(&b.time_created)
                    .then_with(|| a.order.cmp(&b.order))
                    .then_with(|| a.id.cmp(&b.id))
            });
            (sid, msgs)
        })
        .collect())
}

/// Parts keyed by message id, in natural order.
///
/// Reconciliation: when a message has v2 part rows those win outright (the
/// v2 family is the post-migration truth); otherwise legacy part rows are
/// used, in rowid (insertion) order. This guarantees one part set per
/// message even when both families are present.
fn read_parts(
    conn: &Connection,
    schema: OpencodeSchema,
    allowed_messages: Option<&HashSet<String>>,
) -> Result<BTreeMap<String, Vec<OcPart>>> {
    let mut legacy: BTreeMap<String, Vec<(i64, OcPart)>> = BTreeMap::new();
    let mut v2: BTreeMap<String, BTreeMap<i64, OcPart>> = BTreeMap::new();

    if schema.has_legacy() {
        for_each_filtered_row(
            conn,
            "SELECT message_id, rowid, data FROM part",
            "message_id",
            " ORDER BY rowid",
            allowed_messages,
            "read part",
            |r| {
                let message_id: String = r.get(0)?;
                let data = parse_data_col(r.get::<_, String>(2)?)?;
                let kind = data
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                let call_id = data
                    .get("callID")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let rowid: i64 = r.get(1)?;
                legacy.entry(message_id).or_default().push((
                    rowid,
                    OcPart {
                        kind,
                        call_id,
                        data,
                    },
                ));
                Ok(())
            },
        )?;
    }
    if schema.has_v2() {
        for_each_filtered_row(
            conn,
            "SELECT message_id, ordinal, type, call_id, data FROM session_part",
            "message_id",
            " ORDER BY ordinal",
            allowed_messages,
            "read session_part",
            |r| {
                let message_id: String = r.get(0)?;
                let data = parse_data_col(r.get::<_, String>(4)?)?;
                let kind = r
                    .get::<_, Option<String>>(2)?
                    .or_else(|| data.get("type").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| "unknown".to_string());
                let call_id = r.get::<_, Option<String>>(3)?.or_else(|| {
                    data.get("callID")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
                let ordinal: i64 = r.get(1)?;
                v2.entry(message_id).or_default().insert(
                    ordinal,
                    OcPart {
                        kind,
                        call_id,
                        data,
                    },
                );
                Ok(())
            },
        )?;
    }

    let mut out: BTreeMap<String, Vec<OcPart>> = BTreeMap::new();
    for (mid, parts) in legacy {
        out.entry(mid)
            .or_default()
            .extend(parts.into_iter().map(|(_, p)| p));
    }
    for (mid, parts) in v2 {
        // v2 wins for messages present in both families.
        out.insert(mid, parts.into_values().collect());
    }
    Ok(out)
}

/// Parse a data column inside a rusqlite row closure.
fn parse_data_col(raw: String) -> std::result::Result<Value, rusqlite::Error> {
    serde_json::from_str(&raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            usize::MAX,
            rusqlite::types::Type::Text,
            Box::new(e),
        )
    })
}

fn make_part(
    msg_uuid: &Uuid,
    session_id: &str,
    part_seq: u64,
    kind: PartKind,
    fill: impl FnOnce(&mut PartRecord),
) -> PartRecord {
    let mut p = PartRecord {
        v: RECORD_VERSION,
        id: ids::part_id(*msg_uuid, part_seq, kind.as_str()).to_string(),
        message_id: msg_uuid.to_string(),
        session_id: session_id.to_string(),
        seq: part_seq,
        kind,
        text: None,
        media_id: None,
        tool_call_id: None,
        tool_name: None,
        arguments: None,
        is_error: None,
        duration_ms: None,
        metadata: Map::new(),
        extra: Map::new(),
    };
    fill(&mut p);
    p
}

/// Emit one text-bearing part, chunking its text when it exceeds
/// `chunk_bytes` (oversized payloads become `part_chunk` records).
#[allow(clippy::too_many_arguments)]
fn emit_text_part(
    msg_uuid: &Uuid,
    session_id: &str,
    part_seq: u64,
    kind: PartKind,
    text: Option<&str>,
    chunk_bytes: u64,
    redact: bool,
    records: &mut Vec<Record>,
) {
    let cleaned: Option<String> = text.map(|t| {
        if redact {
            crate::redact::redact_text(t).0
        } else {
            t.to_string()
        }
    });
    let mut part = make_part(msg_uuid, session_id, part_seq, kind, |p| {
        p.text = cleaned;
    });
    // take() moves the text out; when it does not need chunking it must go
    // back, or every ordinary text part would stage without its content.
    let taken = part.text.take();
    if let Some(t) = taken.as_deref()
        && crate::chunks::needs_chunking(t.len() as u64, chunk_bytes)
    {
        part.metadata.insert("chunked".into(), Value::Bool(true));
        let pid = Uuid::parse_str(&part.id).unwrap_or_default();
        for ch in crate::chunks::part_chunks(&pid, msg_uuid, session_id, part_seq, t, chunk_bytes) {
            records.push(Record::PartChunk(ch));
        }
    } else {
        part.text = taken;
    }
    records.push(Record::Part(part));
}

/// Map one opencode part row into canonical part record(s).
/// Returns the next free part seq.
#[allow(clippy::too_many_arguments)]
fn build_part_records(
    msg_uuid: &Uuid,
    session_id: &str,
    part_seq: u64,
    part: &OcPart,
    chunk_bytes: u64,
    redact: bool,
    records: &mut Vec<Record>,
) -> Result<u64> {
    let data = &part.data;
    match part.kind.as_str() {
        "text" => {
            emit_text_part(
                msg_uuid,
                session_id,
                part_seq,
                PartKind::Text,
                data.get("text").and_then(Value::as_str),
                chunk_bytes,
                redact,
                records,
            );
            Ok(part_seq + 1)
        }
        "reasoning" => {
            emit_text_part(
                msg_uuid,
                session_id,
                part_seq,
                PartKind::Thinking,
                data.get("text").and_then(Value::as_str),
                chunk_bytes,
                redact,
                records,
            );
            Ok(part_seq + 1)
        }
        "tool" => {
            let state = data.get("state").filter(|s| !s.is_null());
            let status = state
                .and_then(|s| s.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("pending");
            let is_error = match status {
                "error" => Some(true),
                _ => Some(false),
            };
            // Tool call part: id preserved verbatim.
            records.push(Record::Part(make_part(
                msg_uuid,
                session_id,
                part_seq,
                PartKind::ToolCall,
                |p| {
                    p.tool_call_id = part.call_id.clone();
                    p.tool_name = data.get("tool").and_then(Value::as_str).map(str::to_string);
                    p.arguments = state
                        .and_then(|s| s.get("input"))
                        .filter(|v| !v.is_null())
                        .cloned()
                        .map(|v| {
                            if redact {
                                crate::redact::redact_value(&v).0
                            } else {
                                v
                            }
                        });
                    p.metadata
                        .insert("status".into(), Value::String(status.to_string()));
                },
            )));
            // Tool result part when the state carries output.
            let output = state.and_then(|s| s.get("output")).filter(|v| !v.is_null());
            if output.is_some() {
                let text = output
                    .map(|o| match o {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .map(|t| {
                        if redact {
                            crate::redact::redact_text(&t).0
                        } else {
                            t
                        }
                    });
                let mut result = make_part(
                    msg_uuid,
                    session_id,
                    part_seq + 1,
                    PartKind::ToolResult,
                    |p| {
                        p.tool_call_id = part.call_id.clone();
                        p.tool_name = data.get("tool").and_then(Value::as_str).map(str::to_string);
                        p.is_error = is_error;
                    },
                );
                if let Some(t) = text.as_ref()
                    && crate::chunks::needs_chunking(t.len() as u64, chunk_bytes)
                {
                    result.metadata.insert("chunked".into(), Value::Bool(true));
                    let pid = Uuid::parse_str(&result.id).unwrap_or_default();
                    for ch in crate::chunks::part_chunks(
                        &pid,
                        msg_uuid,
                        session_id,
                        part_seq + 1,
                        t,
                        chunk_bytes,
                    ) {
                        records.push(Record::PartChunk(ch));
                    }
                } else {
                    result.text = text;
                }
                records.push(Record::Part(result));
                Ok(part_seq + 2)
            } else {
                Ok(part_seq + 1)
            }
        }
        _ => {
            // step-start, patch, file, and any future kind: preserve the row.
            records.push(Record::Part(make_part(
                msg_uuid,
                session_id,
                part_seq,
                PartKind::Other,
                |p| {
                    p.text = data.get("text").and_then(Value::as_str).map(|text| {
                        if redact {
                            crate::redact::redact_text(text).0
                        } else {
                            text.to_string()
                        }
                    });
                    p.metadata.insert(
                        "opencode_part_type".into(),
                        Value::String(part.kind.clone()),
                    );
                    if let Some(obj) = data.as_object() {
                        for (k, v) in obj {
                            if k != "type" {
                                p.extra.insert(k.clone(), v.clone());
                            }
                        }
                    }
                },
            )));
            Ok(part_seq + 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opencode::{detect, open_readonly};

    fn mapper() -> OpencodeMapper {
        OpencodeMapper::new(ids::source_id("opencode", "/fixtures/opencode"))
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/opencode")
            .join(name)
    }

    fn map_fixture(name: &str) -> Vec<SessionFragment> {
        let path = fixture(name);
        let schema = detect(&path).unwrap();
        let conn = open_readonly(&path).unwrap();
        mapper().map_conn(&conn, schema).unwrap()
    }

    #[test]
    fn parse_model_handles_json_and_legacy_forms() {
        assert_eq!(
            parse_model(r#"{"id":"mimo-v2.5","providerID":"opencode-go","variant":"default"}"#),
            (Some("opencode-go".into()), Some("mimo-v2.5".into()))
        );
        // Slashes are part of the model id, not a provider separator.
        assert_eq!(
            parse_model(r#"{"id":"stealth/ox-alpha","providerID":"openrouter"}"#),
            (Some("openrouter".into()), Some("stealth/ox-alpha".into()))
        );
        assert_eq!(
            parse_model("opencode/example-model"),
            (Some("opencode".into()), Some("example-model".into()))
        );
        assert_eq!(parse_model("bare-model"), (None, Some("bare-model".into())));
        assert_eq!(parse_model(""), (None, None));
    }

    #[test]
    fn v2_json_model_column_parses_to_provider_and_id() {
        let tmp = tempfile::NamedTempFile::with_suffix(".db").unwrap();
        let conn = rusqlite::Connection::open(tmp.path()).unwrap();
        conn.execute_batch(
            "CREATE TABLE session_v2 (
              id TEXT PRIMARY KEY, project_id TEXT, workspace_id TEXT, parent_id TEXT,
              fork_session_id TEXT, slug TEXT, directory TEXT, title TEXT, version INTEGER,
              cost REAL, tokens_input INTEGER, tokens_output INTEGER,
              agent TEXT, model TEXT, time_created INTEGER, time_updated INTEGER);
             CREATE TABLE session_message (
              id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER,
              time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE session_part (
              message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT,
              time_created INTEGER, time_updated INTEGER, data TEXT);",
        )
        .unwrap();
        let t = 1_761_984_000_000i64;
        conn.execute(
            "INSERT INTO session_v2 VALUES ('s1','p1','w1',NULL,NULL,'slug','/home/dev/x','t',2,0,0,0,'build',?1,?2,?2)",
            rusqlite::params![
                r#"{"id":"mimo-v2.5","providerID":"opencode-go","variant":"default"}"#,
                t
            ],
        )
        .unwrap();
        drop(conn);

        let frags = mapper().map_db(tmp.path()).unwrap();
        assert_eq!(frags.len(), 1);
        let Record::Session(s) = &frags[0].records[0] else {
            panic!("session first")
        };
        assert_eq!(s.model_provider.as_deref(), Some("opencode-go"));
        assert_eq!(s.model_id.as_deref(), Some("mimo-v2.5"));
    }

    #[test]
    fn legacy_db_maps_one_session() {
        let frags = map_fixture("legacy.db");
        assert_eq!(frags.len(), 1);
        let frag = &frags[0];
        let Record::Session(s) = &frag.records[0] else {
            panic!("first record is session")
        };
        assert_eq!(s.source_kind, "opencode");
        assert_eq!(s.external_id.as_deref(), Some("sess-0001"));
        assert_eq!(s.title.as_deref(), Some("Synthetic session 0001"));
        assert_eq!(s.cwd.as_deref(), Some("/home/dev/example-project"));
        assert_eq!(s.model_provider.as_deref(), Some("opencode"));
        assert_eq!(s.model_id.as_deref(), Some("example-model"));
        assert_eq!(s.agent.as_deref(), Some("build"));
        assert_eq!(s.cost.as_deref(), Some("0.01"));
        let tokens = s.tokens.as_ref().unwrap();
        assert_eq!(tokens.input, Some(120));
        assert_eq!(tokens.output, Some(60));

        let msgs: Vec<&MessageRecord> = frag
            .records
            .iter()
            .filter_map(|r| match r {
                Record::Message(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[0].seq, 0);
        assert_eq!(msgs[1].seq, 1);

        // Tool call derived from the tool part, with the call id preserved.
        let parts: Vec<&PartRecord> = frag
            .records
            .iter()
            .filter_map(|r| match r {
                Record::Part(p) => Some(p),
                _ => None,
            })
            .collect();
        let call = parts
            .iter()
            .find(|p| p.kind == PartKind::ToolCall)
            .expect("tool call part");
        assert_eq!(call.tool_call_id.as_deref(), Some("call-0001"));
        assert_eq!(call.tool_name.as_deref(), Some("bash"));
        assert_eq!(
            call.arguments
                .as_ref()
                .and_then(|a| a.get("command"))
                .and_then(Value::as_str),
            Some("git diff")
        );
        let result = parts
            .iter()
            .find(|p| p.kind == PartKind::ToolResult)
            .expect("tool result part");
        assert_eq!(result.tool_call_id.as_deref(), Some("call-0001"));
        assert_eq!(result.is_error, Some(false));
        assert!(result.text.as_deref().unwrap().contains("fake line"));
        // Ordinary text parts must keep their content (regression: a text
        // part whose text was taken for the chunking check and never put
        // back used to stage empty).
        let text = parts
            .iter()
            .find(|p| p.kind == PartKind::Text)
            .expect("text part");
        assert!(
            text.text.as_deref().is_some_and(|t| !t.trim().is_empty()),
            "text part lost its content"
        );
    }

    #[test]
    fn v2_db_maps_same_shape() {
        let frags = map_fixture("v2.db");
        assert_eq!(frags.len(), 1);
        let frag = &frags[0];
        let Record::Session(s) = &frag.records[0] else {
            panic!("session first")
        };
        assert_eq!(s.external_id.as_deref(), Some("sess-0002"));
        // v2-only columns survive as metadata.
        assert_eq!(
            s.metadata.get("workspace_id").and_then(Value::as_str),
            Some("ws-1")
        );
        let msgs = frag
            .records
            .iter()
            .filter(|r| matches!(r, Record::Message(_)))
            .count();
        assert_eq!(msgs, 2);
        let call = frag
            .records
            .iter()
            .find_map(|r| match r {
                Record::Part(p) if p.kind == PartKind::ToolCall => Some(p),
                _ => None,
            })
            .expect("tool call");
        assert_eq!(call.tool_call_id.as_deref(), Some("call-0002"));
    }

    #[test]
    fn both_db_reconciles_without_duplicates() {
        let frags = map_fixture("both.db");
        // Two external sessions exist in both families; each materializes once.
        assert_eq!(frags.len(), 2);
        for frag in &frags {
            let sessions = frag
                .records
                .iter()
                .filter(|r| matches!(r, Record::Session(_)))
                .count();
            assert_eq!(sessions, 1);
            let msgs: Vec<&MessageRecord> = frag
                .records
                .iter()
                .filter_map(|r| match r {
                    Record::Message(m) => Some(m),
                    _ => None,
                })
                .collect();
            // user + assistant, not four (2 families x 2).
            assert_eq!(msgs.len(), 2, "duplicate messages in {}", frag.session_id);
            let ext: Vec<&str> = msgs
                .iter()
                .filter_map(|m| m.external_id.as_deref())
                .collect();
            assert_eq!(ext.len(), 2);
        }
        // Part sets are not duplicated either: 5 parts -> step-start, text,
        // reasoning, tool (call+result), patch = 6 records for the assistant.
        let frag = &frags[0];
        let parts = frag
            .records
            .iter()
            .filter(|r| matches!(r, Record::Part(_)))
            .count();
        // user text part (1) + assistant 6 = 7.
        assert_eq!(parts, 7, "duplicate parts in {}", frag.session_id);
    }

    #[test]
    fn mapping_is_deterministic() {
        let a = map_fixture("both.db");
        let b = map_fixture("both.db");
        assert_eq!(
            crate::canonical::session_hash(&a[0].records).unwrap(),
            crate::canonical::session_hash(&b[0].records).unwrap()
        );
    }

    #[test]
    fn map_db_snapshots_then_maps() {
        let frags = mapper().map_db(&fixture("legacy.db")).unwrap();
        assert_eq!(frags.len(), 1);
    }

    #[test]
    fn oversized_part_text_becomes_reassemblable_chunks() {
        use crate::chunks::reassemble;
        // Tiny threshold forces chunking on the fixture's small parts.
        let path = fixture("legacy.db");
        let schema = detect(&path).unwrap();
        let conn = open_readonly(&path).unwrap();
        let frags = mapper()
            .with_chunk_bytes(16)
            .map_conn(&conn, schema)
            .unwrap();
        let frag = &frags[0];
        let chunks: Vec<crate::model::PartChunkRecord> = frag
            .records
            .iter()
            .filter_map(|r| match r {
                Record::PartChunk(c) => Some(c.clone()),
                _ => None,
            })
            .collect();
        assert!(!chunks.is_empty(), "expected chunked records");
        // Every chunked part's chunks reassemble; and no canonical line for
        // a chunk exceeds the (small) budget by much.
        let mut by_part: std::collections::BTreeMap<String, Vec<crate::model::PartChunkRecord>> =
            Default::default();
        for c in chunks {
            by_part.entry(c.part_id.clone()).or_default().push(c);
        }
        for list in by_part.values() {
            let joined = reassemble(list).unwrap();
            // Reassembly must be deterministic and lossless for the part.
            assert!(!joined.is_empty());
        }
        // Chunked part records themselves carry no text.
        for r in &frag.records {
            if let Record::Part(p) = r
                && p.metadata.get("chunked").and_then(Value::as_bool) == Some(true)
            {
                assert!(p.text.is_none());
            }
        }
    }

    #[test]
    fn tool_output_secrets_are_redacted_by_default() {
        // Build a throwaway legacy DB with a fake secret in tool output and
        // arguments (P3-6 redaction audit).
        let tmp = tempfile::NamedTempFile::with_suffix(".db").unwrap();
        let conn = rusqlite::Connection::open(tmp.path()).unwrap();
        conn.execute_batch(
            "CREATE TABLE session (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, slug TEXT,
             directory TEXT, title TEXT, version INTEGER, time_created INTEGER, time_updated INTEGER,
             agent TEXT, model TEXT, cost REAL, tokens_input INTEGER, tokens_output INTEGER, metadata TEXT);
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
        ).unwrap();
        let t = 1_761_984_000_000i64;
        conn.execute("INSERT INTO session VALUES ('s1','p1',NULL,'slug','/home/dev/x','t',1,?1,?1,'build','opencode/m',0,0,0,NULL)", [t]).unwrap();
        let user_data = serde_json::json!({"role":"user"}).to_string();
        conn.execute(
            "INSERT INTO message VALUES ('m-u','s1',?1,?1,?2)",
            rusqlite::params![t, user_data],
        )
        .unwrap();
        let tool_data = serde_json::json!({
            "type": "tool",
            "callID": "call-1",
            "tool": "bash",
            "state": {
                "status": "completed",
                "input": {"command": "curl -H 'Authorization: Bearer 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' https://example.invalid"},
                "output": "OPENAI_API_KEY=sk-snttestopenai12345678T3BlbkFJsnttestopenai9876543210\nglpat-test1234567890abcdef12345678"
            }
        }).to_string();
        conn.execute(
            "INSERT INTO part VALUES ('p1','m-u','s1',?1,?1,?2)",
            rusqlite::params![t, tool_data],
        )
        .unwrap();
        drop(conn);

        let frags = mapper().map_db(tmp.path()).unwrap();
        assert_eq!(frags.len(), 1);
        let bytes = frags[0].canonical_bytes().unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains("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"),
            "github token leaked"
        );
        assert!(
            !text.contains("sk-snttestopenai12345678T3BlbkFJsnttestopenai9876543210"),
            "openai key leaked"
        );
        assert!(
            !text.contains("glpat-test1234567890abcdef12345678"),
            "gitlab token leaked"
        );
        assert!(text.contains("«redacted:"), "no redaction markers");
        // Call id preserved.
        assert!(text.contains("call-1"));
    }

    #[test]
    fn redaction_can_be_disabled_for_audits() {
        // Sanity: with_redaction(false) keeps raw text (fixtures have no
        // secrets in message rows, so just assert the pipeline still maps).
        let frags = mapper()
            .with_redaction(false)
            .map_db(&fixture("legacy.db"))
            .unwrap();
        assert_eq!(frags.len(), 1);
    }

    #[test]
    fn credentials_are_never_read() {
        // The mapper only touches allowlisted tables; prove the fake secret
        // never surfaces in any canonical record.
        for name in ["legacy.db", "v2.db", "both.db"] {
            for frag in map_fixture(name) {
                let bytes = frag.canonical_bytes().unwrap();
                let text = String::from_utf8_lossy(&bytes);
                assert!(!text.contains("DO_NOT_INGEST_FAKE_SECRET"), "{name} leaked");
                assert!(
                    !text.contains("fake@example.invalid"),
                    "{name} leaked account"
                );
            }
        }
    }

    #[test]
    fn scoped_mapping_filters_sql_before_parsing_excluded_rows() {
        let tmp = tempfile::NamedTempFile::with_suffix(".db").unwrap();
        let conn = rusqlite::Connection::open(tmp.path()).unwrap();
        conn.execute_batch(
            "CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT, directory TEXT,
               agent TEXT, model TEXT, cost REAL, tokens_input INTEGER, tokens_output INTEGER,
               parent_id TEXT, time_created INTEGER, time_updated INTEGER, metadata TEXT);
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT,
               time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT,
               time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE session_v2 (id TEXT PRIMARY KEY, title TEXT, directory TEXT,
               agent TEXT, model TEXT, cost REAL, tokens_input INTEGER, tokens_output INTEGER,
               parent_id TEXT, time_created INTEGER, time_updated INTEGER, slug TEXT,
               workspace_id TEXT, fork_session_id TEXT, version TEXT);
             CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
               time_created INTEGER, seq INTEGER, data TEXT);
             CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INTEGER,
               type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
        )
        .unwrap();
        let t = 1_761_984_000_000i64;
        for (id, dir) in [("s-legacy-in", "/repo"), ("s-legacy-out", "/other")] {
            conn.execute(
                "INSERT INTO session VALUES (?1,'t',?2,'build','opencode/m',0,0,0,NULL,?3,?3,NULL)",
                rusqlite::params![id, dir, t],
            )
            .unwrap();
            let valid = id == "s-legacy-in";
            let msg_data = if valid {
                r#"{"role":"user"}"#
            } else {
                "not-json"
            };
            let part_data = if valid {
                r#"{"type":"text","text":"legacy in scope"}"#
            } else {
                "not-json"
            };
            let mid = format!("{id}-m");
            let pid = format!("{id}-p");
            conn.execute(
                "INSERT INTO message VALUES (?1,?2,?3,?3,?4)",
                rusqlite::params![mid, id, t, msg_data],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO part VALUES (?1,?2,?3,?4,?4,?5)",
                rusqlite::params![pid, mid, id, t, part_data],
            )
            .unwrap();
        }
        for (id, dir) in [("s-v2-in", "/repo"), ("s-v2-out", "/other")] {
            conn.execute(
                "INSERT INTO session_v2 VALUES (?1,'t',?2,'build','opencode/m',0,0,0,NULL,?3,?3,'slug',NULL,NULL,'1')",
                rusqlite::params![id, dir, t],
            )
            .unwrap();
            let valid = id == "s-v2-in";
            let msg_data = if valid {
                r#"{"role":"user"}"#
            } else {
                "not-json"
            };
            let part_data = if valid {
                r#"{"type":"text","text":"v2 in scope"}"#
            } else {
                "not-json"
            };
            let mid = format!("{id}-m");
            conn.execute(
                "INSERT INTO session_message VALUES (?1,?2,'user',?3,0,?4)",
                rusqlite::params![mid, id, t, msg_data],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO session_part VALUES (?1,?2,0,'text',NULL,?3,?3,?4)",
                rusqlite::params![mid, id, t, part_data],
            )
            .unwrap();
        }
        drop(conn);

        let (frags, outside) = mapper()
            .with_redaction(false)
            .map_db_auto_scoped(tmp.path(), |dir| dir == Path::new("/repo"))
            .unwrap();
        assert_eq!(outside, 2);
        assert_eq!(frags.len(), 2);
        let mut external_ids: Vec<String> = frags
            .iter()
            .map(|f| match &f.records[0] {
                Record::Session(s) => s.external_id.clone().unwrap(),
                _ => panic!("session first"),
            })
            .collect();
        external_ids.sort();
        assert_eq!(external_ids, ["s-legacy-in", "s-v2-in"]);
        let text: Vec<String> = frags
            .iter()
            .map(|f| String::from_utf8_lossy(&f.canonical_bytes().unwrap()).into_owned())
            .collect();
        assert!(text.iter().any(|t| t.contains("legacy in scope")));
        assert!(text.iter().any(|t| t.contains("v2 in scope")));
    }

    #[test]
    fn inline_redaction_matches_redact_record_post_pass() {
        let tmp = tempfile::NamedTempFile::with_suffix(".db").unwrap();
        let conn = rusqlite::Connection::open(tmp.path()).unwrap();
        conn.execute_batch(
            "CREATE TABLE session (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, slug TEXT,
               directory TEXT, title TEXT, version INTEGER, time_created INTEGER, time_updated INTEGER,
               agent TEXT, model TEXT, cost REAL, tokens_input INTEGER, tokens_output INTEGER, metadata TEXT);
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT,
               time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT,
               time_created INTEGER, time_updated INTEGER, data TEXT);",
        )
        .unwrap();
        let gh = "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";
        let openai = "sk-snttestopenai12345678T3BlbkFJsnttestopenai9876543210";
        let t = 1_761_984_000_000i64;
        conn.execute(
            "INSERT INTO session VALUES ('s1','p1',NULL,'slug',?1,?2,1,?3,?3,?4,?5,0,0,0,NULL)",
            rusqlite::params![
                format!("/home/dev/{gh}"),
                format!("title {gh}"),
                t,
                format!("agent {gh}"),
                format!("{gh}/model-id"),
            ],
        )
        .unwrap();
        let msg1 = serde_json::json!({"role": format!("user {gh}")}).to_string();
        conn.execute(
            "INSERT INTO message VALUES ('m1','s1',?1,?1,?2)",
            rusqlite::params![t, msg1],
        )
        .unwrap();
        let text_part = serde_json::json!({
            "type": "text",
            "text": format!("hello {gh}"),
        })
        .to_string();
        let reasoning_part = serde_json::json!({
            "type": "reasoning",
            "text": format!("think {gh}"),
        })
        .to_string();
        let tool_part = serde_json::json!({
            "type": "tool",
            "callID": format!("call-{gh}"),
            "tool": format!("bash {gh}"),
            "state": {
                "status": "completed",
                "input": {"command": format!("curl -H 'Authorization: Bearer {gh}' x")},
                "output": format!("OPENAI_API_KEY={openai}"),
            },
        })
        .to_string();
        for (pid, data) in [
            ("p-text", text_part),
            ("p-reasoning", reasoning_part),
            ("p-tool", tool_part),
        ] {
            conn.execute(
                "INSERT INTO part VALUES (?1,'m1','s1',?2,?2,?3)",
                rusqlite::params![pid, t, data],
            )
            .unwrap();
        }
        let msg2 = serde_json::json!({
            "role": format!("assistant {gh}"),
            "text": format!("no parts {gh}"),
        })
        .to_string();
        conn.execute(
            "INSERT INTO message VALUES ('m2','s1',?1,?1,?2)",
            rusqlite::params![t, msg2],
        )
        .unwrap();
        drop(conn);

        let mut post = mapper().with_redaction(false).map_db(tmp.path()).unwrap();
        let mut redactions = 0usize;
        for frag in &mut post {
            for record in &mut frag.records {
                redactions += crate::redact::redact_record(record);
            }
        }
        assert!(redactions >= 10, "expected redactions, got {redactions}");
        let inline = mapper().map_db(tmp.path()).unwrap();
        assert_eq!(post.len(), 1);
        assert_eq!(inline.len(), 1);
        assert_eq!(
            post[0].canonical_bytes().unwrap(),
            inline[0].canonical_bytes().unwrap(),
            "inline mapper redaction differs from redact_record post-pass"
        );
        let bytes = inline[0].canonical_bytes().unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(gh), "github token leaked:\n{text}");
        assert!(!text.contains(openai), "openai key leaked:\n{text}");
        assert!(text.contains("«redacted:"));
    }
}
