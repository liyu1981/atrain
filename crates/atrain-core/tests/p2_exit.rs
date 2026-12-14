//! Phase 2 exit-criteria tests (doc/execution-plan.md P2-8).
//!
//! These run against the synthetic fixtures only — never real session data.
//! They prove the full corpus is sealable under the hard cap, that many
//! sessions batch into one shard, that a second scan/materialization is a
//! no-op, and that no fixture secrets reach any output.

use atrain_core::config::Repo;
use atrain_core::query::QueryDb;

fn fixture_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pi/sessions")
}

fn init_repo(tmp: &tempfile::TempDir, root: &std::path::Path) -> Repo {
    let repo_root = tmp.path().join("repo");
    let manifest_toml = format!(
        "manifest_version = 1\n[sources.aaaaaaaa.pi]\nroot = {}\n[sources.aaaaaaaa.pig]\nenabled = false\n",
        serde_json::to_string(&root.display().to_string()).unwrap()
    );
    std::fs::create_dir_all(&repo_root).unwrap();
    std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
    std::fs::write(repo_root.join("atrain").join("atrain.toml"), manifest_toml).unwrap();
    let repo = Repo::open(&repo_root).unwrap();
    repo.ensure_local_dirs().unwrap();
    repo
}

/// Copy session fixtures into the temp dir (preserving the relative
/// layout), rewriting each session header's `cwd` to the repo root so the
/// scoped ingest stages them.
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

/// A repo whose pi root holds the fixtures with their cwd rewritten to the
/// repo root (the ingest only archives the repo's own folder).
fn scoped_repo(tmp: &tempfile::TempDir, src: &std::path::Path) -> Repo {
    let repo_root = tmp.path().join("repo");
    let pi_root = tmp.path().join("pi-sessions");
    scoped_fixtures(src, &pi_root, &repo_root);
    init_repo(tmp, &pi_root)
}

#[test]
fn full_corpus_seals_under_hard_cap_and_batches() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = scoped_repo(&tmp, &fixture_root());

    // Ingest the full fixture corpus.
    let report = atrain_core::pipeline::run(&repo, None).unwrap();
    assert!(report.discovered >= 3, "expected fixture sessions");
    assert_eq!(report.skipped, 0);
    assert!(report.re_parsed >= 3);

    // Seal into shards.
    let seal_report = atrain_core::seal::seal_staged(&repo, None, false).unwrap();
    assert!(!seal_report.shards.is_empty());
    assert!(seal_report.sessions_sealed >= 3);

    // No shard exceeds the hard cap.
    let hard_max = repo.manifest.seal.shard_hard_max_bytes;
    for shard in &seal_report.shards {
        assert!(
            shard.bytes <= hard_max,
            "shard {} is {} bytes, exceeds hard cap {hard_max}",
            shard.path,
            shard.bytes
        );
    }

    // Many sessions batch into one shard (no per-session sharding). With only
    // a handful of tiny fixture sessions, they must all land in one shard.
    assert_eq!(
        seal_report.shards.len(),
        1,
        "expected all fixture sessions in one shard, got {}",
        seal_report.shards.len()
    );
    assert!(seal_report.shards[0].session_count >= 3);
}

#[test]
fn second_scan_is_no_op() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = scoped_repo(&tmp, &fixture_root());

    // First scan.
    let r1 = atrain_core::pipeline::run(&repo, None).unwrap();
    assert!(r1.re_parsed >= 3);

    // Second scan with no changes: everything skipped.
    let r2 = atrain_core::pipeline::run(&repo, None).unwrap();
    assert_eq!(r2.discovered, r1.discovered);
    assert_eq!(r2.re_parsed, 0);
    assert_eq!(r2.appended, 0);
    assert_eq!(r2.skipped, r1.discovered);
}

#[test]
fn second_materialization_is_no_op() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = scoped_repo(&tmp, &fixture_root());

    // Ingest + seal + materialize.
    atrain_core::pipeline::run(&repo, None).unwrap();
    atrain_core::seal::seal_staged(&repo, None, false).unwrap();
    let db1 = QueryDb::rebuild(&repo).unwrap();
    assert!(db1.shards_applied >= 1);

    // Second materialization: same counts (idempotent).
    let db2 = QueryDb::rebuild(&repo).unwrap();
    assert_eq!(db1.shards_applied, db2.shards_applied);
    assert_eq!(db1.sessions, db2.sessions);
    assert_eq!(db1.messages, db2.messages);
    assert_eq!(db1.parts, db2.parts);
}

#[test]
#[allow(clippy::collapsible_if)]
fn no_fixture_secrets_reach_output() {
    let tmp = tempfile::tempdir().unwrap();
    // Point at the secrets fixture (which contains fake keys/tokens).
    let secrets_root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/secrets/sessions");
    let repo = scoped_repo(&tmp, &secrets_root);

    // Ingest + seal.
    atrain_core::pipeline::run(&repo, None).unwrap();
    let seal_report = atrain_core::seal::seal_staged(&repo, None, false).unwrap();
    assert!(!seal_report.shards.is_empty());

    // Read back the sealed shard and verify that secrets were redacted
    // during ingest (pipeline::run now calls redact_record on each fragment).
    let shard_path = repo.root.join(&seal_report.shards[0].path);
    let records = atrain_core::archive::stream_session_from_shard(
        &repo,
        &shard_path,
        &seal_report.shards[0].session_ids[0],
    )
    .unwrap();

    let mut all_text = String::new();
    for r in &records {
        if let atrain_core::model::Record::Part(p) = r {
            if let Some(t) = &p.text {
                all_text.push_str(t);
                all_text.push('\n');
            }
        }
    }

    // Secrets must NOT appear in raw form in the sealed shard.
    assert!(
        !all_text.contains("sk-snttestopenai12345678T3BlbkFJsnttestopenai9876543210"),
        "OpenAI key should be redacted during ingest"
    );
    assert!(
        !all_text.contains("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"),
        "GitHub token should be redacted during ingest"
    );
    assert!(
        !all_text.contains("glpat-test1234567890abcdef12345678"),
        "GitLab token should be redacted during ingest"
    );

    // Redaction markers should be present.
    assert!(
        all_text.contains("«redacted:"),
        "expected redaction markers"
    );

    // Calling redact_text again on already-redacted text is a no-op.
    let (redacted, n) = atrain_core::redact::redact_text(&all_text);
    assert_eq!(n, 0, "already-redacted text should not be re-redacted");
    assert_eq!(
        redacted, all_text,
        "redact_text on redacted text should be idempotent"
    );
}

#[test]
fn golden_hash_stability() {
    // Same input produces the same session hash across runs.
    let tmp = tempfile::tempdir().unwrap();
    let repo = scoped_repo(&tmp, &fixture_root());

    atrain_core::pipeline::run(&repo, None).unwrap();
    let store = atrain_core::staging::StagingStore::new(&repo).unwrap();
    let frags1 = store.list_fragments().unwrap();
    let hashes1: Vec<String> = frags1.iter().map(|f| f.hash().unwrap()).collect();

    // Re-ingest (idempotent) and re-hash.
    atrain_core::pipeline::run(&repo, None).unwrap();
    let frags2 = store.list_fragments().unwrap();
    let hashes2: Vec<String> = frags2.iter().map(|f| f.hash().unwrap()).collect();

    assert_eq!(hashes1, hashes2, "session hashes differ across runs");
    assert!(!hashes1.is_empty());
}
