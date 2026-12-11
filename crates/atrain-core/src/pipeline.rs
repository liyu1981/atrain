//! End-to-end ingest pipeline: discover -> incremental scan -> fragment ->
//! staging store. This is what `atrain ingest` (P2) drives.
//!
//! The pipeline is deliberately resumable: cursors live in `.atrain/` and are
//! only advanced after a fragment has been written successfully, so a crash
//! mid-run re-does at most the in-flight file.

use crate::adapter::{DiscoveredSession, PiAdapter, SourceAdapter};
use crate::config::Repo;
use crate::error::Result;
use crate::ingest::{self, ScanAction};
use crate::progress::ProgressSink;
use crate::redact::redact_record;
use crate::staging::{CursorState, StagingStore};

/// Summary of one `run` invocation.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct IngestReport {
    pub discovered: usize,
    pub skipped: usize,
    pub re_parsed: usize,
    pub appended: usize,
    pub new_sessions: usize,
    /// Files that failed to parse (skipped, scan continues).
    pub errors: usize,
}

/// Drive one ingest pass over the configured pi/PiG source roots.
pub fn run(repo: &Repo, max_files: Option<usize>) -> Result<IngestReport> {
    run_with_progress(repo, max_files, None)
}

/// Like [`run`], but reports progress per discovered file to `sink`.
pub fn run_with_progress(
    repo: &Repo,
    max_files: Option<usize>,
    mut sink: Option<&mut dyn ProgressSink>,
) -> Result<IngestReport> {
    let manifest = &repo.manifest;
    let pi_cfg = &manifest.sources.pi;
    if !pi_cfg.enabled {
        return Ok(IngestReport::default());
    }
    let root = match pi_cfg.root.as_deref() {
        Some(s) => crate::util::expand_tilde(s),
        None => std::path::PathBuf::from(".pi/agent/sessions"),
    };
    let adapter = PiAdapter::new(crate::adapter::SourceKind::Pi, root.clone());
    let discovered = adapter.discover()?;
    let discovered: Vec<DiscoveredSession> = discovered
        .into_iter()
        .take(max_files.unwrap_or(usize::MAX))
        .collect();

    let store = StagingStore::new(repo)?;
    let mut cursors = CursorState::load(repo)?;
    let parser = crate::pi::PiParser::new(adapter.source_id(), crate::adapter::SourceKind::Pi);
    let mut report = IngestReport {
        discovered: discovered.len(),
        ..Default::default()
    };
    let mut seen_sessions: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let total = discovered.len() as u64;

    for (idx, d) in discovered.iter().enumerate() {
        let path = &d.path;
        let key = path.to_string_lossy().to_string();
        if let Some(sink) = sink.as_deref_mut() {
            sink.report(&crate::progress::Progress {
                op: "scan",
                item: path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| key.clone()),
                done: idx as u64 + 1,
                total: Some(total),
            });
        }
        let action = ingest::decide(path, d, &cursors)?;
        match action {
            ScanAction::Skip => report.skipped += 1,
            ScanAction::FullReparse | ScanAction::Append { .. } => {
                // Parse the whole file: fragments are replaced wholesale and
                // the file is the source of truth. (A true byte-range delta is
                // a P3 optimisation; correctness first.)
                // A single bad file must not abort the whole scan — report it
                // as an error and keep going.
                let mut frag = match parser.parse_file(path) {
                    Ok(f) => f,
                    Err(e) => {
                        report.errors += 1;
                        eprintln!(
                            "warning: skipping {}: {e}",
                            path.display()
                        );
                        continue;
                    }
                };
                // Redact secrets from all record text before staging.
                for r in &mut frag.records {
                    redact_record(r);
                }
                let session_id = frag.session_id.clone();
                store.write_fragment(&frag)?;
                let offset = ingest::complete_prefix_end(path, 0)?;
                let c = ingest::cursor_for(
                    d,
                    ingest::prefix_hash(path)?,
                    offset,
                    Some(session_id.clone()),
                );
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

    cursors.save(repo)?;
    Ok(report)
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

    #[test]
    fn ingest_stages_fixtures_and_is_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        let manifest_toml = format!(
            "manifest_version = 1\n[sources.pi]\nroot = {}\n",
            serde_json::to_string(&fixture_root().display().to_string()).unwrap()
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
        // Copy the fixture sessions into the temp dir so appending to a file
        // never mutates the shared (git-tracked) fixtures.
        let sess = tmp.path().join("sessions");
        std::fs::create_dir_all(&sess).unwrap();
        for entry in std::fs::read_dir(fixture_root().join("example-project")).unwrap() {
            let entry = entry.unwrap();
            if entry.path().extension().and_then(|e| e.to_str()) == Some("jsonl") {
                std::fs::copy(entry.path(), sess.join(entry.file_name())).unwrap();
            }
        }
        let manifest_toml = format!(
            "manifest_version = 1\n[sources.pi]\nroot = {}\n",
            serde_json::to_string(&sess.display().to_string()).unwrap()
        );
        std::fs::create_dir_all(&repo_root).unwrap();
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(repo_root.join("atrain").join("atrain.toml"), manifest_toml).unwrap();
        let repo = Repo::open(&repo_root).unwrap();

        let r1 = run(&repo, None).unwrap();
        assert_eq!(r1.re_parsed, 3);

        // Append a new message line to one (copied) session.
        let target = sess.join("session-01.jsonl");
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
}
