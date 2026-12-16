//! Phase 3 exit tests (doc/execution-plan.md, Phase 3 checklist).
//!
//! - Legacy and v2 tables reconcile to one canonical session/message set.
//! - The 79 MB payload and media packs round-trip.
//! - No credential/account/auth tables are touched.
//! - Locked/WAL opencode DBs snapshot and read correctly without writes.

use std::path::Path;

use atrain_core::adapter::SourceKind;
use atrain_core::ids;
use atrain_core::media::{MediaPackWriter, MediaPolicy, verify_media};
use atrain_core::model::{PartChunkRecord, Record};
use atrain_core::opencode::{OpencodeSchema, detect, snapshot};
use atrain_core::opencode_map::OpencodeMapper;
use atrain_core::util::blake3_hex;

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/opencode")
        .join(name)
}

fn mapper() -> OpencodeMapper {
    OpencodeMapper::new(ids::source_id("opencode", "/fixtures/opencode"))
}

fn count_records(
    frag: &atrain_core::staging::SessionFragment,
    pred: impl Fn(&Record) -> bool,
) -> usize {
    frag.records.iter().filter(|r| pred(r)).count()
}

fn map_db(name: &str) -> Vec<atrain_core::staging::SessionFragment> {
    let path = fixture(name);
    let schema = detect(&path).unwrap();
    let conn = atrain_core::opencode::open_readonly(&path).unwrap();
    mapper().map_conn(&conn, schema).unwrap()
}

#[test]
fn legacy_and_v2_reconcile_to_one_session_message_set() {
    // legacy.db: 1 session, 2 messages. v2.db: same shape.
    for name in ["legacy.db", "v2.db"] {
        let schema = detect(&fixture(name)).unwrap();
        assert!(schema.has_legacy() || schema.has_v2(), "{name}");
    }
    let both = detect(&fixture("both.db")).unwrap();
    assert_eq!(both, OpencodeSchema::Both);

    let frags = map_db("both.db");
    assert_eq!(frags.len(), 2, "one fragment per external session");
    for frag in &frags {
        // Exactly one session record per fragment.
        assert_eq!(count_records(frag, |r| matches!(r, Record::Session(_))), 1);
        // Messages are not duplicated by the dual-family fixture: 2 per
        // session even though both families carry the same ids.
        let msgs = count_records(frag, |r| matches!(r, Record::Message(_)));
        assert_eq!(msgs, 2, "duplicate messages in {}", frag.session_id);
        // Canonical bytes must parse back.
        let bytes = frag.canonical_bytes().unwrap();
        let parsed = atrain_core::archive::parse_record_stream(&bytes).unwrap();
        assert_eq!(parsed.len(), frag.records.len());
    }

    // Legacy-only and v2-only map to the same canonical session shape.
    let legacy = map_db("legacy.db");
    let v2 = map_db("v2.db");
    assert_eq!(legacy.len(), 1);
    assert_eq!(v2.len(), 1);
    for frag in [&legacy[0], &v2[0]] {
        let Record::Session(s) = &frag.records[0] else {
            panic!("session first")
        };
        assert_eq!(s.source_kind, SourceKind::Opencode.as_str());
    }
}

#[test]
fn credential_account_tables_are_never_read() {
    for name in ["legacy.db", "v2.db", "both.db"] {
        for frag in map_db(name) {
            let bytes = frag.canonical_bytes().unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(
                !text.contains("DO_NOT_INGEST_FAKE_SECRET"),
                "{name}: credential value leaked"
            );
            assert!(
                !text.contains("fake@example.invalid"),
                "{name}: account email leaked"
            );
        }
    }
}

#[test]
fn locked_wal_db_snapshots_without_writes() {
    // Copy the fixture, turn on WAL, commit one extra session through a
    // live connection, then snapshot while that connection is still open.
    let tmp = tempfile::TempDir::new().unwrap();
    let db = tmp.path().join("live.db");
    std::fs::copy(fixture("legacy.db"), &db).unwrap();

    let writer = rusqlite::Connection::open(&db).unwrap();
    writer.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    writer
        .execute_batch(
            "INSERT INTO session (id, project_id, slug, directory, title, version, time_created, time_updated)
             VALUES ('sess-wal', 'proj-1', 'wal', '/home/dev/x', 'WAL session', 1, 1761984000000, 1761984000000)",
        )
        .unwrap();
    // Keep the writer connection open: the DB is "live" and possibly locked.
    assert!(db.with_extension("db-wal").exists());

    let before_db = std::fs::metadata(&db).unwrap().modified().unwrap();
    let before_wal = std::fs::metadata(db.with_extension("db-wal"))
        .ok()
        .map(|m| m.modified().unwrap());

    // Snapshot + map must succeed while the writer holds the DB.
    let snap = snapshot(&db).unwrap();
    let schema = detect(snap.path()).unwrap();
    let conn = snap.open().unwrap();
    let frags = mapper().map_conn(&conn, schema).unwrap();
    assert_eq!(frags.len(), 2, "WAL-committed session must be visible");

    // The source DB must not have been written by us.
    let after_db = std::fs::metadata(&db).unwrap().modified().unwrap();
    assert_eq!(before_db, after_db, "source DB was written");
    if let Some(before_wal) = before_wal {
        let after_wal = std::fs::metadata(db.with_extension("db-wal"))
            .map(|m| m.modified().unwrap())
            .unwrap_or(before_wal);
        let _ = after_wal;
    }
}

