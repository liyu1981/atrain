//! Phase 6 exit tests (P6-1): git commit / check with locks and clear
//! no-op behavior. Scan/seal are explicit separate commands; pull/push are
//! plain git and not wrapped by atrain.

use atrain_core::config::Repo;
use atrain_core::git::{LockGuard, git_check, git_commit_cmd};
use atrain_core::save::preflight;
use atrain_core::{archive, catalog, query::QueryDb};
use std::process::Command;
use tempfile::tempdir;

fn init_git_repo(dir: &std::path::Path) -> Repo {
    // git worktree required by `git commit`.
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
    std::fs::create_dir_all(dir.join("atrain")).unwrap();
    std::fs::write(
        dir.join("atrain").join("atrain.toml"),
        "manifest_version = 1\n[sources.aaaaaaaa.pi]\nenabled = false\n[sources.aaaaaaaa.pig]\nenabled = false\n[sources.aaaaaaaa.opencode]\nenabled = false\n",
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

/// Seal the staged fixtures, then commit with a message; returns the report.
#[test]
fn git_commit_takes_the_manifest_media_and_gitignore() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init_git_repo(dir.path());
    // What `atrain init` leaves behind for the archive to be committed with:
    // the manifest, the media packs and the ignore rules it appended.
    std::fs::create_dir_all(dir.path().join("atrain/media")).unwrap();
    std::fs::write(dir.path().join("atrain/media/pack.pack.zst"), b"blob").unwrap();

    stage_two_sessions(&repo);
    let report = seal_and_commit(&repo, "test: archive setup");
    assert!(report.committed, "{report:?}");
    for want in ["atrain/atrain.toml", "atrain/media", ".gitignore"] {
        assert!(
            report.staged.iter().any(|p| p == want),
            "{want} not staged: {:?}",
            report.staged
        );
    }

    // …and they are actually tracked afterwards.
    let ls = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args([
            "ls-files",
            "atrain/atrain.toml",
            "atrain/media",
            ".gitignore",
        ])
        .output()
        .unwrap();
    let tracked = String::from_utf8_lossy(&ls.stdout).to_string();
    for want in [
        "atrain/atrain.toml",
        "atrain/media/pack.pack.zst",
        ".gitignore",
    ] {
        assert!(tracked.contains(want), "{want} not tracked: {tracked}");
    }
}

fn seal_and_commit(repo: &Repo, message: &str) -> atrain_core::git::CommitReport {
    atrain_core::seal::seal_staged(repo, None, false).unwrap();
    git_commit_cmd(repo, Some(message)).unwrap()
}

#[test]
fn seal_then_commit_then_noop() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init_git_repo(dir.path());

    stage_two_sessions(&repo);

    // Seal produces a shard + catalog lines; commit stages and commits them.
    let report = seal_and_commit(&repo, "test: seal two sessions");
    assert!(report.committed);
    assert!(!report.commit.is_empty());
    // The shard dir and catalogs were staged.
    assert!(
        report.staged.iter().any(|p| p.contains("shards")),
        "shard dir staged: {:?}",
        report.staged
    );
    assert!(
        report.staged.iter().any(|p| p.contains("index.jsonl")),
        "index catalog staged: {:?}",
        report.staged
    );

    // The commit carries the given message.
    let log = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["log", "-1", "--format=%s"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&log.stdout).trim(),
        "test: seal two sessions"
    );

    // The shard file is actually tracked (not left uncommitted).
    let ls = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["ls-files", "atrain/shards"])
        .output()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&ls.stdout).trim().is_empty(),
        "shard must be tracked after commit"
    );

    // Second commit: nothing changed since → no-op, no new commit.
    let head_before = report.commit.clone();
    let report2 = git_commit_cmd(&repo, Some("test: noop")).unwrap();
    assert!(!report2.committed);
    assert!(report2.commit.is_empty());
    let head_after = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&head_after.stdout).trim(),
        head_before
    );
}

