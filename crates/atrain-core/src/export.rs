//! Session export (Phase 4, P4-4).
//!
//! Exports one session (or a filtered set) as `md`, `json`, or `jsonl`.
//! The `canonical` flag emits the exact canonical JSONL record stream —
//! re-importing it yields identical logical records (verified by hash).

use std::path::Path;

use serde_json::Value;

use crate::archive;
use crate::catalog::{self, SessionCatalogEntry, ShardIndexEntry};
use crate::config::Repo;
use crate::error::{Error, Result};
use crate::model::Record;
use crate::util::epoch_ms_to_rfc3339;

/// Output formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Md,
    Json,
    Jsonl,
}

impl ExportFormat {
    pub fn parse(value: &str) -> Result<ExportFormat> {
        match value {
            "md" | "markdown" => Ok(ExportFormat::Md),
            "json" => Ok(ExportFormat::Json),
            "jsonl" => Ok(ExportFormat::Jsonl),
            other => Err(Error::Config(format!(
                "unknown export format {other:?} (want md, json, or jsonl)"
            ))),
        }
    }

    /// File extension for this format.
    pub fn extension(&self) -> &'static str {
        match self {
            ExportFormat::Md => "md",
            ExportFormat::Json => "json",
            ExportFormat::Jsonl => "jsonl",
        }
    }
}

/// Resolve a session id prefix (unique match) via the session catalog.
pub fn resolve_session(repo: &Repo, prefix: &str) -> Result<SessionCatalogEntry> {
    let sessions = catalog::read_entries::<SessionCatalogEntry>(&repo.sessions_path())?;
    let matches: Vec<&SessionCatalogEntry> = sessions
        .iter()
        .filter(|s| s.session_id.starts_with(prefix))
        .collect();
    match matches.len() {
        0 => Err(Error::Integrity(format!("no session matches {prefix}"))),
        1 => Ok(matches[0].clone()),
        n => Err(Error::Integrity(format!(
            "{n} sessions match {prefix}; be more specific"
        ))),
    }
}

/// Stream one session's records from its shard.
pub fn session_records(repo: &Repo, session_id: &str) -> Result<Vec<Record>> {
    let sessions = catalog::read_entries::<SessionCatalogEntry>(&repo.sessions_path())?;
    let index = catalog::read_entries::<ShardIndexEntry>(&repo.index_path())?;
    let entry = sessions
        .iter()
        .find(|s| s.session_id == session_id)
        .ok_or_else(|| Error::Integrity(format!("session {session_id} not in catalog")))?;
    let shard = catalog::find_session_shard(&sessions, &index, &entry.session_id)?;
    let path = repo.root.join(&shard.path);
    archive::stream_session_from_shard(repo, &path, session_id)
}

/// Render one session's records in the requested format.
///
/// `canonical = true` forces the canonical JSONL stream regardless of
/// format (md/json are record views; canonical export must round-trip).
pub fn render(records: &[Record], format: ExportFormat, canonical: bool) -> Result<String> {
    if canonical || format == ExportFormat::Jsonl {
        let mut out = String::new();
        for r in records {
            out.push_str(&crate::canonical::canonical_line(r)?);
            out.push('\n');
        }
        return Ok(out);
    }
    match format {
        ExportFormat::Json => Ok(serde_json::to_string_pretty(records)?),
        ExportFormat::Md => Ok(render_markdown(records)),
        ExportFormat::Jsonl => unreachable!(),
    }
}

