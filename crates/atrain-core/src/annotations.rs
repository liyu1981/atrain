//! Tags and annotations (Phase 4, P4-5).
//!
//! Annotations are plain-JSONL catalog entries in `annotations.jsonl`
//! (committed to Git, never inside shards). They are materialized into the
//! query DB alongside shards, and — because they are *not* in shard streams
//! — re-applied from the catalog file on every `rebuild`, so tagging
//! survives query-DB reconstruction without any shard rewrite.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::catalog;
use crate::config::Repo;
use crate::error::Result;
use crate::query::rusqlite_err;
use crate::util::now_epoch_ms;

/// One tag or annotation on a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    /// Annotation id (uuid v4, generated at append time).
    pub id: String,
    /// Target session id.
    pub session_id: String,
    /// `tag` or `note`.
    pub kind: String,
    /// Tag value or note text.
    pub value: String,
    /// Creation time, epoch ms UTC.
    pub created_at: i64,
}

impl Annotation {
    pub fn new(session_id: &str, kind: &str, value: &str) -> Result<Annotation> {
        Ok(Annotation {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            kind: kind.to_string(),
            value: value.to_string(),
            created_at: now_epoch_ms(),
        })
    }
}

/// Append annotations to `annotations.jsonl`.
pub fn append(repo: &Repo, annotations: &[Annotation]) -> Result<()> {
    catalog::append_entries(&repo.annotations_path()?, annotations)
}

/// Append one tag.
pub fn tag(repo: &Repo, session_id: &str, tag: &str) -> Result<Annotation> {
    let a = Annotation::new(session_id, "tag", tag)?;
    append(repo, std::slice::from_ref(&a))?;
    Ok(a)
}

/// Append one note.
pub fn note(repo: &Repo, session_id: &str, text: &str) -> Result<Annotation> {
    let a = Annotation::new(session_id, "note", text)?;
    append(repo, std::slice::from_ref(&a))?;
    Ok(a)
}

/// Read all annotations from the catalog.
pub fn load(repo: &Repo) -> Result<Vec<Annotation>> {
    let path = repo.annotations_path()?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    catalog::read_entries::<Annotation>(&path)
}

/// Create the annotations table (idempotent). Called from query migration.
pub fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS annotations (
            id         TEXT PRIMARY KEY,
            session_id TEXT NOT NULL,
            kind       TEXT NOT NULL,
            value      TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_annotations_session ON annotations(session_id);
        CREATE INDEX IF NOT EXISTS idx_annotations_kind_value ON annotations(kind, value);",
    )
    .map_err(rusqlite_err)?;
    Ok(())
}

/// Materialize annotations into the query DB (idempotent upsert).
pub fn materialize(conn: &Connection, annotations: &[Annotation]) -> Result<u64> {
    ensure_schema(conn)?;
    let mut n = 0;
    for a in annotations {
        conn.execute(
            "INSERT OR REPLACE INTO annotations (id, session_id, kind, value, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![a.id, a.session_id, a.kind, a.value, a.created_at],
        )
        .map_err(rusqlite_err)?;
        n += 1;
    }
    Ok(n)
}

/// Convenience: load from the catalog and materialize into `conn`.
pub fn sync(repo: &Repo, conn: &Connection) -> Result<u64> {
    materialize(conn, &load(repo)?)
}

