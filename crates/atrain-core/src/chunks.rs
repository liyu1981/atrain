//! Oversized payload chunking (Phase 3, P3-4).
//!
//! opencode has been observed storing single `summary.diffs` payloads of
//! ~79 MB. Canonical records stay under `max_record_bytes`, so oversized
//! text is split into [`PartChunkRecord`](crate::model::PartChunkRecord)
//! sequences that reassemble byte-exactly.
//!
//! Splitting is char-boundary safe: chunk boundaries never fall inside a
//! UTF-8 multi-byte sequence, and `reassemble(split(text)) == text` for any
//! input. Memory stays bounded because splitting only ever copies one chunk
//! at a time (the caller holds the source slice, not N copies per chunk).

use serde_json::Map;
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::model::{PartChunkRecord, RECORD_VERSION};

/// Default payload chunk size in bytes (mirrors `[seal].payload_chunk_bytes`).
pub const DEFAULT_CHUNK_BYTES: u64 = 4 * 1024 * 1024;

/// Split `text` into pieces of at most `chunk_bytes` bytes each, never
/// breaking a UTF-8 character. An empty input yields one empty chunk so
/// `chunk_count` is always >= 1.
pub fn split_text(text: &str, chunk_bytes: u64) -> Vec<String> {
    assert!(chunk_bytes > 0, "chunk_bytes must be positive");
    let chunk_bytes = chunk_bytes as usize;
    if text.is_empty() {
        return vec![String::new()];
    }
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < bytes.len() {
        let mut end = (start + chunk_bytes).min(bytes.len());
        // Back off to the next char boundary (end is a boundary if at EOF).
        while end < bytes.len() && !text.is_char_boundary(end) {
            end -= 1;
        }
        // Defensive: a chunk_bytes of 1 could still strand us; never make
        // zero progress.
        if end == start {
            end = (end + 1).min(bytes.len());
            while end < bytes.len() && !text.is_char_boundary(end) {
                end += 1;
            }
        }
        out.push(text[start..end].to_string());
        start = end;
    }
    out
}

/// Byte offset (in the reassembled payload) where each chunk starts.
pub fn chunk_offsets(chunks: &[String]) -> Vec<u64> {
    let mut offsets = Vec::with_capacity(chunks.len());
    let mut off = 0u64;
    for c in chunks {
        offsets.push(off);
        off += c.len() as u64;
    }
    offsets
}

/// Reassemble chunks produced by [`split_text`], verifying the chunk count
/// and that offsets are contiguous.
pub fn reassemble(chunks: &[PartChunkRecord]) -> Result<String> {
    if chunks.is_empty() {
        return Err(Error::Integrity("no chunks to reassemble".into()));
    }
    // Order by chunk_index.
    let mut ordered: Vec<&PartChunkRecord> = chunks.iter().collect();
    ordered.sort_by_key(|c| c.chunk_index);
    let count = ordered[0].chunk_count;
    if ordered.len() as u64 != count {
        return Err(Error::Integrity(format!(
            "expected {count} chunks, got {}",
            ordered.len()
        )));
    }
    let mut expected_offset = 0u64;
    let mut out = String::new();
    for (i, c) in ordered.iter().enumerate() {
        if c.chunk_index != i as u64 {
            return Err(Error::Integrity(format!(
                "chunk_index gap: expected {i}, got {}",
                c.chunk_index
            )));
        }
        if c.offset != expected_offset {
            return Err(Error::Integrity(format!(
                "chunk {i} offset {} != expected {expected_offset}",
                c.offset
            )));
        }
        out.push_str(&c.text);
        expected_offset += c.text.len() as u64;
    }
    Ok(out)
}

/// Build the `part_chunk` records for one oversized part's text.
///
/// `text` must already be known to exceed the record limit; the caller
/// decides that via [`needs_chunking`].
pub fn part_chunks(
    part_id: &Uuid,
    message_id: &Uuid,
    session_id: &str,
    seq: u64,
    text: &str,
    chunk_bytes: u64,
) -> Vec<PartChunkRecord> {
    let pieces = split_text(text, chunk_bytes);
    let offsets = chunk_offsets(&pieces);
    let count = pieces.len() as u64;
    pieces
        .into_iter()
        .enumerate()
        .map(|(i, piece)| PartChunkRecord {
            v: RECORD_VERSION,
            part_id: part_id.to_string(),
            message_id: message_id.to_string(),
            session_id: session_id.to_string(),
            seq,
            chunk_index: i as u64,
            chunk_count: count,
            offset: offsets[i],
            text: piece,
            metadata: Map::new(),
            extra: Map::new(),
        })
        .collect()
}

