//! Corruption repair (Phase 7, P7-3).
//!
//! `repair` scans the indexed shards, drops any that fail verification or
//! are missing from disk (along with their session catalog lines), then
//! rebuilds the query DB from what remains. It never rewrites a good shard
//! and never touches media packs.

use crate::catalog::{SessionCatalogEntry, ShardIndexEntry, read_entries};
use crate::config::Repo;
use crate::error::Result;
use crate::query::QueryDb;

/// Outcome of a `repair` run.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct RepairReport {
    /// Shards that passed verification.
    pub kept: usize,
    /// Shards removed because they failed verification or were missing.
    pub removed: Vec<String>,
    /// Sessions removed because their shard was removed.
    pub sessions_removed: usize,
    /// Query DB shards re-applied after rebuild.
    pub query_shards_rebuilt: u64,
}

/// Repair the archive in place.
///
/// Returns the report. Callers should surface `removed` to the user so they
/// know what data was lost.
pub fn repair(repo: &Repo) -> Result<RepairReport> {
    let index = read_entries::<ShardIndexEntry>(&repo.index_path())?;
    let sessions = read_entries::<SessionCatalogEntry>(&repo.sessions_path())?;

    let mut kept = 0usize;
    let mut removed: Vec<String> = Vec::new();
    let mut kept_shard_ids: Vec<String> = Vec::new();

    for entry in &index {
        let path = repo.root.join(&entry.path);
        let ok = path.is_file()
            && crate::archive::verify_shard_file(
                repo,
                &path,
                Some(&entry.file_sha256),
                Some(&entry.logical_sha256),
            )
            .is_ok();
        if ok {
            kept += 1;
            kept_shard_ids.push(entry.shard_id.clone());
        } else {
            removed.push(entry.shard_id.clone());
        }
    }

    // Drop session catalog lines whose shard was removed.
    let removed_shard_set: std::collections::HashSet<String> = removed.iter().cloned().collect();
    let mut sessions_removed = 0usize;
    let kept_sessions: Vec<SessionCatalogEntry> = sessions
        .into_iter()
        .filter(|s| {
            if removed_shard_set.contains(&s.shard_id) {
                sessions_removed += 1;
                false
            } else {
                true
            }
        })
        .collect();

    // Rewrite the index without the removed shards.
    if let Some(parent) = repo.index_path().parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut buf = String::new();
    for e in &index {
        if kept_shard_ids.iter().any(|id| id == &e.shard_id) {
            buf.push_str(&serde_json::to_string(e)?);
            buf.push('\n');
        }
    }
    std::fs::write(repo.index_path(), buf)?;

    // Rewrite the sessions catalog without removed sessions.
    if let Some(parent) = repo.sessions_path().parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut buf = String::new();
    for s in &kept_sessions {
        buf.push_str(&serde_json::to_string(s)?);
        buf.push('\n');
    }
    std::fs::write(repo.sessions_path(), buf)?;

    // Rebuild the query DB from the surviving shards.
    let stats = QueryDb::rebuild(repo)?;

    Ok(RepairReport {
        kept,
        removed,
        sessions_removed,
        query_shards_rebuilt: stats.shards_applied,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;
    use crate::staging::SessionFragment;

    #[test]
    fn repair_removes_corrupt_shard_and_rebuilds() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();

        // Two shards; corrupt the second.
        let base = 1_761_984_000_000i64;
        let frags: Vec<SessionFragment> = (0..2)
            .map(|i| {
                let sid = format!("rp-{i}");
                SessionFragment {
                    session_id: sid.clone(),
                    records: vec![
                        crate::model::Record::Session(crate::model::SessionRecord {
                            v: crate::model::RECORD_VERSION,
                            id: sid.clone(),
                            source_id: "src".into(),
                            source_kind: "pi".into(),
                            project_id: None,
                            external_id: None,
                            parent_session_id: None,
                            root_session_id: None,
                            title: Some("rp".into()),
                            cwd: None,
                            agent: None,
                            model_provider: None,
                            model_id: None,
                            started_at: base + i as i64,
                            ended_at: None,
                            tokens: None,
                            cost: None,
                            raw_path: None,
                            raw_hash: None,
                            metadata: serde_json::Map::new(),
                            extra: serde_json::Map::new(),
                        }),
                        crate::model::Record::Message(crate::model::MessageRecord {
                            v: crate::model::RECORD_VERSION,
                            id: format!("{sid}-m0"),
                            session_id: sid,
                            external_id: None,
                            seq: 0,
                            parent_id: None,
                            role: "user".into(),
                            timestamp: base + i as i64,
                            model_provider: None,
                            model_id: None,
                            stop_reason: None,
                            duration_ms: None,
                            tokens: None,
                            cost: None,
                            response_id: None,
                            metadata: serde_json::Map::new(),
                            extra: serde_json::Map::new(),
                        }),
                    ],
                }
            })
            .collect();
        let mut entries = Vec::new();
        for frag in frags {
            let written = crate::archive::write_shard(&repo, "00000000", &[frag]).unwrap();
            entries.push(ShardIndexEntry::from_written(&written[0]));
        }
        catalog::append_entries(&repo.index_path(), &entries).unwrap();

        // Corrupt the second shard file.
        // Corrupt the second shard file.
        let path = repo.root.join(&entries[1].path);
        std::fs::write(&path, b"corrupted").unwrap();

        let report = repair(&repo).unwrap();
        assert_eq!(report.kept, 1);
        assert_eq!(report.removed.len(), 1);
        // No session catalog was written in this test, so nothing to remove.
        assert_eq!(report.sessions_removed, 0);
        assert_eq!(report.query_shards_rebuilt, 1);
    }
}
