//! Source adapters (doc/plan.md section 7).
//!
//! Adapters are read-only and side-effect free: they enumerate sessions and
//! later parse them into canonical records. They never write shards, query
//! tables, or Git objects.
//!
//! P2-1 covers discovery only; `read_session` parsing lands with the pi/PiG
//! parser (P2-2).

use std::path::{Path, PathBuf};

use serde_json::Value;
use walkdir::WalkDir;

use crate::config::Repo;
use crate::error::{Error, Result};
use crate::ids;
use crate::model::Record;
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
    /// OpenAI Codex CLI: `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl`
    Codex,
    /// Google Antigravity CLI: `~/.gemini/antigravity-cli/brain/<conv>/...`
    Antigravity,
    /// Claude Code: `~/.claude/projects/<path-slug>/<session-uuid>.jsonl`
    Claude,
    /// DeepSeek Harness (dsh): `$DSH_HOME`/`~/.dsh` sessions under
    /// `<root>/sessions/<projectKey>/<encodedId>/session[.vN].jsonl[.zstd]`
    DeepSeek,
    /// Cursor (IDE + Grok Build): `~/.cursor/projects/<path-slug>/…/*.jsonl`.
    /// **Experimental**: format is from research, not observed; only read
    /// when the manifest sets `experimental = true` (doc/cursor-copilot-plan.md).
    Cursor,
    /// GitHub Copilot CLI: `~/.copilot` session JSONL. **Experimental**: same
    /// opt-in gate as Cursor.
    Copilot,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SourceKind::Pi => "pi",
            SourceKind::Pig => "pig",
            SourceKind::Opencode => "opencode",
            SourceKind::Codex => "codex",
            SourceKind::Antigravity => "antigravity",
            SourceKind::Claude => "claude-code",
            SourceKind::DeepSeek => "deepseek-harness",
            SourceKind::Cursor => "cursor",
            SourceKind::Copilot => "copilot",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pi" => Some(SourceKind::Pi),
            "pig" => Some(SourceKind::Pig),
            "opencode" => Some(SourceKind::Opencode),
            "codex" => Some(SourceKind::Codex),
            "antigravity" => Some(SourceKind::Antigravity),
            "claude-code" => Some(SourceKind::Claude),
            "deepseek-harness" => Some(SourceKind::DeepSeek),
            "cursor" => Some(SourceKind::Cursor),
            "copilot" => Some(SourceKind::Copilot),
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
    /// Found under a declared `[sources.<kind>].extra_roots` entry: adopted
    /// into this repo regardless of the session's cwd (legacy session
    /// stores, e.g. a project's pre-rename session directory).
    pub legacy: bool,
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
    extra_roots: Vec<PathBuf>,
}

impl PiAdapter {
    pub fn new(kind: SourceKind, root: PathBuf) -> Self {
        Self {
            kind,
            root,
            extra_roots: Vec::new(),
        }
    }

    /// Declare additional roots whose sessions are adopted into the repo
    /// regardless of cwd (legacy session stores).
    pub fn with_extra_roots(mut self, extra_roots: Vec<PathBuf>) -> Self {
        self.extra_roots = extra_roots;
        self
    }

