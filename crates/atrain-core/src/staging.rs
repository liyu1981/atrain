//! Staging store (doc/plan.md sections 6, 8.4).
//!
//! Scan output lands here as per-session canonical JSONL fragments:
//!
//! ```text
//! <repo_root>/.atrain/staging/sessions/<session_id>.jsonl
//! ```
//!
//! A fragment starts with the `session` record followed by its
//! `session_event`/`message`/`part`/`part_chunk`/`media_ref` records in
//! source order. Fragment replacement is atomic (temp file + rename), and
//! re-staging a session replaces its fragment idempotently by stable ID.
//! Scanning never creates a Git object.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::canonical::{canonical_line, session_hash};
use crate::config::Repo;
use crate::error::{Error, Result};
use crate::model::Record;

/// One media blob discovered during ingest: decoded content plus its media
/// type.
///
/// Blobs travel from the parser to the pipeline, which packs them into the
/// `media/` packs. They are deliberately **not** part of the staged
/// fragment: shards only ever carry the content-addressed `media_ref`.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaBlob {
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// Media blobs by id (blake3 hex), deduplicated.
pub type MediaBlobs = BTreeMap<String, MediaBlob>;

/// One staged session: the `session` record plus ordered child records.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionFragment {
    pub session_id: String,
    /// `session` record first, then events/messages/parts in order.
    pub records: Vec<Record>,
}

impl SessionFragment {
    /// Uncompressed canonical bytes of this fragment.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>> {
        let mut out = String::new();
        for r in &self.records {
            out.push_str(&canonical_line(r)?);
            out.push('\n');
        }
        Ok(out.into_bytes())
    }

    /// blake3 over the fragment's canonical bytes.
    pub fn hash(&self) -> Result<String> {
        session_hash(&self.records)
    }

    pub fn record_count(&self) -> usize {
        self.records.len()
    }
}

/// Per-session staging store rooted at `<repo_root>/.atrain/staging`.
#[derive(Debug, Clone)]
pub struct StagingStore {
    sessions_dir: PathBuf,
}

impl StagingStore {
    pub fn new(repo: &Repo) -> Result<StagingStore> {
        let dir = repo.staging_dir().join("sessions");
        Ok(StagingStore { sessions_dir: dir })
    }

    fn fragment_path(&self, session_id: &str) -> Result<PathBuf> {
        // Session IDs are uuid strings; reject anything path-like.
        if session_id.is_empty()
            || session_id.contains('/')
            || session_id.contains('\\')
            || session_id.contains("..")
        {
            return Err(Error::Config(format!("invalid session id: {session_id}")));
        }
        Ok(self.sessions_dir.join(format!("{session_id}.jsonl")))
    }

