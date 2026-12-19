//! Media pack writer / reader / index (Phase 3, P3-5).
//!
//! Binary blobs (images and other attachments) never live inside record
//! streams. They are appended to zstd-compressed *packs* under `media/`
//! (`.pack.zst`, Git LFS tracked), and a plain-JSONL index
//! (`media/media.index.jsonl`) maps each blob id — `blake3(content)` hex —
//! to its pack, byte offset, and length **within the decompressed pack
//! stream**.
//!
//! Dedup: a blob whose id is already indexed is never stored twice.
//! Policy: `[media].store_images = "separate"` writes packs; `"none"`
//! records nothing and writes no bytes.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Repo;
use crate::error::{Error, Result};
use crate::ids;

/// Where media bytes go, per `[media].store_images`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaPolicy {
    /// Store blobs in separate packs (default).
    Separate,
    /// Do not store media bytes at all.
    None,
}

impl MediaPolicy {
    pub fn from_store_images(value: &str) -> Result<MediaPolicy> {
        match value {
            "separate" => Ok(MediaPolicy::Separate),
            "none" => Ok(MediaPolicy::None),
            other => Err(Error::Config(format!(
                "invalid [media].store_images {other:?} (want \"separate\" or \"none\")"
            ))),
        }
    }
}

/// One indexed blob in a media pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaIndexEntry {
    /// blake3(content), hex.
    pub id: String,
    /// e.g. `image/png`.
    pub media_type: String,
    /// Uncompressed blob size in bytes.
    pub raw_size: u64,
    /// Pack path relative to the repo root, e.g. `media/pack-0001.pack.zst`.
    pub pack: String,
    /// Byte offset within the **decompressed** pack stream.
    pub offset: u64,
    /// Blob length in bytes.
    pub length: u64,
}

/// The media index: id -> entry, persisted as JSONL.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaIndex {
    entries: BTreeMap<String, MediaIndexEntry>,
}

impl MediaIndex {
    pub fn get(&self, id: &str) -> Option<&MediaIndexEntry> {
        self.entries.get(id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> impl Iterator<Item = &MediaIndexEntry> {
        self.entries.values()
    }

    pub fn load(path: &Path) -> Result<MediaIndex> {
        if !path.exists() {
            return Ok(MediaIndex::default());
        }
        let text = std::fs::read_to_string(path)?;
        let mut entries = BTreeMap::new();
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let entry: MediaIndexEntry = serde_json::from_str(line)
                .map_err(|e| Error::Config(format!("{} line {}: {e}", path.display(), i + 1)))?;
            entries.insert(entry.id.clone(), entry);
        }
        Ok(MediaIndex { entries })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = String::new();
        for entry in self.entries.values() {
            out.push_str(&serde_json::to_string(entry)?);
            out.push('\n');
        }
        std::fs::write(path, out)?;
        Ok(())
    }
}

/// Append-only media pack writer.
///
/// Blobs are concatenated (uncompressed) into a pack stream that is zstd
/// compressed on flush. When the pending buffer exceeds
/// `pack_target_bytes`, the current pack is flushed and a new one started,
/// so packs stay near the configured target. Duplicate blob ids are skipped.
pub struct MediaPackWriter<'a> {
    repo: &'a Repo,
    policy: MediaPolicy,
    index: MediaIndex,
    /// Pending decompressed bytes for the current pack.
    buffer: Vec<u8>,
    /// Pack sequence number for the pack currently being filled.
    pack_seq: u64,
    /// Packs written so far (by relative path).
    written: Vec<String>,
    /// Blobs newly stored this session (dedup hits not counted).
    stored: usize,
    target_bytes: u64,
}

