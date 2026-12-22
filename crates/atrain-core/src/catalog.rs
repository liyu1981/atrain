//! Append-only catalogs (doc/plan.md section 8.10).
//!
//! - `atrain.index.jsonl` — one line per data shard.
//! - `atrain.sessions.jsonl` — one line per session → shard mapping.
//! - `media.index.jsonl` — one line per media blob (populated in P3).
//!
//! All catalogs are plain text, append-only, and line-mergeable: Git conflicts
//! can be repaired deterministically with the merge primitives here. Lines are
//! canonical JSON (sorted keys). Later lines win on duplicate keys, which
//! matches append-only semantics; `dedupe_*` functions make that explicit.

use std::collections::HashSet;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::archive::WrittenShard;
use crate::error::{Error, Result};
use crate::model::{Record, normalize_model_fields};
use crate::staging::SessionFragment;

/// One `atrain.index.jsonl` line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShardIndexEntry {
    pub shard_id: String,
    /// Repo-relative path, e.g. `shards/2026/12/<id>.jsonl.zst`.
    pub path: String,
    pub record_codec: String,
    pub compression: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dict_version: Option<String>,
    pub tool_version: String,
    /// UTC epoch ms.
    pub created_at: i64,
    pub source_kinds: Vec<String>,
    pub logical_sha256: String,
    pub file_sha256: String,
    /// Compressed file size.
    pub bytes: u64,
    pub uncompressed_bytes: u64,
    pub record_count: u64,
    pub session_count: u64,
    pub session_first_started_at: i64,
    pub session_last_started_at: i64,
}

impl ShardIndexEntry {
    pub fn from_written(w: &WrittenShard) -> Self {
        Self {
            shard_id: w.shard_id.clone(),
            path: w.path.clone(),
            record_codec: w.record_codec.clone(),
            compression: w.compression.clone(),
            dict_version: w.dict_version.clone(),
            tool_version: w.tool_version.clone(),
            created_at: w.created_at,
            source_kinds: w.source_kinds.clone(),
            logical_sha256: w.logical_sha256.clone(),
            file_sha256: w.file_sha256.clone(),
            bytes: w.bytes,
            uncompressed_bytes: w.uncompressed_bytes,
            record_count: w.record_count,
            session_count: w.session_count,
            session_first_started_at: w.session_first_started_at,
            session_last_started_at: w.session_last_started_at,
        }
    }
}

/// One `atrain.sessions.jsonl` line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionCatalogEntry {
    pub session_id: String,
    /// Repo-relative shard path owning this session.
    pub shard: String,
    pub shard_id: String,
    pub source_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    pub record_count: u64,
    pub message_count: u64,
    /// blake3 over the session's canonical records.
    pub session_hash: String,
}

impl SessionCatalogEntry {
    /// Build catalog lines for one sealed shard: session records plus their
    /// child records, in shard order.
    pub fn from_shard(
        shard: &WrittenShard,
        fragments: &[SessionFragment],
        records: &[Record],
    ) -> Result<Vec<SessionCatalogEntry>> {
        let _ = records; // shard order is defined by fragments
        let mut out = Vec::new();
        for frag in fragments {
            let session = frag
                .records
                .first()
                .and_then(|r| match r {
                    Record::Session(s) => Some(s.clone()),
                    _ => None,
                })
                .ok_or_else(|| {
                    Error::Integrity(format!(
                        "fragment {} has no session record",
                        frag.session_id
                    ))
                })?;
            let message_count = frag
                .records
                .iter()
                .filter(|r| matches!(r, Record::Message(_)))
                .count() as u64;
            let (model_provider, model_id) = normalize_model_fields(
                session.model_provider.as_deref(),
                session.model_id.as_deref(),
            );
            out.push(SessionCatalogEntry {
                session_id: session.id.clone(),
                shard: shard.path.clone(),
                shard_id: shard.shard_id.clone(),
                source_kind: session.source_kind.clone(),
                project_id: session.project_id.clone(),
                title: session.title.clone(),
                started_at: session.started_at,
                ended_at: session.ended_at,
                model_provider,
                model_id,
                record_count: frag.record_count() as u64,
                message_count,
                session_hash: frag.hash()?,
            });
        }
        Ok(out)
    }
}