/// Whether a text of `len` bytes must be chunked at `chunk_bytes`.
pub fn needs_chunking(len: u64, chunk_bytes: u64) -> bool {
    len > chunk_bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_ascii() {
        let text = "x".repeat(10_000) + "\nline two\n";
        let chunks = split_text(&text, 1_000);
        assert!(chunks.iter().all(|c| c.len() <= 1_000));
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn roundtrip_multibyte_never_splits_chars() {
        // "é" is 2 bytes, "🎉" is 4 bytes.
        let text = "é🎉".repeat(500); // 3000 bytes
        let chunks = split_text(&text, 512);
        assert_eq!(chunks.concat(), text);
        for c in &chunks {
            assert!(c.len() <= 512);
            assert!(c.is_char_boundary(0) && c.is_char_boundary(c.len()));
        }
    }

    #[test]
    fn tiny_chunk_bytes_makes_progress() {
        let text = "🎉";
        let chunks = split_text(text, 1);
        assert_eq!(chunks, vec!["🎉"]);
    }

    #[test]
    fn empty_text_is_one_empty_chunk() {
        let chunks = split_text("", 16);
        assert_eq!(chunks.len(), 1);
        assert_eq!(
            reassemble(&part_chunks(
                &Uuid::new_v4(),
                &Uuid::new_v4(),
                "s",
                0,
                "",
                16
            ))
            .unwrap(),
            ""
        );
    }

    #[test]
    fn record_roundtrip_preserves_bytes_and_offsets() {
        let text = "diff --git a/x b/x\n".repeat(5_000); // ~95 KB
        let part = Uuid::new_v4();
        let msg = Uuid::new_v4();
        let chunks = part_chunks(&part, &msg, "sess", 3, &text, 4_096);
        assert!(chunks.len() > 1);
        // Each record serializes under the chunk size (+ record overhead).
        for c in &chunks {
            let line = serde_json::to_string(c).unwrap();
            assert!(line.len() < 4_096 + 512, "record too big: {}", line.len());
        }
        assert_eq!(reassemble(&chunks).unwrap(), text);
        // Offsets are contiguous and match split_text.
        let offsets = chunk_offsets(&chunks.iter().map(|c| c.text.clone()).collect::<Vec<_>>());
        for (c, o) in chunks.iter().zip(&offsets) {
            assert_eq!(c.offset, *o);
        }
    }

    #[test]
    fn reassemble_detects_corruption() {
        let part = Uuid::new_v4();
        let msg = Uuid::new_v4();
        let mut chunks = part_chunks(&part, &msg, "s", 0, "abcdefgh", 4);
        assert_eq!(reassemble(&chunks).unwrap(), "abcdefgh");
        // Missing chunk.
        chunks.pop();
        assert!(reassemble(&chunks).is_err());
        // Bad offset.
        let mut chunks = part_chunks(&part, &msg, "s", 0, "abcdefgh", 4);
        chunks[1].offset = 99;
        assert!(reassemble(&chunks).is_err());
        // Empty.
        assert!(reassemble(&[]).is_err());
    }

    #[test]
    fn deterministic_chunking() {
        let text = "payload-line\n".repeat(1_000);
        let p = Uuid::new_v4();
        let m = Uuid::new_v4();
        let a = part_chunks(&p, &m, "s", 0, &text, 2_048);
        let b = part_chunks(&p, &m, "s", 0, &text, 2_048);
        assert_eq!(a, b);
    }

    #[test]
    fn huge_payload_roundtrips_exactly() {
        // ~79 MB payload (mirrors the observed opencode summary.diffs size)
        // splits, reassembles, and hashes identically with bounded memory:
        // each chunk holds at most chunk_bytes.
        use crate::util::blake3_hex;
        let line = "diff --git a/pkg/module.rs b/pkg/module.rs\n+    let v = compute(1, 2, 3); // synthetic\n";
        let target = 79 * 1024 * 1024usize;
        let mut text = String::with_capacity(target + line.len());
        while text.len() < target {
            text.push_str(line);
        }
        let before = blake3_hex(text.as_bytes());
        let chunks = split_text(&text, 4 * 1024 * 1024);
        assert!(chunks.len() >= 19);
        assert!(chunks.iter().all(|c| c.len() <= 4 * 1024 * 1024));
        assert_eq!(chunks.concat(), text);
        let after = blake3_hex(chunks.concat().as_bytes());
        assert_eq!(before, after);
    }

    #[test]
    fn needs_chunking_threshold() {
        assert!(!needs_chunking(100, 100));
        assert!(needs_chunking(101, 100));
    }
}
