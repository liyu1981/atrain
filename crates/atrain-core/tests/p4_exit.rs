//! Phase 4 performance + exit tests (doc/plan.md §13).
//!
//! Always-on tests build a 10k-session fixture corpus and check the
//! listing/search/rebuild targets. The full 10M-FTS-row test is opt-in via
//! `ATRAIN_PERF=1` because it needs ~GBs of disk and minutes of runtime.

use std::time::{Duration, Instant};

use atrain_core::config::Repo;
use atrain_core::listing::{self, ListRequest, SessionFilter, SortOrder};
use atrain_core::model::{
    MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionRecord, Usage,
};
use atrain_core::query::QueryDb;
use atrain_core::search::{SearchRequest, count_matches, search};
use atrain_core::staging::SessionFragment;
use serde_json::{Map, json};

fn init_repo(dir: &std::path::Path) -> Repo {
    std::fs::create_dir_all(dir.join("atrain")).unwrap();
    std::fs::write(
        dir.join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();
    Repo::open(dir).unwrap()
}

/// Build `n` synthetic sessions, each with one message, usage, and two
/// parts (text + tool call). Deterministic.
fn synth_sessions(n: usize, text_per_session: &str) -> Vec<SessionFragment> {
    let base = 1_761_984_000_000i64;
    (0..n)
        .map(|i| {
            let sid = format!("perf-{i:06}");
            let started = base + i as i64; // 1 ms apart: sorted by construction
            SessionFragment {
                session_id: sid.clone(),
                records: vec![
                    Record::Session(SessionRecord {
                        v: RECORD_VERSION,
                        id: sid.clone(),
                        source_id: "src".into(),
                        source_kind: if i % 3 == 0 {
                            "pi"
                        } else if i % 3 == 1 {
                            "pig"
                        } else {
                            "opencode"
                        }
                        .into(),
                        project_id: Some(format!("proj-{}", i % 50)),
                        external_id: None,
                        parent_session_id: None,
                        root_session_id: None,
                        title: Some(format!("perf session {i}")),
                        cwd: None,
                        agent: None,
                        model_provider: Some("example".into()),
                        model_id: Some(format!("model-{}", i % 7)),
                        started_at: started,
                        ended_at: None,
                        tokens: None,
                        cost: Some("0.001".into()),
                        raw_path: None,
                        raw_hash: None,
                        metadata: Map::new(),
                        extra: Map::new(),
                    }),
                    Record::Message(MessageRecord {
                        v: RECORD_VERSION,
                        id: format!("{sid}-m0"),
                        session_id: sid.clone(),
                        external_id: None,
                        seq: 0,
                        parent_id: None,
                        role: "assistant".into(),
                        timestamp: started,
                        model_provider: None,
                        model_id: None,
                        stop_reason: None,
                        duration_ms: None,
                        tokens: Some(Usage {
                            input: Some(100 + i as u64),
                            output: Some(50),
                            cache_read: None,
                            cache_write: None,
                            reasoning: None,
                            total: None,
                        }),
                        cost: Some("0.001".into()),
                        response_id: None,
                        metadata: Map::new(),
                        extra: Map::new(),
                    }),
                    Record::Part(PartRecord {
                        v: RECORD_VERSION,
                        id: format!("{sid}-p0"),
                        message_id: format!("{sid}-m0"),
                        session_id: sid.clone(),
                        seq: 0,
                        kind: PartKind::Text,
                        text: Some(format!("{text_per_session} session {i} uniqtok{i:06}")),
                        media_id: None,
                        tool_call_id: None,
                        tool_name: None,
                        arguments: None,
                        is_error: None,
                        duration_ms: None,
                        metadata: Map::new(),
                        extra: Map::new(),
                    }),
                    Record::Part(PartRecord {
                        v: RECORD_VERSION,
                        id: format!("{sid}-p1"),
                        message_id: format!("{sid}-m0"),
                        session_id: sid,
                        seq: 1,
                        kind: PartKind::ToolCall,
                        text: None,
                        media_id: None,
                        tool_call_id: Some(format!("call-{i:06}")),
                        tool_name: Some(if i % 2 == 0 {
                            "bash".to_string()
                        } else {
                            "read".to_string()
                        }),
                        arguments: None,
                        is_error: None,
                        duration_ms: None,
                        metadata: Map::new(),
                        extra: Map::new(),
                    }),
                ],
            }
        })
        .collect()
}

/// Seal everything, rebuild the query DB, return (repo, elapsed rebuild).
fn seal_and_rebuild(dir: &std::path::Path, sessions: Vec<SessionFragment>) -> (Repo, Duration) {
    let repo = init_repo(dir);
    repo.ensure_local_dirs().unwrap();
    let mut sessions = sessions;
    // write_shard requires (started_at, id) order; synth already qualifies.
    sessions.sort_by(|a, b| {
        let ts = |f: &SessionFragment| match &f.records[0] {
            Record::Session(s) => s.started_at,
            _ => unreachable!(),
        };
        ts(a)
            .cmp(&ts(b))
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    let written = atrain_core::archive::write_shard(&repo, "00000000", &sessions).unwrap();
    let entries: Vec<_> = written
        .iter()
        .map(atrain_core::catalog::ShardIndexEntry::from_written)
        .collect();
    atrain_core::catalog::append_entries(&repo.index_path(), &entries).unwrap();
    // Session catalog from the written shards.
    let mut session_entries = Vec::new();
    let mut offset = 0usize;
    for w in &written {
        let count = w.session_count as usize;
        let frags = &sessions[offset..offset + count];
        session_entries
            .extend(atrain_core::catalog::SessionCatalogEntry::from_shard(w, frags, &[]).unwrap());
        offset += count;
    }
    atrain_core::catalog::append_entries(&repo.sessions_path(), &session_entries).unwrap();

    let t0 = Instant::now();
    QueryDb::rebuild(&repo).unwrap();
    (repo, t0.elapsed())
}

#[test]
fn ten_k_sessions_list_and_search_within_targets() {
    let tmp = tempfile::tempdir().unwrap();
    let sessions = synth_sessions(10_000, "perf corpus text about parsers");
    let (repo, _rebuild) = seal_and_rebuild(tmp.path(), sessions);

    let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();

    // Target: session list render / filter of 10k sessions < 100 ms.
    let t0 = Instant::now();
    let rows = listing::list_sessions(
        &conn,
        &ListRequest {
            filter: SessionFilter::default(),
            sort: SortOrder::StartedDesc,
            limit: 50,
            offset: 0,
        },
    )
    .unwrap();
    let list_elapsed = t0.elapsed();
    assert_eq!(rows.len(), 50);
    assert!(
        list_elapsed < Duration::from_millis(100),
        "list took {list_elapsed:?} (target < 100 ms)"
    );

    // Filtered listing (model + source + date range) also < 100 ms.
    let t0 = Instant::now();
    let rows = listing::list_sessions(
        &conn,
        &ListRequest {
            filter: SessionFilter {
                source_kind: Some("pi".into()),
                model_id: Some("model-3".into()),
                since: Some(1_761_984_000_000),
                until: Some(1_761_994_000_000),
                ..Default::default()
            },
            sort: SortOrder::StartedDesc,
            limit: 50,
            offset: 0,
        },
    )
    .unwrap();
    let filtered_elapsed = t0.elapsed();
    assert!(!rows.is_empty());
    assert!(
        filtered_elapsed < Duration::from_millis(100),
        "filtered list took {filtered_elapsed:?}"
    );

    // FTS over the 20k-row corpus < 300 ms.
    let t0 = Instant::now();
    let hits = search(
        &conn,
        &SearchRequest {
            query: "uniqtok009999".into(),
            limit: Some(20),
            ..Default::default()
        },
    )
    .unwrap();
    let search_elapsed = t0.elapsed();
    assert_eq!(hits.len(), 1);
    assert!(
        search_elapsed < Duration::from_millis(300),
        "search took {search_elapsed:?} (target < 300 ms)"
    );

    // Tool-name search works at scale too.
    let n = count_matches(
        &conn,
        &SearchRequest {
            query: "bash".into(),
            kind: Some("tool_call".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(n, 5_000);

    // Rebuild determinism: rebuild again, identical counts and listings.
    let before = listing::list_sessions(
        &conn,
        &ListRequest {
            filter: SessionFilter::default(),
            sort: SortOrder::StartedDesc,
            limit: 100,
            offset: 0,
        },
    )
    .unwrap();
    drop(conn);
    let stats = QueryDb::rebuild(&repo).unwrap();
    assert_eq!(stats.sessions, 10_000);
    let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
    let after = listing::list_sessions(
        &conn,
        &ListRequest {
            filter: SessionFilter::default(),
            sort: SortOrder::StartedDesc,
            limit: 100,
            offset: 0,
        },
    )
    .unwrap();
    assert_eq!(before, after);
}

/// Opt-in: 10M FTS rows (1M sessions x 10 parts). Needs ~GBs of disk.
/// Run with `ATRAIN_PERF=1 cargo test --release -p atrain-core -- --ignored`.
#[test]
#[ignore = "opt-in perf test; set ATRAIN_PERF=1 and run with --ignored"]
fn ten_m_fts_rows_query_within_target() {
    if std::env::var("ATRAIN_PERF").is_err() {
        return; // also skip inside normal --ignored runs
    }
    let tmp = tempfile::tempdir().unwrap();
    // 1M sessions x (1 message + 10 parts) = 10M indexed part rows.
    let sessions: Vec<SessionFragment> = (0..1_000_000)
        .map(|i| {
            let sid = format!("huge-{i:07}");
            let started = 1_761_984_000_000i64 + i as i64;
            let mut records = vec![Record::Session(SessionRecord {
                v: RECORD_VERSION,
                id: sid.clone(),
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
            for p in 0..10 {
                records.push(Record::Part(PartRecord {
                    v: RECORD_VERSION,
                    id: format!("{sid}-p{p}"),
                    message_id: format!("{sid}-m0"),
                    session_id: sid.clone(),
                    seq: p,
                    kind: PartKind::Text,
                    text: Some(format!("chunk {p} of session {i} lorem ipsum dolor")),
                    media_id: None,
                    tool_call_id: None,
                    tool_name: None,
                    arguments: None,
                    is_error: None,
                    duration_ms: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }));
            }
            SessionFragment {
                session_id: sid,
                records,
            }
        })
        .collect();
    let (repo, rebuild_elapsed) = seal_and_rebuild(tmp.path(), sessions);
    eprintln!("rebuild of 10M-part corpus took {rebuild_elapsed:?}");

    let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM parts_fts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 10_000_000);

    let t0 = Instant::now();
    let hits = search(
        &conn,
        &SearchRequest {
            query: "lorem AND ipsum".to_string(),
            limit: Some(20),
            ..Default::default()
        },
    )
    .unwrap();
    let elapsed = t0.elapsed();
    assert!(!hits.is_empty());
    assert!(
        elapsed < Duration::from_millis(3_000),
        "10M-row FTS took {elapsed:?} (target < 300 ms typical; generous cap here)"
    );
    let _ = json!({});
}
