//! Seal policy: shard accumulation planning (doc/plan.md section 8.6).
//!
//! Staging accumulates complete sessions across scans. Sealing groups whole
//! sessions into shards:
//!
//! - sessions are ordered by `(started_at, session_id)`;
//! - a shard accumulates sessions until the next session would exceed the
//!   uncompressed trigger (default 256 MiB) — then the current shard is
//!   sealed and a new one starts;
//! - a session is **never split** across shards; a session larger than the
//!   trigger alone gets a dedicated shard (reported as oversized);
//! - the compressed-size hard caps are enforced by the shard writer (P1-5),
//!   which splits and retries or refuses with `Error::SealAborted`.

use serde::Serialize;

use crate::archive;
use crate::catalog::{self, SessionCatalogEntry, ShardIndexEntry};
use crate::config::{Repo, SealSection};
use crate::staging::{CursorState, SessionFragment, StagingStore};

/// One planned shard: the whole-session fragments it will contain, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedShard {
    pub fragments: Vec<SessionFragment>,
    /// Total uncompressed canonical bytes.
    pub uncompressed_bytes: u64,
    /// True when a single session exceeded the trigger on its own.
    pub contains_oversized_session: bool,
}

/// Plan how staged fragments batch into shards.
///
/// `max_sessions` optionally caps how many sessions are sealed in this run
/// (the remainder stay staged); `None` seals everything.
pub fn plan_shards(
    fragments: &[SessionFragment],
    policy: &SealSection,
    max_sessions: Option<usize>,
) -> Vec<PlannedShard> {
    let trigger = policy.shard_target_uncompressed_bytes;

    // Deterministic order regardless of input order.
    let mut ordered: Vec<&SessionFragment> = fragments.iter().collect();
    ordered.sort_by(|a, b| {
        let ka = started_at(a);
        let kb = started_at(b);
        ka.cmp(&kb).then_with(|| a.session_id.cmp(&b.session_id))
    });

    let mut shards: Vec<PlannedShard> = Vec::new();
    let mut current: Vec<SessionFragment> = Vec::new();
    let mut current_bytes = 0u64;

    let selected: Vec<&SessionFragment> = match max_sessions {
        Some(max) => ordered.into_iter().take(max).collect(),
        None => ordered,
    };

    for frag in selected {
        let size = fragment_bytes(frag);
        let oversized = size > trigger;

        if !current.is_empty() && current_bytes.saturating_add(size) > trigger {
            // Boundary: seal the current shard, start a new one.
            shards.push(PlannedShard {
                fragments: std::mem::take(&mut current),
                uncompressed_bytes: current_bytes,
                contains_oversized_session: false,
            });
            current_bytes = 0;
        }

        let oversized_in_shard = oversized && current.is_empty();
        current.push(frag.clone());
        current_bytes = current_bytes.saturating_add(size);

        if oversized_in_shard {
            // Dedicated shard for the oversized session; it cannot grow.
            shards.push(PlannedShard {
                fragments: std::mem::take(&mut current),
                uncompressed_bytes: current_bytes,
                contains_oversized_session: true,
            });
            current_bytes = 0;
        }
    }

    if !current.is_empty() {
        shards.push(PlannedShard {
            fragments: current,
            uncompressed_bytes: current_bytes,
            contains_oversized_session: false,
        });
    }
    shards
}

fn started_at(f: &SessionFragment) -> i64 {
    f.records
        .first()
        .and_then(|r| match r {
            crate::model::Record::Session(s) => Some(s.started_at),
            _ => None,
        })
        .unwrap_or(0)
}

fn fragment_bytes(f: &SessionFragment) -> u64 {
    f.canonical_bytes().map(|b| b.len() as u64).unwrap_or(0)
}

/// Outcome of a `seal` run: shards written, catalog lines appended, staging
/// fragments removed. On any failure nothing is appended and temp shards are
/// discarded (the shard writer handles that).
#[derive(Debug, Clone, Default, Serialize)]
pub struct SealReport {
    pub shards: Vec<archive::WrittenShard>,
    pub sessions_sealed: u64,
    pub uncompressed_bytes: u64,
    pub compressed_bytes: u64,
    pub dry_run: bool,
    /// Staged sessions dropped because a byte-identical session is already
    /// archived (e.g. after `cursors reset` re-staged sealed sessions).
    pub duplicate_sessions: u64,
}