impl<'a> MediaPackWriter<'a> {
    pub fn new(repo: &'a Repo, policy: MediaPolicy) -> Result<MediaPackWriter<'a>> {
        let media_dir = repo.root.join(&repo.manifest.archive.media_dir);
        let index = MediaIndex::load(&media_dir.join("media.index.jsonl"))?;
        // Continue numbering after existing packs.
        let pack_seq = count_packs(&media_dir)? + 1;
        Ok(MediaPackWriter {
            repo,
            policy,
            index,
            buffer: Vec::new(),
            pack_seq,
            written: Vec::new(),
            stored: 0,
            target_bytes: repo.manifest.media.pack_target_bytes.max(1),
        })
    }

    /// Number of blobs newly stored during this session (dedup hits
    /// excluded).
    pub fn stored(&self) -> usize {
        self.stored
    }

    /// Index path for this repo's media dir.
    pub fn index_path(repo: &Repo) -> PathBuf {
        repo.root
            .join(&repo.manifest.archive.media_dir)
            .join("media.index.jsonl")
    }

    /// Add a blob. Returns its index entry, or `Ok(None)` when the policy is
    /// `none` or the blob is already stored (dedup).
    pub fn add_blob(&mut self, media_type: &str, bytes: &[u8]) -> Result<Option<MediaIndexEntry>> {
        if self.policy == MediaPolicy::None {
            return Ok(None);
        }
        let id = ids::media_id(bytes);
        if let Some(existing) = self.index.get(&id) {
            return Ok(Some(existing.clone()));
        }
        let offset = self.buffer.len() as u64;
        self.buffer.extend_from_slice(bytes);
        self.stored += 1;
        let entry = MediaIndexEntry {
            id: id.clone(),
            media_type: media_type.to_string(),
            raw_size: bytes.len() as u64,
            pack: String::new(), // filled at flush
            offset,
            length: bytes.len() as u64,
        };
        // The entry is indexed under the pack currently being filled; the
        // flush below (when the target is reached) writes exactly this pack.
        self.index.entries.insert(
            entry.id.clone(),
            MediaIndexEntry {
                pack: pack_name(&self.repo.manifest.archive.media_dir, self.pack_seq),
                ..entry.clone()
            },
        );
        if self.buffer.len() as u64 >= self.target_bytes {
            self.flush_current_pack()?;
        }
        Ok(Some(self.index.get(&id).cloned().unwrap()))
    }

    fn flush_current_pack(&mut self) -> Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let media_dir = self.repo.root.join(&self.repo.manifest.archive.media_dir);
        std::fs::create_dir_all(&media_dir)?;
        let seq = self.pack_seq;
        // Write the zstd-compressed pack. Every buffered entry was indexed
        // under pack_name(seq) at add time, so names line up.
        let mut encoder = zstd::Encoder::new(
            File::create(media_dir.join(format!("pack-{seq:04}.pack.zst")))?,
            9,
        )?;
        encoder.write_all(&self.buffer)?;
        encoder.finish()?;
        self.buffer.clear();
        self.pack_seq = seq + 1;
        self.written
            .push(pack_name(&self.repo.manifest.archive.media_dir, seq));
        Ok(())
    }

    /// Flush any pending pack and persist the index. Returns pack paths
    /// written during this session.
    pub fn finish(mut self) -> Result<Vec<String>> {
        self.flush_current_pack()?;
        self.index.save(&MediaPackWriter::index_path(self.repo))?;
        Ok(self.written)
    }
}

/// Repo-root-relative pack path for an index entry. `entry.pack` is joined
/// onto the repo root by readers, so it must include the configured media dir.
fn pack_name(media_dir: &str, seq: u64) -> String {
    format!("{media_dir}/pack-{seq:04}.pack.zst")
}

fn count_packs(media_dir: &Path) -> Result<u64> {
    if !media_dir.is_dir() {
        return Ok(0);
    }
    let mut n = 0;
    for entry in std::fs::read_dir(media_dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "zst") {
            n += 1;
        }
    }
    Ok(n)
}

/// Decompress a media pack into memory (packs are bounded by
/// `pack_hard_max_bytes` in practice).
fn read_pack_bytes(path: &Path) -> Result<Vec<u8>> {
    let mut compressed = Vec::new();
    File::open(path)
        .map_err(|e| Error::Integrity(format!("missing media pack {}: {e}", path.display())))?
        .read_to_end(&mut compressed)?;
    let mut decoder = zstd::Decoder::new(compressed.as_slice())
        .map_err(|e| Error::Integrity(format!("corrupt media pack {}: {e}", path.display())))?;
    let mut out = Vec::new();
    decoder
        .read_to_end(&mut out)
        .map_err(|e| Error::Integrity(format!("corrupt media pack {}: {e}", path.display())))?;
    Ok(out)
}