#[test]
fn git_commit_installs_lfs_config_locally() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init_git_repo(dir.path());

    stage_two_sessions(&repo);
    let report = seal_and_commit(&repo, "test: lfs");
    assert!(report.committed);
    assert!(report.lfs_installed);

    // `git lfs install --local` wrote the filter config into .git/config.
    let config = std::fs::read_to_string(dir.path().join(".git").join("config")).unwrap();
    assert!(
        config.contains("[filter \"lfs\"]"),
        "lfs filter config missing: {config}"
    );
}

#[test]
fn git_lock_serializes_concurrent_commit() {
    let dir = tempfile::tempdir().unwrap();
    let repo = init_git_repo(dir.path());

    {
        let _first = LockGuard::acquire(&repo).unwrap();
        let result = git_commit_cmd(&repo, Some("test"));
        assert!(result.is_err(), "commit should fail while lock held");
    }
    // After releasing the lock, commit succeeds (no-op: nothing pending).
    let result = git_commit_cmd(&repo, Some("test"));
    assert!(result.is_ok(), "commit should succeed after lock released");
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
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1
[seal]
shard_hard_max_bytes = 100
commit_absolute_max_bytes = 100
[sources.aaaaaaaa.pi]
enabled = false
[sources.aaaaaaaa.pig]
enabled = false
[sources.aaaaaaaa.opencode]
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
        r#"{"shard_id":"big","path":"atrain/shards/big.jsonl.zst","record_codec":"jsonl","compression":"zstd","tool_version":"0.0.0","created_at":1,"source_kinds":["synthetic"],"logical_sha256":"aaa","file_sha256":"bbb","bytes":200,"uncompressed_bytes":200,"record_count":1,"session_count":1,"session_first_started_at":1,"session_last_started_at":1}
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
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1
[sources.aaaaaaaa.pi]
enabled = false
[sources.aaaaaaaa.pig]
enabled = false
[sources.aaaaaaaa.opencode]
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

#[test]
fn merge_by_key_dedupe_and_sorts() {
    let existing = vec![("b".to_string(), 2u64), ("a".to_string(), 1u64)];
    let incoming = vec![
        ("a".to_string(), 99u64), // incoming wins on conflict
        ("c".to_string(), 3u64),
    ];
    let merged = atrain_core::catalog::merge_by_key(existing, incoming, |e| e.0.clone());
    assert_eq!(
        merged,
        vec![
            ("a".to_string(), 99),
            ("b".to_string(), 2),
            ("c".to_string(), 3)
        ]
    );
}

#[test]
fn merge_files_repairs_conflicting_catalogs() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.jsonl");
    let b = dir.path().join("b.jsonl");
    let out = dir.path().join("merged.jsonl");
    // Entry key = shard_id.
    std::fs::write(
        &a,
        r#"{"shard_id":"b","path":"x","record_codec":"jsonl","compression":"zstd","tool_version":"0","created_at":1,"source_kinds":[],"logical_sha256":"aaa","file_sha256":"bbb","bytes":1,"uncompressed_bytes":1,"record_count":1,"session_count":1,"session_first_started_at":1,"session_last_started_at":1}
{"shard_id":"a","path":"y","record_codec":"jsonl","compression":"zstd","tool_version":"0","created_at":1,"source_kinds":[],"logical_sha256":"aaa","file_sha256":"bbb","bytes":1,"uncompressed_bytes":1,"record_count":1,"session_count":1,"session_first_started_at":1,"session_last_started_at":1}
"#,
    )
    .unwrap();
    std::fs::write(
        &b,
        r#"{"shard_id":"a","path":"z","record_codec":"jsonl","compression":"zstd","tool_version":"0","created_at":1,"source_kinds":[],"logical_sha256":"aaa","file_sha256":"bbb","bytes":1,"uncompressed_bytes":1,"record_count":1,"session_count":1,"session_first_started_at":1,"session_last_started_at":1}
{"shard_id":"c","path":"w","record_codec":"jsonl","compression":"zstd","tool_version":"0","created_at":1,"source_kinds":[],"logical_sha256":"aaa","file_sha256":"bbb","bytes":1,"uncompressed_bytes":1,"record_count":1,"session_count":1,"session_first_started_at":1,"session_last_started_at":1}
"#,
    )
    .unwrap();
    atrain_core::catalog::merge_files::<atrain_core::catalog::ShardIndexEntry, _>(
        &a,
        &b,
        &out,
        |e| e.shard_id.clone(),
    )
    .unwrap();
    let merged =
        atrain_core::catalog::read_entries::<atrain_core::catalog::ShardIndexEntry>(&out).unwrap();
    // Deduplicated: a, b, c (3 entries), sorted by shard_id, incoming wins for "a" (path "z").
    assert_eq!(merged.len(), 3);
    assert_eq!(merged[0].shard_id, "a");
    assert_eq!(merged[0].path, "z"); // incoming (b) won
    assert_eq!(merged[1].shard_id, "b");
    assert_eq!(merged[2].shard_id, "c");
    // Byte-stable: re-merging produces identical output.
    let _merged2 =
        atrain_core::catalog::read_entries::<atrain_core::catalog::ShardIndexEntry>(&out).unwrap();
    let raw = std::fs::read_to_string(&out).unwrap();
    atrain_core::catalog::merge_files::<atrain_core::catalog::ShardIndexEntry, _>(
        &out,
        &out,
        &out,
        |e| e.shard_id.clone(),
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), raw);
}