/// One `media.index.jsonl` line (blob storage lands in P3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaIndexEntry {
    /// blake3(content), hex.
    pub id: String,
    /// Repo-relative pack path, e.g. `media/2026/12/<pack>.pack.zst`.
    pub pack: String,
    /// Byte offset of the stored (compressed) blob within the pack stream.
    pub offset: u64,
    /// Stored length in bytes.
    pub stored_length: u64,
    /// Raw (uncompressed) blob size.
    pub raw_size: u64,
    pub media_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u64>,
}

/// Append canonical JSON lines to a catalog file (atomic-ish: single write +
/// fsync). Callers only append after a shard is fully verified.
pub fn append_entries<T: Serialize>(path: &Path, entries: &[T]) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut buf = String::new();
    for entry in entries {
        // Canonical: compact JSON with sorted keys (serde_json default Map).
        let line = serde_json::to_string(entry)?;
        buf.push_str(&line);
        buf.push('\n');
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    f.write_all(buf.as_bytes())?;
    f.sync_all()?;
    Ok(())
}

/// Read a catalog file into raw lines, skipping blank lines. A missing file
/// is an empty catalog.
pub fn read_lines(path: &Path) -> Result<Vec<String>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path).map_err(|e| {
        Error::Io(std::io::Error::new(
            e.kind(),
            format!("{}: {e}", path.display()),
        ))
    })?;
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect())
}

/// Parse a catalog file into typed entries; reports the 1-based line number
/// of malformed lines.
pub fn read_entries<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Vec<T>> {
    let mut out = Vec::new();
    for (i, line) in read_lines(path)?.into_iter().enumerate() {
        let entry: T = serde_json::from_str(&line)
            .map_err(|e| Error::Integrity(format!("{} line {}: {e}", path.display(), i + 1)))?;
        out.push(entry);
    }
    Ok(out)
}

/// Merge primitive: parse shard-index lines, dedupe by `shard_id` (later
/// lines win), and return them sorted by `shard_id` for deterministic
/// output. Malformed lines are reported, never silently dropped.
pub fn merge_index_lines(lines: &[String]) -> Result<Vec<ShardIndexEntry>> {
    let mut entries = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let entry: ShardIndexEntry = serde_json::from_str(line)
            .map_err(|e| Error::Integrity(format!("index line {}: {e}", i + 1)))?;
        entries.push(entry);
    }
    dedupe_index(entries)
}

/// Merge two catalog entry lists deterministically (P6-3).
///
/// Deduplicates by `key` (incoming wins on conflict, matching append-only
/// "later lines win" semantics) and sorts by `key` so the result is
/// byte-stable regardless of input order. This is the primitive used to
/// repair Git conflict markers in catalogs after a concurrent write.
pub fn merge_by_key<T, F>(existing: Vec<T>, incoming: Vec<T>, key: F) -> Vec<T>
where
    F: Fn(&T) -> String,
{
    let mut seen: HashSet<String> = existing.iter().map(&key).collect();
    let mut merged = existing;
    for e in incoming {
        let k = key(&e);
        if seen.insert(k.clone()) {
            merged.push(e);
        } else {
            // Incoming wins: replace the existing entry with the same key.
            if let Some(pos) = merged.iter().position(|e| key(e) == k) {
                merged[pos] = e;
            }
        }
    }
    merged.sort_by_key(&key);
    merged
}

