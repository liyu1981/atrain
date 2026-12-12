//! Filterable, sortable, paginated session listings over the query DB
//! (Phase 4, P4-2).
//!
//! Everything is composed in SQL (`WHERE`/`ORDER BY`/`LIMIT`/`OFFSET`), so
//! listings never load the full corpus into memory. Pagination uses
//! LIMIT/OFFSET over indexed columns; result rows are streamed one at a
//! time from SQLite.

use rusqlite::Connection;

use crate::error::{Error, Result};
use crate::query::rusqlite_err;

/// One listed session row (query DB projection).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SessionRow {
    pub session_id: String,
    pub source_kind: String,
    pub project_id: Option<String>,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub agent: Option<String>,
    pub model_provider: Option<String>,
    pub model_id: Option<String>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub cost_usd: Option<String>,
    pub message_count: u64,
    pub record_count: u64,
}

/// Sort order for listings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    /// Newest first (default).
    #[default]
    StartedDesc,
    /// Oldest first.
    StartedAsc,
    /// Title A→Z (NULLs last).
    TitleAsc,
}

impl SortOrder {
    fn as_str(&self) -> &'static str {
        match self {
            SortOrder::StartedDesc => "started_at DESC",
            SortOrder::StartedAsc => "started_at ASC",
            SortOrder::TitleAsc => "title IS NULL, title ASC",
        }
    }

    pub fn parse(value: &str) -> Result<SortOrder> {
        match value {
            "started_desc" | "newest" => Ok(SortOrder::StartedDesc),
            "started_asc" | "oldest" => Ok(SortOrder::StartedAsc),
            "title_asc" | "title" => Ok(SortOrder::TitleAsc),
            other => Err(Error::Config(format!(
                "unknown sort {other:?} (want started_desc, started_asc, or title_asc)"
            ))),
        }
    }
}

/// Filters for [`list_sessions`]; all optional, all composed in SQL.
#[derive(Debug, Clone, Default)]
pub struct SessionFilter {
    /// Exact source kind: `pi`, `pig`, `opencode`.
    pub source_kind: Option<String>,
    /// Exact project id.
    pub project_id: Option<String>,
    /// Exact model id.
    pub model_id: Option<String>,
    /// Exact model provider.
    pub model_provider: Option<String>,
    /// Inclusive lower bound on started_at (epoch ms).
    pub since: Option<i64>,
    /// Inclusive upper bound on started_at (epoch ms).
    pub until: Option<i64>,
    /// Substring match on title (case-insensitive).
    pub title_contains: Option<String>,
    /// Only sessions with at least one message.
    pub has_messages: Option<bool>,
}

/// A composed listing request.
#[derive(Debug, Clone, Default)]
pub struct ListRequest {
    pub filter: SessionFilter,
    pub sort: SortOrder,
    pub limit: u64,
    pub offset: u64,
}

impl ListRequest {
    fn new() -> ListRequest {
        ListRequest {
            filter: SessionFilter::default(),
            sort: SortOrder::default(),
            limit: 50,
            offset: 0,
        }
    }
}

/// Builder-style entry point: `list().source("pi").since(ts).limit(20)`.
pub fn list() -> ListRequest {
    ListRequest::new()
}

impl ListRequest {
    #[must_use]
    pub fn source(mut self, kind: impl Into<String>) -> Self {
        self.filter.source_kind = Some(kind.into());
        self
    }
    #[must_use]
    pub fn project(mut self, id: impl Into<String>) -> Self {
        self.filter.project_id = Some(id.into());
        self
    }
    #[must_use]
    pub fn model(mut self, id: impl Into<String>) -> Self {
        self.filter.model_id = Some(id.into());
        self
    }
    #[must_use]
    pub fn since(mut self, ms: i64) -> Self {
        self.filter.since = Some(ms);
        self
    }
    #[must_use]
    pub fn until(mut self, ms: i64) -> Self {
        self.filter.until = Some(ms);
        self
    }
    #[must_use]
    pub fn title(mut self, needle: impl Into<String>) -> Self {
        self.filter.title_contains = Some(needle.into());
        self
    }
    #[must_use]
    pub fn sort(mut self, order: SortOrder) -> Self {
        self.sort = order;
        self
    }
    #[must_use]
    pub fn limit(mut self, n: u64) -> Self {
        self.limit = n;
        self
    }
    #[must_use]
    pub fn offset(mut self, n: u64) -> Self {
        self.offset = n;
        self
    }
}

