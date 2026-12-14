//! pi / PiG v3 JSONL parser (doc/plan.md section 7, `pi-jsonl`).
//!
//! Sessions are append-only JSONL: the first line is a session header, the
//! rest are events (`message`, `model_change`, `thinking_level_change`,
//! `context_edit`, and any future type). The parser streams line-by-line and
//! never loads a whole file.
//!
//! Mapping rules:
//! - `message` events become one `message` record plus ordered `part`
//!   records (`text`, `thinking`, `tool_call`, `image`, ...); images also
//!   produce a `media_ref` record, and the decoded blob bytes travel in
//!   [`ParsedSession::media`] so the ingest pipeline can pack them into
//!   `media/` packs.
//! - every other event type becomes a `session_event` record carrying the
//!   raw payload, so unknown future types survive a round-trip.
//! - roles are normalized (`toolResult` -> `tool_result`).
//! - usage/cost map directly to message fields; cost stays a decimal string.
//! - a final line without a newline terminator is treated as partial and
//!   left for the incremental cursor (P2-3) to pick up later.

use std::io::{BufRead, BufReader};
use std::path::Path;

use base64::Engine;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::adapter::SourceKind;
use crate::error::{Error, Result};
use crate::ids;
use crate::model::{
    MediaRefRecord, MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record,
    SessionEventRecord, SessionRecord, Usage,
};
use crate::staging::{MediaBlob, MediaBlobs, SessionFragment};
use crate::util::{blake3_hex, rfc3339_to_epoch_ms};

/// One parsed session: the staged fragment plus the decoded media blobs
/// (media id -> bytes) the ingest pipeline packs into `media/` packs. The
/// blobs are ingest-only data; they never enter the fragment or the shards.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSession {
    pub fragment: SessionFragment,
    pub media: MediaBlobs,
}

/// Parser bound to one source (kind + source id).
#[derive(Debug, Clone)]
pub struct PiParser {
    source_id: Uuid,
    source_kind: SourceKind,
}

impl PiParser {
    pub fn new(source_id: Uuid, source_kind: SourceKind) -> Self {
        Self {
            source_id,
            source_kind,
        }
    }

    /// Parse a whole session file. A trailing line without a newline is
    /// treated as partial and skipped (the cursor never advances past it).
    pub fn parse_file(&self, path: &Path) -> Result<ParsedSession> {
        let file = std::fs::File::open(path)?;
        let reader = BufReader::new(file);
        let mut parsed = self.parse_reader(reader)?;
        // Record the raw source path/hash for the raw escape hatch.
        if let Some(Record::Session(s)) = parsed.fragment.records.first_mut() {
            s.raw_path = Some(path.display().to_string());
        }
        Ok(parsed)
    }

