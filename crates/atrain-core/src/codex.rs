//! OpenAI Codex CLI rollout parser (doc/claude-codex-antigravity-plan.md §1.1).
//!
//! Sessions live at `~/.codex/sessions/YYYY/MM/DD/rollout-<ts>-<uuid>.jsonl`.
//! Each line is `{timestamp, type, payload}` with observed types:
//!
//! - `session_meta` → session identity: `{id, timestamp, cwd, git{...},
//!   originator, source, cli_version}`.
//! - `response_item` → `{type: "message", role, content[]}` plus
//!   `function_call` / `function_call_output` / `reasoning` / `token_count`.
//! - `event_msg` → `{type: "user_message", message}` (the real user text;
//!   the `response_item` user line is the synthetic environment context).
//! - `turn_context` → `{model, ...}` for the turn that follows.
//! - `compaction` → stored as a `session_event`.
//!
//! Unknown types are skipped with a warning, never fail the session.
//! `~/.codex/auth.json` and every other credential file are never read.

use std::io::{BufRead, BufReader};
use std::path::Path;

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::ids;
use crate::model::{
    MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionEventRecord, SessionRecord,
    Usage,
};
use crate::staging::{MediaBlobs, SessionFragment};
use crate::util::rfc3339_lenient_to_epoch_ms;

/// One parsed Codex rollout: the staged fragment, media blobs (always empty
/// for this source in v1), and non-fatal warnings collected during parsing.
#[derive(Debug, Clone, PartialEq)]
pub struct CodexParsed {
    pub fragment: SessionFragment,
    pub media: MediaBlobs,
    pub warnings: Vec<String>,
}

/// Parser bound to one Codex source root (via its stable source id).
#[derive(Debug, Clone)]
pub struct CodexParser {
    source_id: Uuid,
}

impl CodexParser {
    pub fn new(source_id: Uuid) -> Self {
        Self { source_id }
    }

    /// Parse a whole rollout file. A trailing line without a newline is
    /// treated as partial and skipped (the cursor never advances past it).
    pub fn parse_file(&self, path: &Path) -> Result<CodexParsed> {
        let file = std::fs::File::open(path)?;
        let reader = BufReader::new(file);
        let mut parsed = self.parse_reader(reader)?;
        if let (Some(path), Some(Record::Session(s))) =
            (path.to_str(), parsed.fragment.records.first_mut())
        {
            s.raw_path = Some(path.to_string());
        }
        Ok(parsed)
    }

    /// Parse from any buffered reader; only complete newline-terminated lines
    /// are consumed (a partial final line is left for a later scan).
    pub fn parse_reader<R: BufRead>(&self, mut reader: R) -> Result<CodexParsed> {
        fn complete_line<R: BufRead>(reader: &mut R) -> std::io::Result<Option<String>> {
            let mut bytes = Vec::new();
            let n = reader.read_until(b'\n', &mut bytes)?;
            if n == 0 {
                return Ok(None);
            }
            if !bytes.ends_with(b"\n") {
                return Ok(None);
            }
            Ok(Some(String::from_utf8_lossy(&bytes).trim_end().to_string()))
        }

        let mut warnings: Vec<String> = Vec::new();
        let mut records: Vec<Record> = Vec::new();
        let mut last_msg_idx: Option<usize> = None;

        // Session identity captured from the first session_meta line.
        let mut external_id: Option<String> = None;
        let mut started_at: Option<i64> = None;
        let mut cwd: Option<String> = None;
        let mut metadata: Map<String, Value> = Map::new();
        let mut model: Option<String> = None;
        let mut title: Option<String> = None;
        let mut last_ts: i64 = 0;
        let mut ended_at: Option<i64> = None;
        let mut msg_seq: u64 = 0;

        while let Some(line) = complete_line(&mut reader)? {
            if line.trim().is_empty() {
                continue;
            }
            let obj: Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(e) => {
                    warnings.push(format!("line is not JSON: {e}"));
                    continue;
                }
            };
            let ts = obj
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|s| rfc3339_lenient_to_epoch_ms(s).ok());
            if let Some(t) = ts {
                last_ts = t;
            }
            let ts = ts.unwrap_or(last_ts);
            let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
            let payload = obj.get("payload").cloned().unwrap_or(Value::Null);