/// List annotations, optionally filtered by session, kind, or tag value.
pub fn list(
    conn: &Connection,
    session_id: Option<&str>,
    kind: Option<&str>,
    value: Option<&str>,
) -> Result<Vec<Annotation>> {
    ensure_schema(conn)?;
    let mut sql =
        String::from("SELECT id, session_id, kind, value, created_at FROM annotations WHERE 1=1");
    let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
    if let Some(sid) = session_id {
        sql.push_str(" AND session_id = ?");
        args.push(Box::new(sid.to_string()));
    }
    if let Some(k) = kind {
        sql.push_str(" AND kind = ?");
        args.push(Box::new(k.to_string()));
    }
    if let Some(v) = value {
        sql.push_str(" AND value = ?");
        args.push(Box::new(v.to_string()));
    }
    sql.push_str(" ORDER BY created_at, id");
    let mut stmt = conn.prepare(&sql).map_err(rusqlite_err)?;
    let rows = stmt
        .query_map(
            rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())),
            |r| {
                Ok(Annotation {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    kind: r.get(2)?,
                    value: r.get(3)?,
                    created_at: r.get(4)?,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive;
    use crate::catalog::ShardIndexEntry;
    use crate::config::Repo;
    use crate::model::{RECORD_VERSION, Record, SessionRecord};
    use crate::query::QueryDb;
    use crate::staging::SessionFragment;
    use serde_json::Map;

    fn seeded() -> (tempfile::TempDir, Repo) {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        let frag = SessionFragment {
            session_id: "s1".into(),
            records: vec![Record::Session(SessionRecord {
                v: RECORD_VERSION,
                id: "s1".into(),
                source_id: "src".into(),
                source_kind: "pi".into(),
                project_id: None,
                external_id: None,
                parent_session_id: None,
                root_session_id: None,
                title: Some("t".into()),
                cwd: None,
                agent: None,
                model_provider: None,
                model_id: None,
                started_at: 100,
                ended_at: None,
                tokens: None,
                cost: None,
                raw_path: None,
                raw_hash: None,
                metadata: Map::new(),
                extra: Map::new(),
            })],
        };
        let written = archive::write_shard(&repo, "00000000", &[frag]).unwrap();
        catalog::append_entries(
            &repo.index_path(),
            &[ShardIndexEntry::from_written(&written[0])],
        )
        .unwrap();
        QueryDb::rebuild(&repo).unwrap();
        (tmp, repo)
    }

    #[test]
    fn tag_and_note_append_and_materialize() {
        let (_tmp, repo) = seeded();
        let t = tag(&repo, "s1", "interesting").unwrap();
        let n = note(&repo, "s1", "reviewed on 2026-11-01").unwrap();
        assert_eq!(t.kind, "tag");
        assert_eq!(n.kind, "note");

        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        assert_eq!(sync(&repo, &conn).unwrap(), 2);
        let all = list(&conn, None, None, None).unwrap();
        assert_eq!(all.len(), 2);
        let tags = list(&conn, Some("s1"), Some("tag"), None).unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].value, "interesting");
    }

    #[test]
    fn annotations_survive_query_rebuild() {
        let (_tmp, repo) = seeded();
        tag(&repo, "s1", "keeper").unwrap();
        // Rebuild drops and recreates the DB from shards; annotations come
        // from the catalog file (they are not in shard streams).
        let stats = QueryDb::rebuild(&repo).unwrap();
        assert_eq!(stats.shards_applied, 1);
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        // After a raw rebuild the table exists but is empty until synced;
        // the CLI rebuild path syncs automatically. Simulate that:
        let n = sync(&repo, &conn).unwrap();
        assert_eq!(n, 1);
        let rows = list(&conn, None, None, Some("keeper")).unwrap();
        assert_eq!(rows.len(), 1);
        // No shard was rewritten: the catalog is untouched apart from the
        // annotation append.
        let shard_files: Vec<_> = std::fs::read_dir(repo.shard_dir())
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(shard_files.len(), 1);
    }

    #[test]
    fn materialize_is_idempotent() {
        let (_tmp, repo) = seeded();
        tag(&repo, "s1", "dup").unwrap();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        sync(&repo, &conn).unwrap();
        sync(&repo, &conn).unwrap();
        let rows = list(&conn, None, None, None).unwrap();
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn load_empty_catalog_is_ok() {
        let (_tmp, repo) = seeded();
        assert!(load(&repo).unwrap().is_empty());
    }
}
