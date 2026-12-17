//! Doctor checks shared by `atrain doctor` (CLI) and the TUI maintenance
//! view (P5-8), so both report identical results.

use serde::Serialize;

use crate::catalog::{SessionCatalogEntry, ShardIndexEntry, read_entries};
use crate::error::Result;
use crate::query::QueryDb;

/// One named check result.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

/// Full doctor report.
#[derive(Debug, Clone, Serialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub checks: Vec<Check>,
    pub warnings: Vec<String>,
    /// Shard-layout investigation (see `doc/compact-plan.md`); `None` when
    /// the index does not parse.
    pub shards: Option<ShardStats>,
}

/// Shards compressed smaller than this count as "small" for the compaction
/// recommendation.
const SMALL_SHARD_BYTES: u64 = 1 << 20; // 1 MiB
/// More indexed shards than this, with a small median, triggers the
/// `atrain compact` recommendation.
const COMPACT_SHARD_COUNT: usize = 32;

/// Shard-layout investigation: enough numbers to decide whether
/// `atrain compact` is worth running, without recompressing anything.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ShardStats {
    pub shard_count: usize,
    pub compressed_bytes: u64,
    pub uncompressed_bytes: u64,
    /// uncompressed / compressed; 0 when there is nothing to compress.
    pub ratio: f64,
    pub min_compressed_bytes: u64,
    pub median_compressed_bytes: u64,
    pub max_compressed_bytes: u64,
    pub small_shards: usize,
    /// Shard files on disk that no catalog line references.
    pub orphans: usize,
    pub recommend_compact: bool,
}

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / 1_048_576.0)
}

/// Collect shard-layout stats from the parsed index plus an orphan scan of
/// the shard directory.
pub fn shard_stats(repo: &crate::config::Repo, index: &[ShardIndexEntry]) -> ShardStats {
    let mut sizes: Vec<u64> = index.iter().map(|e| e.bytes).collect();
    let compressed_bytes: u64 = sizes.iter().sum();
    let uncompressed_bytes: u64 = index.iter().map(|e| e.uncompressed_bytes).sum();
    sizes.sort_unstable();
    let median_compressed_bytes = if sizes.is_empty() {
        0
    } else {
        sizes[sizes.len() / 2]
    };

    let referenced: std::collections::HashSet<&str> =
        index.iter().map(|e| e.path.as_str()).collect();
    let mut orphans = 0;
    let mut stack = vec![repo.shard_dir()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let is_shard = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".jsonl.zst"));
            if !is_shard {
                continue;
            }
            let rel = match path.strip_prefix(&repo.root) {
                Ok(p) => p.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };
            if !referenced.contains(rel.as_str()) {
                orphans += 1;
            }
        }
    }

    let small_shards = sizes.iter().filter(|b| **b < SMALL_SHARD_BYTES).count();
    let recommend_compact =
        index.len() > COMPACT_SHARD_COUNT && median_compressed_bytes < SMALL_SHARD_BYTES;
    ShardStats {
        shard_count: index.len(),
        compressed_bytes,
        uncompressed_bytes,
        ratio: if compressed_bytes == 0 {
            0.0
        } else {
            uncompressed_bytes as f64 / compressed_bytes as f64
        },
        min_compressed_bytes: sizes.first().copied().unwrap_or(0),
        median_compressed_bytes,
        max_compressed_bytes: sizes.last().copied().unwrap_or(0),
        small_shards,
        orphans,
        recommend_compact,
    }
}

fn shard_check_detail(s: &ShardStats) -> String {
    let mut d = format!(
        "{} shard(s), {} compressed / {} uncompressed (ratio {:.1}x), median {}, {} below {}, {} orphan(s)",
        s.shard_count,
        mib(s.compressed_bytes),
        mib(s.uncompressed_bytes),
        s.ratio,
        mib(s.median_compressed_bytes),
        s.small_shards,
        mib(SMALL_SHARD_BYTES),
        s.orphans,
    );
    if s.recommend_compact {
        d.push_str("; consider `atrain compact`");
    }
    d
}

