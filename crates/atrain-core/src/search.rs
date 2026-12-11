//! Full-text search over the query DB (Phase 4, P4-1).
//!
//! Search runs entirely on the derived `parts_fts` table plus its join
//! columns; nothing is loaded from shards. Results are ranked by BM25 and
//! paginated with LIMIT/OFFSET so memory stays bounded regardless of corpus
//! size (P4-2 composes filters on top).
//!
//! The query DB must be at [`QUERY_SCHEMA_VERSION`](crate::query::QUERY_SCHEMA_VERSION);
//! v1 DBs are rejected with a rebuild request.

use rusqlite::Connection;

use crate::error::{Error, Result};
use crate::query::{QUERY_SCHEMA_VERSION, rusqlite_err};

/// One search result row.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SearchHit {
    pub part_id: String,
    pub session_id: String,
    /// Session title when the sessions table has one.
    pub session_title: Option<String>,
    pub source_kind: Option<String>,
    pub message_id: String,
    pub role: Option<String>,
    pub kind: String,
    pub tool_name: Option<String>,
    pub timestamp: Option<i64>,
    /// FTS snippet with `«hl»`-style markers replaced by plain context.
    pub snippet: String,
    /// BM25 rank (lower is better).
    pub rank: f64,
}

/// Search request: an FTS5 match expression plus optional filters.
#[derive(Debug, Clone, Default)]
pub struct SearchRequest {
    /// FTS5 MATCH expression, e.g. `"parse error"`, `token*`, `a AND b`.
    pub query: String,
    /// Restrict to one source kind (`pi`, `pig`, `opencode`).
    pub source_kind: Option<String>,
    /// Restrict to one session.
    pub session_id: Option<String>,
    /// Restrict to message roles (`user`, `assistant`, ...).
    pub role: Option<String>,
    /// Restrict to part kinds (`text`, `tool_call`, ...).
    pub kind: Option<String>,
    /// Inclusive lower bound on part timestamp (epoch ms).
    pub since: Option<i64>,
    /// Inclusive upper bound on part timestamp (epoch ms).
    pub until: Option<i64>,
    /// Max results (default 20, hard cap 1000).
    pub limit: Option<u64>,
    /// Rows to skip (pagination).
    pub offset: Option<u64>,
}

const DEFAULT_LIMIT: u64 = 20;
const MAX_LIMIT: u64 = 1000;

/// Run a search against an open query DB connection.
pub fn search(conn: &Connection, req: &SearchRequest) -> Result<Vec<SearchHit>> {
    if req.query.trim().is_empty() {
        return Err(Error::Config("empty search query".into()));
    }
    check_schema(conn)?;

    let limit = req.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT);
    let offset = req.offset.unwrap_or(0);
    // "*" is a match-all convenience (FTS5 itself has no such expression).

    let mut sql = String::from(
        "SELECT f.part_id,
                f.session_id,
                s.title,
                s.source_kind,
                p.message_id,
                m.role,
                p.kind,
                p.tool_name,
                m.timestamp,
                snippet(parts_fts, 3, '[', ']', '…', 16) AS snip,
                bm25(parts_fts) AS rank
         FROM parts_fts f
         JOIN parts p ON p.id = f.part_id
         LEFT JOIN messages m ON m.id = p.message_id
         LEFT JOIN sessions s ON s.id = f.session_id
         WHERE parts_fts MATCH ?1",
    );
    let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = vec![Box::new(req.query.clone())];
    if req.query.trim() == "*" {
        sql = sql.replace("parts_fts MATCH ?1", "1=1");
        args.clear();
    }
    if let Some(kind) = &req.source_kind {
        sql.push_str(" AND s.source_kind = ?");
        args.push(Box::new(kind.clone()));
    }
    if let Some(sid) = &req.session_id {
        sql.push_str(" AND p.session_id = ?");
        args.push(Box::new(sid.clone()));
    }
    if let Some(role) = &req.role {
        sql.push_str(" AND m.role = ?");
        args.push(Box::new(role.clone()));
    }
    if let Some(kind) = &req.kind {
        sql.push_str(" AND p.kind = ?");
        args.push(Box::new(kind.clone()));
    }
    if let Some(since) = req.since {
        sql.push_str(" AND m.timestamp >= ?");
        args.push(Box::new(since));
    }
    if let Some(until) = req.until {
        sql.push_str(" AND m.timestamp <= ?");
        args.push(Box::new(until));
    }
    sql.push_str(" ORDER BY rank LIMIT ? OFFSET ?");
    args.push(Box::new(limit as i64));
    args.push(Box::new(offset as i64));

    let mut stmt = conn.prepare(&sql).map_err(rusqlite_err)?;
    let hits = stmt
        .query_map(
            rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())),
            |r| {
                Ok(SearchHit {
                    part_id: r.get(0)?,
                    session_id: r.get(1)?,
                    session_title: r.get(2)?,
                    source_kind: r.get(3)?,
                    message_id: r.get(4)?,
                    role: r.get(5)?,
                    kind: r.get(6)?,
                    tool_name: r.get(7)?,
                    timestamp: r.get(8)?,
                    snippet: r.get(9)?,
                    rank: r.get(10)?,
                })
            },
        )
        .map_err(rusqlite_err)?;
    let mut out = Vec::new();
    for hit in hits {
        out.push(hit.map_err(rusqlite_err)?);
    }
    Ok(out)
}

