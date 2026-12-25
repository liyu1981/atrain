//! Claude Code session parser (doc/claude-codex-antigravity-plan.md §1.3).
//!
//! Implemented from the documented on-disk format (Claude Code is not
//! installed on the dev machine; an observation gate against a real install
//! remains in the plan):
//!
//! - Root: `~/.claude/projects/<path-slug>/<session-uuid>.jsonl`, where the
//!   slug is the absolute project path with separators replaced by `-`.
//! - Line types: `user` / `assistant` / `summary` (plus `system` and
//!   others). Shared fields: `uuid`, `parentUuid`, `sessionId`, `timestamp`,
//!   `cwd`, `gitBranch`, `isSidechain`.
//! - `user` lines carry `message.content` as a string or blocks
//!   (`text`, `tool_result`).
//! - `assistant` lines carry `message.content` blocks (`text`, `thinking`,
//!   `tool_use`) plus `model` and `usage`.
//! - `summary` lines carry the session title.
//!
//! Unknown line types are skipped with a warning. Redaction is applied
//! downstream in the ingest pipeline, not here. No credential files are
//! read.
//!
//! The parser is also reused by the experimental Cursor and Copilot sources
//! (their transcripts are Claude-compatible JSONL): [`ClaudeParser::with_kind`]
//! selects the source recorded on the session; the parsing itself is
//! deliberately lenient so unobserved format drift degrades to warnings.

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
use crate::util::rfc3339_to_epoch_ms;

/// One parsed Claude Code session.
#[derive(Debug, Clone, PartialEq)]
pub struct ClaudeParsed {
    pub fragment: SessionFragment,
    pub media: MediaBlobs,
    pub warnings: Vec<String>,
}

/// Parser bound to one Claude source root (via its stable source id).
#[derive(Debug, Clone)]
pub struct ClaudeParser {
    source_id: Uuid,
    kind: crate::adapter::SourceKind,
}

impl ClaudeParser {
    pub fn new(source_id: Uuid) -> Self {
        Self {
            source_id,
            kind: crate::adapter::SourceKind::Claude,
        }
    }

    /// Record sessions under a different source (Cursor, Copilot) while
    /// keeping the same lenient Claude-compatible parsing.
    pub fn with_kind(mut self, kind: crate::adapter::SourceKind) -> Self {
        self.kind = kind;
        self
    }