    /// Default on-disk location for a kind, with `~` expanded.
    pub fn default_root(kind: SourceKind) -> PathBuf {
        let rel = match kind {
            SourceKind::Pi => ".pi/agent/sessions",
            SourceKind::Pig => ".pig/agent/sessions",
            SourceKind::Opencode => ".local/share/opencode",
            SourceKind::Codex => ".codex/sessions",
            SourceKind::Antigravity => ".gemini/antigravity-cli/brain",
            SourceKind::Claude => ".claude/projects",
            SourceKind::DeepSeek => ".dsh/sessions",
            SourceKind::Cursor => ".cursor/projects",
            SourceKind::Copilot => ".copilot",
        };
        if kind == SourceKind::DeepSeek {
            // dsh honours $DSH_HOME over ~/.dsh (packages/util/home-paths).
            let home = std::env::var_os("DSH_HOME")
                .filter(|v| !v.is_empty())
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| expand_tilde("~/.dsh"));
            return home.join("sessions");
        }
        expand_tilde(rel)
    }

    /// Build the enabled adapters in stable order (pi, pig) for the repo's
    /// registered committer (the current git user). Empty when no committer
    /// is registered or they have no sources; the CLI layer enforces
    /// registration with a helpful error before it gets here.
    pub fn from_manifest(repo: &Repo) -> Result<Vec<Box<dyn SourceAdapter>>> {
        let Some((_, _, hash)) = repo.registered_committer() else {
            return Ok(Vec::new());
        };
        Self::from_manifest_for_author(repo, &hash)
    }

    /// Build the adapters from one committer's `[sources.<hash>.*]` set (the
    /// CLI's `--author-hash`). An unregistered hash yields no adapters.
    pub fn from_manifest_for_author(
        repo: &Repo,
        author_hash: &str,
    ) -> Result<Vec<Box<dyn SourceAdapter>>> {
        let Some(set) = repo.source_set(author_hash) else {
            return Ok(Vec::new());
        };
        Self::from_sources(set)
    }

    fn from_sources(set: &crate::config::SourceSet) -> Result<Vec<Box<dyn SourceAdapter>>> {
        let mut out: Vec<Box<dyn SourceAdapter>> = Vec::new();
        for (kind, toggle) in [
            (SourceKind::Pi, set.pi.as_ref()),
            (SourceKind::Pig, set.pig.as_ref()),
        ] {
            let Some(toggle) = toggle else {
                continue;
            };
            if !toggle.enabled {
                continue;
            }
            let root = match &toggle.root {
                Some(r) => expand_tilde(r),
                None => Self::default_root(kind),
            };
            let extra_roots = toggle.extra_roots.iter().map(|r| expand_tilde(r)).collect();
            out.push(Box::new(
                PiAdapter::new(kind, root).with_extra_roots(extra_roots),
            ));
        }
        if let Some(toggle) = set.claude.as_ref().filter(|t| t.enabled) {
            let root = match &toggle.root {
                Some(r) => expand_tilde(r),
                None => Self::default_root(SourceKind::Claude),
            };
            let extra_roots = toggle.extra_roots.iter().map(|r| expand_tilde(r)).collect();
            out.push(Box::new(
                ClaudeAdapter::new(SourceKind::Claude, root).with_extra_roots(extra_roots),
            ));
        }
        // Cursor and Copilot are experimental (unobserved formats): the
        // manifest must explicitly set `experimental = true` before their
        // adapters are built (doc/cursor-copilot-plan.md).
        for (kind, toggle) in [
            (SourceKind::Cursor, set.cursor.as_ref()),
            (SourceKind::Copilot, set.copilot.as_ref()),
        ] {
            let Some(toggle) = toggle.filter(|t| t.enabled && t.experimental) else {
                continue;
            };
            let root = match &toggle.root {
                Some(r) => expand_tilde(r),
                None => Self::default_root(kind),
            };
            let extra_roots = toggle.extra_roots.iter().map(|r| expand_tilde(r)).collect();
            out.push(Box::new(
                ClaudeAdapter::new(kind, root).with_extra_roots(extra_roots),
            ));
        }
        if let Some(toggle) = set.antigravity.as_ref().filter(|t| t.enabled) {
            let root = match &toggle.root {
                Some(r) => expand_tilde(r),
                None => Self::default_root(SourceKind::Antigravity),
            };
            let extra_roots = toggle.extra_roots.iter().map(|r| expand_tilde(r)).collect();
            out.push(Box::new(
                AntigravityAdapter::new(root).with_extra_roots(extra_roots),
            ));
        }
        if let Some(toggle) = set.deepseek.as_ref().filter(|t| t.enabled) {
            let root = match &toggle.root {
                Some(r) => expand_tilde(r),
                None => Self::default_root(SourceKind::DeepSeek),
            };
            let extra_roots = toggle.extra_roots.iter().map(|r| expand_tilde(r)).collect();
            out.push(Box::new(
                DeepSeekAdapter::new(root).with_extra_roots(extra_roots),
            ));
        }
        if let Some(toggle) = set.codex.as_ref().filter(|t| t.enabled) {
            let root = match &toggle.root {
                Some(r) => expand_tilde(r),
                None => Self::default_root(SourceKind::Codex),
            };
            let extra_roots = toggle.extra_roots.iter().map(|r| expand_tilde(r)).collect();
            out.push(Box::new(
                CodexAdapter::new(root).with_extra_roots(extra_roots),
            ));
        }
        // opencode is not a file-based source: it is one SQLite database,
        // not per-session files, so it has no SourceAdapter here. The
        // pipeline maps it directly (see pipeline::run_opencode).
        Ok(out)
    }
}

