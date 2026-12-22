//! Canonical archive record model (doc/plan.md section 5.1).
//!
//! A shard is a sequence of canonical records. Every record has a `type`
//! (the enum tag below) and a format version `v`. Unknown JSON fields on any
//! record are preserved in the flattened `extra` map so forward-compatible
//! records survive a round-trip through this version of atrain.
//!
//! All timestamps are UTC epoch milliseconds. Fractional values (notably
//! cost) are decimal strings, never binary floats, so canonical bytes and
//! hashes do not depend on float formatting.
//!
//! Canonical serialization (P1-2): one canonical JSON object per line with
//! sorted keys (RFC 8785 JCS as reference), UTF-8, no insignificant
//! whitespace, trailing newline.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Current archive record format version.
pub const RECORD_VERSION: u32 = 1;

fn default_v() -> u32 {
    RECORD_VERSION
}

/// Token usage counts. All fields nullable; atrain never derives cost when
/// the source does not report it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

/// One agent session. The first record of a session's record run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    #[serde(default = "default_v")]
    pub v: u32,
    /// Stable atrain session ID (uuid v5).
    pub id: String,
    /// Stable atrain source ID (uuid v5).
    pub source_id: String,
    /// `pi` | `pig` | `opencode` | future source kinds.
    pub source_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    /// UTC epoch ms.
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<Usage>,
    /// Decimal string, e.g. `"0.0003729"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
    /// Unknown fields, preserved for forward compatibility.
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
}

/// Non-message session event (`model_change`, `thinking_level_change`,
/// `context_edit`, compaction, unknown future event types, ...).
///
/// Note: the plan's table calls the inner event kind `type`, but the record
/// tag already owns the `type` key; the event kind lives in `event_type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionEventRecord {
    #[serde(default = "default_v")]
    pub v: u32,
    pub id: String,
    pub session_id: String,
    /// Position within the session record run.
    pub seq: u64,
    /// Event kind: `model_change`, `thinking_level_change`, ...
    pub event_type: String,
    /// UTC epoch ms.
    pub timestamp: i64,
    /// Raw event payload (normalized adapter output).
    pub data: Value,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
}

/// One message. Roles: `user`, `assistant`, `system`, `tool_result`
/// (source-specific spellings are normalized by adapters).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageRecord {
    #[serde(default = "default_v")]
    pub v: u32,
    pub id: String,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    /// Position of this message within the session.
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub role: String,
    /// UTC epoch ms.
    pub timestamp: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<Usage>,
    /// Decimal string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_id: Option<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
}

/// Ordered content part kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Text,
    Thinking,
    ToolCall,
    ToolResult,
    Image,
    /// Any kind this version does not know about (value preserved in `extra`).
    #[serde(other)]
    Other,
}

impl PartKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            PartKind::Text => "text",
            PartKind::Thinking => "thinking",
            PartKind::ToolCall => "tool_call",
            PartKind::ToolResult => "tool_result",
            PartKind::Image => "image",
            PartKind::Other => "other",
        }
    }
}

/// Ordered content inside a message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartRecord {
    #[serde(default = "default_v")]
    pub v: u32,
    pub id: String,
    pub message_id: String,
    pub session_id: String,
    /// Position within the message's parts.
    pub seq: u64,
    pub kind: PartKind,
    /// Normal-size text content. Oversized text becomes `part_chunk` records
    /// instead (see `max_record_bytes`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Set for image parts; bytes live in media packs, never inline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
}

/// One ordered chunk of an oversized text/JSON part. Chunks are ordered by
/// `chunk_index` and reassembled exactly by readers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartChunkRecord {
    #[serde(default = "default_v")]
    pub v: u32,
    pub part_id: String,
    pub message_id: String,
    pub session_id: String,
    pub seq: u64,
    pub chunk_index: u64,
    pub chunk_count: u64,
    /// Byte offset of `text` within the reassembled payload.
    pub offset: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
}

/// Reference to a binary media blob in a media pack. Pack location comes
/// from `media.index.jsonl`; no media bytes live in the record stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaRefRecord {
    #[serde(default = "default_v")]
    pub v: u32,
    /// blake3(content), hex.
    pub id: String,
    /// e.g. `image/png`.
    pub media_type: String,
    pub raw_size: u64,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
}

