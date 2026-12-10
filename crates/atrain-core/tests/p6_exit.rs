//! Phase 6 exit tests (P6-1): git save / commit / sync / check with locks
//! and clear no-op behavior. Uses only local file:// remotes — no network.

use std::process::Command;

use atrain_core::config::Repo;
use atrain_core::git::{LockGuard, git_check, git_commit_cmd, git_save, git_sync};
use atrain_core::save::preflight;

fn init_git_repo(dir: &std::path::Path) -> Repo {
    // git worktree required by `git save/commit/sync`.
    Command::new("git").arg("init").arg(dir).output().unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .arg("config")
        .arg("user.email")
        .arg("test@test.test")
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .arg("config")
        .arg("user.name")
        .arg("test")
        .output()
        .unwrap();

    // Minimal manifest with sources disabled (avoid scanning real ~/.pi data).
    std::fs::write(
        dir.join("atrain.toml"),
        "manifest_version = 1\n[sources.pi]\nenabled = false\n[sources.pig]\nenabled = false\n[sources.opencode]\nenabled = false\n",
    )
    .unwrap();
    // Mirror what `atrain init --git-lfs` creates so LFS preflight passes.
    std::fs::write(
        dir.join(".gitignore"),
        "# atrain local state\n/.atrain/\n*.db-wal\n*.db-shm\n",
    )
    .unwrap();
    std::fs::write(
        dir.join(".gitattributes"),
        "# Immutable archive shards (Git LFS).\n/shards/**/*.jsonl.zst filter=lfs diff=lfs merge=lfs -text\n/shards/**/*.cbor.zst filter=lfs diff=lfs merge=lfs -text\n/media/**/*.pack.zst filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();

    let repo = Repo::open(dir).unwrap();
    repo.ensure_local_dirs().unwrap();
    repo
}

fn stage_two_sessions(repo: &Repo) {
    let store = atrain_core::staging::StagingStore::new(repo).unwrap();
    let msg = |sid: &str, seq: u64, ts: i64| {
        atrain_core::model::Record::Message(atrain_core::model::MessageRecord {
            v: atrain_core::model::RECORD_VERSION,
            id: format!("{sid}-m{seq}"),
            session_id: sid.into(),
            external_id: None,
            seq,
            parent_id: None,
            role: "user".into(),
            timestamp: ts,
            model_provider: None,
            model_id: None,
            stop_reason: None,
            duration_ms: None,
            tokens: None,
            cost: None,
            response_id: None,
            metadata: serde_json::Map::new(),
            extra: serde_json::Map::new(),
        })
    };
    let sess = |sid: &str, started: i64, title: &str| {
        atrain_core::model::Record::Session(atrain_core::model::SessionRecord {
            v: atrain_core::model::RECORD_VERSION,
            id: sid.into(),
            source_id: "src".into(),
            source_kind: "synthetic".into(),
            project_id: None,
            external_id: None,
            parent_session_id: None,
            root_session_id: None,
            title: Some(title.into()),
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
            metadata: serde_json::Map::new(),
            extra: serde_json::Map::new(),
        })
    };
    store
        .write_fragment(&atrain_core::staging::SessionFragment {
            session_id: "p6-sess-1".into(),
            records: vec![
                sess("p6-sess-1", 1_793_109_792_000, "p6 session 1"),
                msg("p6-sess-1", 0, 1_793_109_792_000),
            ],
        })
        .unwrap();
    store
        .write_fragment(&atrain_core::staging::SessionFragment {
            session_id: "p6-sess-2".into(),
            records: vec![
                sess("p6-sess-2", 1_793_109_912_000, "p6 session 2"),
                msg("p6-sess-2", 0, 1_793_109_912_000),
            ],
        })
        .unwrap();
}

#[test]
fn git_check_passes_on_clean_repo() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init_git_repo(dir.path());
    let report = git_check(&repo).unwrap();
    assert!(report.ok, "check should pass on a clean repo: {:?}", report);
    assert!(report.checks.iter().any(|c| c.name == "lock" && c.ok));
    assert!(report.checks.iter().any(|c| c.name == "git" && c.ok));
    assert!(report.checks.iter().any(|c| c.name == "git-lfs" && c.ok));
    assert!(report.checks.iter().any(|c| c.name == "gitignore" && c.ok));
}

#[test]
fn git_check_fails_without_gitattributes() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init_git_repo(dir.path());
    // .gitattributes is required for LFS tracking preflight.
    std::fs::remove_file(dir.path().join(".gitattributes")).unwrap();
    let report = git_check(&repo).unwrap();
    assert!(!report.ok, "check should fail without .gitattributes");
    assert!(report.checks.iter().any(|c| c.name == "git-lfs" && !c.ok));
}

#[test]
fn git_save_seals_and_commits_then_noop() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init_git_repo(dir.path());

    stage_two_sessions(&repo);

    // First save: scan (no sources) → seal 2 sessions → commit.
    let report = git_save(&repo, false).unwrap();
    assert!(!report.no_op);
    assert!(report.committed);
    assert!(!report.commit.is_empty());
    assert_eq!(report.sealed.sessions_sealed, 2);
    assert_eq!(report.sealed.shards.len(), 1);

    // Second save: nothing staged → no-op, no new commit.
    let report2 = git_save(&repo, false).unwrap();
    assert!(report2.no_op);
    assert!(!report2.committed);
    assert!(report2.commit.is_empty());
}