/// Run the doctor checks. `fix = true` applies safe repairs (create missing
/// local state, append `.gitignore` entries).
pub fn run(repo: &crate::config::Repo, fix: bool) -> Result<DoctorReport> {
    let mut checks: Vec<Check> = Vec::new();
    let mut warnings = Vec::new();
    let mut push = |name: &str, ok: bool, detail: String| {
        checks.push(Check {
            name: name.into(),
            ok,
            detail,
        });
    };

    // Manifest parsed (we got here, so yes).
    push(
        "manifest",
        true,
        repo.root
            .join("atrain")
            .join("atrain.toml")
            .display()
            .to_string(),
    );

    // Local state dirs.
    let atrain_dir = repo.atrain_dir();
    if atrain_dir.is_dir() {
        push(".atrain/", true, atrain_dir.display().to_string());
    } else if fix {
        repo.ensure_local_dirs()?;
        push(".atrain/", true, "created".into());
    } else {
        push(
            ".atrain/",
            false,
            "missing (run `atrain doctor --fix`)".into(),
        );
    }

    // .gitignore covers /.atrain/.
    let gitignore = repo.root.join(".gitignore");
    let covered = std::fs::read_to_string(&gitignore)
        .map(|t| t.lines().any(|l| l.trim() == "/.atrain/"))
        .unwrap_or(false);
    if covered {
        push(".gitignore", true, "/.atrain/ ignored".into());
    } else if fix {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&gitignore)?;
        writeln!(f, "\n# atrain local state\n/.atrain/\n*.db-wal\n*.db-shm\n")?;
        push(".gitignore", true, "appended /.atrain/".into());
    } else {
        push(".gitignore", false, "/.atrain/ not ignored".into());
    }

    // Instance ID.
    match repo.instance_id() {
        Ok(_) => push("instance.toml", true, "present".into()),
        Err(e) => push("instance.toml", false, e.to_string()),
    }

    // Catalogs parse.
    let index = match read_entries::<ShardIndexEntry>(&repo.index_path()) {
        Ok(v) => {
            push("atrain.index.jsonl", true, format!("{} entries", v.len()));
            Some(v)
        }
        Err(e) => {
            push("atrain.index.jsonl", false, e.to_string());
            None
        }
    };
    match read_entries::<SessionCatalogEntry>(&repo.sessions_path()) {
        Ok(v) => push(
            "atrain.sessions.jsonl",
            true,
            format!("{} entries", v.len()),
        ),
        Err(e) => push("atrain.sessions.jsonl", false, e.to_string()),
    };

    // Indexed shards exist on disk.
    if let Some(index) = &index {
        let mut missing = 0;
        for e in index {
            if !repo.root.join(&e.path).is_file() {
                missing += 1;
            }
        }
        if missing == 0 {
            push("shard files", true, format!("{} present", index.len()));
        } else {
            push("shard files", false, format!("{missing} missing"));
            warnings.push("run `atrain sync` or `atrain verify` for details".into());
        }
    }

    // Media refs in sealed shards resolve to media packs. Refs without a
    // packed blob are dangling: the image bytes were never archived (or the
    // packs/index were lost) and the images are unrecoverable from shards.
    match crate::media::MediaPolicy::from_store_images(&repo.manifest.media.store_images) {
        Err(e) => push("media refs", false, e.to_string()),
        Ok(crate::media::MediaPolicy::None) => push(
            "media refs",
            true,
            "media storage disabled ([media].store_images = \"none\")".into(),
        ),
        Ok(crate::media::MediaPolicy::Separate) => {
            if let Some(index) = &index {
                let mut refs: std::collections::BTreeSet<String> = Default::default();
                let mut unreadable = 0;
                for e in index {
                    match crate::archive::read_shard(repo, &repo.root.join(&e.path)) {
                        Ok((records, _)) => {
                            for r in &records {
                                if let crate::model::Record::MediaRef(m) = r {
                                    refs.insert(m.id.clone());
                                }
                            }
                        }
                        Err(_) => unreadable += 1,
                    }
                }
                let media_index = crate::media::MediaIndex::load(
                    &crate::media::MediaPackWriter::index_path(repo),
                )?;
                let missing = refs
                    .iter()
                    .filter(|id| media_index.get(id).is_none())
                    .count();
                if refs.is_empty() && unreadable == 0 {
                    push("media refs", true, "no media references in shards".into());
                } else if missing == 0 {
                    push(
                        "media refs",
                        true,
                        format!("{} ref(s), all present in media index", refs.len()),
                    );
                } else {
                    push(
                        "media refs",
                        false,
                        format!(
                            "{missing} of {} media ref(s) missing from media.index.jsonl — \
                             image bytes were never archived or the packs were lost; \
                             run `atrain cursors reset` then `atrain stage` + `atrain seal` \
                             to re-archive them",
                            refs.len()
                        ),
                    );
                    warnings.push("dangling media refs: those images cannot be recovered".into());
                }
            }
        }
    }

    // Query DB staleness.
    if repo.query_db_path().exists() {
        let db = QueryDb::open(&repo.query_db_path())?;
        let c = db.counts()?;
        let indexed = index.as_ref().map(|v| v.len() as u64).unwrap_or(0);
        if c.shards < indexed {
            warnings.push(format!(
                "query db stale: {} of {indexed} shards applied",
                c.shards
            ));
        }
        push("query.db", true, format!("{} shards applied", c.shards));
    } else {
        push(
            "query.db",
            false,
            "missing (run `atrain query rebuild`)".into(),
        );
    }

    // Orphaned scan cursors: cursors.json tracks source files as scanned,
    // but nothing is staged and no shard is indexed — the archive output
    // was lost (or never written), so `seal` reports "nothing to seal"
    // until the cursors are reset and the sources are scanned again.
    let cursors = crate::staging::CursorState::load(repo)?;
    if !cursors.files.is_empty() {
        let staged = crate::staging::StagingStore::new(repo)?.stats()?;
        let indexed = index.as_ref().map(|v| v.len()).unwrap_or(0);
        if staged.sessions == 0 && indexed == 0 {
            push(
                "stage cursors",
                false,
                format!(
                    "{} file(s) tracked but nothing staged or sealed — \
                     delete {} and re-run `atrain stage`",
                    cursors.files.len(),
                    repo.staging_dir().join("cursors.json").display()
                ),
            );
        } else {
            push(
                "stage cursors",
                true,
                format!("{} file(s) tracked", cursors.files.len()),
            );
        }
    }

    // Stale locks.
    let locks_dir = atrain_dir.join("locks");
    if locks_dir.is_dir() {
        let locks: Vec<String> = std::fs::read_dir(&locks_dir)?
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        if locks.is_empty() {
            push("locks", true, "none held".into());
        } else {
            warnings.push(format!("lock files present (possibly stale): {locks:?}"));
        }
    }

    // Shard compactability investigation (doc/compact-plan.md D1): stats
    // only, never auto-compacts.
    let shards = index.as_ref().map(|entries| shard_stats(repo, entries));
    if let Some(stats) = &shards {
        push("shards", true, shard_check_detail(stats));
        if stats.recommend_compact {
            warnings.push(format!(
                "shard layout: {} shards, median {} compressed — consider `atrain compact`",
                stats.shard_count,
                mib(stats.median_compressed_bytes)
            ));
        }
    }

    // Unregistered committers: shard author hashes without a manifest entry.
    // This should never fire on a healthy repo; it is the safety net for the
    // committer dimension (only registered authors form breakdowns/filters).
    let shards_dir = repo.root.join("atrain").join("shards");
    if let Ok(entries) = std::fs::read_dir(&shards_dir) {
        let mut hashes: Vec<String> = entries
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .collect();
        hashes.sort();
        for h in hashes {
            if !repo
                .manifest
                .authors
                .iter()
                .any(|a| !a.hash.is_empty() && a.hash == h)
            {
                warnings.push(format!(
                    "unregistered committer {h} found in shards; run `atrain setup register` for their sources"
                ));
            }
        }
    }

    let failed = checks.iter().filter(|c| !c.ok).count();
    Ok(DoctorReport {
        ok: failed == 0,
        checks,
        warnings,
        shards,
    })
}

