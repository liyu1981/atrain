//! Archive shard writer/reader (doc/plan.md sections 8.5–8.7).
//!
//! A shard is one zstd stream of canonical JSONL records:
//! `shard_header`, then whole sessions ordered by `(started_at, session_id)`
//! with their records contiguous, then `shard_footer`.
//!
//! - **logical hash**: blake3 over the uncompressed canonical record bytes,
//!   excluding the footer. Recorded in the footer and the shard index.
//! - **file hash**: blake3 over the compressed shard bytes.
//! - The zstd frame carries a content checksum; compression is level 9 with
//!   long-distance matching enabled when the platform allows it.
//! - Writes go to a temp file, are fsynced, verified by reading back, then
//!   renamed into place. Any failure leaves no shard and no index line.

use std::io::Write;
use std::path::Path;

use serde::Serialize;

use crate::canonical::{canonical_lines, file_hash, shard_logical_hash};
use crate::config::Repo;
use crate::error::{Error, Result};
use crate::model::{RECORD_VERSION, Record, ShardFooter, ShardHeader};
use crate::staging::SessionFragment;
use crate::util::{epoch_ms_to_rfc3339, now_epoch_ms};

/// Everything known about a written shard.
#[derive(Debug, Clone, Serialize)]
pub struct WrittenShard {
    pub shard_id: String,
    /// Repo-relative path, e.g. `shards/2026/12/<id>.jsonl.zst`.
    pub path: String,
    pub record_codec: String,
    pub compression: String,
    pub dict_version: Option<String>,
    pub tool_version: String,
    pub created_at: i64,
    pub source_kinds: Vec<String>,
    pub logical_sha256: String,
    pub file_sha256: String,
    /// Compressed file size in bytes.
    pub bytes: u64,
    /// Uncompressed canonical record bytes.
    pub uncompressed_bytes: u64,
    pub record_count: u64,
    pub session_count: u64,
    /// Session IDs in shard order.
    pub session_ids: Vec<String>,
    /// `(started_at, session_id)` range of the sessions in this shard.
    pub session_first_started_at: i64,
    pub session_last_started_at: i64,
}

/// Deterministic UUID v5 shard ID derived from `author_hash` + session set.
///
/// Same author + same session content → same shard ID everywhere: sealing
/// identical content again is refused as a duplicate instead of silently
/// duplicating it. The content hash is part of the identity so a session
/// that grew since the last seal (incremental staging) lands in a *new*
/// shard rather than colliding with the one already on disk.
pub fn next_shard_id(
    _repo: &Repo,
    author_hash: &str,
    fragments: &[SessionFragment],
) -> Result<String> {
    let mut specs: Vec<(String, String)> = Vec::new();
    for frag in fragments {
        if let Some(Record::Session(s)) = frag.records.first() {
            specs.push((s.id.clone(), frag.hash()?));
        }
    }
    // Sort by (session_id, content hash) for determinism.
    specs.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let uuid = crate::ids::shard_id(author_hash, &specs);
    Ok(uuid.to_string())
}

/// Write one shard from whole-session fragments.
///
/// Enforces the compressed-size policy: if the compressed shard exceeds
/// `shard_hard_max_bytes` and holds more than one session, the session set
/// is bisected and each half written as its own shard. A single session that
/// cannot fit under the hard cap fails with `Error::SealAborted` (exit 5);
/// nothing is silently truncated.
pub fn write_shard(
    repo: &Repo,
    author_hash: &str,
    fragments: &[SessionFragment],
) -> Result<Vec<WrittenShard>> {
    write_shard_inner(repo, author_hash, fragments, now_epoch_ms())
}

fn write_shard_inner(
    repo: &Repo,
    author_hash: &str,
    fragments: &[SessionFragment],
    created_at: i64,
) -> Result<Vec<WrittenShard>> {
    if fragments.is_empty() {
        return Err(Error::SealAborted("cannot seal zero sessions".into()));
    }
    let shard_id = next_shard_id(repo, author_hash, fragments)?;
    match build_and_compress(repo, author_hash, &shard_id, fragments, created_at) {
        Ok(written) => Ok(vec![written]),
        Err(Error::SealAborted(_)) if fragments.len() > 1 => {
            // Hard cap exceeded: split the session set and retry each half.
            let mid = fragments.len() / 2;
            let mut out = write_shard_inner(repo, author_hash, &fragments[..mid], created_at)?;
            out.extend(write_shard_inner(
                repo,
                author_hash,
                &fragments[mid..],
                created_at,
            )?);
            Ok(out)
        }
        Err(e) => Err(e),
    }
}

