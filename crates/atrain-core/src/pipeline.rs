//! End-to-end ingest pipeline: discover -> incremental scan -> fragment ->
//! staging store. This is what `atrain ingest` (P2) drives.
//!
//! The pipeline is deliberately resumable: cursors live in `.atrain/` and are
//! only advanced after a fragment has been written successfully, so a crash
//! mid-run re-does at most the in-flight file.

use crate::adapter::{DiscoveredSession, PiAdapter, SourceAdapter};
use crate::config::{OpencodeSource, Repo};
use crate::error::Result;
use crate::ids;
use crate::ingest::{self, ScanAction};
use crate::media::{MediaPackWriter, MediaPolicy};
use crate::opencode_map::{MAPPER_VERSION, OpencodeMapper};
use crate::progress::ProgressSink;
use crate::redact::redact_record;
use crate::staging::{CursorState, FileCursor, SessionFragment, StagingStore};
use crate::util::{expand_tilde, now_epoch_ms};

/// Summary of one `run` invocation.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct IngestReport {
    pub discovered: usize,
    pub skipped: usize,
    pub re_parsed: usize,
    pub appended: usize,
    pub new_sessions: usize,
    /// Sessions whose cwd is outside this repo's folder: discovered and
    /// cursor-advanced, but never staged (the archive is per-project).
    pub outside_repo: usize,
    /// Files that failed to parse (skipped, scan continues).
    pub errors: usize,
    /// Sessions staged incrementally: the file only grew since the last
    /// scan, so just the records not already sealed were staged.
    pub incremental: usize,
    /// Media blobs newly stored in `media/` packs during this run (dedup
    /// hits excluded). Always 0 when `[media].store_images = "none"`.
    pub media_blobs: usize,
    /// The committer hash whose `[sources.<hash>.*]` configuration drove
    /// this scan (the git user, or the explicit `--author-hash`).
    pub author_hash: String,
}

/// A session's working directory, when it has one.
fn session_cwd(frag: &SessionFragment) -> Option<&std::path::Path> {
    frag.records
        .iter()
        .find_map(|r| match r {
            crate::model::Record::Session(s) => s.cwd.as_deref(),
            _ => None,
        })
        .map(std::path::Path::new)
}

/// True when `path` is `root` or a subdirectory of it (component-wise, so
/// `/home/dev/atrain2` does not match `/home/dev/atrain`).
pub(crate) fn path_in_scope(path: &std::path::Path, root: &std::path::Path) -> bool {
    if path == root || path.starts_with(root) {
        return true;
    }
    // Best effort through symlinks (e.g. a repo opened via a link).
    match (path.canonicalize(), root.canonicalize()) {
        (Ok(a), Ok(b)) => a == b || a.starts_with(b),
        _ => false,
    }
}

/// Only this repo's folder is archived: a session is in scope when its
/// cwd is the repo root or a subdirectory of it. Sessions without a cwd
/// cannot be attributed and stay out.
pub(crate) fn in_repo_scope(frag: &SessionFragment, root: &std::path::Path) -> bool {
    session_cwd(frag).is_some_and(|cwd| path_in_scope(cwd, root))
}

/// pi/pig encode a session's cwd as the project directory directly under
/// the source root: `/home/yli/atrain` → `--home-yli-atrain--`. Returns the
/// encoded name for `root`, or `None` when it cannot be encoded (relative
/// or empty roots).
fn encoded_project_dir(root: &std::path::Path) -> Option<String> {
    let trimmed = root
        .display()
        .to_string()
        // Canonicalized Windows paths are verbatim (`\\?\C:\...`); the
        // leading `?\` must not leak into the encoded name (`?` is not a
        // legal filename character on Windows).
        .trim_start_matches("?\\")
        .trim_matches(['/', '\\'])
        .to_string();
    if trimmed.is_empty() {
        return None;
    }
    // Windows paths contain `\` and `:`; neither may leak into the encoded
    // directory name (`:` is not a legal filename character on Windows).
    // `?` is a defensive catch-all for any other verbatim-prefix remnant.
    Some(format!(
        "--{}--",
        trimmed.replace(['/', '\\', ':', '?'], "-")
    ))
}

/// True when `path` sits in a project directory that is known to belong to
/// a different project: the first component under the source root looks
/// like an encoded cwd (`--…--`) and does not encode this repo's root.
/// Such files are skipped before parsing, so foreign projects (and their
/// non-session files like `observation-pack/ledger.jsonl`) never produce
/// warnings. Directory names outside the convention (fixtures, custom
/// layouts) fall through to the authoritative header-cwd check; so does an
/// unencodable repo root (fail open to the old behaviour).
pub(crate) fn in_foreign_project_dir(
    path: &std::path::Path,
    source_root: &std::path::Path,
    repo_root: &std::path::Path,
) -> bool {
    let Some(ours) = encoded_project_dir(repo_root) else {
        return false;
    };
    let Ok(rel) = path.strip_prefix(source_root) else {
        return false;
    };
    let Some(name) = rel.components().next().and_then(|c| c.as_os_str().to_str()) else {
        return false;
    };
    if !(name.starts_with("--") && name.ends_with("--") && name.len() > 4) {
        return false;
    }
    if name == ours {
        return false;
    }
    // Also accept the canonicalised root's encoding (symlinked repo paths).
    if let Ok(canon) = repo_root.canonicalize()
        && encoded_project_dir(&canon).as_deref() == Some(name)
    {
        return false;
    }
    true
}

/// Drive one ingest pass over the configured pi/PiG source roots, as the
/// repo's registered committer (the current git user).
pub fn run(repo: &Repo, max_files: Option<usize>) -> Result<IngestReport> {
    run_with_progress(repo, max_files, None, None)
}