    /// Parse from any buffered reader (used by both full and incremental
    /// scans). Only complete newline-terminated lines are consumed; a partial
    /// final line is left unprocessed (the cursor never advances past it).
    pub fn parse_reader<R: BufRead>(&self, mut reader: R) -> Result<ParsedSession> {
        let mut body: Vec<(u64, Value)> = Vec::new();

        // Read one newline-terminated line, or None at EOF/partial line.
        // `read_until` keeps the delimiter, so a result not ending in `\n`
        // is a partial final line and is not consumed as a record.
        fn complete_line<R: BufRead>(reader: &mut R) -> std::io::Result<Option<String>> {
            let mut bytes = Vec::new();
            let n = reader.read_until(b'\n', &mut bytes)?;
            if n == 0 {
                return Ok(None);
            }
            if !bytes.ends_with(b"\n") {
                // Partial final line: leave it for a later scan.
                return Ok(None);
            }
            Ok(Some(String::from_utf8_lossy(&bytes).trim_end().to_string()))
        }

        // First line: session header.
        let header_line = match complete_line(&mut reader)? {
            Some(line) => line,
            None => {
                return Err(Error::InvalidRecord(
                    "session file is empty or has no complete first line".into(),
                ));
            }
        };
        let header: Value = serde_json::from_str(&header_line)
            .map_err(|e| Error::InvalidRecord(format!("session header is not JSON: {e}")))?;
        let header_type = header.get("type").and_then(Value::as_str).unwrap_or("");
        if header_type != "session" {
            return Err(Error::InvalidRecord(format!(
                "first line is not a session header (type={header_type:?})"
            )));
        }
        let version = header.get("version").and_then(Value::as_i64).unwrap_or(0);
        if version != 3 {
            // Quarantine with a clear error; never silently drop (plan §7).
            return Err(Error::InvalidRecord(format!(
                "unsupported pi session version {version}; this atrain only reads v3"
            )));
        }
        let external_id = header
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::InvalidRecord("session header has no id".into()))?;
        let started_at = header
            .get("timestamp")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::InvalidRecord("session header has no timestamp".into()))
            .and_then(|s| {
                rfc3339_to_epoch_ms(s)
                    .map_err(|e| Error::InvalidRecord(format!("bad header timestamp {s:?}: {e}")))
            })?;
        let cwd = header
            .get("cwd")
            .and_then(Value::as_str)
            .map(str::to_string);

        let session_uuid = ids::session_id(self.source_id, external_id);
        let session_id = session_uuid.to_string();

        // Body lines: keep raw JSON, parse later so a malformed line reports
        // its position.
        let mut line_no = 1u64;
        while let Some(line) = complete_line(&mut reader)? {
            line_no += 1;
            if line.is_empty() {
                continue;
            }
            let value: Value = serde_json::from_str(&line).map_err(|e| {
                Error::InvalidRecord(format!("line {line_no} is not valid JSON: {e}"))
            })?;
            body.push((line_no, value));
        }

        let mut session = SessionRecord {
            v: RECORD_VERSION,
            id: session_id.clone(),
            source_id: self.source_id.to_string(),
            source_kind: self.source_kind.as_str().to_string(),
            project_id: None,
            external_id: Some(external_id.to_string()),
            parent_session_id: None,
            root_session_id: None,
            title: None,
            cwd,
            agent: None,
            model_provider: None,
            model_id: None,
            started_at,
            ended_at: None,
            tokens: None,
            cost: None,
            raw_path: None,
            raw_hash: None,
            metadata: Map::new(),
            extra: Map::new(),
        };

        let mut records: Vec<Record> = Vec::new();
        let mut message_seq: u64 = 0;
        let mut event_seq: u64 = 0;
        let mut last_ts = started_at;
        // media_ref records already emitted (dedupe by media id).
        let mut seen_media: Vec<String> = Vec::new();
        // Decoded image bytes for the media pack writer, by media id.
        let mut media: MediaBlobs = MediaBlobs::new();

        for (line_no, event) in &body {
            let event_type = event.get("type").and_then(Value::as_str).unwrap_or("");
            let ts = event_ts(event, *line_no)?;
            last_ts = last_ts.max(ts);

            match event_type {
                "message" => {
                    let msg = event
                        .get("message")
                        .ok_or_else(|| {
                            Error::InvalidRecord(format!(
                                "line {line_no}: message without `message`"
                            ))
                        })?
                        .clone();
                    let external_msg_id = event.get("id").and_then(Value::as_str).unwrap_or("");
                    let msg_uuid = if external_msg_id.is_empty() {
                        ids::message_id_by_seq(session_uuid, message_seq)
                    } else {
                        ids::message_id(session_uuid, external_msg_id)
                    };
                    let (message, parts) = build_message(
                        &msg_uuid,
                        &session_id,
                        message_seq,
                        event.get("parentId").and_then(Value::as_str),
                        if external_msg_id.is_empty() {
                            None
                        } else {
                            Some(external_msg_id)
                        },
                        msg,
                        ts,
                        *line_no,
                    )?;
                    records.push(Record::Message(message));
                    for built in parts {
                        if let Some(media_ref) = &built.media {
                            let mid = media_ref.id.clone();
                            if !seen_media.contains(&mid) {
                                seen_media.push(mid.clone());
                                records.push(Record::MediaRef(media_ref.clone()));
                                if let Some(bytes) = built.bytes {
                                    media.insert(
                                        mid,
                                        MediaBlob {
                                            media_type: media_ref.media_type.clone(),
                                            bytes,
                                        },
                                    );
                                }
                            }
                        }
                        records.push(Record::Part(built.part));
                    }
                    message_seq += 1;
                }
                _ => {
                    // model_change, thinking_level_change, context_edit, and
                    // any unknown future type: preserve the raw payload.
                    let external_event_id = event.get("id").and_then(Value::as_str).unwrap_or("");
                    let event_uuid = ids::message_id(
                        session_uuid,
                        &match external_event_id {
                            "" => format!("event-seq:{event_seq}"),
                            id => format!("event:{id}"),
                        },
                    );
                    records.push(Record::SessionEvent(SessionEventRecord {
                        v: RECORD_VERSION,
                        id: event_uuid.to_string(),
                        session_id: session_id.clone(),
                        seq: event_seq,
                        event_type: event_type.to_string(),
                        timestamp: ts,
                        data: event.clone(),
                        metadata: Map::new(),
                        extra: Map::new(),
                    }));
                    event_seq += 1;
                    // Track model switches at session level.
                    if event_type == "model_change" {
                        if let Some(p) = event.get("provider").and_then(Value::as_str) {
                            session.model_provider = Some(p.to_string());
                        }
                        if let Some(m) = event.get("modelId").and_then(Value::as_str) {
                            session.model_id = Some(m.to_string());
                        }
                    }
                }
            }
        }

        session.ended_at = Some(last_ts);
        // Last assistant message's provider/model wins over older events.
        for r in records.iter().rev() {
            if let Record::Message(m) = r
                && m.role == "assistant"
            {
                if m.model_provider.is_some() {
                    session.model_provider = m.model_provider.clone();
                }
                if m.model_id.is_some() {
                    session.model_id = m.model_id.clone();
                }
                break;
            }
        }

        let mut all = vec![Record::Session(session)];
        all.extend(records);
        Ok(ParsedSession {
            fragment: SessionFragment {
                session_id,
                records: all,
            },
            media,
        })
    }
}