/// First record of a shard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShardHeader {
    #[serde(default = "default_v")]
    pub v: u32,
    /// Time-ordered, machine-scoped shard ID, e.g.
    /// `2026-12-10T01-04-55Z-abcd1234-0001`.
    pub shard_id: String,
    /// `jsonl` | `cbor`.
    pub record_codec: String,
    /// `zstd`.
    pub compression: String,
    /// zstd dictionary version, if one was used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dict_version: Option<String>,
    /// atrain tool version that sealed this shard.
    pub tool_version: String,
    /// UTC epoch ms.
    pub created_at: i64,
    /// Source kinds present in this shard, e.g. `["pi", "pig"]`.
    pub source_kinds: Vec<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
}

/// Last record of a shard. `record_count` counts every record line in the
/// shard including header and footer; `session_count` counts `session`
/// records. `logical_sha256` is blake3 (hex) over the uncompressed canonical
/// record bytes **excluding the footer**.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShardFooter {
    #[serde(default = "default_v")]
    pub v: u32,
    pub record_count: u64,
    pub session_count: u64,
    pub logical_sha256: String,
    /// UTC epoch ms.
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
    #[serde(flatten, default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
}

/// Any canonical archive record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Record {
    ShardHeader(ShardHeader),
    Session(SessionRecord),
    SessionEvent(SessionEventRecord),
    Message(MessageRecord),
    Part(PartRecord),
    PartChunk(PartChunkRecord),
    MediaRef(MediaRefRecord),
    ShardFooter(ShardFooter),
}

impl Record {
    /// The canonical `type` tag value.
    pub fn record_type(&self) -> &'static str {
        match self {
            Record::ShardHeader(_) => "shard_header",
            Record::Session(_) => "session",
            Record::SessionEvent(_) => "session_event",
            Record::Message(_) => "message",
            Record::Part(_) => "part",
            Record::PartChunk(_) => "part_chunk",
            Record::MediaRef(_) => "media_ref",
            Record::ShardFooter(_) => "shard_footer",
        }
    }

    /// The session this record belongs to, if any.
    pub fn session_id(&self) -> Option<&str> {
        match self {
            Record::Session(r) => Some(&r.id),
            Record::SessionEvent(r) => Some(&r.session_id),
            Record::Message(r) => Some(&r.session_id),
            Record::Part(r) => Some(&r.session_id),
            Record::PartChunk(r) => Some(&r.session_id),
            Record::ShardHeader(_) | Record::MediaRef(_) | Record::ShardFooter(_) => None,
        }
    }
}

/// Parse a raw model value into `(provider, model id)`.
///
/// Current opencode databases store a JSON object such as
/// `{"id":"mimo-v2.5","providerID":"opencode-go","variant":"default"}`
/// (the model id may itself contain `/`, e.g. `stealth/ox-alpha`). Older
/// databases store `provider/id` or a bare id.
pub fn parse_model(raw: &str) -> (Option<String>, Option<String>) {
    let raw = raw.trim();
    if raw.is_empty() {
        return (None, None);
    }
    if let Some(parsed) = parse_json_model(raw) {
        return parsed;
    }
    match raw.split_once('/') {
        Some((provider, id)) if !provider.is_empty() && !id.is_empty() => {
            (Some(provider.to_string()), Some(id.to_string()))
        }
        _ => (None, Some(raw.to_string())),
    }
}