/// Run a listing against the query DB.
pub fn list_sessions(conn: &Connection, req: &ListRequest) -> Result<Vec<SessionRow>> {
    let mut sql = String::from(
        "SELECT id, source_kind, project_id, title, cwd, agent,
                model_provider, model_id, started_at, ended_at, cost_usd,
                message_count, record_count
         FROM sessions WHERE 1=1",
    );
    let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
    push_filters(&req.filter, &mut sql, &mut args);
    sql.push_str(" ORDER BY ");
    sql.push_str(req.sort.as_str());
    sql.push_str(", id ASC LIMIT ? OFFSET ?");
    args.push(Box::new(req.limit as i64));
    args.push(Box::new(req.offset as i64));

    let mut stmt = conn.prepare(&sql).map_err(rusqlite_err)?;
    let rows = stmt
        .query_map(
            rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())),
            |r| {
                Ok(SessionRow {
                    session_id: r.get(0)?,
                    source_kind: r.get(1)?,
                    project_id: r.get(2)?,
                    title: r.get(3)?,
                    cwd: r.get(4)?,
                    agent: r.get(5)?,
                    model_provider: r.get(6)?,
                    model_id: r.get(7)?,
                    started_at: r.get(8)?,
                    ended_at: r.get(9)?,
                    cost_usd: r.get(10)?,
                    message_count: r.get::<_, i64>(11)? as u64,
                    record_count: r.get::<_, i64>(12)? as u64,
                })
            },
        )
        .map_err(rusqlite_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(rusqlite_err)?);
    }
    Ok(out)
}

/// Count sessions matching a filter (no pagination).
pub fn count_sessions(conn: &Connection, filter: &SessionFilter) -> Result<u64> {
    let mut sql = String::from("SELECT COUNT(*) FROM sessions WHERE 1=1");
    let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
    push_filters(filter, &mut sql, &mut args);
    let mut stmt = conn.prepare(&sql).map_err(rusqlite_err)?;
    let n: i64 = stmt
        .query_row(
            rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())),
            |r| r.get(0),
        )
        .map_err(rusqlite_err)?;
    Ok(n as u64)
}