/// Event timestamp: prefer the inner message epoch-ms `timestamp`, else the
/// outer ISO-8601 string.
fn event_ts(event: &Value, line_no: u64) -> Result<i64> {
    if let Some(ms) = event.get("timestamp").and_then(Value::as_i64) {
        return Ok(ms);
    }
    if let Some(iso) = event.get("timestamp").and_then(Value::as_str) {
        return rfc3339_to_epoch_ms(iso).map_err(|e| {
            Error::InvalidRecord(format!("line {line_no}: bad timestamp {iso:?}: {e}"))
        });
    }
    // Message bodies may carry their own epoch-ms timestamp.
    if let Some(ms) = event
        .get("message")
        .and_then(|m| m.get("timestamp"))
        .and_then(Value::as_i64)
    {
        return Ok(ms);
    }
    Err(Error::InvalidRecord(format!(
        "line {line_no}: event has no usable timestamp"
    )))
}

fn normalize_role(role: &str) -> &str {
    match role {
        "toolResult" => "tool_result",
        other => other,
    }
}

/// A built message part plus, for image parts, its `media_ref` record and
/// the decoded blob bytes (handed to the media pack writer by the pipeline).
#[derive(Debug, Clone)]
struct BuiltPart {
    part: PartRecord,
    media: Option<MediaRefRecord>,
    bytes: Option<Vec<u8>>,
}