/// Adapter for OpenAI Codex CLI rollout sessions (JSONL under the sessions
/// root). Same discovery shape as [`PiAdapter`], but only files named
/// `rollout-*.jsonl` are sessions.
#[derive(Debug, Clone)]
pub struct CodexAdapter {
    root: PathBuf,
    extra_roots: Vec<PathBuf>,
}

impl CodexAdapter {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            extra_roots: Vec::new(),
        }
    }

    pub fn with_extra_roots(mut self, extra_roots: Vec<PathBuf>) -> Self {
        self.extra_roots = extra_roots;
        self
    }

    /// Stable source identity for this adapter's root (doc/plan.md §6).
    pub fn source_id(&self) -> uuid::Uuid {
        let canonical = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone())
            .display()
            .to_string();
        ids::source_id(self.kind().as_str(), &canonical)
    }
}

/// Adapter for Google Antigravity CLI conversations: one transcript per
/// conversation directory under the brain root.
#[derive(Debug, Clone)]
pub struct AntigravityAdapter {
    root: PathBuf,
    extra_roots: Vec<PathBuf>,
}

impl AntigravityAdapter {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            extra_roots: Vec::new(),
        }
    }

    pub fn with_extra_roots(mut self, extra_roots: Vec<PathBuf>) -> Self {
        self.extra_roots = extra_roots;
        self
    }

    /// Stable source identity for this adapter's root (doc/plan.md §6).
    pub fn source_id(&self) -> uuid::Uuid {
        let canonical = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone())
            .display()
            .to_string();
        ids::source_id(self.kind().as_str(), &canonical)
    }

    /// `cache/conversation_metadata.json` next to the brain root, if present.
    fn conversation_metadata(&self) -> Option<serde_json::Value> {
        let path = self.root.parent()?.join("cache/conversation_metadata.json");
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }
}

impl SourceAdapter for AntigravityAdapter {
    fn kind(&self) -> SourceKind {
        SourceKind::Antigravity
    }

    fn root(&self) -> &std::path::Path {
        &self.root
    }

    fn discover(&self) -> Result<Vec<DiscoveredSession>> {
        let roots: Vec<(&PathBuf, bool)> = std::iter::once((&self.root, false))
            .chain(self.extra_roots.iter().map(|r| (r, true)))
            .collect();
        let mut by_path: std::collections::BTreeMap<PathBuf, DiscoveredSession> =
            std::collections::BTreeMap::new();
        for (root, legacy) in roots {
            if !root.is_dir() {
                continue;
            }
            for entry in WalkDir::new(root).follow_links(false) {
                let entry = entry.map_err(|e| Error::Io(std::io::Error::other(e)))?;
                if !entry.file_type().is_file() {
                    continue;
                }
                if entry.path().file_name().and_then(|n| n.to_str()) != Some("transcript.jsonl") {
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
                    use walkdir::os::unix::MetadataExt;
                    (
                        meta.len(),
                        meta.mtime() as u128 * 1_000_000_000 + meta.mtime_nsec() as u128,
                        meta.ino(),
                    )
                };
                #[cfg(not(unix))]
                let (size, mtime_ns, inode) = (meta.len(), 0u128, 0u64);
                match by_path.entry(entry.path().to_path_buf()) {
                    std::collections::btree_map::Entry::Occupied(mut e) => {
                        if legacy {
                            e.get_mut().legacy = true;
                        }
                    }
                    std::collections::btree_map::Entry::Vacant(e) => {
                        e.insert(DiscoveredSession {
                            path: entry.path().to_path_buf(),
                            source_kind: SourceKind::Antigravity,
                            size,
                            mtime_ns,
                            inode,
                            legacy,
                        });
                    }
                }
            }
        }
        Ok(by_path.into_values().collect())
    }

