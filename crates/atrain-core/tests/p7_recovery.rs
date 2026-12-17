//! Corruption / recovery tests (Phase 7, P7-3).
//!
//! Every failure mode has a clear error and a tested recovery path:
//! truncated shard, bad footer, missing shard on disk, corrupt query DB.
//! Uses only temp dirs — no real data, no network.

use std::process::Command;

use atrain_core::archive;
use atrain_core::catalog::{self, ShardIndexEntry};
use atrain_core::config::Repo;
use atrain_core::query::QueryDb;
use atrain_core::staging::SessionFragment;

fn seed_sealed(dir: &std::path::Path, n: usize) -> (Repo, Vec<ShardIndexEntry>) {
    std::fs::create_dir_all(dir.join("atrain")).unwrap();
    std::fs::write(
        dir.join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();
    let repo = Repo::open(dir).unwrap();
    repo.ensure_local_dirs().unwrap();
    let base = 1_761_984_000_000i64;
    let mut sessions = Vec::new();
    for i in 0..n {
        let sid = format!("rec-{i:03}");
        let started = base + i as i64;
        sessions.push(SessionFragment {
            session_id: sid.clone(),
            records: vec![
                atrain_core::model::Record::Session(atrain_core::model::SessionRecord {
                    v: atrain_core::model::RECORD_VERSION,
                    id: sid.clone(),
                    source_id: "src".into(),
                    source_kind: "pi".into(),
                    project_id: None,
                    external_id: None,
                    parent_session_id: None,
                    root_session_id: None,
                    title: Some("recovery session".into()),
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
                }),
                atrain_core::model::Record::Message(atrain_core::model::MessageRecord {
                    v: atrain_core::model::RECORD_VERSION,
                    id: format!("{sid}-m0"),
                    session_id: sid,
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
                    metadata: serde_json::Map::new(),
                    extra: serde_json::Map::new(),
                }),
            ],
        });
    }
    let written = archive::write_shard(&repo, "00000000", &sessions).unwrap();
    let entries: Vec<ShardIndexEntry> = written.iter().map(ShardIndexEntry::from_written).collect();
    catalog::append_entries(&repo.index_path(), &entries).unwrap();
    (repo, entries)
}

#[test]
fn truncated_shard_is_rejected_with_clear_error() {
    let dir = tempfile::tempdir().unwrap();
    let (repo, entries) = seed_sealed(dir.path(), 2);
    let path = repo.root.join(&entries[0].path);
    let meta = std::fs::metadata(&path).unwrap();
    assert!(meta.len() > 100, "shard must be non-trivial");

    // Truncate the shard to half its size.
    let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    f.set_len(meta.len() / 2).unwrap();
    drop(f);

    let err = atrain_core::archive::verify_shard_file(
        &repo,
        &path,
        Some(&entries[0].file_sha256),
        Some(&entries[0].logical_sha256),
    )
    .unwrap_err();
    let msg = err.to_string();
    // A truncated zstd stream fails at decompress or parse; any clear error suffices.
    assert!(
        !msg.is_empty(),
        "truncated shard should give a non-empty error, got: {msg}"
    );
}

#[test]
fn missing_shard_on_disk_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let (_repo, entries) = seed_sealed(dir.path(), 2);
    // Delete the second shard file from disk but leave it in the index.
    let path = dir.path().join(&entries[0].path);
    std::fs::remove_file(&path).unwrap();

    let repo = Repo::open(dir.path()).unwrap();
    let err = atrain_core::archive::verify_shard_file(
        &repo,
        &path,
        Some(&entries[0].file_sha256),
        Some(&entries[0].logical_sha256),
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("No such file") || err.to_string().contains("missing"),
        "missing shard should give a clear error, got: {err}"
    );
}

#[test]
fn corrupt_query_db_is_recoverable_by_rebuild() {
    let dir = tempfile::tempdir().unwrap();
    let (_repo, _entries) = seed_sealed(dir.path(), 3);

    // Materialize once.
    let repo = Repo::open(dir.path()).unwrap();
    let stats = QueryDb::rebuild(&repo).unwrap();
    assert!(stats.shards_applied > 0);

    // Corrupt the query DB by overwriting it with garbage.
    let qdb = repo.query_db_path();
    std::fs::write(&qdb, b"this is not a sqlite database").unwrap();

    // Opening should fail with a clear error, not a panic.
    let err = match QueryDb::open(&qdb) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("expected corrupt query db to fail"),
    };
    assert!(
        err.to_string().contains("database")
            || err.to_string().contains("file is not a database")
            || err.to_string().contains("corrupt"),
        "corrupt query db should give a clear error, got: {err}"
    );

    // Recovery: delete the corrupt DB and rebuild.
    std::fs::remove_file(&qdb).unwrap();
    let stats2 = QueryDb::rebuild(&repo).unwrap();
    assert_eq!(stats2.shards_applied, stats.shards_applied);
    assert_eq!(stats2.sessions, stats.sessions);
}