/// Build one canonical message plus its parts.
#[allow(clippy::too_many_arguments)]
fn build_message(
    msg_uuid: &Uuid,
    session_id: &str,
    seq: u64,
    parent_external: Option<&str>,
    external_msg_id: Option<&str>,
    msg: Value,
    ts: i64,
    line_no: u64,
) -> Result<(MessageRecord, Vec<BuiltPart>)> {
    let obj = msg
        .as_object()
        .ok_or_else(|| Error::InvalidRecord(format!("line {line_no}: message is not an object")))?;

    let role = obj
        .get("role")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::InvalidRecord(format!("line {line_no}: message has no role")))?;
    let role = normalize_role(role);

    // usage -> tokens + cost
    let mut tokens: Option<Usage> = None;
    let mut cost: Option<String> = None;
    if let Some(usage) = obj.get("usage").filter(|v| !v.is_null()) {
        let u = |key: &str| usage.get(key).and_then(Value::as_u64);
        tokens = Some(Usage {
            input: u("input"),
            output: u("output"),
            cache_read: u("cacheRead"),
            cache_write: u("cacheWrite"),
            reasoning: u("reasoning"),
            total: u("totalTokens"),
        });
        if let Some(c) = usage.get("cost").and_then(|c| c.get("total")) {
            cost = Some(match c {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            });
        }
    }

    let mut extra = Map::new();
    for (k, v) in obj {
        match k.as_str() {
            "role" | "content" | "usage" | "provider" | "model" | "stopReason" | "durationMs"
            | "responseId" | "timestamp" => {}
            _ => {
                extra.insert(k.clone(), v.clone());
            }
        }
    }

    let message = MessageRecord {
        v: RECORD_VERSION,
        id: msg_uuid.to_string(),
        session_id: session_id.to_string(),
        external_id: external_msg_id.map(str::to_string),
        seq,
        parent_id: parent_external.map(str::to_string),
        role: role.to_string(),
        timestamp: ts,
        model_provider: obj
            .get("provider")
            .and_then(Value::as_str)
            .map(str::to_string),
        model_id: obj.get("model").and_then(Value::as_str).map(str::to_string),
        stop_reason: obj
            .get("stopReason")
            .and_then(Value::as_str)
            .map(str::to_string),
        duration_ms: obj.get("durationMs").and_then(Value::as_i64),
        tokens,
        cost,
        response_id: obj
            .get("responseId")
            .and_then(Value::as_str)
            .map(str::to_string),
        metadata: Map::new(),
        extra,
    };

    // Tool-result context copied onto the message's parts.
    let tool_call_id = obj.get("toolCallId").and_then(Value::as_str);
    let tool_name = obj.get("toolName").and_then(Value::as_str);
    let is_error = obj.get("isError").and_then(Value::as_bool);
    let msg_duration = obj.get("durationMs").and_then(Value::as_i64);

    let parts_value = obj.get("content");
    let mut parts: Vec<BuiltPart> = Vec::new();
    match parts_value {
        None => {}
        Some(Value::String(s)) => {
            // Plain string content: one text part.
            parts.push(BuiltPart {
                part: make_part(msg_uuid, session_id, 0, PartKind::Text, |p| {
                    p.text = Some(s.clone());
                }),
                media: None,
                bytes: None,
            });
        }
        Some(Value::Array(items)) => {
            for (i, item) in items.iter().enumerate() {
                let mut built = build_part(msg_uuid, session_id, i as u64, item, line_no)?;
                // Tool-result context lives on the parts so the query layer
                // can join results to calls without message-level lookups.
                if role == "tool_result" {
                    built.part.tool_call_id = tool_call_id.map(str::to_string);
                    built.part.tool_name = tool_name.map(str::to_string);
                    built.part.is_error = is_error;
                    built.part.duration_ms = msg_duration;
                }
                parts.push(built);
            }
        }
        Some(other) => {
            return Err(Error::InvalidRecord(format!(
                "line {line_no}: message content is not a string or array ({other})"
            )));
        }
    }

    Ok((message, parts))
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