#[test]
fn rebuild_reports_duplicate_sessions_across_shards() {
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
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1
[sources.aaaaaaaa.pi]
enabled = false
[sources.aaaaaaaa.pig]
enabled = false
[sources.aaaaaaaa.opencode]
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

    let base = 1_793_109_792_000i64;
    let msg = |sid: &str, ts: i64| {
        atrain_core::model::Record::Message(atrain_core::model::MessageRecord {
            v: atrain_core::model::RECORD_VERSION,
            id: format!("{sid}-m0"),
            session_id: sid.into(),
            external_id: None,
            seq: 0,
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

    // Two shards, each containing the same session id "dup-s" but different
    // cwd/source_root so they get different UUID v5 shard IDs.
    let s1 = atrain_core::model::Record::Session(atrain_core::model::SessionRecord {
        v: atrain_core::model::RECORD_VERSION,
        id: "dup-s".into(),
        source_id: "src".into(),
        source_kind: "synthetic".into(),
        project_id: None,
        external_id: None,
        parent_session_id: None,
        root_session_id: None,
        title: Some("duplicate session".into()),
        cwd: Some("/dup/a".into()),
        agent: None,
        model_provider: None,
        model_id: None,
        started_at: base,
        ended_at: None,
        tokens: None,
        cost: None,
        raw_path: None,
        raw_hash: None,
        metadata: serde_json::Map::new(),
        extra: serde_json::Map::new(),
    });
    let frag1 = atrain_core::staging::SessionFragment {
        session_id: "dup-s".into(),
        records: vec![s1, msg("dup-s", base)],
    };
    let written1 = archive::write_shard(&repo, "00000000", &[frag1]).unwrap();
    let s2 = atrain_core::model::Record::Session(atrain_core::model::SessionRecord {
        v: atrain_core::model::RECORD_VERSION,
        id: "dup-s".into(),
        source_id: "src".into(),
        source_kind: "synthetic".into(),
        project_id: None,
        external_id: None,
        parent_session_id: None,
        root_session_id: None,
        title: Some("duplicate session".into()),
        cwd: Some("/dup/b".into()),
        agent: None,
        model_provider: None,
        model_id: None,
        started_at: base + 1,
        ended_at: None,
        tokens: None,
        cost: None,
        raw_path: None,
        raw_hash: None,
        metadata: serde_json::Map::new(),
        extra: serde_json::Map::new(),
    });
    let frag2 = atrain_core::staging::SessionFragment {
        session_id: "dup-s".into(),
        records: vec![s2, msg("dup-s", base + 1)],
    };
    let written2 = archive::write_shard(&repo, "00000000", &[frag2]).unwrap();

    catalog::append_entries(
        &repo.index_path(),
        &[
            catalog::ShardIndexEntry::from_written(&written1[0]),
            catalog::ShardIndexEntry::from_written(&written2[0]),
        ],
    )
    .unwrap();

    let stats = QueryDb::rebuild(&repo).unwrap();
    // The duplicate session is reported, not silently dropped.
    assert!(
        stats.duplicate_sessions.contains(&"dup-s".to_string()),
        "expected dup-s in duplicates, got {:?}",
        stats.duplicate_sessions
    );
}

#[test]
fn hook_install_creates_executable_atrain_hooks() {
    let dir = tempfile::tempdir().unwrap();
    Command::new("git")
        .arg("init")
        .arg(dir.path())
        .output()
        .unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1
",
    )
    .unwrap();
    let repo = Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();

    let report = atrain_core::git::install_hooks(&repo).unwrap();
    assert_eq!(report.installed, vec!["pre-commit", "pre-push"]);

    for name in ["pre-commit", "pre-push"] {
        let path = dir.path().join(".git").join("hooks").join(name);
        assert!(path.is_file(), "{name} hook missing");
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(
            content.contains("# atrain-managed hook"),
            "{name} missing marker"
        );
        // Executable bit on unix.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert!(mode & 0o111 != 0, "{name} not executable");
        }
    }
}

#[test]
fn hook_install_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    Command::new("git")
        .arg("init")
        .arg(dir.path())
        .output()
        .unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1
",
    )
    .unwrap();
    let repo = Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();

    let r1 = atrain_core::git::install_hooks(&repo).unwrap();
    let r2 = atrain_core::git::install_hooks(&repo).unwrap();
    assert_eq!(r1.installed, vec!["pre-commit", "pre-push"]);
    assert_eq!(r2.installed, vec!["pre-commit", "pre-push"]); // rewrites, no duplication
    // Hooks still present exactly once each.
    for name in ["pre-commit", "pre-push"] {
        let path = dir.path().join(".git").join("hooks").join(name);
        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            content.matches("# atrain-managed hook").count(),
            1,
            "{name}"
        );
    }
}

