//! Stats rollups over the query DB (Phase 4, P4-3).
//!
//! Sessions/messages/tokens/cost/tool usage grouped by day, source,
//! project, and model — all composed in SQL. Cost is stored as a decimal
//! string and only cast to REAL for display aggregates (decisions.md: cost
//! is never *stored* as a float; rollups are presentation-only).

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::error::Result;
use crate::query::rusqlite_err;

/// One row of a grouped rollup.
#[derive(Debug, Clone, PartialEq)]
pub struct RollupRow {
    /// Group key: `YYYY-MM-DD` for day rollups, the raw value otherwise.
    pub key: String,
    pub sessions: u64,
    pub messages: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: f64,
}

impl RollupRow {
    fn to_json(&self) -> Value {
        json!({
            "key": self.key,
            "sessions": self.sessions,
            "messages": self.messages,
            "input_tokens": self.input_tokens,
            "output_tokens": self.output_tokens,
            "cost_usd": self.cost_usd,
        })
    }
}

fn day_expr(col: &str) -> String {
    // UTC day from epoch ms.
    format!("strftime('%Y-%m-%d', {col} / 1000, 'unixepoch')")
}

fn rollup_by(conn: &Connection, key_expr: &str) -> Result<Vec<RollupRow>> {
    let sql = format!(
        "SELECT {key_expr} AS k,
                COUNT(DISTINCT m.session_id) AS sessions,
                COUNT(*) AS messages,
                COALESCE(SUM(m.input_tokens), 0) AS input_tokens,
                COALESCE(SUM(m.output_tokens), 0) AS output_tokens,
                COALESCE(SUM(CAST(m.cost_usd AS REAL)), 0) AS cost
         FROM messages m
         GROUP BY k
         ORDER BY k"
    );
    let mut stmt = conn.prepare(&sql).map_err(rusqlite_err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(RollupRow {
                key: r.get(0)?,
                sessions: r.get::<_, i64>(1)? as u64,
                messages: r.get::<_, i64>(2)? as u64,
                input_tokens: r.get::<_, i64>(3)? as u64,
                output_tokens: r.get::<_, i64>(4)? as u64,
                cost_usd: r.get(5)?,
            })
        })
        .map_err(rusqlite_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(rusqlite_err)?);
    }
    Ok(out)
}

/// Sessions grouped by UTC day of `started_at`.
pub fn sessions_by_day(conn: &Connection) -> Result<Vec<Value>> {
    let sql = format!(
        "SELECT {} AS k, COUNT(*) AS n,
                COALESCE(SUM(CAST(cost_usd AS REAL)), 0) AS cost
         FROM sessions GROUP BY k ORDER BY k",
        day_expr("started_at")
    );
    let mut stmt = conn.prepare(&sql).map_err(rusqlite_err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(json!({
                "key": r.get::<_, String>(0)?,
                "sessions": r.get::<_, i64>(1)? as u64,
                "cost_usd": r.get::<_, f64>(2)?,
            }))
        })
        .map_err(rusqlite_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(rusqlite_err)?);
    }
    Ok(out)
}

/// Messages/tokens/cost grouped by UTC day.
pub fn messages_by_day(conn: &Connection) -> Result<Vec<Value>> {
    rollup_by(conn, &day_expr("m.timestamp")).map(|v| v.iter().map(RollupRow::to_json).collect())
}

/// Rollups grouped by session source kind.
pub fn by_source(conn: &Connection) -> Result<Value> {
    let sessions: Vec<Value> = group_simple(
        conn,
        "SELECT source_kind, COUNT(*), COALESCE(SUM(CAST(cost_usd AS REAL)), 0) FROM sessions GROUP BY source_kind ORDER BY source_kind",
    )?;
    let msg_rows = simple_message_groups(
        conn,
        "SELECT s.source_kind, COUNT(*),
                COALESCE(SUM(m.input_tokens), 0), COALESCE(SUM(m.output_tokens), 0),
                COALESCE(SUM(CAST(m.cost_usd AS REAL)), 0)
         FROM messages m JOIN sessions s ON s.id = m.session_id
         GROUP BY s.source_kind ORDER BY s.source_kind",
    )?;
    Ok(json!({ "sessions": sessions, "messages": msg_rows }))
}