fn push_filters(
    filter: &SessionFilter,
    sql: &mut String,
    args: &mut Vec<Box<dyn rusqlite::types::ToSql>>,
) {
    if let Some(kind) = &filter.source_kind {
        sql.push_str(" AND source_kind = ?");
        args.push(Box::new(kind.clone()));
    }
    if let Some(project) = &filter.project_id {
        sql.push_str(" AND project_id = ?");
        args.push(Box::new(project.clone()));
    }
    if let Some(model) = &filter.model_id {
        sql.push_str(" AND model_id = ?");
        args.push(Box::new(model.clone()));
    }
    if let Some(provider) = &filter.model_provider {
        sql.push_str(" AND model_provider = ?");
        args.push(Box::new(provider.clone()));
    }
    if let Some(since) = filter.since {
        sql.push_str(" AND started_at >= ?");
        args.push(Box::new(since));
    }
    if let Some(until) = filter.until {
        sql.push_str(" AND started_at <= ?");
        args.push(Box::new(until));
    }
    if let Some(needle) = &filter.title_contains {
        sql.push_str(" AND title LIKE ? ESCAPE '\\'");
        // Escape LIKE wildcards in the needle.
        let escaped = needle
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        args.push(Box::new(format!("%{escaped}%")));
    }
    match filter.has_messages {
        Some(true) => sql.push_str(" AND message_count > 0"),
        Some(false) => sql.push_str(" AND message_count = 0"),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive;
    use crate::catalog;
    use crate::config::Repo;
    use crate::model::{MessageRecord, RECORD_VERSION, SessionRecord};
    use crate::query::QueryDb;
    use crate::staging::SessionFragment;
    use serde_json::Map;

    fn init_repo(dir: &std::path::Path) -> Repo {
        std::fs::create_dir_all(dir.join("atrain")).unwrap();
        std::fs::write(dir.join("atrain").join("atrain.toml"), "manifest_version = 1\n").unwrap();
        Repo::open(dir).unwrap()
    }

    fn session(id: &str, started: i64, kind: &str, model: &str, title: &str) -> SessionRecord {
        SessionRecord {
            v: RECORD_VERSION,
            id: id.into(),
            source_id: "src".into(),
            source_kind: kind.into(),
            project_id: Some("proj-1".into()),
            external_id: None,
            parent_session_id: None,
            root_session_id: None,
            title: Some(title.into()),
            cwd: Some("/home/dev/proj".into()),
            agent: None,
            model_provider: Some("example".into()),
            model_id: Some(model.into()),
            started_at: started,
            ended_at: None,
            tokens: None,
            cost: Some("0.01".into()),
            raw_path: None,
            raw_hash: None,
            metadata: Map::new(),
            extra: Map::new(),
        }
    }

    fn message(sid: &str, seq: u64, ts: i64) -> MessageRecord {
        MessageRecord {
            v: RECORD_VERSION,
            id: format!("{sid}-m{seq}"),
            session_id: sid.into(),
            external_id: None,
            seq,
            parent_id: None,
            role: "user".into(),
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
        }
    }

    fn fragment(id: &str, started: i64, kind: &str, model: &str, title: &str) -> SessionFragment {
        SessionFragment {
            session_id: id.into(),
            records: vec![
                Record::Session(session(id, started, kind, model, title)),
                Record::Message(message(id, 0, started)),
            ],
        }
    }
    use crate::model::Record;

    fn seeded() -> (tempfile::TempDir, Repo) {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        // Shards require sessions sorted by (started_at, id).
        let mut frags = vec![
            fragment("s-old", 100, "pi", "model-a", "Refactor parser"),
            fragment("s-new", 900, "pig", "model-b", "Newest session"),
            fragment("s-mid", 500, "opencode", "model-a", "Gardening chat"),
        ];
        frags.sort_by(|a, b| {
            let ta = match &a.records[0] {
                Record::Session(s) => s.started_at,
                _ => unreachable!(),
            };
            let tb = match &b.records[0] {
                Record::Session(s) => s.started_at,
                _ => unreachable!(),
            };
            ta.cmp(&tb).then_with(|| a.session_id.cmp(&b.session_id))
        });
        let written = archive::write_shard(&repo, "00000000", &frags).unwrap();
        catalog::append_entries(
            &repo.index_path(),
            &[catalog::ShardIndexEntry::from_written(&written[0])],
        )
        .unwrap();
        QueryDb::rebuild(&repo).unwrap();
        (tmp, repo)
    }

    #[test]
    fn default_listing_is_newest_first_with_limit() {
        let (_tmp, repo) = seeded();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let rows = list_sessions(&conn, &list().limit(2)).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].session_id, "s-new");
        assert_eq!(rows[1].session_id, "s-mid");
        assert_eq!(count_sessions(&conn, &SessionFilter::default()).unwrap(), 3);
    }

    #[test]
    fn filters_compose() {
        let (_tmp, repo) = seeded();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();

        let rows = list_sessions(&conn, &list().source("pi").limit(10)).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].session_id, "s-old");

        let rows = list_sessions(&conn, &list().model("model-a").limit(10)).unwrap();
        assert_eq!(rows.len(), 2);

        let rows = list_sessions(&conn, &list().source("pig").model("model-a").limit(10)).unwrap();
        assert_eq!(rows.len(), 0, "composing incompatible filters yields none");

        let rows = list_sessions(&conn, &list().since(400).limit(10)).unwrap();
        assert_eq!(rows.len(), 2);

        let rows = list_sessions(&conn, &list().until(400).limit(10)).unwrap();
        assert_eq!(rows.len(), 1);

        let rows = list_sessions(&conn, &list().title("parser").limit(10)).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].session_id, "s-old");

        // LIKE metacharacters are escaped, not treated as wildcards.
        let rows = list_sessions(&conn, &list().title("%").limit(10)).unwrap();
        assert_eq!(rows.len(), 0);
    }

    #[test]
    fn sorting_variants() {
        let (_tmp, repo) = seeded();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let rows = list_sessions(&conn, &list().sort(SortOrder::StartedAsc).limit(10)).unwrap();
        assert_eq!(rows[0].session_id, "s-old");
        let rows = list_sessions(&conn, &list().sort(SortOrder::TitleAsc).limit(10)).unwrap();
        assert_eq!(rows[0].title.as_deref(), Some("Gardening chat"));
        assert_eq!(SortOrder::parse("newest").unwrap(), SortOrder::StartedDesc);
        assert!(SortOrder::parse("bogus").is_err());
    }

    #[test]
    fn pagination_walks_the_corpus() {
        let (_tmp, repo) = seeded();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let mut seen = Vec::new();
        let mut offset = 0;
        loop {
            let rows = list_sessions(&conn, &list().limit(1).offset(offset)).unwrap();
            if rows.is_empty() {
                break;
            }
            seen.push(rows[0].session_id.clone());
            offset += 1;
            assert!(offset < 10, " runaway pagination");
        }
        assert_eq!(seen, vec!["s-new", "s-mid", "s-old"]);
    }
    #[test]
    fn timeline_pages_messages_and_truncates_parts() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let sid = "big-s";
        let base = 1_761_984_000_000i64;
        let mut records = vec![Record::Session(session(sid, base, "pi", "model-a", "big"))];
        for m in 0..25 {
            records.push(Record::Message(MessageRecord {
                id: format!("{sid}-m{m:02}"),
                session_id: sid.into(),
                seq: m,
                timestamp: base + m as i64,
                ..message(sid, m, base)
            }));
        }
        let written = archive::write_shard(
            &repo,
            "00000000",
            &[SessionFragment {
                session_id: sid.into(),
                records,
            }],
        )
        .unwrap();
        catalog::append_entries(
            &repo.index_path(),
            &[catalog::ShardIndexEntry::from_written(&written[0])],
        )
        .unwrap();
        QueryDb::rebuild(&repo).unwrap();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();

        assert_eq!(session_message_count(&conn, sid).unwrap(), 25);
        let page1 = session_messages(&conn, sid, 0, 10).unwrap();
        assert_eq!(page1.len(), 10);
        assert_eq!(page1[0].seq, 0);
        let page3 = session_messages(&conn, sid, 20, 10).unwrap();
        assert_eq!(page3.len(), 5);
        assert_eq!(page3[0].seq, 20);

        let parts = message_parts(&conn, &page1[0].id, 100).unwrap();
        assert!(parts.is_empty(), "messages without parts have no parts");
    }

    #[test]
    fn message_parts_truncate_long_text() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let sid = "parts-s";
        let base = 1_761_984_000_000i64;
        use crate::model::{PartKind, PartRecord};
        let records = vec![
            Record::Session(session(sid, base, "pi", "model-a", "parts")),
            Record::Message(message(sid, 0, base)),
            Record::Part(PartRecord {
                v: RECORD_VERSION,
                id: format!("{sid}-m0-p0"),
                message_id: format!("{sid}-m0"),
                session_id: sid.into(),
                seq: 0,
                kind: PartKind::Text,
                text: Some("y".repeat(500)),
                media_id: None,
                tool_call_id: None,
                tool_name: None,
                arguments: None,
                is_error: None,
                duration_ms: None,
                metadata: Map::new(),
                extra: Map::new(),
            }),
        ];
        let written = archive::write_shard(
            &repo,
            "00000000",
            &[SessionFragment {
                session_id: sid.into(),
                records,
            }],
        )
        .unwrap();
        catalog::append_entries(
            &repo.index_path(),
            &[catalog::ShardIndexEntry::from_written(&written[0])],
        )
        .unwrap();
        QueryDb::rebuild(&repo).unwrap();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let parts = message_parts(&conn, &format!("{sid}-m0"), 100).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].text.as_ref().unwrap().chars().count(), 101); // 100 + ellipsis
        assert!(!parts[0].chunked);
    }

    #[test]
    fn tool_call_by_id_finds_the_call_a_result_answers() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let sid = "tc-s";
        let base = 1_761_984_000_000i64;
        use crate::model::{PartKind, PartRecord};
        let records = vec![
            Record::Session(session(sid, base, "pi", "model-a", "tc")),
            Record::Message(message(sid, 0, base)),      // assistant: the call
            Record::Message(message(sid, 1, base + 1)), // tool_result message
            Record::Part(PartRecord {
                v: RECORD_VERSION,
                id: format!("{sid}-m0-p0"),
                message_id: format!("{sid}-m0"),
                session_id: sid.into(),
                seq: 0,
                kind: PartKind::ToolCall,
                text: None,
                media_id: None,
                tool_call_id: Some("call_1".into()),
                tool_name: Some("bash".into()),
                arguments: Some(serde_json::json!({"command": "git status"})),
                is_error: None,
                duration_ms: None,
                metadata: Map::new(),
                extra: Map::new(),
            }),
            Record::Part(PartRecord {
                v: RECORD_VERSION,
                id: format!("{sid}-m1-p0"),
                message_id: format!("{sid}-m1"),
                session_id: sid.into(),
                seq: 0,
                kind: PartKind::ToolResult,
                text: Some("ok".into()),
                media_id: None,
                tool_call_id: Some("call_1".into()),
                tool_name: Some("bash".into()),
                arguments: None,
                is_error: None,
                duration_ms: None,
                metadata: Map::new(),
                extra: Map::new(),
            }),
        ];
        let written = archive::write_shard(
            &repo,
            "00000000",
            &[SessionFragment {
                session_id: sid.into(),
                records,
            }],
        )
        .unwrap();
        catalog::append_entries(
            &repo.index_path(),
            &[catalog::ShardIndexEntry::from_written(&written[0])],
        )
        .unwrap();
        QueryDb::rebuild(&repo).unwrap();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        // The result part exposes the link ...
        let result_parts = message_parts(&conn, &format!("{sid}-m1"), 100).unwrap();
        assert_eq!(result_parts[0].tool_call_id.as_deref(), Some("call_1"));
        // ... and the call can be fetched by that id (full args).
        let call = tool_call_by_id(&conn, "call_1").unwrap().unwrap();
        assert_eq!(call.message_id, format!("{sid}-m0"));
        assert_eq!(call.tool_name.as_deref(), Some("bash"));
        assert!(
            call.tool_args_json
                .as_deref()
                .unwrap()
                .contains("git status")
        );
        // Unknown ids are None, not an error.
        assert!(tool_call_by_id(&conn, "nope").unwrap().is_none());
    }
}

