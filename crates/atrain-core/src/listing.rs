//! Filterable, sortable, paginated session listings over the query DB
//! (Phase 4, P4-2).
//!
//! Everything is composed in SQL (`WHERE`/`ORDER BY`/`LIMIT`/`OFFSET`), so
//! listings never load the full corpus into memory. Pagination uses
//! LIMIT/OFFSET over indexed columns; result rows are streamed one at a
//! time from SQLite.

use rusqlite::Connection;

use crate::error::{Error, Result};
use crate::model::{PartKind, Record, normalize_model_fields};
use crate::query::rusqlite_err;
use crate::staging::{SessionFragment, StagingStore};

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
    /// True when the session is only staged (`.atrain/staging/`), not yet
    /// sealed; query-DB rows are always `false`.
    pub staged: bool,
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
    /// Exact committer: author hash from the shard path (a registered
    /// `[[authors]]` entry). Staged sessions carry no attribution and are
    /// excluded by callers when this is set.
    pub author: Option<String>,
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
                    staged: false,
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

/// Session rows for everything currently staged (scanned but not yet
/// sealed), each marked `staged = true`. Ordered like
/// [`StagingStore::list_fragments`]: started_at, then session id.
pub fn staged_session_rows(store: &StagingStore) -> Result<Vec<SessionRow>> {
    let mut out = Vec::new();
    for frag in store.list_fragments()? {
        let Some(Record::Session(s)) = frag.records.first() else {
            continue;
        };
        let message_count = frag
            .records
            .iter()
            .filter(|r| matches!(r, Record::Message(_)))
            .count() as u64;
        let (model_provider, model_id) =
            normalize_model_fields(s.model_provider.as_deref(), s.model_id.as_deref());
        out.push(SessionRow {
            session_id: s.id.clone(),
            source_kind: s.source_kind.clone(),
            project_id: s.project_id.clone(),
            title: s.title.clone(),
            cwd: s.cwd.clone(),
            agent: s.agent.clone(),
            model_provider,
            model_id,
            started_at: s.started_at,
            ended_at: s.ended_at,
            cost_usd: s.cost.clone(),
            message_count,
            record_count: frag.record_count() as u64,
            staged: true,
        });
    }
    Ok(out)
}