/// Like [`run`], but reports progress per discovered file to `sink`. When
/// `author` is `Some`, that committer hash's `[sources.<hash>.*]` set drives
/// the scan. When `None`, the registered committer (current git user) does;
/// a repo with exactly one committer's sources configured and no registered
/// committer falls back to that set (library/TUI convenience — the CLI
/// enforces registration with a helpful error).
pub fn run_with_progress(
    repo: &Repo,
    max_files: Option<usize>,
    mut sink: Option<&mut dyn ProgressSink>,
    author: Option<&str>,
) -> Result<IngestReport> {
    // Every enabled source (pi, pig) for the acting committer, not just pi.
    let author_hash = match author {
        Some(h) => h.to_string(),
        None => match repo.registered_committer() {
            Some((_, _, h)) => h,
            None if repo.manifest.sources.len() == 1 => {
                repo.manifest.sources.keys().next().unwrap().clone()
            }
            None => String::new(),
        },
    };
    let adapters = PiAdapter::from_manifest_for_author(repo, &author_hash)?;
    // opencode is not a file-based source: it maps straight from the SQLite
    // database (snapshot + row mapping), so the pipeline drives it separately
    // after the JSONL adapters.
    let opencode = repo
        .source_set(&author_hash)
        .and_then(|s| s.opencode.as_ref())
        .filter(|t| t.enabled);
    if adapters.is_empty() && opencode.is_none() {
        return Ok(IngestReport {
            author_hash,
            ..Default::default()
        });
    }
    let limit = max_files.unwrap_or(usize::MAX);
    let mut sources: Vec<(Box<dyn SourceAdapter>, Vec<DiscoveredSession>)> = Vec::new();
    let mut total = 0u64;
    for adapter in adapters {
        let files: Vec<DiscoveredSession> = adapter.discover()?.into_iter().take(limit).collect();
        total += files.len() as u64;
        sources.push((adapter, files));
    }

    let store = StagingStore::new(repo)?;
    // Media packs: image bytes only exist while the parser holds them, so
    // they are archived here at scan time (the staged fragment and the
    // shards only ever carry content-addressed `media_ref` records).
    let media_policy = MediaPolicy::from_store_images(&repo.manifest.media.store_images)?;
    let mut media_writer = match media_policy {
        MediaPolicy::None => None,
        MediaPolicy::Separate => Some(MediaPackWriter::new(repo, media_policy)?),
    };
    let mut cursors = CursorState::load(repo)?;
    let mut report = IngestReport {
        discovered: total as usize,
        author_hash,
        ..Default::default()
    };
    let mut seen_sessions: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut done = 0u64;

    for (adapter, discovered) in sources.iter() {
        for d in discovered.iter() {
            let path = &d.path;
            let key = path.to_string_lossy().to_string();
            if let Some(sink) = sink.as_deref_mut() {
                sink.report(&crate::progress::Progress {
                    op: "scan",
                    item: path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| key.clone()),
                    done: done + 1,
                    total: Some(total),
                });
            }
            done += 1;
            // Discovery-time scope skip: a foreign encoded project directory
            // can never hold this repo's sessions — skip before parsing so
            // foreign files never warn or cost parse time. Legacy sessions
            // (declared via `extra_roots`) are adopted even from foreign
            // directories, so they bypass this skip.
            if !d.legacy && in_foreign_project_dir(path, adapter.root(), &repo.root) {
                report.outside_repo += 1;
                continue;
            }
            let action = ingest::decide(path, d, &cursors)?;
            match action {
                ScanAction::Skip => report.skipped += 1,
                ScanAction::FullReparse | ScanAction::Append { .. } => {
                    // Parse the whole file: fragments are replaced wholesale
                    // and the file is the source of truth. (A true byte-range
                    // delta is a P3 optimisation; correctness first.)
                    // A single bad file must not abort the whole scan —
                    // report it as an error and keep going.
                    let (mut frag, media) = match adapter.read_session(d) {
                        Ok(f) => f,
                        Err(e) => {
                            report.errors += 1;
                            eprintln!("warning: skipping {}: {e}", path.display());
                            continue;
                        }
                    };
                    // Scope: only this repo's folder is archived — unless
                    // the session was discovered under a declared
                    // `extra_roots` entry, which adopts it regardless of
                    // cwd (legacy stores). An out-of-scope file still
                    // advances its cursor (later scans skip it) but is
                    // never staged.
                    if !d.legacy && !in_repo_scope(&frag, &repo.root) {
                        report.outside_repo += 1;
                        let offset = ingest::complete_prefix_end(path, 0)?;
                        let mut c = ingest::cursor_for(
                            d,
                            ingest::prefix_hash(path)?,
                            offset,
                            Some(frag.session_id.clone()),
                        );
                        // Out of scope, not unsealed: keep whatever of this
                        // session is already archived for when it comes back.
                        c.archived_records = cursors
                            .files
                            .get(&key)
                            .map(|prev| prev.archived_records)
                            .unwrap_or(0);
                        cursors.files.insert(key, c);
                        continue;
                    }
                    // Redact secrets from all record text before staging.
                    for r in &mut frag.records {
                        redact_record(r);
                    }
                    let session_id = frag.session_id.clone();
                    // Incremental staging: when the file only grew since the
                    // last scan, `archived_records` says how much of this
                    // session already lives in shards, so only the delta is
                    // staged (the leading session record is always kept so
                    // the fragment stays self-describing). A full reparse
                    // resets the counter: after a rewrite the prefix mapping
                    // cannot be trusted, and restaging everything may
                    // duplicate records but never drops any.
                    let archived = match action {
                        ScanAction::Append { .. } => cursors
                            .files
                            .get(&key)
                            .map(|prev| prev.archived_records)
                            .unwrap_or(0),
                        _ => 0,
                    };
                    let skip = usize::try_from(archived)
                        .ok()
                        .filter(|n| *n > 0 && *n < frag.records.len())
                        .map(|n| n + 1)
                        .unwrap_or(0);
                    if skip > 0 {
                        let mut kept = Vec::with_capacity(frag.records.len() - skip + 1);
                        kept.push(frag.records[0].clone());
                        kept.extend_from_slice(&frag.records[skip..]);
                        frag.records = kept;
                        report.incremental += 1;
                    }
                    // Archive the decoded image bytes before staging: the
                    // media index dedups by content hash, so re-parsed and
                    // appended sessions never store a blob twice.
                    if let Some(w) = media_writer.as_mut() {
                        for blob in media.values() {
                            w.add_blob(&blob.media_type, &blob.bytes)?;
                        }
                    }
                    store.write_fragment(&frag)?;
                    let offset = ingest::complete_prefix_end(path, 0)?;
                    let mut c = ingest::cursor_for(
                        d,
                        ingest::prefix_hash(path)?,
                        offset,
                        Some(session_id.clone()),
                    );
                    c.archived_records = if skip > 0 { archived } else { 0 };
                    cursors.files.insert(key, c);
                    if seen_sessions.insert(session_id) {
                        report.new_sessions += 1;
                    }
                    if matches!(action, ScanAction::Append { .. }) {
                        report.appended += 1;
                    } else {
                        report.re_parsed += 1;
                    }
                }
            }
        }
    }

    if let Some(toggle) = opencode.as_ref() {
        run_opencode(
            repo,
            toggle,
            &mut cursors,
            &store,
            &mut report,
            &mut seen_sessions,
            sink.take(),
        )?;
    }

    // Persist media packs and the index before the cursors advance: if
    // this fails, the next scan re-parses the sources and the media index
    // dedups what already made it to disk.
    if let Some(w) = media_writer {
        report.media_blobs = w.stored();
        w.finish()?;
    }
    cursors.save(repo)?;
    Ok(report)
}

/// Stable source identity for the opencode database (doc/plan.md §6).
fn opencode_source_id(db: &std::path::Path) -> uuid::Uuid {
    let canonical = db.canonicalize().unwrap_or_else(|_| db.to_path_buf());
    ids::source_id("opencode", &canonical.display().to_string())
}

