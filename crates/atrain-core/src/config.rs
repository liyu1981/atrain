//! Manifest (`atrain/atrain.toml`) and repository layout (doc/plan.md sections 2, 9).
//!
//! All local state lives under `<repo_root>/.atrain/` and is never committed.
//! Repository root resolution: `--repo <path>` when given, otherwise the
//! current Git worktree root. Commands that need local state fail with a
//! clear error rather than falling back to `$HOME`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::{Error, Result};

/// Committed archive manifest.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub manifest_version: u32,
    #[serde(default)]
    pub project: ProjectSection,
    #[serde(default)]
    pub authors: Vec<AuthorEntry>,
    #[serde(default)]
    pub tool: ToolSection,
    #[serde(default)]
    pub archive: ArchiveSection,
    #[serde(default)]
    pub seal: SealSection,
    #[serde(default)]
    pub media: MediaSection,
    #[serde(default)]
    pub query: QuerySection,
    /// Per-committer source sets keyed by committer hash
    /// (`blake3(name|email)[:8]`): `[sources.<hash>.pi]` etc. There are no
    /// shared defaults — every source belongs to a registered committer.
    /// Keys are validated at load time to be 8-char lowercase hex.
    #[serde(default)]
    pub sources: BTreeMap<String, SourceSet>,
    #[serde(default)]
    pub privacy: PrivacySection,
    #[serde(default)]
    pub git: GitSection,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSection {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorEntry {
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub hash: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolSection {
    #[serde(default = "default_one")]
    pub schema_version: u32,
    #[serde(default)]
    pub min_version: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
}

impl Default for ToolSection {
    fn default() -> Self {
        Self {
            schema_version: default_one(),
            min_version: None,
            created_at: None,
        }
    }
}

fn default_one() -> u32 {
    1
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveSection {
    #[serde(default = "default_shard_dir")]
    pub shard_dir: String,
    #[serde(default = "default_media_dir")]
    pub media_dir: String,
    #[serde(default = "default_index_file")]
    pub index_file: String,
    #[serde(default = "default_sessions_file")]
    pub sessions_file: String,
    #[serde(default = "default_annotations_file")]
    pub annotations_file: String,
    #[serde(default = "default_record_codec")]
    pub record_codec: String,
    #[serde(default = "default_compression")]
    pub compression: String,
    #[serde(default = "default_zstd_level")]
    pub zstd_level: u32,
    #[serde(default = "default_zstd_long")]
    pub zstd_long: u32,
    #[serde(default)]
    pub dictionary: Option<String>,
}

impl Default for ArchiveSection {
    fn default() -> Self {
        Self {
            shard_dir: default_shard_dir(),
            media_dir: default_media_dir(),
            index_file: default_index_file(),
            sessions_file: default_sessions_file(),
            annotations_file: default_annotations_file(),
            record_codec: default_record_codec(),
            compression: default_compression(),
            zstd_level: default_zstd_level(),
            zstd_long: default_zstd_long(),
            dictionary: None,
        }
    }
}

fn default_shard_dir() -> String {
    "atrain/shards".into()
}
fn default_media_dir() -> String {
    "atrain/media".into()
}
fn default_index_file() -> String {
    "atrain/atrain.index.jsonl".into()
}
fn default_sessions_file() -> String {
    "atrain/atrain.sessions.jsonl".into()
}
fn default_annotations_file() -> String {
    "atrain/annotations.jsonl".into()
}
fn default_record_codec() -> String {
    "jsonl".into()
}
fn default_compression() -> String {
    "zstd".into()
}
fn default_zstd_level() -> u32 {
    9
}
fn default_zstd_long() -> u32 {
    27
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SealSection {
    #[serde(default = "default_trigger")]
    pub shard_target_uncompressed_bytes: u64,
    #[serde(default = "default_soft_target")]
    pub shard_target_compressed_bytes: u64,
    #[serde(default = "default_hard_max")]
    pub shard_hard_max_bytes: u64,
    #[serde(default = "default_absolute_max")]
    pub commit_absolute_max_bytes: u64,
    #[serde(default = "default_seal_policy")]
    pub seal_policy: String,
    #[serde(default = "default_max_record")]
    pub max_record_bytes: u64,
    #[serde(default = "default_chunk_bytes")]
    pub payload_chunk_bytes: u64,
}

impl Default for SealSection {
    fn default() -> Self {
        Self {
            shard_target_uncompressed_bytes: default_trigger(),
            shard_target_compressed_bytes: default_soft_target(),
            shard_hard_max_bytes: default_hard_max(),
            commit_absolute_max_bytes: default_absolute_max(),
            seal_policy: default_seal_policy(),
            max_record_bytes: default_max_record(),
            payload_chunk_bytes: default_chunk_bytes(),
        }
    }
}

fn default_trigger() -> u64 {
    256 * 1024 * 1024
}
fn default_soft_target() -> u64 {
    64 * 1024 * 1024
}
fn default_hard_max() -> u64 {
    256 * 1024 * 1024
}
fn default_absolute_max() -> u64 {
    512 * 1024 * 1024
}
fn default_seal_policy() -> String {
    "size".into()
}
fn default_max_record() -> u64 {
    8 * 1024 * 1024
}
fn default_chunk_bytes() -> u64 {
    4 * 1024 * 1024
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaSection {
    #[serde(default = "default_store_images")]
    pub store_images: String,
    #[serde(default = "default_soft_target")]
    pub pack_target_bytes: u64,
    #[serde(default = "default_hard_max")]
    pub pack_hard_max_bytes: u64,
}

impl Default for MediaSection {
    fn default() -> Self {
        Self {
            store_images: default_store_images(),
            pack_target_bytes: default_soft_target(),
            pack_hard_max_bytes: default_hard_max(),
        }
    }
}

fn default_store_images() -> String {
    "separate".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuerySection {
    #[serde(default = "default_query_db")]
    pub query_db: String,
    #[serde(default = "default_staging_dir")]
    pub staging_dir: String,
    #[serde(default = "default_cache_dir")]
    pub cache_dir: String,
    #[serde(default = "default_fts")]
    pub fts: String,
}

impl Default for QuerySection {
    fn default() -> Self {
        Self {
            query_db: default_query_db(),
            staging_dir: default_staging_dir(),
            cache_dir: default_cache_dir(),
            fts: default_fts(),
        }
    }
}

fn default_query_db() -> String {
    ".atrain/query.db".into()
}
fn default_staging_dir() -> String {
    ".atrain/staging".into()
}
fn default_cache_dir() -> String {
    ".atrain/cache".into()
}
fn default_fts() -> String {
    "local".into()
}

/// One committer's source configuration (`[sources.<hash>.*]`). Each kind
/// is optional: an absent kind simply has no source for this committer.
/// Add committers (and their sources) with `atrain register`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSet {
    #[serde(default)]
    pub pi: Option<SourceToggle>,
    #[serde(default)]
    pub pig: Option<SourceToggle>,
    #[serde(default)]
    pub opencode: Option<OpencodeSource>,
    #[serde(default)]
    pub codex: Option<SourceToggle>,
    #[serde(default)]
    pub antigravity: Option<SourceToggle>,
    #[serde(default)]
    pub claude: Option<SourceToggle>,
    #[serde(default)]
    pub deepseek: Option<SourceToggle>,
    /// Experimental: Cursor IDE / Grok Build transcripts. Opt-in via
    /// `experimental = true` (doc/cursor-copilot-plan.md).
    #[serde(default)]
    pub cursor: Option<ExperimentalSourceToggle>,
    /// Experimental: GitHub Copilot CLI sessions. Same opt-in gate.
    #[serde(default)]
    pub copilot: Option<ExperimentalSourceToggle>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceToggle {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub root: Option<String>,
    /// Additional session-store roots (or subdirectories of `root`) whose
    /// sessions are adopted into this repo regardless of their cwd: legacy
    /// stores such as a project's pre-rename session directory. Point them
    /// at the specific legacy directory, not a whole shared store.
    #[serde(default)]
    pub extra_roots: Vec<String>,
}

// A missing `[sources.<kind>]` section means "use the well-known default
// location, enabled" (doc/plan.md section 7), not "disabled".
impl Default for SourceToggle {
    fn default() -> Self {
        Self {
            enabled: true,
            root: None,
            extra_roots: Vec::new(),
        }
    }
}

fn default_true() -> bool {
    true
}

/// Toggle for experimental sources whose on-disk format atrain has not
/// observed on a real install. Unlike [`SourceToggle`], these adapters stay
/// disabled until `experimental = true` is set explicitly in the manifest.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExperimentalSourceToggle {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Required opt-in: without this the adapter is never built.
    #[serde(default)]
    pub experimental: bool,
    #[serde(default)]
    pub root: Option<String>,
    /// Additional session-store roots adopted regardless of cwd (legacy
    /// stores), same semantics as [`SourceToggle::extra_roots`].
    #[serde(default)]
    pub extra_roots: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpencodeSource {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub db: Option<String>,
    /// Session cwd roots adopted into this repo regardless of their cwd.
    /// The database holds sessions from every project, so this is how a
    /// legacy project directory (for example a pre-rename checkout) keeps
    /// its histories when it no longer matches the repo root.
    #[serde(default)]
    pub extra_roots: Vec<String>,
    #[serde(default = "default_snapshot")]
    pub snapshot: String,
}

impl Default for OpencodeSource {
    fn default() -> Self {
        Self {
            enabled: true,
            db: None,
            extra_roots: Vec::new(),
            snapshot: default_snapshot(),
        }
    }
}

fn default_snapshot() -> String {
    "auto".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacySection {
    #[serde(default = "default_true")]
    pub redact: bool,
    #[serde(default)]
    pub extra_patterns: Vec<String>,
    #[serde(default = "default_true")]
    pub store_home_paths: bool,
}

impl Default for PrivacySection {
    fn default() -> Self {
        Self {
            redact: true,
            extra_patterns: Vec::new(),
            store_home_paths: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitSection {
    #[serde(default = "default_true")]
    pub lfs: bool,
    #[serde(default)]
    pub auto_push: bool,
    #[serde(default = "default_commit_prefix")]
    pub commit_prefix: String,
}

impl Default for GitSection {
    fn default() -> Self {
        Self {
            lfs: true,
            auto_push: false,
            commit_prefix: default_commit_prefix(),
        }
    }
}

fn default_commit_prefix() -> String {
    "atrain: ".into()
}

/// A resolved atrain repository: manifest plus repo-root-relative paths.
#[derive(Debug, Clone)]
pub struct Repo {
    /// Absolute repository root.
    pub root: PathBuf,
    pub manifest: Manifest,
}

impl Repo {
    /// Resolve the repository root: use `explicit` when given, otherwise the
    /// current Git worktree root. The root must contain `atrain/atrain.toml`.
    pub fn resolve(explicit: Option<&Path>) -> Result<Repo> {
        let root = match explicit {
            Some(p) => {
                let p = canonicalize_or_abs(p)?;
                if !p.is_dir() {
                    return Err(Error::Config(format!(
                        "--repo path is not a directory: {}",
                        p.display()
                    )));
                }
                p
            }
            None => {
                let out = std::process::Command::new("git")
                    .args(["rev-parse", "--show-toplevel"])
                    .output()
                    .map_err(|e| {
                        Error::Config(format!("cannot run git to resolve repo root: {e}"))
                    })?;
                if !out.status.success() {
                    return Err(Error::Config(
                        "not inside a git worktree; pass --repo <path>".into(),
                    ));
                }
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                PathBuf::from(s)
            }
        };
        let manifest_path = root.join("atrain").join("atrain.toml");
        if !manifest_path.is_file() {
            return Err(Error::NotInitialized(format!(
                "no atrain/atrain.toml at {} (run `atrain init`)",
                root.display()
            )));
        }
        let manifest = load_manifest(&manifest_path)?;
        // Local state is never committed: keep `.atrain/` in .gitignore so
        // every command, not just `atrain init`, maintains the rule.
        ensure_gitignore_rule(&root)?;
        Ok(Repo { root, manifest })
    }

    /// Open a repo at a known root (manifest must exist).
    pub fn open(root: &Path) -> Result<Repo> {
        Repo::resolve(Some(root))
    }

    /// `<repo_root>/.atrain` — all local state lives here, never in `$HOME`.
    pub fn atrain_dir(&self) -> PathBuf {
        self.root.join(".atrain")
    }

    /// Create `<repo_root>/.atrain/{staging,locks,logs,cache}` if missing.
    pub fn ensure_local_dirs(&self) -> Result<()> {
        for sub in ["staging", "locks", "logs", "cache"] {
            std::fs::create_dir_all(self.atrain_dir().join(sub))?;
        }
        // staging/sessions is created by the staging store on demand.
        Ok(())
    }

    pub fn media_dir(&self) -> PathBuf {
        self.root.join(&self.manifest.archive.media_dir)
    }

    pub fn media_index_path(&self) -> PathBuf {
        self.media_dir().join("media.index.jsonl")
    }

    pub fn staging_dir(&self) -> PathBuf {
        self.root.join(&self.manifest.query.staging_dir)
    }

    pub fn query_db_path(&self) -> PathBuf {
        self.root.join(&self.manifest.query.query_db)
    }

    pub fn shard_dir(&self) -> PathBuf {
        self.root.join(&self.manifest.archive.shard_dir)
    }

    /// `<root>/atrain/atrain.toml` — the manifest itself.
    pub fn manifest_path(&self) -> PathBuf {
        self.root.join("atrain").join("atrain.toml")
    }

    pub fn index_path(&self) -> PathBuf {
        self.root.join(&self.manifest.archive.index_file)
    }

    pub fn sessions_path(&self) -> PathBuf {
        self.root.join(&self.manifest.archive.sessions_file)
    }

    pub fn annotations_path(&self) -> Result<PathBuf> {
        Ok(self.root.join(&self.manifest.archive.annotations_file))
    }

    /// Compute the 8-char committer hash `blake3(name|email)[:8]` (hex,
    /// lowercase) used as the shard directory prefix.
    pub fn author_hash(name: &str, email: &str) -> String {
        crate::util::blake3_hex(format!("{name}|{email}").as_bytes())
            .get(..8)
            .unwrap_or("00000000")
            .to_string()
    }

    /// The current git identity: `GIT_AUTHOR_NAME`/`GIT_COMMITTER_NAME` (and
    /// the matching email env vars) first, then this repo's
    /// `git config user.name`/`user.email`. `None` when nothing is set.
    pub fn git_identity(&self) -> Option<(String, String)> {
        let name = std::env::var("GIT_AUTHOR_NAME")
            .or_else(|_| std::env::var("GIT_COMMITTER_NAME"))
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| self.git_config("user.name"))?;
        let email = std::env::var("GIT_AUTHOR_EMAIL")
            .or_else(|_| std::env::var("GIT_COMMITTER_EMAIL"))
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| self.git_config("user.email"))?;
        Some((name, email))
    }

    /// The `[[authors]]` entry matching the current git identity, as
    /// `(name, email, hash)`. `None` when no git identity exists or it is not
    /// registered — the caller should tell the user to run `atrain register`.
    pub fn registered_committer(&self) -> Option<(String, String, String)> {
        let (name, email) = self.git_identity()?;
        self.manifest
            .authors
            .iter()
            .find(|a| a.name == name && a.email == email)
            .map(|a| (a.name.clone(), a.email.clone(), a.hash.clone()))
    }

    /// `git config --get <key>` in this repo's directory, when set and
    /// non-empty.
    pub fn git_config(&self, key: &str) -> Option<String> {
        let out = std::process::Command::new("git")
            .args(["config", "--get", key])
            .current_dir(&self.root)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }

    /// One committer's registered source set (`[sources.<hash>.*]`), if any.
    pub fn source_set(&self, author_hash: &str) -> Option<&SourceSet> {
        self.manifest.sources.get(author_hash)
    }

    /// True when `hash` names a registered `[[authors]]` entry or has its
    /// own `[sources.<hash>]` section.
    pub fn knows_author_hash(&self, hash: &str) -> bool {
        self.manifest.authors.iter().any(|a| a.hash == hash)
            || self.manifest.sources.contains_key(hash)
    }

    /// The committer hash to attribute archive writes to when no explicit
    /// override is given: the registered committer (current git user), else
    /// the first registered author, else the git identity's computed hash,
    /// else the `atrain` default. CLI commands enforce registration before
    /// they get here; this order only matters for library/test callers.
    pub fn author_hash_for_committer(&self) -> String {
        if let Some((_, _, hash)) = self.registered_committer() {
            return hash;
        }
        if let Some(a) = self.manifest.authors.first() {
            return a.hash.clone();
        }
        if let Some((name, email)) = self.git_identity() {
            return Self::author_hash(&name, &email);
        }
        Self::author_hash("atrain", "atrain@localhost")
    }

    /// Read the per-checkout instance ID, creating `.atrain/instance.toml`
    /// with a fresh uuid v4 when missing. Used for locks/logs only; never
    /// part of archive identity.
    pub fn instance_id(&self) -> Result<String> {
        let path = self.atrain_dir().join("instance.toml");
        if path.is_file() {
            let text = std::fs::read_to_string(&path)?;
            #[derive(Deserialize)]
            struct Instance {
                instance_id: String,
            }
            let inst: Instance = toml::from_str(&text)
                .map_err(|e| Error::Config(format!("invalid instance.toml: {e}")))?;
            if inst.instance_id.is_empty() {
                return Err(Error::Config("instance.toml has empty instance_id".into()));
            }
            return Ok(inst.instance_id);
        }
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::create_dir_all(self.atrain_dir())?;
        std::fs::write(&path, format!("instance_id = \"{id}\"\n"))?;
        Ok(id)
    }
}

fn canonicalize_or_abs(p: &Path) -> Result<PathBuf> {
    if p.exists() {
        std::fs::canonicalize(p)
            .map_err(|e| Error::Config(format!("cannot resolve {}: {e}", p.display())))
    } else {
        Ok(p.to_path_buf())
    }
}

/// The project's own metadata, read from the manifest files in `root`.
/// A freshly created `atrain.toml` uses it for its `[project]` block so a
/// new archive describes its project instead of atrain itself.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ProjectMeta {
    pub name: Option<String>,
    pub description: Option<String>,
    pub license: Option<String>,
}

/// Read `package.json`, `pyproject.toml` and `Cargo.toml` — the project's
/// description of itself. Each file fills the fields it has; later files
/// only fill what is still missing. Purely local: no network, no host API.
pub fn project_meta(root: &Path) -> ProjectMeta {
    let mut meta = ProjectMeta::default();

    if let Ok(text) = std::fs::read_to_string(root.join("package.json"))
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
    {
        take_str(&mut meta.name, v.get("name").and_then(|x| x.as_str()));
        take_str(
            &mut meta.description,
            v.get("description").and_then(|x| x.as_str()),
        );
        take_str(&mut meta.license, v.get("license").and_then(|x| x.as_str()));
    }

    for (file, sections) in [
        (
            "pyproject.toml",
            &[&["project"][..], &["tool", "poetry"][..]][..],
        ),
        ("Cargo.toml", &[&["package"][..]][..]),
    ] {
        let Ok(text) = std::fs::read_to_string(root.join(file)) else {
            continue;
        };
        // toml 1.x: `parse::<Value>()` only accepts a bare value; full
        // documents must go through `from_str`.
        let Ok(value) = toml::from_str::<toml::Value>(&text) else {
            continue;
        };
        for path in sections {
            let Some(table) = toml_section(&value, path) else {
                continue;
            };
            take_str(&mut meta.name, table.get("name").and_then(|x| x.as_str()));
            take_str(
                &mut meta.description,
                table.get("description").and_then(|x| x.as_str()),
            );
            take_str(
                &mut meta.license,
                table.get("license").and_then(|x| x.as_str()),
            );
        }
    }
    meta
}

/// Fill `slot` once, ignoring empty values.
fn take_str(slot: &mut Option<String>, value: Option<&str>) {
    if slot.is_none()
        && let Some(v) = value
        && !v.trim().is_empty()
    {
        *slot = Some(v.trim().to_string());
    }
}

/// Walk a dotted table path (`["tool", "poetry"]`) through a TOML value.
fn toml_section<'a>(value: &'a toml::Value, path: &[&str]) -> Option<&'a toml::Value> {
    let mut current = value;
    for segment in path {
        current = current.get(*segment)?;
    }
    Some(current)
}

/// Ensure `<root>/.gitignore` ignores `/.atrain/`, appending the rule (plus
/// transient SQLite patterns) when missing. Idempotent; returns whether the
/// file changed.
pub fn ensure_gitignore_rule(root: &Path) -> Result<bool> {
    let gitignore = root.join(".gitignore");
    let text = std::fs::read_to_string(&gitignore).unwrap_or_default();
    let covered = text.lines().any(|l| {
        let t = l.trim();
        t == "/.atrain/" || t == ".atrain/"
    });
    if covered {
        return Ok(false);
    }
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&gitignore)?;
    writeln!(f, "\n# atrain local state\n/.atrain/\n*.db-wal\n*.db-shm\n")?;
    Ok(true)
}

/// Parse `atrain/atrain.toml`. Local-state paths must stay under `.atrain/`.
pub fn load_manifest(path: &Path) -> Result<Manifest> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::Config(format!("cannot read {}: {e}", path.display())))?;
    let manifest: Manifest = toml::from_str(&text)
        .map_err(|e| Error::Config(format!("invalid {}: {e}", path.display())))?;
    validate_local_paths(&manifest)?;
    validate_sources(&manifest)?;
    Ok(manifest)
}

fn validate_sources(m: &Manifest) -> Result<()> {
    for key in m.sources.keys() {
        let ok = key.len() == 8
            && key
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
        if !ok {
            return Err(Error::Config(format!(
                "invalid [sources.{key}] key: expected an 8-char lowercase committer hash (blake3(name|email)[:8]); register committers with `atrain register`"
            )));
        }
    }
    Ok(())
}

fn validate_local_paths(m: &Manifest) -> Result<()> {
    for (name, p) in [
        ("query_db", &m.query.query_db),
        ("staging_dir", &m.query.staging_dir),
        ("cache_dir", &m.query.cache_dir),
    ] {
        let path = Path::new(p);
        if path.is_absolute() {
            return Err(Error::Config(format!(
                "[query].{name} must be repo-relative, got absolute: {p}"
            )));
        }
        let mut comps = path.components();
        let ok = matches!(comps.next(), Some(c) if c.as_os_str() == ".atrain");
        if !ok {
            return Err(Error::Config(format!(
                "[query].{name} must live under .atrain/ (repo-local state only), got: {p}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_manifest_values_match_plan() {
        let seal = SealSection::default();
        assert_eq!(seal.shard_target_uncompressed_bytes, 256 * 1024 * 1024);
        assert_eq!(seal.shard_target_compressed_bytes, 64 * 1024 * 1024);
        assert_eq!(seal.shard_hard_max_bytes, 256 * 1024 * 1024);
        assert_eq!(seal.commit_absolute_max_bytes, 512 * 1024 * 1024);
        assert_eq!(seal.seal_policy, "size");
        assert_eq!(seal.max_record_bytes, 8 * 1024 * 1024);
        assert_eq!(seal.payload_chunk_bytes, 4 * 1024 * 1024);
        let archive = ArchiveSection::default();
        assert_eq!(archive.record_codec, "jsonl");
        assert_eq!(archive.zstd_level, 9);
        assert_eq!(archive.zstd_long, 27);
    }

    #[test]
    fn per_committer_sources_are_isolated() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            r#"manifest_version = 1
[sources.a1b2c3d4.pi]
enabled = true
root = "/alt/pi"
[sources.a1b2c3d4.pig]
enabled = true
root = "/alt/pig"
[sources.bbbbbbbb.pig]
enabled = true
"#,
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();
        // Each committer sees only their own set; absent kinds stay None
        // (there are no shared defaults).
        let s = repo.source_set("a1b2c3d4").unwrap();
        assert_eq!(s.pi.as_ref().unwrap().root.as_deref(), Some("/alt/pi"));
        assert!(s.pig.as_ref().unwrap().enabled);
        assert_eq!(s.pig.as_ref().unwrap().root.as_deref(), Some("/alt/pig"));
        assert!(repo.source_set("00000000").is_none());
        let s = repo.source_set("bbbbbbbb").unwrap();
        assert!(s.pi.is_none());
        assert!(s.pig.as_ref().unwrap().enabled);
        assert!(repo.knows_author_hash("a1b2c3d4"));
        assert!(repo.knows_author_hash("bbbbbbbb"));
        assert!(!repo.knows_author_hash("11111111"));
        // No [[authors]] entries: nobody is a registered committer.
        assert!(repo.registered_committer().is_none());
    }

    #[test]
    fn invalid_committer_source_key_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n[sources.pizza.pi]\nenabled = true\n",
        )
        .unwrap();
        let err = load_manifest(&tmp.path().join("atrain").join("atrain.toml")).unwrap_err();
        assert!(err.to_string().contains("committer hash"), "{err}");
    }

    #[test]
    fn source_extra_roots_parse_and_default_empty() {
        let m: Manifest = toml::from_str(&minimal_manifest()).unwrap();
        assert!(m.sources.is_empty());
        let m: Manifest = toml::from_str(
            r#"
manifest_version = 1
[sources.a1b2c3d4.pi]
enabled = true
root = "/x"
extra_roots = ["/legacy/a", "~/legacy/b"]
"#,
        )
        .unwrap();
        let pi = m.sources["a1b2c3d4"].pi.as_ref().unwrap();
        assert_eq!(pi.extra_roots, vec!["/legacy/a", "~/legacy/b"]);
        // Absent kinds stay None — no implicit defaults.
        assert!(m.sources["a1b2c3d4"].pig.is_none());

        let m: Manifest = toml::from_str(
            r#"
manifest_version = 1
[sources.a1b2c3d4.opencode]
db = "/x/opencode.db"
extra_roots = ["/home/dev/single-php"]
"#,
        )
        .unwrap();
        let oc = m.sources["a1b2c3d4"].opencode.as_ref().unwrap();
        assert_eq!(oc.extra_roots, vec!["/home/dev/single-php"]);
    }

    #[test]
    fn local_paths_must_be_under_atrain() {
        let mut m: Manifest = toml::from_str(&minimal_manifest()).unwrap();
        m.query.query_db = "/tmp/evil.db".into();
        assert!(validate_local_paths(&m).is_err());
        m.query.query_db = "state/query.db".into();
        assert!(validate_local_paths(&m).is_err());
        m.query.query_db = ".atrain/query.db".into();
        assert!(validate_local_paths(&m).is_ok());
    }

    fn minimal_manifest() -> String {
        r#"
manifest_version = 1
"#
        .into()
    }

    #[test]
    fn repo_resolve_requires_manifest() {
        let tmp = tempfile::tempdir().unwrap();
        let err = Repo::open(tmp.path()).unwrap_err();
        assert!(matches!(err, Error::NotInitialized(_)));
    }

    #[test]
    fn project_meta_reads_the_projects_own_manifests() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        // Nothing to read: every field stays unset.
        assert_eq!(project_meta(root), ProjectMeta::default());

        std::fs::write(
            root.join("package.json"),
            r#"{"name":"suwu","description":"A terminal thing","license":"MIT"}"#,
        )
        .unwrap();
        let meta = project_meta(root);
        assert_eq!(meta.name.as_deref(), Some("suwu"));
        assert_eq!(meta.description.as_deref(), Some("A terminal thing"));
        assert_eq!(meta.license.as_deref(), Some("MIT"));
    }

    #[test]
    fn project_meta_falls_back_across_manifest_formats() {
        // Rust: [package] in Cargo.toml.
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("Cargo.toml"),
            "[package]\nname = \"atrain\"\ndescription = \"Agentic Trajectory Information\"\nlicense = \"MIT\"\n",
        )
        .unwrap();
        let meta = project_meta(tmp.path());
        assert_eq!(meta.name.as_deref(), Some("atrain"));
        assert_eq!(
            meta.description.as_deref(),
            Some("Agentic Trajectory Information")
        );
        assert_eq!(meta.license.as_deref(), Some("MIT"));

        // Python: [project], with [tool.poetry] as the older fallback.
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("pyproject.toml"),
            "[project]\nname = \"suwu\"\ndescription = \"A terminal thing\"\n",
        )
        .unwrap();
        let meta = project_meta(tmp.path());
        assert_eq!(meta.name.as_deref(), Some("suwu"));
        assert_eq!(meta.description.as_deref(), Some("A terminal thing"));
        assert!(meta.license.is_none());

        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("pyproject.toml"),
            "[tool.poetry]\nname = \"old-name\"\ndescription = \"old desc\"\n",
        )
        .unwrap();
        let meta = project_meta(tmp.path());
        assert_eq!(meta.name.as_deref(), Some("old-name"));
        assert_eq!(meta.description.as_deref(), Some("old desc"));
    }

    #[test]
    fn project_meta_ignores_non_string_and_empty_values() {
        let tmp = tempfile::tempdir().unwrap();
        // PEP 639 spells license as a table, not a string: skip it rather
        // than write garbage into the manifest.
        std::fs::write(
            tmp.path().join("pyproject.toml"),
            "[project]\nname = \"x\"\ndescription = \"\"\nlicense = {text = \"MIT\"}\n",
        )
        .unwrap();
        let meta = project_meta(tmp.path());
        assert_eq!(meta.name.as_deref(), Some("x"));
        assert!(meta.description.is_none(), "empty string is not a value");
        assert!(meta.license.is_none(), "a table is not a license string");
    }
}