fn build_and_compress(
    repo: &Repo,
    author_hash: &str,
    shard_id: &str,
    fragments: &[SessionFragment],
    created_at: i64,
) -> Result<WrittenShard> {
    let policy = &repo.manifest.seal;
    if repo.manifest.archive.record_codec != "jsonl" {
        return Err(Error::Config(format!(
            "record_codec '{}' is not supported yet (v1 writes jsonl)",
            repo.manifest.archive.record_codec
        )));
    }
    if repo.manifest.archive.compression != "zstd" {
        return Err(Error::Config(format!(
            "compression '{}' is not supported yet",
            repo.manifest.archive.compression
        )));
    }

    let mut source_kinds: Vec<String> = Vec::new();
    let mut session_ids: Vec<String> = Vec::new();
    let mut session_started: Vec<i64> = Vec::new();
    let mut body: Vec<Record> = Vec::new();
    for frag in fragments {
        for (i, record) in frag.records.iter().enumerate() {
            if i == 0 {
                match record {
                    Record::Session(s) => {
                        if !source_kinds.contains(&s.source_kind) {
                            source_kinds.push(s.source_kind.clone());
                        }
                        session_ids.push(s.id.clone());
                        session_started.push(s.started_at);
                    }
                    _ => {
                        return Err(Error::Integrity(format!(
                            "fragment {} does not start with a session record",
                            frag.session_id
                        )));
                    }
                }
            }
            body.push(record.clone());
        }
    }

    let header = Record::ShardHeader(ShardHeader {
        v: RECORD_VERSION,
        shard_id: shard_id.to_string(),
        record_codec: "jsonl".into(),
        compression: "zstd".into(),
        dict_version: None,
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        created_at,
        source_kinds,
        metadata: serde_json::Map::new(),
        extra: serde_json::Map::new(),
    });

    // Logical hash covers header + body, excluding the footer.
    let mut pre_footer = vec![header];
    pre_footer.extend(body.clone());
    let logical = shard_logical_hash(&{
        let mut tmp = pre_footer.clone();
        // Placeholder footer so shard_logical_hash can find the boundary.
        tmp.push(Record::ShardFooter(ShardFooter {
            v: RECORD_VERSION,
            record_count: 0,
            session_count: 0,
            logical_sha256: String::new(),
            created_at,
            metadata: serde_json::Map::new(),
            extra: serde_json::Map::new(),
        }));
        tmp
    })?;

    let footer = Record::ShardFooter(ShardFooter {
        v: RECORD_VERSION,
        record_count: (pre_footer.len() + 1) as u64,
        session_count: session_ids.len() as u64,
        logical_sha256: logical.clone(),
        created_at,
        metadata: serde_json::Map::new(),
        extra: serde_json::Map::new(),
    });

    let mut stream = pre_footer;
    stream.push(footer);
    let uncompressed = canonical_lines(&stream)?;
    let uncompressed_bytes = uncompressed.len() as u64;

    let compressed = compress(&uncompressed, repo.manifest.archive.zstd_level)?;
    let compressed_len = compressed.len() as u64;

    if compressed_len > policy.commit_absolute_max_bytes {
        return Err(Error::SealAborted(format!(
            "shard {shard_id} compresses to {compressed_len} bytes, above the absolute cap {}",
            policy.commit_absolute_max_bytes
        )));
    }
    if compressed_len > policy.shard_hard_max_bytes {
        return Err(Error::SealAborted(format!(
            "shard {shard_id} compresses to {compressed_len} bytes, above the hard cap {}",
            policy.shard_hard_max_bytes
        )));
    }

    // Path: <shard_dir>/<author_hash>/YYYY/MM/<shard_id>.jsonl.zst
    let ym = epoch_ms_to_rfc3339(created_at)?;
    let date = &ym[..10]; // "YYYY-MM-DD"
    let mut parts = date.split('-');
    let year = parts.next().unwrap_or("0000");
    let month = parts.next().unwrap_or("00");
    let dir = repo.shard_dir().join(author_hash).join(year).join(month);
    std::fs::create_dir_all(&dir)?;
    let filename = format!("{shard_id}.jsonl.zst");
    let final_path = dir.join(&filename);
    if final_path.exists() {
        return Err(Error::Integrity(format!(
            "shard path already exists, refusing to overwrite: {}",
            final_path.display()
        )));
    }

    // Temp file + fsync + rename, in the same directory.
    let tmp_path = dir.join(format!("{shard_id}.jsonl.zst.tmp{})", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp_path)?;
        f.write_all(&compressed)?;
        f.sync_all()?;
    }

    // Verify by reading back before making the shard visible.
    let readback = std::fs::read(&tmp_path)?;
    verify_compressed(repo, &readback, &stream, shard_id)?;
    std::fs::rename(&tmp_path, &final_path)?;

    let rel = pathdiff(&final_path, &repo.root)?;
    Ok(WrittenShard {
        shard_id: shard_id.to_string(),
        path: rel,
        record_codec: "jsonl".into(),
        compression: "zstd".into(),
        dict_version: None,
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        created_at,
        source_kinds: stream_source_kinds(&stream),
        logical_sha256: logical,
        file_sha256: file_hash(&compressed),
        bytes: compressed_len,
        uncompressed_bytes,
        record_count: stream.len() as u64,
        session_count: session_ids.len() as u64,
        session_ids,
        session_first_started_at: session_started.iter().copied().min().unwrap_or(created_at),
        session_last_started_at: session_started.iter().copied().max().unwrap_or(created_at),
    })
}

