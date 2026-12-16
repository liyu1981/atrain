//! Google Antigravity CLI transcript parser
//! (doc/claude-codex-antigravity-plan.md §1.2).
//!
//! Conversations live at `~/.gemini/antigravity-cli/brain/<conv-uuid>/` with
//! the transcript at `.system_generated/logs/transcript.jsonl` (the
//! `transcript_full.jsonl` / `chunks/` copies are duplicates and are
//! ignored). Observed line shape:
//!
//! ```text
//! {step_index, source: USER_EXPLICIT|MODEL, type, status, created_at,
//!  content?, thinking?, tool_calls?: [{name, args}]}
//! ```
//!
//! - `USER_INPUT` → user message (content).
//! - `PLANNER_RESPONSE` → assistant message; `thinking` → thinking part;
//!   `tool_calls` → tool_call parts.
//! - `GENERIC` (source MODEL) → tool output → tool_result message.
//!
//! Unknown types are skipped with a warning. Session title/project come from
//! `cache/conversation_metadata.json` (joined by the adapter, not the
//! parser). No credential files are ever read.

use std::io::{BufRead, BufReader};
use std::path::Path;

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::error::Result;
use crate::ids;
use crate::model::{
    MessageRecord, PartKind, PartRecord, Record, SessionRecord, RECORD_VERSION,
};
use crate::staging::{MediaBlobs, SessionFragment};
use crate::util::rfc3339_lenient_to_epoch_ms;

/// One parsed Antigravity conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct AntigravityParsed {
    pub fragment: SessionFragment,
    pub media: MediaBlobs,
    pub warnings: Vec<String>,
}

/// Parser bound to one Antigravity source root (via its stable source id).
#[derive(Debug, Clone)]
pub struct AntigravityParser {
    source_id: Uuid,
}

impl AntigravityParser {
    pub fn new(source_id: Uuid) -> Self {
        Self { source_id }
    }