fn parse_json_model(raw: &str) -> Option<(Option<String>, Option<String>)> {
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw.trim()) else {
        return None;
    };
    let provider = obj
        .get("providerID")
        .or_else(|| obj.get("providerId"))
        .or_else(|| obj.get("provider"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let id = obj
        .get("id")
        .or_else(|| obj.get("modelID"))
        .or_else(|| obj.get("modelId"))
        .or_else(|| obj.get("model"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if provider.is_some() || id.is_some() {
        Some((provider, id))
    } else {
        None
    }
}

/// Normalize a stored `(model_provider, model_id)` pair for projection.
///
/// Shards are immutable, and older opencode ingest stored the raw model JSON
/// in `model_id` — either whole (`provider = None`) or split at the first `/`
/// inside the JSON (`provider = "{\"id\":\"stealth"`,
/// `model_id = "ox-alpha\",\"providerID\":\"openrouter\",\"variant\":\"default\"}"`).
/// Projection repairs both shapes so old archives display and aggregate the
/// same as newly mapped ones; already-normalized pairs pass through.
pub fn normalize_model_fields(
    provider: Option<&str>,
    model_id: Option<&str>,
) -> (Option<String>, Option<String>) {
    let provider = provider.map(str::trim).filter(|s| !s.is_empty());
    let model_id = model_id.map(str::trim).filter(|s| !s.is_empty());
    // Re-join a split raw JSON object before trying to parse the id alone:
    // the original value was split exactly at the `/` in the model id.
    if let Some(p) = provider
        && p.starts_with('{')
    {
        if let Some(id) = model_id
            && let Some(parsed) = parse_json_model(&format!("{p}/{id}"))
        {
            return parsed;
        }
        if let Some(parsed) = parse_json_model(p) {
            return parsed;
        }
    }
    if let Some(id) = model_id
        && let Some(parsed) = parse_json_model(id)
    {
        return parsed;
    }
    (provider.map(str::to_string), model_id.map(str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_session() -> SessionRecord {
        SessionRecord {
            v: 1,
            id: "s-1".into(),
            source_id: "src-1".into(),
            source_kind: "pi".into(),
            project_id: None,
            external_id: Some("ext-1".into()),
            parent_session_id: None,
            root_session_id: None,
            title: Some("demo".into()),
            cwd: Some("/home/dev/proj".into()),
            agent: None,
            model_provider: Some("example".into()),
            model_id: Some("model-x".into()),
            started_at: 1793109792701,
            ended_at: None,
            tokens: Some(Usage {
                input: Some(100),
                output: Some(50),
                cache_read: None,
                cache_write: None,
                reasoning: None,
                total: Some(150),
            }),
            cost: Some("0.0003729".into()),
            raw_path: None,
            raw_hash: None,
            metadata: Map::new(),
            extra: Map::new(),
        }
    }

    fn roundtrip(record: &Record) -> Record {
        let line = serde_json::to_string(record).unwrap();
        serde_json::from_str::<Record>(&line).unwrap()
    }

    #[test]
    fn roundtrip_every_variant() {
        let records = vec![
            Record::Session(sample_session()),
            Record::SessionEvent(SessionEventRecord {
                v: 1,
                id: "e-1".into(),
                session_id: "s-1".into(),
                seq: 0,
                event_type: "model_change".into(),
                timestamp: 1793109792000,
                data: serde_json::json!({"provider": "example", "modelId": "m"}),
                metadata: Map::new(),
                extra: Map::new(),
            }),
            Record::Message(MessageRecord {
                v: 1,
                id: "m-1".into(),
                session_id: "s-1".into(),
                external_id: None,
                seq: 0,
                parent_id: None,
                role: "assistant".into(),
                timestamp: 1793109793000,
                model_provider: Some("example".into()),
                model_id: Some("model-x".into()),
                stop_reason: Some("toolUse".into()),
                duration_ms: Some(3987),
                tokens: None,
                cost: Some("0.0001".into()),
                response_id: None,
                metadata: Map::new(),
                extra: Map::new(),
            }),
            Record::Part(PartRecord {
                v: 1,
                id: "p-1".into(),
                message_id: "m-1".into(),
                session_id: "s-1".into(),
                seq: 0,
                kind: PartKind::ToolCall,
                text: None,
                media_id: None,
                tool_call_id: Some("call_1".into()),
                tool_name: Some("bash".into()),
                arguments: Some(serde_json::json!({"command": "ls"})),
                is_error: None,
                duration_ms: None,
                metadata: Map::new(),
                extra: Map::new(),
            }),
            Record::PartChunk(PartChunkRecord {
                v: 1,
                part_id: "p-1".into(),
                message_id: "m-1".into(),
                session_id: "s-1".into(),
                seq: 0,
                chunk_index: 0,
                chunk_count: 2,
                offset: 0,
                text: "x".repeat(10),
                metadata: Map::new(),
                extra: Map::new(),
            }),
            Record::MediaRef(MediaRefRecord {
                v: 1,
                id: "abc".into(),
                media_type: "image/png".into(),
                raw_size: 68,
                metadata: Map::new(),
                extra: Map::new(),
            }),
            Record::ShardHeader(ShardHeader {
                v: 1,
                shard_id: "2026-12-10T01-04-55Z-abcd1234-0001".into(),
                record_codec: "jsonl".into(),
                compression: "zstd".into(),
                dict_version: None,
                tool_version: "0.0.0".into(),
                created_at: 1793109792000,
                source_kinds: vec!["pi".into()],
                metadata: Map::new(),
                extra: Map::new(),
            }),
            Record::ShardFooter(ShardFooter {
                v: 1,
                record_count: 9,
                session_count: 1,
                logical_sha256: "deadbeef".into(),
                created_at: 1793109792000,
                metadata: Map::new(),
                extra: Map::new(),
            }),
        ];
        for record in &records {
            let back = roundtrip(record);
            assert_eq!(
                &back,
                record,
                "roundtrip failed for {}",
                record.record_type()
            );
        }
    }

    #[test]
    fn type_tags_are_canonical() {
        assert_eq!(
            serde_json::to_value(Record::Session(sample_session()))
                .unwrap()
                .get("type")
                .unwrap(),
            "session"
        );
        let v = serde_json::to_value(Record::ShardHeader(ShardHeader {
            v: 1,
            shard_id: "s".into(),
            record_codec: "jsonl".into(),
            compression: "zstd".into(),
            dict_version: None,
            tool_version: "0.0.0".into(),
            created_at: 0,
            source_kinds: vec![],
            metadata: Map::new(),
            extra: Map::new(),
        }))
        .unwrap();
        assert_eq!(v.get("type").unwrap(), "shard_header");
    }

    #[test]
    fn unknown_fields_are_preserved() {
        let line = r#"{"type":"message","v":1,"id":"m","session_id":"s","seq":0,"role":"user","timestamp":0,"future_field":{"a":1},"another":42}"#;
        let record: Record = serde_json::from_str(line).unwrap();
        match &record {
            Record::Message(m) => {
                assert_eq!(m.extra.get("future_field").unwrap()[&"a".to_string()], 1);
                assert_eq!(m.extra.get("another").unwrap(), 42);
            }
            other => panic!("expected message, got {}", other.record_type()),
        }
        // And they survive re-serialization.
        let out = serde_json::to_string(&record).unwrap();
        assert!(out.contains("future_field"));
        assert!(out.contains("\"another\":42"));
        let back: Record = serde_json::from_str(&out).unwrap();
        assert_eq!(back, record);
    }

    #[test]
    fn unknown_record_type_is_rejected() {
        let line = r#"{"type":"future_record","v":1}"#;
        let err = serde_json::from_str::<Record>(line).unwrap_err();
        assert!(err.to_string().contains("future_record"));
    }

    #[test]
    fn missing_v_defaults_to_current() {
        let line = r#"{"type":"media_ref","id":"abc","media_type":"image/png","raw_size":1}"#;
        let record: Record = serde_json::from_str(line).unwrap();
        assert!(matches!(record, Record::MediaRef(ref m) if m.v == RECORD_VERSION));
    }

    #[test]
    fn session_id_lookup() {
        assert_eq!(Record::Session(sample_session()).session_id(), Some("s-1"));
        assert_eq!(
            Record::MediaRef(MediaRefRecord {
                v: 1,
                id: "a".into(),
                media_type: "image/png".into(),
                raw_size: 0,
                metadata: Map::new(),
                extra: Map::new(),
            })
            .session_id(),
            None
        );
    }

    #[test]
    fn parse_and_normalize_legacy_model_fields() {
        // Current opencode JSON shape (raw model column).
        assert_eq!(
            parse_model(r#"{"id":"mimo-v2.5","providerID":"opencode-go","variant":"default"}"#),
            (Some("opencode-go".into()), Some("mimo-v2.5".into()))
        );
        // Slashes belong to the model id, not the provider separator.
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

        // Whole raw JSON in model_id (provider absent).
        let raw = r#"{"id":"mimo-v2.5","providerID":"opencode-go","variant":"default"}"#;
        assert_eq!(
            normalize_model_fields(None, Some(raw)),
            (Some("opencode-go".into()), Some("mimo-v2.5".into()))
        );
        // Old split_once('/') damage: provider and id are two halves of the
        // raw JSON object with the slash removed.
        assert_eq!(
            normalize_model_fields(
                Some(r#"{"id":"stealth"#),
                Some(r#"ox-alpha","providerID":"openrouter","variant":"default"}"#),
            ),
            (Some("openrouter".into()), Some("stealth/ox-alpha".into()))
        );
        // Already-normalized pairs and pi provider/model ids are unchanged.
        assert_eq!(
            normalize_model_fields(Some("openrouter"), Some("xiaomi/mimo-v2.5")),
            (Some("openrouter".into()), Some("xiaomi/mimo-v2.5".into()))
        );
        assert_eq!(
            normalize_model_fields(Some("opencode-go"), Some("mimo-v2.5")),
            (Some("opencode-go".into()), Some("mimo-v2.5".into()))
        );
        assert_eq!(normalize_model_fields(None, Some("  ")), (None, None));
    }
}