fn stream_source_kinds(stream: &[Record]) -> Vec<String> {
    let mut out = Vec::new();
    for r in stream {
        if let Record::ShardHeader(h) = r {
            out.extend(h.source_kinds.iter().cloned());
        }
    }
    out
}

fn compress(data: &[u8], level: u32) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = zstd::Encoder::new(&mut out, level as i32)?;
        // Frame content checksum so truncated/corrupt frames fail on decode.
        encoder.set_parameter(zstd::zstd_safe::CParameter::ChecksumFlag(true))?;
        // Long-distance matching for large repeats; ignore if unsupported.
        let _ = encoder.set_parameter(zstd::zstd_safe::CParameter::EnableLongDistanceMatching(
            true,
        ));
        encoder.write_all(data)?;
        encoder.finish()?;
    }
    Ok(out)
}

/// Cold repack: re-compress an existing shard at a different zstd level
/// without changing its logical content (same `logical_sha256`, same path).
///
/// Used for "cold storage" repacking at a higher level (e.g. 19) to shrink
/// already-sealed shards, trading CPU for space. The shard's file hash and
/// compressed size change, so the caller must update the shard index.
///
/// Returns the updated `WrittenShard` (new `bytes`/`file_sha256`). The
/// `compression` field reports the level used; `dict_version` stays None.
pub fn repack_shard(repo: &Repo, path: &Path, level: u32) -> Result<WrittenShard> {
    let (records, _info) = read_shard(repo, path)?;
    let stream_bytes = canonical_lines(&records)?;
    let compressed = compress(&stream_bytes, level)?;
    let compressed_len = compressed.len() as u64;

    let policy = &repo.manifest.seal;
    if compressed_len > policy.commit_absolute_max_bytes {
        return Err(Error::SealAborted(format!(
            "repacked shard {} compresses to {} bytes, above the absolute cap {}",
            path.display(),
            compressed_len,
            policy.commit_absolute_max_bytes
        )));
    }

    // Write to a temp file in the same dir, verify readback, then rename
    // over the original so the shard path (and index/catalog references)
    // stay stable.
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension(format!("zst.tmp{}", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp_path)?;
        f.write_all(&compressed)?;
        f.sync_all()?;
    }
    let readback = std::fs::read(&tmp_path)?;
    // verify_compressed only uses shard_id in its error message.
    verify_compressed(repo, &readback, &records, "repacked")?;
    std::fs::rename(&tmp_path, path)?;

    // Recompute header/footer-derived fields from the records we just re-wrote.
    let header_shard_id = records
        .first()
        .and_then(|r| match r {
            Record::ShardHeader(h) => Some(h.shard_id.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let (created_at, logical_sha256, session_count) = records
        .last()
        .and_then(|r| match r {
            Record::ShardFooter(f) => {
                Some((f.created_at, f.logical_sha256.clone(), f.session_count))
            }
            _ => None,
        })
        .unwrap_or((0, String::new(), 0));

    Ok(WrittenShard {
        shard_id: header_shard_id,
        path: pathdiff(path, &repo.root)?,
        record_codec: "jsonl".into(),
        compression: format!("zstd-{level}"),
        dict_version: None,
        tool_version: env!("CARGO_PKG_VERSION").to_string(),
        created_at,
        source_kinds: stream_source_kinds(&records),
        logical_sha256,
        file_sha256: file_hash(&compressed),
        bytes: compressed_len,
        uncompressed_bytes: stream_bytes.len() as u64,
        record_count: records.len() as u64,
        session_count,
        session_ids: Vec::new(),
        session_first_started_at: 0,
        session_last_started_at: 0,
    })
}

/// Decompress a shard file into canonical record bytes.
pub fn decompress_shard(compressed: &[u8]) -> Result<Vec<u8>> {
    let mut decoder = zstd::Decoder::new(compressed)?;
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut decoder, &mut out)?;
    Ok(out)
}

/// Full verification of an on-disk shard: zstd framing, header/footer,
/// record counts, session contiguity, logical and file hashes.
///
/// `expected` optionally pins the file hash and logical hash (from the shard
/// index); when absent they are computed and returned.
pub fn verify_shard_file(
    repo: &Repo,
    path: &Path,
    expected_file_hash: Option<&str>,
    expected_logical_hash: Option<&str>,
) -> Result<WrittenShard> {
    // A missing shard is the one IO failure worth its own message: the raw
    // `io: …` text differs per OS ("No such file" vs the Windows wording),
    // so name it here in stable terms.
    let compressed = std::fs::read(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            Error::Integrity(format!("missing shard on disk: {}", path.display()))
        } else {
            Error::Io(e)
        }
    })?;
    let stream_bytes = decompress_shard(&compressed)?;
    let records = parse_record_stream(&stream_bytes)?;
    let shard = verify_stream(repo, &records, &compressed)?;
    if let Some(h) = expected_file_hash
        && shard.file_sha256 != h
    {
        return Err(Error::Integrity(format!(
            "{}: file hash mismatch (expected {h}, got {})",
            path.display(),
            shard.file_sha256
        )));
    }
    if let Some(h) = expected_logical_hash
        && shard.logical_sha256 != h
    {
        return Err(Error::Integrity(format!(
            "{}: logical hash mismatch (expected {h}, got {})",
            path.display(),
            shard.logical_sha256
        )));
    }
    Ok(shard)
}

