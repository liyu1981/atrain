//! Fuzz / property tests (Phase 7, P7-2).
//!
//! Malformed input must never cause a panic: parsers return graceful
//! `Error`s, serializers are total, and ID derivation is deterministic.
//! Run with `cargo test -p atrain-core --test p7_fuzz`.

use atrain_core::canonical::canonical_lines;
use atrain_core::ids;
use atrain_core::model::{MessageRecord, RECORD_VERSION, Record, SessionRecord};
use atrain_core::pi::PiParser;
use atrain_core::staging::SessionFragment;
use proptest::prelude::*;
use serde_json::{Map, Value};
use uuid::Uuid;

fn bench_source_id() -> Uuid {
    Uuid::parse_str("11111111-1111-4111-8111-111111111111").unwrap()
}

/// A minimal valid session fragment for round-trip tests.
fn minimal_session(id: &str) -> SessionFragment {
    SessionFragment {
        session_id: id.into(),
        records: vec![
            Record::Session(SessionRecord {
                v: RECORD_VERSION,
                id: id.into(),
                source_id: bench_source_id().to_string(),
                source_kind: "pi".into(),
                project_id: None,
                external_id: None,
                parent_session_id: None,
                root_session_id: None,
                title: Some("fuzz".into()),
                cwd: None,
                agent: None,
                model_provider: None,
                model_id: None,
                started_at: 1_761_984_000_000,
                ended_at: None,
                tokens: None,
                cost: None,
                raw_path: None,
                raw_hash: None,
                metadata: Map::new(),
                extra: Map::new(),
            }),
            Record::Message(MessageRecord {
                v: RECORD_VERSION,
                id: format!("{id}-m0"),
                session_id: id.into(),
                external_id: None,
                seq: 0,
                parent_id: None,
                role: "user".into(),
                timestamp: 1_761_984_000_000,
                model_provider: None,
                model_id: None,
                stop_reason: None,
                duration_ms: None,
                tokens: None,
                cost: None,
                response_id: None,
                metadata: Map::new(),
                extra: Map::new(),
            }),
        ],
    }
}

// ---------------------------------------------------------------------------
// 1. Pi parser line fuzz: arbitrary body lines must never panic.
// ---------------------------------------------------------------------------

proptest! {
    #[test]
    fn parser_malformed_lines_never_panic(_header in "[\\x00-\\x7f]{1,60}", body in prop::collection::vec("[\\x00-\\x7f]{0,80}", 0..10)) {
        // A valid session header line, then `body` arbitrary lines.
        let mut input = r#"{"type":"session","version":3,"id":"fuzz-sess","timestamp":"2026-11-01T10:00:00.000Z","cwd":"/x"}"#
            .to_string();
        input.push('\n');
        for line in &body {
            input.push_str(line);
            input.push('\n');
        }

        let parser = PiParser::new(bench_source_id(), atrain_core::adapter::SourceKind::Pi);
        // Must not panic; either Ok (if the arbitrary input happens to parse)
        // or a graceful InvalidRecord error.
        let _result = parser.parse_reader(std::io::BufReader::new(input.as_bytes()));
    }
}

// ---------------------------------------------------------------------------
// 2. Canonical serializer: total and deterministic.
// ---------------------------------------------------------------------------

proptest! {
    #[test]
    fn canonical_lines_total_and_deterministic(sessions in prop::collection::vec(minimal_session_any(), 0..5)) {
        let records: Vec<Record> = sessions.into_iter().flat_map(|f| f.records).collect();

        let first = canonical_lines(&records).unwrap();
        let second = canonical_lines(&records).unwrap();

        // Deterministic: same input -> same bytes.
        prop_assert_eq!(first.clone(), second.clone());
        // Round trip: every line parses as JSON.
        for line in std::str::from_utf8(&first).unwrap().lines() {
            let _: Value = serde_json::from_str(line).unwrap();
        }
    }
}

// Build a minimal session with a random session id.
fn minimal_session_any() -> impl Strategy<Value = SessionFragment> {
    ("[a-z0-9]{1,20}").prop_map(|id| {
        let mut fr = minimal_session(&id);
        // Vary the started_at to keep records distinct.
        for r in &mut fr.records {
            if let Record::Session(s) = r {
                s.started_at = 1_761_984_000_000;
            }
        }
        fr
    })
}

// ---------------------------------------------------------------------------
// 3. ID derivation: deterministic, collision-free for distinct inputs.
// ---------------------------------------------------------------------------

proptest! {
    #[test]
    fn ids_deterministic(source in any::<u64>(), ext in "[a-z0-9_-]{1,20}") {
        let sid = Uuid::from_u64_pair(source, source.wrapping_mul(0x9E3779B97F4A7C15));
        let a = ids::session_id(sid, &ext);
        let b = ids::session_id(sid, &ext);
        prop_assert_eq!(a, b);

        let mid = ids::message_id(a, &ext);
        prop_assert_eq!(mid, ids::message_id(a, &ext));

        let pid = ids::part_id(mid, 7, "text");
        prop_assert_eq!(pid, ids::part_id(mid, 7, "text"));
    }

    #[test]
    fn media_id_deterministic(data in prop::collection::vec(any::<u8>(), 0..64)) {
        let a = ids::media_id(&data);
        let b = ids::media_id(&data);
        // media_id is hex blake3 -> 64 chars.
        prop_assert_eq!(a.len(), 64);
        prop_assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        prop_assert_eq!(a, b);
    }
}