fn build_part(
    msg_uuid: &Uuid,
    session_id: &str,
    part_seq: u64,
    item: &Value,
    line_no: u64,
) -> Result<BuiltPart> {
    let obj = item.as_object().ok_or_else(|| {
        Error::InvalidRecord(format!("line {line_no}: content item is not an object"))
    })?;
    let ptype = obj.get("type").and_then(Value::as_str).unwrap_or("");
    let kind = match ptype {
        "text" => PartKind::Text,
        "thinking" => PartKind::Thinking,
        "toolCall" => PartKind::ToolCall,
        "image" => PartKind::Image,
        "toolResult" => PartKind::ToolResult,
        _ => PartKind::Other,
    };

    let mut part_extra = Map::new();
    for (k, v) in obj {
        match k.as_str() {
            "type" | "text" | "thinking" | "thinkingSignature" | "id" | "name" | "arguments"
            | "mediaType" | "data" => {}
            _ => {
                part_extra.insert(k.clone(), v.clone());
            }
        }
    }

    match kind {
        PartKind::Text => Ok(BuiltPart {
            part: make_part(msg_uuid, session_id, part_seq, kind, |p| {
                p.text = obj.get("text").and_then(Value::as_str).map(str::to_string);
            }),
            media: None,
            bytes: None,
        }),
        PartKind::Thinking => Ok(BuiltPart {
            part: make_part(msg_uuid, session_id, part_seq, kind, |p| {
                p.text = obj
                    .get("thinking")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if let Some(sig) = obj.get("thinkingSignature").and_then(Value::as_str) {
                    p.metadata
                        .insert("thinking_signature".into(), Value::String(sig.to_string()));
                }
            }),
            media: None,
            bytes: None,
        }),
        PartKind::ToolCall => Ok(BuiltPart {
            part: make_part(msg_uuid, session_id, part_seq, kind, |p| {
                p.tool_call_id = obj.get("id").and_then(Value::as_str).map(str::to_string);
                p.tool_name = obj.get("name").and_then(Value::as_str).map(str::to_string);
                p.arguments = obj.get("arguments").cloned();
            }),
            media: None,
            bytes: None,
        }),
        PartKind::Image => {
            // Decode base64 (raw or data URL) for the content-addressed id.
            let data = obj.get("data").and_then(Value::as_str).ok_or_else(|| {
                Error::InvalidRecord(format!("line {line_no}: image part has no data"))
            })?;
            let (media_type, b64) = match data.split_once("base64,") {
                Some((prefix, rest)) => {
                    let mt = prefix
                        .trim_start_matches(':')
                        .trim_start_matches("data:")
                        .trim()
                        .to_string();
                    (
                        if mt.is_empty() {
                            sniff_media_type(rest)
                        } else {
                            mt
                        },
                        rest,
                    )
                }
                None => (sniff_media_type(data), data),
            };
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|e| {
                    Error::InvalidRecord(format!("line {line_no}: image base64 is invalid: {e}"))
                })?;
            let media = MediaRefRecord {
                v: RECORD_VERSION,
                id: blake3_hex(&bytes),
                media_type,
                raw_size: bytes.len() as u64,
                metadata: Map::new(),
                extra: Map::new(),
            };
            let mid = media.id.clone();
            Ok(BuiltPart {
                part: make_part(msg_uuid, session_id, part_seq, kind, |p| {
                    p.media_id = Some(mid);
                }),
                media: Some(media),
                bytes: Some(bytes),
            })
        }
        _ => {
            // ToolResult content parts and unknown kinds: keep raw fields.
            for (k, v) in obj {
                if k != "type" {
                    part_extra.insert(k.clone(), v.clone());
                }
            }
            let mut p = make_part(msg_uuid, session_id, part_seq, kind, |_| {});
            p.text = obj.get("text").and_then(Value::as_str).map(str::to_string);
            p.extra = part_extra;
            Ok(BuiltPart {
                part: p,
                media: None,
                bytes: None,
            })
        }
    }
}