            match kind {
                "session_meta" => {
                    if external_id.is_none() {
                        external_id = payload
                            .get("id")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        cwd = payload
                            .get("cwd")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        started_at = ts.into();
                        if let Some(git) = payload.get("git") {
                            if let Some(b) = git.get("branch").and_then(Value::as_str) {
                                metadata.insert("git_branch".into(), Value::String(b.into()));
                            }
                            if let Some(u) = git.get("repository_url").and_then(Value::as_str) {
                                metadata
                                    .insert("git_repository_url".into(), Value::String(u.into()));
                            }
                        }
                        for key in ["cli_version", "originator", "source"] {
                            if let Some(v) = payload.get(key).and_then(Value::as_str) {
                                metadata.insert(key.into(), Value::String(v.into()));
                            }
                        }
                    }
                }
                "turn_context" => {
                    model = payload
                        .get("model")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
                "response_item" => {
                    let item = payload.get("type").and_then(Value::as_str).unwrap_or("");
                    match item {
                        "message" => {
                            let role = payload
                                .get("role")
                                .and_then(Value::as_str)
                                .unwrap_or("assistant");
                            let role = match role {
                                "user" | "assistant" | "system" | "tool_result" => role,
                                _ => "system",
                            };
                            let texts = content_texts(payload.get("content"));
                            if role == "user" && title.is_none() {
                                title = texts
                                    .iter()
                                    .map(|t| t.as_str())
                                    .find(|t| !t.starts_with("<environment_context>"))
                                    .map(truncate_title);
                            }
                            let (msg, parts) = build_message(
                                self.source_id,
                                &records,
                                last_msg_idx,
                                role,
                                ts,
                                msg_seq,
                                model.as_deref(),
                                &texts,
                            );
                            msg_seq += 1;
                            records.push(Record::Message(msg));
                            let part_count = parts.len();
                            for p in parts {
                                records.push(Record::Part(p));
                            }
                            last_msg_idx = Some(records.len() - 1 - part_count);
                        }
                        "function_call" => {
                            let (msg, _parts) = build_message(
                                self.source_id,
                                &records,
                                last_msg_idx,
                                "assistant",
                                ts,
                                msg_seq,
                                model.as_deref(),
                                &[],
                            );
                            msg_seq += 1;
                            let mut part = empty_part(
                                Uuid::parse_str(&msg.id).unwrap_or_default(),
                                0,
                                PartKind::ToolCall,
                            );
                            part.tool_call_id = payload
                                .get("call_id")
                                .and_then(Value::as_str)
                                .map(str::to_string);
                            part.tool_name = payload
                                .get("name")
                                .and_then(Value::as_str)
                                .map(str::to_string);
                            part.arguments = payload.get("arguments").cloned();
                            records.push(Record::Message(msg));
                            records.push(Record::Part(part));
                            last_msg_idx = Some(records.len() - 2);
                        }
                        "function_call_output" => {
                            let (msg, _parts) = build_message(
                                self.source_id,
                                &records,
                                last_msg_idx,
                                "tool_result",
                                ts,
                                msg_seq,
                                None,
                                &[],
                            );
                            msg_seq += 1;
                            let mut part = empty_part(
                                Uuid::parse_str(&msg.id).unwrap_or_default(),
                                0,
                                PartKind::ToolResult,
                            );
                            part.tool_call_id = payload
                                .get("call_id")
                                .and_then(Value::as_str)
                                .map(str::to_string);
                            part.text = payload.get("output").map(|o| match o {
                                Value::String(s) => s.clone(),
                                other => other.to_string(),
                            });
                            records.push(Record::Message(msg));
                            records.push(Record::Part(part));
                            last_msg_idx = Some(records.len() - 2);
                        }
                        "reasoning" => {
                            let text = payload
                                .get("summary")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|v| v.as_str())
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                })
                                .or_else(|| {
                                    payload
                                        .get("text")
                                        .and_then(Value::as_str)
                                        .map(str::to_string)
                                });
                            if let Some(text) = text {
                                let (msg, _parts) = build_message(
                                    self.source_id,
                                    &records,
                                    last_msg_idx,
                                    "assistant",
                                    ts,
                                    msg_seq,
                                    model.as_deref(),
                                    &[],
                                );
                                msg_seq += 1;
                                let mut part = empty_part(
                                    Uuid::parse_str(&msg.id).unwrap_or_default(),
                                    0,
                                    PartKind::Thinking,
                                );
                                part.text = Some(text);
                                records.push(Record::Message(msg));
                                records.push(Record::Part(part));
                                last_msg_idx = Some(records.len() - 2);
                            }
                        }
                        "token_count" => {
                            if let Some(idx) = last_msg_idx {
                                let usage = extract_usage(&payload);
                                if let Some(Record::Message(m)) = records.get_mut(idx) {
                                    m.tokens = Some(usage);
                                }
                            }
                        }
                        other => {
                            warnings.push(format!("skipping unknown response_item type {other:?}"));
                        }
                    }
                }
                "event_msg" => {
                    let etype = payload.get("type").and_then(Value::as_str).unwrap_or("");
                    if etype == "user_message" {
                        let text = payload.get("message").and_then(Value::as_str).unwrap_or("");
                        if title.is_none() && !text.starts_with("<environment_context>") {
                            title = Some(truncate_title(text));
                        }
                        let (msg, parts) = build_message(
                            self.source_id,
                            &records,
                            last_msg_idx,
                            "user",
                            ts,
                            msg_seq,
                            None,
                            &[text.to_string()],
                        );
                        msg_seq += 1;
                        records.push(Record::Message(msg));
                        let part_count = parts.len();
                        for p in parts {
                            records.push(Record::Part(p));
                        }
                        last_msg_idx = Some(records.len() - 1 - part_count);
                    }
                }
                "compaction" => {
                    records.push(Record::SessionEvent(SessionEventRecord {
                        v: RECORD_VERSION,
                        id: ids::message_id_by_seq(self.source_id, msg_seq).to_string(),
                        session_id: String::new(), // fixed below
                        seq: msg_seq,
                        event_type: "compaction".into(),
                        timestamp: ts,
                        data: payload,
                        metadata: Map::new(),
                        extra: Map::new(),
                    }));
                }
                other => {
                    warnings.push(format!("skipping unknown line type {other:?}"));
                }
            }
            ended_at = Some(ts);
        }

        if external_id.is_none() {
            return Err(Error::InvalidRecord(
                "rollout file has no session_meta line".into(),
            ));
        }
        let session_uuid = ids::session_id(self.source_id, external_id.as_deref().unwrap());
        let session_id = session_uuid.to_string();

        // Backfill session_id on records created before we knew it.
        for r in &mut records {
            match r {
                Record::Message(m) => m.session_id = session_id.clone(),
                Record::Part(p) => p.session_id = session_id.clone(),
                Record::SessionEvent(e) => e.session_id = session_id.clone(),
                _ => {}
            }
        }

        let session = SessionRecord {
            v: RECORD_VERSION,
            id: session_uuid.to_string(),
            source_id: self.source_id.to_string(),
            source_kind: crate::adapter::SourceKind::Codex.as_str().into(),
            project_id: None,
            external_id: external_id.clone(),
            parent_session_id: None,
            root_session_id: None,
            title,
            cwd,
            agent: None,
            model_provider: None,
            model_id: model,
            started_at: started_at.unwrap_or(last_ts),
            ended_at,
            tokens: None,
            cost: None,
            raw_path: None,
            raw_hash: None,
            metadata,
            extra: Map::new(),
        };

        let mut all = vec![Record::Session(session)];
        all.extend(records);
        Ok(CodexParsed {
            fragment: SessionFragment {
                session_id,
                records: all,
            },
            media: MediaBlobs::new(),
            warnings,
        })
    }
}

