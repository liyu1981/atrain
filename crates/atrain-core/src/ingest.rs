//! Incremental JSONL scanning (doc/plan.md section 6, "JSONL incremental
//! algorithm").
//!
//! Per source file we keep a cursor `(size, mtime_ns, inode, prefix_hash,
//! last_offset)`. The decision procedure:
//!
//! - no cursor, or prefix hash differs, or file shrank below `last_offset`,
//!   or inode changed -> **full reparse**;
//! - same prefix, same size, same mtime -> **skip** (nothing changed);
//! - same prefix and larger size -> **append**: parse only the bytes from
//!   `last_offset` up to the last complete newline.
//!
//! A partial final line never advances the cursor, so a half-written line is
//! picked up by a later scan.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

use crate::adapter::DiscoveredSession;
use crate::error::{Error, Result};
use crate::staging::{CursorState, FileCursor};
use crate::util::{blake3_hex, now_epoch_ms};

/// Bytes hashed for the prefix fingerprint (first 4 KiB).
const PREFIX_BYTES: u64 = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanAction {
    /// File is unchanged; parse nothing.
    Skip,
    /// Parse the whole file and replace the staged fragment.
    FullReparse,
    /// Parse only `[start_offset, end_offset)` (both absolute, end is the
    /// first byte after the last complete newline) and append to the staged
    /// fragment.
    Append { start_offset: u64, end_offset: u64 },
}

/// blake3 over the first `PREFIX_BYTES` of the file (zero-padded to a fixed
/// window when the file is shorter).
pub fn prefix_hash(path: &Path) -> Result<String> {
    prefix_hash_upto(path, PREFIX_BYTES)
}

/// blake3 over the first `upto` bytes (zero-padded to `PREFIX_BYTES`). Used by
/// `decide` to fingerprint the region that existed at the last scan, so pure
/// appends beyond the cursor cannot look like a rewrite.
fn prefix_hash_upto(path: &Path, upto: u64) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut buf = vec![0u8; PREFIX_BYTES as usize];
    let want = (upto as usize).min(PREFIX_BYTES as usize);
    let mut filled = 0usize;
    while filled < want {
        match file.read(&mut buf[filled..want]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Error::Io(e)),
        }
    }
    buf.truncate(filled);
    Ok(blake3_hex(&buf))
}

/// Offset of the first byte after the last complete newline, scanning from
/// `from` to EOF. A file with no complete newline yields 0.
pub fn complete_prefix_end(path: &Path, mut from: u64) -> Result<u64> {
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(from))?;
    let mut last_complete = from;
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if let Some(pos) = buf[..n].iter().rposition(|b| *b == b'\n') {
            last_complete = from + (buf[..=pos].len() as u64);
        }
        from = file.stream_position()?;
    }
    Ok(last_complete)
}

/// Decide how to handle one discovered file against the cursor state.
pub fn decide(
    action_path: &Path,
    disc: &DiscoveredSession,
    cursors: &CursorState,
) -> Result<ScanAction> {
    let key = disc.path.to_string_lossy().to_string();
    let Some(cur) = cursors.files.get(&key) else {
        return Ok(ScanAction::FullReparse);
    };

    // Inode change means the file was replaced (mv/rewrite-in-place).
    if cur.inode != disc.inode {
        return Ok(ScanAction::FullReparse);
    }
    // Truncation: file smaller than what we already parsed.
    if disc.size < cur.last_offset {
        return Ok(ScanAction::FullReparse);
    }
    // Prefix fingerprint over the region that existed at the last scan
    // (bounded by the stored size, so pure appends cannot change it). A
    // mismatch means the head of the file was rewritten in place.
    let head = cur.size.min(PREFIX_BYTES);
    let ph = prefix_hash_upto(action_path, head)?;
    if ph != cur.prefix_hash {
        return Ok(ScanAction::FullReparse);
    }
    if disc.size == cur.size {
        // Same size + same prefix + same mtime -> untouched.
        if cur.mtime_ns == disc.mtime_ns {
            return Ok(ScanAction::Skip);
        }
        // Same size but different mtime: content could have changed in
        // place; the prefix hash matched, so reparse to be safe.
        return Ok(ScanAction::FullReparse);
    }
    // Larger with matching prefix and parsed offset: append.
    Ok(ScanAction::Append {
        start_offset: cur.last_offset,
        end_offset: complete_prefix_end(action_path, cur.last_offset)?,
    })
}

/// Build (or refresh) the cursor record for a file after a successful scan.
pub fn cursor_for(
    disc: &DiscoveredSession,
    ph: String,
    last_offset: u64,
    session_id: Option<String>,
) -> FileCursor {
    FileCursor {
        size: disc.size,
        mtime_ns: disc.mtime_ns,
        inode: disc.inode,
        prefix_hash: ph,
        last_offset,
        session_id,
        last_seen: now_epoch_ms(),
        archived_records: 0,
    }
}

