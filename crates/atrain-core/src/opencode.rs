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
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| Error::Config(format!("open {}: {e}", db.display())))?;
    // Wait briefly instead of failing instantly if opencode holds a lock;
    // the full snapshot story lands with P3-2.
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|e| Error::Config(format!("busy_timeout: {e}")))?;

    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .map_err(|e| Error::Config(format!("read {}: {e}", db.display())))?;
    let names: HashSet<String> = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| Error::Config(format!("read {}: {e}", db.display())))?
        .collect::<std::result::Result<_, rusqlite::Error>>()
        .map_err(|e| Error::Config(format!("read {}: {e}", db.display())))?;

    let has_legacy = LEGACY_TABLES.iter().all(|t| names.contains(*t));
    let has_v2 = V2_TABLES.iter().all(|t| names.contains(*t));
    match (has_legacy, has_v2) {
        (true, true) => Ok(OpencodeSchema::Both),
        (true, false) => Ok(OpencodeSchema::Legacy),
        (false, true) => Ok(OpencodeSchema::V2),
        (false, false) => Err(Error::Config(format!(
            "{}: no recognized opencode tables (found neither {LEGACY_TABLES:?} nor {V2_TABLES:?})",
            db.display()
        ))),
    }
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
}