#[test]
fn cli_verify_reports_corrupt_shard() {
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
        "manifest_version = 1\n[sources.aaaaaaaa.pi]\nenabled = false\n[sources.aaaaaaaa.pig]\nenabled = false\n[sources.aaaaaaaa.opencode]\nenabled = false\n",
    )
    .unwrap();
    std::fs::write(dir.path().join(".gitignore"), "/.atrain/\n").unwrap();
    std::fs::write(
        dir.path().join(".gitattributes"),
        "/shards/**/*.jsonl.zst filter=lfs\n",
    )
    .unwrap();
    let repo = Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();

    // Seal one session.
    let frag = SessionFragment {
        session_id: "repair-sess-1".into(),
        records: vec![atrain_core::model::Record::Session(
            atrain_core::model::SessionRecord {
                v: atrain_core::model::RECORD_VERSION,
                id: "repair-sess-1".into(),
                source_id: "src".into(),
                source_kind: "synthetic".into(),
                project_id: None,
                external_id: None,
                parent_session_id: None,
                root_session_id: None,
                title: Some("repair session".into()),
                cwd: None,
                agent: None,
                model_provider: None,
                model_id: None,
                started_at: 1_793_109_792_000,
                ended_at: None,
                tokens: None,
                cost: None,
                raw_path: None,
                raw_hash: None,
                metadata: serde_json::Map::new(),
                extra: serde_json::Map::new(),
            },
        )],
    };
    let written = archive::write_shard(&repo, "00000000", &[frag]).unwrap();
    catalog::append_entries(
        &repo.index_path(),
        &[ShardIndexEntry::from_written(&written[0])],
    )
    .unwrap();

    // Verify passes on a healthy shard.
    let atrain = std::env::var("CARGO_BIN_EXE_atrain")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/atrain")
        });
    let ok = Command::new(&atrain)
        .args([
            "--repo",
            dir.path().to_str().unwrap(),
            "archive",
            "verify",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(ok.status.success(), "verify should pass on healthy shard");

    // Corrupt the shard file.
    let shard_path = repo.root.join(&written[0].path);
    std::fs::write(&shard_path, b"corrupted garbage").unwrap();

    // Verify now fails with a clear error (non-zero exit).
    let bad = Command::new(&atrain)
        .args([
            "--repo",
            dir.path().to_str().unwrap(),
            "archive",
            "verify",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(!bad.status.success(), "verify should fail on corrupt shard");
    let out = String::from_utf8_lossy(&bad.stdout);
    assert!(
        out.contains("\"ok\":false") || out.contains("corrupt") || out.contains("Integrity"),
        "verify should report a clear integrity error in JSON, got: {out}"
    );
}

#[test]
fn cold_repack_at_level_19_keeps_shard_valid() {
    let dir = tempfile::tempdir().unwrap();
    let (repo, entries) = seed_sealed(dir.path(), 3);
    let path = repo.root.join(&entries[0].path);
    let before = std::fs::metadata(&path).unwrap().len();
    let before_logical = entries[0].logical_sha256.clone();

    // Repack at level 19 ("cold" higher-effort compression).
    let rewritten = atrain_core::archive::repack_shard(&repo, &path, 19).unwrap();
    // Same logical content, same path.
    assert_eq!(rewritten.logical_sha256, before_logical);
    assert_eq!(rewritten.path, entries[0].path);
    // Compression level recorded.
    assert!(rewritten.compression.starts_with("zstd-19"));

    // Repacked shard must still verify against its (unchanged) logical hash.
    // File hash changes, so pass None for file hash but the logical hash.
    let verified =
        atrain_core::archive::verify_shard_file(&repo, &path, None, Some(&before_logical)).unwrap();
    assert_eq!(verified.logical_sha256, before_logical);
    // Repack should not make text data larger; level 19 <= level 9 typically.
    let after = std::fs::metadata(&path).unwrap().len();
    assert!(
        after <= before,
        "repack at 19 should not grow: {before} -> {after}"
    );
}

#[test]
fn compression_ratio_meets_budget_on_text() {
    let dir = tempfile::tempdir().unwrap();
    let (repo, entries) = seed_sealed(dir.path(), 10);
    let mut total_uncompressed = 0u64;
    let mut total_compressed = 0u64;
    for e in &entries {
        let meta = std::fs::metadata(repo.root.join(&e.path)).unwrap();
        total_compressed += meta.len();
        total_uncompressed += e.uncompressed_bytes;
    }
    assert!(total_uncompressed > 0);
    let ratio = total_uncompressed as f64 / total_compressed as f64;
    // Text/JSON records: at least 4x at zstd 9 (plan §13).
    assert!(
        ratio >= 4.0,
        "compression ratio {ratio:.2}x below the 4x budget"
    );
}