fn verify_compressed(
    repo: &Repo,
    compressed: &[u8],
    expected_stream: &[Record],
    shard_id: &str,
) -> Result<()> {
    let stream_bytes = decompress_shard(compressed)?;
    let records = parse_record_stream(&stream_bytes)?;
    if records != expected_stream {
        return Err(Error::Integrity(format!(
            "shard {shard_id}: readback does not match the written record stream"
        )));
    }
    let _ = repo;
    Ok(())
}

fn verify_stream(repo: &Repo, records: &[Record], compressed: &[u8]) -> Result<WrittenShard> {
    let (Some(Record::ShardHeader(header)), Some(Record::ShardFooter(footer))) =
        (records.first(), records.last())
    else {
        return Err(Error::Integrity(
            "shard must start with shard_header and end with shard_footer".into(),
        ));
    };
    if header.record_codec != repo.manifest.archive.record_codec {
        return Err(Error::Integrity(format!(
            "shard {} codec '{}' != manifest '{}'",
            header.shard_id, header.record_codec, repo.manifest.archive.record_codec
        )));
    }

    // Record count.
    if footer.record_count != records.len() as u64 {
        return Err(Error::Integrity(format!(
            "shard {}: footer record_count {} != actual {}",
            header.shard_id,
            footer.record_count,
            records.len()
        )));
    }

    // Sessions: contiguous runs, never split, sorted by (started_at, id).
    let mut session_count = 0u64;
    let mut session_ids: Vec<String> = Vec::new();
    let mut last_key: Option<(i64, String)> = None;
    let mut current_session: Option<String> = None;
    for record in &records[1..records.len() - 1] {
        match record {
            Record::Session(s) => {
                session_count += 1;
                session_ids.push(s.id.clone());
                let key = (s.started_at, s.id.clone());
                if let Some(prev) = &last_key
                    && prev >= &key
                {
                    return Err(Error::Integrity(format!(
                        "shard {}: sessions not sorted by (started_at, id)",
                        header.shard_id
                    )));
                }
                last_key = Some(key);
                current_session = Some(s.id.clone());
            }
            other => {
                // media_ref records are content-addressed and carry no session
                // id; like the shard header/footer they may legitimately appear
                // anywhere in the stream, outside any session run.
                if matches!(other, Record::MediaRef(_)) {
                    continue;
                }
                let sid = other.session_id().ok_or_else(|| {
                    Error::Integrity(format!(
                        "shard {}: {} record outside a session",
                        header.shard_id,
                        other.record_type()
                    ))
                })?;
                if current_session.as_deref() != Some(sid) {
                    return Err(Error::Integrity(format!(
                        "shard {}: record from session {sid} interrupts session {:?}",
                        header.shard_id, current_session
                    )));
                }
            }
        }
    }
    if footer.session_count != session_count {
        return Err(Error::Integrity(format!(
            "shard {}: footer session_count {} != actual {}",
            header.shard_id, footer.session_count, session_count
        )));
    }

    // Session time range for the catalog entry.
    let mut starts: Vec<i64> = Vec::new();
    for r in records {
        if let Record::Session(s) = r {
            starts.push(s.started_at);
        }
    }

    // Logical hash excludes the footer.
    let logical = shard_logical_hash(records)?;
    if logical != footer.logical_sha256 {
        return Err(Error::Integrity(format!(
            "shard {}: footer logical hash {} != computed {}",
            header.shard_id, footer.logical_sha256, logical
        )));
    }

    Ok(WrittenShard {
        shard_id: header.shard_id.clone(),
        path: String::new(), // filled by caller for on-disk shards
        record_codec: header.record_codec.clone(),
        compression: header.compression.clone(),
        dict_version: header.dict_version.clone(),
        tool_version: header.tool_version.clone(),
        created_at: header.created_at,
        source_kinds: header.source_kinds.clone(),
        logical_sha256: logical,
        file_sha256: file_hash(compressed),
        bytes: compressed.len() as u64,
        uncompressed_bytes: 0, // filled by caller if needed
        record_count: records.len() as u64,
        session_count,
        session_ids,
        session_first_started_at: starts.iter().copied().min().unwrap_or(0),
        session_last_started_at: starts.iter().copied().max().unwrap_or(0),
    })
}