fn truncate_title(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= 160 {
        text.to_string()
    } else {
        let cut: String = text.chars().take(157).collect();
        format!("{cut}…")
    }
}

/// Text pieces of a `content` array (input_text / output_text / text blocks).
fn content_texts(content: Option<&Value>) -> Vec<String> {
    let Some(Value::Array(items)) = content else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let t = item.get("type").and_then(Value::as_str).unwrap_or("");
            match t {
                "input_text" | "output_text" | "text" => {
                    item.get("text").and_then(Value::as_str).map(str::to_string)
                }
                _ => None,
            }
        })
        .collect()
}

fn empty_part(msg_uuid: Uuid, seq: u64, kind: PartKind) -> PartRecord {
    PartRecord {
        v: RECORD_VERSION,
        id: ids::part_id(msg_uuid, seq, kind.as_str()).to_string(),
        message_id: msg_uuid.to_string(),
        session_id: String::new(),
        seq,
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
    }
}

/// Build one message record plus its text parts. `last_msg_idx` is unused for
/// ids but kept for call-site symmetry; `texts` seeds the text parts.
#[allow(clippy::too_many_arguments)]
fn build_message(
    source_id: Uuid,
    _records: &[Record],
    _last_msg_idx: Option<usize>,
    role: &str,
    ts: i64,
    seq: u64,
    model: Option<&str>,
    texts: &[String],
) -> (MessageRecord, Vec<PartRecord>) {
    let msg_uuid = ids::message_id_by_seq(source_id, seq);
    let msg = MessageRecord {
        v: RECORD_VERSION,
        id: msg_uuid.to_string(),
        session_id: String::new(), // backfilled by the caller
        external_id: None,
        seq,
        parent_id: None,
        role: role.to_string(),
        timestamp: ts,
        model_provider: None,
        model_id: model.map(str::to_string),
        stop_reason: None,
        duration_ms: None,
        tokens: None,
        cost: None,
        response_id: None,
        metadata: Map::new(),
        extra: Map::new(),
    };
    let parts = texts
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let mut p = empty_part(msg_uuid, i as u64, PartKind::Text);
            p.text = Some(text.clone());
            p
        })
        .collect();
    (msg, parts)
}