    fn read_session(&self, d: &DiscoveredSession) -> Result<(SessionFragment, MediaBlobs)> {
        let parser = crate::antigravity::AntigravityParser::new(self.source_id());
        let mut parsed = parser.parse_file(&d.path)?;
        // Join conversation metadata (title / workspace) when available.
        if let Some(meta) = self.conversation_metadata() {
            let conv = crate::antigravity::AntigravityParser::conversation_id(&d.path);
            let summary = meta
                .get("conversations")
                .and_then(|c| c.get(&conv))
                .and_then(|c| c.get("summary"));
            if let (Some(summary), Some(Record::Session(s))) =
                (summary, parsed.fragment.records.first_mut())
            {
                let title = summary
                    .get("Title")
                    .and_then(Value::as_str)
                    .filter(|t| !t.trim().is_empty())
                    .or_else(|| summary.get("Preview").and_then(Value::as_str));
                if let Some(t) = title {
                    s.title = Some(t.to_string());
                }
                if let Some(uri) = summary
                    .get("WorkspaceURIs")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                {
                    s.cwd = Some(uri.strip_prefix("file://").unwrap_or(uri).to_string());
                }
            }
        }
        Ok((parsed.fragment, parsed.media))
    }
}

/// Adapter for Claude Code sessions: one JSONL per session under the
/// projects root (`<path-slug>/<session-uuid>.jsonl`). Also reused for the
/// experimental Cursor and Copilot sources, whose transcripts use the same
/// Claude-compatible JSONL shape (`kind` selects the recorded source).
#[derive(Debug, Clone)]
pub struct ClaudeAdapter {
    kind: SourceKind,
    root: PathBuf,
    extra_roots: Vec<PathBuf>,
}

impl ClaudeAdapter {
    pub fn new(kind: SourceKind, root: PathBuf) -> Self {
        Self {
            kind,
            root,
            extra_roots: Vec::new(),
        }
    }

    pub fn with_extra_roots(mut self, extra_roots: Vec<PathBuf>) -> Self {
        self.extra_roots = extra_roots;
        self
    }

    /// Stable source identity for this adapter's root (doc/plan.md §6).
    pub fn source_id(&self) -> uuid::Uuid {
        let canonical = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone())
            .display()
            .to_string();
        ids::source_id(self.kind().as_str(), &canonical)
    }
}

impl SourceAdapter for ClaudeAdapter {
    fn kind(&self) -> SourceKind {
        self.kind
    }

    fn root(&self) -> &std::path::Path {
        &self.root
    }

    fn discover(&self) -> Result<Vec<DiscoveredSession>> {
        let roots: Vec<(&PathBuf, bool)> = std::iter::once((&self.root, false))
            .chain(self.extra_roots.iter().map(|r| (r, true)))
            .collect();
        let mut by_path: std::collections::BTreeMap<PathBuf, DiscoveredSession> =
            std::collections::BTreeMap::new();
        for (root, legacy) in roots {
            if !root.is_dir() {
                continue;
            }
            for entry in WalkDir::new(root).follow_links(false) {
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
                    use walkdir::os::unix::MetadataExt;
                    (
                        meta.len(),
                        meta.mtime() as u128 * 1_000_000_000 + meta.mtime_nsec() as u128,
                        meta.ino(),
                    )
                };
                #[cfg(not(unix))]
                let (size, mtime_ns, inode) = (meta.len(), 0u128, 0u64);
                match by_path.entry(entry.path().to_path_buf()) {
                    std::collections::btree_map::Entry::Occupied(mut e) => {
                        if legacy {
                            e.get_mut().legacy = true;
                        }
                    }
                    std::collections::btree_map::Entry::Vacant(e) => {
                        e.insert(DiscoveredSession {
                            path: entry.path().to_path_buf(),
                            source_kind: self.kind,
                            size,
                            mtime_ns,
                            inode,
                            legacy,
                        });
                    }
                }
            }
        }
        Ok(by_path.into_values().collect())
    }

    fn read_session(&self, d: &DiscoveredSession) -> Result<(SessionFragment, MediaBlobs)> {
        let parser = crate::claude::ClaudeParser::new(self.source_id()).with_kind(self.kind);
        let parsed = parser.parse_file(&d.path)?;
        Ok((parsed.fragment, parsed.media))
    }
}