#[test]
fn git_commit_commits_pending_catalogs() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init_git_repo(dir.path());

    stage_two_sessions(&repo);

    // Seal first to create catalog changes, then commit.
    atrain_core::seal::seal_staged(&repo, None, false).unwrap();
    let report = git_commit_cmd(&repo).unwrap();
    assert!(report.committed);
    assert!(!report.commit.is_empty());

    // Again: nothing new → no-op.
    let report2 = git_commit_cmd(&repo).unwrap();
    assert!(!report2.committed);
}

#[test]
fn git_sync_pushes_to_local_remote_without_network() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init_git_repo(dir.path());

    stage_two_sessions(&repo);
    git_save(&repo, false).unwrap(); // creates a commit

    // Local bare remote (file://), no network.
    let remote = tempfile::tempdir().unwrap();
    Command::new("git")
        .arg("init")
        .arg("--bare")
        .arg(remote.path())
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg(remote.path())
        .output()
        .unwrap();

    let report = git_sync(&repo).unwrap();
    assert!(report.pushed);
    assert!(!report.commit.is_empty());

    // Remote received the commit.
    let out = Command::new("git")
        .arg("-C")
        .arg(remote.path())
        .arg("log")
        .arg("--oneline")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    assert!(!log.is_empty(), "remote should have received the commit");
}

#[test]
fn git_lock_serializes_concurrent_save() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init_git_repo(dir.path());

    {
        let _first = LockGuard::acquire(&repo).unwrap();
        let result = git_save(&repo, false);
        assert!(result.is_err(), "second save should fail while lock held");
    }
    // After releasing the lock, save succeeds.
    let result = git_save(&repo, false);
    assert!(result.is_ok(), "save should succeed after lock released");
}

#[test]
fn preflight_refuses_oversized_shard() {
    // Tiny hard cap so we can simulate an oversized shard without writing
    // hundreds of megabytes.
    let dir = tempfile::tempdir().unwrap();
    Command::new("git")
        .arg("init")
        .arg(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .arg("config")
        .arg("user.email")
        .arg("t@t.t")
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .arg("config")
        .arg("user.name")
        .arg("t")
        .output()
        .unwrap();
    std::fs::write(
        dir.path().join("atrain.toml"),
        "manifest_version = 1
[seal]
shard_hard_max_bytes = 100
commit_absolute_max_bytes = 100
[sources.pi]
enabled = false
[sources.pig]
enabled = false
[sources.opencode]
enabled = false
",
    )
    .unwrap();
    std::fs::write(
        dir.path().join(".gitignore"),
        "/.atrain/
",
    )
    .unwrap();
    std::fs::write(
        dir.path().join(".gitattributes"),
        "/shards/**/*.jsonl.zst filter=lfs
",
    )
    .unwrap();
    let repo = Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();
    std::fs::create_dir_all(repo.shard_dir()).unwrap();
    // Oversized shard file (200 bytes > 100-byte cap).
    let shard = repo.shard_dir().join("big.jsonl.zst");
    std::fs::write(&shard, vec![0u8; 200]).unwrap();
    // Index entry referencing it.
    std::fs::write(
        repo.index_path(),
        r#"{"shard_id":"big","path":"shards/big.jsonl.zst","record_codec":"jsonl","compression":"zstd","tool_version":"0.0.0","created_at":1,"source_kinds":["synthetic"],"logical_sha256":"aaa","file_sha256":"bbb","bytes":200,"uncompressed_bytes":200,"record_count":1,"session_count":1,"session_first_started_at":1,"session_last_started_at":1}
"#,
    )
    .unwrap();
    let err = preflight(&repo).unwrap_err();
    assert!(err.to_string().contains("exceeds hard cap"), "{err}");
}

#[test]
fn preflight_refuses_sqlite_and_temp_files() {
    let dir = tempfile::tempdir().unwrap();
    Command::new("git")
        .arg("init")
        .arg(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .arg("config")
        .arg("user.email")
        .arg("t@t.t")
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .arg("config")
        .arg("user.name")
        .arg("t")
        .output()
        .unwrap();
    std::fs::write(
        dir.path().join("atrain.toml"),
        "manifest_version = 1
[sources.pi]
enabled = false
[sources.pig]
enabled = false
[sources.opencode]
enabled = false
",
    )
    .unwrap();
    std::fs::write(
        dir.path().join(".gitignore"),
        "/.atrain/
",
    )
    .unwrap();
    std::fs::write(
        dir.path().join(".gitattributes"),
        "/shards/**/*.jsonl.zst filter=lfs
",
    )
    .unwrap();
    let repo = Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();
    std::fs::create_dir_all(repo.shard_dir()).unwrap();
    // A temp file in the shard dir must be refused.
    std::fs::write(repo.shard_dir().join("staging.tmp"), b"junk").unwrap();
    let err = preflight(&repo).unwrap_err();
    assert!(err.to_string().contains("SQLite/temp"), "{err}");
}
