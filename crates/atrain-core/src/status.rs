//! Archive status snapshot shared by `atrain status` (CLI) and the TUI
//! dashboard (P5-2), so their numbers can never drift apart.

use serde::Serialize;

use crate::catalog::{SessionCatalogEntry, ShardIndexEntry, read_entries};
use crate::error::Result;
use crate::query::QueryDb;
use crate::staging::StagingStore;

/// Query-DB row counts, `None` when the DB has not been materialized.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StatusQueryCounts {
    pub shards: u64,
    pub sessions: u64,
    pub messages: u64,
    pub parts: u64,
}

/// Everything `atrain status` reports, as one plain-data snapshot.
#[derive(Debug, Clone, Serialize)]
pub struct StatusSnapshot {
    pub repo: String,
    pub staging: StagingStatsOut,
    pub seal_trigger_bytes: u64,
    pub shards_indexed: usize,
    pub shard_dir_bytes: u64,
    pub session_catalog_entries: usize,
    pub query_db: Option<StatusQueryCounts>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StagingStatsOut {
    pub sessions: u64,
    pub bytes: u64,
    pub records: u64,
}

/// Collect the status snapshot. Cheap enough to call on every dashboard
/// refresh (no shard decompression; catalog files are tiny).
pub fn snapshot(repo: &crate::config::Repo) -> Result<StatusSnapshot> {
    let store = StagingStore::new(repo)?;
    let staging = store.stats()?;
    let index = read_entries::<ShardIndexEntry>(&repo.index_path()).unwrap_or_default();
    let sessions = read_entries::<SessionCatalogEntry>(&repo.sessions_path()).unwrap_or_default();

    let shard_dir_bytes = dir_size(&repo.shard_dir())?;
    let query_db = if repo.query_db_path().exists() {
        let db = QueryDb::open(&repo.query_db_path())?;
        let c = db.counts()?;
        Some(StatusQueryCounts {
            shards: c.shards,
            sessions: c.sessions,
            messages: c.messages,
            parts: c.parts,
        })
    } else {
        None
    };

    let mut warnings = Vec::new();
    if staging.sessions > 0 && staging.bytes >= repo.manifest.seal.shard_target_uncompressed_bytes {
        warnings.push(format!(
            "staging ({} bytes) has reached the seal trigger ({} bytes); run `atrain seal`",
            staging.bytes, repo.manifest.seal.shard_target_uncompressed_bytes
        ));
    }
    if let Some(q) = &query_db
        && q.shards < index.len() as u64
    {
        warnings.push(format!(
            "query db has {} shard(s) but the index has {}; run `atrain query rebuild` or `atrain sync`",
            q.shards,
            index.len()
        ));
    }

    Ok(StatusSnapshot {
        repo: repo.root.display().to_string(),
        staging: StagingStatsOut {
            sessions: staging.sessions,
            bytes: staging.bytes,
            records: staging.records,
        },
        seal_trigger_bytes: repo.manifest.seal.shard_target_uncompressed_bytes,
        shards_indexed: index.len(),
        shard_dir_bytes,
        session_catalog_entries: sessions.len(),
        query_db,
        warnings,
    })
}

fn dir_size(dir: &std::path::Path) -> Result<u64> {
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(meta) = std::fs::metadata(&path) {
                total += meta.len();
            }
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_of_empty_repo() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        let snap = snapshot(&repo).unwrap();
        assert_eq!(snap.staging.sessions, 0);
        assert_eq!(snap.shards_indexed, 0);
        assert!(snap.query_db.is_none());
        assert!(snap.warnings.is_empty());
    }

    #[test]
    fn bytes_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        std::fs::create_dir_all(repo.shard_dir()).unwrap();
        std::fs::write(repo.shard_dir().join("a.bin"), [0u8; 1234]).unwrap();
        let snap = snapshot(&repo).unwrap();
        assert_eq!(snap.shard_dir_bytes, 1234);
    }
}

/// Everything `atrain stats` reports, as one plain-data snapshot shared by
/// the CLI and the TUI stats view (P5-7), so numbers can never drift.
#[derive(Debug, Clone, Serialize)]
pub struct StatsSnapshot {
    pub shards: usize,
    pub sessions: usize,
    pub records: u64,
    pub uncompressed_bytes: u64,
    pub compressed_bytes: u64,
    pub media_bytes: u64,
    /// compressed / uncompressed (0.0 when nothing sealed yet).
    pub compression_ratio: f64,
    /// Estimated LFS growth if all staging were sealed now:
    /// staging bytes x current compression ratio.
    pub projected_lfs_bytes: u64,
    /// Query-DB rollups when materialized; `None` otherwise.
    pub rollups: Option<serde_json::Value>,
}

/// Collect the stats snapshot. Rollups come from the query DB when it is
/// materialized; a missing DB omits them rather than failing.
pub fn stats_snapshot(repo: &crate::config::Repo) -> Result<StatsSnapshot> {
    use crate::catalog::{SessionCatalogEntry, ShardIndexEntry, read_entries};

    let index = read_entries::<ShardIndexEntry>(&repo.index_path())?;
    let sessions = read_entries::<SessionCatalogEntry>(&repo.sessions_path())?;
    let total_uncompressed: u64 = index.iter().map(|s| s.uncompressed_bytes).sum();
    let total_compressed: u64 = index.iter().map(|s| s.bytes).sum();
    let total_records: u64 = index.iter().map(|s| s.record_count).sum();
    let media_bytes = dir_size(&repo.root.join(&repo.manifest.archive.media_dir)).unwrap_or(0);
    let compression_ratio = if total_uncompressed > 0 {
        total_compressed as f64 / total_uncompressed as f64
    } else {
        0.0
    };

    let staging_bytes = crate::staging::StagingStore::new(repo)?.stats()?.bytes;
    let projected_lfs_bytes = (staging_bytes as f64 * compression_ratio).round() as u64;

    let rollups = if repo.query_db_path().exists() {
        let conn = QueryDb::connect(repo)?;
        Some(serde_json::json!({
            "sessions_by_day": crate::rollup::sessions_by_day(&conn)?,
            "messages_by_day": crate::rollup::messages_by_day(&conn)?,
            "by_source": crate::rollup::by_source(&conn)?,
            "by_project": crate::rollup::by_project(&conn)?,
            "by_model": crate::rollup::by_model(&conn)?,
            "tool_usage": crate::rollup::tool_usage(&conn)?,
        }))
    } else {
        None
    };

    Ok(StatsSnapshot {
        shards: index.len(),
        sessions: sessions.len(),
        records: total_records,
        uncompressed_bytes: total_uncompressed,
        compressed_bytes: total_compressed,
        media_bytes,
        compression_ratio,
        projected_lfs_bytes,
        rollups,
    })
}

#[cfg(test)]
mod stats_tests {
    use super::*;

    #[test]
    fn stats_snapshot_empty_repo() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        let snap = stats_snapshot(&repo).unwrap();
        assert_eq!(snap.shards, 0);
        assert_eq!(snap.compression_ratio, 0.0);
        assert_eq!(snap.projected_lfs_bytes, 0);
        assert!(snap.rollups.is_none());
    }
}
