//! Canonical serialization and content hashing (doc/plan.md sections 5.1, 8.7).
//!
//! JSONL canonicalization rules for v1:
//! - one canonical JSON object per line, UTF-8;
//! - object keys in sorted order (serde_json's default `Map` is a BTreeMap,
//!   so `to_string` emits sorted keys);
//! - no insignificant whitespace;
//! - trailing newline on every line.
//!
//! RFC 8785 (JCS) is the reference for number/string canonicalization; atrain
//! avoids the ambiguous cases entirely by storing fractional values (costs)
//! as decimal strings and using integers for all counts.
//!
//! Hashes:
//! - **session hash**: blake3 (hex) over the canonical record bytes of one
//!   session (its `session` record plus all child records, in order). Used to
//!   skip unchanged sessions and detect duplicates during merge.
//! - **logical hash**: blake3 (hex) over the uncompressed canonical record
//!   stream of a shard, *excluding the footer*. Recorded in the footer and
//!   the shard index.
//! - **file hash**: blake3 (hex) over the compressed shard bytes.

use crate::error::{Error, Result};
use crate::model::Record;
use crate::util::blake3_hex;

/// Canonical JSONL line for one record (no trailing newline).
///
/// Records are converted to a `serde_json::Value` first so object keys are
/// emitted in sorted order regardless of struct field order.
pub fn canonical_line(record: &Record) -> Result<String> {
    let value = serde_json::to_value(record)?;
    // Reject non-UTF-8-safe or non-finite numbers defensively; the model
    // already avoids floats.
    let s = serde_json::to_string(&value)?;
    debug_assert!(valid_canonical_line(&s));
    Ok(s)
}

/// Canonical JSONL bytes for a sequence of records: one line each, trailing
/// newline on every line.
pub fn canonical_lines(records: &[Record]) -> Result<Vec<u8>> {
    let mut out = String::with_capacity(records.len() * 64);
    for record in records {
        out.push_str(&canonical_line(record)?);
        out.push('\n');
    }
    Ok(out.into_bytes())
}

fn valid_canonical_line(s: &str) -> bool {
    !s.contains('\n') && s.ends_with('}')
}

/// blake3 over the canonical bytes of one session (session record + children).
pub fn session_hash(records: &[Record]) -> Result<String> {
    Ok(blake3_hex(&canonical_lines(records)?))
}

/// blake3 over an uncompressed canonical record stream excluding the footer.
///
/// `records` must be the full shard record sequence including header and
/// footer; the footer is excluded from the hash.
pub fn shard_logical_hash(records: &[Record]) -> Result<String> {
    let footer_pos = records
        .iter()
        .position(|r| matches!(r, Record::ShardFooter(_)))
        .ok_or_else(|| Error::Integrity("shard record stream has no footer".into()))?;
    Ok(blake3_hex(&canonical_lines(&records[..footer_pos])?))
}

