//! Performance benchmarks (Phase 7, P7-1).
//!
//! Measures parse, canonicalize, compress/seal, materialize, and FTS
//! throughput against synthetic corpora. Run with:
//!   cargo bench -p atrain-core --bench perf

use std::fmt::Write;

use atrain_core::adapter::SourceKind;
use atrain_core::archive::write_shard;
use atrain_core::canonical::canonical_lines;
use atrain_core::config::Repo;
use atrain_core::model::{
    MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionRecord, Usage,
};
use atrain_core::pi::PiParser;
use atrain_core::query::QueryDb;
use atrain_core::search::{SearchRequest, search};
use atrain_core::staging::SessionFragment;
use criterion::{Criterion, criterion_group, criterion_main};
use serde_json::Map;
use std::hint::black_box;
use uuid::Uuid;

fn bench_id() -> Uuid {
    Uuid::parse_str("11111111-1111-4111-8111-111111111111").unwrap()
}

/// Build `n` synthetic sessions, each with 1 message + 3 parts. Records
/// are ordered by started_at so they seal cleanly.
fn synth_sessions(n: usize, text_len: usize) -> Vec<SessionFragment> {
    let base = 1_761_984_000_000i64;
    let filler = "x".repeat(text_len);
    (0..n)
        .map(|i| {
            let sid = format!("bench-{i:06}");
            let started = base + i as i64;
            let mut records = vec![Record::Session(SessionRecord {
                v: RECORD_VERSION,
                id: sid.clone(),
                source_id: bench_id().to_string(),
                source_kind: "pi".into(),
                project_id: Some(format!("proj-{}", i % 10)),
                external_id: None,
                parent_session_id: None,
                root_session_id: None,
                title: Some(format!("bench session {i}")),
                cwd: Some("/home/dev/proj".into()),
                agent: None,
                model_provider: Some("example".into()),
                model_id: Some(format!("model-{}", i % 5)),
                started_at: started,
                ended_at: None,
                tokens: Some(Usage {
                    input: Some(100 + i as u64),
                    output: Some(50),
                    cache_read: None,
                    cache_write: None,
                    reasoning: None,
                    total: None,
                }),
                cost: Some(format!("{}.{:04}", i, i % 1000)),
                raw_path: None,
                raw_hash: None,
                metadata: Map::new(),
                extra: Map::new(),
            })];
            records.push(Record::Message(MessageRecord {
                v: RECORD_VERSION,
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
                tokens: Some(Usage {
                    input: Some(10),
                    output: Some(5),
                    cache_read: None,
                    cache_write: None,
                    reasoning: None,
                    total: None,
                }),
                cost: Some("0.001".into()),
                response_id: None,
                metadata: Map::new(),
                extra: Map::new(),
            }));
            for p in 0..3 {
                records.push(Record::Part(PartRecord {
                    v: RECORD_VERSION,
                    id: format!("{sid}-m0-p{p}"),
                    message_id: format!("{sid}-m0"),
                    session_id: sid.clone(),
                    seq: p,
                    kind: if p == 0 {
                        PartKind::Text
                    } else if p == 1 {
                        PartKind::Thinking
                    } else {
                        PartKind::ToolCall
                    },
                    text: if p == 0 {
                        Some(format!("{filler} session {i} tok{i:06}"))
                    } else if p == 1 {
                        Some(format!("thinking about session {i}"))
                    } else {
                        None
                    },
                    media_id: None,
                    tool_call_id: if p == 2 {
                        Some(format!("call-{i:06}"))
                    } else {
                        None
                    },
                    tool_name: if p == 2 { Some("bash".into()) } else { None },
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
        .collect()
}

/// Seed a repo with `n` sealed sessions and return (repo, fragment_count).
fn seed_sealed(n: usize, text_len: usize) -> (Repo, usize) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();
    let repo = Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();
    let sessions = synth_sessions(n, text_len);
    // Sort by (started_at, id) as write_shard requires.
    let mut sessions = sessions;
    sessions.sort_by(|a, b| {
        let ts = |f: &SessionFragment| match &f.records[0] {
            Record::Session(s) => s.started_at,
            _ => unreachable!(),
        };
        ts(a)
            .cmp(&ts(b))
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    let written = write_shard(&repo, "00000000", &sessions).unwrap();
    let entries: Vec<_> = written
        .iter()
        .map(atrain_core::catalog::ShardIndexEntry::from_written)
        .collect();
    atrain_core::catalog::append_entries(&repo.index_path(), &entries).unwrap();
    let mut session_entries = Vec::new();
    let mut offset = 0usize;
    for w in &written {
        let count = w.session_count as usize;
        session_entries.extend(
            atrain_core::catalog::SessionCatalogEntry::from_shard(
                w,
                &sessions[offset..offset + count],
                &[],
            )
            .unwrap(),
        );
        offset += count;
    }
    atrain_core::catalog::append_entries(&repo.sessions_path(), &session_entries).unwrap();
    (repo, sessions.len())
}

/// Parser: pi parse_reader over synthetic JSONL.
fn bench_parser(c: &mut Criterion) {
    let mut group = c.benchmark_group("parser");
    group.measurement_time(std::time::Duration::from_secs(5));
    for n in [100usize, 1000, 5000] {
        let text_len = 200;
        let mut lines = String::new();
        let sid = "bench-parser";
        writeln!(
            lines,
            r#"{{"type":"session","version":3,"id":"{}","timestamp":"2026-11-01T10:00:00.000Z","cwd":"/home/dev/proj"}}"#,
            sid
        )
        .unwrap();
        for m in 0..n {
            writeln!(
                lines,
                r#"{{"type":"message","id":"m{m}","parentId":null,"timestamp":"2026-11-01T10:00:{m:02}.000Z","role":"user","modelId":"model","content":"{filler}"}}"#,
                m = m,
                filler = "x".repeat(text_len)
            )
            .unwrap();
        }
        let parser = PiParser::new(bench_id(), SourceKind::Pi);
        group.bench_with_input(format!("parse_{n}_sessions"), &lines, |b, lines| {
            b.iter(|| parser.parse_reader(std::io::BufReader::new(black_box(lines.as_bytes()))));
        });
    }
    group.finish();
}

/// Canonical serialization: canonical_lines over all records.
fn bench_canonical(c: &mut Criterion) {
    let mut group = c.benchmark_group("canonical");
    group.measurement_time(std::time::Duration::from_secs(5));
    for n in [100usize, 1000, 5000] {
        let sessions = synth_sessions(n, 200);
        let records: Vec<Record> = sessions
            .iter()
            .flat_map(|f| f.records.iter().cloned())
            .collect();
        let records_slice: &[Record] = &records;
        group.bench_with_input(
            format!("lines_{n}_sessions"),
            records_slice,
            |b, records| {
                b.iter(|| canonical_lines(black_box(records)).unwrap());
            },
        );
    }
    group.finish();
}

/// Seal/compression: write_shard over synthetic fragments.
fn bench_seal(c: &mut Criterion) {
    let mut group = c.benchmark_group("seal");
    group.measurement_time(std::time::Duration::from_secs(10));
    for n in [100usize, 1000] {
        let text_len = 500;
        let sessions = synth_sessions(n, text_len);
        group.bench_with_input(
            format!("write_shard_{n}_sessions"),
            &sessions,
            |b, sessions| {
                let dir = tempfile::tempdir().unwrap();
                std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
                std::fs::write(
                    dir.path().join("atrain").join("atrain.toml"),
                    "manifest_version = 1\n",
                )
                .unwrap();
                let repo = Repo::open(dir.path()).unwrap();
                repo.ensure_local_dirs().unwrap();
                b.iter(|| {
                    write_shard(black_box(&repo), black_box("00000000"), black_box(sessions))
                        .unwrap();
                });
            },
        );
    }
    group.finish();
}

/// Materialization: QueryDb::rebuild from sealed shards.
fn bench_materialize(c: &mut Criterion) {
    let mut group = c.benchmark_group("materialize");
    group.measurement_time(std::time::Duration::from_secs(10));
    for n in [100usize, 1000, 5000] {
        let text_len = 200;
        group.bench_with_input(format!("rebuild_{n}_sessions"), &n, |b, &n| {
            b.iter(|| {
                let (repo, _) = seed_sealed(black_box(n), text_len);
                let _stats = QueryDb::rebuild(black_box(&repo)).unwrap();
            });
        });
    }
    group.finish();
}

/// FTS query over materialized query DB.
fn bench_search(c: &mut Criterion) {
    let mut group = c.benchmark_group("search");
    group.measurement_time(std::time::Duration::from_secs(10));
    for n in [100usize, 1000, 5000] {
        let text_len = 200;
        let (repo, _) = seed_sealed(n, text_len);
        QueryDb::rebuild(&repo).unwrap();
        let conn = rusqlite::Connection::open(repo.query_db_path()).unwrap();
        // Unique token present in every session.
        group.bench_with_input(format!("fts_{n}_sessions"), &conn, |b, conn| {
            b.iter(|| {
                search(
                    black_box(conn),
                    &SearchRequest {
                        query: "tok000001".to_string(),
                        limit: Some(20),
                        ..Default::default()
                    },
                )
                .unwrap()
            });
        });
    }
    group.finish();
}

criterion_group!(
    perf,
    bench_parser,
    bench_canonical,
    bench_seal,
    bench_materialize,
    bench_search
);
criterion_main!(perf);