/// Parse a canonical JSONL record stream (one record per line).
pub fn parse_record_stream(bytes: &[u8]) -> Result<Vec<Record>> {
    let text = std::str::from_utf8(bytes)
        .map_err(|e| Error::Integrity(format!("shard stream is not valid UTF-8: {e}")))?;
    let mut records = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() {
            return Err(Error::Integrity(format!(
                "empty line {} in record stream",
                i + 1
            )));
        }
        let record: Record = serde_json::from_str(line).map_err(|e| {
            Error::Integrity(format!(
                "line {} of record stream is not a canonical record: {e}",
                i + 1
            ))
        })?;
        records.push(record);
    }
    if records.is_empty() {
        return Err(Error::Integrity("record stream is empty".into()));
    }
    Ok(records)
}

/// Read a shard and return its records plus verified metadata.
pub fn read_shard(repo: &Repo, path: &Path) -> Result<(Vec<Record>, WrittenShard)> {
    let info = verify_shard_file(repo, path, None, None)?;
    let compressed = std::fs::read(path)?;
    let stream_bytes = decompress_shard(&compressed)?;
    let records = parse_record_stream(&stream_bytes)?;
    let mut info = info;
    info.path = pathdiff(path, &repo.root)?;
    Ok((records, info))
}

/// Stream only the records belonging to one session from a shard
/// (direct `show` fallback; doc/plan.md section 8.10).
pub fn stream_session_from_shard(
    repo: &Repo,
    path: &Path,
    session_id: &str,
) -> Result<Vec<Record>> {
    let (records, _) = read_shard(repo, path)?;
    let out: Vec<Record> = records
        .into_iter()
        .filter(|r| r.session_id() == Some(session_id))
        .collect();
    if out.is_empty() {
        return Err(Error::Integrity(format!(
            "session {session_id} not found in {}",
            path.display()
        )));
    }
    Ok(out)
}

