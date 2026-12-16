//! DeepSeek Harness (dsh) session parser
//! (doc/claude-codex-antigravity-plan.md §1.4).
//!
//! Implemented from the open-source schema (github.com/deepseek-ai/deepseek-harness;
//! no install or API key involved — the format is published and versioned in
//! repo):
//!
//! - Root: `$DSH_HOME` else `~/.dsh`, sessions under `<root>/sessions/`; layout
//!   `<sessions>/<projectKey(cwd)>/<encodedSessionId>/session[.vN].jsonl[.zstd]`
//!   (format v0 keeps `session.jsonl`, later generations `session.vN.jsonl`).
//! - First line, header record: `{type: 'session', version, id, createdAt
//!   (epoch ms), cwd?, parentSession?, isSeeded, origin?, delegationDepth,
//!   agentPreset?}`.
//! - Event lines: envelope `{type, seq, time (epoch ms), data, ignorable?}`.
//!   Mapped here: `user/message` and `assistant/message` (content blocks
//!   `text` / `reasoning` / `tool-call`), `tool/result` (role `tool` message),
//!   `session/title`. `system/message` / `developer/message` are skipped
//!   deliberately; unknown types are skipped with a warning (the harness
//!   itself refuses unknown required types — recorded divergence).
//! - Token usage rides on `assistant/message` (`data.usage`: inputTokens /
//!   outputTokens / totalTokens). Git branch/repo are not in the log.
//!
//! Unknown line types are skipped with a warning. Redaction is applied
//! downstream in the ingest pipeline, not here. No credential files are read.

use std::io::{BufRead, BufReader};
use std::path::Path;

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::ids;
use crate::model::{
    MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionRecord, Usage,
};
use crate::staging::{MediaBlobs, SessionFragment};

/// One parsed DeepSeek Harness session.
#[derive(Debug, Clone, PartialEq)]
pub struct DeepSeekParsed {
    pub fragment: SessionFragment,
    pub media: MediaBlobs,
    pub warnings: Vec<String>,
}

/// Parser bound to one DeepSeek source root (via its stable source id).
#[derive(Debug, Clone)]
pub struct DeepSeekParser {
    source_id: Uuid,
}

impl DeepSeekParser {
    pub fn new(source_id: Uuid) -> Self {
        Self { source_id }
    }