/// Human-readable markdown timeline.
fn render_markdown(records: &[Record]) -> String {
    use crate::model::PartKind;
    let mut out = String::new();
    for r in records {
        match r {
            Record::Session(s) => {
                out.push_str(&format!(
                    "# {}\n\n",
                    s.title.as_deref().unwrap_or("(untitled)")
                ));
                out.push_str(&format!(
                    "- **session**: `{}`\n- **source**: {}\n- **started**: {}\n",
                    s.id,
                    s.source_kind,
                    epoch_ms_to_rfc3339(s.started_at).unwrap_or_else(|_| "?".into())
                ));
                if let Some(model) = &s.model_id {
                    out.push_str(&format!("- **model**: {}\n", model));
                }
                if let Some(cwd) = &s.cwd {
                    out.push_str(&format!("- **cwd**: `{cwd}`\n"));
                }
                if let Some(cost) = &s.cost {
                    out.push_str(&format!("- **cost**: {cost} USD\n"));
                }
                out.push('\n');
            }
            Record::Message(m) => {
                out.push_str(&format!(
                    "\n## {} · {}\n\n",
                    m.role,
                    epoch_ms_to_rfc3339(m.timestamp).unwrap_or_else(|_| "?".into())
                ));
            }
            Record::Part(p) => match p.kind {
                PartKind::Text => {
                    if let Some(text) = &p.text {
                        out.push_str(text);
                        out.push_str("\n\n");
                    }
                }
                PartKind::Thinking => {
                    if let Some(text) = &p.text {
                        out.push_str("<details><summary>thinking</summary>\n\n");
                        out.push_str(text);
                        out.push_str("\n\n</details>\n\n");
                    }
                }
                PartKind::ToolCall => {
                    out.push_str(&format!(
                        "> **tool call** `{}`{}\n\n",
                        p.tool_name.as_deref().unwrap_or("?"),
                        p.tool_call_id
                            .as_ref()
                            .map(|id| format!(" (`{id}`)"))
                            .unwrap_or_default()
                    ));
                    if let Some(args) = &p.arguments {
                        out.push_str(&format!("    ```json\n    {}\n    ```\n\n", compact(args)));
                    }
                }
                PartKind::ToolResult => {
                    let err = if p.is_error == Some(true) {
                        " **(error)**"
                    } else {
                        ""
                    };
                    out.push_str(&format!(
                        "> **tool result**{}{}\n\n",
                        err,
                        p.tool_name
                            .as_ref()
                            .map(|n| format!(" `{n}`"))
                            .unwrap_or_default()
                    ));
                    if let Some(text) = &p.text {
                        let preview: String = text.chars().take(2_000).collect();
                        out.push_str("    ```\n");
                        for line in preview.lines() {
                            out.push_str("    ");
                            out.push_str(line);
                            out.push('\n');
                        }
                        out.push_str("    ```\n\n");
                    }
                }
                _ => {
                    out.push_str(&format!("> _{} part_\n\n", p.kind.as_str()));
                }
            },
            Record::PartChunk(_) => out.push_str("> _oversized payload (see archive)_\n\n"),
            Record::MediaRef(m) => {
                out.push_str(&format!(
                    "> _media `{}` ({}, {} bytes)_\n\n",
                    m.id, m.media_type, m.raw_size
                ));
            }
            other => {
                out.push_str(&format!("_{}_\n\n", other.record_type()));
            }
        }
    }
    out
}

fn compact(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| v.to_string())
}