/// Best-effort media type from leading base64 bytes (PNG/JPEG/GIF/WebP).
fn sniff_media_type(b64: &str) -> String {
    use base64::Engine;
    let head = base64::engine::general_purpose::STANDARD
        .decode(b64.as_bytes().iter().take(24).copied().collect::<Vec<u8>>())
        .unwrap_or_default();
    if head.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png".into()
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg".into()
    } else if head.starts_with(b"GIF8") {
        "image/gif".into()
    } else if head.starts_with(b"RIFF") && head.len() >= 12 && &head[8..12] == b"WEBP" {
        "image/webp".into()
    } else {
        "application/octet-stream".into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn parser() -> PiParser {
        let source_id = ids::source_id("pi", "/fixtures/pi/sessions");
        PiParser::new(source_id, SourceKind::Pi)
    }

    /// BufReader over an in-memory string (BufReader<Vec<u8>> does not impl Read).
    fn reader(s: String) -> std::io::BufReader<std::io::Cursor<Vec<u8>>> {
        std::io::BufReader::new(std::io::Cursor::new(s.into_bytes()))
    }

    fn fixture(rel: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(rel)
    }

    fn parse_fixture(rel: &str) -> SessionFragment {
        parser().parse_file(&fixture(rel)).unwrap().fragment
    }

    #[test]
    fn image_bytes_travel_with_the_parsed_session() {
        // 1x1 PNG-ish bytes, base64-encoded.
        use base64::Engine;
        let bytes = [0x89u8, b'P', b'N', b'G', 1, 2, 3];
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let line = format!(
            r#"{{"type":"message","id":"m1","timestamp":1,"message":{{"role":"user","content":[{{"type":"image","mediaType":"image/png","data":"{b64}"}}]}}}}"#
        );
        let header = "{\"type\":\"session\",\"version\":3,\"id\":\"s1\",\"timestamp\":\"2026-11-01T10:00:00.000Z\"}\n";
        let parsed = parser()
            .parse_reader(reader(format!("{header}{line}\n")))
            .unwrap();
        assert_eq!(parsed.media.len(), 1);
        let (id, blob) = parsed.media.iter().next().unwrap();
        assert_eq!(*id, blake3_hex(&bytes));
        assert_eq!(blob.media_type, "image/png");
        assert_eq!(blob.bytes, bytes);
        // The fragment itself carries only the content-addressed ref.
        let refs: Vec<&MediaRefRecord> = parsed
            .fragment
            .records
            .iter()
            .filter_map(|r| match r {
                Record::MediaRef(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].id, *id);
    }

    #[test]
    fn parses_session_header_and_ids() {
        let frag = parse_fixture("pi/sessions/example-project/session-01.jsonl");
        // Deterministic session id from source + external id.
        let expected = ids::session_id(
            ids::source_id("pi", "/fixtures/pi/sessions"),
            "11111111-1111-4111-8111-111111111111",
        );
        assert_eq!(frag.session_id, expected.to_string());
        let Record::Session(s) = &frag.records[0] else {
            panic!("first record is session")
        };
        assert_eq!(s.source_kind, "pi");
        assert_eq!(
            s.external_id.as_deref(),
            Some("11111111-1111-4111-8111-111111111111")
        );
        assert_eq!(s.cwd.as_deref(), Some("/home/dev/example-project"));
        assert_eq!(
            s.started_at,
            crate::util::rfc3339_to_epoch_ms("2026-11-01T10:00:00.000Z").unwrap()
        );
        assert!(s.ended_at.unwrap() > s.started_at);
        // Model tracked through model_change events.
        assert_eq!(s.model_id.as_deref(), Some("example-model-v2"));
        assert_eq!(s.model_provider.as_deref(), Some("example-provider"));
        assert!(s.raw_path.clone().unwrap().ends_with("session-01.jsonl"));
    }

    #[test]
    fn maps_messages_roles_parts_and_usage() {
        let frag = parse_fixture("pi/sessions/example-project/session-01.jsonl");
        let messages: Vec<&MessageRecord> = frag
            .records
            .iter()
            .filter_map(|r| match r {
                Record::Message(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(messages.len(), 5);
        // Roles normalized: toolResult -> tool_result.
        let roles: Vec<&str> = messages.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(
            roles,
            vec!["user", "assistant", "tool_result", "assistant", "assistant"]
        );

        // Assistant message carries usage/cost/model.
        let a = messages[1];
        assert_eq!(a.model_provider.as_deref(), Some("example-provider"));
        assert_eq!(a.model_id.as_deref(), Some("example-model"));
        let tokens = a.tokens.as_ref().unwrap();
        assert_eq!(tokens.input, Some(100));
        assert_eq!(tokens.output, Some(50));
        assert_eq!(tokens.cache_read, Some(0));
        assert_eq!(tokens.reasoning, Some(10));
        assert_eq!(tokens.total, Some(150));
        assert_eq!(a.cost.as_deref(), Some("0.000300"));
        assert_eq!(a.stop_reason.as_deref(), Some("toolUse"));
        assert_eq!(a.duration_ms, Some(1234));
        // Unknown message fields preserved in extra.
        assert_eq!(
            a.extra.get("api").and_then(Value::as_str),
            Some("openai-chat")
        );
        assert_eq!(
            a.extra.get("thinkingLevel").and_then(Value::as_str),
            Some("high")
        );

        // Parts: thinking + toolCall on the assistant message.
        let parts: Vec<&PartRecord> = frag
            .records
            .iter()
            .filter_map(|r| match r {
                Record::Part(p) => Some(p),
                _ => None,
            })
            .collect();
        let thinking = parts.iter().find(|p| p.kind == PartKind::Thinking).unwrap();
        assert_eq!(thinking.text.as_deref(), Some("I should run ls."));
        assert_eq!(
            thinking
                .metadata
                .get("thinking_signature")
                .and_then(Value::as_str),
            Some("sig-fake")
        );
        let call = parts.iter().find(|p| p.kind == PartKind::ToolCall).unwrap();
        assert_eq!(call.tool_call_id.as_deref(), Some("call_0001"));
        assert_eq!(call.tool_name.as_deref(), Some("bash"));
        assert_eq!(
            call.arguments
                .as_ref()
                .unwrap()
                .get("command")
                .and_then(Value::as_str),
            Some("ls -la")
        );

        // Tool result part carries call linkage + error flag.
        let tr = parts
            .iter()
            .find(|p| p.message_id == messages[2].id)
            .unwrap();
        assert_eq!(tr.tool_call_id.as_deref(), Some("call_0001"));
        assert_eq!(tr.tool_name.as_deref(), Some("bash"));
        assert_eq!(tr.is_error, Some(false));
        assert_eq!(tr.duration_ms, Some(60));
        assert_eq!(tr.text.as_deref(), Some("Cargo.toml\nREADME.md\n"));
    }

    #[test]
    fn unknown_events_become_session_events() {
        let frag = parse_fixture("pi/sessions/example-project/session-01.jsonl");
        let events: Vec<&SessionEventRecord> = frag
            .records
            .iter()
            .filter_map(|r| match r {
                Record::SessionEvent(e) => Some(e),
                _ => None,
            })
            .collect();
        let kinds: Vec<&str> = events.iter().map(|e| e.event_type.as_str()).collect();
        assert_eq!(
            kinds,
            vec!["model_change", "thinking_level_change", "model_change"]
        );
        // Raw payload preserved.
        let mc = events[0];
        assert_eq!(
            mc.data.get("provider").and_then(Value::as_str),
            Some("example-provider")
        );
        assert_eq!(
            mc.data.get("modelId").and_then(Value::as_str),
            Some("example-model-v1")
        );
    }

    #[test]
    fn future_event_type_is_preserved() {
        let frag = parse_fixture("pi/sessions/example-project/edge-cases.jsonl");
        let ev = frag
            .records
            .iter()
            .find_map(|r| match r {
                Record::SessionEvent(e) if e.event_type == "future_widget_event" => Some(e),
                _ => None,
            })
            .expect("future event preserved");
        assert_eq!(
            ev.data.get("widget").unwrap().get("pct"),
            Some(&Value::from(42))
        );
    }

    #[test]
    fn string_content_becomes_single_text_part() {
        let frag = parse_fixture("pi/sessions/example-project/edge-cases.jsonl");
        let p = frag
            .records
            .iter()
            .find_map(|r| match r {
                Record::Part(p) if p.kind == PartKind::Text => Some(p),
                _ => None,
            })
            .expect("text part");
        assert_eq!(p.text.as_deref(), Some("plain string content"));
    }

    #[test]
    fn truncated_final_line_is_skipped_not_an_error() {
        // edge-cases.jsonl ends mid-object without a newline.
        let frag = parse_fixture("pi/sessions/example-project/edge-cases.jsonl");
        // 4 complete lines parsed; the partial 5th is ignored.
        let msgs = frag
            .records
            .iter()
            .filter(|r| matches!(r, Record::Message(_)))
            .count();
        assert_eq!(msgs, 1);
    }

    #[test]
    fn image_parts_produce_media_refs_without_inline_bytes() {
        let frag = parse_fixture("pig/sessions/example-project/session-01.jsonl");
        let media: Vec<&MediaRefRecord> = frag
            .records
            .iter()
            .filter_map(|r| match r {
                Record::MediaRef(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(media.len(), 1);
        assert_eq!(media[0].media_type, "image/png");
        // 1x1 transparent PNG decodes to 70 bytes.
        assert_eq!(media[0].raw_size, 70);
        // id is blake3 of decoded bytes.
        let img_part = frag
            .records
            .iter()
            .find_map(|r| match r {
                Record::Part(p) if p.kind == PartKind::Image => Some(p),
                _ => None,
            })
            .unwrap();
        assert_eq!(img_part.media_id.as_deref(), Some(media[0].id.as_str()));
        // No record carries base64 image bytes inline.
        for r in &frag.records {
            let line = crate::canonical::canonical_line(r).unwrap();
            assert!(!line.contains("iVBORw0KGgo"), "base64 leaked into {line:?}");
        }
    }

    #[test]
    fn dedupes_media_refs_across_messages() {
        // Two messages referencing the same image -> one media_ref record.
        let line = r#"{"type":"message","id":"m1","timestamp":1,"message":{"role":"assistant","content":[{"type":"image","mediaType":"image/png","data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="},{"type":"image","mediaType":"image/png","data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="}]}}"#;
        let header = r#"{"type":"session","version":3,"id":"dedup-1","timestamp":"2026-11-01T10:00:00.000Z","cwd":"/tmp"}"#;
        let parser = parser();
        let parsed = parser
            .parse_reader(reader(format!("{header}\n{line}\n")))
            .unwrap();
        let frag = parsed.fragment;
        let refs = frag
            .records
            .iter()
            .filter(|r| matches!(r, Record::MediaRef(_)))
            .count();
        assert_eq!(refs, 1);
    }

    #[test]
    fn rejects_unsupported_version_and_bad_header() {
        let parser = parser();
        let v2 =
            r#"{"type":"session","version":2,"id":"x","timestamp":"2026-11-01T10:00:00.000Z"}"#;
        let err = parser.parse_reader(reader(format!("{v2}\n"))).unwrap_err();
        assert!(err.to_string().contains("version 2"), "{err}");
        assert_eq!(err.exit_code(), 3);

        let not_session = r#"{"type":"message","id":"x"}"#;
        let err = parser
            .parse_reader(reader(format!("{not_session}\n")))
            .unwrap_err();
        assert!(err.to_string().contains("not a session header"), "{err}");
    }

    #[test]
    fn malformed_complete_line_is_an_error() {
        let parser = parser();
        let header = r#"{"type":"session","version":3,"id":"x","timestamp":"2026-11-01T10:00:00.000Z","cwd":"/tmp"}"#;
        let err = parser
            .parse_reader(reader(format!("{header}\noops not json\n")))
            .unwrap_err();
        assert!(err.to_string().contains("line 2"), "{err}");
    }

    #[test]
    fn empty_file_is_an_error() {
        let err = parser().parse_reader(reader(String::new())).unwrap_err();
        assert!(err.to_string().contains("empty"), "{err}");
    }

    #[test]
    fn parse_is_deterministic() {
        let a = parse_fixture("pi/sessions/example-project/session-01.jsonl");
        let b = parse_fixture("pi/sessions/example-project/session-01.jsonl");
        assert_eq!(
            crate::canonical::session_hash(&a.records).unwrap(),
            crate::canonical::session_hash(&b.records).unwrap()
        );
    }
}
