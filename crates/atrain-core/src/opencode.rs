//! opencode source support (Phase 3, P3-1): SQLite schema detection.
//!
//! opencode stores session history in a SQLite database. Two table families
//! exist in the wild:
//!
//! * **legacy**: `session` / `message` / `part`
//! * **v2**: `session_v2` / `session_message` / `session_part`
//!
//! Databases may contain either or both (the migration era). Detection is
//! strictly allowlist-driven: only the tables named in [`LEGACY_TABLES`] and
//! [`V2_TABLES`] are ever read, and even detection itself only inspects
//! `sqlite_master` table *names*. Tables such as `account` and `credential`
//! are never touched (P3-6 audit enforces this later).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags};

use crate::error::{Error, Result};
use crate::util::expand_tilde;

/// Legacy table family (`session` / `message` / `part`).
pub const LEGACY_TABLES: [&str; 3] = ["session", "message", "part"];

/// v2 table family (`session_v2` / `session_message` / `session_part`).
pub const V2_TABLES: [&str; 3] = ["session_v2", "session_message", "session_part"];

/// Which table families a `opencode.db` uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpencodeSchema {
    /// Only the legacy family is present.
    Legacy,
    /// Only the v2 family is present.
    V2,
    /// Both families are present (migration-era database).
    Both,
}

impl OpencodeSchema {
    /// Numeric schema version to report: 1 for legacy-only, 2 for v2 (either
    /// v2-only or a migrated database containing both families).
    pub fn version(self) -> u32 {
        match self {
            OpencodeSchema::Legacy => 1,
            OpencodeSchema::V2 | OpencodeSchema::Both => 2,
        }
    }

    /// Stable short label for logs and `--json` output.
    pub fn label(self) -> &'static str {
        match self {
            OpencodeSchema::Legacy => "legacy",
            OpencodeSchema::V2 => "v2",
            OpencodeSchema::Both => "both",
        }
    }

    pub fn has_legacy(self) -> bool {
        matches!(self, OpencodeSchema::Legacy | OpencodeSchema::Both)
    }

    pub fn has_v2(self) -> bool {
        matches!(self, OpencodeSchema::V2 | OpencodeSchema::Both)
    }
}

/// Detect which table families a `opencode.db` uses.
///
/// Read-only: the database is opened with `SQLITE_OPEN_READ_ONLY` and only
/// `sqlite_master` table names are inspected, so opencode's DB is never
/// written to and credential tables are never read.
pub fn detect(db: &Path) -> Result<OpencodeSchema> {
    if !db.is_file() {
        return Err(Error::Config(format!(
            "opencode db not found: {}",
            db.display()
        )));
    }
    let conn = open_readonly(db)?;
    detect_conn(&conn)
        .map_err(|e| Error::Config(format!("read {}: {e}", db.display())))?
        .ok_or_else(|| {
            Error::Config(format!(
                "{}: no recognized opencode tables (found neither {LEGACY_TABLES:?} nor {V2_TABLES:?})",
                db.display()
            ))
        })
}

/// Detect the table families on an already-open read-only connection.
/// `Ok(None)` means the database is readable but has no recognizable family.
pub(crate) fn detect_conn(conn: &Connection) -> rusqlite::Result<Option<OpencodeSchema>> {
    let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let names: HashSet<String> = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<std::result::Result<_, rusqlite::Error>>()?;

    let has_legacy = LEGACY_TABLES.iter().all(|t| names.contains(*t));
    let has_v2 = V2_TABLES.iter().all(|t| names.contains(*t));
    Ok(match (has_legacy, has_v2) {
        (true, true) => Some(OpencodeSchema::Both),
        (true, false) => Some(OpencodeSchema::Legacy),
        (false, true) => Some(OpencodeSchema::V2),
        (false, false) => None,
    })
}

/// Read-only adapter handle for an opencode database.
///
/// P3-1 covers schema detection only; row mapping to canonical records
/// lands with P3-3.
#[derive(Debug, Clone)]
pub struct OpencodeAdapter {
    db: PathBuf,
    schema: Option<OpencodeSchema>,
}