// ---------------------------------------------------------------------------
// Session timeline (P5-4): paged message/part views for the TUI detail.
// The UI never loads a whole session at once.
// ---------------------------------------------------------------------------

/// One message row for the timeline view.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MessageRow {
    pub id: String,
    pub session_id: String,
    pub seq: i64,
    pub role: String,
    pub timestamp: i64,
    pub model_id: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cost_usd: Option<String>,
    pub metadata_json: Option<String>,
}

/// One part row for the timeline view (text truncated server-side).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PartRow {
    pub id: String,
    pub message_id: String,
    pub seq: i64,
    pub kind: String,
    /// The tool call this part references (tool results carry it; the
    /// matching `tool_call` part holds the name and args).
    pub tool_call_id: Option<String>,
    /// `None` when the part's text was chunked out (see `chunked`).
    pub text: Option<String>,
    pub tool_name: Option<String>,
    pub tool_args_json: Option<String>,
    pub is_error: Option<bool>,
    pub chunked: bool,
}

/// Messages of one session, oldest first, paged with LIMIT/OFFSET.
pub fn session_messages(
    conn: &Connection,
    session_id: &str,
    offset: i64,
    limit: i64,
) -> Result<Vec<MessageRow>> {
    let mut stmt = conn
        .prepare(
            "SELECT id, session_id, seq, role, timestamp, model_id,
                    input_tokens, output_tokens, cost_usd, metadata_json
             FROM messages WHERE session_id = ?
             ORDER BY seq LIMIT ? OFFSET ?",
        )
        .map_err(rusqlite_err)?;
    let rows = stmt
        .query_map(rusqlite::params![session_id, limit, offset], |r| {
            Ok(MessageRow {
                id: r.get(0)?,
                session_id: r.get(1)?,
                seq: r.get(2)?,
                role: r.get(3)?,
                timestamp: r.get(4)?,
                model_id: r.get(5)?,
                input_tokens: r.get(6)?,
                output_tokens: r.get(7)?,
                cost_usd: r.get(8)?,
                metadata_json: r.get(9)?,
            })
        })
        .map_err(rusqlite_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(rusqlite_err)?);
    }
    Ok(out)
}