/// Token usage from a `token_count` payload, tolerating the observed shapes
/// (`info` wrapper or flat keys).
fn extract_usage(payload: &Value) -> Usage {
    let src = payload.get("info").unwrap_or(payload);
    let u = |key: &str| src.get(key).and_then(Value::as_u64);
    Usage {
        input: u("input_tokens"),
        output: u("output_tokens"),
        cache_read: u("cached_input_tokens"),
        cache_write: None,
        reasoning: u("reasoning_output_tokens"),
        total: u("total_tokens"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/codex/rollout-2025-01-15T10-00-00-11111111-2222-4333-8444-555555555555.jsonl")
    }

    fn parse_fixture() -> CodexParsed {
        let source_id = ids::source_id("codex", "/fixtures/codex");
        CodexParser::new(source_id)
            .parse_file(&fixture_path())
            .unwrap()
    }

    #[test]
    fn parses_fixture_session_metadata() {
        let parsed = parse_fixture();
        let Record::Session(s) = &parsed.fragment.records[0] else {
            panic!("first record is the session");
        };
        assert_eq!(s.source_kind, "codex");
        assert_eq!(
            s.external_id.as_deref(),
            Some("11111111-2222-4333-8444-555555555555")
        );
        assert_eq!(s.cwd.as_deref(), Some("/home/dev/proj"));
        assert_eq!(s.title.as_deref(), Some("Explain what this repo does."));
        assert_eq!(s.model_id.as_deref(), Some("gpt-5-codex"));
        assert_eq!(
            s.metadata.get("git_branch").and_then(Value::as_str),
            Some("master")
        );
        assert_eq!(
            s.metadata.get("cli_version").and_then(Value::as_str),
            Some("0.45.0")
        );
        assert_eq!(
            s.started_at,
            crate::util::rfc3339_to_epoch_ms("2025-01-15T10:00:00.000Z").unwrap()
        );
        assert!(parsed.warnings.iter().any(|w| w.contains("future_thing")));
    }

    #[test]
    fn parses_fixture_messages_and_parts() {
        let parsed = parse_fixture();
        let session_id = match &parsed.fragment.records[0] {
            Record::Session(s) => s.id.clone(),
            _ => unreachable!(),
        };
        let messages: Vec<&MessageRecord> = parsed
            .fragment
            .records
            .iter()
            .filter_map(|r| match r {
                Record::Message(m) => Some(m),
                _ => None,
            })
            .collect();
        let roles: Vec<&str> = messages.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(
            roles,
            vec![
                "user",
                "user",
                "user",
                "assistant",
                "assistant",
                "assistant",
                "tool_result"
            ]
        );
        assert!(messages.iter().all(|m| m.session_id == session_id));

        let parts: Vec<&PartRecord> = parsed
            .fragment
            .records
            .iter()
            .filter_map(|r| match r {
                Record::Part(p) => Some(p),
                _ => None,
            })
            .collect();
        assert!(parts.iter().all(|p| p.session_id == session_id));
        let tool_call = parts
            .iter()
            .find(|p| p.kind == PartKind::ToolCall)
            .expect("tool_call part");
        assert_eq!(tool_call.tool_call_id.as_deref(), Some("call_1"));
        assert_eq!(tool_call.tool_name.as_deref(), Some("shell"));
        let tool_result = parts
            .iter()
            .find(|p| p.kind == PartKind::ToolResult)
            .expect("tool_result part");
        assert_eq!(tool_result.tool_call_id.as_deref(), Some("call_1"));
        assert_eq!(tool_result.text.as_deref(), Some("src  README.md"));
        assert!(parts.iter().any(|p| p.kind == PartKind::Thinking));

        // token_count attached to the last message (the tool_result one).
        let last = messages.last().unwrap();
        let usage = last.tokens.as_ref().expect("tokens attached");
        assert_eq!(usage.input, Some(100));
        assert_eq!(usage.output, Some(20));
        assert_eq!(usage.total, Some(120));

        // compaction stored as a session event.
        assert!(parsed.fragment.records.iter().any(|r| matches!(
            r,
            Record::SessionEvent(e) if e.event_type == "compaction"
        )));
    }

    #[test]
    fn missing_session_meta_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout-x.jsonl");
        std::fs::write(
            &path,
            "{\"timestamp\":\"2025-01-15T10:00:00Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"hi\"}}\n",
        )
        .unwrap();
        let err = CodexParser::new(ids::source_id("codex", "/x")).parse_file(&path);
        assert!(matches!(err, Err(Error::InvalidRecord(_))));
    }

    #[test]
    fn partial_last_line_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout-partial.jsonl");
        std::fs::write(
            &path,
            concat!(
                "{\"timestamp\":\"2025-01-15T10:00:00.000Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"x\",\"cwd\":\"/p\"}}\n",
                "{\"timestamp\":\"2025-01-15T10:00:01.000Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"hi\"}}\n",
                "{\"type\":\"event_msg\",\"payload\":{\"type\":\"user_mess"
            ),
        )
        .unwrap();
        let parsed = CodexParser::new(ids::source_id("codex", "/x"))
            .parse_file(&path)
            .unwrap();
        let msgs = parsed
            .fragment
            .records
            .iter()
            .filter(|r| matches!(r, Record::Message(_)))
            .count();
        assert_eq!(msgs, 1);
    }
}