fn pathdiff(path: &Path, root: &Path) -> Result<String> {
    let rel = path
        .strip_prefix(root)
        .map_err(|_| Error::Config(format!("{} is not under repo root", path.display())))?;
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MediaRefRecord, MessageRecord, SessionRecord};
    use crate::staging::StagingStore;
    use serde_json::{Map, Value};

    fn init_repo(dir: &Path) -> Repo {
        std::fs::create_dir_all(dir.join("atrain")).unwrap();
        std::fs::write(
            dir.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        Repo::open(dir).unwrap()
    }

    fn fragment(id: &str, started: i64, payload: usize) -> SessionFragment {
        let mut records = vec![Record::Session(SessionRecord {
            v: RECORD_VERSION,
            id: id.into(),
            source_id: "src".into(),
            source_kind: "pi".into(),
            project_id: None,
            external_id: None,
            parent_session_id: None,
            root_session_id: None,
            title: Some(format!("session {id}")),
            cwd: Some("/home/dev/proj".into()),
            agent: None,
            model_provider: Some("example".into()),
            model_id: Some("model-x".into()),
            started_at: started,
            ended_at: Some(started + 1000),
            tokens: None,
            cost: Some("0.001".into()),
            raw_path: None,
            raw_hash: None,
            metadata: Map::new(),
            extra: Map::new(),
        })];
        if payload > 0 {
            records.push(Record::Message(MessageRecord {
                v: RECORD_VERSION,
                id: format!("{id}-m0"),
                session_id: id.into(),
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
                metadata: Map::new(),
                extra: {
                    let mut m = Map::new();
                    m.insert("pad".into(), Value::String("x".repeat(payload)));
                    m
                },
            }));
        }
        SessionFragment {
            session_id: id.into(),
            records,
        }
    }

    #[test]
    fn shard_roundtrips_with_header_footer_and_hashes() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let frags = vec![fragment("s1", 100, 64), fragment("s2", 200, 128)];
        let written = write_shard(&repo, "00000000", &frags).unwrap();
        assert_eq!(written.len(), 1);
        let w = &written[0];
        assert_eq!(w.session_count, 2);
        assert!(w.record_count >= 5); // header + 2 sessions + 2 messages + footer
        assert!(w.bytes < w.uncompressed_bytes, "text must compress");
        // Path layout: atrain/shards/<author_hash>/YYYY/MM/<shard_id>.jsonl.zst
        let comps: Vec<&str> = w.path.split('/').collect();
        assert_eq!(comps[0], "atrain");
        assert_eq!(comps[1], "shards");
        assert_eq!(comps[2], "00000000", "author_hash component: {}", w.path);
        assert_eq!(comps[3].len(), 4, "year component: {}", w.path);
        assert_eq!(comps[4].len(), 2, "month component: {}", w.path);
        assert_eq!(comps[5], format!("{}.jsonl.zst", w.shard_id));

        // Read back and verify.
        let path = repo.root.join(&w.path);
        let (records, info) = read_shard(&repo, &path).unwrap();
        assert_eq!(info.file_sha256, w.file_sha256);
        assert_eq!(info.logical_sha256, w.logical_sha256);
        assert!(matches!(records.first(), Some(Record::ShardHeader(_))));
        assert!(matches!(records.last(), Some(Record::ShardFooter(_))));

        // Verify against pinned hashes (index-style check).
        verify_shard_file(&repo, &path, Some(&w.file_sha256), Some(&w.logical_sha256)).unwrap();
        // Wrong pinned hash is rejected.
        assert!(verify_shard_file(&repo, &path, Some("deadbeef"), None).is_err());
    }

    #[test]
    fn media_refs_outside_session_runs_pass_verification() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let mut frags = vec![fragment("s1", 100, 16), fragment("s2", 200, 16)];
        // media_ref records carry no session id; the staging store may place
        // them between or after session runs, and verification must accept
        // them (regression: "media_ref record outside a session").
        let media = Record::MediaRef(MediaRefRecord {
            v: RECORD_VERSION,
            id: "blob-1".into(),
            media_type: "image/png".into(),
            raw_size: 1234,
            metadata: Map::new(),
            extra: Map::new(),
        });
        frags[0].records.push(media.clone()); // between sessions
        frags[1].records.push(media); // after the last session
        let written = write_shard(&repo, "00000000", &frags).unwrap();
        let path = repo.root.join(&written[0].path);
        verify_shard_file(
            &repo,
            &path,
            Some(&written[0].file_sha256),
            Some(&written[0].logical_sha256),
        )
        .unwrap();
    }

    #[test]
    fn shard_is_reproducible_for_same_inputs() {
        let tmp1 = tempfile::tempdir().unwrap();
        let repo1 = init_repo(tmp1.path());
        // Same instance ID in both repos so shard IDs and machine scope match.
        repo1.ensure_local_dirs().unwrap();
        std::fs::write(
            repo1.atrain_dir().join("instance.toml"),
            "instance_id = \"fixed-test-instance\"\n",
        )
        .unwrap();
        let tmp2 = tempfile::tempdir().unwrap();
        let repo2 = init_repo(tmp2.path());
        repo2.ensure_local_dirs().unwrap();
        std::fs::write(
            repo2.atrain_dir().join("instance.toml"),
            "instance_id = \"fixed-test-instance\"\n",
        )
        .unwrap();

        let frags = vec![fragment("s1", 100, 64), fragment("s2", 200, 32)];
        // Fixed clock: the shard header carries created_at, so identical
        // logical content sealed at different times legitimately differs.
        let created = 1793109792000;
        let w1 = write_shard_inner(&repo1, "00000000", &frags, created).unwrap();
        let w2 = write_shard_inner(&repo2, "00000000", &frags, created).unwrap();
        assert_eq!(w1[0].logical_sha256, w2[0].logical_sha256);
        assert_eq!(w1[0].file_sha256, w2[0].file_sha256);
        assert_eq!(w1[0].shard_id, w2[0].shard_id);
    }

    #[test]
    fn a_session_that_grew_seals_into_a_new_shard_id() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let before = next_shard_id(&repo, "author", &[fragment("s1", 100, 64)]).unwrap();

        // The same session with one more record (what incremental staging
        // seals after the source file grew): the id must change, or the
        // second seal would collide with the shard already on disk.
        let mut grown = fragment("s1", 100, 64);
        grown.records.push(Record::Message(MessageRecord {
            v: RECORD_VERSION,
            id: "s1-m1".into(),
            session_id: "s1".into(),
            external_id: None,
            seq: 1,
            parent_id: None,
            role: "assistant".into(),
            timestamp: 200,
            model_provider: None,
            model_id: None,
            stop_reason: None,
            duration_ms: None,
            tokens: None,
            cost: None,
            response_id: None,
            metadata: Map::new(),
            extra: Map::new(),
        }));
        let after = next_shard_id(&repo, "author", &[grown]).unwrap();
        assert_ne!(before, after);

        // Identical content keeps its id, so re-sealing it is still refused
        // as a duplicate rather than written twice.
        assert_eq!(
            before,
            next_shard_id(&repo, "author", &[fragment("s1", 100, 64)]).unwrap()
        );
    }

    #[test]
    fn truncated_shard_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let written = write_shard(&repo, "00000000", &[fragment("s1", 100, 4096)]).unwrap();
        let path = repo.root.join(&written[0].path);
        let full = std::fs::read(&path).unwrap();
        // Truncate to half: zstd framing or footer check must fail.
        std::fs::write(&path, &full[..full.len() / 2]).unwrap();
        assert!(read_shard(&repo, &path).is_err());
    }

    #[test]
    fn corrupt_shard_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let written = write_shard(&repo, "00000000", &[fragment("s1", 100, 4096)]).unwrap();
        let path = repo.root.join(&written[0].path);
        let mut full = std::fs::read(&path).unwrap();
        // Flip a byte deep inside the compressed stream.
        let mid = full.len() / 2;
        full[mid] ^= 0xFF;
        std::fs::write(&path, &full).unwrap();
        assert!(read_shard(&repo, &path).is_err());
    }

    #[test]
    fn hard_cap_splits_session_set() {
        let tmp = tempfile::tempdir().unwrap();
        // Hard cap between one session's compressed size and two sessions',
        // forcing the split path; pads are high-entropy so zstd cannot help.
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n\n[seal]\nshard_hard_max_bytes = 6000\ncommit_absolute_max_bytes = 100000\n",
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();

        // Pseudo-random pads (seeded LCG) so zstd cannot compress them away.
        fn noisy(id: &str, started: i64, seed: u32, n: usize) -> SessionFragment {
            let mut state = seed;
            let mut s = String::new();
            for _ in 0..n {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                // Keep bytes in the printable ASCII range so JSON stays valid.
                s.push(char::from(b'!' + ((state >> 24) % 90) as u8));
            }
            let mut frag = fragment(id, started, 0);
            frag.records.push(Record::Message(MessageRecord {
                v: RECORD_VERSION,
                id: format!("{id}-m0"),
                session_id: id.into(),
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
                metadata: Map::new(),
                extra: {
                    let mut m = Map::new();
                    m.insert("pad".into(), Value::String(s));
                    m
                },
            }));
            frag
        }

        let written = write_shard(
            &repo,
            "00000000",
            &[noisy("a", 1, 12345, 4096), noisy("b", 2, 999, 4096)],
        )
        .unwrap();
        assert_eq!(written.len(), 2, "over-cap shard must split into two");
        assert!(written.iter().all(|w| w.bytes <= 6000));
        // Both shards verify.
        for w in &written {
            verify_shard_file(&repo, &repo.root.join(&w.path), Some(&w.file_sha256), None).unwrap();
        }
    }

    #[test]
    fn single_oversized_session_aborts() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n\n[seal]\nshard_hard_max_bytes = 100\ncommit_absolute_max_bytes = 100000\n",
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();
        let err = write_shard(&repo, "00000000", &[fragment("huge", 1, 65536)]).unwrap_err();
        assert!(matches!(err, Error::SealAborted(_)), "got: {err}");
    }

    #[test]
    fn refuses_to_overwrite_existing_shard_path() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        repo.ensure_local_dirs().unwrap();
        std::fs::write(
            repo.atrain_dir().join("instance.toml"),
            "instance_id = \"fixed\"\n",
        )
        .unwrap();
        let frags = vec![fragment("s1", 100, 8)];
        let created = 1793109792000;
        let first = write_shard_inner(&repo, "00000000", &frags, created).unwrap();
        // Writing the same shard ID again must be refused, not overwritten.
        let err =
            build_and_compress(&repo, "00000000", &first[0].shard_id, &frags, created).unwrap_err();
        assert!(
            matches!(err, Error::Integrity(ref m) if m.contains("already exists")),
            "got: {err}"
        );
        // The original shard is untouched.
        verify_shard_file(
            &repo,
            &repo.root.join(&first[0].path),
            Some(&first[0].file_sha256),
            None,
        )
        .unwrap();
    }

    #[test]
    fn stream_session_extracts_one_session() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let frags = vec![fragment("s1", 100, 8), fragment("s2", 200, 8)];
        let written = write_shard(&repo, "00000000", &frags).unwrap();
        let path = repo.root.join(&written[0].path);
        let records = stream_session_from_shard(&repo, &path, "s2").unwrap();
        assert_eq!(records.len(), 2);
        assert!(matches!(records[0], Record::Session(ref s) if s.id == "s2"));
        assert!(stream_session_from_shard(&repo, &path, "nope").is_err());
    }

    #[test]
    fn staging_integration_fragment_to_shard() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let store = StagingStore::new(&repo).unwrap();
        store.write_fragment(&fragment("s1", 100, 16)).unwrap();
        store.write_fragment(&fragment("s2", 200, 16)).unwrap();
        let frags = store.list_fragments().unwrap();
        let written = write_shard(&repo, "00000000", &frags).unwrap();
        assert_eq!(written[0].session_count, 2);
    }
}