/// Adapter for DeepSeek Harness (dsh) session logs: `<sessions>/<projectKey>/
/// <encodedSessionId>/session[.vN].jsonl[.zstd]`. One session per session
/// directory; the newest canonical generation wins (v0 keeps `session.jsonl`).
#[derive(Debug, Clone)]
pub struct DeepSeekAdapter {
    root: PathBuf,
    extra_roots: Vec<PathBuf>,
}

impl DeepSeekAdapter {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            extra_roots: Vec::new(),
        }
    }

    pub fn with_extra_roots(mut self, extra_roots: Vec<PathBuf>) -> Self {
        self.extra_roots = extra_roots;
        self
    }

    /// Stable source identity for this adapter's root (doc/plan.md §6).
    pub fn source_id(&self) -> uuid::Uuid {
        let canonical = self
            .root
            .canonicalize()
            .unwrap_or_else(|_| self.root.clone())
            .display()
            .to_string();
        ids::source_id(self.kind().as_str(), &canonical)
    }
}

/// Canonical log name -> (generation, zstd). v0 is `session.jsonl`, later
/// generations `session.vN.jsonl` (no leading zeros, no suffixes); anything
/// else (temp writes, uppercase variants) is not a session log.
fn parse_generation(name: &str) -> Option<(u64, bool)> {
    let (base, zstd) = name
        .strip_suffix(".jsonl.zstd")
        .map(|b| (b, true))
        .or_else(|| name.strip_suffix(".jsonl").map(|b| (b, false)))?;
    let rest = base.strip_prefix("session")?;
    let version = if rest.is_empty() {
        0
    } else {
        let v = rest.strip_prefix(".v")?;
        if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if v.len() > 1 && v.starts_with('0') {
            return None;
        }
        v.parse().ok()?
    };
    Some((version, zstd))
}

impl SourceAdapter for DeepSeekAdapter {
    fn kind(&self) -> SourceKind {
        SourceKind::DeepSeek
    }

    fn root(&self) -> &std::path::Path {
        &self.root
    }