/// Seal staged sessions into shards, append catalog lines, and remove the
/// sealed fragments. `max_sessions` caps how many sessions this run seals.
/// `dry_run` plans only and writes nothing.
pub fn seal_staged(
    repo: &Repo,
    max_sessions: Option<usize>,
    dry_run: bool,
) -> crate::Result<SealReport> {
    seal_staged_with_progress(repo, max_sessions, dry_run, None, None)
}

/// Like [`seal_staged`], but reports progress per planned shard to `sink`.
/// When `author` is `Some`, that committer hash prefixes the shards instead
/// of the repo's active committer (the current git user).
pub fn seal_staged_with_progress(
    repo: &Repo,
    max_sessions: Option<usize>,
    dry_run: bool,
    mut sink: Option<&mut dyn crate::progress::ProgressSink>,
    author: Option<&str>,
) -> crate::Result<SealReport> {
    let store = StagingStore::new(repo)?;
    let fragments = store.list_fragments()?;
    if fragments.is_empty() {
        return Ok(SealReport::default());
    }
    // Sessions already archived byte-identically — typically after a
    // `cursors reset` re-staged everything — are dropped instead of sealed:
    // sealing identical content again would collide with the shard that
    // already holds it (and duplicate catalog/query rows for nothing).
    let archived =
        catalog::read_entries::<SessionCatalogEntry>(&repo.sessions_path()).unwrap_or_default();
    let mut duplicates: Vec<SessionFragment> = Vec::new();
    let mut fresh: Vec<SessionFragment> = Vec::new();
    for frag in fragments {
        let hash = frag.hash()?;
        if archived
            .iter()
            .any(|e| e.session_id == frag.session_id && e.session_hash == hash)
        {
            duplicates.push(frag);
        } else {
            fresh.push(frag);
        }
    }
    let mut report = SealReport {
        duplicate_sessions: duplicates.len() as u64,
        ..SealReport::default()
    };
    if fresh.is_empty() {
        if !dry_run {
            drop_duplicates(repo, &store, &duplicates)?;
        }
        report.dry_run = dry_run;
        return Ok(report);
    }
    let planned = plan_shards(&fresh, &repo.manifest.seal, max_sessions);
    if dry_run {
        report.dry_run = true;
        for shard in &planned {
            report.sessions_sealed += shard.fragments.len() as u64;
            report.uncompressed_bytes += shard.uncompressed_bytes;
        }
        report.shards = planned
            .iter()
            .enumerate()
            .map(|(i, s)| archive::WrittenShard {
                shard_id: format!("<planned-{:04}>", i + 1),
                path: String::new(),
                record_codec: repo.manifest.archive.record_codec.clone(),
                compression: repo.manifest.archive.compression.clone(),
                dict_version: None,
                tool_version: env!("CARGO_PKG_VERSION").to_string(),
                created_at: 0,
                source_kinds: Vec::new(),
                logical_sha256: String::new(),
                file_sha256: String::new(),
                bytes: 0,
                uncompressed_bytes: s.uncompressed_bytes,
                record_count: s.fragments.iter().map(|f| f.record_count() as u64).sum(),
                session_count: s.fragments.len() as u64,
                session_ids: s.fragments.iter().map(|f| f.session_id.clone()).collect(),
                session_first_started_at: 0,
                session_last_started_at: 0,
            })
            .collect();
        return Ok(report);
    }

    let author_hash = author
        .map(str::to_string)
        .unwrap_or_else(|| repo.author_hash_for_committer());
    // (session id, records sealed) — after the shards are written the scan
    // cursors learn how much of each source file is archived, so the next
    // scan of a grown file stages only the incremental records.
    let mut sealed: Vec<(String, usize)> = Vec::new();
    let total = planned.len() as u64;
    for (idx, shard) in planned.iter().enumerate() {
        if let Some(sink) = sink.as_deref_mut() {
            sink.report(&crate::progress::Progress {
                op: "seal",
                item: format!("{} session(s)", shard.fragments.len()),
                done: idx as u64 + 1,
                total: Some(total),
            });
        }
        // write_shard may split further on the compressed hard cap.
        let written = archive::write_shard(repo, &author_hash, &shard.fragments)?;
        for w in &written {
            // Session catalog lines for the sessions in this written shard.
            let frag_subset: Vec<SessionFragment> = shard
                .fragments
                .iter()
                .filter(|f| w.session_ids.contains(&f.session_id))
                .cloned()
                .collect();
            let session_entries = SessionCatalogEntry::from_shard(w, &frag_subset, &[])?;
            catalog::append_entries(&repo.index_path(), &[ShardIndexEntry::from_written(w)])?;
            catalog::append_entries(&repo.sessions_path(), &session_entries)?;
            for f in &frag_subset {
                store.remove_fragment(&f.session_id)?;
                sealed.push((f.session_id.clone(), f.record_count()));
            }
            report.sessions_sealed += w.session_count;
            report.uncompressed_bytes += w.uncompressed_bytes;
            report.compressed_bytes += w.bytes;
            report.shards.push(w.clone());
        }
    }
    // Byte-identical duplicates never reached a shard: drop them from
    // staging and let the cursors remember they are already archived.
    drop_duplicates(repo, &store, &duplicates)?;
    mark_archived(repo, &sealed)?;
    Ok(report)
}

