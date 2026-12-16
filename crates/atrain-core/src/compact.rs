//! Shard consolidation (doc/compact-plan.md phase D2): merge every indexed
//! shard into one big shard, rewrite both catalogs, delete the old shard
//! files, and rebuild the query DB.
//!
//! Session logical content is copied verbatim (canonical lines), so session
//! hashes are unchanged by a compaction. The merge streams the old shards
//! through a single incremental zstd encoder (verified 2026-12-16 that
//! `zstd::Encoder` supports incremental writes with the archive's checksum
//! and long-distance-matching parameters).

use std::io::Write;
use std::path::PathBuf;

use serde::Serialize;

use crate::archive::decompress_shard;
use crate::canonical::{canonical_line, file_hash};
use crate::catalog::{SessionCatalogEntry, ShardIndexEntry, read_entries};
use crate::config::Repo;
use crate::error::{Error, Result};
use crate::git::LockGuard;
use crate::ids;
use crate::model::{RECORD_VERSION, Record, ShardFooter, ShardHeader};
use crate::query::QueryDb;
use crate::util::{epoch_ms_to_rfc3339, now_epoch_ms};

/// One session's record run, kept as verbatim canonical lines.
struct Run {
    started_at: i64,
    lines: Vec<String>,
}

/// Outcome of a compaction run; also the `--json` data payload.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CompactReport {
    pub dry_run: bool,
    pub shards_before: usize,
    pub shards_after: usize,
    pub sessions: usize,
    pub compressed_before: u64,
    pub uncompressed_before: u64,
    pub compressed_after: u64,
    pub uncompressed_after: u64,
    pub ratio_before: f64,
    pub ratio_after: f64,
    /// Empty when there was nothing to compact.
    pub new_shard_id: String,
    pub removed_shards: usize,
    pub orphans_removed: usize,
}

fn ratio(uncompressed: u64, compressed: u64) -> f64 {
    if compressed == 0 {
        0.0
    } else {
        uncompressed as f64 / compressed as f64
    }
}

/// Shard files on disk that no catalog line references.
fn orphan_shards(repo: &Repo, referenced: &std::collections::HashSet<String>) -> Vec<PathBuf> {
    let mut orphans = Vec::new();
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
            if !referenced.contains(&rel) {
                orphans.push(path);
            }
        }
    }
    orphans.sort();
    orphans
}

