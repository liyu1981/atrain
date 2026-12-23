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
use crate::model::{MessageRecord, Record};
use crate::query::{QUERY_SCHEMA_VERSION, rusqlite_err};
use crate::staging::StagingStore;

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
    /// True for hits scanned from staged fragments (not yet sealed);
    /// query-DB hits are always `false`.
    pub staged: bool,
}

/// Distinct values behind the search filters, for picker rows.
#[derive(Debug, Clone, Default)]
pub struct SearchFilterOptions {
    pub source_kind: Vec<String>,
    pub project: Vec<String>,
    pub agent: Vec<String>,
    pub provider: Vec<String>,
    pub role: Vec<String>,
    pub kind: Vec<String>,
}

/// Distinct filter values present in the query DB (sorted, NULLs dropped).
pub fn filter_options(conn: &Connection) -> Result<SearchFilterOptions> {
    check_schema(conn)?;
    let distinct = |sql: &str| -> Result<Vec<String>> {
        let mut stmt = conn.prepare(sql).map_err(rusqlite_err)?;
        let rows = stmt
            .query_map([], |r| r.get::<_, Option<String>>(0))
            .map_err(rusqlite_err)?;
        let mut out: Vec<String> = rows.filter_map(|r| r.ok().flatten()).collect();
        out.sort();
        out.dedup();
        Ok(out)
    };
    Ok(SearchFilterOptions {
        source_kind: distinct("SELECT DISTINCT source_kind FROM sessions")?,
        project: distinct("SELECT DISTINCT project_id FROM sessions")?,
        agent: distinct("SELECT DISTINCT agent FROM sessions")?,
        provider: distinct("SELECT DISTINCT model_provider FROM sessions")?,
        role: distinct("SELECT DISTINCT role FROM messages")?,
        kind: distinct("SELECT DISTINCT kind FROM parts")?,
    })
}