/// Fingerprint of the opencode db plus its `-wal`/`-shm` sidecars. Fresh
/// opencode commits can live in the WAL only, so a stat of the main database
/// alone would miss them; any change to any of the three files changes the
/// fingerprint and triggers a full re-map. Declared `extra_roots` and the
/// mapper version are folded in too, so changing adoption roots or upgrading
/// to a mapper that fixes how rows are mapped re-maps an otherwise unchanged
/// database instead of waiting for its next write.
fn opencode_fingerprint(
    db: &std::path::Path,
    extra_roots: &[std::path::PathBuf],
) -> Result<String> {
    let mut desc = format!("mapper:{MAPPER_VERSION};");
    for suffix in ["", "-wal", "-shm"] {
        let path = if suffix.is_empty() {
            db.to_path_buf()
        } else {
            std::path::PathBuf::from(format!("{}{suffix}", db.display()))
        };
        match std::fs::metadata(&path) {
            Ok(m) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    desc.push_str(&format!(
                        "{}:{}:{};",
                        m.len(),
                        m.mtime() as u128 * 1_000_000_000 + m.mtime_nsec() as u128,
                        m.ino()
                    ));
                }
                #[cfg(not(unix))]
                {
                    // Length alone is not enough: SQLite reuses free pages in
                    // place, so commits can land without changing the file
                    // size. mtime catches in-place modification.
                    let mtime = m
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    desc.push_str(&format!("{}:{};", m.len(), mtime));
                }
            }
            Err(_) => desc.push_str("missing;"),
        }
    }
    if !extra_roots.is_empty() {
        desc.push_str("roots:");
        let mut roots: Vec<String> = extra_roots
            .iter()
            .map(|root| root.display().to_string())
            .collect();
        roots.sort();
        for root in roots {
            desc.push_str(&root);
            desc.push(';');
        }
    }
    Ok(crate::util::blake3_hex(desc.as_bytes()))
}

#[cfg(test)]
mod encoded_dir_tests {
    use super::encoded_project_dir;

    #[test]
    fn encoded_project_dir_has_no_windows_illegal_chars() {
        // Verbatim canonical Windows path: the `?\` prefix must be stripped
        // and no `<>:"/\|?*` may remain (`?`/`:`/`\` are illegal in Windows
        // directory names).
        let p = std::path::Path::new(r"\\?\C:\Users\dev\repo");
        let enc = encoded_project_dir(p).unwrap();
        assert!(
            !enc.contains(['?', ':', '\\', '/', '|', '<', '>'])
                && enc.starts_with("--")
                && enc.ends_with("--"),
            "{enc}"
        );
    }
}

/// Map the enabled opencode source into staging. Unlike the file-based
/// adapters, opencode is one SQLite database holding every session: a
/// changed database is snapshotted (WAL included), all sessions are mapped,
/// and the ones whose cwd is inside this repo — or under a declared
/// `extra_roots` legacy root — are staged. An unchanged database (db + WAL
/// fingerprint) is skipped entirely; re-staging an unchanged session is safe
/// because the seal drops byte-identical fragments and a changed one restages
/// whole (duplicate records in a new shard is the documented "never drop"
/// trade-off, same as a JSONL reparse).
fn run_opencode(
    repo: &Repo,
    toggle: &OpencodeSource,
    cursors: &mut CursorState,
    store: &StagingStore,
    report: &mut IngestReport,
    seen_sessions: &mut std::collections::BTreeSet<String>,
    mut sink: Option<&mut dyn ProgressSink>,
) -> Result<()> {
    let db = match toggle.db.as_deref() {
        Some(root) => expand_tilde(root),
        None => crate::opencode::OpencodeAdapter::default_db(),
    };
    let extra_roots: Vec<std::path::PathBuf> =
        toggle.extra_roots.iter().map(|r| expand_tilde(r)).collect();
    let key = db.to_string_lossy().to_string();
    let fingerprint = opencode_fingerprint(&db, &extra_roots)?;
    if let Some(cur) = cursors.files.get(&key)
        && cur.prefix_hash == fingerprint
    {
        report.skipped += 1;
        return Ok(());
    }
    if !db.is_file() {
        // Source not on this machine (or vanished): drop any stale cursor so
        // a reappearing database is treated as a first scan.
        cursors.files.remove(&key);
        return Ok(());
    }
    report.discovered += 1;
    if let Some(sink) = sink.as_deref_mut() {
        sink.report(&crate::progress::Progress {
            op: "opencode",
            item: format!("read + map {}", db.display()),
            done: 0,
            total: None,
        });
    }
    let mapper =
        OpencodeMapper::new(opencode_source_id(&db)).with_redaction(repo.manifest.privacy.redact);
    let include_dir = |dir: &std::path::Path| {
        path_in_scope(dir, &repo.root) || extra_roots.iter().any(|root| path_in_scope(dir, root))
    };
    // Scope-filter sessions inside the mapper before its bulk message/part
    // reads and redaction work. This database is shared by every project;
    // only our repo and declared legacy roots need to be materialized.
    let mapped = if toggle.snapshot == "auto" {
        // Prefer a live read-only transaction: no 1.3 GB temp copy on every
        // opencode commit, while WAL readers still see a consistent snapshot.
        mapper.map_db_auto_scoped(&db, include_dir)
    } else {
        mapper.map_db_scoped(&db, include_dir)
    };
    let (fragments, outside) = match mapped {
        Ok(f) => f,
        Err(e) => {
            report.errors += 1;
            eprintln!("warning: opencode mapping failed for {}: {e}", db.display());
            return Ok(());
        }
    };
    report.outside_repo += outside;
    let total = fragments.len();
    for (i, frag) in fragments.into_iter().enumerate() {
        if let Some(sink) = sink.as_deref_mut() {
            sink.report(&crate::progress::Progress {
                op: "opencode",
                item: format!("stage {}", frag.session_id),
                done: i as u64 + 1,
                total: Some(total as u64),
            });
        }
        let session_id = frag.session_id.clone();
        // The mapper has already run full-field redaction on each record
        // when privacy.redact is enabled; avoid scanning every part twice.
        store.write_fragment(&frag)?;
        report.re_parsed += 1;
        if seen_sessions.insert(session_id) {
            report.new_sessions += 1;
        }
    }
    let meta = std::fs::metadata(&db)?;
    #[cfg(unix)]
    let (mtime_ns, inode) = {
        use std::os::unix::fs::MetadataExt;
        (
            meta.mtime() as u128 * 1_000_000_000 + meta.mtime_nsec() as u128,
            meta.ino(),
        )
    };
    #[cfg(not(unix))]
    let (mtime_ns, inode) = (0u128, 0u64);
    cursors.files.insert(
        key,
        FileCursor {
            size: meta.len(),
            mtime_ns,
            inode,
            // The db+WAL fingerprint lives here: a SQLite database is not a
            // JSONL file, so the usual size/prefix/offset cursor does not
            // apply — a changed database always re-maps in full.
            prefix_hash: fingerprint,
            last_offset: meta.len(),
            // One database holds many sessions, so no single session id
            // belongs to this cursor (seal's mark_archived skips it).
            session_id: None,
            last_seen: now_epoch_ms(),
            archived_records: 0,
        },
    );
    Ok(())
}