fn check_schema(conn: &Connection) -> Result<()> {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(rusqlite_err)?;
    if version < QUERY_SCHEMA_VERSION {
        return Err(Error::Config(format!(
            "query db is schema v{version}; run `atrain query rebuild`"
        )));
    }
    Ok(())
}

/// Count total matching rows (for pagination UIs).
pub fn count_matches(conn: &Connection, req: &SearchRequest) -> Result<u64> {
    if req.query.trim().is_empty() {
        return Ok(0);
    }
    check_schema(conn)?;
    let mut sql = String::from(
        "SELECT COUNT(*) FROM parts_fts f JOIN parts p ON p.id = f.part_id
         LEFT JOIN messages m ON m.id = p.message_id
         LEFT JOIN sessions s ON s.id = f.session_id
         WHERE parts_fts MATCH ?1",
    );
    let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = vec![Box::new(req.query.clone())];
    if req.query.trim() == "*" {
        sql = sql.replace("parts_fts MATCH ?1", "1=1");
        args.clear();
    }
    if let Some(kind) = &req.source_kind {
        sql.push_str(" AND s.source_kind = ?");
        args.push(Box::new(kind.clone()));
    }
    if let Some(sid) = &req.session_id {
        sql.push_str(" AND p.session_id = ?");
        args.push(Box::new(sid.clone()));
    }
    if let Some(role) = &req.role {
        sql.push_str(" AND m.role = ?");
        args.push(Box::new(role.clone()));
    }
    if let Some(kind) = &req.kind {
        sql.push_str(" AND p.kind = ?");
        args.push(Box::new(kind.clone()));
    }
    let mut stmt = conn.prepare(&sql).map_err(rusqlite_err)?;
    let n: i64 = stmt
        .query_row(
            rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())),
            |r| r.get(0),
        )
        .map_err(rusqlite_err)?;
    Ok(n as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive;
    use crate::catalog;
    use crate::config::Repo;
    use crate::model::{PartKind, PartRecord, RECORD_VERSION, SessionRecord};
    use crate::query::QueryDb;
    use crate::staging::SessionFragment;
    use serde_json::Map;

    fn init_repo(dir: &Path) -> Repo {
        std::fs::create_dir_all(dir.join("atrain")).unwrap();
        std::fs::write(dir.join("atrain").join("atrain.toml"), "manifest_version = 1\n").unwrap();
        Repo::open(dir).unwrap()
    }
    use std::path::Path;

    fn session(id: &str, started: i64, kind: &str) -> SessionRecord {
        SessionRecord {
            v: RECORD_VERSION,
            id: id.into(),
            source_id: "src".into(),
            source_kind: kind.into(),
            project_id: None,
            external_id: None,
            parent_session_id: None,
            root_session_id: None,
            title: Some(format!("session {id}")),
            cwd: None,
            agent: None,
            model_provider: None,
            model_id: None,
            started_at: started,
            ended_at: None,
            tokens: None,
            cost: None,
            raw_path: None,
            raw_hash: None,
            metadata: Map::new(),
            extra: Map::new(),
        }
    }

    fn part(
        sid: &str,
        seq: u64,
        kind: PartKind,
        text: Option<&str>,
        tool: Option<&str>,
    ) -> PartRecord {
        PartRecord {
            v: RECORD_VERSION,
            id: format!("{sid}-p{seq}"),
            message_id: format!("{sid}-m0"),
            session_id: sid.into(),
            seq,
            kind,
            text: text.map(str::to_string),
            media_id: None,
            tool_call_id: tool.map(|t| format!("call-{t}")),
            tool_name: tool.map(str::to_string),
            arguments: None,
            is_error: None,
            duration_ms: None,
            metadata: Map::new(),
            extra: Map::new(),
        }
    }

    fn fragment(
        id: &str,
        started: i64,
        kind: &str,
        text: &str,
        tool: Option<&str>,
    ) -> SessionFragment {
        SessionFragment {
            session_id: id.into(),
            records: vec![
                Record::Session(session(id, started, kind)),
                Record::Message(crate::model::MessageRecord {
                    v: RECORD_VERSION,
                    id: format!("{id}-m0"),
                    session_id: id.into(),
                    external_id: None,
                    seq: 0,
                    parent_id: None,
                    role: "assistant".into(),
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
                Record::Part(part(id, 0, PartKind::Text, Some(text), None)),
                Record::Part(part(id, 1, PartKind::ToolCall, None, tool)),
            ],
        }
    }
    use crate::model::Record;

    fn seeded_repo(tmp: &tempfile::TempDir) -> (Repo, std::path::PathBuf) {
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let frags = vec![
            fragment(
                "s1",
                100,
                "pi",
                "the parser hit a parse error on line 9",
                Some("bash"),
            ),
            fragment(
                "s2",
                200,
                "opencode",
                "unrelated content about gardening",
                None,
            ),
        ];
        let written = archive::write_shard(&repo, "00000000", &frags).unwrap();
        catalog::append_entries(
            &repo.index_path(),
            &[catalog::ShardIndexEntry::from_written(&written[0])],
        )
        .unwrap();
        let path = repo.root.join(&written[0].path);
        let mut db = QueryDb::open(&repo.query_db_path()).unwrap();
        db.apply_shard(&repo, &path, None).unwrap();
        drop(db);
        (repo, path)
    }

    #[test]
    fn finds_part_text_and_ranks() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = seeded_repo(&tmp);
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let hits = search(
            &conn,
            &SearchRequest {
                query: "\"parse error\"".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].session_id, "s1");
        assert_eq!(hits[0].session_title.as_deref(), Some("session s1"));
        assert!(hits[0].snippet.contains("parse error"));
    }

    #[test]
    fn finds_by_tool_name() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = seeded_repo(&tmp);
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let hits = search(
            &conn,
            &SearchRequest {
                query: "bash".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].tool_name.as_deref(), Some("bash"));
        assert_eq!(hits[0].kind, "tool_call");
    }

    #[test]
    fn filters_and_pagination() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = seeded_repo(&tmp);
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();

        // Source filter.
        let hits = search(
            &conn,
            &SearchRequest {
                query: "*".into(),
                source_kind: Some("opencode".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].session_id, "s2");

        // Kind filter excludes the tool call.
        let hits = search(
            &conn,
            &SearchRequest {
                query: "*".into(),
                kind: Some("tool_call".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);

        // Role filter.
        let hits = search(
            &conn,
            &SearchRequest {
                query: "*".into(),
                role: Some("assistant".into()),
                ..Default::default()
            },
        )
        .unwrap();
        // 3 indexed parts total: 2 in s1 (text + tool call), 1 in s2.
        assert_eq!(hits.len(), 3);

        // Pagination.
        let page1 = search(
            &conn,
            &SearchRequest {
                query: "*".into(),
                limit: Some(1),
                offset: Some(0),
                ..Default::default()
            },
        )
        .unwrap();
        let page2 = search(
            &conn,
            &SearchRequest {
                query: "*".into(),
                limit: Some(1),
                offset: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(page1.len(), 1);
        assert_eq!(page2.len(), 1);
        assert_ne!(page1[0].part_id, page2[0].part_id);
        assert_eq!(
            count_matches(
                &conn,
                &SearchRequest {
                    query: "*".into(),
                    ..Default::default()
                }
            )
            .unwrap(),
            3
        );
    }

    #[test]
    fn empty_query_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = seeded_repo(&tmp);
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        assert!(
            search(
                &conn,
                &SearchRequest {
                    query: "   ".into(),
                    ..Default::default()
                },
            )
            .is_err()
        );
    }

    #[test]
    fn rebuild_matches_incremental_results() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = seeded_repo(&tmp);

        let before = {
            let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
            search(
                &conn,
                &SearchRequest {
                    query: "*".into(),
                    limit: Some(100),
                    ..Default::default()
                },
            )
            .unwrap()
        };

        let stats = QueryDb::rebuild(&repo).unwrap();
        assert_eq!(stats.shards_applied, 1);

        let after = {
            let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
            search(
                &conn,
                &SearchRequest {
                    query: "*".into(),
                    limit: Some(100),
                    ..Default::default()
                },
            )
            .unwrap()
        };
        assert_eq!(before, after);
    }
}