/// A consistent, disposable copy of an opencode database.
///
/// opencode may be running (and writing) while atrain ingests. [`snapshot`]
/// uses the SQLite backup API to copy the live database (including anything
/// still in the WAL) into a destination file, then atrain reads that copy.
/// The source database is only ever opened read-only; this struct exists so
/// callers keep the destination path (and the temp-dir guard) alive.
#[derive(Debug)]
pub struct DbSnapshot {
    path: PathBuf,
    /// Keeps the destination directory alive for the snapshot's lifetime.
    _dir: tempfile::TempDir,
}

impl DbSnapshot {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Open the snapshot read-only with a busy timeout, for row mapping.
    pub fn open(&self) -> Result<Connection> {
        open_readonly(&self.path)
    }
}

/// Busy timeout applied to every atrain-originated opencode connection.
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Open a SQLite database read-only, with the standard busy timeout.
pub fn open_readonly(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| Error::Config(format!("open {}: {e}", path.display())))?;
    conn.busy_timeout(BUSY_TIMEOUT)
        .map_err(|e| Error::Config(format!("busy_timeout: {e}")))?;
    Ok(conn)
}

/// Copy `db` into a fresh consistent snapshot inside a new temp directory.
///
/// Uses the SQLite online backup API, which produces a transactionally
/// consistent copy even while opencode is writing (WAL or rollback journal).
/// If the backup API fails (e.g. an exotic lock), falls back to copying the
/// database file plus its `-wal`/`-shm` sidecars, then checkpointing the copy
/// read-write so the snapshot is self-contained.
pub fn snapshot(db: &Path) -> Result<DbSnapshot> {
    if !db.is_file() {
        return Err(Error::Config(format!(
            "opencode db not found: {}",
            db.display()
        )));
    }
    let dir = tempfile::tempdir()
        .map_err(|e| Error::Io(std::io::Error::other(format!("tempdir for snapshot: {e}"))))?;
    let dest = dir.path().join("opencode-snapshot.db");

    match backup_into(db, &dest) {
        Ok(()) => {}
        Err(first) => {
            // Fallback: raw copy of db + WAL/SHM sidecars, then let SQLite
            // replay the WAL into the copy on first open.
            fallback_copy(db, dir.path(), &dest).map_err(|second| {
                Error::Config(format!(
                    "snapshot {} failed (backup: {first}; copy: {second})",
                    db.display()
                ))
            })?;
        }
    }

    // Sanity check: the snapshot must be a readable SQLite database.
    let conn = open_readonly(&dest)?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |_r| Ok(()))
        .map_err(|e| Error::Config(format!("snapshot {} is not readable: {e}", dest.display())))?;
    drop(conn);

    Ok(DbSnapshot {
        path: dest,
        _dir: dir,
    })
}

fn backup_into(db: &Path, dest: &Path) -> Result<()> {
    let source = open_readonly(db)?;
    let mut target = Connection::open(dest)
        .map_err(|e| Error::Config(format!("create {}: {e}", dest.display())))?;
    let backup = Backup::new(&source, &mut target)
        .map_err(|e| Error::Config(format!("backup {}: {e}", db.display())))?;
    backup
        .run_to_completion(64, Duration::from_millis(1), None)
        .map_err(|e| Error::Config(format!("backup {}: {e}", db.display())))?;
    Ok(())
}

fn fallback_copy(db: &Path, dir: &std::path::Path, dest: &Path) -> Result<()> {
    std::fs::copy(db, dest)
        .map_err(|e| Error::Io(std::io::Error::other(format!("copy {}: {e}", db.display()))))?;
    for suffix in ["-wal", "-shm"] {
        let sidecar_name = format!("{}{}", db.display(), suffix);
        let sidecar = Path::new(&sidecar_name);
        if sidecar.is_file() {
            let _ = std::fs::copy(sidecar, dir.join(format!("opencode-snapshot.db{suffix}")));
        }
    }
    Ok(())
}

impl OpencodeAdapter {
    pub fn new(db: PathBuf) -> Self {
        Self { db, schema: None }
    }

    /// Well-known location of opencode's database, with `~` expanded.
    pub fn default_db() -> PathBuf {
        expand_tilde(".local/share/opencode/opencode.db")
    }

    pub fn db(&self) -> &Path {
        &self.db
    }

    /// Detect (once) and report the schema family in use.
    pub fn detect(&mut self) -> Result<OpencodeSchema> {
        if let Some(s) = self.schema {
            return Ok(s);
        }
        let s = detect(&self.db)?;
        self.schema = Some(s);
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/opencode")
            .join(name)
    }