/// Write an export to `path` (parent dirs created).
pub fn write_export(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MessageRecord, PartKind, PartRecord, RECORD_VERSION, SessionRecord, Usage};
    use crate::staging::SessionFragment;
    use serde_json::{Map, json};

    fn seed_repo() -> (tempfile::TempDir, Repo, String) {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        let started = 1_761_984_000_000i64;
        let frag = SessionFragment {
            session_id: "s-export".into(),
            records: vec![
                Record::Session(SessionRecord {
                    v: RECORD_VERSION,
                    id: "s-export".into(),
                    source_id: "src".into(),
                    source_kind: "pi".into(),
                    project_id: None,
                    external_id: None,
                    parent_session_id: None,
                    root_session_id: None,
                    title: Some("Export me".into()),
                    cwd: Some("/home/dev/proj".into()),
                    agent: None,
                    model_provider: Some("example".into()),
                    model_id: Some("model-a".into()),
                    started_at: started,
                    ended_at: None,
                    tokens: None,
                    cost: Some("0.05".into()),
                    raw_path: None,
                    raw_hash: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Message(MessageRecord {
                    v: RECORD_VERSION,
                    id: "s-export-m0".into(),
                    session_id: "s-export".into(),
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
                Record::Part(PartRecord {
                    v: RECORD_VERSION,
                    id: "s-export-p0".into(),
                    message_id: "s-export-m0".into(),
                    session_id: "s-export".into(),
                    seq: 0,
                    kind: PartKind::Text,
                    text: Some("Please export this session.".into()),
                    media_id: None,
                    tool_call_id: None,
                    tool_name: None,
                    arguments: None,
                    is_error: None,
                    duration_ms: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Message(MessageRecord {
                    v: RECORD_VERSION,
                    id: "s-export-m1".into(),
                    session_id: "s-export".into(),
                    external_id: None,
                    seq: 1,
                    parent_id: None,
                    role: "assistant".into(),
                    timestamp: started + 100,
                    model_provider: None,
                    model_id: None,
                    stop_reason: None,
                    duration_ms: None,
                    tokens: Some(Usage {
                        input: Some(10),
                        output: Some(20),
                        cache_read: None,
                        cache_write: None,
                        reasoning: None,
                        total: None,
                    }),
                    cost: Some("0.05".into()),
                    response_id: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Part(PartRecord {
                    v: RECORD_VERSION,
                    id: "s-export-p1".into(),
                    message_id: "s-export-m1".into(),
                    session_id: "s-export".into(),
                    seq: 0,
                    kind: PartKind::ToolCall,
                    text: None,
                    media_id: None,
                    tool_call_id: Some("call-x".into()),
                    tool_name: Some("bash".into()),
                    arguments: Some(json!({"command": "ls -la"})),
                    is_error: None,
                    duration_ms: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
            ],
        };
        let frags = [frag];
        let written = crate::archive::write_shard(&repo, "00000000", &frags).unwrap();
        let (records, _) =
            crate::archive::read_shard(&repo, &repo.root.join(&written[0].path)).unwrap();
        let entries =
            crate::catalog::SessionCatalogEntry::from_shard(&written[0], &frags, &records).unwrap();
        crate::catalog::append_entries(
            &repo.index_path(),
            &[crate::catalog::ShardIndexEntry::from_written(&written[0])],
        )
        .unwrap();
        crate::catalog::append_entries(&repo.sessions_path(), &entries).unwrap();
        (tmp, repo, "s-export".into())
    }

    #[test]
    fn markdown_export_is_readable() {
        let (_tmp, repo, id) = seed_repo();
        let records = session_records(&repo, &id).unwrap();
        let md = render(&records, ExportFormat::Md, false).unwrap();
        assert!(md.contains("# Export me"));
        assert!(md.contains("Please export this session."));
        assert!(md.contains("**tool call** `bash`"));
        assert!(md.contains("call-x"));
        assert!(md.contains("0.05 USD"));
    }

    #[test]
    fn json_and_jsonl_exports() {
        let (_tmp, repo, id) = seed_repo();
        let records = session_records(&repo, &id).unwrap();
        let json_out = render(&records, ExportFormat::Json, false).unwrap();
        let parsed: Vec<Value> = serde_json::from_str(&json_out).unwrap();
        assert_eq!(parsed.len(), records.len());
        let jsonl = render(&records, ExportFormat::Jsonl, false).unwrap();
        assert_eq!(jsonl.lines().count(), records.len());
        assert!(jsonl.lines().all(|l| l.ends_with('}')));
    }

    #[test]
    fn canonical_export_reimports_identically() {
        let (_tmp, repo, id) = seed_repo();
        let records = session_records(&repo, &id).unwrap();
        let canonical = render(&records, ExportFormat::Json, true).unwrap();

        // Re-import: parse the canonical stream back into records.
        let reparsed = archive::parse_record_stream(canonical.as_bytes()).unwrap();
        assert_eq!(reparsed.len(), records.len());

        // Identical logical records: same session hash.
        let h1 = crate::canonical::session_hash(&records).unwrap();
        let h2 = crate::canonical::session_hash(&reparsed).unwrap();
        assert_eq!(h1, h2);
    }

    #[test]
    fn export_file_written() {
        let (tmp, repo, id) = seed_repo();
        let records = session_records(&repo, &id).unwrap();
        let md = render(&records, ExportFormat::Md, false).unwrap();
        let out = tmp.path().join("exports/session.md");
        write_export(&out, &md).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), md);
    }

    #[test]
    fn format_parse_and_prefix_resolution() {
        assert_eq!(ExportFormat::parse("md").unwrap(), ExportFormat::Md);
        assert!(ExportFormat::parse("pdf").is_err());
        let (_tmp, repo, _) = seed_repo();
        // Unique prefix works; unknown prefix errors.
        assert!(resolve_session(&repo, "s-exp").is_ok());
        assert!(resolve_session(&repo, "nope").is_err());
    }
}