/// Parts of one message, in part order. Text is truncated to `max_text`
/// characters (None when the whole payload is chunked out of the part).
pub fn message_parts(conn: &Connection, message_id: &str, max_text: usize) -> Result<Vec<PartRow>> {
    let mut stmt = conn
        .prepare(&format!("{PART_COLS} WHERE message_id = ? ORDER BY seq"))
        .map_err(rusqlite_err)?;
    let rows = stmt
        .query_map(rusqlite::params![message_id], |r| part_row(r, max_text))
        .map_err(rusqlite_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(rusqlite_err)?);
    }
    Ok(out)
}

/// Column list shared by the `parts` queries (see [`part_row`]).
const PART_COLS: &str = "SELECT id, message_id, seq, kind, tool_call_id, text, tool_name,\
                         tool_args_json, is_error, metadata_json FROM parts";

/// Map one `parts` row (column order per [`PART_COLS`]); text is truncated
/// to `max_text` characters.
fn part_row(r: &rusqlite::Row<'_>, max_text: usize) -> rusqlite::Result<PartRow> {
    let text: Option<String> = r.get(5)?;
    let metadata_json: Option<String> = r.get(9)?;
    let chunked = metadata_json
        .as_deref()
        .and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok())
        .and_then(|m| m.get("chunked").and_then(|c| c.as_bool()))
        .unwrap_or(false);
    let truncated = text.map(|t| {
        if t.chars().count() > max_text {
            let cut: String = t.chars().take(max_text).collect();
            format!("{cut}…")
        } else {
            t
        }
    });
    Ok(PartRow {
        id: r.get(0)?,
        message_id: r.get(1)?,
        seq: r.get(2)?,
        kind: r.get(3)?,
        tool_call_id: r.get(4)?,
        text: truncated,
        tool_name: r.get(6)?,
        tool_args_json: r.get(7)?,
        is_error: r.get::<_, Option<i64>>(8)?.map(|b| b != 0),
        chunked,
    })
}