    fn discover(&self) -> Result<Vec<DiscoveredSession>> {
        let roots: Vec<(&PathBuf, bool)> = std::iter::once((&self.root, false))
            .chain(self.extra_roots.iter().map(|r| (r, true)))
            .collect();
        // Session directory -> its canonical generations, newest wins.
        let mut by_dir: std::collections::BTreeMap<
            PathBuf,
            Vec<(u64, std::path::PathBuf, u64, bool)>,
        > = std::collections::BTreeMap::new();
        for (root, legacy) in roots {
            if !root.is_dir() {
                continue;
            }
            for entry in WalkDir::new(root).follow_links(false) {
                let entry = entry.map_err(|e| Error::Io(std::io::Error::other(e)))?;
                if !entry.file_type().is_file() {
                    continue;
                }
                let Some(name) = entry.file_name().to_str() else {
                    continue;
                };
                let Some((version, _zstd)) = parse_generation(name) else {
                    continue;
                };
                let meta = entry.metadata().map_err(|e| {
                    Error::Io(std::io::Error::other(format!(
                        "stat {}: {e}",
                        entry.path().display()
                    )))
                })?;
                let dir = entry
                    .path()
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| entry.path().to_path_buf());
                by_dir.entry(dir).or_default().push((
                    version,
                    entry.path().to_path_buf(),
                    meta.len(),
                    legacy,
                ));
            }
        }
        let mut out = Vec::new();
        for generations in by_dir.values() {
            let (_, path, _, legacy) = generations
                .iter()
                .max_by(|a, b| (a.0, a.2).cmp(&(b.0, b.2)))
                .cloned()
                .expect("non-empty generations");
            let meta = std::fs::metadata(&path).map_err(|e| {
                Error::Io(std::io::Error::other(format!(
                    "stat {}: {e}",
                    path.display()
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
                path,
                source_kind: SourceKind::DeepSeek,
                size,
                mtime_ns,
                inode,
                legacy,
            });
        }
        Ok(out)
    }

    fn read_session(&self, d: &DiscoveredSession) -> Result<(SessionFragment, MediaBlobs)> {
        let parser = crate::deepseek::DeepSeekParser::new(self.source_id());
        let parsed = parser.parse_file(&d.path)?;
        Ok((parsed.fragment, parsed.media))
    }
}

/// A rollout file name is `rollout-<ISO-ts>-<uuid>.jsonl`.
fn is_rollout_file(name: &str) -> bool {
    name.starts_with("rollout-") && name.ends_with(".jsonl")
}

impl SourceAdapter for CodexAdapter {
    fn kind(&self) -> SourceKind {
        SourceKind::Codex
    }

    fn root(&self) -> &std::path::Path {
        &self.root
    }

    fn discover(&self) -> Result<Vec<DiscoveredSession>> {
        let roots: Vec<(&PathBuf, bool)> = std::iter::once((&self.root, false))
            .chain(self.extra_roots.iter().map(|r| (r, true)))
            .collect();
        let mut by_path: std::collections::BTreeMap<PathBuf, DiscoveredSession> =
            std::collections::BTreeMap::new();
        for (root, legacy) in roots {
            if !root.is_dir() {
                continue;
            }
            for entry in WalkDir::new(root).follow_links(false) {
                let entry = entry.map_err(|e| Error::Io(std::io::Error::other(e)))?;
                if !entry.file_type().is_file() {
                    continue;
                }
                if !entry
                    .path()
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(is_rollout_file)
                {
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
                    use walkdir::os::unix::MetadataExt;
                    (
                        meta.len(),
                        meta.mtime() as u128 * 1_000_000_000 + meta.mtime_nsec() as u128,
                        meta.ino(),
                    )
                };
                #[cfg(not(unix))]
                let (size, mtime_ns, inode) = (meta.len(), 0u128, 0u64);
                match by_path.entry(entry.path().to_path_buf()) {
                    std::collections::btree_map::Entry::Occupied(mut e) => {
                        if legacy {
                            e.get_mut().legacy = true;
                        }
                    }
                    std::collections::btree_map::Entry::Vacant(e) => {
                        e.insert(DiscoveredSession {
                            path: entry.path().to_path_buf(),
                            source_kind: SourceKind::Codex,
                            size,
                            mtime_ns,
                            inode,
                            legacy,
                        });
                    }
                }
            }
        }
        Ok(by_path.into_values().collect())
    }

    fn read_session(&self, d: &DiscoveredSession) -> Result<(SessionFragment, MediaBlobs)> {
        let parser = crate::codex::CodexParser::new(self.source_id());
        let parsed = parser.parse_file(&d.path)?;
        Ok((parsed.fragment, parsed.media))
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
        // The main root plus every declared extra root; sessions found under
        // an extra root are marked `legacy` (adopted regardless of cwd).
        let roots: Vec<(&PathBuf, bool)> = std::iter::once((&self.root, false))
            .chain(self.extra_roots.iter().map(|r| (r, true)))
            .collect();
        let mut by_path: std::collections::BTreeMap<PathBuf, DiscoveredSession> =
            std::collections::BTreeMap::new();
        for (root, legacy) in roots {
            if !root.is_dir() {
                continue;
            }
            for entry in WalkDir::new(root).follow_links(false) {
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
                    use walkdir::os::unix::MetadataExt;
                    (
                        meta.len(),
                        meta.mtime() as u128 * 1_000_000_000 + meta.mtime_nsec() as u128,
                        meta.ino(),
                    )
                };
                #[cfg(not(unix))]
                let (size, mtime_ns, inode) = (meta.len(), 0u128, 0u64);
                // A file reachable through both the main root and an extra
                // root is discovered once, with the legacy tag winning.
                match by_path.entry(entry.path().to_path_buf()) {
                    std::collections::btree_map::Entry::Occupied(mut e) => {
                        if legacy {
                            e.get_mut().legacy = true;
                        }
                    }
                    std::collections::btree_map::Entry::Vacant(e) => {
                        e.insert(DiscoveredSession {
                            path: entry.path().to_path_buf(),
                            source_kind: self.kind,
                            size,
                            mtime_ns,
                            inode,
                            legacy,
                        });
                    }
                }
            }
        }
        // Deterministic order: by path (BTreeMap keys already sorted).
        Ok(by_path.into_values().collect())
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
    fn deepseek_discovery_picks_newest_generation() {
        let dir = tempfile::tempdir().unwrap();
        let sess = dir.path().join("proj").join("abc123");
        touch(&sess.join("session.jsonl"));
        touch(&sess.join("session.v4.jsonl"));
        std::fs::write(sess.join("session.v4.jsonl.tmp"), b"partial").unwrap();
        let adapter = DeepSeekAdapter::new(dir.path().to_path_buf());
        let found = adapter.discover().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].path.file_name().unwrap().to_str().unwrap(),
            "session.v4.jsonl"
        );
        assert_eq!(found[0].source_kind, SourceKind::DeepSeek);
    }