/// Remove duplicate staged fragments and record them as archived so the
/// cursors do not stage them again on the next scan.
fn drop_duplicates(
    repo: &Repo,
    store: &StagingStore,
    duplicates: &[SessionFragment],
) -> crate::Result<()> {
    if duplicates.is_empty() {
        return Ok(());
    }
    let mut sealed = Vec::with_capacity(duplicates.len());
    for frag in duplicates {
        store.remove_fragment(&frag.session_id)?;
        sealed.push((frag.session_id.clone(), frag.record_count()));
    }
    mark_archived(repo, &sealed)?;
    Ok(())
}

/// Fold the just-sealed records into the scan cursors: each file's cursor
/// tracks how many of its session's records (after the leading session
/// record) already live in shards, which is what lets a later scan stage
/// only the incremental part of a grown file. Files without a cursor simply
/// stage everything again on their next scan — duplicating is safe, losing
/// records is not.
fn mark_archived(repo: &Repo, sealed: &[(String, usize)]) -> crate::Result<()> {
    if sealed.is_empty() {
        return Ok(());
    }
    let mut cursors = CursorState::load(repo)?;
    let mut changed = false;
    for cursor in cursors.files.values_mut() {
        let Some(sid) = cursor.session_id.as_deref() else {
            continue;
        };
        if let Some((_, count)) = sealed.iter().find(|(id, _)| id == sid) {
            cursor.archived_records += count.saturating_sub(1) as u64;
            changed = true;
        }
    }
    if changed {
        cursors.save(repo)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RECORD_VERSION, Record, SessionRecord};
    use crate::staging::FileCursor;
    use serde_json::Map;

    fn fragment(id: &str, started: i64, payload_bytes: usize) -> SessionFragment {
        let mut records = vec![Record::Session(SessionRecord {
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
        })];
        if payload_bytes > 0 {
            // Pad with a message whose text is ~payload_bytes.
            records.push(Record::Message(crate::model::MessageRecord {
                v: RECORD_VERSION,
                id: format!("{id}-m"),
                session_id: id.into(),
                external_id: None,
                seq: 0,
                parent_id: None,
                role: "user".into(),
                timestamp: started,
                model_provider: None,
                model_id: None,
                stop_reason: None,
                duration_ms: None,
                tokens: None,
                cost: None,
                response_id: None,
                metadata: Map::new(),
                extra: {
                    let mut m = Map::new();
                    m.insert(
                        "pad".into(),
                        serde_json::Value::String("x".repeat(payload_bytes)),
                    );
                    m
                },
            }));
        }
        SessionFragment {
            session_id: id.into(),
            records,
        }
    }

    #[test]
    fn resealing_identical_content_is_skipped_not_fatal() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();
        let store = StagingStore::new(&repo).unwrap();
        let frag = fragment("dup-1", 1_761_984_000_000, 64);
        store.write_fragment(&frag).unwrap();

        let r1 = seal_staged(&repo, None, false).unwrap();
        assert_eq!(r1.sessions_sealed, 1, "{r1:?}");
        assert_eq!(r1.duplicate_sessions, 0);

        // Re-stage the identical content (what `cursors reset` + a re-scan
        // produces for an unchanged session): it must be skipped instead of
        // colliding with the shard that already holds it.
        store.write_fragment(&frag).unwrap();
        let r2 = seal_staged(&repo, None, false).unwrap();
        assert_eq!(r2.sessions_sealed, 0, "{r2:?}");
        assert_eq!(r2.duplicate_sessions, 1, "{r2:?}");
        assert!(store.list_fragments().unwrap().is_empty());

        // A source cursor for the session learns it is archived, even
        // though no shard was written this time.
        let mut cursors = CursorState::load(&repo).unwrap();
        cursors.files.insert(
            "/src/dup.jsonl".into(),
            FileCursor {
                size: 1,
                mtime_ns: 1,
                inode: 1,
                prefix_hash: "h".into(),
                last_offset: 1,
                session_id: Some("dup-1".into()),
                last_seen: 0,
                archived_records: 0,
            },
        );
        cursors.save(&repo).unwrap();
        store.write_fragment(&frag).unwrap();
        let r3 = seal_staged(&repo, None, false).unwrap();
        assert_eq!(r3.duplicate_sessions, 1, "{r3:?}");
        let cursors = CursorState::load(&repo).unwrap();
        assert!(
            cursors.files["/src/dup.jsonl"].archived_records > 0,
            "duplicate seal must still mark the session archived"
        );
    }

    fn tiny_policy(trigger: u64) -> SealSection {
        SealSection {
            shard_target_uncompressed_bytes: trigger,
            ..SealSection::default()
        }
    }

    #[test]
    fn many_small_sessions_batch_into_one_shard() {
        let frags: Vec<SessionFragment> = (0..10)
            .map(|i| fragment(&format!("s{i:02}"), i, 10))
            .collect();
        let shards = plan_shards(&frags, &tiny_policy(1_000_000), None);
        assert_eq!(
            shards.len(),
            1,
            "small sessions must batch, not one-shard-per-session"
        );
        assert_eq!(shards[0].fragments.len(), 10);
        assert!(!shards[0].contains_oversized_session);
    }

    #[test]
    fn boundary_starts_a_new_shard_and_never_splits() {
        // Trigger 1000 bytes; each fragment ~1 KB.
        let frags = vec![
            fragment("a", 1, 900),
            fragment("b", 2, 900),
            fragment("c", 3, 900),
        ];
        let shards = plan_shards(&frags, &tiny_policy(1000), None);
        assert!(shards.len() >= 2);
        // No session split: every fragment appears exactly once, whole.
        let mut seen = Vec::new();
        for s in &shards {
            for f in &s.fragments {
                seen.push(f.session_id.clone());
            }
        }
        seen.sort();
        assert_eq!(seen, vec!["a", "b", "c"]);
        // Each shard's byte sum is at or above trigger except the last, or
        // contains a single oversized session.
        for (i, s) in shards.iter().enumerate() {
            if s.contains_oversized_session {
                assert_eq!(s.fragments.len(), 1);
            } else if i + 1 < shards.len() {
                assert!(s.uncompressed_bytes > 1000);
            }
        }
    }

    #[test]
    fn oversized_session_gets_dedicated_shard() {
        let frags = vec![
            fragment("small1", 1, 10),
            fragment("huge", 2, 5000),
            fragment("small2", 3, 10),
        ];
        let shards = plan_shards(&frags, &tiny_policy(1000), None);
        let huge_shard = shards
            .iter()
            .find(|s| s.fragments.iter().any(|f| f.session_id == "huge"))
            .unwrap();
        assert_eq!(huge_shard.fragments.len(), 1);
        assert!(huge_shard.contains_oversized_session);
        // The small sessions still batch together (before and after).
        let small_shards: Vec<&PlannedShard> = shards
            .iter()
            .filter(|s| !s.contains_oversized_session)
            .collect();
        assert!(small_shards.iter().all(|s| s.fragments.len() <= 2));
    }

    #[test]
    fn max_sessions_caps_the_run() {
        let frags: Vec<SessionFragment> =
            (0..5).map(|i| fragment(&format!("s{i}"), i, 10)).collect();
        let shards = plan_shards(&frags, &tiny_policy(1_000_000), Some(2));
        let total: usize = shards.iter().map(|s| s.fragments.len()).sum();
        assert_eq!(total, 2);
    }

    fn init_repo(dir: &std::path::Path) -> crate::config::Repo {
        std::fs::create_dir_all(dir.join("atrain")).unwrap();
        std::fs::write(
            dir.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        crate::config::Repo::open(dir).unwrap()
    }

    #[test]
    fn seal_staged_end_to_end_writes_catalogs_and_clears_staging() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let store = crate::staging::StagingStore::new(&repo).unwrap();
        store.write_fragment(&fragment("s1", 100, 32)).unwrap();
        store.write_fragment(&fragment("s2", 200, 32)).unwrap();

        let report = seal_staged(&repo, None, false).unwrap();
        assert_eq!(report.shards.len(), 1);
        assert_eq!(report.sessions_sealed, 2);
        assert!(report.compressed_bytes > 0);

        // Catalogs exist and resolve sessions to the shard.
        let index = catalog::read_entries::<catalog::ShardIndexEntry>(&repo.index_path()).unwrap();
        let sessions = catalog::read_entries::<SessionCatalogEntry>(&repo.sessions_path()).unwrap();
        assert_eq!(index.len(), 1);
        assert_eq!(sessions.len(), 2);
        let shard = catalog::find_session_shard(&sessions, &index, "s1").unwrap();
        assert_eq!(shard.shard_id, report.shards[0].shard_id);

        // Staging is cleared; sealing again is a no-op.
        assert_eq!(store.stats().unwrap().sessions, 0);
        let again = seal_staged(&repo, None, false).unwrap();
        assert!(again.shards.is_empty());
    }

    #[test]
    fn seal_records_what_it_archived_in_the_scan_cursors() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();

        // The cursor `scan` writes for the source file that staged s1:
        // nothing of it is archived yet.
        let mut cursors = CursorState::default();
        cursors.files.insert(
            "/src/s1.jsonl".into(),
            crate::staging::FileCursor {
                size: 10,
                mtime_ns: 20,
                inode: 1,
                prefix_hash: "ab".into(),
                last_offset: 10,
                session_id: Some("s1".into()),
                last_seen: 100,
                archived_records: 0,
            },
        );
        cursors.save(&repo).unwrap();

        let store = crate::staging::StagingStore::new(&repo).unwrap();
        let frag = fragment("s1", 100, 32);
        let records = frag.records.len();
        assert!(records > 1);
        store.write_fragment(&frag).unwrap();

        seal_staged(&repo, None, false).unwrap();

        let cursors = CursorState::load(&repo).unwrap();
        let cursor = &cursors.files["/src/s1.jsonl"];
        // Every fragment keeps its leading session record, so only the
        // records after it count as archived — that is exactly where the
        // next scan of a grown file starts staging from.
        assert_eq!(cursor.archived_records, (records - 1) as u64);

        // A dry run archives nothing.
        let mut cursors = CursorState::load(&repo).unwrap();
        cursors
            .files
            .get_mut("/src/s1.jsonl")
            .unwrap()
            .archived_records = 0;
        cursors.save(&repo).unwrap();
        store.write_fragment(&frag).unwrap();
        seal_staged(&repo, None, true).unwrap();
        let cursors = CursorState::load(&repo).unwrap();
        assert_eq!(cursors.files["/src/s1.jsonl"].archived_records, 0);
    }

    #[test]
    fn seal_dry_run_writes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        let store = crate::staging::StagingStore::new(&repo).unwrap();
        store.write_fragment(&fragment("s1", 100, 32)).unwrap();

        let report = seal_staged(&repo, None, true).unwrap();
        assert!(report.dry_run);
        assert_eq!(report.sessions_sealed, 1);
        assert!(!repo.index_path().exists());
        assert!(!repo.sessions_path().exists());
        assert!(!repo.shard_dir().exists());
        assert_eq!(store.stats().unwrap().sessions, 1);
    }

    #[test]
    fn order_is_deterministic_regardless_of_input_order() {
        let frags = vec![
            fragment("c", 3, 10),
            fragment("a", 1, 10),
            fragment("b", 2, 10),
        ];
        let p1 = plan_shards(&frags, &tiny_policy(1_000_000), None);
        let reversed: Vec<SessionFragment> = frags.into_iter().rev().collect();
        let p2 = plan_shards(&reversed, &tiny_policy(1_000_000), None);
        assert_eq!(p1, p2);
    }
}