    /// Atomically write (replace) a session fragment.
    pub fn write_fragment(&self, fragment: &SessionFragment) -> Result<()> {
        std::fs::create_dir_all(&self.sessions_dir)?;
        let final_path = self.fragment_path(&fragment.session_id)?;
        let tmp_path = final_path.with_extension("jsonl.tmp");
        let bytes = fragment.canonical_bytes()?;
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp_path)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp_path, &final_path)?;
        Ok(())
    }

    /// Read one staged fragment, or `None` when not staged.
    pub fn read_fragment(&self, session_id: &str) -> Result<Option<SessionFragment>> {
        let path = self.fragment_path(session_id)?;
        if !path.is_file() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&path)?;
        let mut records = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let record: Record = serde_json::from_str(line).map_err(|e| {
                Error::Integrity(format!(
                    "staged fragment {} line {}: {e}",
                    path.display(),
                    i + 1
                ))
            })?;
            records.push(record);
        }
        let Some(first) = records.first() else {
            return Err(Error::Integrity(format!(
                "staged fragment {} is empty",
                path.display()
            )));
        };
        match first {
            Record::Session(s) if s.id == session_id => {}
            Record::Session(_) => {
                return Err(Error::Integrity(format!(
                    "fragment {} starts with the wrong session record",
                    path.display()
                )));
            }
            _ => {
                return Err(Error::Integrity(format!(
                    "fragment {} does not start with a session record",
                    path.display()
                )));
            }
        }
        for r in &records[1..] {
            // media_ref records are content-addressed and carry no session
            // id; everything else must belong to this session.
            if r.session_id().is_some() && r.session_id() != Some(session_id) {
                return Err(Error::Integrity(format!(
                    "fragment {} contains a record from another session",
                    path.display()
                )));
            }
        }
        Ok(Some(SessionFragment {
            session_id: session_id.to_string(),
            records,
        }))
    }

    /// All staged fragments, ordered by `(started_at, session_id)`.
    pub fn list_fragments(&self) -> Result<Vec<SessionFragment>> {
        let mut out = Vec::new();
        if !self.sessions_dir.is_dir() {
            return Ok(out);
        }
        let mut names: Vec<String> = std::fs::read_dir(&self.sessions_dir)?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect();
        names.sort();
        for name in names {
            if let Some(frag) = self.read_fragment(&name)? {
                out.push(frag);
            }
        }
        // Deterministic order: session record started_at, then session ID.
        out.sort_by(|a, b| {
            let ka = a
                .records
                .first()
                .and_then(|r| match r {
                    Record::Session(s) => Some(s.started_at),
                    _ => None,
                })
                .unwrap_or(0);
            let kb = b
                .records
                .first()
                .and_then(|r| match r {
                    Record::Session(s) => Some(s.started_at),
                    _ => None,
                })
                .unwrap_or(0);
            ka.cmp(&kb).then_with(|| a.session_id.cmp(&b.session_id))
        });
        Ok(out)
    }

    /// Remove a fragment after a successful seal.
    pub fn remove_fragment(&self, session_id: &str) -> Result<()> {
        let path = self.fragment_path(session_id)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Error::Io(e)),
        }
    }

    /// Total staged uncompressed bytes and fragment count.
    pub fn stats(&self) -> Result<StagingStats> {
        let fragments = self.list_fragments()?;
        let mut bytes = 0u64;
        let mut records = 0u64;
        for f in &fragments {
            bytes += f.canonical_bytes()?.len() as u64;
            records += f.record_count() as u64;
        }
        Ok(StagingStats {
            sessions: fragments.len() as u64,
            bytes,
            records,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StagingStats {
    pub sessions: u64,
    pub bytes: u64,
    pub records: u64,
}

/// Source file cursor state (doc/plan.md section 6). The incremental scan
/// algorithm (P2) reads/writes this; P1 only defines the shape.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CursorState {
    /// path -> cursor
    pub files: BTreeMap<String, FileCursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileCursor {
    pub size: u64,
    pub mtime_ns: u128,
    pub inode: u64,
    /// blake3 of the first 4 KiB; detects rewrites/truncations.
    pub prefix_hash: String,
    /// Bytes fully parsed (never past the last complete newline).
    pub last_offset: u64,
    pub session_id: Option<String>,
    /// UTC epoch ms when this cursor was last touched.
    pub last_seen: i64,
    /// Records of this file's session (after the leading session record)
    /// that are already sealed into shards. A rescan of a grown file stages
    /// only the records past this point, so re-scanning a session that was
    /// sealed earlier stages the incremental records instead of the whole
    /// session again. Reset to 0 whenever the file is fully re-parsed: a
    /// rewrite invalidates the prefix mapping, and staging everything is
    /// always safe (it can duplicate, never drop).
    #[serde(default)]
    pub archived_records: u64,
}

impl CursorState {
    fn path(repo: &Repo) -> PathBuf {
        repo.staging_dir().join("cursors.json")
    }

    pub fn load(repo: &Repo) -> Result<CursorState> {
        let path = Self::path(repo);
        if !path.is_file() {
            return Ok(CursorState::default());
        }
        let text = std::fs::read_to_string(&path)?;
        serde_json::from_str(&text)
            .map_err(|e| Error::Integrity(format!("corrupt cursor state {}: {e}", path.display())))
    }

    pub fn save(&self, repo: &Repo) -> Result<()> {
        std::fs::create_dir_all(repo.staging_dir())?;
        let path = Self::path(repo);
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(self)?;
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Drop tracked cursors: all files when `path_filter` is `None`,
    /// otherwise only those whose source path contains the filter
    /// substring. Returns the number of cursors removed. The next scan
    /// fully re-parses (and re-stages) every dropped file; re-staging a
    /// sealed session duplicates its records in a new shard, which is
    /// safe — dropping records is not.
    pub fn reset(&mut self, path_filter: Option<&str>) -> usize {
        let before = self.files.len();
        match path_filter {
            None => self.files.clear(),
            Some(sub) => self.files.retain(|k, _| !k.contains(sub)),
        }
        before - self.files.len()
    }
}

/// Single-writer lock under `<repo_root>/.atrain/locks/<name>.lock`
/// (doc/plan.md section 8.11). Created with `create_new`; removed on drop.
/// A stale lock from a crashed process must be removed manually (`atrain
/// doctor` reports it).
#[derive(Debug)]
pub struct Lock {
    path: PathBuf,
}

impl Lock {
    pub fn acquire(repo: &Repo, name: &str) -> Result<Lock> {
        let dir = repo.atrain_dir().join("locks");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{name}.lock"));
        match std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                let _ = writeln!(f, "pid={}", std::process::id());
                Ok(Lock { path })
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(Error::Config(format!(
                "another atrain operation holds the {name} lock ({})",
                path.display()
            ))),
            Err(e) => Err(Error::Io(e)),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RECORD_VERSION, SessionRecord};
    use serde_json::Map;

    fn init_repo(dir: &std::path::Path) -> Repo {
        std::fs::create_dir_all(dir.join("atrain")).unwrap();
        std::fs::write(
            dir.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        Repo::open(dir).unwrap()
    }

    fn fragment(id: &str, started: i64) -> SessionFragment {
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
                title: None,
                cwd: None,
                agent: None,
                model_provider: None,
                model_id: None,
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

    #[test]
    fn write_read_roundtrip_and_atomic_replace() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let store = StagingStore::new(&repo).unwrap();

        let f1 = fragment("sess-a", 100);
        store.write_fragment(&f1).unwrap();
        assert_eq!(
            store
                .read_fragment("sess-a")
                .unwrap()
                .unwrap()
                .records
                .len(),
            1
        );

        // Replace with more records; old content must be gone.
        let mut f2 = fragment("sess-a", 100);
        f2.records
            .push(Record::MediaRef(crate::model::MediaRefRecord {
                v: RECORD_VERSION,
                id: "m".into(),
                media_type: "image/png".into(),
                raw_size: 1,
                metadata: Map::new(),
                extra: Map::new(),
            }));
        store.write_fragment(&f2).unwrap();
        let back = store.read_fragment("sess-a").unwrap().unwrap();
        assert_eq!(back.record_count(), 2);
        assert_eq!(back.hash().unwrap(), f2.hash().unwrap());
        // No .tmp files left behind.
        assert!(!store.sessions_dir.join("sess-a.jsonl.tmp").exists());
    }

    #[test]
    fn list_orders_by_started_at_then_id() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let store = StagingStore::new(&repo).unwrap();
        store.write_fragment(&fragment("b-later", 200)).unwrap();
        store.write_fragment(&fragment("a-early", 100)).unwrap();
        store.write_fragment(&fragment("c-early", 100)).unwrap();
        let ids: Vec<String> = store
            .list_fragments()
            .unwrap()
            .into_iter()
            .map(|f| f.session_id)
            .collect();
        assert_eq!(ids, vec!["a-early", "c-early", "b-later"]);
    }

    #[test]
    fn stats_and_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let store = StagingStore::new(&repo).unwrap();
        store.write_fragment(&fragment("s1", 1)).unwrap();
        let stats = store.stats().unwrap();
        assert_eq!(stats.sessions, 1);
        assert!(stats.bytes > 0);
        store.remove_fragment("s1").unwrap();
        assert_eq!(store.stats().unwrap().sessions, 0);
        // Removing twice is a no-op.
        store.remove_fragment("s1").unwrap();
    }

    #[test]
    fn corrupt_fragment_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let store = StagingStore::new(&repo).unwrap();
        std::fs::create_dir_all(&store.sessions_dir).unwrap();
        std::fs::write(store.sessions_dir.join("bad.jsonl"), "not json\n").unwrap();
        assert!(store.read_fragment("bad").is_err());
    }

    #[test]
    fn cursor_state_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let mut cursors = CursorState::load(&repo).unwrap();
        assert!(cursors.files.is_empty());
        cursors.files.insert(
            "/x/y.jsonl".into(),
            FileCursor {
                size: 10,
                mtime_ns: 20,
                inode: 1,
                prefix_hash: "ab".into(),
                last_offset: 10,
                session_id: Some("s".into()),
                last_seen: 100,
                archived_records: 7,
            },
        );
        cursors.save(&repo).unwrap();
        let loaded = CursorState::load(&repo).unwrap();
        assert_eq!(loaded.files["/x/y.jsonl"].last_offset, 10);
        assert_eq!(loaded.files["/x/y.jsonl"].archived_records, 7);

        // Cursors written before the field existed still load: nothing of
        // their session is considered archived, so the next scan stages the
        // whole session again (duplicating is safe, dropping is not).
        let legacy = r#"{"files":{"/x/y.jsonl":{"size":10,"mtime_ns":20,"inode":1,
            "prefix_hash":"ab","last_offset":10,"session_id":"s","last_seen":100}}}"#;
        let parsed: CursorState = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.files["/x/y.jsonl"].archived_records, 0);
    }

    #[test]
    fn cursor_reset_drops_all_or_only_matching_files() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let mut cursors = CursorState::load(&repo).unwrap();
        for path in ["/x/a.jsonl", "/x/img/b.jsonl", "/y/c.jsonl"] {
            cursors.files.insert(
                path.into(),
                FileCursor {
                    size: 1,
                    mtime_ns: 1,
                    inode: 1,
                    prefix_hash: "h".into(),
                    last_offset: 1,
                    session_id: None,
                    last_seen: 0,
                    archived_records: 0,
                },
            );
        }
        cursors.save(&repo).unwrap();

        // Substring filter: only the matching cursor goes.
        let mut cursors = CursorState::load(&repo).unwrap();
        assert_eq!(cursors.reset(Some("img")), 1);
        assert!(!cursors.files.contains_key("/x/img/b.jsonl"));
        assert_eq!(cursors.files.len(), 2);
        cursors.save(&repo).unwrap();

        // Full reset: everything goes, and it persists.
        let mut cursors = CursorState::load(&repo).unwrap();
        assert_eq!(cursors.reset(None), 2);
        cursors.save(&repo).unwrap();
        assert!(CursorState::load(&repo).unwrap().files.is_empty());
    }

    #[test]
    fn lock_is_exclusive_and_released() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let lock = Lock::acquire(&repo, "test").unwrap();
        assert!(Lock::acquire(&repo, "test").is_err());
        drop(lock);
        assert!(Lock::acquire(&repo, "test").is_ok());
    }

    #[test]
    fn all_state_stays_under_atrain() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo(tmp.path());
        let store = StagingStore::new(&repo).unwrap();
        store.write_fragment(&fragment("s", 1)).unwrap();
        CursorState::default().save(&repo).unwrap();
        assert!(store.sessions_dir.starts_with(repo.atrain_dir()));
        // The repo canonicalizes its root (macOS temp dirs are symlinks, so
        // /var/… becomes /private/var/…); compare against the real path.
        assert!(
            repo.atrain_dir()
                .starts_with(tmp.path().canonicalize().unwrap())
        );
        // Nothing outside .atrain except the manifest and the auto-managed
        // .gitignore (which keeps .atrain/ uncommitted).
        for entry in std::fs::read_dir(tmp.path()).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            assert!(
                name == "atrain" || name == ".atrain" || name == ".gitignore",
                "unexpected: {name}"
            );
        }
    }
}