/// Rollups grouped by project id.
pub fn by_project(conn: &Connection) -> Result<Value> {
    let sessions = group_simple(
        conn,
        "SELECT COALESCE(project_id, '(none)'), COUNT(*), COALESCE(SUM(CAST(cost_usd AS REAL)), 0) FROM sessions GROUP BY project_id ORDER BY project_id",
    )?;
    let messages = simple_message_groups(
        conn,
        "SELECT COALESCE(s.project_id, '(none)'), COUNT(*),
                COALESCE(SUM(m.input_tokens), 0), COALESCE(SUM(m.output_tokens), 0),
                COALESCE(SUM(CAST(m.cost_usd AS REAL)), 0)
         FROM messages m JOIN sessions s ON s.id = m.session_id
         GROUP BY s.project_id ORDER BY s.project_id",
    )?;
    Ok(json!({ "sessions": sessions, "messages": messages }))
}

/// Rollups grouped by model id.
pub fn by_model(conn: &Connection) -> Result<Value> {
    let sessions = group_simple(
        conn,
        "SELECT COALESCE(model_id, '(none)'), COUNT(*), COALESCE(SUM(CAST(cost_usd AS REAL)), 0) FROM sessions GROUP BY model_id ORDER BY model_id",
    )?;
    let messages = simple_message_groups(
        conn,
        "SELECT COALESCE(s.model_id, '(none)'), COUNT(*),
                COALESCE(SUM(m.input_tokens), 0), COALESCE(SUM(m.output_tokens), 0),
                COALESCE(SUM(CAST(m.cost_usd AS REAL)), 0)
         FROM messages m JOIN sessions s ON s.id = m.session_id
         GROUP BY s.model_id ORDER BY s.model_id",
    )?;
    Ok(json!({ "sessions": sessions, "messages": messages }))
}

/// Tool usage: call counts and error counts by tool name.
pub fn tool_usage(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn
        .prepare(
            "SELECT COALESCE(tool_name, '(none)'),
                    COUNT(*),
                    COALESCE(SUM(CASE WHEN is_error = 1 THEN 1 ELSE 0 END), 0)
             FROM parts
             WHERE kind = 'tool_call'
             GROUP BY tool_name
             ORDER BY COUNT(*) DESC, tool_name",
        )
        .map_err(rusqlite_err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(json!({
                "tool": r.get::<_, String>(0)?,
                "calls": r.get::<_, i64>(1)? as u64,
                "errors": r.get::<_, i64>(2)? as u64,
            }))
        })
        .map_err(rusqlite_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(rusqlite_err)?);
    }
    Ok(out)
}

fn group_simple(conn: &Connection, sql: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(sql).map_err(rusqlite_err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(json!({
                "key": r.get::<_, String>(0)?,
                "sessions": r.get::<_, i64>(1)? as u64,
                "cost_usd": r.get::<_, f64>(2)?,
            }))
        })
        .map_err(rusqlite_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(rusqlite_err)?);
    }
    Ok(out)
}