/// The `tool_call` part a part references by `tool_call_id` (tool results
/// carry the id of the call they answer), full text. `None` when no such
/// call is in the archive.
pub fn tool_call_by_id(conn: &Connection, tool_call_id: &str) -> Result<Option<PartRow>> {
    let mut stmt = conn
        .prepare(&format!("{PART_COLS} WHERE tool_call_id = ? LIMIT 1"))
        .map_err(rusqlite_err)?;
    let mut rows = stmt
        .query(rusqlite::params![tool_call_id])
        .map_err(rusqlite_err)?;
    match rows.next().map_err(rusqlite_err)? {
        Some(row) => Ok(Some(part_row(row, usize::MAX).map_err(rusqlite_err)?)),
        None => Ok(None),
    }
}

/// Message count of one session (for pagination bounds).
pub fn session_message_count(conn: &Connection, session_id: &str) -> Result<u64> {
    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE session_id = ?",
            rusqlite::params![session_id],
            |r| r.get(0),
        )
        .map_err(rusqlite_err)?;
    Ok(n as u64)
}

/// Seq of one message (for jumping from a search hit to its detail page).
pub fn message_seq(conn: &Connection, message_id: &str) -> Result<i64> {
    conn.query_row(
        "SELECT seq FROM messages WHERE id = ?",
        rusqlite::params![message_id],
        |r| r.get(0),
    )
    .map_err(rusqlite_err)
}