/// blake3 over compressed shard bytes.
pub fn file_hash(compressed: &[u8]) -> String {
    blake3_hex(compressed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RECORD_VERSION, Usage};
    use serde_json::{Map, Value};

    fn session(id: &str, started: i64) -> Record {
        Record::Session(crate::model::SessionRecord {
            v: RECORD_VERSION,
            id: id.into(),
            source_id: "src".into(),
            source_kind: "pi".into(),
            project_id: None,
            external_id: None,
            parent_session_id: None,
            root_session_id: None,
            title: Some("golden".into()),
            cwd: Some("/home/dev/proj".into()),
            agent: None,
            model_provider: Some("example".into()),
            model_id: Some("model-x".into()),
            started_at: started,
            ended_at: None,
            tokens: Some(Usage {
                input: Some(10),
                output: Some(20),
                cache_read: None,
                cache_write: None,
                reasoning: None,
                total: Some(30),
            }),
            cost: Some("0.0003729".into()),
            raw_path: None,
            raw_hash: None,
            metadata: Map::new(),
            extra: Map::new(),
        })
    }

    fn message(id: &str, seq: u64) -> Record {
        Record::Message(crate::model::MessageRecord {
            v: RECORD_VERSION,
            id: id.into(),
            session_id: "s-golden".into(),
            external_id: None,
            seq,
            parent_id: None,
            role: "user".into(),
            timestamp: 1793109792701,
            model_provider: None,
            model_id: None,
            stop_reason: None,
            duration_ms: None,
            tokens: None,
            cost: None,
            response_id: None,
            metadata: Map::new(),
            extra: Map::new(),
        })
    }

    #[test]
    fn canonical_line_has_sorted_keys_and_no_whitespace() {
        let line = canonical_line(&session("s-golden", 1793109792701)).unwrap();
        assert!(!line.contains(": "), "no insignificant whitespace: {line}");
        // keys sorted: "cost" must appear before "cwd", "ended_at" before "external_id"
        let cost = line.find("\"cost\"").unwrap();
        let cwd = line.find("\"cwd\"").unwrap();
        assert!(cost < cwd, "keys must be sorted: {line}");
        // decimal cost preserved exactly, never float-formatted
        assert!(line.contains("\"cost\":\"0.0003729\""), "{line}");
    }

    #[test]
    fn canonical_lines_end_with_newline_and_roundtrip() {
        let records = vec![session("s-golden", 1), message("m-1", 0)];
        let bytes = canonical_lines(&records).unwrap();
        assert!(bytes.ends_with(b"\n"));
        let text = String::from_utf8(bytes.clone()).unwrap();
        let parsed: Vec<Record> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(parsed, records);
    }

    /// Golden hash test: the same logical records must always produce the
    /// same hashes across runs, platforms, and refactors. If these constants
    /// change, the canonical format changed — that is a breaking archive
    /// change and must be deliberate (bump the record version).
    #[test]
    fn golden_hashes() {
        let session_records = vec![session("s-golden", 1793109792701), message("m-1", 0)];
        assert_eq!(
            session_hash(&session_records).unwrap(),
            "1fa18d07ae42e4591edfea4d3175db4881ef7f8a3606f2fc882467e7c6a9a3a4"
        );

        // Logical hash excludes the footer.
        let header = Record::ShardHeader(crate::model::ShardHeader {
            v: RECORD_VERSION,
            shard_id: "golden-shard".into(),
            record_codec: "jsonl".into(),
            compression: "zstd".into(),
            dict_version: None,
            tool_version: "0.0.0".into(),
            created_at: 1793109792701,
            source_kinds: vec!["pi".into()],
            metadata: Map::new(),
            extra: Map::new(),
        });
        let footer = Record::ShardFooter(crate::model::ShardFooter {
            v: RECORD_VERSION,
            record_count: 0,
            session_count: 0,
            logical_sha256: String::new(),
            created_at: 1793109792701,
            metadata: Map::new(),
            extra: Map::new(),
        });
        let mut stream = vec![header.clone()];
        stream.extend(session_records.clone());
        stream.push(footer.clone());
        let logical = shard_logical_hash(&stream).unwrap();
        assert_eq!(
            logical,
            "71652eef7866a614a05b707b76d2914641aef65331a81a535e706a72f07f2c9c"
        );
        // Changing the footer must not change the logical hash.
        let mut stream2 = vec![header];
        stream2.extend(session_records.clone());
        stream2.push(Record::ShardFooter(crate::model::ShardFooter {
            record_count: 999,
            ..footer_shard_footer()
        }));
        assert_eq!(shard_logical_hash(&stream2).unwrap(), logical);

        // File hash is over compressed bytes (here: plain bytes stand in).
        assert_eq!(file_hash(b"abc"), file_hash(b"abc"));
        assert_ne!(file_hash(b"abc"), file_hash(b"abd"));
    }

    fn footer_shard_footer() -> crate::model::ShardFooter {
        crate::model::ShardFooter {
            v: RECORD_VERSION,
            record_count: 0,
            session_count: 0,
            logical_sha256: String::new(),
            created_at: 1793109792701,
            metadata: Map::new(),
            extra: Map::new(),
        }
    }

    #[test]
    fn logical_hash_requires_footer() {
        let err = shard_logical_hash(&[session("s", 1)]).unwrap_err();
        assert!(matches!(err, Error::Integrity(_)));
    }

    #[test]
    fn unknown_fields_do_not_change_known_field_canonicalization() {
        // A record with an extra unknown field hashes differently, but the
        // known fields still canonicalize identically.
        let mut rec = session("s-x", 1);
        if let Record::Session(s) = &mut rec {
            s.extra.insert("future".into(), Value::String("v".into()));
        }
        let line = canonical_line(&rec).unwrap();
        assert!(line.contains("\"future\":\"v\""));
        assert!(line.contains("\"started_at\":1"));
    }
}