#[test]
fn hook_uninstall_removes_only_atrain_hooks() {
    let dir = tempdir().unwrap();
    Command::new("git")
        .arg("init")
        .arg(dir.path())
        .output()
        .unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1
",
    )
    .unwrap();
    let repo = Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();

    // A user hook must not be removed.
    let user_hook = dir.path().join(".git").join("hooks").join("pre-commit");
    std::fs::create_dir_all(dir.path().join(".git").join("hooks")).unwrap();
    std::fs::write(
        &user_hook,
        "#!/bin/sh
echo user hook
",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&user_hook, std::fs::Permissions::from_mode(0o755));
    }

    atrain_core::git::install_hooks(&repo).unwrap();
    // pre-commit is now atrain-managed (overwrote user hook? No: install skips existing user hooks).
    // So atrain did NOT overwrite user pre-commit; installed only pre-push.
    let report = atrain_core::git::install_hooks(&repo).unwrap();
    assert_eq!(report.installed, vec!["pre-push"]);

    let r = atrain_core::git::uninstall_hooks(&repo).unwrap();
    assert_eq!(r.removed, vec!["pre-push"]);
    // User pre-commit must survive.
    assert!(user_hook.is_file());
    assert!(
        !dir.path()
            .join(".git")
            .join("hooks")
            .join("pre-push")
            .exists()
    );

    // Uninstall again is a no-op.
    let r2 = atrain_core::git::uninstall_hooks(&repo).unwrap();
    assert!(r2.removed.is_empty());
}

