//! Deterministic ID derivation (doc/plan.md section 6).
//!
//! All archive IDs are UUIDv5 so they are machine-independent: cloning or
//! moving the archive never changes identity. Media IDs are blake3 content
//! hashes.

use uuid::Uuid;

/// Namespace UUID for `atrain`-scoped identifiers.
fn atrain_namespace(label: &str) -> Uuid {
    Uuid::new_v5(&Uuid::from_u128(0), label.as_bytes())
}

fn v5(namespace_label: &str, payload: &str) -> Uuid {
    Uuid::new_v5(&atrain_namespace(namespace_label), payload.as_bytes())
}

/// `source_id = uuidv5("atrain/source", kind + canonical_root)`.
pub fn source_id(kind: &str, canonical_root: &str) -> Uuid {
    v5("atrain/source", &format!("{kind}:{canonical_root}"))
}

/// `session_id = uuidv5("atrain/session", source_id + external_session_id)`.
pub fn session_id(source_id: Uuid, external_session_id: &str) -> Uuid {
    v5(
        "atrain/session",
        &format!("{source_id}:{external_session_id}"),
    )
}

/// `message_id = uuidv5("atrain/message", session_id + external_message_id)`.
pub fn message_id(session_id: Uuid, external_message_id: &str) -> Uuid {
    v5(
        "atrain/message",
        &format!("{session_id}:{external_message_id}"),
    )
}

/// Fallback message ID when the source has no external ID: `(session_id, seq)`.
pub fn message_id_by_seq(session_id: Uuid, seq: u64) -> Uuid {
    v5("atrain/message", &format!("{session_id}:#seq{seq}"))
}

/// `part_id = uuidv5("atrain/part", message_id + seq + kind)`.
pub fn part_id(message_id: Uuid, seq: u64, kind: &str) -> Uuid {
    v5("atrain/part", &format!("{message_id}:{seq}:{kind}"))
}

/// `shard_id = uuidv5("atrain/shard", author_hash + ":" + sorted session specs)`.
///
/// A spec is (session_id, content hash); specs are joined with `|` so the
/// same author + same content always produce the same UUID v5, while a
/// session that gained records produces a different one.
pub fn shard_id(author_hash: &str, sessions: &[(String, String)]) -> Uuid {
    let mut specs: Vec<String> = sessions
        .iter()
        .map(|(id, detail)| format!("{id}:{detail}"))
        .collect();
    specs.sort();
    v5(
        "atrain/shard",
        &format!("{author_hash}:{}", specs.join("|")),
    )
}

/// `media_id = blake3(content)` (hex).
pub fn media_id(content: &[u8]) -> String {
    crate::util::blake3_hex(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_deterministic() {
        let s = source_id("pi", "/home/dev/.pi/agent/sessions");
        assert_eq!(s, source_id("pi", "/home/dev/.pi/agent/sessions"));
        assert_ne!(s, source_id("pig", "/home/dev/.pi/agent/sessions"));

        let sess = session_id(s, "ext-1");
        assert_eq!(sess, session_id(s, "ext-1"));
        assert_ne!(sess, session_id(s, "ext-2"));

        let msg = message_id(sess, "m-1");
        assert_eq!(msg, message_id(sess, "m-1"));
        assert_ne!(msg, message_id_by_seq(sess, 1));

        let p1 = part_id(msg, 0, "text");
        assert_eq!(p1, part_id(msg, 0, "text"));
        assert_ne!(p1, part_id(msg, 1, "text"));
    }

    #[test]
    fn media_id_matches_blake3() {
        assert_eq!(media_id(b"x"), crate::util::blake3_hex(b"x"));
    }
}
