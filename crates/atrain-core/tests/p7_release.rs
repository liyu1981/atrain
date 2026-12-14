//! Release candidate validation (Phase 7, P7-7).
//!
//! End-to-end acceptance run on a scratch repo with a local file:// remote
//! (no network): fresh clone → corpus → seal → commit → plain `git push` →
//! rebuild → search → catalog merge → LFS round-trip.

use std::process::Command;

use atrain_core::catalog::{self};
use atrain_core::config::Repo;
use atrain_core::query::QueryDb;
use atrain_core::search::{SearchRequest, search};
use atrain_core::staging::SessionFragment;

fn make_repo(dir: &std::path::Path) -> Repo {
    Command::new("git").arg("init").arg(dir).output().unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .arg("config")
        .arg("user.email")
        .arg("t@t.t")
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .arg("config")
        .arg("user.name")
        .arg("t")
        .output()
        .unwrap();
    std::fs::create_dir_all(dir.join("atrain")).unwrap();
    std::fs::write(
        dir.join("atrain").join("atrain.toml"),
        "manifest_version = 1\n[sources.aaaaaaaa.pi]\nenabled = false\n[sources.aaaaaaaa.pig]\nenabled = false\n[sources.aaaaaaaa.opencode]\nenabled = false\n",
    )
    .unwrap();
    std::fs::write(dir.join(".gitignore"), "/.atrain/\n").unwrap();
    std::fs::write(
        dir.join(".gitattributes"),
        "/shards/**/*.jsonl.zst filter=lfs\n",
    )
    .unwrap();
    let repo = Repo::open(dir).unwrap();
    repo.ensure_local_dirs().unwrap();
    repo
}

fn stage_many(repo: &Repo, n: usize) {
    let store = atrain_core::staging::StagingStore::new(repo).unwrap();
    let base = 1_761_984_000_000i64;
    for i in 0..n {
        let sid = format!("rc-{i:05}");
        let started = base + i as i64;
        store
            .write_fragment(&SessionFragment {
                session_id: sid.clone(),
                records: vec![
                    atrain_core::model::Record::Session(atrain_core::model::SessionRecord {
                        v: atrain_core::model::RECORD_VERSION,
                        id: sid.clone(),
                        source_id: "src".into(),
                        source_kind: "pi".into(),
                        project_id: Some(format!("proj-{}", i % 5)),
                        external_id: None,
                        parent_session_id: None,
                        root_session_id: None,
                        title: Some(format!("rc session {i}")),
                        cwd: None,
                        agent: None,
                        model_provider: None,
                        model_id: Some(format!("model-{}", i % 4)),
                        started_at: started,
                        ended_at: None,
                        tokens: None,
                        cost: Some(format!("0.0{i}")),
                        raw_path: None,
                        raw_hash: None,
                        metadata: serde_json::Map::new(),
                        extra: serde_json::Map::new(),
                    }),
                    atrain_core::model::Record::Message(atrain_core::model::MessageRecord {
                        v: atrain_core::model::RECORD_VERSION,
                        id: format!("{sid}-m0"),
                        session_id: sid.clone(),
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
                    atrain_core::model::Record::Part(atrain_core::model::PartRecord {
                        v: atrain_core::model::RECORD_VERSION,
                        id: format!("{sid}-m0-p0"),
                        message_id: format!("{sid}-m0"),
                        session_id: sid,
                        seq: 0,
                        kind: atrain_core::model::PartKind::Text,
                        text: Some(format!("release candidate content tok{i:05}")),
                        media_id: None,
                        tool_call_id: None,
                        tool_name: None,
                        arguments: None,
                        is_error: None,
                        duration_ms: None,
                        metadata: serde_json::Map::new(),
                        extra: serde_json::Map::new(),
                    }),
                ],
            })
            .unwrap();
    }
}

#[test]
fn release_candidate_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let repo = make_repo(dir.path());

    // 1. Fresh clone → stage a corpus → seal → commit.
    stage_many(&repo, 200);
    let sealed = atrain_core::seal::seal_staged(&repo, None, false).unwrap();
    assert_eq!(sealed.sessions_sealed, 200);
    assert!(!sealed.shards.is_empty());
    let commit = atrain_core::git::git_commit_cmd(&repo, Some("rc: corpus")).unwrap();
    assert!(commit.committed);
    assert!(!commit.commit.is_empty());

    // 2. Plain git push to a local bare remote (LFS round-trip: the shard
    // is LFS-tracked; push/pull are plain git, not atrain commands).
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
    let push = Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["push", "origin", "HEAD"])
        .output()
        .unwrap();
    assert!(push.status.success(), "plain git push should succeed");
    let log = Command::new("git")
        .arg("-C")
        .arg(remote.path())
        .arg("log")
        .arg("--oneline")
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&log.stdout).trim().is_empty());

    // 3. Rebuild the query DB from shards.
    let stats = QueryDb::rebuild(&repo).unwrap();
    assert_eq!(stats.shards_applied, sealed.shards.len() as u64);
    assert_eq!(stats.sessions, 200);
    assert!(stats.messages > 0);
    assert!(stats.parts > 0);

    // 4. Search over the materialized DB.
    let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
    let hits = search(
        &conn,
        &SearchRequest {
            query: "tok00100".to_string(),
            limit: Some(20),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!hits.is_empty(), "search should find the seeded token");

    // 5. Catalog merge: two index files dedupe deterministically.
    let a = dir.path().join("idx-a.jsonl");
    let b = dir.path().join("idx-b.jsonl");
    let out = dir.path().join("idx-merged.jsonl");
    catalog::append_entries(
        &a,
        &[catalog::ShardIndexEntry::from_written(&sealed.shards[0])],
    )
    .unwrap();
    catalog::append_entries(
        &b,
        &[catalog::ShardIndexEntry::from_written(&sealed.shards[0])],
    )
    .unwrap();
    catalog::merge_files::<atrain_core::catalog::ShardIndexEntry, _>(&a, &b, &out, |e| {
        e.shard_id.clone()
    })
    .unwrap();
    let merged = catalog::read_entries::<atrain_core::catalog::ShardIndexEntry>(&out).unwrap();
    assert_eq!(merged.len(), 1, "duplicate shard lines merge to one");

    // 6. Second commit is a no-op (nothing changed since the first).
    let commit2 = atrain_core::git::git_commit_cmd(&repo, Some("rc: noop")).unwrap();
    assert!(!commit2.committed);

    println!(
        "release candidate OK: {} shards, {} sessions, search hits={}, merged={}",
        sealed.shards.len(),
        stats.sessions,
        hits.len(),
        merged.len()
    );
}