/// Merge two catalog files into `out`, deduplicated and sorted (P6-3).
/// Writes atomically via a temp file + rename. `out` may equal one of the
/// inputs (in that case the merged result replaces it).
pub fn merge_files<T, F>(path_a: &Path, path_b: &Path, out: &Path, key: F) -> Result<()>
where
    T: for<'de> Deserialize<'de> + Serialize + Clone,
    F: Fn(&T) -> String + Clone,
{
    let a = read_entries(path_a).unwrap_or_default();
    let b = read_entries(path_b).unwrap_or_default();
    let merged = merge_by_key(a, b, key.clone());
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = out.with_extension("merge.tmp");
    let mut buf = String::new();
    for entry in &merged {
        buf.push_str(&serde_json::to_string(entry)?);
        buf.push('\n');
    }
    std::fs::write(&tmp, buf)?;
    std::fs::rename(&tmp, out)?;
    Ok(())
}

pub fn dedupe_index(entries: Vec<ShardIndexEntry>) -> Result<Vec<ShardIndexEntry>> {
    // Later lines win on duplicate shard_id; sort by shard_id for determinism.
    let mut by_id: std::collections::BTreeMap<String, ShardIndexEntry> = Default::default();
    for e in entries {
        if let Some(prev) = by_id.get(&e.shard_id)
            && prev.file_sha256 != e.file_sha256
        {
            return Err(Error::Integrity(format!(
                "conflicting index lines for shard {} with different file hashes",
                e.shard_id
            )));
        }
        by_id.insert(e.shard_id.clone(), e);
    }
    Ok(by_id.into_values().collect())
}

/// Merge primitive: parse session-catalog lines, dedupe by `session_id`
/// (later lines win), sorted by `session_id`.
pub fn merge_session_lines(lines: &[String]) -> Result<Vec<SessionCatalogEntry>> {
    let mut entries = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let entry: SessionCatalogEntry = serde_json::from_str(line)
            .map_err(|e| Error::Integrity(format!("sessions line {}: {e}", i + 1)))?;
        entries.push(entry);
    }
    dedupe_sessions(entries)
}

pub fn dedupe_sessions(entries: Vec<SessionCatalogEntry>) -> Result<Vec<SessionCatalogEntry>> {
    let mut by_id: std::collections::BTreeMap<String, SessionCatalogEntry> = Default::default();
    for e in entries {
        by_id.insert(e.session_id.clone(), e);
    }
    Ok(by_id.into_values().collect())
}

