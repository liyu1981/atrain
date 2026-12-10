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
        std::fs::write(dir.join("atrain.toml"), "manifest_version = 1\n").unwrap();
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
        let written = archive::write_shard(&repo, &frags).unwrap();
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
}