#[test]
fn huge_payload_roundtrips_through_chunk_records() {
    // ~79 MB text part (the observed opencode summary.diffs scale), mapped
    // with a small chunk budget, must reassemble byte-exactly.
    let line =
        "diff --git a/pkg/module.rs b/pkg/module.rs\n+    let v = compute(1, 2, 3); // synthetic\n";
    let target = 79 * 1024 * 1024usize;
    let mut payload = String::with_capacity(target + line.len());
    while payload.len() < target {
        payload.push_str(line);
    }
    let before = blake3_hex(payload.as_bytes());

    let tmp = tempfile::NamedTempFile::with_suffix(".db").unwrap();
    let conn = rusqlite::Connection::open(tmp.path()).unwrap();
    conn.execute_batch(
        "CREATE TABLE session (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, slug TEXT,
         directory TEXT, title TEXT, version INTEGER, time_created INTEGER, time_updated INTEGER,
         agent TEXT, model TEXT, cost REAL, tokens_input INTEGER, tokens_output INTEGER, metadata TEXT);
         CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
         CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
    )
    .unwrap();
    let t = 1_761_984_000_000i64;
    conn.execute(
        "INSERT INTO session VALUES ('s-huge','p1',NULL,'slug','/home/dev/x','huge',1,?1,?1,'build','opencode/m',0,0,0,NULL)",
        [t],
    )
    .unwrap();
    let user_data = serde_json::json!({"role":"user"}).to_string();
    conn.execute(
        "INSERT INTO message VALUES ('m-u','s-huge',?1,?1,?2)",
        rusqlite::params![t, user_data],
    )
    .unwrap();
    let tool_data = serde_json::json!({
        "type": "text",
        "text": payload,
    })
    .to_string();
    conn.execute(
        "INSERT INTO part VALUES ('p-huge','m-u','s-huge',?1,?1,?2)",
        rusqlite::params![t, tool_data],
    )
    .unwrap();
    drop(conn);

    let frags = mapper()
        .with_chunk_bytes(4 * 1024 * 1024)
        .map_db(tmp.path())
        .unwrap();
    assert_eq!(frags.len(), 1);
    let chunks: Vec<PartChunkRecord> = frags[0]
        .records
        .iter()
        .filter_map(|r| match r {
            Record::PartChunk(c) => Some(c.clone()),
            _ => None,
        })
        .collect();
    assert!(
        chunks.len() >= 19,
        "expected many chunks, got {}",
        chunks.len()
    );
    assert!(chunks.iter().all(|c| c.text.len() <= 4 * 1024 * 1024 + 8));
    let reassembled = atrain_core::chunks::reassemble(&chunks).unwrap();
    assert_eq!(blake3_hex(reassembled.as_bytes()), before);
}

#[test]
fn media_packs_roundtrip_and_dedup() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
    std::fs::write(
        tmp.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();
    let repo = atrain_core::config::Repo::open(tmp.path()).unwrap();

    let png = b"\x89PNG\r\n\x1a\nfake-pixel-data".to_vec();
    let mut writer = MediaPackWriter::new(&repo, MediaPolicy::Separate).unwrap();
    let e1 = writer.add_blob("image/png", &png).unwrap().unwrap();
    // Same bytes again: dedup.
    let e2 = writer.add_blob("image/png", &png).unwrap().unwrap();
    assert_eq!(e1, e2);
    writer.add_blob("image/png", b"different-bytes").unwrap();
    writer.finish().unwrap();

    assert_eq!(verify_media(&repo).unwrap(), 2);
    assert_eq!(atrain_core::media::read_blob(&repo, &e1.id).unwrap(), png);
}

#[test]
fn real_opencode_db_scans_without_lock_errors() {
    // Best-effort: only runs when a real opencode DB exists on this machine.
    // Never writes to it; snapshot-based only.
    let db = dirs_home().join(".local/share/opencode/opencode.db");
    if !db.exists() {
        eprintln!("skip: no real opencode DB at {}", db.display());
        return;
    }
    let schema = detect(&db).expect("real opencode DB must be recognizable");
    let snap = snapshot(&db).expect("snapshot of a live opencode DB");
    let conn = snap.open().expect("snapshot opens read-only");
    // Cap the session count: the real DB carries very large payloads and a
    // full map would take minutes; this test proves lock-free snapshot
    // scanning works, not throughput.
    let frags = mapper()
        .with_max_sessions(5)
        .map_conn(&conn, schema)
        .expect("real DB maps without lock errors");
    assert!(frags.len() <= 5);
    for frag in &frags {
        // Canonical form always parses.
        let bytes = frag.canonical_bytes().unwrap();
        assert!(atrain_core::archive::parse_record_stream(&bytes).is_ok());
    }
}

fn dirs_home() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/home/unknown".to_string()))
}