fn simple_message_groups(conn: &Connection, sql: &str) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(sql).map_err(rusqlite_err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(json!({
                "key": r.get::<_, String>(0)?,
                "messages": r.get::<_, i64>(1)? as u64,
                "input_tokens": r.get::<_, i64>(2)? as u64,
                "output_tokens": r.get::<_, i64>(3)? as u64,
                "cost_usd": r.get::<_, f64>(4)?,
            }))
        })
        .map_err(rusqlite_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(rusqlite_err)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive;
    use crate::catalog;
    use crate::config::Repo;
    use crate::model::{
        MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionRecord, Usage,
    };
    use crate::query::QueryDb;
    use crate::staging::SessionFragment;
    use serde_json::Map;

    fn seed() -> (tempfile::TempDir, Repo) {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();
        repo.ensure_local_dirs().unwrap();

        let started = 1_761_984_000_000i64; // 2025-11-01T00:00:00Z
        let mut frag = SessionFragment {
            session_id: "s1".into(),
            records: vec![
                Record::Session(SessionRecord {
                    v: RECORD_VERSION,
                    id: "s1".into(),
                    source_id: "src".into(),
                    source_kind: "pi".into(),
                    project_id: Some("proj-1".into()),
                    external_id: None,
                    parent_session_id: None,
                    root_session_id: None,
                    title: Some("t".into()),
                    cwd: None,
                    agent: None,
                    model_provider: Some("example".into()),
                    model_id: Some("model-a".into()),
                    started_at: started,
                    ended_at: None,
                    tokens: None,
                    cost: Some("0.02".into()),
                    raw_path: None,
                    raw_hash: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Message(MessageRecord {
                    v: RECORD_VERSION,
                    id: "s1-m0".into(),
                    session_id: "s1".into(),
                    external_id: None,
                    seq: 0,
                    parent_id: None,
                    role: "assistant".into(),
                    timestamp: started,
                    model_provider: None,
                    model_id: None,
                    stop_reason: None,
                    duration_ms: None,
                    tokens: Some(Usage {
                        input: Some(100),
                        output: Some(50),
                        cache_read: None,
                        cache_write: None,
                        reasoning: None,
                        total: None,
                    }),
                    cost: Some("0.02".into()),
                    response_id: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Part(PartRecord {
                    v: RECORD_VERSION,
                    id: "s1-p0".into(),
                    message_id: "s1-m0".into(),
                    session_id: "s1".into(),
                    seq: 0,
                    kind: PartKind::ToolCall,
                    text: None,
                    media_id: None,
                    tool_call_id: Some("c1".into()),
                    tool_name: Some("bash".into()),
                    arguments: None,
                    is_error: Some(false),
                    duration_ms: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Part(PartRecord {
                    v: RECORD_VERSION,
                    id: "s1-p1".into(),
                    message_id: "s1-m0".into(),
                    session_id: "s1".into(),
                    seq: 1,
                    kind: PartKind::ToolCall,
                    text: None,
                    media_id: None,
                    tool_call_id: Some("c2".into()),
                    tool_name: Some("bash".into()),
                    arguments: None,
                    is_error: Some(true),
                    duration_ms: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
            ],
        };
        // Second session on the next day, different source/model.
        let frag2 = SessionFragment {
            session_id: "s2".into(),
            records: vec![Record::Session(SessionRecord {
                v: RECORD_VERSION,
                id: "s2".into(),
                source_id: "src".into(),
                source_kind: "opencode".into(),
                project_id: Some("proj-2".into()),
                external_id: None,
                parent_session_id: None,
                root_session_id: None,
                title: Some("t2".into()),
                cwd: None,
                agent: None,
                model_provider: Some("other".into()),
                model_id: Some("model-b".into()),
                started_at: started + 86_400_000,
                ended_at: None,
                tokens: None,
                cost: None,
                raw_path: None,
                raw_hash: None,
                metadata: Map::new(),
                extra: Map::new(),
            })],
        };
        let mut frags = vec![frag.clone(), frag2];
        frags.sort_by(|a, b| {
            let ta = match &a.records[0] {
                Record::Session(s) => s.started_at,
                _ => unreachable!(),
            };
            let tb = match &b.records[0] {
                Record::Session(s) => s.started_at,
                _ => unreachable!(),
            };
            ta.cmp(&tb)
        });
        let _ = &mut frag;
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
    fn day_rollups_split_by_utc_day() {
        let (_tmp, repo) = seed();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let days = sessions_by_day(&conn).unwrap();
        assert_eq!(days.len(), 2);
        assert_eq!(days[0]["sessions"], serde_json::json!(1));
        assert_eq!(days[1]["sessions"], serde_json::json!(1));
        let msgs = messages_by_day(&conn).unwrap();
        assert_eq!(msgs.len(), 1, "only s1 has messages");
        assert_eq!(msgs[0]["input_tokens"], serde_json::json!(100));
        assert_eq!(msgs[0]["output_tokens"], serde_json::json!(50));
    }

    #[test]
    fn source_project_model_rollups() {
        let (_tmp, repo) = seed();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let src = by_source(&conn).unwrap();
        assert_eq!(src["sessions"].as_array().unwrap().len(), 2);
        let proj = by_project(&conn).unwrap();
        assert_eq!(proj["sessions"].as_array().unwrap().len(), 2);
        let model = by_model(&conn).unwrap();
        let keys: Vec<&str> = model["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["key"].as_str().unwrap())
            .collect();
        assert_eq!(keys, vec!["model-a", "model-b"]);
    }

    #[test]
    fn tool_usage_counts_calls_and_errors() {
        let (_tmp, repo) = seed();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let tools = tool_usage(&conn).unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["tool"], serde_json::json!("bash"));
        assert_eq!(tools[0]["calls"], serde_json::json!(2));
        assert_eq!(tools[0]["errors"], serde_json::json!(1));
    }

    #[test]
    fn rollup_json_is_stable() {
        let (_tmp, repo) = seed();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        let a = by_source(&conn).unwrap();
        let b = by_source(&conn).unwrap();
        assert_eq!(a, b);
    }
}