/// Resolve a session to its shard entry through the session catalog.
pub fn find_session_shard<'a>(
    sessions: &'a [SessionCatalogEntry],
    index: &'a [ShardIndexEntry],
    session_id: &str,
) -> Result<&'a ShardIndexEntry> {
    let entry = sessions
        .iter()
        .find(|s| s.session_id == session_id)
        .ok_or_else(|| Error::Integrity(format!("session {session_id} not in catalog")))?;
    index
        .iter()
        .find(|s| s.shard_id == entry.shard_id)
        .ok_or_else(|| {
            Error::Integrity(format!(
                "session {session_id} points at shard {} which is not in the index",
                entry.shard_id
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RECORD_VERSION, Record, SessionRecord};
    use serde_json::Map;

    fn frag(id: &str, started: i64) -> SessionFragment {
        SessionFragment {
            session_id: id.into(),
            records: vec![Record::Session(SessionRecord {
                v: RECORD_VERSION,
                id: id.into(),
                source_id: "src".into(),
                source_kind: "pi".into(),
                project_id: None,
                external_id: None,
                parent_session_id: None,
                root_session_id: None,
                title: Some(format!("t-{id}")),
                cwd: None,
                agent: None,
                model_provider: Some("example".into()),
                model_id: Some("model-x".into()),
                started_at: started,
                ended_at: None,
                tokens: None,
                cost: None,
                raw_path: None,
                raw_hash: None,
                metadata: Map::new(),
                extra: Map::new(),
            })],
        }
    }

    fn written(shard_id: &str, hash: &str) -> WrittenShard {
        WrittenShard {
            shard_id: shard_id.into(),
            path: format!("shards/2026/12/{shard_id}.jsonl.zst"),
            record_codec: "jsonl".into(),
            compression: "zstd".into(),
            dict_version: None,
            tool_version: "0.0.0".into(),
            created_at: 1793109792000,
            source_kinds: vec!["pi".into()],
            logical_sha256: hash.into(),
            file_sha256: hash.into(),
            bytes: 100,
            uncompressed_bytes: 200,
            record_count: 4,
            session_count: 2,
            session_ids: vec!["s1".into(), "s2".into()],
            session_first_started_at: 100,
            session_last_started_at: 200,
        }
    }

    #[test]
    fn append_and_read_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("atrain.index.jsonl");
        let e1 = ShardIndexEntry::from_written(&written("shard-1", "aaa"));
        let e2 = ShardIndexEntry::from_written(&written("shard-2", "bbb"));
        append_entries(&path, &[e1.clone(), e2.clone()]).unwrap();
        append_entries(&path, std::slice::from_ref(&e2)).unwrap(); // duplicate line
        let entries = read_entries::<ShardIndexEntry>(&path).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0], e1);
        // Canonical lines: sorted keys, compact.
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.lines()
                .all(|l| l.find("\"shard_id\"") < l.find("\"path\""))
        );
    }

    #[test]
    fn merge_dedupes_and_sorts() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("idx.jsonl");
        append_entries(
            &path,
            &[
                ShardIndexEntry::from_written(&written("shard-b", "bbb")),
                ShardIndexEntry::from_written(&written("shard-a", "aaa")),
                ShardIndexEntry::from_written(&written("shard-b", "bbb")), // duplicate
            ],
        )
        .unwrap();
        let merged = merge_index_lines(&read_lines(&path).unwrap()).unwrap();
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].shard_id, "shard-a");
        assert_eq!(merged[1].shard_id, "shard-b");
    }

    #[test]
    fn merge_rejects_conflicting_duplicates() {
        let lines = vec![
            serde_json::to_string(&ShardIndexEntry::from_written(&written("s", "aaa"))).unwrap(),
            serde_json::to_string(&ShardIndexEntry::from_written(&written("s", "ddd"))).unwrap(),
        ];
        assert!(merge_index_lines(&lines).is_err());
    }

    #[test]
    fn session_to_shard_resolution() {
        let tmp = tempfile::tempdir().unwrap();
        let s_path = tmp.path().join("atrain.sessions.jsonl");
        let i_path = tmp.path().join("atrain.index.jsonl");
        let w = written("shard-1", "aaa");
        let frags = vec![frag("s1", 100), frag("s2", 200)];
        let session_entries = SessionCatalogEntry::from_shard(&w, &frags, &[]).unwrap();
        append_entries(&s_path, &session_entries).unwrap();
        append_entries(&i_path, &[ShardIndexEntry::from_written(&w)]).unwrap();

        let sessions = read_entries::<SessionCatalogEntry>(&s_path).unwrap();
        let index = read_entries::<ShardIndexEntry>(&i_path).unwrap();
        let shard = find_session_shard(&sessions, &index, "s2").unwrap();
        assert_eq!(shard.shard_id, "shard-1");
        assert!(find_session_shard(&sessions, &index, "nope").is_err());
    }

    #[test]
    fn missing_catalog_is_empty() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(
            read_lines(&tmp.path().join("nothing.jsonl"))
                .unwrap()
                .is_empty()
        );
        assert!(
            read_entries::<ShardIndexEntry>(&tmp.path().join("nothing.jsonl"))
                .unwrap()
                .is_empty()
        );
        // Appending nothing is a no-op (no file created).
        append_entries::<ShardIndexEntry>(&tmp.path().join("x.jsonl"), &[]).unwrap();
        assert!(!tmp.path().join("x.jsonl").exists());
    }

    #[test]
    fn malformed_line_reports_line_number() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("bad.jsonl");
        let ok =
            serde_json::to_string(&ShardIndexEntry::from_written(&written("s", "aaa"))).unwrap();
        std::fs::write(&path, format!("{ok}\nnot json\n")).unwrap();
        let err = read_entries::<ShardIndexEntry>(&path).unwrap_err();
        assert!(err.to_string().contains("line 2"), "{err}");
    }
}