#[cfg(test)]
mod shard_path_tests {
    use super::*;
    use crate::model::SessionRecord;
    use crate::staging::SessionFragment;
    use serde_json::Map;

    #[test]
    fn shard_path_uses_year_and_month() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();
        let frag = SessionFragment {
            session_id: "s1".into(),
            records: vec![Record::Session(SessionRecord {
                v: RECORD_VERSION,
                id: "s1".into(),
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
                started_at: 1700000000000,
                ended_at: None,
                tokens: None,
                cost: None,
                raw_path: None,
                raw_hash: None,
                metadata: Map::new(),
                extra: Map::new(),
            })],
        };
        let written = write_shard(&repo, "deadbeef", &[frag]).unwrap();
        let path = &written[0].path;
        // atrain/shards/<hash>/<YYYY>/<MM>/<id>.jsonl.zst — the second-to-last
        // segment must be the month, not the day (regression: an earlier
        // version wrote the day there).
        let parts: Vec<&str> = path.split('/').collect();
        let now = crate::util::epoch_ms_to_rfc3339(crate::util::now_epoch_ms()).unwrap();
        let date: Vec<&str> = now[..10].split('-').collect();
        assert_eq!(parts[parts.len() - 3], date[0], "{path}");
        assert_eq!(parts[parts.len() - 2], date[1], "{path}");
    }
}