/// Extract one blob from compressed media pack bytes.
///
/// The pack is a zstd frame over the concatenated (uncompressed) blob
/// stream; `offset`/`length` are positions within that decompressed stream,
/// exactly as recorded in `media.index.jsonl`. The extracted bytes must hash
/// (blake3) to `expected_id`.
pub fn extract_blob(
    pack_compressed: &[u8],
    offset: u64,
    length: u64,
    expected_id: &str,
) -> Result<Vec<u8>> {
    let mut decoder = zstd::Decoder::new(pack_compressed)
        .map_err(|e| Error::Integrity(format!("corrupt media pack: {e}")))?;
    let mut pack = Vec::new();
    decoder
        .read_to_end(&mut pack)
        .map_err(|e| Error::Integrity(format!("corrupt media pack: {e}")))?;
    let start = offset as usize;
    let end = start
        .checked_add(length as usize)
        .filter(|e| *e <= pack.len())
        .ok_or_else(|| {
            Error::Integrity(format!(
                "media entry {expected_id} out of bounds ({start}..{} of {})",
                start.saturating_add(length as usize),
                pack.len()
            ))
        })?;
    let bytes = &pack[start..end];
    let actual = ids::media_id(bytes);
    if actual != expected_id {
        return Err(Error::Integrity(format!(
            "media pack corrupt: blob {expected_id} hashes to {actual}"
        )));
    }
    Ok(bytes.to_vec())
}

/// Read one blob by id from the repo's media packs.
///
/// Errors with `Error::Integrity` when the pack is missing or corrupt, or
/// when the blob bytes do not hash to the expected id.
pub fn read_blob(repo: &Repo, id: &str) -> Result<Vec<u8>> {
    let index = MediaIndex::load(&MediaPackWriter::index_path(repo))?;
    let entry = index
        .get(id)
        .ok_or_else(|| Error::Integrity(format!("media id {id} not in index")))?;
    let pack_path = repo.root.join(&entry.pack);
    let pack = std::fs::read(&pack_path).map_err(|e| {
        Error::Integrity(format!("missing media pack {}: {e}", pack_path.display()))
    })?;
    extract_blob(&pack, entry.offset, entry.length, id)
        .map_err(|e| Error::Integrity(format!("{}: {e}", entry.pack)))
}