    /// Parse a whole session log (`.jsonl` or `.jsonl.zstd`, chosen by suffix).
    /// A trailing line without a newline is treated as partial and skipped.
    pub fn parse_file(&self, path: &Path) -> Result<DeepSeekParsed> {
        let file = std::fs::File::open(path)?;
        let reader: Box<dyn BufRead> = if path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.ends_with(".jsonl.zstd"))
        {
            Box::new(BufReader::new(zstd::Decoder::new(file)?))
        } else {
            Box::new(BufReader::new(file))
        };
        let mut parsed = self.parse_reader(reader, None)?;
        if let (Some(path), Some(Record::Session(s))) =
            (path.to_str(), parsed.fragment.records.first_mut())
        {
            s.raw_path = Some(path.to_string());
        }
        Ok(parsed)
    }

    /// Parse from any buffered reader; the first line must be the session
    /// header (`type: 'session'`).
    pub fn parse_reader<R: BufRead>(
        &self,
        mut reader: R,
        _external_id: Option<&str>,
    ) -> Result<DeepSeekParsed> {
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
        let mut title: Option<String> = None;
        let mut cwd: Option<String> = None;
        let mut model: Option<String> = None;
        let mut agent: Option<String> = None;
        let mut started_at: Option<i64> = None;
        let mut ended_at: Option<i64> = None;
        let mut msg_seq: u64 = 0;
        let mut last_ts: i64 = 0;
        let mut session_id_str: Option<String> = None;
        let mut saw_header = false;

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
            let ts = obj.get("time").and_then(Value::as_i64).unwrap_or(last_ts);
            last_ts = ts;
            ended_at = Some(ts);

            let line_type = obj.get("type").and_then(Value::as_str).unwrap_or("");
            if !saw_header {
                if line_type != "session" {
                    return Err(Error::InvalidRecord(
                        "deepseek session log does not start with a session header".into(),
                    ));
                }
                saw_header = true;
                started_at = Some(obj.get("createdAt").and_then(Value::as_i64).unwrap_or(ts));
                cwd = obj.get("cwd").and_then(Value::as_str).map(str::to_string);
                agent = obj
                    .get("agentPreset")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let id = obj
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Error::InvalidRecord("session header has no id".into()))?;
                session_id_str = Some(id.to_string());
                continue;
            }

            let data = obj.get("data").cloned().unwrap_or(Value::Null);
            match line_type {
                "user/message" | "assistant/message" => {
                    // user/message carries the message directly; assistant/
                    // message nests it under `message`.
                    let message = if line_type == "assistant/message" {
                        data.get("message").cloned()
                    } else {
                        Some(data.clone())
                    };
                    let Some(message) = message else {
                        warnings.push(format!("{line_type} has no message"));
                        continue;
                    };
                    let role = if line_type == "assistant/message" {
                        "assistant"
                    } else {
                        "user"
                    };
                    if role == "assistant"
                        && let Some(source) = message.get("source")
                    {
                        model = source
                            .get("model")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                    }
                    let usage = if role == "assistant" {
                        data.get("usage").map(extract_usage)
                    } else {
                        None
                    };
                    let msg_uuid = ids::message_id_by_seq(
                        ids::session_id(self.source_id, session_id_str.as_deref().unwrap_or("")),
                        msg_seq,
                    );
                    let mut parts = content_parts(&message, msg_uuid, &mut warnings);
                    let message_record = MessageRecord {
                        v: RECORD_VERSION,
                        id: msg_uuid.to_string(),
                        session_id: String::new(),
                        external_id: message
                            .get("id")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        seq: msg_seq,
                        parent_id: None,
                        role: role.to_string(),
                        timestamp: ts,
                        model_provider: message
                            .get("source")
                            .and_then(|s| s.get("provider"))
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        model_id: if role == "assistant" {
                            model.clone()
                        } else {
                            None
                        },
                        stop_reason: None,
                        duration_ms: None,
                        tokens: usage,
                        cost: None,
                        response_id: None,
                        metadata: Map::new(),
                        extra: Map::new(),
                    };
                    msg_seq += 1;
                    records.push(Record::Message(message_record));
                    for p in &mut parts {
                        p.session_id = String::new();
                    }
                    records.extend(parts.into_iter().map(Record::Part));
                }
                "tool/result" => {
                    let Some(message) = data.get("message") else {
                        warnings.push("tool/result has no message".to_string());
                        continue;
                    };
                    let msg_uuid = ids::message_id_by_seq(
                        ids::session_id(self.source_id, session_id_str.as_deref().unwrap_or("")),
                        msg_seq,
                    );
                    let mut part = make_part(msg_uuid, 0, PartKind::ToolResult, None);
                    part.tool_call_id = message
                        .get("toolCallId")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    part.is_error = message.get("isError").and_then(Value::as_bool);
                    part.text = block_texts(message.get("content"));
                    part.session_id = String::new();
                    let message_record = MessageRecord {
                        v: RECORD_VERSION,
                        id: msg_uuid.to_string(),
                        session_id: String::new(),
                        external_id: message
                            .get("id")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        seq: msg_seq,
                        parent_id: None,
                        role: "tool".to_string(),
                        timestamp: ts,
                        model_provider: None,
                        model_id: None,
                        stop_reason: None,
                        duration_ms: None,
                        tokens: None,
                        cost: None,
                        response_id: None,
                        metadata: Map::new(),
                        extra: Map::new(),
                    };
                    msg_seq += 1;
                    records.push(Record::Message(message_record));
                    records.push(Record::Part(part));
                }
                "session/title" => {
                    if title.is_none() {
                        title = data
                            .get("title")
                            .and_then(Value::as_str)
                            .or_else(|| {
                                data.get("snapshot")
                                    .and_then(|s| s.get("title"))
                                    .and_then(Value::as_str)
                            })
                            .map(str::to_string);
                    }
                }
                "system/message" | "developer/message" => {
                    // System prompts / tool-addition noise: skipped deliberately.
                }
                other => {
                    warnings.push(format!("skipping unknown event type {other:?}"));
                }
            }
        }

        let Some(external_id) = session_id_str else {
            return Err(Error::InvalidRecord(
                "deepseek session file has no session id".into(),
            ));
        };
        let session_uuid = ids::session_id(self.source_id, &external_id);
        let session_id = session_uuid.to_string();
        for r in &mut records {
            match r {
                Record::Message(m) => m.session_id = session_id.clone(),
                Record::Part(p) => p.session_id = session_id.clone(),
                _ => {}
            }
        }

        let metadata: Map<String, Value> = Map::new();

        let session = SessionRecord {
            v: RECORD_VERSION,
            id: session_uuid.to_string(),
            source_id: self.source_id.to_string(),
            source_kind: crate::adapter::SourceKind::DeepSeek.as_str().into(),
            project_id: None,
            external_id: Some(external_id),
            parent_session_id: None,
            root_session_id: None,
            title,
            cwd,
            agent,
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
        Ok(DeepSeekParsed {
            fragment: SessionFragment {
                session_id,
                records: all,
            },
            media: MediaBlobs::new(),
            warnings,
        })
    }
}