#[test]
fn pre_commit_hook_blocks_failing_check() {
    let atrain = std::env::var("CARGO_BIN_EXE_atrain")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            let mut p =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/atrain");
            if cfg!(windows) {
                p.set_extension("exe");
            }
            p
        });
    assert!(atrain.is_file(), "atrain binary not found at {:?}", atrain);

    // PATH with the atrain binary's directory prepended (platform-correct
    // separator: `;` on Windows, `:` elsewhere) so the hook's `atrain`
    // lookup finds it.
    let path_with_bin = |bin: &std::path::Path| {
        let mut paths = vec![bin.to_path_buf()];
        if let Ok(p) = std::env::var("PATH") {
            paths.extend(std::env::split_paths(&p));
        }
        std::env::join_paths(paths).unwrap()
    };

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
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1
[sources.aaaaaaaa.pi]
enabled = false
[sources.aaaaaaaa.pig]
enabled = false
[sources.aaaaaaaa.opencode]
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
/shards/**/*.cbor.zst filter=lfs
/media/**/*.pack.zst filter=lfs
",
    )
    .unwrap();
    let repo = Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();

    // install hooks
    let install = std::process::Command::new(&atrain)
        .args([
            "--repo",
            dir.path().to_str().unwrap(),
            "git",
            "hook-install",
        ])
        .output()
        .unwrap();
    assert!(
        install.status.success(),
        "hook-install failed: {:?}",
        String::from_utf8_lossy(&install.stderr)
    );

    // Commit with valid repo should succeed.
    std::fs::write(
        dir.path().join("f.txt"),
        b"x
",
    )
    .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .arg("add")
        .arg("f.txt")
        .output()
        .unwrap();
    let ok = std::process::Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .arg("commit")
        .arg("-m")
        .arg("ok")
        .env("PATH", path_with_bin(atrain.parent().unwrap()))
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "commit should succeed with valid preflight: {:?}",
        String::from_utf8_lossy(&ok.stderr)
    );

    // Break preflight: remove .gitattributes.
    std::fs::remove_file(dir.path().join(".gitattributes")).unwrap();
    std::fs::write(
        dir.path().join("g.txt"),
        b"y
",
    )
    .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .arg("add")
        .arg("g.txt")
        .output()
        .unwrap();
    let blocked = std::process::Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .arg("commit")
        .arg("-m")
        .arg("blocked")
        .env("PATH", path_with_bin(atrain.parent().unwrap()))
        .output()
        .unwrap();
    assert!(
        !blocked.status.success(),
        "commit should be blocked when preflight fails"
    );
    let out = String::from_utf8_lossy(&blocked.stderr);
    assert!(out.contains("pre-commit check failed"), "{}", out);
}

#[test]
fn preflight_refuses_oversized_shard_and_blocks_commit() {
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
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1
[seal]
shard_hard_max_bytes = 100
commit_absolute_max_bytes = 100
[sources.aaaaaaaa.pi]
enabled = false
[sources.aaaaaaaa.pig]
enabled = false
[sources.aaaaaaaa.opencode]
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
    let shard = repo.shard_dir().join("big.jsonl.zst");
    std::fs::write(&shard, vec![0u8; 200]).unwrap();
    std::fs::write(
        repo.index_path(),
        r#"{"shard_id":"big","path":"atrain/shards/big.jsonl.zst","record_codec":"jsonl","compression":"zstd","tool_version":"0","created_at":1,"source_kinds":[],"logical_sha256":"aaa","file_sha256":"bbb","bytes":200,"uncompressed_bytes":200,"record_count":1,"session_count":1,"session_first_started_at":1,"session_last_started_at":1}
"#,
    )
    .unwrap();

    // git check reports the over-cap shard.
    let report = git_check(&repo).unwrap();
    assert!(
        !report.ok,
        "check should report over-cap shard: {:?}",
        report
    );
    assert!(report.checks.iter().any(|c| c.name == "shards" && !c.ok));

    // git commit is blocked by preflight (rollback: no commit created).
    let err = git_commit_cmd(&repo, Some("test: blocked")).unwrap_err();
    assert!(err.to_string().contains("exceeds hard cap"), "{err}");

    // No commit exists in the repo.
    let log = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .arg("log")
        .arg("--oneline")
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&log.stdout).trim().is_empty(),
        "no commit should exist after a refused commit"
    );
}