/// Whether an in-memory row passes a [`SessionFilter`]: the in-memory mirror
/// of the SQL WHERE clause (see `push_filters`), for staged rows that never
/// touch the query DB.
pub fn row_matches_filter(row: &SessionRow, filter: &SessionFilter) -> bool {
    // Each predicate rejects the row when the filter is set and the row
    // does not match (flat form: no nested `if`, which clippy collapses).
    if filter
        .source_kind
        .as_deref()
        .is_some_and(|kind| kind != row.source_kind)
    {
        return false;
    }
    if filter
        .project_id
        .as_deref()
        .is_some_and(|p| row.project_id.as_deref() != Some(p))
    {
        return false;
    }
    if filter
        .model_id
        .as_deref()
        .is_some_and(|m| row.model_id.as_deref() != Some(m))
    {
        return false;
    }
    if filter
        .model_provider
        .as_deref()
        .is_some_and(|p| row.model_provider.as_deref() != Some(p))
    {
        return false;
    }
    if filter.since.is_some_and(|since| row.started_at < since) {
        return false;
    }
    if filter.until.is_some_and(|until| row.started_at > until) {
        return false;
    }
    if filter.title_contains.as_deref().is_some_and(|needle| {
        !row.title
            .as_deref()
            .unwrap_or("")
            .to_lowercase()
            .contains(needle.to_lowercase().as_str())
    }) {
        return false;
    }
    match filter.has_messages {
        Some(true) => row.message_count > 0,
        Some(false) => row.message_count == 0,
        None => true,
    }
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
    if let Some(author) = &filter.author {
        // Author hash is the path component after `shards/`.
        sql.push_str(
            " AND id IN (SELECT s2.id FROM sessions s2 \
             JOIN shards sh ON sh.shard_id = s2.shard_id \
             WHERE substr(sh.path, 15, instr(substr(sh.path, 15), '/') - 1) = ?)",
        );
        args.push(Box::new(author.clone()));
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

/// Author hash from a shard path: `atrain/shards/<hash>/YYYY/MM/<id>.jsonl.zst`.
/// Lenient: takes the component after the `shards` directory, so legacy or
/// relocated layouts still attribute when the component is present.
pub fn author_hash_from_shard_path(path: &str) -> Option<String> {
    let comps: Vec<&str> = path.split('/').collect();
    let pos = comps.iter().position(|c| *c == "shards")?;
    comps.get(pos + 1).map(|c| (*c).to_string())
}

/// Author hash owning a session (via its shard path); `None` when unknown.
pub fn session_author_hash(conn: &Connection, session_id: &str) -> Result<Option<String>> {
    let mut stmt = conn.prepare(
        "SELECT sh.path FROM sessions s JOIN shards sh ON sh.shard_id = s.shard_id WHERE s.id = ?1",
    )
    .map_err(rusqlite_err)?;
    let path: String = match stmt.query_row(rusqlite::params![session_id], |r| r.get(0)) {
        Ok(p) => p,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
        Err(e) => return Err(rusqlite_err(e)),
    };
    Ok(author_hash_from_shard_path(&path))
}

/// One committer row: sealed session and message counts for one author hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitterRow {
    pub hash: String,
    pub sessions: u64,
    pub messages: u64,
}

/// Committers derived from shard paths, sorted by hash. Registered or not —
/// callers join with the manifest `[[authors]]` for display names; the committer
/// dimension shows registered authors only.
pub fn committer_rollup(conn: &Connection) -> Result<Vec<CommitterRow>> {
    let mut sessions: std::collections::BTreeMap<String, u64> = Default::default();
    {
        let mut stmt = conn
            .prepare("SELECT sh.path FROM sessions s JOIN shards sh ON sh.shard_id = s.shard_id")
            .map_err(rusqlite_err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(rusqlite_err)?;
        for path in rows {
            if let Some(h) = author_hash_from_shard_path(&path.map_err(rusqlite_err)?) {
                *sessions.entry(h).or_default() += 1;
            }
        }
    }
    let mut messages: std::collections::BTreeMap<String, u64> = Default::default();
    {
        let mut stmt = conn
            .prepare(
                "SELECT sh.path FROM messages m \
                 JOIN sessions s ON s.id = m.session_id \
                 JOIN shards sh ON sh.shard_id = s.shard_id",
            )
            .map_err(rusqlite_err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(rusqlite_err)?;
        for path in rows {
            if let Some(h) = author_hash_from_shard_path(&path.map_err(rusqlite_err)?) {
                *messages.entry(h).or_default() += 1;
            }
        }
    }
    let mut hashes: Vec<&String> = sessions.keys().chain(messages.keys()).collect();
    hashes.sort();
    hashes.dedup();
    Ok(hashes
        .into_iter()
        .map(|h| CommitterRow {
            hash: h.clone(),
            sessions: sessions.get(h).copied().unwrap_or(0),
            messages: messages.get(h).copied().unwrap_or(0),
        })
        .collect())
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
        std::fs::write(
            dir.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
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

        let parts = message_parts(&conn, sid, &page1[0].id, 100).unwrap();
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
        let parts = message_parts(&conn, sid, &format!("{sid}-m0"), 100).unwrap();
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
            Record::Message(message(sid, 0, base)), // assistant: the call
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
        let result_parts = message_parts(&conn, sid, &format!("{sid}-m1"), 100).unwrap();
        assert_eq!(result_parts[0].tool_call_id.as_deref(), Some("call_1"));
        // ... and the call can be fetched by that id (full args).
        let call = tool_call_by_id(&conn, sid, "call_1").unwrap().unwrap();
        assert_eq!(call.message_id, format!("{sid}-m0"));
        assert_eq!(call.tool_name.as_deref(), Some("bash"));
        assert!(
            call.tool_args_json
                .as_deref()
                .unwrap()
                .contains("git status")
        );
        // Unknown ids are None, not an error.
        assert!(tool_call_by_id(&conn, sid, "nope").unwrap().is_none());
    }

    #[test]
    fn staged_session_rows_carry_fields_and_the_staged_flag() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let store = StagingStore::new(&repo).unwrap();
        // Written out of order on purpose: list order is
        // (started_at, session_id), not write order.
        store
            .write_fragment(&fragment("g-new", 900, "pig", "model-b", "Staged newest"))
            .unwrap();
        store
            .write_fragment(&fragment("g-old", 100, "pi", "model-a", "Staged oldest"))
            .unwrap();
        let rows = staged_session_rows(&store).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].session_id, "g-old");
        assert!(rows[0].staged);
        assert_eq!(rows[0].source_kind, "pi");
        assert_eq!(rows[0].model_id.as_deref(), Some("model-a"));
        assert_eq!(rows[0].title.as_deref(), Some("Staged oldest"));
        assert_eq!(rows[0].started_at, 100);
        assert_eq!(rows[0].message_count, 1);
        assert_eq!(rows[1].session_id, "g-new");
        assert!(rows[1].staged);
    }

    #[test]
    fn row_matches_filter_mirrors_the_sql_predicates() {
        let row = SessionRow {
            session_id: "x".into(),
            source_kind: "pig".into(),
            project_id: Some("proj-1".into()),
            title: Some("Refactor the Parser".into()),
            cwd: None,
            agent: None,
            model_provider: Some("example".into()),
            model_id: Some("model-a".into()),
            started_at: 500,
            ended_at: None,
            cost_usd: None,
            message_count: 3,
            record_count: 10,
            staged: true,
        };
        let f = |filter: SessionFilter| row_matches_filter(&row, &filter);
        assert!(f(SessionFilter::default()));
        assert!(f(SessionFilter {
            source_kind: Some("pig".into()),
            ..Default::default()
        }));
        assert!(!f(SessionFilter {
            source_kind: Some("pi".into()),
            ..Default::default()
        }));
        assert!(f(SessionFilter {
            project_id: Some("proj-1".into()),
            ..Default::default()
        }));
        assert!(!f(SessionFilter {
            project_id: Some("proj-2".into()),
            ..Default::default()
        }));
        assert!(f(SessionFilter {
            model_id: Some("model-a".into()),
            ..Default::default()
        }));
        assert!(f(SessionFilter {
            model_provider: Some("example".into()),
            ..Default::default()
        }));
        assert!(f(SessionFilter {
            since: Some(500),
            until: Some(500),
            ..Default::default()
        }));
        assert!(!f(SessionFilter {
            since: Some(501),
            ..Default::default()
        }));
        assert!(!f(SessionFilter {
            until: Some(499),
            ..Default::default()
        }));
        // Title matching is case-insensitive, like SQL LIKE.
        assert!(f(SessionFilter {
            title_contains: Some("PARSER".into()),
            ..Default::default()
        }));
        assert!(!f(SessionFilter {
            title_contains: Some("parserr".into()),
            ..Default::default()
        }));
        assert!(f(SessionFilter {
            has_messages: Some(true),
            ..Default::default()
        }));
        assert!(!f(SessionFilter {
            has_messages: Some(false),
            ..Default::default()
        }));
    }

    #[test]
    fn committer_helpers_attribute_sessions_to_author_hashes() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let w1 = archive::write_shard(
            &repo,
            "aaaaaaaa",
            &[fragment("s-a", 100, "pi", "model-a", "A")],
        )
        .unwrap();
        let w2 = archive::write_shard(
            &repo,
            "bbbbbbbb",
            &[
                fragment("s-b", 200, "pig", "model-b", "B"),
                fragment("s-c", 300, "pi", "model-a", "C"),
            ],
        )
        .unwrap();
        catalog::append_entries(
            &repo.index_path(),
            &[
                catalog::ShardIndexEntry::from_written(&w1[0]),
                catalog::ShardIndexEntry::from_written(&w2[0]),
            ],
        )
        .unwrap();
        QueryDb::rebuild(&repo).unwrap();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        assert_eq!(
            session_author_hash(&conn, "s-a").unwrap().as_deref(),
            Some("aaaaaaaa")
        );
        assert_eq!(
            session_author_hash(&conn, "s-b").unwrap().as_deref(),
            Some("bbbbbbbb")
        );
        assert_eq!(session_author_hash(&conn, "s-missing").unwrap(), None);
        let roll = committer_rollup(&conn).unwrap();
        assert_eq!(
            roll,
            vec![
                CommitterRow {
                    hash: "aaaaaaaa".into(),
                    sessions: 1,
                    messages: 1
                },
                CommitterRow {
                    hash: "bbbbbbbb".into(),
                    sessions: 2,
                    messages: 2
                },
            ]
        );
        assert_eq!(
            author_hash_from_shard_path("atrain/shards/cccc/2026/01/x.jsonl.zst").as_deref(),
            Some("cccc")
        );
        assert_eq!(author_hash_from_shard_path("elsewhere/x"), None);
    }

    #[test]
    fn fragment_rows_mirror_the_db_row_shapes() {
        let sid = "g1";
        let mut metadata = Map::new();
        metadata.insert("chunked".into(), serde_json::Value::Bool(true));
        let frag = SessionFragment {
            session_id: sid.into(),
            records: vec![
                Record::Session(session(sid, 100, "pi", "model-a", "Staged")),
                Record::Message(message(sid, 0, 100)),
                Record::Message(message(sid, 1, 110)),
                Record::Part(crate::model::PartRecord {
                    v: RECORD_VERSION,
                    id: format!("{sid}-m0-p0"),
                    message_id: format!("{sid}-m0"),
                    session_id: sid.into(),
                    seq: 0,
                    kind: PartKind::ToolCall,
                    text: Some("ls -la".into()),
                    media_id: None,
                    tool_call_id: Some("call_1".into()),
                    tool_name: Some("bash".into()),
                    arguments: None,
                    is_error: None,
                    duration_ms: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Part(crate::model::PartRecord {
                    v: RECORD_VERSION,
                    id: format!("{sid}-m0-p1"),
                    message_id: format!("{sid}-m0"),
                    session_id: sid.into(),
                    seq: 1,
                    kind: PartKind::ToolResult,
                    text: None,
                    media_id: None,
                    tool_call_id: Some("call_1".into()),
                    tool_name: Some("bash".into()),
                    arguments: None,
                    is_error: Some(false),
                    duration_ms: None,
                    metadata,
                    extra: Map::new(),
                }),
            ],
        };
        // Messages: oldest first, by seq.
        let msgs = fragment_message_rows(&frag);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].id, format!("{sid}-m0"));
        assert_eq!(msgs[0].seq, 0);
        assert_eq!(msgs[1].seq, 1);
        assert!(msgs.iter().all(|m| m.session_id == sid));
        // Parts of the first message, in order; the chunked result part
        // keeps its flag and None text.
        let parts = fragment_part_rows(&frag, &msgs[0].id, usize::MAX);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].kind, "tool_call");
        assert_eq!(parts[0].text.as_deref(), Some("ls -la"));
        assert!(!parts[0].chunked);
        assert_eq!(parts[1].kind, "tool_result");
        assert!(parts[1].chunked);
        assert!(parts[1].text.is_none());
        // Text truncation mirrors message_parts.
        let cut = fragment_part_rows(&frag, &msgs[0].id, 2);
        assert_eq!(cut[0].text.as_deref(), Some("ls…"));
        // tool_call resolution prefers the real call part.
        let call = fragment_tool_call(&frag, "call_1").unwrap();
        assert_eq!(call.kind, "tool_call");
        assert_eq!(call.tool_name.as_deref(), Some("bash"));
        assert!(fragment_tool_call(&frag, "nope").is_none());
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
    pub session_id: String,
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