    /// Conversation id from a transcript path: the directory two levels up
    /// (`brain/<conv-id>/.system_generated/logs/transcript.jsonl`). Falls
    /// back to a content-hash uuid for custom layouts.
    pub fn conversation_id(path: &Path) -> String {
        path.ancestors()
            .nth(3)
            .and_then(|c| c.file_name())
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                ids::media_id(path.to_string_lossy().as_bytes())
            })
    }

    /// Parse a whole transcript file. A trailing line without a newline is
    /// treated as partial and skipped.
    pub fn parse_file(&self, path: &Path) -> Result<AntigravityParsed> {
        let file = std::fs::File::open(path)?;
        let reader = BufReader::new(file);
        let external = Self::conversation_id(path);
        let mut parsed = self.parse_reader(reader, Some(&external))?;
        if let (Some(path), Some(Record::Session(s))) =
            (path.to_str(), parsed.fragment.records.first_mut())
        {
            s.raw_path = Some(path.to_string());
        }
        Ok(parsed)
    }

    /// Parse from any buffered reader; `external_id` is the conversation id
    /// (derived from the path by `parse_file`, or supplied by tests).
    pub fn parse_reader<R: BufRead>(
        &self,
        mut reader: R,
        external_id: Option<&str>,
    ) -> Result<AntigravityParsed> {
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

        let external_id = external_id
            .map(str::to_string)
            .unwrap_or_else(|| ids::media_id(b"antigravity").to_string());
        let session_uuid = ids::session_id(self.source_id, &external_id);
        let session_id = session_uuid.to_string();

        let mut warnings: Vec<String> = Vec::new();
        let mut records: Vec<Record> = Vec::new();
        let mut started_at: Option<i64> = None;
        let mut ended_at: Option<i64> = None;
        let mut title: Option<String> = None;
        let mut msg_seq: u64 = 0;
        let mut last_ts: i64 = 0;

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
                .get("created_at")
                .and_then(Value::as_str)
                .and_then(|s| rfc3339_lenient_to_epoch_ms(s).ok())
                .unwrap_or(last_ts);
            last_ts = ts;
            started_at.get_or_insert(ts);
            ended_at = Some(ts);
            let step_type = obj.get("type").and_then(Value::as_str).unwrap_or("");
            let content = obj.get("content").and_then(Value::as_str).unwrap_or("");
            let thinking = obj.get("thinking").and_then(Value::as_str);
            let tool_calls = obj.get("tool_calls").and_then(Value::as_array).cloned();

            let msg_uuid = ids::message_id_by_seq(session_uuid, msg_seq);
            let mut parts: Vec<PartRecord> = Vec::new();
            let role;
            match step_type {
                "USER_INPUT" => {
                    role = "user";
                    let extracted = extract_user_request(content).or_else(|| {
                        (!content.trim().is_empty()).then(|| content.to_string())
                    });
                    if let Some(t) = extracted
                        .filter(|t| !t.trim().is_empty())
                        .filter(|_| title.is_none())
                    {
                        title = Some(truncate_title(&t));
                    }
                    if !content.is_empty() {
                        parts.push(make_part(msg_uuid, 0, PartKind::Text, Some(content)));
                    }
                }
                "PLANNER_RESPONSE" => {
                    role = "assistant";
                    if let Some(th) = thinking.filter(|t| !t.trim().is_empty()) {
                        parts.push(make_part(
                            msg_uuid,
                            parts.len() as u64,
                            PartKind::Thinking,
                            Some(th),
                        ));
                    }
                    for (i, call) in tool_calls.iter().flatten().enumerate() {
                        let mut p =
                            make_part(msg_uuid, parts.len() as u64 + i as u64, PartKind::ToolCall, None);
                        p.tool_name = call.get("name").and_then(Value::as_str).map(str::to_string);
                        p.arguments = call.get("args").cloned();
                        parts.push(p);
                    }
                }
                "GENERIC" => {
                    role = "tool_result";
                    if !content.is_empty() {
                        parts.push(make_part(
                            msg_uuid,
                            0,
                            PartKind::ToolResult,
                            Some(content),
                        ));
                    }
                }
                other => {
                    warnings.push(format!("skipping unknown step type {other:?}"));
                    continue;
                }
            }

            let message = MessageRecord {
                v: RECORD_VERSION,
                id: msg_uuid.to_string(),
                session_id: session_id.clone(),
                external_id: None,
                seq: msg_seq,
                parent_id: None,
                role: role.to_string(),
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
            for p in &mut parts {
                p.session_id = session_id.clone();
            }
            records.push(Record::Message(message));
            for p in parts {
                records.push(Record::Part(p));
            }
            msg_seq += 1;
        }

        let session = SessionRecord {
            v: RECORD_VERSION,
            id: session_uuid.to_string(),
            source_id: self.source_id.to_string(),
            source_kind: crate::adapter::SourceKind::Antigravity.as_str().into(),
            project_id: None,
            external_id: Some(external_id),
            parent_session_id: None,
            root_session_id: None,
            title,
            cwd: None,
            agent: None,
            model_provider: None,
            model_id: None,
            started_at: started_at.unwrap_or(last_ts),
            ended_at,
            tokens: None,
            cost: None,
            raw_path: None,
            raw_hash: None,
            metadata: Map::new(),
            extra: Map::new(),
        };

        let mut all = vec![Record::Session(session)];
        all.extend(records);
        Ok(AntigravityParsed {
            fragment: SessionFragment { session_id, records: all },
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

/// The user's actual request, extracted from the `<USER_REQUEST>` wrapper
/// Antigravity puts around it.
fn extract_user_request(content: &str) -> Option<String> {
    let start = content.find("<USER_REQUEST>")? + "<USER_REQUEST>".len();
    let rest = &content[start..];
    let end = rest.find("</USER_REQUEST>")?;
    Some(rest[..end].trim().to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/antigravity/brain/conv-1/.system_generated/logs/transcript.jsonl")
    }

    #[test]
    fn parses_transcript_steps() {
        let source_id = ids::source_id("antigravity", "/fixtures/antigravity/brain");
        let parsed = AntigravityParser::new(source_id).parse_file(&fixture()).unwrap();
        let Record::Session(s) = &parsed.fragment.records[0] else {
            panic!("first record is the session");
        };
        assert_eq!(s.source_kind, "antigravity");
        assert_eq!(s.external_id.as_deref(), Some("conv-1"));
        assert_eq!(s.title.as_deref(), Some("Explain this repo"));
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
        assert_eq!(roles, vec!["user", "assistant", "tool_result"]);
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
        assert_eq!(call.tool_name.as_deref(), Some("view_file"));
        assert!(call.arguments.is_some());
        let result = parts
            .iter()
            .find(|p| p.kind == PartKind::ToolResult)
            .unwrap();
        assert!(result.text.as_deref().unwrap().contains("file contents"));
    }

    #[test]
    fn unknown_step_types_are_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("brain/conv-9/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            concat!(
                "{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"created_at\":\"2026-01-01T00:00:00Z\",\"content\":\"hi\"}\n",
                "{\"step_index\":1,\"source\":\"MODEL\",\"type\":\"FUTURE\",\"created_at\":\"2026-01-01T00:00:01Z\",\"content\":\"?\"}\n",
            ),
        )
        .unwrap();
        let parsed = AntigravityParser::new(ids::source_id("antigravity", "/x"))
            .parse_file(&path)
            .unwrap();
        assert!(parsed.warnings.iter().any(|w| w.contains("FUTURE")));
    }
}