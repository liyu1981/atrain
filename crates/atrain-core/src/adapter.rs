//! Source adapters (doc/plan.md section 7).
//!
//! Adapters are read-only and side-effect free: they enumerate sessions and
//! later parse them into canonical records. They never write shards, query
//! tables, or Git objects.
//!
//! P2-1 covers discovery only; `read_session` parsing lands with the pi/PiG
//! parser (P2-2).

use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::config::Repo;
use crate::error::{Error, Result};
use crate::ids;
use crate::staging::{MediaBlobs, SessionFragment};
use crate::util::expand_tilde;

/// Source families atrain knows how to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// pi (Node): `~/.pi/agent/sessions`
    Pi,
    /// pi-in-go / PiG: `~/.pig/agent/sessions` (same v3 JSONL format)
    Pig,
    /// opencode SQLite DB (Phase 3)
    Opencode,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Pi => "pi",
            SourceKind::Pig => "pig",
            SourceKind::Opencode => "opencode",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pi" => Some(SourceKind::Pi),
            "pig" => Some(SourceKind::Pig),
            "opencode" => Some(SourceKind::Opencode),
            _ => None,
        }
    }

    /// Best-effort detection from a sessions root path: the PiG root contains
    /// a `.pig` directory component, pi's contains `.pi`.
    pub fn detect_from_root(root: &Path) -> SourceKind {
        let is_pig = root.components().any(|c| c.as_os_str() == ".pig");
        if is_pig {
            SourceKind::Pig
        } else {
            SourceKind::Pi
        }
    }
}

/// One session file found on disk. Discovery never parses the body; the
/// metadata here is what the incremental cursor (P2-3) compares against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSession {
    pub path: PathBuf,
    pub source_kind: SourceKind,
    pub size: u64,
    pub mtime_ns: u128,
    pub inode: u64,
}

/// Read-only source adapter.
pub trait SourceAdapter {
    fn kind(&self) -> SourceKind;
    /// The source root this adapter discovers under.
    fn root(&self) -> &std::path::Path;
    /// Enumerate session files. A missing root yields an empty list, not an
    /// error (the source may simply not exist on this machine).
    fn discover(&self) -> Result<Vec<DiscoveredSession>>;
    /// Parse one discovered session into canonical records plus its decoded
    /// media blobs (media id -> bytes) for the media pack writer. Adapters
    /// never write shards, query tables, or Git objects.
    fn read_session(&self, d: &DiscoveredSession) -> Result<(SessionFragment, MediaBlobs)>;
}

/// Adapter for the pi/PiG v3 JSONL format. Both sources share one parser;
/// only the kind and default root differ.
#[derive(Debug, Clone)]
pub struct PiAdapter {
    kind: SourceKind,
    root: PathBuf,
}

impl PiAdapter {
    pub fn new(kind: SourceKind, root: PathBuf) -> Self {
        Self { kind, root }
    }

    /// Default on-disk location for a kind, with `~` expanded.
    pub fn default_root(kind: SourceKind) -> PathBuf {
        let rel = match kind {
            SourceKind::Pi => ".pi/agent/sessions",
            SourceKind::Pig => ".pig/agent/sessions",
            SourceKind::Opencode => ".local/share/opencode",
        };
        expand_tilde(rel)
    }

    /// Build the adapters enabled in `atrain/atrain.toml`, in stable order (pi,
    /// pig). Roots come from `[sources.<kind>].root` when set, otherwise the
    /// default location for the kind.
    pub fn from_manifest(repo: &Repo) -> Result<Vec<Box<dyn SourceAdapter>>> {
        let sources = &repo.manifest.sources;
        let mut out: Vec<Box<dyn SourceAdapter>> = Vec::new();
        for (kind, toggle) in [
            (SourceKind::Pi, &sources.pi),
            (SourceKind::Pig, &sources.pig),
        ] {
            if !toggle.enabled {
                continue;
            }
            let root = match &toggle.root {
                Some(r) => expand_tilde(r),
                None => Self::default_root(kind),
            };
            out.push(Box::new(PiAdapter::new(kind, root)));
        }
        // opencode is Phase 3; enabled flag is parsed but has no adapter yet.
        Ok(out)
    }
}

impl SourceAdapter for PiAdapter {
    fn kind(&self) -> SourceKind {
        self.kind
    }

    fn root(&self) -> &std::path::Path {
        &self.root
    }