/// Search request: an FTS5 match expression plus optional filters.
#[derive(Debug, Clone, Default)]
pub struct SearchRequest {
    /// FTS5 MATCH expression, e.g. `"parse error"`, `token*`, `a AND b`.
    pub query: String,
    /// Restrict to one source kind (`pi`, `pig`, `opencode`).
    pub source_kind: Option<String>,
    /// Restrict to one project id.
    pub project: Option<String>,
    /// Restrict to one agent/harness name.
    pub agent: Option<String>,
    /// Restrict to one model provider.
    pub provider: Option<String>,
    /// Restrict to one committer: the author hash from the shard path
    /// (registered `[[authors]]` entry). Staged fragments have no attribution
    /// yet and are excluded when this is set.
    pub author: Option<String>,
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
         JOIN parts p ON p.id = f.part_id AND p.session_id = f.session_id
         LEFT JOIN messages m ON m.id = p.message_id AND m.session_id = p.session_id
         LEFT JOIN sessions s ON s.id = f.session_id
         WHERE parts_fts MATCH ?1",
    );
    let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = vec![Box::new(req.query.clone())];
    if req.query.trim() == "*" {
        sql = sql.replace("parts_fts MATCH ?1", "1=1");
        // SQLite 3.55 (bundled in rusqlite 0.44) returns SQLITE_NOMEM from
        // snippet() when the FTS5 table is scanned without a MATCH clause.
        // For match-all queries there is nothing to highlight, so fall back
        // to a plain truncated prefix of the indexed text.
        sql = sql.replace(
            "snippet(parts_fts, 3, '[', ']', '…', 16) AS snip",
            "substr(f.text, 1, 160) AS snip",
        );
        args.clear();
    }
    if let Some(kind) = &req.source_kind {
        sql.push_str(" AND s.source_kind = ?");
        args.push(Box::new(kind.clone()));
    }
    if let Some(project) = &req.project {
        sql.push_str(" AND s.project_id = ?");
        args.push(Box::new(project.clone()));
    }
    if let Some(agent) = &req.agent {
        sql.push_str(" AND s.agent = ?");
        args.push(Box::new(agent.clone()));
    }
    if let Some(provider) = &req.provider {
        sql.push_str(" AND s.model_provider = ?");
        args.push(Box::new(provider.clone()));
    }
    if let Some(author) = &req.author {
        // Author hash is the path component after `shards/`.
        sql.push_str(
            " AND s.id IN (SELECT s2.id FROM sessions s2 \
             JOIN shards sh ON sh.shard_id = s2.shard_id \
             WHERE substr(sh.path, 15, instr(substr(sh.path, 15), '/') - 1) = ?)",
        );
        args.push(Box::new(author.clone()));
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
                    staged: false,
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
        "SELECT COUNT(*) FROM parts_fts f JOIN parts p ON p.id = f.part_id AND p.session_id = f.session_id
         LEFT JOIN messages m ON m.id = p.message_id AND m.session_id = p.session_id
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
    if let Some(project) = &req.project {
        sql.push_str(" AND s.project_id = ?");
        args.push(Box::new(project.clone()));
    }
    if let Some(agent) = &req.agent {
        sql.push_str(" AND s.agent = ?");
        args.push(Box::new(agent.clone()));
    }
    if let Some(provider) = &req.provider {
        sql.push_str(" AND s.model_provider = ?");
        args.push(Box::new(provider.clone()));
    }
    if let Some(author) = &req.author {
        // Author hash is the path component after `shards/`.
        sql.push_str(
            " AND s.id IN (SELECT s2.id FROM sessions s2 \
             JOIN shards sh ON sh.shard_id = s2.shard_id \
             WHERE substr(sh.path, 15, instr(substr(sh.path, 15), '/') - 1) = ?)",
        );
        args.push(Box::new(author.clone()));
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

/// Search staged (not yet sealed) sessions by scanning their fragments.
///
/// FTS syntax is unavailable here, so a query matches when every
/// whitespace-separated token (quotes stripped, a trailing `*` ignored) is a
/// case-insensitive substring of a part's text or tool name; `*` (or a query
/// without tokens) matches every part that has text or a tool name. The
/// request's filters apply just like in [`search`]. Hits come back in
/// fragment order (session started_at, then record order) and are marked
/// `staged = true`.
pub fn search_staged(store: &StagingStore, req: &SearchRequest) -> Result<Vec<SearchHit>> {
    if req.query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let match_all = req.query.trim() == "*";
    let tokens: Vec<String> = req
        .query
        .split_whitespace()
        .map(|t| t.trim_matches('"').trim_end_matches('*').to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    let mut out = Vec::new();
    for frag in store.list_fragments()? {
        let Some(Record::Session(s)) = frag.records.first() else {
            continue;
        };
        // Staged fragments carry no committer attribution (the author hash
        // comes from the shard path at seal time), so a committer filter
        // excludes them rather than guessing.
        if req.author.is_some() {
            continue;
        }
        if req
            .source_kind
            .as_deref()
            .is_some_and(|kind| kind != s.source_kind)
        {
            continue;
        }
        if req
            .project
            .as_deref()
            .is_some_and(|p| s.project_id.as_deref() != Some(p))
        {
            continue;
        }
        if req
            .agent
            .as_deref()
            .is_some_and(|a| s.agent.as_deref() != Some(a))
        {
            continue;
        }
        if req
            .provider
            .as_deref()
            .is_some_and(|v| s.model_provider.as_deref() != Some(v))
        {
            continue;
        }
        if req
            .session_id
            .as_deref()
            .is_some_and(|sid| sid != frag.session_id)
        {
            continue;
        }
        // Role and timestamp come from the owning message.
        let mut messages: std::collections::HashMap<(&str, &str), &MessageRecord> =
            std::collections::HashMap::new();
        for r in &frag.records {
            if let Record::Message(m) = r {
                messages.insert((m.session_id.as_str(), m.id.as_str()), m);
            }
        }
        for r in &frag.records {
            let Record::Part(p) = r else {
                continue;
            };
            let text = p.text.as_deref().unwrap_or("");
            let tool = p.tool_name.as_deref().unwrap_or("");
            if text.is_empty() && tool.is_empty() {
                continue;
            }
            if req
                .kind
                .as_deref()
                .is_some_and(|kind| kind != p.kind.as_str())
            {
                continue;
            }
            let msg = messages
                .get(&(p.session_id.as_str(), p.message_id.as_str()))
                .copied();
            if req
                .role
                .as_deref()
                .is_some_and(|role| msg.map(|m| m.role.as_str()) != Some(role))
            {
                continue;
            }
            let ts = msg.map(|m| m.timestamp);
            // Mirror the SQL comparison semantics: a part without a message
            // has no timestamp, so time filters exclude it.
            if req.since.is_some() || req.until.is_some() {
                match ts {
                    Some(t) => {
                        let too_old = req.since.map(|s| t < s).unwrap_or(false);
                        let too_new = req.until.map(|u| t > u).unwrap_or(false);
                        if too_old || too_new {
                            continue;
                        }
                    }
                    None => continue,
                }
            }
            if !match_all && !tokens.is_empty() {
                let haystack = format!("{text} {tool}").to_lowercase();
                if !tokens.iter().all(|t| haystack.contains(t.as_str())) {
                    continue;
                }
            }
            out.push(SearchHit {
                part_id: p.id.clone(),
                session_id: frag.session_id.clone(),
                session_title: s.title.clone(),
                source_kind: Some(s.source_kind.clone()),
                message_id: p.message_id.clone(),
                role: msg.map(|m| m.role.clone()),
                kind: p.kind.as_str().to_string(),
                tool_name: p.tool_name.clone(),
                timestamp: ts,
                snippet: staged_snippet(text, tool, &tokens, match_all),
                rank: 0.0,
                staged: true,
            });
        }
    }
    Ok(out)
}

/// One-line snippet for a staged hit: a window around the first token match
/// (or the part head when matching everything), with `…` markers on clipped
/// edges.
fn staged_snippet(text: &str, tool: &str, tokens: &[String], match_all: bool) -> String {
    let source = if text.is_empty() { tool } else { text };
    let flat: String = source
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let lower = flat.to_lowercase();
    let pos_char = if match_all || tokens.is_empty() {
        0
    } else {
        tokens
            .iter()
            .filter_map(|t| lower.find(t.as_str()))
            .map(|b| lower[..b].chars().count())
            .min()
            .unwrap_or(0)
    };
    let start = pos_char.saturating_sub(24);
    let window: String = flat.chars().skip(start).take(96).collect();
    let mut snip = String::new();
    if start > 0 {
        snip.push('…');
    }
    snip.push_str(window.trim());
    if start + 96 < flat.chars().count() {
        snip.push('…');
    }
    snip
}

/// Search including staged sessions: ranked query-DB hits first, then staged
/// fragment hits, paginated as one list — `offset`/`limit` span both sources
/// (staged hits start where the DB results end).
pub fn search_with_staged(
    conn: &Connection,
    store: &StagingStore,
    req: &SearchRequest,
) -> Result<Vec<SearchHit>> {
    if req.query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let limit = req.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT);
    let offset = req.offset.unwrap_or(0);
    let db_total = count_matches(conn, req)?;
    let mut out = Vec::new();
    if offset < db_total {
        let mut db_req = req.clone();
        db_req.limit = Some(limit.min(db_total - offset));
        db_req.offset = Some(offset);
        out.extend(search(conn, &db_req)?);
    }
    if (out.len() as u64) < limit {
        let staged = search_staged(store, req)?;
        let staged_start = offset.saturating_sub(db_total) as usize;
        let want = (limit - out.len() as u64) as usize;
        out.extend(staged.into_iter().skip(staged_start).take(want));
    }
    Ok(out)
}

/// Count query-DB and staged matches together (for pagination UIs).
pub fn count_matches_with_staged(
    conn: &Connection,
    store: &StagingStore,
    req: &SearchRequest,
) -> Result<u64> {
    if req.query.trim().is_empty() {
        return Ok(0);
    }
    Ok(count_matches(conn, req)? + search_staged(store, req)?.len() as u64)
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
        std::fs::write(
            dir.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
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
    fn author_filter_restricts_hits_to_one_committer() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let w1 = archive::write_shard(
            &repo,
            "aaaaaaaa",
            &[fragment(
                "s1",
                100,
                "pi",
                "the parser hit a parse error on line 9",
                Some("bash"),
            )],
        )
        .unwrap();
        let w2 = archive::write_shard(
            &repo,
            "bbbbbbbb",
            &[fragment(
                "s2",
                200,
                "pig",
                "the parser hit a parse error again",
                None,
            )],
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
        let all = search(
            &conn,
            &SearchRequest {
                query: "parse error".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(all.len(), 2);
        let mine = search(
            &conn,
            &SearchRequest {
                query: "parse error".into(),
                author: Some("bbbbbbbb".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].session_id, "s2");
        assert_eq!(
            count_matches(
                &conn,
                &SearchRequest {
                    query: "parse error".into(),
                    author: Some("bbbbbbbb".into()),
                    ..Default::default()
                },
            )
            .unwrap(),
            1
        );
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

    fn staged_store(repo: &Repo, frags: Vec<SessionFragment>) -> StagingStore {
        let store = StagingStore::new(repo).unwrap();
        for f in &frags {
            store.write_fragment(f).unwrap();
        }
        store
    }

    #[test]
    fn staged_search_finds_part_text_and_marks_hits() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let store = staged_store(
            &repo,
            vec![
                fragment(
                    "g1",
                    100,
                    "pi",
                    "the parser hit a parse error on line 9",
                    Some("bash"),
                ),
                fragment("g2", 200, "pig", "unrelated content about gardening", None),
            ],
        );
        // Case-insensitive substring match; hits are marked staged.
        let hits = search_staged(
            &store,
            &SearchRequest {
                query: "PARSE error".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].session_id, "g1");
        assert!(hits[0].staged);
        assert_eq!(hits[0].role.as_deref(), Some("assistant"));
        assert_eq!(hits[0].message_id, "g1-m0");
        assert_eq!(hits[0].source_kind.as_deref(), Some("pi"));
        assert!(hits[0].snippet.contains("parse error"));
        // A non-matching query finds nothing.
        let absent = search_staged(
            &store,
            &SearchRequest {
                query: "absent".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(absent.is_empty());
        // Match-all includes text parts and tool-name parts.
        let all = search_staged(
            &store,
            &SearchRequest {
                query: "*".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(all.len(), 3); // g1: text + bash tool; g2: text
        // The source filter applies.
        let pig = search_staged(
            &store,
            &SearchRequest {
                query: "*".into(),
                source_kind: Some("pig".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(pig.len(), 1);
        assert_eq!(pig[0].session_id, "g2");
    }

    #[test]
    fn staged_search_concatenates_after_db_hits() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, _) = seeded_repo(&tmp);
        let store = staged_store(
            &repo,
            vec![fragment("g1", 300, "pig", "another parse error here", None)],
        );
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let req = SearchRequest {
            query: "parse error".into(),
            limit: Some(10),
            ..Default::default()
        };
        let hits = search_with_staged(&conn, &store, &req).unwrap();
        // DB hits come first (ranked), then the staged hit.
        assert_eq!(hits.len(), 2);
        assert!(!hits[0].staged);
        assert_eq!(hits[0].session_id, "s1");
        assert!(hits[1].staged);
        assert_eq!(hits[1].session_id, "g1");
        assert_eq!(count_matches_with_staged(&conn, &store, &req).unwrap(), 2);
        // Pagination spans both sources: limit 1 at offset 1 is the staged hit.
        let page = search_with_staged(
            &conn,
            &store,
            &SearchRequest {
                query: "parse error".into(),
                limit: Some(1),
                offset: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(page.len(), 1);
        assert!(page[0].staged);
        assert_eq!(page[0].session_id, "g1");
    }
}