/// Prune the disposable local cache (`.atrain/cache`): removes every file,
/// never touches shards, catalogs, staging, or the query DB. Returns the
/// number of files removed and bytes freed.
pub fn prune_cache(repo: &crate::config::Repo) -> Result<(usize, u64)> {
    let cache = repo.atrain_dir().join("cache");
    if !cache.is_dir() {
        return Ok((0, 0));
    }
    let mut files = 0;
    let mut bytes = 0;
    for entry in std::fs::read_dir(&cache)? {
        let path = entry?.path();
        if path.is_file() {
            bytes += std::fs::metadata(&path)?.len();
            std::fs::remove_file(&path)?;
            files += 1;
        }
    }
    Ok((files, bytes))
}

/// Media/LFS state summary for the maintenance view.
#[derive(Debug, Clone, Serialize)]
pub struct MediaLfsState {
    pub media_dir_bytes: u64,
    pub media_index_entries: usize,
    pub lfs_installed: bool,
    pub lfs_tracking_ok: bool,
}

/// Report media pack sizes, media index size, and git-lfs state.
pub fn media_lfs_state(repo: &crate::config::Repo) -> Result<MediaLfsState> {
    let media_dir = repo.root.join(&repo.manifest.archive.media_dir);
    let mut media_dir_bytes = 0;
    if media_dir.is_dir() {
        let mut stack = vec![media_dir.clone()];
        while let Some(d) = stack.pop() {
            for entry in std::fs::read_dir(&d)? {
                let path = entry?.path();
                if path.is_dir() {
                    stack.push(path);
                } else if let Ok(m) = std::fs::metadata(&path) {
                    media_dir_bytes += m.len();
                }
            }
        }
    }
    let index_path = media_dir.join("media.index.jsonl");
    let media_index_entries = std::fs::read_to_string(&index_path)
        .map(|t| t.lines().filter(|l| !l.trim().is_empty()).count())
        .unwrap_or(0);

    // git-lfs installed?
    let lfs_installed = std::process::Command::new("git")
        .arg("lfs")
        .arg("version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    // .gitattributes tracks shard/media patterns?
    let attrs = std::fs::read_to_string(repo.root.join(".gitattributes")).unwrap_or_default();
    let lfs_tracking_ok = attrs.contains("filter=lfs");

    Ok(MediaLfsState {
        media_dir_bytes,
        media_index_entries,
        lfs_installed,
        lfs_tracking_ok,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_flags_missing_dirs_and_fixes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(dir.path()).unwrap();
        // No ensure_local_dirs, no .gitignore.
        let report = run(&repo, false).unwrap();
        assert!(!report.ok);
        assert!(report.checks.iter().any(|c| c.name == ".atrain/" && !c.ok));
        let report = run(&repo, true).unwrap();
        assert!(repo.atrain_dir().is_dir());
        assert!(report.checks.iter().all(|c| c.name != ".atrain/" || c.ok));
    }

    #[test]
    fn doctor_flags_orphaned_scan_cursors() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        // Cursors that track files while nothing is staged and no shard is
        // indexed: the archive output is gone, seal would find nothing.
        let cursors_path = repo.staging_dir().join("cursors.json");
        std::fs::write(
            &cursors_path,
            r#"{"files":{"/x/s.jsonl":{"size":1,"mtime_ns":1,"inode":1,"prefix_hash":"h","last_offset":1,"session_id":null,"last_seen":0}}}"#,
        )
        .unwrap();
        let report = run(&repo, false).unwrap();
        let c = report
            .checks
            .iter()
            .find(|c| c.name == "stage cursors")
            .unwrap();
        assert!(!c.ok, "{:?}", c);
        assert!(c.detail.contains("atrain stage"), "{:?}", c);
        // Without cursors the check is not reported at all.
        std::fs::remove_file(&cursors_path).unwrap();
        let report = run(&repo, false).unwrap();
        assert!(!report.checks.iter().any(|c| c.name == "stage cursors"));
    }

    #[test]
    fn prune_cache_only_touches_cache() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        let cache = repo.atrain_dir().join("cache");
        std::fs::write(cache.join("a.bin"), [0u8; 100]).unwrap();
        std::fs::write(cache.join("b.bin"), [0u8; 50]).unwrap();
        std::fs::create_dir_all(repo.shard_dir()).unwrap();
        std::fs::write(repo.shard_dir().join("keep.bin"), [1u8; 10]).unwrap();
        let (files, bytes) = prune_cache(&repo).unwrap();
        assert_eq!(files, 2);
        assert_eq!(bytes, 150);
        assert!(!cache.join("a.bin").exists());
        assert!(repo.shard_dir().join("keep.bin").exists());
        // Idempotent.
        let (files, bytes) = prune_cache(&repo).unwrap();
        assert_eq!((files, bytes), (0, 0));
    }

    #[test]
    fn doctor_flags_dangling_media_refs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();

        // Stage a session whose only body record is a media_ref, then seal.
        let sid = "eeeeeeee-0000-0000-0000-000000000000";
        let blob = [1u8, 2, 3, 4];
        let frag = crate::staging::SessionFragment {
            session_id: sid.into(),
            records: vec![
                crate::model::Record::Session(crate::model::SessionRecord {
                    v: crate::model::RECORD_VERSION,
                    id: sid.into(),
                    source_id: "src".into(),
                    source_kind: "pi".into(),
                    project_id: None,
                    external_id: None,
                    parent_session_id: None,
                    root_session_id: None,
                    title: Some("img session".into()),
                    cwd: Some("/home/dev/proj".into()),
                    agent: None,
                    model_provider: None,
                    model_id: None,
                    started_at: 1_793_109_792_000,
                    ended_at: Some(1_793_109_793_000),
                    tokens: None,
                    cost: None,
                    raw_path: None,
                    raw_hash: None,
                    metadata: serde_json::Map::new(),
                    extra: serde_json::Map::new(),
                }),
                crate::model::Record::MediaRef(crate::model::MediaRefRecord {
                    v: crate::model::RECORD_VERSION,
                    id: crate::ids::media_id(&blob),
                    media_type: "image/png".into(),
                    raw_size: blob.len() as u64,
                    metadata: serde_json::Map::new(),
                    extra: serde_json::Map::new(),
                }),
            ],
        };
        crate::staging::StagingStore::new(&repo)
            .unwrap()
            .write_fragment(&frag)
            .unwrap();
        crate::seal::seal_staged(&repo, None, false).unwrap();

        // The shard references a blob no pack holds: dangling.
        let report = run(&repo, false).unwrap();
        let c = report
            .checks
            .iter()
            .find(|c| c.name == "media refs")
            .unwrap();
        assert!(!c.ok, "{c:?}");
        assert!(c.detail.contains("missing from media.index.jsonl"), "{c:?}");

        // Archive the blob: the check goes quiet.
        let mut w =
            crate::media::MediaPackWriter::new(&repo, crate::media::MediaPolicy::Separate).unwrap();
        w.add_blob("image/png", &blob).unwrap();
        w.finish().unwrap();
        let report = run(&repo, false).unwrap();
        let c = report
            .checks
            .iter()
            .find(|c| c.name == "media refs")
            .unwrap();
        assert!(c.ok, "{c:?}");
        assert!(c.detail.contains("all present"), "{c:?}");
    }

    #[test]
    fn media_lfs_state_reads() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        let state = media_lfs_state(&repo).unwrap();
        assert_eq!(state.media_dir_bytes, 0);
        assert_eq!(state.media_index_entries, 0);
    }
}