/// Read the byte range `[start, end)` of a file as UTF-8 lines (each
/// newline-terminated). Used for append scans.
pub fn read_range_lines(path: &Path, start: u64, end: u64) -> Result<Vec<String>> {
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = vec![0u8; (end - start) as usize];
    file.read_exact(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok(text.lines().map(str::to_string).collect())
}

/// Parse the appended range into raw JSON values, reporting line positions
/// relative to the whole file.
pub fn parse_range(path: &Path, start: u64, end: u64) -> Result<Vec<(u64, Value)>> {
    let mut out = Vec::new();
    let mut offset = start;
    for line in read_range_lines(path, start, end)? {
        offset += line.len() as u64 + 1; // + newline
        let value: Value = serde_json::from_str(line.trim_end()).map_err(|e| {
            Error::InvalidRecord(format!(
                "{}: byte ~{offset}: not valid JSON: {e}",
                path.display()
            ))
        })?;
        out.push((offset, value));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn disc(path: &Path) -> DiscoveredSession {
        let meta = std::fs::metadata(path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            DiscoveredSession {
                path: path.to_path_buf(),
                source_kind: crate::adapter::SourceKind::Pi,
                size: meta.len(),
                mtime_ns: meta.mtime() as u128 * 1_000_000_000 + meta.mtime_nsec() as u128,
                inode: meta.ino(),
                legacy: false,
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            // FILETIME counts 100ns ticks since 1601-01-01.
            const FILETIME_TO_UNIX_100NS: u64 = 116_444_736_000_000_000;
            DiscoveredSession {
                path: path.to_path_buf(),
                source_kind: crate::adapter::SourceKind::Pi,
                size: meta.len(),
                mtime_ns: (meta
                    .last_write_time()
                    .saturating_sub(FILETIME_TO_UNIX_100NS) as u128)
                    * 100,
                // The production adapter reports inode 0 on Windows too
                // (`file_index` is unstable); decide() treats 0 as
                // "no inode signal" and relies on size/prefix/mtime.
                inode: 0,
                legacy: false,
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = meta;
            DiscoveredSession {
                path: path.to_path_buf(),
                source_kind: crate::adapter::SourceKind::Pi,
                size: 0,
                mtime_ns: 0,
                inode: 0,
                legacy: false,
            }
        }
    }

    /// Set mtime to a clearly future time so appends never tie with the
    /// original stat on coarse-granularity filesystems.
    #[cfg(unix)]
    fn bump_mtime(path: &Path) {
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        let future = std::time::SystemTime::now()
            .checked_add(std::time::Duration::from_secs(5))
            .unwrap();
        let times = std::fs::FileTimes::new().set_modified(future);
        f.set_times(times).unwrap();
    }
    #[cfg(not(unix))]
    fn bump_mtime(_path: &Path) {}

    fn write_lines(path: &Path, lines: &[&str]) {
        let mut f = std::fs::File::create(path).unwrap();
        for l in lines {
            writeln!(f, "{l}").unwrap();
        }
    }

    fn cursor_state(files: Vec<(String, FileCursor)>) -> CursorState {
        CursorState {
            files: files.into_iter().collect(),
        }
    }

    #[test]
    fn prefix_hash_is_stable_and_content_based() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("a.jsonl");
        let b = tmp.path().join("b.jsonl");
        write_lines(&a, &["hello"]);
        write_lines(&b, &["hello"]);
        assert_eq!(prefix_hash(&a).unwrap(), prefix_hash(&b).unwrap());
        write_lines(&b, &["world"]);
        assert_ne!(prefix_hash(&a).unwrap(), prefix_hash(&b).unwrap());
    }

    #[test]
    fn complete_prefix_end_stops_at_last_newline() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f.jsonl");
        write_lines(&p, &["aaa", "bbb"]);
        // 8 bytes: "aaa\nbbb\n"
        assert_eq!(complete_prefix_end(&p, 0).unwrap(), 8);
        // Append a partial line.
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(b"ccc").unwrap();
        assert_eq!(complete_prefix_end(&p, 0).unwrap(), 8);
        assert_eq!(complete_prefix_end(&p, 8).unwrap(), 8);
        // Complete it.
        f.write_all(b"\n").unwrap();
        assert_eq!(complete_prefix_end(&p, 8).unwrap(), 12);
    }

    #[test]
    fn no_cursor_means_full_reparse() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f.jsonl");
        write_lines(&p, &["x"]);
        let cursors = cursor_state(vec![]);
        assert_eq!(
            decide(&p, &disc(&p), &cursors).unwrap(),
            ScanAction::FullReparse
        );
    }

    #[test]
    fn unchanged_file_is_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f.jsonl");
        write_lines(&p, &["line1", "line2"]);
        let d = disc(&p);
        let cursors = cursor_state(vec![(
            p.to_string_lossy().to_string(),
            cursor_for(&d, prefix_hash(&p).unwrap(), 12, None),
        )]);
        assert_eq!(decide(&p, &disc(&p), &cursors).unwrap(), ScanAction::Skip);
    }

    #[test]
    fn append_reads_only_new_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f.jsonl");
        write_lines(&p, &["line1"]);
        let d1 = disc(&p);
        let cursors = cursor_state(vec![(
            p.to_string_lossy().to_string(),
            cursor_for(&d1, prefix_hash(&p).unwrap(), 6, None),
        )]);
        // Append a line in place (must not recreate the file: that would
        // change the inode and correctly force a full reparse).
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
            f.write_all(b"line2\n").unwrap();
        }
        bump_mtime(&p);
        let d2 = disc(&p);
        match decide(&p, &d2, &cursors).unwrap() {
            ScanAction::Append {
                start_offset,
                end_offset,
            } => {
                assert_eq!(start_offset, 6);
                assert_eq!(end_offset, 12);
            }
            other => panic!("expected append, got {other:?}"),
        }
        // The appended range contains exactly the new line.
        let lines = read_range_lines(&p, 6, 12).unwrap();
        assert_eq!(lines, vec!["line2"]);
    }

    #[test]
    fn partial_final_line_does_not_advance_cursor() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f.jsonl");
        write_lines(&p, &["line1"]);
        let d1 = disc(&p);
        let cursors = cursor_state(vec![(
            p.to_string_lossy().to_string(),
            cursor_for(&d1, prefix_hash(&p).unwrap(), 6, None),
        )]);
        // Append a partial line (no newline).
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(b"partial").unwrap();
        bump_mtime(&p);
        let d2 = disc(&p);
        match decide(&p, &d2, &cursors).unwrap() {
            ScanAction::Append {
                start_offset,
                end_offset,
            } => {
                assert_eq!(start_offset, 6);
                assert_eq!(end_offset, 6); // nothing complete yet
            }
            other => panic!("expected append, got {other:?}"),
        }
    }

    #[test]
    fn truncation_triggers_full_reparse() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f.jsonl");
        write_lines(&p, &["line1", "line2"]);
        let d1 = disc(&p);
        let cursors = cursor_state(vec![(
            p.to_string_lossy().to_string(),
            cursor_for(&d1, prefix_hash(&p).unwrap(), 12, None),
        )]);
        // Truncate below last_offset.
        let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        f.set_len(3).unwrap();
        drop(f);
        let d2 = disc(&p);
        assert_eq!(decide(&p, &d2, &cursors).unwrap(), ScanAction::FullReparse);
    }

    #[test]
    fn same_inode_rewrite_with_new_prefix_triggers_full_reparse() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f.jsonl");
        write_lines(&p, &["aaaa"]);
        let d1 = disc(&p);
        let cursors = cursor_state(vec![(
            p.to_string_lossy().to_string(),
            cursor_for(&d1, prefix_hash(&p).unwrap(), 5, None),
        )]);
        // Rewrite in place (same inode), different content, same length.
        write_lines(&p, &["bbbb"]);
        let d2 = disc(&p);
        assert_eq!(d2.inode, d1.inode, "test requires in-place rewrite");
        assert_eq!(decide(&p, &d2, &cursors).unwrap(), ScanAction::FullReparse);
    }

    #[test]
    fn replaced_file_new_inode_triggers_full_reparse() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("f.jsonl");
        write_lines(&p, &["aaaa"]);
        let d1 = disc(&p);
        let cursors = cursor_state(vec![(
            p.to_string_lossy().to_string(),
            cursor_for(&d1, prefix_hash(&p).unwrap(), 5, None),
        )]);
        // Replace via rename (new inode).
        let tmp_p = tmp.path().join("g.jsonl");
        write_lines(&tmp_p, &["bbbb"]);
        std::fs::rename(&tmp_p, &p).unwrap();
        let d2 = disc(&p);
        // Volumes without inode support report 0; there the prefix hash
        // forces the reparse, so only demand the inode change when present.
        if d1.inode != 0 {
            assert_ne!(d2.inode, d1.inode, "test requires inode change");
        }
        assert_eq!(decide(&p, &d2, &cursors).unwrap(), ScanAction::FullReparse);
    }
}