/// Verify every indexed blob: pack exists, decompresses, and each blob
/// hashes to its id. Returns the number of blobs checked, or an
/// `Error::Integrity` naming the first failure.
pub fn verify_media(repo: &Repo) -> Result<usize> {
    let index = MediaIndex::load(&MediaPackWriter::index_path(repo))?;
    let mut packs: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut checked = 0;
    for entry in index.entries() {
        let pack = packs.entry(entry.pack.clone()).or_insert_with(|| {
            read_pack_bytes(&repo.root.join(&entry.pack)).unwrap_or_else(|_| Vec::new())
        });
        if pack.is_empty() {
            return Err(Error::Integrity(format!(
                "media pack {} missing or corrupt",
                entry.pack
            )));
        }
        let start = entry.offset as usize;
        let end = start
            .checked_add(entry.length as usize)
            .filter(|e| *e <= pack.len())
            .ok_or_else(|| {
                Error::Integrity(format!(
                    "entry {} out of bounds in {}",
                    entry.id, entry.pack
                ))
            })?;
        let actual = ids::media_id(&pack[start..end]);
        if actual != entry.id {
            return Err(Error::Integrity(format!(
                "media blob {} hashes to {actual} in {}",
                entry.id, entry.pack
            )));
        }
        checked += 1;
    }
    Ok(checked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn repo_with(store_images: &str) -> (TempDir, Repo) {
        repo_with_target(store_images, 64 * 1024 * 1024)
    }

    fn repo_with_target(store_images: &str, pack_target: u64) -> (TempDir, Repo) {
        let tmp = TempDir::new().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            format!(
                "manifest_version = 1\n[media]\nstore_images = {store_images:?}\npack_target_bytes = {pack_target}\n"
            ),
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();
        (tmp, repo)
    }

    fn blob(marker: u8, len: usize) -> Vec<u8> {
        vec![marker; len]
    }

    #[test]
    fn write_then_read_roundtrips() {
        let (_tmp, repo) = repo_with("separate");
        let data = blob(7, 5000);
        let mut writer = MediaPackWriter::new(&repo, MediaPolicy::Separate).unwrap();
        let entry = writer.add_blob("image/png", &data).unwrap().unwrap();
        assert_eq!(entry.id, ids::media_id(&data));
        assert_eq!(entry.media_type, "image/png");
        assert_eq!(entry.raw_size, 5000);
        let written = writer.finish().unwrap();
        assert_eq!(written.len(), 1);

        let back = read_blob(&repo, &entry.id).unwrap();
        assert_eq!(back, data);
        assert_eq!(verify_media(&repo).unwrap(), 1);
    }

    #[test]
    fn duplicate_blobs_stored_once() {
        let (_tmp, repo) = repo_with("separate");
        let data = blob(3, 1024);
        let mut writer = MediaPackWriter::new(&repo, MediaPolicy::Separate).unwrap();
        let first = writer.add_blob("image/png", &data).unwrap().unwrap();
        let second = writer.add_blob("image/png", &data).unwrap().unwrap();
        assert_eq!(first, second);
        writer.finish().unwrap();

        let index = MediaIndex::load(&MediaPackWriter::index_path(&repo)).unwrap();
        assert_eq!(index.len(), 1);
        // Exactly one pack on disk, one blob inside.
        let media_dir = repo.root.join(&repo.manifest.archive.media_dir);
        let packs: Vec<_> = std::fs::read_dir(&media_dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "zst"))
            .collect();
        assert_eq!(packs.len(), 1);
    }

    #[test]
    fn dedup_across_sessions() {
        let (_tmp, repo) = repo_with("separate");
        let data = blob(9, 2048);
        // First "session".
        let mut w1 = MediaPackWriter::new(&repo, MediaPolicy::Separate).unwrap();
        w1.add_blob("image/png", &data).unwrap();
        w1.finish().unwrap();
        // Second "session" sees the id in the index and skips.
        let mut w2 = MediaPackWriter::new(&repo, MediaPolicy::Separate).unwrap();
        let again = w2.add_blob("image/png", &data).unwrap().unwrap();
        assert_eq!(again.id, ids::media_id(&data));
        let written = w2.finish().unwrap();
        assert!(written.is_empty(), "no new pack for a duplicate blob");
        let index = MediaIndex::load(&MediaPackWriter::index_path(&repo)).unwrap();
        assert_eq!(index.len(), 1);
    }

    #[test]
    fn large_blobs_roll_into_multiple_packs() {
        let (_tmp, repo) = repo_with_target("separate", 4096);
        // Target 4 KiB; add 1 KiB blobs -> several packs.
        let mut writer = MediaPackWriter::new(&repo, MediaPolicy::Separate).unwrap();
        let mut ids = Vec::new();
        for i in 0..10u8 {
            let entry = writer
                .add_blob("application/octet-stream", &blob(i, 1024))
                .unwrap()
                .unwrap();
            ids.push(entry.id);
        }
        writer.finish().unwrap();
        let written_count = {
            let media_dir = repo.root.join(&repo.manifest.archive.media_dir);
            std::fs::read_dir(&media_dir)
                .unwrap()
                .filter(|e| {
                    e.as_ref()
                        .unwrap()
                        .path()
                        .extension()
                        .is_some_and(|x| x == "zst")
                })
                .count()
        };
        assert!(
            written_count >= 3,
            "expected multiple packs, got {written_count}"
        );
        for id in &ids {
            assert!(read_blob(&repo, id).is_ok());
        }
        assert_eq!(verify_media(&repo).unwrap(), 10);
    }

    #[test]
    fn policy_none_writes_nothing() {
        let (_tmp, repo) = repo_with("none");
        let mut writer = MediaPackWriter::new(&repo, MediaPolicy::None).unwrap();
        assert!(
            writer
                .add_blob("image/png", &blob(1, 64))
                .unwrap()
                .is_none()
        );
        let written = writer.finish().unwrap();
        assert!(written.is_empty());
        let index = MediaIndex::load(&MediaPackWriter::index_path(&repo)).unwrap();
        assert!(index.is_empty());
    }

    #[test]
    fn missing_pack_is_reported() {
        let (_tmp, repo) = repo_with("separate");
        let data = blob(5, 128);
        let mut writer = MediaPackWriter::new(&repo, MediaPolicy::Separate).unwrap();
        let entry = writer.add_blob("image/png", &data).unwrap().unwrap();
        writer.finish().unwrap();
        // Delete the pack.
        std::fs::remove_file(repo.root.join(&entry.pack)).unwrap();
        let err = read_blob(&repo, &entry.id).unwrap_err();
        assert!(err.to_string().contains("missing media pack"), "{err}");
        let err = verify_media(&repo).unwrap_err();
        assert!(err.to_string().contains("missing or corrupt"), "{err}");
    }

    #[test]
    fn corrupt_pack_is_reported() {
        let (_tmp, repo) = repo_with("separate");
        let data = blob(2, 4096);
        let mut writer = MediaPackWriter::new(&repo, MediaPolicy::Separate).unwrap();
        let entry = writer.add_blob("image/png", &data).unwrap().unwrap();
        writer.finish().unwrap();
        // Flip bytes in the middle of the compressed pack.
        let path = repo.root.join(&entry.pack);
        let mut bytes = std::fs::read(&path).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        std::fs::write(&path, bytes).unwrap();
        let err = read_blob(&repo, &entry.id).unwrap_err();
        // Either the zstd frame breaks or the blob hash mismatches.
        assert!(
            err.to_string().contains("corrupt") || err.to_string().contains("hashes"),
            "{err}"
        );
    }

    #[test]
    fn extract_blob_from_pack_bytes() {
        let (_tmp, repo) = repo_with("separate");
        let a = blob(1, 100);
        let b = blob(2, 200);
        let mut writer = MediaPackWriter::new(&repo, MediaPolicy::Separate).unwrap();
        let ea = writer.add_blob("image/png", &a).unwrap().unwrap();
        let eb = writer.add_blob("image/png", &b).unwrap().unwrap();
        writer.finish().unwrap();
        let pack = std::fs::read(repo.root.join(&ea.pack)).unwrap();
        assert_eq!(
            extract_blob(&pack, ea.offset, ea.length, &ea.id).unwrap(),
            a
        );
        assert_eq!(
            extract_blob(&pack, eb.offset, eb.length, &eb.id).unwrap(),
            b
        );
        // Wrong id fails the blake3 check.
        let err = extract_blob(&pack, eb.offset, eb.length, &ea.id).unwrap_err();
        assert!(err.to_string().contains("hashes"), "{err}");
        // Out-of-bounds slice is rejected.
        let err = extract_blob(&pack, 0, u64::MAX, &ea.id).unwrap_err();
        assert!(err.to_string().contains("out of bounds"), "{err}");
    }

    #[test]
    fn invalid_policy_rejected() {
        assert!(MediaPolicy::from_store_images("inline").is_err());
        assert_eq!(
            MediaPolicy::from_store_images("separate").unwrap(),
            MediaPolicy::Separate
        );
        assert_eq!(
            MediaPolicy::from_store_images("none").unwrap(),
            MediaPolicy::None
        );
    }

    #[test]
    fn index_persists_jsonl() {
        let (_tmp, repo) = repo_with("separate");
        let mut writer = MediaPackWriter::new(&repo, MediaPolicy::Separate).unwrap();
        writer.add_blob("image/png", &blob(1, 10)).unwrap();
        writer.add_blob("image/jpeg", &blob(2, 20)).unwrap();
        writer.finish().unwrap();
        let index = MediaIndex::load(&MediaPackWriter::index_path(&repo)).unwrap();
        assert_eq!(index.len(), 2);
        let text = std::fs::read_to_string(MediaPackWriter::index_path(&repo)).unwrap();
        assert!(text.lines().all(|l| l.starts_with('{') && l.ends_with('}')));
    }
}