#[cfg(test)]
mod shard_stats_tests {
    use super::*;

    fn index_entry(i: usize, bytes: u64) -> serde_json::Value {
        serde_json::json!({
            "shard_id": format!("shard-{i}"),
            "path": format!("atrain/shards/hash/2026/01/shard-{i}.jsonl.zst"),
            "record_codec": "jsonl",
            "compression": "zstd",
            "tool_version": "0.0.0",
            "created_at": 1793109792000i64,
            "source_kinds": ["pi"],
            "logical_sha256": "l",
            "file_sha256": "f",
            "bytes": bytes,
            "uncompressed_bytes": bytes * 4,
            "record_count": 1,
            "session_count": 1,
            "session_first_started_at": 0,
            "session_last_started_at": 0,
        })
    }

    fn test_repo(dir: &std::path::Path) -> crate::config::Repo {
        std::fs::create_dir_all(dir.join("atrain")).unwrap();
        std::fs::write(
            dir.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n\n[[authors]]\nname = \"Test Author\"\nemail = \"test@example.com\"\nhash = \"hash\"\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(dir).unwrap();
        repo.ensure_local_dirs().unwrap();
        repo
    }

    #[test]
    fn doctor_reports_shard_stats_and_orphans() {
        let dir = tempfile::tempdir().unwrap();
        let repo = test_repo(dir.path());
        let mut lines = Vec::new();
        for i in 0..3 {
            let e = index_entry(i, 512 * 1024);
            let full = dir.path().join(e["path"].as_str().unwrap());
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(&full, vec![0u8; 16]).unwrap();
            lines.push(e.to_string());
        }
        // An orphan shard file on disk that no catalog line references.
        let stray = dir
            .path()
            .join("atrain/shards/hash/2026/01/stray.jsonl.zst");
        std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
        std::fs::write(&stray, vec![0u8; 8]).unwrap();
        std::fs::write(repo.index_path(), lines.join("\n") + "\n").unwrap();

        let report = run(&repo, false).unwrap();
        let stats = report.shards.as_ref().unwrap();
        assert_eq!(stats.shard_count, 3);
        assert_eq!(stats.small_shards, 3);
        assert_eq!(stats.orphans, 1);
        assert!(!stats.recommend_compact);
        let c = report.checks.iter().find(|c| c.name == "shards").unwrap();
        assert!(c.ok, "{c:?}");
        assert!(c.detail.contains("1 orphan(s)"), "{c:?}");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }

    #[test]
    fn doctor_warns_about_unregistered_committer() {
        let dir = tempfile::tempdir().unwrap();
        let repo = test_repo(dir.path());
        // A shard directory whose author hash has no manifest entry: should
        // never happen on a healthy repo, but doctor must flag it.
        let stray = dir
            .path()
            .join("atrain/shards/deadbbee/2026/01/stray.jsonl.zst");
        std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
        std::fs::write(&stray, vec![0u8; 8]).unwrap();

        let report = run(&repo, false).unwrap();
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("unregistered committer deadbbee")),
            "{:?}",
            report.warnings
        );
    }

    #[test]
    fn doctor_recommends_compact_for_many_small_shards() {
        let dir = tempfile::tempdir().unwrap();
        let repo = test_repo(dir.path());
        // 33 indexed but absent shards: the "shard files" check fails, which
        // is fine — this test only cares about the shards investigation.
        let lines: Vec<String> = (0..33)
            .map(|i| index_entry(i, 256 * 1024).to_string())
            .collect();
        std::fs::write(repo.index_path(), lines.join("\n") + "\n").unwrap();

        let report = run(&repo, false).unwrap();
        let stats = report.shards.unwrap();
        assert_eq!(stats.shard_count, 33);
        assert!(stats.recommend_compact);
        let c = report.checks.iter().find(|c| c.name == "shards").unwrap();
        assert!(c.detail.contains("consider `atrain compact`"), "{c:?}");
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("consider `atrain compact`")),
            "{:?}",
            report.warnings
        );
    }
}