/// Content blocks → parts: `text`, `reasoning`, `tool-call`; image/file blocks
/// are skipped with a warning (media packs are out of scope for v1).
fn content_parts(message: &Value, msg_uuid: Uuid, warnings: &mut Vec<String>) -> Vec<PartRecord> {
    let mut parts: Vec<PartRecord> = Vec::new();
    let Some(blocks) = message.get("content").and_then(Value::as_array) else {
        return parts;
    };
    for (i, block) in blocks.iter().enumerate() {
        let seq = i as u64;
        let bt = block.get("type").and_then(Value::as_str).unwrap_or("");
        let mut part = match bt {
            "text" => make_part(
                msg_uuid,
                seq,
                PartKind::Text,
                block.get("text").and_then(Value::as_str),
            ),
            "reasoning" => make_part(
                msg_uuid,
                seq,
                PartKind::Thinking,
                block.get("text").and_then(Value::as_str),
            ),
            "tool-call" => {
                let mut p = make_part(msg_uuid, seq, PartKind::ToolCall, None);
                p.tool_call_id = block.get("id").and_then(Value::as_str).map(str::to_string);
                p.tool_name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                p.arguments = block.get("arguments").cloned();
                p
            }
            other => {
                warnings.push(format!("skipping unsupported content block {other:?}"));
                continue;
            }
        };
        part.session_id = String::new();
        parts.push(part);
    }
    parts
}

fn make_part(msg_uuid: Uuid, seq: u64, kind: PartKind, text: Option<&str>) -> PartRecord {
    PartRecord {
        v: RECORD_VERSION,
        id: ids::part_id(msg_uuid, seq, kind.as_str()).to_string(),
        message_id: msg_uuid.to_string(),
        session_id: String::new(),
        seq,
        kind,
        text: text.map(str::to_string),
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

/// Join the text blocks of a message content array (tool results).
fn block_texts(content: Option<&Value>) -> Option<String> {
    let blocks = content?.as_array()?;
    let texts: Vec<&str> = blocks
        .iter()
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .collect();
    if texts.is_empty() {
        None
    } else {
        Some(texts.join("\n"))
    }
}

fn extract_usage(usage: &Value) -> Usage {
    Usage {
        input: usage.get("inputTokens").and_then(Value::as_u64),
        output: usage.get("outputTokens").and_then(Value::as_u64),
        cache_read: None,
        cache_write: None,
        reasoning: None,
        total: usage.get("totalTokens").and_then(Value::as_u64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../fixtures/deepseek/sessions/--home-dev-proj--/11111111-2222-4333-8444-555555555555/session.v4.jsonl",
        )
    }

    #[test]
    fn parses_fixture_session() {
        let source_id = ids::source_id("deepseek-harness", "/fixtures/deepseek/sessions");
        let parsed = DeepSeekParser::new(source_id)
            .parse_file(&fixture())
            .unwrap();
        let Record::Session(s) = &parsed.fragment.records[0] else {
            panic!("first record is the session");
        };
        assert_eq!(s.source_kind, "deepseek-harness");
        assert_eq!(
            s.external_id.as_deref(),
            Some("11111111-2222-4333-8444-555555555555")
        );
        assert_eq!(s.cwd.as_deref(), Some("/home/dev/proj"));
        assert_eq!(s.title.as_deref(), Some("Explore the repo"));
        assert_eq!(s.model_id.as_deref(), Some("deepseek-v4-pro"));
        assert_eq!(s.agent.as_deref(), Some("default"));
        assert_eq!(s.started_at, 1767225600000);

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
        assert_eq!(roles, vec!["user", "assistant", "tool"]);
        let assistant = messages.iter().find(|m| m.role == "assistant").unwrap();
        let usage = assistant.tokens.as_ref().expect("usage on assistant");
        assert_eq!(usage.input, Some(10));
        assert_eq!(usage.output, Some(20));
        assert_eq!(usage.total, Some(30));

        let parts: Vec<&PartRecord> = parsed
            .fragment
            .records
            .iter()
            .filter_map(|r| match r {
                Record::Part(p) => Some(p),
                _ => None,
            })
            .collect();
        assert!(parts.iter().any(|p| p.kind == PartKind::Thinking));
        let call = parts.iter().find(|p| p.kind == PartKind::ToolCall).unwrap();
        assert_eq!(call.tool_call_id.as_deref(), Some("call_1"));
        assert_eq!(call.tool_name.as_deref(), Some("bash"));
        let result = parts
            .iter()
            .find(|p| p.kind == PartKind::ToolResult)
            .unwrap();
        assert_eq!(result.tool_call_id.as_deref(), Some("call_1"));
        assert_eq!(result.text.as_deref(), Some("file contents"));

        assert!(
            parsed.warnings.iter().any(|w| w.contains("future/unknown")),
            "unknown event types warn: {:?}",
            parsed.warnings
        );
    }

    #[test]
    fn parses_zstd_logs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.v4.jsonl.zstd");
        let raw = std::fs::read(fixture()).unwrap();
        std::fs::write(&path, zstd::bulk::compress(&raw, 3).unwrap()).unwrap();
        let parsed = DeepSeekParser::new(ids::source_id("deepseek-harness", "/x"))
            .parse_file(&path)
            .unwrap();
        assert_eq!(parsed.fragment.records.len(), 9);
    }

    #[test]
    fn missing_header_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.jsonl");
        std::fs::write(
            &path,
            "{\"type\":\"user/message\",\"seq\":0,\"time\":1,\"data\":{}}\n",
        )
        .unwrap();
        let err = DeepSeekParser::new(ids::source_id("deepseek-harness", "/x")).parse_file(&path);
        assert!(err.is_err());
    }
}