    #[test]
    fn kind_round_trip_and_detection() {
        for k in [
            SourceKind::Pi,
            SourceKind::Pig,
            SourceKind::Opencode,
            SourceKind::Codex,
            SourceKind::Antigravity,
            SourceKind::Claude,
            SourceKind::DeepSeek,
            SourceKind::Cursor,
            SourceKind::Copilot,
        ] {
            assert_eq!(SourceKind::parse(k.as_str()), Some(k));
        }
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
        // Windows reports inode 0 by design (see the adapter's cfg blocks).
        #[cfg(unix)]
        assert!(found.iter().all(|d| d.inode != 0));
    }

    #[test]
    fn antigravity_discovery_and_metadata_join() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("brain");
        let transcript = root.join("conv-1/.system_generated/logs/transcript.jsonl");
        std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        std::fs::write(
            &transcript,
            "{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"created_at\":\"2026-01-01T00:00:00Z\",\"content\":\"<USER_REQUEST>\\nhi\\n</USER_REQUEST>\"}\n",
        )
        .unwrap();
        std::fs::create_dir_all(tmp.path().join("cache")).unwrap();
        std::fs::write(
            tmp.path().join("cache/conversation_metadata.json"),
            r#"{"conversations":{"conv-1":{"summary":{"Title":"My title","Preview":"p","WorkspaceURIs":["file:///home/dev/proj"]}}}}"#,
        )
        .unwrap();
        let adapter = AntigravityAdapter::new(root);
        let found = adapter.discover().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].source_kind, SourceKind::Antigravity);
        let (frag, _) = adapter.read_session(&found[0]).unwrap();
        let Record::Session(s) = &frag.records[0] else {
            panic!("first record is the session");
        };
        assert_eq!(s.title.as_deref(), Some("My title"));
        assert_eq!(s.cwd.as_deref(), Some("/home/dev/proj"));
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
    fn extra_roots_mark_legacy_sessions_and_dedup() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("sessions");
        touch(&root.join("--proj--/a.jsonl"));

        // An extra root inside the main root: the file is discovered once
        // and carries the legacy tag; the main-root file does not.
        let legacy_dir = root.join("--old--");
        touch(&legacy_dir.join("b.jsonl"));
        let adapter =
            PiAdapter::new(SourceKind::Pi, root.clone()).with_extra_roots(vec![legacy_dir.clone()]);
        let found = adapter.discover().unwrap();
        assert_eq!(found.len(), 2);
        assert!(
            !found
                .iter()
                .find(|d| d.path.ends_with("a.jsonl"))
                .unwrap()
                .legacy
        );
        assert!(
            found
                .iter()
                .find(|d| d.path.ends_with("b.jsonl"))
                .unwrap()
                .legacy
        );

        // A legacy root outside the main root is scanned as well.
        let other = tmp.path().join("backup-sessions");
        touch(&other.join("c.jsonl"));
        let adapter =
            PiAdapter::new(SourceKind::Pi, root.clone()).with_extra_roots(vec![other.clone()]);
        let found = adapter.discover().unwrap();
        assert_eq!(found.len(), 3);
        assert!(
            found
                .iter()
                .find(|d| d.path.ends_with("c.jsonl"))
                .unwrap()
                .legacy
        );

        // The manifest's extra_roots reach the adapter too: sessions under
        // the declared root come back tagged legacy.
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            format!(
                "manifest_version = 1\n[sources.a1b2c3d4.pi]\nroot = {}\nextra_roots = [{}]\n[sources.a1b2c3d4.pig]\nenabled = false\n",
                serde_json::to_string(&root.display().to_string()).unwrap(),
                serde_json::to_string(&other.display().to_string()).unwrap()
            ),
        )
        .unwrap();
        let repo = crate::config::Repo::open(tmp.path()).unwrap();
        let found = PiAdapter::from_manifest_for_author(&repo, "a1b2c3d4").unwrap()[0]
            .discover()
            .unwrap();
        assert_eq!(found.len(), 3);
        assert!(found.iter().filter(|d| d.legacy).count() == 1);
    }

    #[test]
    fn from_manifest_for_author_selects_committer_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let one_root = tmp.path().join("one-pi");
        let two_root = tmp.path().join("two-pi");
        touch(&one_root.join("a.jsonl"));
        touch(&two_root.join("b.jsonl"));
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            format!(
                "manifest_version = 1\n\
                 [sources.a1b2c3d4.pi]\nenabled = true\nroot = {}\n\
                 [sources.bbbbbbbb.pi]\nenabled = true\nroot = {}\n",
                serde_json::to_string(&one_root.display().to_string()).unwrap(),
                serde_json::to_string(&two_root.display().to_string()).unwrap()
            ),
        )
        .unwrap();
        let repo = crate::config::Repo::open(tmp.path()).unwrap();
        // Each committer discovers only their own root.
        let found = PiAdapter::from_manifest_for_author(&repo, "a1b2c3d4").unwrap()[0]
            .discover()
            .unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("a.jsonl"));
        let found = PiAdapter::from_manifest_for_author(&repo, "bbbbbbbb").unwrap()[0]
            .discover()
            .unwrap();
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("b.jsonl"));
        // An unregistered committer gets no adapters at all.
        assert!(
            PiAdapter::from_manifest_for_author(&repo, "cccccccc")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn from_manifest_respects_enabled_and_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("atrain")).unwrap();
        std::fs::write(
            root.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n\
             [sources.a1b2c3d4.pi]\nenabled = true\nroot = \"/custom/pi\"\nextra_roots = [\"/legacy/pi\"]\n\
             [sources.a1b2c3d4.pig]\nenabled = false\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(root).unwrap();
        let adapters = PiAdapter::from_manifest_for_author(&repo, "a1b2c3d4").unwrap();
        assert_eq!(adapters.len(), 1);
        assert_eq!(adapters[0].kind(), SourceKind::Pi);
        // Discovery against the custom (nonexistent) root is empty, proving
        // the manifest root was used rather than the default.
        assert!(adapters[0].discover().unwrap().is_empty());
    }

    #[test]
    fn experimental_sources_require_the_explicit_flag() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("atrain")).unwrap();
        std::fs::write(
            root.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n\
             [sources.a1b2c3d4.cursor]\nenabled = true\nroot = \"/x/cursor\"\n\
             [sources.a1b2c3d4.copilot]\nenabled = true\nexperimental = true\nroot = \"/x/copilot\"\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(root).unwrap();
        let adapters = PiAdapter::from_manifest_for_author(&repo, "a1b2c3d4").unwrap();
        // cursor lacks `experimental = true`: skipped. copilot has it: built.
        assert_eq!(adapters.len(), 1);
        assert_eq!(adapters[0].kind(), SourceKind::Copilot);
        assert!(adapters[0].discover().unwrap().is_empty());
    }

    #[test]
    fn from_manifest_defaults_when_root_omitted() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n[sources.a1b2c3d4.pi]\nenabled = true\n[sources.a1b2c3d4.pig]\nenabled = true\n",
        )
        .unwrap();
        let repo = crate::config::Repo::open(tmp.path()).unwrap();
        let adapters = PiAdapter::from_manifest_for_author(&repo, "a1b2c3d4").unwrap();
        // Both pi and pig fall back to their default locations.
        assert_eq!(adapters.len(), 2);
        assert_eq!(adapters[0].kind(), SourceKind::Pi);
        assert_eq!(adapters[1].kind(), SourceKind::Pig);
    }
}