    fn discover(&self) -> Result<Vec<DiscoveredSession>> {
        if !self.root.is_dir() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in WalkDir::new(&self.root).follow_links(false) {
            let entry = entry.map_err(|e| Error::Io(std::io::Error::other(e)))?;
            if !entry.file_type().is_file() {
                continue;
            }
            if entry.path().extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let meta = entry.metadata().map_err(|e| {
                Error::Io(std::io::Error::other(format!(
                    "stat {}: {e}",
                    entry.path().display()
                )))
            })?;
            #[cfg(unix)]
            let (size, mtime_ns, inode) = {
                use std::os::unix::fs::MetadataExt;
                (
                    meta.len(),
                    meta.mtime() as u128 * 1_000_000_000 + meta.mtime_nsec() as u128,
                    meta.ino(),
                )
            };
            #[cfg(not(unix))]
            let (size, mtime_ns, inode) = (meta.len(), 0u128, 0u64);
            out.push(DiscoveredSession {
                path: entry.path().to_path_buf(),
                source_kind: self.kind,
                size,
                mtime_ns,
                inode,
            });
        }
        // Deterministic order: by path.
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    fn read_session(&self, d: &DiscoveredSession) -> Result<(SessionFragment, MediaBlobs)> {
        let parser = crate::pi::PiParser::new(self.source_id(), self.kind);
        let parsed = parser.parse_file(&d.path)?;
        Ok((parsed.fragment, parsed.media))
    }
}

impl PiAdapter {
    /// Stable source identity for this adapter's root (doc/plan.md §6).
    pub fn source_id(&self) -> uuid::Uuid {
        let canonical = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone())
            .display()
            .to_string();
        ids::source_id(self.kind.as_str(), &canonical)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"{\"type\":\"session\"}\n").unwrap();
    }

    #[test]
    fn kind_round_trip_and_detection() {
        for k in [SourceKind::Pi, SourceKind::Pig, SourceKind::Opencode] {
            assert_eq!(SourceKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(SourceKind::parse("claude-code"), None);
        assert_eq!(
            SourceKind::detect_from_root(Path::new("/home/u/.pig/agent/sessions")),
            SourceKind::Pig
        );
        assert_eq!(
            SourceKind::detect_from_root(Path::new("/home/u/.pi/agent/sessions")),
            SourceKind::Pi
        );
    }

    #[test]
    fn discovery_enumerates_jsonl_without_parsing() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("sessions");
        touch(&root.join("--proj--/a.jsonl"));
        touch(&root.join("--proj--/b.jsonl"));
        touch(&root.join("--other--/c.jsonl"));
        // Non-jsonl files are ignored.
        std::fs::write(root.join("--proj--/notes.txt"), b"ignore me").unwrap();
        // A file with garbage content still enumerates fine.
        std::fs::write(root.join("--proj--/garbage.jsonl"), b"\xff\xfe not json").unwrap();

        let adapter = PiAdapter::new(SourceKind::Pi, root.clone());
        let found = adapter.discover().unwrap();
        assert_eq!(found.len(), 4);
        // Deterministic (sorted) order.
        let paths: Vec<String> = found
            .iter()
            .map(|d| d.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            paths,
            vec!["c.jsonl", "a.jsonl", "b.jsonl", "garbage.jsonl"]
        );
        assert!(found.iter().all(|d| d.source_kind == SourceKind::Pi));
        assert!(
            found
                .iter()
                .all(|d| d.size > 0 || d.path.ends_with("garbage.jsonl"))
        );
        assert!(found.iter().all(|d| d.inode != 0));
    }

    #[test]
    fn discovery_missing_root_is_empty_not_error() {
        let adapter = PiAdapter::new(
            SourceKind::Pig,
            Path::new("/nonexistent/root").to_path_buf(),
        );
        assert!(adapter.discover().unwrap().is_empty());
    }

    #[test]
    fn from_manifest_respects_enabled_and_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("atrain")).unwrap();
        std::fs::write(
            root.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n\
             [sources.pi]\nenabled = true\nroot = \"/custom/pi\"\n\
             [sources.pig]\nenabled = false\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(root).unwrap();
        let adapters = PiAdapter::from_manifest(&repo).unwrap();
        assert_eq!(adapters.len(), 1);
        assert_eq!(adapters[0].kind(), SourceKind::Pi);
        // Discovery against the custom (nonexistent) root is empty, proving
        // the manifest root was used rather than the default.
        assert!(adapters[0].discover().unwrap().is_empty());
    }

    #[test]
    fn from_manifest_defaults_when_root_omitted() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(tmp.path().join("atrain").join("atrain.toml"), "manifest_version = 1\n").unwrap();
        let repo = crate::config::Repo::open(tmp.path()).unwrap();
        let adapters = PiAdapter::from_manifest(&repo).unwrap();
        // Both pi and pig default to enabled.
        assert_eq!(adapters.len(), 2);
        assert_eq!(adapters[0].kind(), SourceKind::Pi);
        assert_eq!(adapters[1].kind(), SourceKind::Pig);
    }
}