/// Convenience: run ingest and return the report plus the number of staged
/// fragments currently in the store.
pub fn run_and_count(repo: &Repo, max_files: Option<usize>) -> Result<(IngestReport, usize)> {
    let report = run(repo, max_files)?;
    let count = StagingStore::new(repo)?.list_fragments()?.len();
    Ok((report, count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Repo;
    use std::io::Write;

    fn fixture_root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pi/sessions")
    }

    /// Copy session fixtures into `dest` (preserving the relative layout),
    /// rewriting each session header's `cwd` to `repo_root` so the scoped
    /// ingest stages them.
    fn scoped_fixtures(src: &std::path::Path, dest: &std::path::Path, repo_root: &std::path::Path) {
        let mut stack = vec![src.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let mut lines = text.lines();
                let Some(first) = lines.next() else { continue };
                let mut header: serde_json::Value = serde_json::from_str(first).unwrap();
                header["cwd"] = serde_json::Value::String(repo_root.display().to_string());
                let mut out = serde_json::to_string(&header).unwrap();
                for line in lines {
                    out.push('\n');
                    out.push_str(line);
                }
                // Preserve the original trailing-newline behaviour: a fixture's
                // unterminated final line is a "partial line" the parser leaves
                // for a later scan, and terminating it would turn it into an
                // invalid complete record.
                if text.ends_with('\n') {
                    out.push('\n');
                }
                let rel = path.strip_prefix(src).unwrap();
                let target = dest.join(rel);
                std::fs::create_dir_all(target.parent().unwrap()).unwrap();
                std::fs::write(&target, out).unwrap();
            }
        }
    }

    /// Write a minimal v3 session file (header only).
    fn write_session(path: &std::path::Path, id: &str, cwd: &str) {
        // cwd goes through serde_json so Windows backslashes stay valid escapes.
        let cwd = serde_json::to_string(cwd).unwrap();
        std::fs::write(
            path,
            format!(
                "{{\"type\":\"session\",\"version\":3,\"id\":\"{id}\",\"timestamp\":\"2026-11-01T10:00:00.000Z\",\"cwd\":{cwd}}}\n"
            ),
        )
        .unwrap();
    }

    #[test]
    fn ingest_stages_fixtures_and_is_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        // Scoped copy: the fixtures' recorded cwd must be this repo's
        // folder or the scoped ingest skips them.
        let sess = tmp.path().join("sessions");
        scoped_fixtures(&fixture_root(), &sess, &repo_root);
        let manifest_toml = format!(
            "manifest_version = 1\n[sources.aaaaaaaa.pi]\nroot = {}\n[sources.aaaaaaaa.pig]\nenabled = false\n",
            serde_json::to_string(&sess.display().to_string()).unwrap()
        );
        std::fs::create_dir_all(&repo_root).unwrap();
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(repo_root.join("atrain").join("atrain.toml"), manifest_toml).unwrap();
        let repo = Repo::open(&repo_root).unwrap();

        // First pass: everything is a fresh parse.
        let r1 = run(&repo, None).unwrap();
        assert!(
            r1.discovered >= 2,
            "expected fixtures, got {}",
            r1.discovered
        );
        assert_eq!(r1.skipped, 0);
        assert!(r1.re_parsed >= 2);
        assert_eq!(r1.appended, 0);
        assert!(r1.new_sessions >= 2);

        let store = StagingStore::new(&repo).unwrap();
        let frags = store.list_fragments().unwrap();
        assert!(frags.len() >= 2);
        // Every fragment has a session record first.
        for f in &frags {
            assert!(matches!(
                f.records.first(),
                Some(crate::model::Record::Session(_))
            ));
            assert!(!f.session_id.is_empty());
        }

        // Second pass with no changes: everything skipped, no new work.
        // (new_sessions is not asserted: it counts sessions seen in THIS run,
        // and a session whose fragment was already present still counts as
        // "seen" — the invariant we care about is no re-parse/append.)
        let r2 = run(&repo, None).unwrap();
        assert_eq!(r2.discovered, r1.discovered);
        assert_eq!(r2.re_parsed, 0);
        assert_eq!(r2.appended, 0);
        assert_eq!(r2.skipped, r1.discovered);

        // Fragment count unchanged.
        let frags2 = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert_eq!(frags.len(), frags2.len());
    }

    #[test]
    fn ingest_appends_new_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        // Copy the fixture sessions into the temp dir (cwd rewritten to
        // this repo's folder) so appending never mutates the shared
        // (git-tracked) fixtures.
        let sess = tmp.path().join("sessions");
        scoped_fixtures(&fixture_root(), &sess, &repo_root);
        let manifest_toml = format!(
            "manifest_version = 1\n[sources.aaaaaaaa.pi]\nroot = {}\n[sources.aaaaaaaa.pig]\nenabled = false\n",
            serde_json::to_string(&sess.display().to_string()).unwrap()
        );
        std::fs::create_dir_all(&repo_root).unwrap();
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(repo_root.join("atrain").join("atrain.toml"), manifest_toml).unwrap();
        let repo = Repo::open(&repo_root).unwrap();

        let r1 = run(&repo, None).unwrap();
        assert_eq!(r1.re_parsed, 3);

        // Append a new message line to one (copied) session.
        let target = sess.join("example-project").join("session-01.jsonl");
        let extra = serde_json::json!({
            "type": "message",
            "id": "e9999",
            "parentId": "e0003",
            "timestamp": "2026-11-01T02:00:00.000Z",
            "message": {
                "role": "user",
                "content": [{"type": "text", "text": "appended message"}]
            }
        });
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&target)
            .unwrap();
        f.write_all(format!("{extra}\n").as_bytes()).unwrap();
        drop(f);

        let r2 = run(&repo, None).unwrap();
        assert_eq!(r2.appended, 1, "expected one append, got {r2:?}");
        assert_eq!(r2.re_parsed, 0);
        assert_eq!(r2.skipped, 2);

        // The appended fragment must contain the new message.
        let store = StagingStore::new(&repo).unwrap();
        let frags = store.list_fragments().unwrap();
        let mut found = false;
        for f in &frags {
            for r in &f.records {
                if let crate::model::Record::Part(p) = r {
                    found |= p.text.as_deref() == Some("appended message");
                }
            }
        }
        assert!(found, "appended message not present in staged fragments");
    }

    #[test]
    fn ingest_stages_only_the_incremental_records_after_a_seal() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        let sess = tmp.path().join("sessions");
        scoped_fixtures(&fixture_root(), &sess, &repo_root);
        let manifest_toml = format!(
            "manifest_version = 1\n[sources.aaaaaaaa.pi]\nroot = {}\n[sources.aaaaaaaa.pig]\nenabled = false\n",
            serde_json::to_string(&sess.display().to_string()).unwrap()
        );
        std::fs::create_dir_all(&repo_root).unwrap();
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(repo_root.join("atrain").join("atrain.toml"), manifest_toml).unwrap();
        let repo = Repo::open(&repo_root).unwrap();

        let external_id = "11111111-1111-4111-8111-111111111111";
        let record_id = |r: &crate::model::Record| -> Option<String> {
            use crate::model::Record;
            match r {
                Record::Session(s) => Some(s.id.clone()),
                Record::Message(m) => Some(m.id.clone()),
                Record::Part(p) => Some(p.id.clone()),
                _ => None,
            }
        };

        // First pass: a fresh parse stages each session in full.
        let r1 = run(&repo, None).unwrap();
        assert_eq!(r1.re_parsed, 3);
        assert_eq!(r1.incremental, 0);
        let store = StagingStore::new(&repo).unwrap();
        // The archive id is derived from the source root, so resolve
        // session-01 by its external id rather than hardcoding it.
        let sid = store
            .list_fragments()
            .unwrap()
            .iter()
            .find(|f| {
                f.records.first().and_then(|r| match r {
                    crate::model::Record::Session(s) => s.external_id.as_deref(),
                    _ => None,
                }) == Some(external_id)
            })
            .map(|f| f.session_id.clone())
            .expect("session-01 staged");
        let full = store.read_fragment(&sid).unwrap().expect("staged");
        let sealed_ids: Vec<String> = full.records.iter().filter_map(record_id).collect();
        assert!(sealed_ids.len() > 2, "fixture should hold several records");

        // Seal: staging empties into a shard and the cursors learn how much
        // of each session now lives in the archive.
        let seal = crate::seal::seal_staged(&repo, None, false).unwrap();
        assert!(seal.sessions_sealed >= 3, "{seal:?}");
        assert!(store.list_fragments().unwrap().is_empty());
        let cursors = crate::staging::CursorState::load(&repo).unwrap();
        let archived: u64 = cursors.files.values().map(|c| c.archived_records).sum();
        assert!(archived > 0, "seal must record what it archived");

        // The file grows: only the new records are staged this time.
        let target = sess.join("example-project").join("session-01.jsonl");
        let extra = serde_json::json!({
            "type": "message",
            "id": "e9999",
            "parentId": "e0003",
            "timestamp": "2026-11-01T02:00:00.000Z",
            "message": {
                "role": "user",
                "content": [{"type": "text", "text": "appended message"}]
            }
        });
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&target)
            .unwrap();
        f.write_all(format!("{extra}\n").as_bytes()).unwrap();
        drop(f);

        let r2 = run(&repo, None).unwrap();
        assert_eq!(r2.appended, 1, "{r2:?}");
        assert_eq!(
            r2.incremental, 1,
            "expected one incremental session: {r2:?}"
        );

        // The fragment holds the leading session record plus exactly the
        // appended message and its text part — not the whole session again.
        let delta = store.read_fragment(&sid).unwrap().expect("re-staged");
        assert!(matches!(
            delta.records.first(),
            Some(crate::model::Record::Session(_))
        ));
        let delta_ids: Vec<String> = delta.records.iter().filter_map(record_id).collect();
        assert_eq!(
            delta.records.len(),
            3,
            "session + message + part: {delta_ids:?}"
        );
        assert!(
            delta.records.iter().any(|r| matches!(
                r,
                crate::model::Record::Part(p) if p.text.as_deref() == Some("appended message")
            )),
            "appended message missing: {delta_ids:?}"
        );
        // Nothing that was sealed is staged again — except the session
        // record, which every fragment carries so it stays self-describing.
        let sealed_body: Vec<String> = full
            .records
            .iter()
            .filter(|r| !matches!(r, crate::model::Record::Session(_)))
            .filter_map(record_id)
            .collect();
        assert!(!sealed_body.is_empty());
        for id in &sealed_body {
            assert!(
                !delta_ids.contains(id),
                "sealed record {id} was staged again"
            );
        }

        // The delta seals cleanly into its own shard: a session that grew
        // must not collide with the shard that already holds it.
        let seal2 = crate::seal::seal_staged(&repo, None, false).unwrap();
        assert_eq!(seal2.sessions_sealed, 1, "{seal2:?}");
        assert_ne!(seal2.shards[0].shard_id, seal.shards[0].shard_id);
        assert!(store.list_fragments().unwrap().is_empty());

        // A rewrite of the file invalidates the prefix mapping: everything
        // is staged again rather than risk dropping a changed record.
        let text = std::fs::read_to_string(&target).unwrap();
        std::fs::write(&target, text.replace("appended message", "rewritten")).unwrap();
        let r3 = run(&repo, None).unwrap();
        assert!(r3.re_parsed >= 1, "{r3:?}");
        assert_eq!(
            r3.incremental, 0,
            "a reparse must not claim a delta: {r3:?}"
        );
        let restaged = store.read_fragment(&sid).unwrap().unwrap();
        assert!(
            restaged.records.len() > delta.records.len(),
            "a reparse stages the whole session again"
        );
    }

    #[test]
    fn ingest_scopes_sessions_to_the_repo_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        std::fs::create_dir_all(&repo_root).unwrap();
        // macOS temp dirs are symlinks (/var → /private/var) and Repo
        // canonicalizes its root, so the fixture must speak the canonical
        // path too (canonicalize is identity on Linux/Windows).
        let repo_root = repo_root.canonicalize().unwrap();
        let sess = tmp.path().join("sessions");
        std::fs::create_dir_all(&sess).unwrap();
        // In scope: the repo root itself and a subdirectory of it.
        write_session(
            &sess.join("here.jsonl"),
            "aaaaaaaa-0000-0000-0000-000000000000",
            &repo_root.display().to_string(),
        );
        write_session(
            &sess.join("sub.jsonl"),
            "bbbbbbbb-0000-0000-0000-000000000000",
            &repo_root.join("sub").display().to_string(),
        );
        // Out of scope: another project, and a sibling whose path merely
        // shares the repo-root prefix (component-wise matching required).
        write_session(
            &sess.join("there.jsonl"),
            "cccccccc-0000-0000-0000-000000000000",
            "/home/dev/elsewhere",
        );
        write_session(
            &sess.join("sibling.jsonl"),
            "dddddddd-0000-0000-0000-000000000000",
            &format!("{}2", repo_root.display()),
        );
        let manifest_toml = format!(
            "manifest_version = 1\n[sources.aaaaaaaa.pi]\nroot = {}\n[sources.aaaaaaaa.pig]\nenabled = false\n",
            serde_json::to_string(&sess.display().to_string()).unwrap()
        );
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(repo_root.join("atrain").join("atrain.toml"), manifest_toml).unwrap();
        let repo = Repo::open(&repo_root).unwrap();

        let r1 = run(&repo, None).unwrap();
        assert_eq!(r1.discovered, 4);
        assert_eq!(r1.re_parsed, 2);
        assert_eq!(r1.outside_repo, 2);
        let frags = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert_eq!(frags.len(), 2, "only in-scope sessions are staged");

        // Out-of-scope files still advance their cursors: the second scan
        // skips all four and stages nothing new.
        let r2 = run(&repo, None).unwrap();
        assert_eq!(r2.skipped, 4);
        assert_eq!(r2.outside_repo, 0);
        let frags2 = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert_eq!(frags2.len(), 2);
    }

    #[test]
    fn ingest_skips_foreign_encoded_project_dirs_before_parsing() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        std::fs::create_dir_all(&repo_root).unwrap();
        // See ingest_scopes_sessions_to_the_repo_folder: canonicalize so the
        // encoded project dir matches what the canonicalized repo root uses.
        let repo_root = repo_root.canonicalize().unwrap();
        let sess = tmp.path().join("sessions");
        std::fs::create_dir_all(&sess).unwrap();

        // This repo's own encoded project dir: in scope, header cwd matches.
        let ours = encoded_project_dir(&repo_root).unwrap();
        let our_dir = sess.join(&ours);
        std::fs::create_dir_all(&our_dir).unwrap();
        write_session(
            &our_dir.join("here.jsonl"),
            "aaaaaaaa-0000-0000-0000-000000000000",
            &repo_root.display().to_string(),
        );

        // A foreign encoded project dir containing a non-session file: it
        // must be skipped at discovery — no parse, no warning, no fragment.
        let foreign = sess.join("--home-dev-elsewhere--");
        std::fs::create_dir_all(&foreign).unwrap();
        std::fs::write(foreign.join("ledger.jsonl"), "not a session header\n").unwrap();

        // A non-conforming directory name falls through to the header-cwd
        // check (the fixture layout) and is staged.
        let plain = sess.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        write_session(
            &plain.join("x.jsonl"),
            "cccccccc-0000-0000-0000-000000000000",
            &repo_root.display().to_string(),
        );

        let manifest_toml = format!(
            "manifest_version = 1\n[sources.aaaaaaaa.pi]\nroot = {}\n[sources.aaaaaaaa.pig]\nenabled = false\n",
            serde_json::to_string(&sess.display().to_string()).unwrap()
        );
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(repo_root.join("atrain").join("atrain.toml"), manifest_toml).unwrap();
        let repo = Repo::open(&repo_root).unwrap();

        let r1 = run(&repo, None).unwrap();
        assert_eq!(r1.discovered, 3);
        assert_eq!(r1.re_parsed, 2, "foreign file is never parsed");
        assert_eq!(r1.outside_repo, 1);
        let frags = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert_eq!(frags.len(), 2);
    }

    /// Write a v3 session file: header plus one message with a single image
    /// part carrying `data` (raw or data-URL base64).
    fn write_image_session(path: &std::path::Path, id: &str, cwd: &str, data: &str) {
        let cwd = serde_json::to_string(cwd).unwrap();
        let header = format!(
            "{{\"type\":\"session\",\"version\":3,\"id\":\"{id}\",\"timestamp\":\"2026-11-01T10:00:00.000Z\",\"cwd\":{cwd}}}\n"
        );
        let msg = format!(
            "{{\"type\":\"message\",\"id\":\"m1\",\"timestamp\":1,\"message\":{{\"role\":\"user\",\"content\":[{{\"type\":\"image\",\"mediaType\":\"image/png\",\"data\":\"{data}\"}}]}}}}\n"
        );
        std::fs::write(path, format!("{header}{msg}")).unwrap();
    }

    /// Create a minimal opencode database with the legacy table family and
    /// add one session (plus a user message with a text part) per row.
    fn write_opencode_session(db: &std::path::Path, id: &str, directory: &str, title: &str) {
        let conn = rusqlite::Connection::open(db).unwrap();
        conn.execute_batch(
            "CREATE TABLE session (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, slug TEXT,
             directory TEXT, title TEXT, version INTEGER, time_created INTEGER, time_updated INTEGER,
             agent TEXT, model TEXT, cost REAL, tokens_input INTEGER, tokens_output INTEGER, metadata TEXT);
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
             CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
        )
        .unwrap();
        add_opencode_session(&conn, id, directory, title);
    }

    fn add_opencode_session(conn: &rusqlite::Connection, id: &str, directory: &str, title: &str) {
        let t = 1_761_984_000_000i64;
        conn.execute(
            "INSERT INTO session (id, project_id, parent_id, slug, directory, title, version, \
             time_created, time_updated, agent, model, cost, tokens_input, tokens_output, metadata) \
             VALUES (?1, 'p1', NULL, 'slug', ?2, ?3, 1, ?4, ?4, 'build', 'opencode/m', 0, 0, 0, NULL)",
            rusqlite::params![id, directory, title, t],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO message (id, session_id, time_created, time_updated, data) \
             VALUES (?1, ?2, ?3, ?3, ?4)",
            rusqlite::params![format!("{id}-m1"), id, t, r#"{"role":"user"}"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO part (id, message_id, session_id, time_created, time_updated, data) \
             VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
            rusqlite::params![
                format!("{id}-p1"),
                format!("{id}-m1"),
                id,
                t,
                r#"{"type":"text","text":"hello opencode"}"#
            ],
        )
        .unwrap();
    }

    /// Scan-time repo with a pi source rooted at `root` and the given
    /// `[media]` section appended.
    fn image_repo(repo_root: &std::path::Path, sess: &std::path::Path, media_toml: &str) -> Repo {
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(
            repo_root.join("atrain").join("atrain.toml"),
            format!(
                "manifest_version = 1\n[sources.aaaaaaaa.pi]\nroot = {}\n[sources.aaaaaaaa.pig]\nenabled = false\n{media_toml}",
                serde_json::to_string(&sess.display().to_string()).unwrap()
            ),
        )
        .unwrap();
        Repo::open(repo_root).unwrap()
    }

    #[test]
    fn scan_archives_image_blobs_into_media_packs() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        let sess = tmp.path().join("sessions");
        std::fs::create_dir_all(&sess).unwrap();
        let bytes: Vec<u8> = (0..64u32).map(|i| i as u8).collect();
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        write_image_session(
            &sess.join("img.jsonl"),
            "aaaaaaaa-0000-0000-0000-000000000000",
            &repo_root.display().to_string(),
            &b64,
        );
        let repo = image_repo(&repo_root, &sess, "");

        // First scan: the image bytes are packed, not just referenced.
        let r1 = run(&repo, None).unwrap();
        assert_eq!(r1.media_blobs, 1, "{r1:?}");
        let mid = crate::ids::media_id(&bytes);
        assert_eq!(crate::media::read_blob(&repo, &mid).unwrap(), bytes);
        assert_eq!(crate::media::verify_media(&repo).unwrap(), 1);
        let index =
            crate::media::MediaIndex::load(&crate::media::MediaPackWriter::index_path(&repo))
                .unwrap();
        assert_eq!(index.len(), 1);
        // The staged fragment carries only the content-addressed ref.
        let frags = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert!(frags.iter().any(|f| {
            f.records
                .iter()
                .any(|r| matches!(r, crate::model::Record::MediaRef(m) if m.id == mid))
        }));

        // A re-scan skips the file: nothing new is stored.
        let r2 = run(&repo, None).unwrap();
        assert_eq!(r2.media_blobs, 0, "{r2:?}");

        // The file grows with the *same* image: incremental staging still
        // dedups against the media index.
        let extra = format!(
            "{{\"type\":\"message\",\"id\":\"m2\",\"timestamp\":2,\"message\":{{\"role\":\"user\",\"content\":[{{\"type\":\"image\",\"mediaType\":\"image/png\",\"data\":\"{b64}\"}}]}}}}\n"
        );
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(sess.join("img.jsonl"))
            .unwrap();
        f.write_all(extra.as_bytes()).unwrap();
        drop(f);
        let r3 = run(&repo, None).unwrap();
        assert_eq!(r3.appended, 1, "{r3:?}");
        assert_eq!(r3.media_blobs, 0, "dedup: blob already indexed");
        let index =
            crate::media::MediaIndex::load(&crate::media::MediaPackWriter::index_path(&repo))
                .unwrap();
        assert_eq!(index.len(), 1);
        assert_eq!(crate::media::verify_media(&repo).unwrap(), 1);
    }

    #[test]
    fn scan_with_store_images_none_writes_no_packs() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        let sess = tmp.path().join("sessions");
        std::fs::create_dir_all(&sess).unwrap();
        let bytes = [1u8, 2, 3, 4];
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        write_image_session(
            &sess.join("img.jsonl"),
            "aaaaaaaa-0000-0000-0000-000000000000",
            &repo_root.display().to_string(),
            &b64,
        );
        let repo = image_repo(&repo_root, &sess, "[media]\nstore_images = \"none\"\n");

        let r1 = run(&repo, None).unwrap();
        assert_eq!(r1.re_parsed, 1);
        assert_eq!(r1.media_blobs, 0);
        // The session still stages (with its media_ref), but no pack bytes
        // and no index are written anywhere.
        let frags = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert_eq!(frags.len(), 1);
        assert!(!crate::media::MediaPackWriter::index_path(&repo).exists());
        assert!(!repo.media_dir().join("media.index.jsonl").exists());
    }

    #[test]
    fn scan_as_author_uses_that_committer_sources() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        let default_root = tmp.path().join("default-sessions");
        let alt_root = tmp.path().join("alt-sessions");
        std::fs::create_dir_all(&default_root).unwrap();
        std::fs::create_dir_all(&alt_root).unwrap();
        // The alt committer's root holds one session scoped to this repo.
        write_session(
            &alt_root.join("alt.jsonl"),
            "aaaaaaaa-0000-0000-0000-000000000000",
            &repo_root.display().to_string(),
        );
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(
            repo_root.join("atrain").join("atrain.toml"),
            format!(
                "manifest_version = 1\n\
                 [sources.aaaaaaaa.pi]\nenabled = true\nroot = {}\n\
                 [sources.aaaaaaaa.pig]\nenabled = false\n\
                 [sources.a1b2c3d4.pi]\nenabled = true\nroot = {}\n",
                serde_json::to_string(&default_root.display().to_string()).unwrap(),
                serde_json::to_string(&alt_root.display().to_string()).unwrap()
            ),
        )
        .unwrap();
        let repo = Repo::open(&repo_root).unwrap();

        // Implicit, with no registered committer and two source sets in the
        // manifest: nothing is attributed, so nothing is scanned.
        let r1 = run_with_progress(&repo, None, None, None).unwrap();
        assert_eq!(r1.discovered, 0, "{r1:?}");
        assert_eq!(r1.author_hash, "");

        // As a1b2c3d4: that committer's root is scanned instead.
        let r2 = run_with_progress(&repo, None, None, Some("a1b2c3d4")).unwrap();
        assert_eq!(r2.discovered, 1, "{r2:?}");
        assert_eq!(r2.new_sessions, 1, "{r2:?}");
        assert_eq!(r2.author_hash, "a1b2c3d4");
        let frags = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert_eq!(frags.len(), 1);
    }

    #[test]
    fn extra_roots_adopt_sessions_from_foreign_project_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        let sess = tmp.path().join("sessions");
        std::fs::create_dir_all(&sess).unwrap();
        // A foreign encoded project dir whose session carries a foreign cwd.
        let foreign = sess.join("--home-dev-elsewhere--");
        std::fs::create_dir_all(&foreign).unwrap();
        write_session(
            &foreign.join("old.jsonl"),
            "eeeeeeee-0000-0000-0000-000000000000",
            "/home/dev/elsewhere",
        );
        std::fs::create_dir_all(&repo_root).unwrap();
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        let toml_path = repo_root.join("atrain").join("atrain.toml");
        let base = format!(
            "manifest_version = 1\n[sources.aaaaaaaa.pi]\nroot = {}\n",
            serde_json::to_string(&sess.display().to_string()).unwrap()
        );

        // Without extra_roots the foreign session is skipped.
        std::fs::write(
            &toml_path,
            format!("{base}[sources.aaaaaaaa.pig]\nenabled = false\n"),
        )
        .unwrap();
        let repo = Repo::open(&repo_root).unwrap();
        let r1 = run(&repo, None).unwrap();
        assert_eq!(r1.outside_repo, 1, "{r1:?}");
        assert!(
            StagingStore::new(&repo)
                .unwrap()
                .list_fragments()
                .unwrap()
                .is_empty()
        );

        // Declaring that dir as an extra root adopts the session despite the
        // foreign cwd. The cursor is reset first because run 1's scope skip
        // already advanced it (the documented post-config-change step).
        std::fs::write(
            &toml_path,
            format!(
                "{base}extra_roots = [{}]\n[sources.aaaaaaaa.pig]\nenabled = false\n",
                serde_json::to_string(&foreign.display().to_string()).unwrap()
            ),
        )
        .unwrap();
        crate::staging::CursorState::default().save(&repo).unwrap();
        let repo = Repo::open(&repo_root).unwrap();
        let r2 = run(&repo, None).unwrap();
        assert_eq!(r2.outside_repo, 0, "{r2:?}");
        assert_eq!(r2.re_parsed, 1, "{r2:?}");
        let frags = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert_eq!(frags.len(), 1);
        // The staged session carries the parser-derived id for this source
        // root + external id (the foreign cwd did not block adoption).
        let src_id = crate::adapter::PiAdapter::new(crate::adapter::SourceKind::Pi, sess.clone())
            .source_id();
        assert_eq!(
            frags[0].session_id,
            crate::ids::session_id(src_id, "eeeeeeee-0000-0000-0000-000000000000").to_string()
        );
    }

    #[test]
    fn ingest_captures_opencode_sessions_in_scope() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        std::fs::create_dir_all(&repo_root).unwrap();
        // See ingest_scopes_sessions_to_the_repo_folder: the session cwd
        // must speak the canonicalized repo root.
        let repo_root = repo_root.canonicalize().unwrap();
        let db_path = tmp.path().join("opencode.db");
        write_opencode_session(
            &db_path,
            "sess-1",
            &repo_root.display().to_string(),
            "first",
        );
        // pi/pig point at nonexistent roots: only opencode discovers here.
        let empty = tmp.path().join("no-sessions");
        let j = |p: &std::path::Path| serde_json::to_string(&p.display().to_string()).unwrap();
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(
            repo_root.join("atrain").join("atrain.toml"),
            format!(
                "manifest_version = 1\n\
                 [sources.aaaaaaaa.pi]\nenabled = true\nroot = {}\n\
                 [sources.aaaaaaaa.pig]\nenabled = true\nroot = {}\n\
                 [sources.aaaaaaaa.opencode]\nenabled = true\ndb = {}\n",
                j(&empty.join("pi")),
                j(&empty.join("pig")),
                j(&db_path)
            ),
        )
        .unwrap();
        let repo = Repo::open(&repo_root).unwrap();

        // First pass: the in-scope opencode session is mapped and staged.
        let r1 = run(&repo, None).unwrap();
        assert_eq!(r1.discovered, 1, "{r1:?}");
        assert_eq!(r1.new_sessions, 1, "{r1:?}");
        assert_eq!(r1.re_parsed, 1, "{r1:?}");
        let frags = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert_eq!(frags.len(), 1);
        let crate::model::Record::Session(s) = &frags[0].records[0] else {
            panic!("session record first")
        };
        assert_eq!(s.source_kind, "opencode");
        assert_eq!(s.external_id.as_deref(), Some("sess-1"));
        assert_eq!(s.title.as_deref(), Some("first"));
        assert!(
            frags[0].records.iter().any(
                |r| matches!(r, crate::model::Record::Part(p) if p.text.as_deref() == Some("hello opencode"))
            ),
            "mapped part content missing"
        );

        // Unchanged db (including its WAL): the whole source is skipped.
        let r2 = run(&repo, None).unwrap();
        assert_eq!(r2.discovered, 0, "{r2:?}");
        assert_eq!(r2.skipped, 1, "{r2:?}");

        // A grown db re-maps everything: unchanged sessions re-stage
        // (identical fragments), the new in-scope one is new, and a foreign
        // cwd never stages.
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        add_opencode_session(&conn, "sess-2", &repo_root.display().to_string(), "second");
        add_opencode_session(&conn, "sess-x", "/home/dev/elsewhere", "foreign");
        drop(conn);
        let r3 = run(&repo, None).unwrap();
        assert_eq!(r3.discovered, 1, "{r3:?}");
        assert_eq!(r3.new_sessions, 2, "{r3:?}");
        assert_eq!(r3.outside_repo, 1, "{r3:?}");
        let frags = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert_eq!(frags.len(), 2, "only in-scope sessions stage");

        // Seal both; then a further db change re-stages everything and the
        // seal drops the byte-identical duplicates instead of duplicating.
        let seal = crate::seal::seal_staged(&repo, None, false).unwrap();
        assert_eq!(seal.sessions_sealed, 2, "{seal:?}");
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        add_opencode_session(&conn, "sess-3", &repo_root.display().to_string(), "third");
        drop(conn);
        let r4 = run(&repo, None).unwrap();
        assert_eq!(r4.discovered, 1, "{r4:?}");
        let seal2 = crate::seal::seal_staged(&repo, None, false).unwrap();
        assert_eq!(seal2.sessions_sealed, 1, "{seal2:?}");
        assert_eq!(seal2.duplicate_sessions, 2, "{seal2:?}");
    }

    #[test]
    fn opencode_extra_roots_adopt_sessions_from_foreign_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        std::fs::create_dir_all(&repo_root).unwrap();
        let repo_root = repo_root.canonicalize().unwrap();
        let db_path = tmp.path().join("opencode.db");
        write_opencode_session(
            &db_path,
            "sess-in",
            &repo_root.display().to_string(),
            "in scope",
        );
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            add_opencode_session(&conn, "sess-old", "/home/dev/single-php/app", "legacy");
        }
        let empty = tmp.path().join("no-sessions");
        let j = |p: &std::path::Path| serde_json::to_string(&p.display().to_string()).unwrap();
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        let toml_path = repo_root.join("atrain").join("atrain.toml");
        let base = format!(
            "manifest_version = 1\n\
             [sources.aaaaaaaa.pi]\nenabled = true\nroot = {}\n\
             [sources.aaaaaaaa.pig]\nenabled = true\nroot = {}\n\
             [sources.aaaaaaaa.opencode]\nenabled = true\ndb = {}\n",
            j(&empty.join("pi")),
            j(&empty.join("pig")),
            j(&db_path)
        );
        std::fs::write(&toml_path, &base).unwrap();
        let repo = Repo::open(&repo_root).unwrap();

        // Without extra_roots only the in-repo session stages; the legacy
        // project session is discovered but classified outside_repo.
        let r1 = run(&repo, None).unwrap();
        assert_eq!(r1.discovered, 1, "{r1:?}");
        assert_eq!(r1.re_parsed, 1, "{r1:?}");
        assert_eq!(r1.outside_repo, 1, "{r1:?}");
        assert_eq!(
            StagingStore::new(&repo)
                .unwrap()
                .list_fragments()
                .unwrap()
                .len(),
            1
        );

        // Declaring the legacy cwd parent adopts it. The unchanged database
        // still re-maps because extra_roots participate in its fingerprint.
        std::fs::write(
            &toml_path,
            format!(
                "{base}extra_roots = [{}]\n",
                serde_json::to_string("/home/dev/single-php").unwrap()
            ),
        )
        .unwrap();
        let repo = Repo::open(&repo_root).unwrap();
        let r2 = run(&repo, None).unwrap();
        assert_eq!(r2.discovered, 1, "{r2:?}");
        assert_eq!(r2.re_parsed, 2, "{r2:?}");
        assert_eq!(r2.new_sessions, 2, "{r2:?}");
        assert_eq!(r2.outside_repo, 0, "{r2:?}");
        let frags = StagingStore::new(&repo).unwrap().list_fragments().unwrap();
        assert_eq!(frags.len(), 2, "legacy session should be staged");
        assert!(frags.iter().any(|f| {
            matches!(
                f.records.first(),
                Some(crate::model::Record::Session(s))
                    if s.external_id.as_deref() == Some("sess-old")
            )
        }));
    }

    #[test]
    fn opencode_disabled_source_is_never_scanned() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        std::fs::create_dir_all(&repo_root).unwrap();
        let repo_root = repo_root.canonicalize().unwrap();
        let db_path = tmp.path().join("opencode.db");
        write_opencode_session(
            &db_path,
            "sess-1",
            &repo_root.display().to_string(),
            "first",
        );
        let empty = tmp.path().join("no-sessions");
        let j = |p: &std::path::Path| serde_json::to_string(&p.display().to_string()).unwrap();
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(
            repo_root.join("atrain").join("atrain.toml"),
            format!(
                "manifest_version = 1\n\
                 [sources.aaaaaaaa.pi]\nenabled = true\nroot = {}\n\
                 [sources.aaaaaaaa.pig]\nenabled = true\nroot = {}\n\
                 [sources.aaaaaaaa.opencode]\nenabled = false\ndb = {}\n",
                j(&empty.join("pi")),
                j(&empty.join("pig")),
                j(&db_path)
            ),
        )
        .unwrap();
        let repo = Repo::open(&repo_root).unwrap();
        let r = run(&repo, None).unwrap();
        assert_eq!(r.discovered, 0, "{r:?}");
        assert!(
            StagingStore::new(&repo)
                .unwrap()
                .list_fragments()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn opencode_stage_reports_map_and_stage_progress() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        std::fs::create_dir_all(&repo_root).unwrap();
        let repo_root = repo_root.canonicalize().unwrap();
        let db_path = tmp.path().join("opencode.db");
        write_opencode_session(
            &db_path,
            "sess-progress",
            &repo_root.display().to_string(),
            "progress",
        );
        let empty = tmp.path().join("no-sessions");
        let j = |p: &std::path::Path| serde_json::to_string(&p.display().to_string()).unwrap();
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(
            repo_root.join("atrain").join("atrain.toml"),
            format!(
                "manifest_version = 1
                 [sources.aaaaaaaa.pi]\nenabled = true\nroot = {}\n\
                 [sources.aaaaaaaa.pig]\nenabled = true\nroot = {}\n\
                 [sources.aaaaaaaa.opencode]\nenabled = true\ndb = {}\n",
                j(&empty.join("pi")),
                j(&empty.join("pig")),
                j(&db_path)
            ),
        )
        .unwrap();
        let repo = Repo::open(&repo_root).unwrap();

        let mut events: Vec<crate::progress::Progress> = Vec::new();
        let report = {
            let mut sink = |p: &crate::progress::Progress| events.push(p.clone());
            run_with_progress(&repo, None, Some(&mut sink), None).unwrap()
        };
        assert_eq!(report.re_parsed, 1, "{report:?}");
        let opencode: Vec<_> = events.iter().filter(|p| p.op == "opencode").collect();
        let map_pos = opencode
            .iter()
            .position(|p| p.item.starts_with("read + map "))
            .expect("missing opencode map progress event");
        assert_eq!(opencode[map_pos].done, 0);
        assert_eq!(opencode[map_pos].total, None);
        let stage_pos = opencode
            .iter()
            .position(|p| p.item.starts_with("stage "))
            .expect("missing opencode stage progress event");
        assert_eq!(opencode[stage_pos].done, 1);
        assert_eq!(opencode[stage_pos].total, Some(1));
        assert!(map_pos < stage_pos, "map progress must precede staging");
    }
}
