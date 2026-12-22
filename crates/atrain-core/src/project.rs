//! Pure projection of a sealed shard into query-DB rows.
//!
//! This is the single source of truth for how a shard projects into the
//! schema-v1 query DB (mirrored by `query.rs :: insert_records`). It is pure
//! (no filesystem, no SQLite) so the same code runs natively and in wasm:
//! the web viewer decodes shards with it and inserts the resulting rows into
//! wa-sqlite, instead of re-implementing projection rules in TypeScript.
//!
//! Invariant: `project_shard` output applied to the schema in
//! `query.rs :: migrate` must produce the same rows as the CLI's
//! `QueryDb::apply_shard` (checked by the golden test in `atrain-wasm`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::archive::{decompress_shard, parse_record_stream};
use crate::canonical::{file_hash, session_hash};
use crate::error::{Error, Result};
use crate::model::{PartKind, Record, normalize_model_fields};

/// Row for the `shards` table (path/about applied_at are supplied by caller).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShardRow {
    pub shard_id: String,
    pub record_codec: String,
    pub logical_sha256: String,
    pub file_sha256: String,
    pub bytes: i64,
    pub uncompressed_bytes: i64,
    pub record_count: i64,
    pub session_count: i64,
    pub session_first_started_at: i64,
    pub session_last_started_at: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRow {
    pub id: String,
    pub source_kind: String,
    pub project_id: Option<String>,
    pub external_id: Option<String>,
    pub parent_session_id: Option<String>,
    pub root_session_id: Option<String>,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub agent: Option<String>,
    pub model_provider: Option<String>,
    pub model_id: Option<String>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub tokens_json: Option<String>,
    pub cost_usd: Option<String>,
    pub raw_path: Option<String>,
    pub raw_hash: Option<String>,
    pub record_count: i64,
    pub message_count: i64,
    pub session_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRow {
    pub id: String,
    pub session_id: String,
    pub seq: i64,
    #[serde(rename = "type")]
    pub event_type: String,
    pub timestamp: i64,
    pub data_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageRow {
    pub id: String,
    pub session_id: String,
    pub external_id: Option<String>,
    pub seq: i64,
    pub parent_id: Option<String>,
    pub role: String,
    pub timestamp: i64,
    pub model_provider: Option<String>,
    pub model_id: Option<String>,
    pub stop_reason: Option<String>,
    pub duration_ms: Option<i64>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cache_read_tokens: Option<i64>,
    pub cache_write_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
    pub total_tokens: Option<i64>,
    pub cost_usd: Option<String>,
    pub response_id: Option<String>,
    pub metadata_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartRow {
    pub id: String,
    pub message_id: String,
    pub session_id: String,
    pub seq: i64,
    pub kind: String,
    pub text: Option<String>,
    pub media_id: Option<String>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub tool_args_json: Option<String>,
    pub is_error: Option<i64>,
    pub duration_ms: Option<i64>,
    pub metadata_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FtsRow {
    pub part_id: String,
    pub session_id: String,
    pub tool_name: String,
    pub text: String,
}

/// Everything one shard contributes to the query DB.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShardProjection {
    pub shard: ShardRow,
    pub sessions: Vec<SessionRow>,
    pub events: Vec<EventRow>,
    pub messages: Vec<MessageRow>,
    pub parts: Vec<PartRow>,
    pub fts: Vec<FtsRow>,
    /// Session ids touched by this shard; the caller recounts their
    /// `message_count`/`record_count` from the tables afterwards (query.rs
    /// does the same so incremental/delta shards do not shrink counts).
    pub touched_sessions: Vec<String>,
}

/// Extract the system prompt a message carries in its `extra` map (pi keeps
/// it in `sections`). Mirrors `query.rs :: system_prompt_text`.
pub fn system_prompt_text(extra: &Map<String, Value>) -> Option<String> {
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

fn part_kind_str(kind: &PartKind) -> String {
    kind.as_str().to_string()
}

/// Decode compressed shard bytes and project them into query-DB rows.
pub fn project_shard(compressed: &[u8]) -> Result<ShardProjection> {
    let stream_bytes = decompress_shard(compressed)?;
    let records = parse_record_stream(&stream_bytes)?;
    project_records(&records, compressed, stream_bytes.len())
}

/// Project already-parsed records (the caller knows the compressed size).
pub fn project_records(
    records: &[Record],
    compressed: &[u8],
    uncompressed_bytes: usize,
) -> Result<ShardProjection> {
    let (Some(Record::ShardHeader(header)), Some(Record::ShardFooter(footer))) =
        (records.first(), records.last())
    else {
        return Err(Error::Integrity(
            "shard must start with shard_header and end with shard_footer".into(),
        ));
    };
    if footer.record_count != records.len() as u64 {
        return Err(Error::Integrity(format!(
            "shard {}: footer record_count {} != actual {}",
            header.shard_id,
            footer.record_count,
            records.len()
        )));
    }

    let session_starts: Vec<i64> = records
        .iter()
        .filter_map(|r| match r {
            Record::Session(s) => Some(s.started_at),
            _ => None,
        })
        .collect();
    let session_count = session_starts.len() as i64;
    if footer.session_count != session_count as u64 {
        return Err(Error::Integrity(format!(
            "shard {}: footer session_count {} != actual {}",
            header.shard_id, footer.session_count, session_count
        )));
    }

    let shard = ShardRow {
        shard_id: header.shard_id.clone(),
        record_codec: header.record_codec.clone(),
        logical_sha256: footer.logical_sha256.clone(),
        file_sha256: file_hash(compressed),
        bytes: compressed.len() as i64,
        uncompressed_bytes: uncompressed_bytes as i64,
        record_count: records.len() as i64,
        session_count,
        session_first_started_at: session_starts.iter().copied().min().unwrap_or(0),
        session_last_started_at: session_starts.iter().copied().max().unwrap_or(0),
        created_at: header.created_at,
    };

    // Per-session rollups, mirroring query.rs: hash/counts cover this shard's
    // records for the session; the caller recounts totals after inserts.
    let mut per_session: std::collections::BTreeMap<String, Vec<Record>> = Default::default();
    for record in records {
        if let Some(sid) = record.session_id() {
            per_session
                .entry(sid.to_string())
                .or_default()
                .push(record.clone());
        }
    }
    let mut stats: std::collections::BTreeMap<String, (u64, u64, String)> = Default::default();
    for (sid, recs) in &per_session {
        let message_count = recs
            .iter()
            .filter(|r| matches!(r, Record::Message(_)))
            .count() as u64;
        let hash = session_hash(recs)?;
        stats.insert(sid.clone(), (recs.len() as u64, message_count, hash));
    }

    let mut out = ShardProjection {
        shard,
        sessions: Vec::new(),
        events: Vec::new(),
        messages: Vec::new(),
        parts: Vec::new(),
        fts: Vec::new(),
        touched_sessions: per_session.keys().cloned().collect(),
    };

    for record in records {
        match record {
            Record::Session(s) => {
                let (record_count, message_count, hash) =
                    stats.get(&s.id).cloned().unwrap_or((0, 0, String::new()));
                let (model_provider, model_id) =
                    normalize_model_fields(s.model_provider.as_deref(), s.model_id.as_deref());
                out.sessions.push(SessionRow {
                    id: s.id.clone(),
                    source_kind: s.source_kind.clone(),
                    project_id: s.project_id.clone(),
                    external_id: s.external_id.clone(),
                    parent_session_id: s.parent_session_id.clone(),
                    root_session_id: s.root_session_id.clone(),
                    title: s.title.clone(),
                    cwd: s.cwd.clone(),
                    agent: s.agent.clone(),
                    model_provider,
                    model_id,
                    started_at: s.started_at,
                    ended_at: s.ended_at,
                    tokens_json: s
                        .tokens
                        .as_ref()
                        .map(|t| serde_json::to_string(t).unwrap_or_default()),
                    cost_usd: s.cost.clone(),
                    raw_path: s.raw_path.clone(),
                    raw_hash: s.raw_hash.clone(),
                    record_count: record_count as i64,
                    message_count: message_count as i64,
                    session_hash: hash,
                });
            }
            Record::SessionEvent(e) => {
                out.events.push(EventRow {
                    id: e.id.clone(),
                    session_id: e.session_id.clone(),
                    seq: e.seq as i64,
                    event_type: e.event_type.clone(),
                    timestamp: e.timestamp,
                    data_json: e.data.to_string(),
                });
            }
            Record::Message(m) => {
                let tokens = m.tokens.as_ref();
                let (model_provider, model_id) =
                    normalize_model_fields(m.model_provider.as_deref(), m.model_id.as_deref());
                out.messages.push(MessageRow {
                    id: m.id.clone(),
                    session_id: m.session_id.clone(),
                    external_id: m.external_id.clone(),
                    seq: m.seq as i64,
                    parent_id: m.parent_id.clone(),
                    role: m.role.clone(),
                    timestamp: m.timestamp,
                    model_provider,
                    model_id,
                    stop_reason: m.stop_reason.clone(),
                    duration_ms: m.duration_ms,
                    input_tokens: tokens.and_then(|t| t.input.map(|v| v as i64)),
                    output_tokens: tokens.and_then(|t| t.output.map(|v| v as i64)),
                    cache_read_tokens: tokens.and_then(|t| t.cache_read.map(|v| v as i64)),
                    cache_write_tokens: tokens.and_then(|t| t.cache_write.map(|v| v as i64)),
                    reasoning_tokens: tokens.and_then(|t| t.reasoning.map(|v| v as i64)),
                    total_tokens: tokens.and_then(|t| t.total.map(|v| v as i64)),
                    cost_usd: m.cost.clone(),
                    response_id: m.response_id.clone(),
                    metadata_json: if m.metadata.is_empty() {
                        None
                    } else {
                        Some(serde_json::to_string(&m.metadata)?)
                    },
                });
                if let Some(text) = system_prompt_text(&m.extra) {
                    let part_id = format!("{}:system-prompt", m.id);
                    out.parts.push(PartRow {
                        id: part_id.clone(),
                        message_id: m.id.clone(),
                        session_id: m.session_id.clone(),
                        seq: 0,
                        kind: "text".into(),
                        text: Some(text.clone()),
                        media_id: None,
                        tool_call_id: None,
                        tool_name: None,
                        tool_args_json: None,
                        is_error: None,
                        duration_ms: None,
                        metadata_json: None,
                    });
                    out.fts.push(FtsRow {
                        part_id,
                        session_id: m.session_id.clone(),
                        tool_name: String::new(),
                        text,
                    });
                }
            }
            Record::Part(p) => {
                out.parts.push(PartRow {
                    id: p.id.clone(),
                    message_id: p.message_id.clone(),
                    session_id: p.session_id.clone(),
                    seq: p.seq as i64,
                    kind: part_kind_str(&p.kind),
                    text: p.text.clone(),
                    media_id: p.media_id.clone(),
                    tool_call_id: p.tool_call_id.clone(),
                    tool_name: p.tool_name.clone(),
                    tool_args_json: p.arguments.as_ref().map(|a| a.to_string()),
                    is_error: p.is_error.map(|b| b as i64),
                    duration_ms: p.duration_ms,
                    metadata_json: if p.metadata.is_empty() {
                        None
                    } else {
                        Some(serde_json::to_string(&p.metadata)?)
                    },
                });
                let text = p.text.as_deref().unwrap_or("");
                let tool_name = p.tool_name.as_deref().unwrap_or("");
                if !text.is_empty() || !tool_name.is_empty() {
                    out.fts.push(FtsRow {
                        part_id: p.id.clone(),
                        session_id: p.session_id.clone(),
                        tool_name: tool_name.to_string(),
                        text: text.to_string(),
                    });
                }
            }
            Record::PartChunk(_)
            | Record::MediaRef(_)
            | Record::ShardHeader(_)
            | Record::ShardFooter(_) => {}
        }
    }

    Ok(out)
}

/// Deterministic `dedupe_index` equivalent for the shard catalog:
/// later lines win on duplicate shard ids, then sorted by shard_id.
pub fn dedupe_shard_ids(ids: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut map: std::collections::BTreeMap<String, String> = Default::default();
    for (id, hash) in ids {
        map.insert(id, hash);
    }
    map.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MessageRecord, RECORD_VERSION, SessionRecord, ShardFooter, ShardHeader};

    fn legacy_model_records() -> Vec<Record> {
        vec![
            Record::ShardHeader(ShardHeader {
                v: RECORD_VERSION,
                shard_id: "shard-legacy".into(),
                record_codec: "jsonl".into(),
                compression: "zstd".into(),
                dict_version: None,
                tool_version: "0.1.0".into(),
                created_at: 100,
                source_kinds: vec!["opencode".into()],
                metadata: Map::new(),
                extra: Map::new(),
            }),
            Record::Session(SessionRecord {
                v: RECORD_VERSION,
                id: "s-legacy".into(),
                source_id: "src-1".into(),
                source_kind: "opencode".into(),
                project_id: None,
                external_id: None,
                parent_session_id: None,
                root_session_id: None,
                title: Some("legacy".into()),
                cwd: None,
                agent: None,
                model_provider: None,
                model_id: Some(
                    r#"{"id":"mimo-v2.5","providerID":"opencode-go","variant":"default"}"#.into(),
                ),
                started_at: 100,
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
                id: "m-legacy".into(),
                session_id: "s-legacy".into(),
                external_id: None,
                seq: 0,
                parent_id: None,
                role: "assistant".into(),
                timestamp: 101,
                model_provider: Some(r#"{"id":"stealth"#.into()),
                model_id: Some(
                    r#"ox-alpha","providerID":"openrouter","variant":"default"}"#.into(),
                ),
                stop_reason: None,
                duration_ms: None,
                tokens: None,
                cost: None,
                response_id: None,
                metadata: Map::new(),
                extra: Map::new(),
            }),
            Record::ShardFooter(ShardFooter {
                v: RECORD_VERSION,
                record_count: 4,
                session_count: 1,
                logical_sha256: "00".into(),
                created_at: 102,
                metadata: Map::new(),
                extra: Map::new(),
            }),
        ]
    }

    #[test]
    fn projection_normalizes_legacy_raw_json_model_fields() {
        let records = legacy_model_records();
        let projection = project_records(&records, b"compressed", 123).unwrap();
        let session = &projection.sessions[0];
        assert_eq!(session.model_provider.as_deref(), Some("opencode-go"));
        assert_eq!(session.model_id.as_deref(), Some("mimo-v2.5"));
        let message = &projection.messages[0];
        assert_eq!(message.model_provider.as_deref(), Some("openrouter"));
        assert_eq!(message.model_id.as_deref(), Some("stealth/ox-alpha"));
    }

    #[test]
    fn system_prompt_joins_sections() {
        let mut extra = Map::new();
        extra.insert(
            "sections".into(),
            serde_json::json!({"preamble": "a", "rules": "b", "empty": null}),
        );
        assert_eq!(system_prompt_text(&extra).as_deref(), Some("a\n\nb"));
    }
}