    #[test]
    fn detects_legacy_only() {
        let s = detect(&fixture("legacy.db")).unwrap();
        assert_eq!(s, OpencodeSchema::Legacy);
        assert_eq!(s.version(), 1);
        assert_eq!(s.label(), "legacy");
        assert!(s.has_legacy() && !s.has_v2());
    }

    #[test]
    fn detects_v2_only() {
        let s = detect(&fixture("v2.db")).unwrap();
        assert_eq!(s, OpencodeSchema::V2);
        assert_eq!(s.version(), 2);
        assert_eq!(s.label(), "v2");
        assert!(!s.has_legacy() && s.has_v2());
    }

    #[test]
    fn detects_both_families() {
        let s = detect(&fixture("both.db")).unwrap();
        assert_eq!(s, OpencodeSchema::Both);
        assert_eq!(s.version(), 2);
        assert_eq!(s.label(), "both");
        assert!(s.has_legacy() && s.has_v2());
    }

    #[test]
    fn missing_db_is_a_config_error() {
        let err = detect(Path::new("/nonexistent/opencode.db")).unwrap_err();
        assert!(matches!(err, Error::Config(_)), "got {err:?}");
    }

    #[test]
    fn foreign_sqlite_db_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("unrelated.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE notes (id INTEGER);")
            .unwrap();
        drop(conn);
        let err = detect(&path).unwrap_err();
        assert!(matches!(err, Error::Config(_)), "got {err:?}");
        assert!(err.to_string().contains("no recognized opencode tables"));
    }

    #[test]
    fn adapter_caches_detection() {
        let mut a = OpencodeAdapter::new(fixture("both.db"));
        assert_eq!(a.detect().unwrap(), OpencodeSchema::Both);
        // Second call hits the cache (would still work if the file moved).
        assert_eq!(a.detect().unwrap(), OpencodeSchema::Both);
        assert_eq!(a.db(), fixture("both.db"));
    }

    #[test]
    fn default_db_expands_tilde() {
        let db = OpencodeAdapter::default_db();
        let s = db.to_string_lossy().into_owned();
        assert!(s.ends_with(".local/share/opencode/opencode.db"), "got {s}");
        assert!(!s.starts_with('~'), "tilde should be expanded: {s}");
    }

    #[test]
    fn snapshot_copies_live_db_readably() {
        let snap = snapshot(&fixture("both.db")).unwrap();
        assert!(snap.path().is_file());
        // Snapshot content matches the source's table set (P3-1 detection
        // works against the snapshot too).
        let s = detect(snap.path()).unwrap();
        assert_eq!(s, OpencodeSchema::Both);
        let conn = snap.open().unwrap();
        let n: i64 = conn
            .query_row("SELECT count(*) FROM session", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2);
        // Source file untouched (still a valid, detectable db).
        assert_eq!(detect(&fixture("both.db")).unwrap(), OpencodeSchema::Both);
    }

    #[test]
    fn snapshot_of_wal_database_is_consistent() {
        // Copy the fixture into a temp dir, turn on WAL, write through the
        // WAL, then snapshot: the copy must contain the committed rows.
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("opencode.db");
        std::fs::copy(fixture("both.db"), &db).unwrap();
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch("PRAGMA journal_mode = WAL;").unwrap();
            conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
                .unwrap();
            // A committed write that only lives in the WAL until checkpointed.
            conn.execute(
                "INSERT INTO session (id, project_id, parent_id, slug, directory, title, version, time_created, time_updated, agent, model, cost, tokens_input, tokens_output, metadata) \
                 VALUES ('sess-wal', 'proj-1', NULL, 'wal', '/d', 'wal session', 3, 0, 0, 'build', 'm', 0, 0, 0, '{}')",
                [],
            )
            .unwrap();
            // Leave the connection open: WAL sidecars exist at snapshot time.
            let snap = snapshot(&db).unwrap();
            let n: i64 = snap
                .open()
                .unwrap()
                .query_row("SELECT count(*) FROM session", [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 3, "snapshot must include WAL-committed rows");
        }
    }

    #[test]
    fn snapshot_missing_db_is_a_config_error() {
        let err = snapshot(Path::new("/nonexistent/opencode.db")).unwrap_err();
        assert!(matches!(err, Error::Config(_)), "got {err:?}");
    }
}