    /// Parse a whole session file. A trailing line without a newline is
    /// treated as partial and skipped.
    pub fn parse_file(&self, path: &Path) -> Result<ClaudeParsed> {
        let file = std::fs::File::open(path)?;
        let reader = BufReader::new(file);
        let external = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string);
        let mut parsed = self.parse_reader(reader, external.as_deref())?;
        if let (Some(path), Some(Record::Session(s))) =
            (path.to_str(), parsed.fragment.records.first_mut())
        {
            s.raw_path = Some(path.to_string());
        }
        Ok(parsed)
    }

    /// Parse from any buffered reader; `external_id` falls back to the
    /// first line's `sessionId`.
    pub fn parse_reader<R: BufRead>(
        &self,
        mut reader: R,
        external_id: Option<&str>,
    ) -> Result<ClaudeParsed> {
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
        let mut external_id = external_id.map(str::to_string);
        let mut title: Option<String> = None;
        let mut cwd: Option<String> = None;
        let mut git_branch: Option<String> = None;
        let mut model: Option<String> = None;
        let mut started_at: Option<i64> = None;
        let mut ended_at: Option<i64> = None;
        let mut msg_seq: u64 = 0;
        let mut last_ts: i64 = 0;
        let mut session_uuid: Option<Uuid> = None;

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
                .and_then(|s| rfc3339_to_epoch_ms(s).ok())
                .unwrap_or(last_ts);
            last_ts = ts;
            started_at.get_or_insert(ts);
            ended_at = Some(ts);
            if external_id.is_none() {
                external_id = obj
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
            if let Some(ext) = external_id.as_deref().filter(|_| session_uuid.is_none()) {
                session_uuid = Some(ids::session_id(self.source_id, ext));
            }
            if cwd.is_none() {
                cwd = obj.get("cwd").and_then(Value::as_str).map(str::to_string);
            }
            if git_branch.is_none() {
                git_branch = obj
                    .get("gitBranch")
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }

            let line_type = obj.get("type").and_then(Value::as_str).unwrap_or("");
            let message = obj.get("message");
            let parent_id = obj.get("parentUuid").and_then(Value::as_str);

            match line_type {
                "user" | "assistant" => {
                    let Some(message) = message else {
                        warnings.push(format!("{line_type} line has no message"));
                        continue;
                    };
                    let role = if line_type == "assistant" {
                        "assistant"
                    } else {
                        "user"
                    };
                    if role == "assistant" {
                        model = message
                            .get("model")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                    }
                    let usage = message.get("usage").map(extract_usage);
                    let msg_uuid =
                        ids::message_id_by_seq(session_uuid.unwrap_or_default(), msg_seq);
                    let mut parts: Vec<PartRecord> = Vec::new();
                    match message.get("content") {
                        Some(Value::String(text)) => {
                            if !text.is_empty() {
                                parts.push(make_part(msg_uuid, 0, PartKind::Text, Some(text)));
                            }
                        }
                        Some(Value::Array(blocks)) => {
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
                                    "thinking" => make_part(
                                        msg_uuid,
                                        seq,
                                        PartKind::Thinking,
                                        block.get("thinking").and_then(Value::as_str),
                                    ),
                                    "tool_use" => {
                                        let mut p =
                                            make_part(msg_uuid, seq, PartKind::ToolCall, None);
                                        p.tool_call_id = block
                                            .get("id")
                                            .and_then(Value::as_str)
                                            .map(str::to_string);
                                        p.tool_name = block
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .map(str::to_string);
                                        p.arguments = block.get("input").cloned();
                                        p
                                    }
                                    "tool_result" => {
                                        let mut p =
                                            make_part(msg_uuid, seq, PartKind::ToolResult, None);
                                        p.tool_call_id = block
                                            .get("tool_use_id")
                                            .and_then(Value::as_str)
                                            .map(str::to_string);
                                        p.is_error = block.get("is_error").and_then(Value::as_bool);
                                        p.text = tool_result_text(block.get("content"));
                                        p
                                    }
                                    other => {
                                        warnings.push(format!(
                                            "skipping unknown content block {other:?}"
                                        ));
                                        continue;
                                    }
                                };
                                part.session_id = String::new();
                                parts.push(part);
                            }
                        }
                        Some(other) => {
                            warnings.push(format!(
                                "message content is not a string or array ({other})"
                            ));
                        }
                        None => {}
                    }
                    let message_record = MessageRecord {
                        v: RECORD_VERSION,
                        id: msg_uuid.to_string(),
                        session_id: String::new(),
                        external_id: None,
                        seq: msg_seq,
                        parent_id: parent_id.map(str::to_string),
                        role: role.to_string(),
                        timestamp: ts,
                        model_provider: None,
                        model_id: model.clone(),
                        stop_reason: message
                            .get("stop_reason")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        duration_ms: None,
                        tokens: usage,
                        cost: None,
                        response_id: None,
                        metadata: Map::new(),
                        extra: Map::new(),
                    };
                    msg_seq += 1;
                    records.push(Record::Message(message_record));
                    for mut p in parts {
                        p.session_id = String::new();
                        records.push(Record::Part(p));
                    }
                }
                "summary" => {
                    if title.is_none() {
                        title = obj
                            .get("summary")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                    }
                }
                "system" => {
                    // System/hook noise: skipped deliberately, no warning.
                }
                other => {
                    warnings.push(format!("skipping unknown line type {other:?}"));
                }
            }
        }

        let Some(external_id) = external_id else {
            return Err(Error::InvalidRecord(
                "claude session file has no session id".into(),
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

        let mut metadata: Map<String, Value> = Map::new();
        if let Some(b) = git_branch {
            metadata.insert("git_branch".into(), Value::String(b));
        }

        let session = SessionRecord {
            v: RECORD_VERSION,
            id: session_uuid.to_string(),
            source_id: self.source_id.to_string(),
            source_kind: self.kind.as_str().into(),
            project_id: None,
            external_id: Some(external_id),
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
        Ok(ClaudeParsed {
            fragment: SessionFragment {
                session_id,
                records: all,
            },
            media: MediaBlobs::new(),
            warnings,
        })
    }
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

/// `tool_result.content` is either a string or an array of text blocks.
fn tool_result_text(content: Option<&Value>) -> Option<String> {
    match content? {
        Value::String(s) => Some(s.clone()),
        Value::Array(blocks) => {
            let texts: Vec<&str> = blocks
                .iter()
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect();
            Some(texts.join("\n"))
        }
        other => Some(other.to_string()),
    }
}

fn extract_usage(usage: &Value) -> Usage {
    let u = |key: &str| usage.get(key).and_then(Value::as_u64);
    Usage {
        input: u("input_tokens"),
        output: u("output_tokens"),
        cache_read: u("cache_read_input_tokens"),
        cache_write: u("cache_creation_input_tokens"),
        reasoning: u("reasoning_output_tokens"),
        total: u("total_tokens"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/claude/projects/-home-dev-proj/11111111-2222-4333-8444-555555555555.jsonl")
    }

    #[test]
    fn parses_fixture_session() {
        let source_id = ids::source_id("claude-code", "/fixtures/claude/projects");
        let parsed = ClaudeParser::new(source_id).parse_file(&fixture()).unwrap();
        let Record::Session(s) = &parsed.fragment.records[0] else {
            panic!("first record is the session");
        };
        assert_eq!(s.source_kind, "claude-code");
        assert_eq!(
            s.external_id.as_deref(),
            Some("11111111-2222-4333-8444-555555555555")
        );
        assert_eq!(s.cwd.as_deref(), Some("/home/dev/proj"));
        assert_eq!(
            s.metadata.get("git_branch").and_then(Value::as_str),
            Some("main")
        );
        assert_eq!(s.title.as_deref(), Some("Summarize the repo"));
        assert_eq!(s.model_id.as_deref(), Some("claude-sonnet-4-5"));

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
        assert_eq!(roles, vec!["user", "assistant", "user"]);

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
        assert_eq!(call.tool_call_id.as_deref(), Some("toolu_1"));
        assert_eq!(call.tool_name.as_deref(), Some("Bash"));
        let result = parts
            .iter()
            .find(|p| p.kind == PartKind::ToolResult)
            .unwrap();
        assert_eq!(result.tool_call_id.as_deref(), Some("toolu_1"));
        assert_eq!(result.text.as_deref(), Some("file contents"));

        let assistant = messages.iter().find(|m| m.role == "assistant").unwrap();
        let usage = assistant.tokens.as_ref().expect("usage on assistant");
        assert_eq!(usage.input, Some(10));
        assert_eq!(usage.output, Some(20));
        assert_eq!(usage.cache_read, Some(5));
    }

    #[test]
    fn unknown_line_types_warn() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("22222222-3333-4444-8555-666666666666.jsonl");
        std::fs::write(
            &path,
            concat!(
                "{\"type\":\"user\",\"sessionId\":\"x\",\"timestamp\":\"2026-01-01T00:00:00Z\",\"message\":{\"role\":\"user\",\"content\":\"hi\"}}\n",
                "{\"type\":\"queue-operation\",\"content\":\"?\"}\n",
            ),
        )
        .unwrap();
        let parsed = ClaudeParser::new(ids::source_id("claude-code", "/x"))
            .parse_file(&path)
            .unwrap();
        assert!(
            parsed
                .warnings
                .iter()
                .any(|w| w.contains("queue-operation"))
        );
    }

    #[test]
    fn experimental_sources_reuse_the_lenient_parser() {
        // Cursor and Copilot fixtures are Claude-compatible JSONL (synthetic,
        // built from documented formats; see fixtures/README.md). Parsing
        // must succeed and record the experimental source kind.
        for (rel, kind, external) in [
            (
                "../../fixtures/cursor/projects/-home-dev-proj/33333333-3333-4333-8333-444444444444.jsonl",
                crate::adapter::SourceKind::Cursor,
                "33333333-3333-4333-8333-444444444444",
            ),
            (
                "../../fixtures/copilot/sessions/44444444-4444-4433-8444-555555555555.jsonl",
                crate::adapter::SourceKind::Copilot,
                "44444444-4444-4433-8444-555555555555",
            ),
        ] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
            let parsed = ClaudeParser::new(ids::source_id(kind.as_str(), "/fixtures"))
                .with_kind(kind)
                .parse_file(&path)
                .unwrap();
            let Record::Session(s) = &parsed.fragment.records[0] else {
                panic!("first record is the session");
            };
            assert_eq!(s.source_kind, kind.as_str());
            assert_eq!(s.external_id.as_deref(), Some(external));
            assert_eq!(s.cwd.as_deref(), Some("/home/dev/proj"));
            assert!(
                parsed
                    .fragment
                    .records
                    .iter()
                    .any(|r| matches!(r, Record::Part(p) if p.kind == PartKind::ToolCall)),
                "tool calls map for {kind:?}"
            );
        }
    }
}