/// Message rows for explicit ids, in the order given (missing ids skipped).
/// Used by the TUI links tab: commit -> mentioning messages.
pub fn message_rows_by_ids(conn: &Connection, ids: &[(String, String)]) -> Result<Vec<MessageRow>> {
    let mut out = Vec::new();
    for (session_id, id) in ids {
        let row = conn
            .prepare(
                "SELECT id, session_id, seq, role, timestamp, model_id,
                        input_tokens, output_tokens, cost_usd, metadata_json
                 FROM messages WHERE session_id = ?1 AND id = ?2",
            )
            .map_err(rusqlite_err)?
            .query_row(rusqlite::params![session_id, id], |r| {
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
            .ok();
        if let Some(row) = row {
            out.push(row);
        }
    }
    Ok(out)
}

/// Parts of one message, in part order. Text is truncated to `max_text`
/// characters (None when the whole payload is chunked out of the part).
pub fn message_parts(
    conn: &Connection,
    session_id: &str,
    message_id: &str,
    max_text: usize,
) -> Result<Vec<PartRow>> {
    let mut stmt = conn
        .prepare(&format!(
            "{PART_COLS} WHERE session_id = ? AND message_id = ? ORDER BY seq"
        ))
        .map_err(rusqlite_err)?;
    let rows = stmt
        .query_map(rusqlite::params![session_id, message_id], |r| {
            part_row(r, max_text)
        })
        .map_err(rusqlite_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(rusqlite_err)?);
    }
    Ok(out)
}

/// Column list shared by the `parts` queries (see [`part_row`]).
const PART_COLS: &str = "SELECT id, message_id, seq, kind, tool_call_id, text, tool_name,\
                         tool_args_json, is_error, metadata_json, session_id FROM parts";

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
        session_id: r.get(10)?,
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
pub fn tool_call_by_id(
    conn: &Connection,
    session_id: &str,
    tool_call_id: &str,
) -> Result<Option<PartRow>> {
    let mut stmt = conn
        .prepare(&format!(
            "{PART_COLS} WHERE session_id = ? AND tool_call_id = ? LIMIT 1"
        ))
        .map_err(rusqlite_err)?;
    let mut rows = stmt
        .query(rusqlite::params![session_id, tool_call_id])
        .map_err(rusqlite_err)?;
    match rows.next().map_err(rusqlite_err)? {
        Some(row) => Ok(Some(part_row(row, usize::MAX).map_err(rusqlite_err)?)),
        None => Ok(None),
    }
}

/// All messages of a staged fragment as rows, oldest first (by `seq`) —
/// the in-memory counterpart of [`session_messages`] for sessions that are
/// staged but not yet sealed.
pub fn fragment_message_rows(fragment: &SessionFragment) -> Vec<MessageRow> {
    let mut rows: Vec<MessageRow> = fragment
        .records
        .iter()
        .filter_map(|r| match r {
            Record::Message(m) => {
                let (_, model_id) =
                    normalize_model_fields(m.model_provider.as_deref(), m.model_id.as_deref());
                Some(MessageRow {
                    id: m.id.clone(),
                    session_id: m.session_id.clone(),
                    seq: m.seq as i64,
                    role: m.role.clone(),
                    timestamp: m.timestamp,
                    model_id,
                    input_tokens: m.tokens.as_ref().and_then(|t| t.input).map(|v| v as i64),
                    output_tokens: m.tokens.as_ref().and_then(|t| t.output).map(|v| v as i64),
                    cost_usd: m.cost.clone(),
                    metadata_json: if m.metadata.is_empty() {
                        None
                    } else {
                        serde_json::to_string(&m.metadata).ok()
                    },
                })
            }
            _ => None,
        })
        .collect();
    rows.sort_by_key(|r| r.seq);
    rows
}

/// Parts of one message of a staged fragment, in part order; text is
/// truncated to `max_text` characters exactly like [`message_parts`].
pub fn fragment_part_rows(
    fragment: &SessionFragment,
    message_id: &str,
    max_text: usize,
) -> Vec<PartRow> {
    let mut rows: Vec<PartRow> = fragment
        .records
        .iter()
        .filter_map(|r| match r {
            Record::Part(p)
                if p.session_id == fragment.session_id && p.message_id == message_id =>
            {
                let chunked = p
                    .metadata
                    .get("chunked")
                    .and_then(|c| c.as_bool())
                    .unwrap_or(false);
                let text = p.text.as_ref().map(|t| {
                    if t.chars().count() > max_text {
                        let cut: String = t.chars().take(max_text).collect();
                        format!("{cut}…")
                    } else {
                        t.clone()
                    }
                });
                Some(PartRow {
                    id: p.id.clone(),
                    message_id: p.message_id.clone(),
                    session_id: p.session_id.clone(),
                    seq: p.seq as i64,
                    kind: p.kind.as_str().to_string(),
                    tool_call_id: p.tool_call_id.clone(),
                    text,
                    tool_name: p.tool_name.clone(),
                    tool_args_json: p.arguments.as_ref().map(|a| a.to_string()),
                    is_error: p.is_error,
                    chunked,
                })
            }
            _ => None,
        })
        .collect();
    rows.sort_by_key(|r| r.seq);
    rows
}

/// The `tool_call` part a staged fragment references by `tool_call_id`
/// (tool results carry it), full text. Prefers a real `tool_call` part;
/// `None` when the fragment holds no such call.
pub fn fragment_tool_call(fragment: &SessionFragment, tool_call_id: &str) -> Option<PartRow> {
    let matches: Vec<&crate::model::PartRecord> = fragment
        .records
        .iter()
        .filter_map(|r| match r {
            Record::Part(p) if p.tool_call_id.as_deref() == Some(tool_call_id) => Some(p),
            _ => None,
        })
        .collect();
    let p = matches
        .iter()
        .find(|p| p.kind == PartKind::ToolCall)
        .or(matches.first())
        .copied()?;
    Some(PartRow {
        id: p.id.clone(),
        message_id: p.message_id.clone(),
        session_id: p.session_id.clone(),
        seq: p.seq as i64,
        kind: p.kind.as_str().to_string(),
        tool_call_id: p.tool_call_id.clone(),
        text: p.text.clone(),
        tool_name: p.tool_name.clone(),
        tool_args_json: p.arguments.as_ref().map(|a| a.to_string()),
        is_error: p.is_error,
        chunked: false,
    })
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
pub fn message_seq(conn: &Connection, session_id: &str, message_id: &str) -> Result<i64> {
    conn.query_row(
        "SELECT seq FROM messages WHERE session_id = ? AND id = ?",
        rusqlite::params![session_id, message_id],
        |r| r.get(0),
    )
    .map_err(rusqlite_err)
}

/// Message ids whose parts contain `needle` (case-insensitive substring),
/// in message order — the drawer's in-session search.
pub fn search_message_ids(
    conn: &rusqlite::Connection,
    session_id: &str,
    needle: &str,
) -> Result<Vec<String>> {
    let escaped = needle
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let mut stmt = conn
        .prepare(
            "SELECT p.message_id, m.seq FROM parts p JOIN messages m
             ON m.session_id = p.session_id AND m.id = p.message_id
             WHERE p.session_id = ?1 AND p.text LIKE '%' || ?2 || '%' ESCAPE '\\'
             ORDER BY m.seq",
        )
        .map_err(rusqlite_err)?;
    let rows = stmt
        .query_map(rusqlite::params![session_id, escaped], |r| {
            r.get::<_, String>(0)
        })
        .map_err(rusqlite_err)?;
    let mut out: Vec<String> = Vec::new();
    for id in rows.filter_map(|r| r.ok()) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}