/// Atomic catalog write: temp file + fsync + rename.
fn write_lines_atomic(path: &std::path::Path, lines: &[String]) -> Result<()> {
    let tmp = path.with_extension(format!("jsonl.tmp{}", std::process::id()));
    let mut f = std::fs::File::create(&tmp)?;
    for l in lines {
        writeln!(f, "{l}")?;
    }
    f.sync_all()?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Merge every indexed shard into one. `dry_run` computes and reports the
/// plan (including the real compressed size) without writing anything.
pub fn compact(repo: &Repo, author_hash: &str, dry_run: bool) -> Result<CompactReport> {
    let _guard = LockGuard::acquire(repo)?;
    let index = read_entries::<ShardIndexEntry>(&repo.index_path())?;
    let mut candidates: Vec<ShardIndexEntry> = index
        .iter()
        .filter(|e| repo.root.join(&e.path).is_file())
        .cloned()
        .collect();
    candidates.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.shard_id.cmp(&b.shard_id))
    });

    let referenced: std::collections::HashSet<String> =
        index.iter().map(|e| e.path.clone()).collect();
    let orphans = orphan_shards(repo, &referenced);

    let compressed_before: u64 = candidates.iter().map(|e| e.bytes).sum();
    let uncompressed_before: u64 = candidates.iter().map(|e| e.uncompressed_bytes).sum();

    // Nothing to merge: still GC orphans, then report a no-op.
    if candidates.len() <= 1 {
        let mut removed = 0;
        if !dry_run {
            for p in &orphans {
                std::fs::remove_file(p)?;
                removed += 1;
            }
        }
        return Ok(CompactReport {
            dry_run,
            shards_before: candidates.len(),
            shards_after: candidates.len(),
            sessions: 0,
            compressed_before,
            uncompressed_before,
            compressed_after: compressed_before,
            uncompressed_after: uncompressed_before,
            ratio_before: ratio(uncompressed_before, compressed_before),
            ratio_after: ratio(uncompressed_before, compressed_before),
            new_shard_id: String::new(),
            removed_shards: 0,
            orphans_removed: if dry_run { 0 } else { removed },
        });
    }

    // Collect session runs (verbatim lines) from every old shard.
    let mut runs: std::collections::HashMap<String, Run> = Default::default();
    let mut source_kinds: Vec<String> = Vec::new();
    for entry in &candidates {
        let compressed = std::fs::read(repo.root.join(&entry.path))?;
        let raw = decompress_shard(&compressed)?;
        let text = String::from_utf8(raw).map_err(|e| {
            Error::Integrity(format!("shard {} is not valid UTF-8: {e}", entry.path))
        })?;
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.len() < 2 {
            return Err(Error::Integrity(format!(
                "shard {} has no records between header and footer",
                entry.path
            )));
        }
        match serde_json::from_str::<Record>(lines[0])? {
            Record::ShardHeader(_) => {}
            _ => {
                return Err(Error::Integrity(format!(
                    "shard {} does not start with a session header",
                    entry.path
                )));
            }
        }
        match serde_json::from_str::<Record>(lines[lines.len() - 1])? {
            Record::ShardFooter(_) => {}
            _ => {
                return Err(Error::Integrity(format!(
                    "shard {} does not end with a footer",
                    entry.path
                )));
            }
        }
        let mut current: Option<String> = None;
        for line in &lines[1..lines.len() - 1] {
            let record = serde_json::from_str::<Record>(line).map_err(|e| {
                Error::Integrity(format!("shard {} has an unreadable line: {e}", entry.path))
            })?;
            match record {
                Record::Session(s) => {
                    let id = s.id.clone();
                    let run = runs.entry(id.clone()).or_insert_with(|| Run {
                        started_at: s.started_at,
                        lines: Vec::new(),
                    });
                    if run.started_at != s.started_at {
                        return Err(Error::Integrity(format!(
                            "session {} appears in multiple shards with different metadata",
                            id
                        )));
                    }
                    if !source_kinds.contains(&s.source_kind) {
                        source_kinds.push(s.source_kind.clone());
                    }
                    run.lines.push(line.to_string());
                    current = Some(id);
                }
                _ => {
                    let key = current.as_ref().ok_or_else(|| {
                        Error::Integrity(format!(
                            "shard {} has a record before any session record",
                            entry.path
                        ))
                    })?;
                    runs.get_mut(key)
                        .expect("run key just inserted")
                        .lines
                        .push(line.to_string());
                }
            }
        }
    }

    // Order sessions by (started_at, id) like seal does.
    let mut ordered: Vec<(String, Run)> = runs.into_iter().collect();
    ordered.sort_by(|a, b| {
        a.1.started_at
            .cmp(&b.1.started_at)
            .then_with(|| a.0.cmp(&b.0))
    });

    let created_at = now_epoch_ms();
    let new_shard_id = {
        let mut specs: Vec<(String, String)> = Vec::new();
        for (id, run) in &ordered {
            let mut bytes = Vec::new();
            for l in &run.lines {
                bytes.extend_from_slice(l.as_bytes());
                bytes.push(b'\n');
            }
            specs.push((id.clone(), file_hash(&bytes)));
        }
        ids::shard_id(author_hash, &specs).to_string()
    };

    let header = Record::ShardHeader(ShardHeader {
        v: RECORD_VERSION,
        shard_id: new_shard_id.clone(),
        record_codec: "jsonl".into(),
        compression: "zstd".into(),
        dict_version: None,
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        created_at,
        source_kinds,
        metadata: serde_json::Map::new(),
        extra: serde_json::Map::new(),
    });
    let mut header_bytes: Vec<u8> = canonical_line(&header)?.into_bytes();
    header_bytes.push(b'\n');
    let mut body: Vec<u8> = Vec::new();
    let mut body_lines = 0u64;
    for (_, run) in &ordered {
        for l in &run.lines {
            body.extend_from_slice(l.as_bytes());
            body.push(b'\n');
            body_lines += 1;
        }
    }
    let logical = file_hash(&[header_bytes.as_slice(), body.as_slice()].concat());
    let footer = Record::ShardFooter(ShardFooter {
        v: RECORD_VERSION,
        record_count: 1 + body_lines + 1,
        session_count: ordered.len() as u64,
        logical_sha256: logical.clone(),
        created_at,
        metadata: serde_json::Map::new(),
        extra: serde_json::Map::new(),
    });
    let mut footer_bytes: Vec<u8> = canonical_line(&footer)?.into_bytes();
    footer_bytes.push(b'\n');
    let uncompressed_after =
        header_bytes.len() as u64 + body.len() as u64 + footer_bytes.len() as u64;

    // Compress with a single incremental encoder.
    let mut target_dir = repo.shard_dir().join(author_hash);
    let ym = epoch_ms_to_rfc3339(created_at)?;
    let date = &ym[..10];
    let mut parts = date.split('-');
    let year = parts.next().unwrap_or("0000");
    let month = parts.nth(1).unwrap_or("00");
    target_dir = target_dir.join(year).join(month);
    let filename = format!("{new_shard_id}.jsonl.zst");
    let final_path = target_dir.join(&filename);

    let compressed: Vec<u8>;
    if dry_run {
        let mut out: Vec<u8> = Vec::new();
        {
            let mut enc = zstd::Encoder::new(&mut out, repo.manifest.archive.zstd_level as i32)?;
            enc.set_parameter(zstd::zstd_safe::CParameter::ChecksumFlag(true))?;
            let _ = enc.set_parameter(zstd::zstd_safe::CParameter::EnableLongDistanceMatching(
                true,
            ));
            enc.write_all(&header_bytes)?;
            enc.write_all(&body)?;
            enc.write_all(&footer_bytes)?;
            enc.finish()?;
        }
        compressed = out;
    } else {
        if final_path.exists() {
            return Err(Error::Integrity(format!(
                "shard path already exists, refusing to overwrite: {}",
                final_path.display()
            )));
        }
        std::fs::create_dir_all(&target_dir)?;
        let tmp_path = target_dir.join(format!(
            "{new_shard_id}.jsonl.zst.tmp{}",
            std::process::id()
        ));
        {
            let mut f = std::fs::File::create(&tmp_path)?;
            let mut enc = zstd::Encoder::new(&mut f, repo.manifest.archive.zstd_level as i32)?;
            enc.set_parameter(zstd::zstd_safe::CParameter::ChecksumFlag(true))?;
            let _ = enc.set_parameter(zstd::zstd_safe::CParameter::EnableLongDistanceMatching(
                true,
            ));
            enc.write_all(&header_bytes)?;
            enc.write_all(&body)?;
            enc.write_all(&footer_bytes)?;
            enc.finish()?;
            f.sync_all()?;
        }
        // Verify by reading back before making the shard visible.
        let read_back = std::fs::read(&tmp_path)?;
        decompress_shard(&read_back)?;
        std::fs::rename(&tmp_path, &final_path)?;
        compressed = read_back;
    }
    let compressed_after = compressed.len() as u64;

    if !dry_run {
        // Catalogs first, then remove the old shards (an interruption in
        // between leaves orphans the next run cleans up).
        let rel = match final_path.strip_prefix(&repo.root) {
            Ok(p) => p.to_string_lossy().replace('\\', "/"),
            Err(_) => {
                return Err(Error::Config(format!(
                    "shard path {} is not under repo root",
                    final_path.display()
                )));
            }
        };
        let started: Vec<i64> = ordered.iter().map(|(_, r)| r.started_at).collect();
        // Union of the old shards' source kinds for the catalog line.
        let mut catalog_kinds: Vec<String> = Vec::new();
        for entry in &candidates {
            for k in &entry.source_kinds {
                if !catalog_kinds.contains(k) {
                    catalog_kinds.push(k.clone());
                }
            }
        }
        let index_entry = ShardIndexEntry {
            shard_id: new_shard_id.clone(),
            path: rel,
            record_codec: "jsonl".into(),
            compression: "zstd".into(),
            dict_version: None,
            tool_version: env!("CARGO_PKG_VERSION").to_string(),
            created_at,
            source_kinds: catalog_kinds,
            logical_sha256: logical.clone(),
            file_sha256: file_hash(&compressed),
            bytes: compressed_after,
            uncompressed_bytes: uncompressed_after,
            record_count: 1 + body_lines + 1,
            session_count: ordered.len() as u64,
            session_first_started_at: *started.iter().min().unwrap_or(&created_at),
            session_last_started_at: *started.iter().max().unwrap_or(&created_at),
        };
        write_lines_atomic(&repo.index_path(), &[serde_json::to_string(&index_entry)?])?;

        let mut sessions = read_entries::<SessionCatalogEntry>(&repo.sessions_path())?;
        for s in &mut sessions {
            s.shard = index_entry.path.clone();
            s.shard_id = new_shard_id.clone();
        }
        let session_lines: Vec<String> = sessions
            .iter()
            .map(|s| serde_json::to_string(s))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        write_lines_atomic(&repo.sessions_path(), &session_lines)?;

        for entry in &candidates {
            std::fs::remove_file(repo.root.join(&entry.path))?;
        }
        for p in &orphans {
            std::fs::remove_file(p)?;
        }
        QueryDb::rebuild(repo)?;
    }

    Ok(CompactReport {
        dry_run,
        shards_before: candidates.len(),
        shards_after: if dry_run { 0 } else { 1 },
        sessions: ordered.len(),
        compressed_before,
        uncompressed_before,
        compressed_after,
        uncompressed_after,
        ratio_before: ratio(uncompressed_before, compressed_before),
        ratio_after: ratio(uncompressed_after, compressed_after),
        new_shard_id,
        removed_shards: if dry_run { 0 } else { candidates.len() },
        orphans_removed: if dry_run { 0 } else { orphans.len() },
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{read_shard, write_shard};
    use crate::canonical::session_hash;
    use crate::catalog::SessionCatalogEntry;
    use crate::model::SessionRecord;
    use crate::staging::SessionFragment;
    use serde_json::Map;

    fn fragment(id: &str, started: i64) -> SessionFragment {
        SessionFragment {
            session_id: id.into(),
            records: vec![Record::Session(SessionRecord {
                v: RECORD_VERSION,
                id: id.into(),
                source_id: "src".into(),
                source_kind: "pi".into(),
                project_id: None,
                external_id: None,
                parent_session_id: None,
                root_session_id: None,
                title: None,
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
            })],
        }
    }

    fn test_repo(dir: &std::path::Path) -> Repo {
        std::fs::create_dir_all(dir.join("atrain")).unwrap();
        std::fs::write(
            dir.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(dir).unwrap();
        repo.ensure_local_dirs().unwrap();
        repo
    }

    /// Seal `n_shards` shards of 2 sessions each and append both catalogs.
    fn seed(repo: &Repo, n_shards: usize) -> Vec<Vec<SessionFragment>> {
        let mut all = Vec::new();
        for i in 0..n_shards {
            let frags = vec![
                fragment(&format!("s{i}a"), 1000 + i as i64),
                fragment(&format!("s{i}b"), 2000 + i as i64),
            ];
            let written = write_shard(repo, "deadbeef", &frags).unwrap();
            let entry = ShardIndexEntry::from_written(&written[0]);
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(repo.index_path())
                .unwrap();
            writeln!(f, "{}", serde_json::to_string(&entry).unwrap()).unwrap();
            let sessions = SessionCatalogEntry::from_shard(&written[0], &frags, &[]).unwrap();
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(repo.sessions_path())
                .unwrap();
            for s in &sessions {
                writeln!(f, "{}", serde_json::to_string(s).unwrap()).unwrap();
            }
            all.push(frags);
        }
        all
    }

    fn shard_files(dir: &std::path::Path) -> usize {
        let mut count = 0;
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            if let Ok(rd) = std::fs::read_dir(d) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        stack.push(p);
                    } else if p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(".jsonl.zst"))
                    {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    #[test]
    fn compact_merges_shards_preserving_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let repo = test_repo(dir.path());
        let seeded = seed(&repo, 3);
        assert_eq!(shard_files(&repo.shard_dir()), 3);

        let report = compact(&repo, "deadbeef", false).unwrap();
        assert_eq!(report.shards_before, 3);
        assert_eq!(report.shards_after, 1);
        assert_eq!(report.sessions, 6);
        assert!(!report.new_shard_id.is_empty());
        assert!(report.ratio_after >= report.ratio_before);

        // Exactly one shard file remains, old ones are gone.
        assert_eq!(shard_files(&repo.shard_dir()), 1);

        // Catalogs: one index entry, all sessions remapped to it.
        let index = read_entries::<ShardIndexEntry>(&repo.index_path()).unwrap();
        assert_eq!(index.len(), 1);
        assert_eq!(index[0].session_count, 6);
        assert_eq!(index[0].shard_id, report.new_shard_id);
        let sessions = read_entries::<SessionCatalogEntry>(&repo.sessions_path()).unwrap();
        assert_eq!(sessions.len(), 6);
        assert!(
            sessions
                .iter()
                .all(|s| s.shard_id == report.new_shard_id && s.shard == index[0].path)
        );

        // The merged shard reads back; every session hash is unchanged.
        let (records, _w) = read_shard(&repo, &repo.root.join(&index[0].path)).unwrap();
        let mut runs: Vec<Vec<&Record>> = Vec::new();
        for r in &records {
            match r {
                Record::Session(_) => runs.push(vec![r]),
                Record::ShardHeader(_) | Record::ShardFooter(_) => {}
                _ => runs.last_mut().unwrap().push(r),
            }
        }
        assert_eq!(runs.len(), 6);
        let mut expected: Vec<String> = Vec::new();
        for frags in &seeded {
            for f in frags {
                expected.push(session_hash(&f.records).unwrap());
            }
        }
        let mut actual: Vec<String> = Vec::new();
        for run in &runs {
            let recs: Vec<Record> = run.iter().map(|r| (*r).clone()).collect();
            actual.push(session_hash(&recs).unwrap());
        }
        expected.sort();
        actual.sort();
        assert_eq!(expected, actual);

        // Query DB still rebuilds from the merged shard.
        QueryDb::rebuild(&repo).unwrap();
    }

    #[test]
    fn compact_dry_run_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let repo = test_repo(dir.path());
        seed(&repo, 2);
        let report = compact(&repo, "deadbeef", true).unwrap();
        assert!(report.dry_run);
        assert_eq!(report.shards_before, 2);
        assert!(!report.new_shard_id.is_empty());
        assert_eq!(shard_files(&repo.shard_dir()), 2);
        let index = read_entries::<ShardIndexEntry>(&repo.index_path()).unwrap();
        assert_eq!(index.len(), 2);
    }

    #[test]
    fn compact_removes_orphan_shards() {
        let dir = tempfile::tempdir().unwrap();
        let repo = test_repo(dir.path());
        seed(&repo, 2);
        let stray = repo
            .shard_dir()
            .join("deadbeef")
            .join("2026")
            .join("01")
            .join("stray.jsonl.zst");
        std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
        std::fs::write(&stray, b"not-a-shard").unwrap();
        let report = compact(&repo, "deadbeef", false).unwrap();
        assert_eq!(report.orphans_removed, 1);
        assert!(!stray.exists());
        assert_eq!(shard_files(&repo.shard_dir()), 1);
    }

    #[test]
    fn compact_single_shard_is_noop() {
        let dir = tempfile::tempdir().unwrap();
        let repo = test_repo(dir.path());
        seed(&repo, 1);
        let report = compact(&repo, "deadbeef", false).unwrap();
        assert_eq!(report.shards_before, 1);
        assert_eq!(report.shards_after, 1);
        assert!(report.new_shard_id.is_empty());
        assert_eq!(shard_files(&repo.shard_dir()), 1);
    }
}
