//! Command implementations for the `atrain` CLI.
//!
//! Human output goes to stdout/stderr; `--json` output is assembled by
//! `main.rs` from the returned `serde_json::Value` data.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::tui::util::human_bytes;
use atrain_core::archive;
use atrain_core::catalog::{self, SessionCatalogEntry, ShardIndexEntry};
use atrain_core::config::{self, Repo};
use atrain_core::error::{Error, Result};
use atrain_core::ids;
use atrain_core::model::{
    MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionRecord, Usage,
};
use atrain_core::pipeline;
use atrain_core::progress::ProgressSink;
use atrain_core::query::QueryDb;
use atrain_core::seal::{self, SealReport};
use atrain_core::staging::{CursorState, SessionFragment, StagingStore};
use atrain_core::util::epoch_ms_to_rfc3339;

const DEFAULT_GITATTRIBUTES: &str = include_str!("../../../.gitattributes");

pub fn init(repo_arg: Option<&Path>, git_lfs: bool, quiet: bool, json_mode: bool) -> Result<Value> {
    let root = match repo_arg {
        Some(p) => {
            std::fs::create_dir_all(p)?;
            p.to_path_buf()
        }
        None => {
            let out = std::process::Command::new("git")
                .args(["rev-parse", "--show-toplevel"])
                .output()
                .map_err(|e| Error::Config(format!("cannot run git: {e}")))?;
            if !out.status.success() {
                return Err(Error::Config(
                    "not inside a git worktree; pass --repo <path>".into(),
                ));
            }
            PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
        }
    };

    let mut warnings: Vec<String> = Vec::new();
    let mut created: Vec<String> = Vec::new();

    // Resolve committer identity: git config first, then prompt.
    let git_name = std::process::Command::new("git")
        .current_dir(&root)
        .args(["config", "user.name"])
        .output()
        .ok()
        .and_then(|o| {
            if o.status.success() {
                String::from_utf8(o.stdout).ok()
            } else {
                None
            }
        })
        .unwrap_or_default()
        .trim()
        .to_string();
    let git_email = std::process::Command::new("git")
        .current_dir(&root)
        .args(["config", "user.email"])
        .output()
        .ok()
        .and_then(|o| {
            if o.status.success() {
                String::from_utf8(o.stdout).ok()
            } else {
                None
            }
        })
        .unwrap_or_default()
        .trim()
        .to_string();

    let (author_name, author_email) = if !git_name.is_empty() && !git_email.is_empty() {
        (git_name, git_email)
    } else if quiet || json_mode || !std::io::stdin().is_terminal() {
        // Non-interactive: use defaults.
        (
            if git_name.is_empty() {
                "atrain".into()
            } else {
                git_name
            },
            if git_email.is_empty() {
                "atrain@localhost".into()
            } else {
                git_email
            },
        )
    } else {
        // Interactive: prompt for missing fields.
        use std::io::{self, Write};
        let name = if git_name.is_empty() {
            print!("Git user.name not configured. Enter author name: ");
            io::stdout().flush().ok();
            let mut input = String::new();
            io::stdin().read_line(&mut input).ok();
            input.trim().to_string()
        } else {
            git_name
        };
        let email = if git_email.is_empty() {
            print!("Git user.email not configured. Enter author email: ");
            io::stdout().flush().ok();
            let mut input = String::new();
            io::stdin().read_line(&mut input).ok();
            input.trim().to_string()
        } else {
            git_email
        };
        if name.is_empty() || email.is_empty() {
            return Err(Error::Config(
                "author name and email are required for `atrain init`".into(),
            ));
        }
        (name, email)
    };

    let author_hash = atrain_core::config::Repo::author_hash(&author_name, &author_email);

    // The [project] block describes this folder's project, not atrain. The
    // name and repository come from the branch's upstream remote when it
    // tracks one (otherwise from the local project); description and
    // license come from the project's own manifest files.
    let upstream = upstream_remote(&root).and_then(|remote| remote_url(&root, &remote));
    let project = atrain_core::config::project_meta(&root);
    let project_name = upstream
        .as_deref()
        .and_then(repo_name_from_url)
        .or_else(|| project.name.clone())
        .unwrap_or_else(|| local_folder_name(&root));
    let project_repository = upstream
        .clone()
        .or_else(|| git_origin_url(&root))
        .unwrap_or_default();
    let p_name = toml_string(&project_name);
    let p_description = toml_string(project.description.as_deref().unwrap_or(""));
    let p_repository = toml_string(&project_repository);
    let p_license = toml_string(project.license.as_deref().unwrap_or(""));

    let manifest_dir = root.join("atrain");
    let manifest_path = manifest_dir.join("atrain.toml");
    if !manifest_path.exists() {
        std::fs::create_dir_all(&manifest_dir)?;
        // Generate manifest with [[authors]] instead of [author].
        let manifest = format!(
            r#"manifest_version = 1

[[authors]]
name = "{author_name}"
email = "{author_email}"
hash = "{author_hash}"

[project]
name = {p_name}
description = {p_description}
repository = {p_repository}
license = {p_license}

[tool]
schema_version = 1
min_version = "0.1.0"
created_at = "2026-12-10T00:00:00Z"

[archive]
shard_dir = "atrain/shards"
media_dir = "atrain/media"
index_file = "atrain/atrain.index.jsonl"
sessions_file = "atrain/atrain.sessions.jsonl"
annotations_file = "atrain/annotations.jsonl"
record_codec = "jsonl"
compression = "zstd"
zstd_level = 9
zstd_long = 27
dictionary = "dict/atrain-v1.zdict"

[seal]
shard_target_uncompressed_bytes = 268435456
shard_target_compressed_bytes = 67108864
shard_hard_max_bytes = 268435456
commit_absolute_max_bytes = 536870912
seal_policy = "size"
max_record_bytes = 8388608
payload_chunk_bytes = 4194304

[media]
store_images = "separate"
pack_target_bytes = 67108864
pack_hard_max_bytes = 268435456

[query]
query_db = ".atrain/query.db"
staging_dir = ".atrain/staging"
cache_dir = ".atrain/cache"
fts = "local"

# Sources are per-committer, keyed by committer hash
# blake3(name|email)[:8]. This archive's first committer (the git user that
# ran init) is registered below; add other committers with `atrain setup register`.
[sources.{author_hash}.pi]
enabled = true
root = "~/.pi/agent/sessions"
# extra_roots = []  # legacy session stores adopted into this repo regardless
                    # of cwd (e.g. a pre-rename project dir); picked up on
                    # the next stage run automatically

[sources.{author_hash}.pig]
enabled = true
root = "~/.pig/agent/sessions"

[sources.{author_hash}.opencode]
enabled = true
db = "~/.local/share/opencode/opencode.db"
# extra_roots = []  # legacy session cwd roots adopted regardless of repo root
snapshot = "auto"

[privacy]
redact = true
extra_patterns = []
store_home_paths = true

[git]
lfs = true
auto_push = false
commit_prefix = "atrain: "
"#
        );
        std::fs::write(&manifest_path, manifest)?;
        created.push("atrain/atrain.toml".into());
    }

    let gitignore_changed = config::ensure_gitignore_rule(&root)?;

    let gitattributes = root.join(".gitattributes");
    if !gitattributes.exists() {
        std::fs::write(&gitattributes, DEFAULT_GITATTRIBUTES)?;
        created.push(".gitattributes".into());
    }

    // Local state directories + instance ID.
    let repo = Repo::open(&root)?;
    repo.ensure_local_dirs()?;
    repo.instance_id()?;
    if gitignore_changed {
        created.push(".gitignore entries".into());
    }

    // Catalog files live under the archive directory (atrain/ by default).
    for (name, path) in [
        ("atrain.index.jsonl", repo.index_path()),
        ("atrain.sessions.jsonl", repo.sessions_path()),
        ("annotations.jsonl", repo.annotations_path()?),
        ("media.index.jsonl", repo.media_index_path()),
    ] {
        if !path.exists() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, "")?;
            created.push(name.into());
        }
    }

    if git_lfs {
        let lfs = std::process::Command::new("git")
            .args(["lfs", "install"])
            .output();
        match lfs {
            Ok(out) if out.status.success() => {
                for pattern in [
                    "/atrain/shards/**/*.jsonl.zst",
                    "/atrain/media/**/*.pack.zst",
                ] {
                    let _ = std::process::Command::new("git")
                        .args(["lfs", "track", pattern])
                        .current_dir(&root)
                        .output();
                }
            }
            _ => warnings.push("git-lfs not available; skipped `git lfs install`".into()),
        }
    }

    // What this archive is and who its current author is, read back from
    // the manifest so a human or an agent sees it without opening the file
    // (and so a re-init reports what is actually recorded, not what would
    // have been written).
    let project = &repo.manifest.project;
    let (cur_name, cur_email, cur_hash) = match repo.registered_committer() {
        Some((n, e, h)) => (n, e, h),
        None => match repo.git_identity() {
            Some((n, e)) => {
                let h = Repo::author_hash(&n, &e);
                (n, e, h)
            }
            None => ("?".to_string(), "?".to_string(), "-".to_string()),
        },
    };

    if !quiet && !json_mode {
        println!("initialized atrain archive at {}", root.display());
        for c in &created {
            println!("  created {c}");
        }
        println!(
            "  project: {}",
            project
                .name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("-")
        );
        for (label, value) in [
            ("description", project.description.as_deref()),
            ("repository", project.repository.as_deref()),
            ("license", project.license.as_deref()),
        ] {
            if let Some(v) = value.filter(|s| !s.is_empty()) {
                println!("  {label}: {v}");
            }
        }
        println!("  author: {cur_name} <{cur_email}> ({cur_hash})");
        for w in &warnings {
            eprintln!("warning: {w}");
        }
    }

    Ok(json!({
        "root": root.display().to_string(),
        "created": created,
        "project": {
            "name": project.name.clone().unwrap_or_default(),
            "description": project.description.clone().unwrap_or_default(),
            "repository": project.repository.clone().unwrap_or_default(),
            "license": project.license.clone().unwrap_or_default(),
        },
        "author": {"name": cur_name, "email": cur_email, "hash": cur_hash},
        "warnings": warnings,
    }))
}

/// The remote the current branch tracks (`origin/master` → `origin`), or
/// `None` when the branch has no upstream or `root` is not a git worktree.
fn upstream_remote(root: &Path) -> Option<String> {
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args([
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let full = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let remote = full.split('/').next()?.to_string();
    (!remote.is_empty() && remote != full).then_some(remote)
}

/// A remote's URL as a browsable link: ssh remotes become https and a
/// trailing `.git` is dropped. `None` when the remote does not exist.
fn remote_url(root: &Path, remote: &str) -> Option<String> {
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args(["remote", "get-url", remote])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if url.is_empty() {
        return None;
    }
    Some(normalize_remote_url(&url))
}

/// The `origin` remote's URL (see [`remote_url`]).
fn git_origin_url(root: &Path) -> Option<String> {
    remote_url(root, "origin")
}

/// The repository's own name from its URL: `…/owner/suwu` → `suwu`.
fn repo_name_from_url(url: &str) -> Option<String> {
    let name = url.trim_end_matches('/').rsplit('/').next()?;
    let name = name.trim_end_matches(".git");
    (!name.is_empty() && !name.contains(':')).then(|| name.to_string())
}

/// The folder the archive lives in — the local project's name of last
/// resort when neither a remote nor a project manifest provides one.
fn local_folder_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "project".into())
}

/// Quote a value as a TOML basic string: JSON string escapes are a valid
/// subset, so a description containing quotes or newlines cannot break the
/// manifest.
fn toml_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("\"{value}\""))
}

/// `git@host:owner/repo.git` → `https://host/owner/repo`; any other remote
/// only loses its `.git` suffix.
fn normalize_remote_url(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("git@")
        && let Some((host, path)) = rest.split_once(':')
    {
        return format!("https://{host}/{}", path.trim_end_matches(".git"));
    }
    url.trim_end_matches(".git").to_string()
}

/// Resolve the committer hash a scan/seal run acts as, enforcing
/// registration: an explicit `--author-hash` must be registered, and the
/// implicit committer is the current git user, who must be registered too.
fn resolve_acting_committer(repo: &Repo, explicit: Option<&str>) -> Result<String> {
    if let Some(h) = explicit {
        let ok = h.len() == 8
            && h.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
        if !ok {
            return Err(Error::Config(format!(
                "invalid --author-hash {h:?}: expected an 8-char lowercase hex committer hash (blake3(name|email)[:8])"
            )));
        }
        if !repo.knows_author_hash(h) {
            return Err(Error::Config(format!(
                "author hash {h} is not registered in atrain/atrain.toml; register them with `atrain setup register --name <name> --email <email>` (the hash is blake3(name|email)[:8])"
            )));
        }
        if repo.source_set(h).is_none() {
            eprintln!(
                "warning: author {h} has no [sources.{h}.*] section; stage runs will find nothing — run `atrain setup register` to add their sources"
            );
        }
        return Ok(h.to_string());
    }
    match repo.git_identity() {
        Some((name, email)) => {
            let hash = Repo::author_hash(&name, &email);
            if !repo.knows_author_hash(&hash) {
                return Err(Error::Config(format!(
                    "git identity \"{name} <{email}>\" (hash {hash}) is not registered in atrain/atrain.toml; run `atrain setup register` to register it with session sources"
                )));
            }
            if repo.source_set(&hash).is_none() {
                eprintln!(
                    "warning: \"{name} <{email}>\" ({hash}) is registered but has no [sources.{hash}.*] section; stage runs will find nothing — run `atrain setup register` to add their sources"
                );
            }
            Ok(hash)
        }
        None => Err(Error::Config(
            "could not resolve a git identity (set git config user.name/user.email, or pass --author-hash); register the committer with `atrain setup register --name <name> --email <email>`"
                .into(),
        )),
    }
}

/// Register the current git user (or an explicit `--name`/`--email`) as an
/// author in `atrain/atrain.toml`, together with their default session
/// sources. Idempotent: pieces already present are left alone.
pub fn register(
    repo: &Repo,
    name: Option<&str>,
    email: Option<&str>,
    pi_root: Option<&str>,
    pig_root: Option<&str>,
    quiet: bool,
    json_mode: bool,
) -> Result<Value> {
    let git = repo.git_identity();
    let name = name
        .map(str::to_string)
        .or_else(|| git.as_ref().map(|(n, _)| n.clone()))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            Error::Config(
                "cannot register: no git identity found; pass --name/--email or set git config user.name/user.email".into(),
            )
        })?;
    let email = email
        .map(str::to_string)
        .or_else(|| git.as_ref().map(|(_, e)| e.clone()))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            Error::Config(
                "cannot register: no git email found; pass --email or set git config user.email"
                    .into(),
            )
        })?;
    let hash = Repo::author_hash(&name, &email);

    let path = repo.manifest_path();
    let text = std::fs::read_to_string(&path)?;
    let has_author = repo.manifest.authors.iter().any(|a| a.hash == hash);
    let set = repo.manifest.sources.get(&hash);
    let has_pi = set.and_then(|s| s.pi.as_ref()).is_some()
        || text_has_section(&text, &format!("[sources.{hash}.pi]"));
    let has_pig = set.and_then(|s| s.pig.as_ref()).is_some()
        || text_has_section(&text, &format!("[sources.{hash}.pig]"));
    // Newer sources register with their well-known default roots.
    let extra_kinds = [
        ("codex", "~/.codex/sessions"),
        ("antigravity", "~/.gemini/antigravity-cli/brain"),
        ("claude", "~/.claude/projects"),
        ("deepseek", "~/.dsh/sessions"),
    ];
    let missing_extra: Vec<(&str, &str)> = extra_kinds
        .iter()
        .copied()
        .filter(|(key, _)| !text_has_section(&text, &format!("[sources.{hash}.{key}]")))
        .collect();

    if has_author && has_pi && has_pig && missing_extra.is_empty() {
        if !quiet && !json_mode {
            println!("\"{name} <{email}>\" ({hash}) is already registered with sources");
        }
        return Ok(json!({
            "name": name,
            "email": email,
            "hash": hash,
            "added": [],
            "already_registered": true,
        }));
    }

    // Append the missing pieces as text so the rest of the manifest (and any
    // comments) survive untouched; both `[[authors]]` and table headers are
    // valid at end-of-file.
    let mut text = std::fs::read_to_string(&path)?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let mut added: Vec<String> = Vec::new();
    if !has_author {
        text.push_str(&format!(
            "\n[[authors]]\nname = {}\nemail = {}\nhash = \"{hash}\"\n",
            toml_string(&name),
            toml_string(&email)
        ));
        added.push("author".into());
    }
    if !has_pi {
        let root = pi_root
            .map(|r| format!("root = {}", toml_string(r)))
            .unwrap_or_else(|| "root = \"~/.pi/agent/sessions\"".into());
        text.push_str(&format!("\n[sources.{hash}.pi]\nenabled = true\n{root}\n"));
        added.push("sources.pi".into());
    }
    if !has_pig {
        let root = pig_root
            .map(|r| format!("root = {}", toml_string(r)))
            .unwrap_or_else(|| "root = \"~/.pig/agent/sessions\"".into());
        text.push_str(&format!("\n[sources.{hash}.pig]\nenabled = true\n{root}\n"));
        added.push("sources.pig".into());
    }
    for (key, default_root) in &missing_extra {
        text.push_str(&format!(
            "\n[sources.{hash}.{key}]\nenabled = true\nroot = \"{default_root}\"\n"
        ));
        added.push(format!("sources.{key}"));
    }
    std::fs::write(&path, text)?;
    // The result must still parse as a valid manifest.
    config::load_manifest(&path)?;

    if !quiet && !json_mode {
        println!(
            "registered \"{name} <{email}>\" ({hash}) in {}",
            path.display()
        );
        for a in &added {
            println!("  added {a}");
        }
    }
    Ok(json!({
        "name": name,
        "email": email,
        "hash": hash,
        "added": added,
        "already_registered": false,
    }))
}

fn text_has_section(text: &str, header: &str) -> bool {
    text.lines()
        .any(|l| l.trim() == header || l.trim().starts_with(&format!("{header}.")))
}

/// Well-known adapter store locations scanned by `setup update-sources`
/// (directory, except where the flag says false).
const ADAPTER_STORES: [(&str, &str, bool); 9] = [
    ("pi", "~/.pi/agent/sessions", true),
    ("pig", "~/.pig/agent/sessions", true),
    ("codex", "~/.codex/sessions", true),
    ("antigravity", "~/.gemini/antigravity-cli/brain", true),
    ("claude", "~/.claude/projects", true),
    ("deepseek", "~/.dsh/sessions", true),
    ("opencode", "~/.local/share/opencode/opencode.db", false),
    // Experimental sources: registered here, but atrain only reads them
    // once the manifest sets `experimental = true`.
    ("cursor", "~/.cursor/projects", true),
    ("copilot", "~/.copilot", true),
];

fn expand_tilde_simple(path: &str) -> String {
    if !(path == "~" || path.starts_with("~/")) {
        return path.to_string();
    }
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        return format!("{home}{}", &path[1..]);
    }
    path.to_string()
}

/// True when this committer's `[sources.<hash>.*]` config names `key`
/// (enabled or explicitly disabled; either way the user added it).
fn source_kind_registered(set: Option<&config::SourceSet>, key: &str) -> bool {
    let Some(set) = set else {
        return false;
    };
    match key {
        "pi" => set.pi.is_some(),
        "pig" => set.pig.is_some(),
        "opencode" => set.opencode.is_some(),
        "codex" => set.codex.is_some(),
        "antigravity" => set.antigravity.is_some(),
        "claude" => set.claude.is_some(),
        "deepseek" => set.deepseek.is_some(),
        "cursor" => set.cursor.is_some(),
        "copilot" => set.copilot.is_some(),
        _ => false,
    }
}

/// Warn about supported adapter stores that exist on this machine but are
/// not registered in the acting committer's `[sources.<hash>.*]` set.
fn unregistered_source_warnings(repo: &Repo, author_hash: &str) -> Vec<String> {
    let set = repo.source_set(author_hash);
    let mut found = Vec::new();
    for (key, default, is_dir) in ADAPTER_STORES {
        if source_kind_registered(set, key) {
            continue;
        }
        let target = expand_tilde_simple(default);
        let path = std::path::Path::new(&target);
        let exists = if is_dir {
            path.is_dir()
        } else {
            path.is_file()
        };
        if exists {
            found.push(format!("{key} ({default})"));
        }
    }
    if found.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "found session source(s) not registered in [sources.{author_hash}.*]: {}; run `atrain setup update-sources` to add them",
        found.join(", ")
    )]
}

/// Drop a `[sources.<hash>.<kind>]` block (header plus its body) from the
/// manifest text, leaving everything else (and comments) untouched.
fn remove_section(text: &str, header: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut skipping = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == header || trimmed.starts_with(&format!("{header}.")) {
            skipping = true;
            continue;
        }
        if skipping && trimmed.starts_with('[') {
            skipping = false;
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn prompt_yes_no(question: &str) -> bool {
    use std::io::Write;
    print!("{question} [y/N] ");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
        return false;
    }
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

/// Discover adapter folders on this machine: add well-known stores that exist
/// but are not registered, and drop (prompting, or --clean-not-found) sources
/// whose folder vanished.
pub fn update_sources(
    repo: &Repo,
    clean_not_found: bool,
    quiet: bool,
    json_mode: bool,
) -> Result<Value> {
    let git = repo.git_identity();
    let (name, email) = git
        .as_ref()
        .filter(|(n, e)| !n.is_empty() && !e.is_empty())
        .cloned()
        .ok_or_else(|| {
            Error::Config(
                "setup update-sources: no git identity found; set user.name/user.email".into(),
            )
        })?;
    let hash = Repo::author_hash(&name, &email);
    let path = repo.manifest_path();
    let mut text = std::fs::read_to_string(&path)?;
    let manifest = config::load_manifest(&path)?;
    let set = manifest.sources.get(&hash);

    let mut added: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    let mut missing: Vec<(String, String)> = Vec::new();

    for (key, default, is_dir) in ADAPTER_STORES {
        let header = format!("[sources.{hash}.{key}]");
        let registered = text_has_section(&text, &header);
        let configured = match key {
            "pi" => set.and_then(|s| s.pi.as_ref()).and_then(|t| t.root.clone()),
            "pig" => set
                .and_then(|s| s.pig.as_ref())
                .and_then(|t| t.root.clone()),
            "codex" => set
                .and_then(|s| s.codex.as_ref())
                .and_then(|t| t.root.clone()),
            "antigravity" => set
                .and_then(|s| s.antigravity.as_ref())
                .and_then(|t| t.root.clone()),
            "claude" => set
                .and_then(|s| s.claude.as_ref())
                .and_then(|t| t.root.clone()),
            "deepseek" => set
                .and_then(|s| s.deepseek.as_ref())
                .and_then(|t| t.root.clone()),
            "cursor" => set
                .and_then(|s| s.cursor.as_ref())
                .and_then(|t| t.root.clone()),
            "copilot" => set
                .and_then(|s| s.copilot.as_ref())
                .and_then(|t| t.root.clone()),
            _ => set
                .and_then(|s| s.opencode.as_ref())
                .and_then(|o| o.db.clone()),
        };
        let target = expand_tilde_simple(configured.as_deref().unwrap_or(default));
        let target_path = std::path::Path::new(&target);
        let exists = if is_dir {
            target_path.is_dir()
        } else {
            target_path.is_file()
        };
        if registered && !exists {
            missing.push((key.to_string(), target.clone()));
        }
        if !registered && exists {
            // Escape the path: Windows roots contain backslashes, which are
            // escape characters in a TOML basic string.
            let (field, value) = if key == "opencode" {
                ("db", toml_string(&target))
            } else {
                ("root", toml_string(&target))
            };
            // Experimental sources register with the opt-in flag off: the
            // user flips `experimental = true` to start reading them.
            let experimental_line = if key == "cursor" || key == "copilot" {
                "experimental = false\n"
            } else {
                ""
            };
            text.push_str(&format!(
                "\n{header}\nenabled = true\n{experimental_line}{field} = {value}\n"
            ));
            added.push(format!("sources.{key}"));
        }
    }

    for (key, target) in &missing {
        let drop = clean_not_found
            || prompt_yes_no(&format!(
                "source {key} ({target}) not found on disk; remove it from the manifest?"
            ));
        if drop {
            text = remove_section(&text, &format!("[sources.{hash}.{key}]"));
            removed.push(format!("sources.{key}"));
        }
    }

    std::fs::write(&path, text)?;
    // The result must still parse as a valid manifest.
    config::load_manifest(&path)?;

    if !quiet && !json_mode {
        println!("update-sources for \"{name}\" ({hash})");
        for a in &added {
            println!("  added {a}");
        }
        for r in &removed {
            println!("  removed {r}");
        }
        let experimental: Vec<&str> = added
            .iter()
            .filter(|a| *a == "sources.cursor" || *a == "sources.copilot")
            .map(|a| a.as_str())
            .collect();
        if !experimental.is_empty() {
            println!(
                "  note: {} are experimental — set `experimental = true` in the manifest to read them",
                experimental.join(", ")
            );
        }
        let kept: Vec<&str> = missing
            .iter()
            .filter(|(k, _)| !removed.contains(&format!("sources.{k}")))
            .map(|(k, _)| k.as_str())
            .collect();
        if !kept.is_empty() {
            println!("  kept despite missing folders: {}", kept.join(", "));
        }
        if added.is_empty() && removed.is_empty() {
            println!("  nothing to change");
        }
    }
    Ok(json!({
        "hash": hash,
        "added": added,
        "removed": removed,
        "missing": missing,
    }))
}

/// Stage configured sources into the ingest staging area.
pub fn stage(
    repo: &Repo,
    author_hash: Option<&str>,
    quiet: bool,
    json_mode: bool,
) -> Result<(Value, Vec<String>)> {
    let acting = resolve_acting_committer(repo, author_hash)?;
    let warnings = unregistered_source_warnings(repo, &acting);
    for w in &warnings {
        eprintln!("warning: {w}");
    }
    let mut progress = crate::progress::stderr_progress(quiet, json_mode);
    let report: pipeline::IngestReport = pipeline::run_with_progress(
        repo,
        None,
        progress.as_mut().map(|p| p as &mut dyn ProgressSink),
        Some(&acting),
    )?;
    if let Some(p) = progress.as_mut() {
        p.finish();
    }
    if !quiet && !json_mode {
        println!(
            "scanned {} file(s): {} skipped, {} re-parsed, {} appended, {} incremental, {} new session(s), {} outside repo, {} media blob(s), {} errors",
            report.discovered,
            report.skipped,
            report.re_parsed,
            report.appended,
            report.incremental,
            report.new_sessions,
            report.outside_repo,
            report.media_blobs,
            report.errors
        );
    }
    Ok((
        json!({
            "discovered": report.discovered,
            "skipped": report.skipped,
            "re_parsed": report.re_parsed,
            "appended": report.appended,
            "incremental": report.incremental,
            "new_sessions": report.new_sessions,
            "outside_repo": report.outside_repo,
            "media_blobs": report.media_blobs,
            "errors": report.errors,
            "author_hash": report.author_hash,
        }),
        warnings,
    ))
}

/// Reset scan cursors so the next `stage` fully re-parses and re-stages the
/// source files (useful after a fix like media packing landed after the
/// first scan: re-staging a sealed session duplicates its records in new
/// shards, which is safe — dropping records is not).
pub fn cursors_reset(
    repo: &Repo,
    path_filter: Option<&str>,
    quiet: bool,
    json_mode: bool,
) -> Result<Value> {
    let mut cursors = CursorState::load(repo)?;
    let removed = cursors.reset(path_filter);
    cursors.save(repo)?;
    if !quiet && !json_mode {
        match path_filter {
            Some(p) => println!(
                "reset {removed} cursor(s) matching {p:?}; run `atrain stage` (then `atrain seal`) to re-archive them"
            ),
            None => println!(
                "reset all {removed} cursor(s); run `atrain stage` (then `atrain seal`) to re-archive them"
            ),
        }
    }
    Ok(json!({ "removed": removed }))
}

pub fn stage_synthetics(repo: &Repo, sessions: u64, quiet: bool, json_mode: bool) -> Result<Value> {
    let store = StagingStore::new(repo)?;
    let mut staged = Vec::new();
    for n in 0..sessions {
        let frag = synthetic_fragment(n);
        staged.push(frag.session_id.clone());
        store.write_fragment(&frag)?;
    }
    if !quiet && !json_mode {
        println!("staged {sessions} synthetic session(s)");
        for id in &staged {
            println!("  {id}");
        }
    }
    Ok(json!({"staged": staged}))
}

/// Deterministic synthetic session for tests and the P1 gate.
fn synthetic_fragment(n: u64) -> SessionFragment {
    let source_id = ids::source_id("synthetic", "/dev/null");
    let session_uuid = ids::session_id(source_id, &format!("synthetic-session-{n}"));
    let sid = session_uuid.to_string();
    let started = 1793109792000 + n as i64 * 60_000;

    let user_msg_id = ids::message_id(session_uuid, "user-1");
    let assistant_msg_id = ids::message_id(session_uuid, "assistant-1");

    let records = vec![
        Record::Session(SessionRecord {
            v: RECORD_VERSION,
            id: sid.clone(),
            source_id: source_id.to_string(),
            source_kind: "synthetic".into(),
            project_id: None,
            external_id: Some(format!("synthetic-session-{n}")),
            parent_session_id: None,
            root_session_id: None,
            title: Some(format!("Synthetic session {n}")),
            cwd: Some("/home/dev/synthetics".into()),
            agent: None,
            model_provider: Some("example".into()),
            model_id: Some("synthetic-model".into()),
            started_at: started,
            ended_at: Some(started + 30_000),
            tokens: Some(Usage {
                input: Some(100 + n),
                output: Some(50),
                cache_read: None,
                cache_write: None,
                reasoning: None,
                total: Some(150 + n),
            }),
            cost: Some("0.0003729".into()),
            raw_path: None,
            raw_hash: None,
            metadata: Map::new(),
            extra: Map::new(),
        }),
        Record::Message(MessageRecord {
            v: RECORD_VERSION,
            id: user_msg_id.to_string(),
            session_id: sid.clone(),
            external_id: Some("user-1".into()),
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
            extra: Map::new(),
        }),
        Record::Part(PartRecord {
            v: RECORD_VERSION,
            id: ids::part_id(user_msg_id, 0, "text").to_string(),
            message_id: user_msg_id.to_string(),
            session_id: sid.clone(),
            seq: 0,
            kind: PartKind::Text,
            text: Some(format!(
                "Hello atrain! This is synthetic session {n} with unique marker SYNTH-UNIQUE-{n}."
            )),
            media_id: None,
            tool_call_id: None,
            tool_name: None,
            arguments: None,
            is_error: None,
            duration_ms: None,
            metadata: Map::new(),
            extra: Map::new(),
        }),
        Record::Message(MessageRecord {
            v: RECORD_VERSION,
            id: assistant_msg_id.to_string(),
            session_id: sid.clone(),
            external_id: Some("assistant-1".into()),
            seq: 1,
            parent_id: Some(user_msg_id.to_string()),
            role: "assistant".into(),
            timestamp: started + 1_000,
            model_provider: Some("example".into()),
            model_id: Some("synthetic-model".into()),
            stop_reason: Some("stop".into()),
            duration_ms: Some(1_500),
            tokens: None,
            cost: Some("0.0001".into()),
            response_id: None,
            metadata: Map::new(),
            extra: Map::new(),
        }),
        Record::Part(PartRecord {
            v: RECORD_VERSION,
            id: ids::part_id(assistant_msg_id, 0, "thinking").to_string(),
            message_id: assistant_msg_id.to_string(),
            session_id: sid.clone(),
            seq: 0,
            kind: PartKind::Thinking,
            text: Some(format!("Thinking about synthetic session {n}...")),
            media_id: None,
            tool_call_id: None,
            tool_name: None,
            arguments: None,
            is_error: None,
            duration_ms: None,
            metadata: Map::new(),
            extra: Map::new(),
        }),
        Record::Part(PartRecord {
            v: RECORD_VERSION,
            id: ids::part_id(assistant_msg_id, 1, "text").to_string(),
            message_id: assistant_msg_id.to_string(),
            session_id: sid.clone(),
            seq: 1,
            kind: PartKind::Text,
            text: Some(format!("Synthetic response {n}: all systems nominal.")),
            media_id: None,
            tool_call_id: None,
            tool_name: None,
            arguments: None,
            is_error: None,
            duration_ms: None,
            metadata: Map::new(),
            extra: Map::new(),
        }),
    ];
    SessionFragment {
        session_id: sid,
        records,
    }
}

pub fn seal(
    repo: &Repo,
    max_sessions: Option<usize>,
    dry_run: bool,
    no_links: bool,
    author_hash: Option<&str>,
    quiet: bool,
    json_mode: bool,
) -> Result<(Value, Vec<String>)> {
    let acting = resolve_acting_committer(repo, author_hash)?;
    let mut progress = crate::progress::stderr_progress(quiet, json_mode);
    let report: SealReport = seal::seal_staged_with_progress(
        repo,
        max_sessions,
        dry_run,
        progress.as_mut().map(|p| p as &mut dyn ProgressSink),
        Some(&acting),
    )?;
    if let Some(p) = progress.as_mut() {
        p.finish();
    }
    if report.shards.is_empty() && !dry_run {
        if !quiet && !json_mode {
            if report.duplicate_sessions > 0 {
                println!(
                    "nothing to seal: {} session(s) already archived identically",
                    report.duplicate_sessions
                );
            } else {
                println!("nothing to seal");
            }
        }
        return Ok((
            json!({
                "sealed": 0,
                "sessions": 0,
                "duplicates": report.duplicate_sessions,
                "dry_run": false,
                "links": Value::Null
            }),
            Vec::new(),
        ));
    }
    if !quiet && !json_mode {
        for w in &report.shards {
            println!(
                "{} sessions -> {} ({} compressed bytes{})",
                w.session_count,
                w.shard_id,
                w.bytes,
                if dry_run { ", planned" } else { "" }
            );
        }
        print!(
            "sealed {} session(s) into {} shard(s), {} uncompressed / {} compressed bytes",
            report.sessions_sealed,
            report.shards.len(),
            report.uncompressed_bytes,
            report.compressed_bytes
        );
        if report.duplicate_sessions > 0 {
            print!(
                ", {} duplicate session(s) skipped (already archived)",
                report.duplicate_sessions
            );
        }
        println!();
    }
    // Automatic mention-map regeneration after sealing (unless --no-links).
    let mut links_value = Value::Null;
    let mut warnings = Vec::new();
    if !no_links && !dry_run && !report.shards.is_empty() {
        match atrain_core::links::run_if_sealed(&repo.root, None) {
            Ok(Some(r)) => {
                if !quiet && !json_mode {
                    println!(
                        "links: {} mentioning message(s), {} commit(s), {} validated mention(s) -> {}",
                        r.messages, r.commits, r.mentions, r.out_dir
                    );
                }
                links_value = serde_json::to_value(&r)?;
            }
            Ok(None) => {}
            Err(e) => warnings.push(format!("links skipped: {e}")),
        }
    }
    let mut data = json!({
        "sealed": if dry_run { 0 } else { report.shards.len() },
        "sessions": report.sessions_sealed,
        "duplicates": report.duplicate_sessions,
        "uncompressed_bytes": report.uncompressed_bytes,
        "compressed_bytes": report.compressed_bytes,
        "dry_run": dry_run,
        "shards": report.shards.iter().map(|w| json!({
            "shard_id": w.shard_id,
            "path": w.path,
            "session_count": w.session_count,
            "file_sha256": w.file_sha256,
            "logical_sha256": w.logical_sha256,
        })).collect::<Vec<_>>(),
    });
    data["links"] = links_value;
    Ok((data, warnings))
}

pub fn compact(repo: &Repo, dry_run: bool, quiet: bool, json_mode: bool) -> Result<Value> {
    let acting = resolve_acting_committer(repo, None)?;
    let report = atrain_core::compact::compact(repo, &acting, dry_run)?;
    if !quiet && !json_mode {
        if report.shards_before <= 1 && report.orphans_removed == 0 && !dry_run {
            println!("nothing to compact");
        } else if dry_run {
            println!(
                "would compact {} shard(s) -> 1 ({}) with {} session(s): {} uncompressed / {} compressed bytes (now {} / {}, ratio {:.1}x -> {:.1}x), {} orphan(s) to remove",
                report.shards_before,
                report.new_shard_id,
                report.sessions,
                human_bytes(report.uncompressed_after),
                human_bytes(report.compressed_after),
                human_bytes(report.uncompressed_before),
                human_bytes(report.compressed_before),
                report.ratio_before,
                report.ratio_after,
                report.orphans_removed,
            );
        } else {
            println!(
                "compacted {} shard(s) into 1 ({}) with {} session(s): {} uncompressed / {} compressed bytes (was {} / {}, ratio {:.1}x -> {:.1}x); removed {} old shard(s) and {} orphan(s); query db rebuilt",
                report.shards_before,
                report.new_shard_id,
                report.sessions,
                human_bytes(report.uncompressed_after),
                human_bytes(report.compressed_after),
                human_bytes(report.uncompressed_before),
                human_bytes(report.compressed_before),
                report.ratio_before,
                report.ratio_after,
                report.removed_shards,
                report.orphans_removed,
            );
        }
    }
    Ok(serde_json::to_value(&report)?)
}

pub fn status(repo: &Repo, json_mode: bool) -> Result<Value> {
    let snap = atrain_core::status::snapshot(repo)?;
    let data = serde_json::to_value(&snap)?;
    if !json_mode {
        println!("atrain status — {}", snap.repo);
        println!(
            "staging: {} session(s), {} record(s), {}",
            snap.staging.sessions,
            snap.staging.records,
            human_bytes(snap.staging.bytes)
        );
        println!("seal trigger: {}", human_bytes(snap.seal_trigger_bytes));
        println!(
            "shards indexed: {} ({})",
            snap.shards_indexed,
            human_bytes(snap.shard_dir_bytes)
        );
        println!("session catalog: {} entries", snap.session_catalog_entries);
        match &snap.query_db {
            Some(q) => println!(
                "query db: {} shard(s), {} session(s), {} message(s), {} part(s)",
                q.shards, q.sessions, q.messages, q.parts
            ),
            None => println!("query db: missing (run `atrain query rebuild`)"),
        }
        for w in &snap.warnings {
            eprintln!("warning: {w}");
        }
    }
    Ok(data)
}

/// Args for `atrain recent` (built by the dispatch arm from the CLI flags).
pub struct RecentArgs {
    pub limit: u64,
    pub source: Option<String>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub session: Option<String>,
    pub no_tui: bool,
}

/// `atrain recent`: the N most recent messages across sealed, staged, and
/// unstaged sources, oldest → newest (doc/recent-plan.md).
///
/// Output conventions:
/// * `--json` writes JSONL — one message object per line, no envelope —
///   and this function owns stdout entirely (the dispatch arm skips `emit`).
/// * Default mode opens the `less`-like TUI viewer; with `--no-tui`, or
///   when stdout is not a terminal, the same document prints plainly.
/// * Warnings and the summary line go to stderr only, never stdout.
/// * Read-only: no cursor advance, no fragment writes, no auto-`stage`.
pub fn recent(
    repo: &Repo,
    author_hash: Option<&str>,
    args: RecentArgs,
    json_mode: bool,
    quiet: bool,
) -> Result<()> {
    let acting = resolve_acting_committer(repo, author_hash)?;
    let req = atrain_core::recent::RecentRequest {
        limit: args.limit,
        source_kind: args.source,
        since: args.since,
        until: args.until,
        session: args.session,
    };
    let report = atrain_core::recent::run_recent(repo, &acting, &req)?;

    for w in &report.warnings {
        eprintln!("warning: {w}");
    }

    if json_mode {
        // JSONL: one object per message, oldest → newest. No envelope:
        // every stdout line is a message, so pipes and `jq` work directly.
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        for m in &report.messages {
            serde_json::to_writer(&mut out, m)?;
            out.write_all(b"\n")?;
        }
        return Ok(());
    }

    let lines = atrain_core::recent::render_document(&report.messages);
    if !args.no_tui && std::io::stdout().is_terminal() {
        return crate::tui::recent::run_recent_tui(lines).map_err(Error::Io);
    }
    if !args.no_tui {
        eprintln!("note: stdout is not a terminal; printing without the TUI viewer");
    }
    for l in &lines {
        println!("{}", l.text);
    }
    if !quiet {
        eprintln!(
            "{} message(s) shown (candidates before dedup: {} sealed, {} staged, {} unstaged)",
            report.messages.len(),
            report.sealed_candidates,
            report.staged_candidates,
            report.unstaged_candidates
        );
    }
    Ok(())
}

/// Args for `atrain atif export` (built by the dispatch arm from the CLI flags).
pub struct AtifArgs {
    pub limit: u64,
    pub source: Option<String>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub session: Option<String>,
    pub out: Option<std::path::PathBuf>,
    pub format: String,
}

/// `atrain atif export`: export sessions to ATIF v2.0 `trajectories` NDJSON.
/// Output is written to `--out` or stdout as `.atif.jsonl` lines.
/// Warnings and the summary line go to stderr only.
/// Read-only: no cursor advance, no fragment writes, no auto-`stage`.
pub fn atif_export(
    repo: &Repo,
    author_hash: Option<&str>,
    args: AtifArgs,
    quiet: bool,
) -> Result<()> {
    let acting = resolve_acting_committer(repo, author_hash)?;
    let req = atrain_core::atif::AtifRequest {
        limit: args.limit,
        source_kind: args.source,
        since: args.since,
        until: args.until,
        session: args.session,
    };
    let report = atrain_core::atif::run_atif_export(repo, &acting, &req)?;

    for w in &report.warnings {
        eprintln!("warning: {w}");
    }

    if !quiet {
        eprintln!(
            "exported {} session(s) / {} trajectory(s) / {} step(s) to ATIF",
            report.sessions, report.trajectories, report.steps
        );
    }

    // --format atif-tar-zst is accepted by the CLI but not yet implemented;
    // --out file output is accepted but currently writes to stdout.
    // Both are reserved for the .atif.tar.zst packaging path (TODO).
    let _ = (&args.out, &args.format);

    Ok(())
}

/// Generate the commit ↔ conversation mention map (approach M in
/// doc/commit-session-link-research.md): links/messages.jsonl + links/commits.jsonl.
pub fn link_commits(
    repo: &Repo,
    out: Option<&str>,
    quiet: bool,
    json_mode: bool,
) -> Result<(Value, Vec<String>)> {
    let report = atrain_core::links::run(&repo.root, out)?;
    let data = serde_json::to_value(&report)?;
    if !quiet && !json_mode {
        println!(
            "links: {} mentioning message(s), {} commit(s), {} validated mention(s) -> {}",
            report.messages, report.commits, report.mentions, report.out_dir
        );
    }
    // Mirror the fresh maps into `.atrain/query.db` so TUI/CLI refreshes can
    // query them; a missing db is fine (`atrain cache rebuild` recreates it).
    let mut warnings = vec![];
    if let Err(e) = atrain_core::links::rebuild_query_links(&repo.root) {
        warnings.push(format!("query db link mirror skipped: {e}"));
    }
    Ok((data, warnings))
}

pub fn doctor(
    repo: &Repo,
    fix: bool,
    quiet: bool,
    json_mode: bool,
) -> Result<(Value, Vec<String>)> {
    let report = atrain_core::doctor::run(repo, fix)?;
    let warnings = report.warnings.clone();
    let data = serde_json::to_value(&report)?;
    if !quiet && !json_mode {
        for c in &report.checks {
            println!(
                "[{}] {}: {}",
                if c.ok { "ok" } else { "FAIL" },
                c.name,
                c.detail
            );
        }
        for w in &report.warnings {
            eprintln!("warning: {w}");
        }
        println!(
            "{}",
            if report.ok {
                "doctor: all checks passed"
            } else {
                "doctor: checks failed"
            }
        );
    }
    Ok((data, warnings))
}

pub fn verify(repo: &Repo, quiet: bool, json_mode: bool) -> Result<Value> {
    let index = catalog::read_entries::<ShardIndexEntry>(&repo.index_path())?;
    let sessions = catalog::read_entries::<SessionCatalogEntry>(&repo.sessions_path())?;
    let mut warnings = Vec::new();
    let mut verified = 0;

    let mut index = catalog::dedupe_index(index)?;
    index.sort_by(|a, b| a.shard_id.cmp(&b.shard_id));

    // On a TTY show a single self-updating progress line; when piped, keep
    // the per-shard `[ok]` log lines instead.
    let mut progress = crate::progress::stderr_progress(quiet, json_mode);
    let total = index.len() as u64;
    for (idx, entry) in index.iter().enumerate() {
        let path = repo.root.join(&entry.path);
        if !path.is_file() {
            if let Some(p) = progress.as_mut() {
                p.finish();
            }
            return Err(Error::Integrity(format!(
                "indexed shard missing on disk: {}",
                entry.path
            )));
        }
        if let Some(p) = progress.as_mut() {
            p.render(&atrain_core::progress::Progress {
                op: "verify",
                item: entry.shard_id.clone(),
                done: idx as u64 + 1,
                total: Some(total),
            });
        }
        archive::verify_shard_file(
            repo,
            &path,
            Some(&entry.file_sha256),
            Some(&entry.logical_sha256),
        )
        .map_err(|e| {
            if let Some(p) = progress.as_mut() {
                p.finish();
            }
            Error::Integrity(format!("{}: {e}", entry.path))
        })?;
        verified += 1;
        // Only log per-shard lines when there is no live progress line.
        if progress.is_none() && !quiet && !json_mode {
            println!("[ok] {} ({} sessions)", entry.shard_id, entry.session_count);
        }
    }
    if let Some(p) = progress.as_mut() {
        p.finish();
    }

    // Catalog consistency: every session line resolves to an indexed shard.
    for s in &sessions {
        if !index.iter().any(|i| i.shard_id == s.shard_id) {
            return Err(Error::Integrity(format!(
                "session {} points at shard {} which is not in the index",
                s.session_id, s.shard_id
            )));
        }
    }

    // Orphan shards on disk (warning, not failure).
    if repo.shard_dir().is_dir() {
        let on_disk = count_zst(&repo.shard_dir())?;
        if on_disk as u64 > index.len() as u64 {
            warnings.push(format!(
                "{} shard file(s) on disk are not in the index",
                on_disk as u64 - index.len() as u64
            ));
        }
    }

    if !quiet && !json_mode {
        println!(
            "verified {verified} shard(s) and {} session catalog line(s)",
            sessions.len()
        );
    }
    Ok(json!({
        "shards_verified": verified,
        "session_lines": sessions.len(),
        "warnings": warnings,
    }))
}

pub fn query_rebuild(repo: &Repo, quiet: bool, json_mode: bool) -> Result<Value> {
    let mut progress = crate::progress::stderr_progress(quiet, json_mode);
    let stats = QueryDb::rebuild_with_progress(
        repo,
        progress.as_mut().map(|p| p as &mut dyn ProgressSink),
    )?;
    if let Some(p) = progress.as_mut() {
        p.finish();
    }
    // The query db is the only home of the link tables; refresh them from
    // the committed JSONL maps while we are here.
    let links = atrain_core::links::rebuild_query_links(&repo.root)?;
    if !quiet && !json_mode {
        println!(
            "rebuilt query db: {} shard(s), {} sessions, {} messages, {} parts, {} link commit(s), {} link message(s)",
            stats.shards_applied, stats.sessions, stats.messages, stats.parts, links.0, links.1
        );
    }
    Ok(json!({
        "shards_applied": stats.shards_applied,
        "sessions": stats.sessions,
        "messages": stats.messages,
        "parts": stats.parts,
        "links_commits": links.0,
        "links_messages": links.1,
    }))
}

/// P4-2 filter/sort/pagination args for `atrain ls`.
pub struct LsArgs {
    pub limit: u64,
    pub offset: u64,
    pub source: Option<String>,
    pub project: Option<String>,
    pub model: Option<String>,
    pub since: Option<i64>,
    pub until: Option<i64>,
    pub title: Option<String>,
    pub sort: String,
}

/// Ensure the query DB exists and is materialized; returns a connection.
fn query_conn(repo: &Repo) -> Result<atrain_core::query::QueryConnection> {
    QueryDb::connect(repo)
}

pub fn ls(repo: &Repo, args: LsArgs, json_mode: bool) -> Result<Value> {
    use atrain_core::listing::{self, ListRequest, SessionFilter, SortOrder};

    let sort = SortOrder::parse(&args.sort)?;
    let filter = SessionFilter {
        source_kind: args.source,
        project_id: args.project,
        model_id: args.model,
        model_provider: None,
        author: None,
        since: args.since,
        until: args.until,
        title_contains: args.title,
        has_messages: None,
    };
    let conn = query_conn(repo)?;
    let rows = listing::list_sessions(
        &conn,
        &ListRequest {
            filter,
            sort,
            limit: args.limit,
            offset: args.offset,
        },
    )?;

    if json_mode {
        return Ok(json!({ "sessions": rows, "shown": rows.len() }));
    }
    if rows.is_empty() {
        println!("no sessions match the given filters");
        return Ok(json!({ "shown": 0 }));
    }
    println!(
        "{:<38} {:<20} {:<10} {:<18} {:>5} TITLE",
        "SESSION", "STARTED", "SOURCE", "MODEL", "MSGS"
    );
    for r in &rows {
        println!(
            "{:<38} {:<20} {:<10} {:<18} {:>5} {}",
            r.session_id,
            epoch_ms_to_rfc3339(r.started_at).unwrap_or_else(|_| "?".into()),
            r.source_kind,
            r.model_id.as_deref().unwrap_or("-"),
            r.message_count,
            r.title.as_deref().unwrap_or("-"),
        );
    }
    Ok(json!({ "shown": rows.len() }))
}

/// P4-2/P4-1 search args for `atrain search`.
pub struct SearchArgs {
    pub query: String,
    pub limit: u64,
    pub offset: u64,
    pub source: Option<String>,
    pub session: Option<String>,
    pub role: Option<String>,
    pub kind: Option<String>,
}

pub fn search(repo: &Repo, args: SearchArgs, json_mode: bool) -> Result<Value> {
    use atrain_core::search::{SearchRequest, search as run_search};

    let conn = query_conn(repo)?;
    let req = SearchRequest {
        agent: None,
        project: None,
        provider: None,
        author: None,
        query: args.query,
        source_kind: args.source,
        session_id: args.session,
        role: args.role,
        kind: args.kind,
        since: None,
        until: None,
        limit: Some(args.limit),
        offset: Some(args.offset),
    };
    let hits = run_search(&conn, &req)?;

    if json_mode {
        return Ok(json!({ "hits": hits, "shown": hits.len() }));
    }
    if hits.is_empty() {
        println!("no hits");
        return Ok(json!({ "shown": 0 }));
    }
    for h in &hits {
        let ts = h
            .timestamp
            .and_then(|t| epoch_ms_to_rfc3339(t).ok())
            .unwrap_or_else(|| "?".into());
        println!(
            "{}  [{}] {}  {}",
            ts,
            h.source_kind.as_deref().unwrap_or("-"),
            h.session_id,
            h.snippet.replace('\n', " ")
        );
    }
    Ok(json!({ "shown": hits.len() }))
}

pub fn show(repo: &Repo, session: &str, format: &str, json_mode: bool) -> Result<Value> {
    let sessions = catalog::read_entries::<SessionCatalogEntry>(&repo.sessions_path())?;
    let matches: Vec<&SessionCatalogEntry> = sessions
        .iter()
        .filter(|s| s.session_id.starts_with(session))
        .collect();
    match matches.len() {
        0 => return Err(Error::Integrity(format!("no session matches {session}"))),
        1 => {}
        n => {
            return Err(Error::Integrity(format!(
                "{n} sessions match {session}; be more specific"
            )));
        }
    }
    let entry = matches[0];
    let index = catalog::read_entries::<ShardIndexEntry>(&repo.index_path())?;
    let shard = catalog::find_session_shard(&sessions, &index, &entry.session_id)?;
    let path = repo.root.join(&shard.path);
    let records = archive::stream_session_from_shard(repo, &path, &entry.session_id)?;

    if json_mode {
        // `--json` owns stdout: hand the records back to the envelope.
        return Ok(json!({
            "session_id": entry.session_id,
            "shard": shard.path,
            "records": records,
        }));
    }

    match format {
        "jsonl" => {
            for r in &records {
                println!("{}", atrain_core::canonical::canonical_line(r)?);
            }
        }
        "json" => {
            println!("{}", serde_json::to_string_pretty(&records)?);
        }
        "text" => {
            for r in &records {
                match r {
                    Record::Session(s) => {
                        println!(
                            "session {} | {} | started {} | {} / {}",
                            s.id,
                            s.title.as_deref().unwrap_or("-"),
                            epoch_ms_to_rfc3339(s.started_at).unwrap_or_else(|_| "?".into()),
                            s.model_provider.as_deref().unwrap_or("-"),
                            s.model_id.as_deref().unwrap_or("-"),
                        );
                    }
                    Record::Message(m) => {
                        println!(
                            "  [{}] {:<11} {}",
                            m.seq,
                            m.role,
                            epoch_ms_to_rfc3339(m.timestamp).unwrap_or_else(|_| "?".into()),
                        );
                    }
                    Record::Part(p) => {
                        let preview = p.text.as_deref().unwrap_or("");
                        let preview: String = preview.chars().take(100).collect();
                        let extra = match (&p.tool_name, &p.tool_call_id) {
                            (Some(name), Some(id)) => format!(" {name} ({id})"),
                            (Some(name), None) => format!(" {name}"),
                            _ => String::new(),
                        };
                        println!(
                            "      {}: {}{}{}",
                            p.kind.as_str(),
                            preview,
                            extra,
                            if p.is_error == Some(true) {
                                " [ERROR]"
                            } else {
                                ""
                            },
                        );
                    }
                    other => println!(
                        "  {}: {}",
                        other.record_type(),
                        other.session_id().unwrap_or("-")
                    ),
                }
            }
        }
        other => return Err(Error::Config(format!("unknown show format: {other}"))),
    }
    Ok(Value::Null)
}

fn count_zst(dir: &Path) -> Result<u64> {
    let mut n = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "zst") {
                n += 1;
            }
        }
    }
    Ok(n as u64)
}

pub fn stats(repo: &Repo, json_mode: bool) -> Result<Value> {
    let snap = atrain_core::status::stats_snapshot(repo)?;
    let data = serde_json::to_value(&snap)?;
    if !json_mode {
        println!("shards: {}", snap.shards);
        println!("sessions: {}", snap.sessions);
        println!("records: {}", snap.records);
        println!("uncompressed: {}", human_bytes(snap.uncompressed_bytes));
        println!(
            "compressed: {} ({:.1}x)",
            human_bytes(snap.compressed_bytes),
            snap.compression_ratio
        );
        if snap.media_bytes > 0 {
            println!("media: {}", human_bytes(snap.media_bytes));
        }
        println!("projected LFS: {}", human_bytes(snap.projected_lfs_bytes));
    }
    Ok(data)
}

pub struct ExportArgs {
    pub session: Option<String>,
    pub format: String,
    pub canonical: bool,
    pub out: Option<PathBuf>,
    pub source: Option<String>,
    pub model: Option<String>,
    pub max_sessions: u64,
}

pub fn git_commit_cmd(repo: &Repo, message: Option<&str>, json_mode: bool) -> Result<Value> {
    let report = atrain_core::git::git_commit_cmd(repo, message)?;
    let data = serde_json::to_value(&report)?;
    if !json_mode {
        if report.committed {
            let short: String = report.commit.chars().take(8).collect();
            println!("committed {short} ({} file(s))", report.staged.len());
            for f in &report.staged {
                println!("  {f}");
            }
        } else {
            println!("nothing to commit (no pending archive changes)");
        }
    }
    Ok(data)
}

/// Install atrain-managed git hooks (idempotent; never clobbers user hooks).
pub fn git_hook_install(repo: &Repo, json_mode: bool) -> Result<Value> {
    let report = atrain_core::git::install_hooks(repo)?;
    let data = serde_json::to_value(&report)?;
    if !json_mode {
        if report.installed.is_empty() {
            println!("hooks already installed");
        } else {
            println!("installed hooks: {}", report.installed.join(", "));
        }
    }
    Ok(data)
}

pub fn repair(repo: &Repo, json_mode: bool) -> Result<Value> {
    let report = atrain_core::repair::repair(repo)?;
    let data = serde_json::to_value(&report)?;
    if !json_mode {
        if report.removed.is_empty() {
            println!("repair: nothing to do ({} shard(s) verified)", report.kept);
        } else {
            println!(
                "repair: removed {} shard(s), kept {}; {} session(s) removed",
                report.removed.len(),
                report.kept,
                report.sessions_removed
            );
            for id in &report.removed {
                println!("  removed {id}");
            }
        }
        println!(
            "query db rebuilt from {} shard(s)",
            report.query_shards_rebuilt
        );
    }
    Ok(data)
}

pub fn git_hook_uninstall(repo: &Repo, json_mode: bool) -> Result<Value> {
    let report = atrain_core::git::uninstall_hooks(repo)?;
    let data = serde_json::to_value(&report)?;
    if !json_mode {
        if report.removed.is_empty() {
            println!("no atrain hooks to remove");
        } else {
            println!("removed hooks: {}", report.removed.join(", "));
        }
    }
    Ok(data)
}

/// Preflight before mutating git operations. Returns the report (with
/// `ok: false`) even when checks fail so JSON callers can inspect details.
/// In human mode, exits non-zero when any check fails.
pub fn git_check(repo: &Repo, json_mode: bool) -> Result<Value> {
    let report = atrain_core::git::git_check(repo)?;
    let data = serde_json::to_value(&report)?;
    if !json_mode {
        for c in &report.checks {
            println!(
                "[{}] {}: {}",
                if c.ok { "ok" } else { "FAIL" },
                c.name,
                c.detail
            );
        }
        if report.ok {
            println!("preflight: all checks passed");
        } else {
            println!("preflight: checks failed");
            return Err(Error::Git("preflight checks failed".into()));
        }
    }
    Ok(data)
}

pub fn export(repo: &Repo, args: ExportArgs, quiet: bool, json_mode: bool) -> Result<Value> {
    use atrain_core::export::{
        ExportFormat, render, resolve_session, session_records, write_export,
    };

    let format = ExportFormat::parse(&args.format)?;

    // Resolve the session set: one by prefix, or a filtered listing.
    let session_ids: Vec<String> = match &args.session {
        Some(prefix) => vec![resolve_session(repo, prefix)?.session_id],
        None => {
            use atrain_core::listing::{self, ListRequest, SessionFilter};
            let conn = query_conn(repo)?;
            let rows = listing::list_sessions(
                &conn,
                &ListRequest {
                    filter: SessionFilter {
                        source_kind: args.source.clone(),
                        model_id: args.model.clone(),
                        ..Default::default()
                    },
                    sort: atrain_core::listing::SortOrder::StartedDesc,
                    limit: args.max_sessions,
                    offset: 0,
                },
            )?;
            rows.into_iter().map(|r| r.session_id).collect()
        }
    };
    if session_ids.is_empty() {
        return Err(Error::Config("no sessions match the export filters".into()));
    }

    let mut chunks: Vec<String> = Vec::new();
    for id in &session_ids {
        let records = session_records(repo, id)?;
        chunks.push(render(&records, format, args.canonical)?);
    }
    let content = chunks.join(if args.canonical || format == ExportFormat::Jsonl {
        ""
    } else {
        "
"
    });

    match &args.out {
        Some(path) => {
            write_export(path, &content)?;
            if !quiet && !json_mode {
                println!(
                    "exported {} session(s) to {}",
                    session_ids.len(),
                    path.display()
                );
            }
        }
        None => {
            if json_mode {
                // `--json` owns stdout: return content in the envelope.
                return Ok(json!({
                    "sessions": session_ids.len(),
                    "format": if args.canonical { "canonical" } else { format.extension() },
                    "content": content,
                }));
            }
            print!("{content}");
        }
    }
    Ok(json!({
        "sessions": session_ids.len(),
        "format": if args.canonical { "canonical" } else { format.extension() },
        "bytes": content.len(),
    }))
}

/// P4-6: structural diff between two sessions.
pub fn diff(repo: &Repo, a: &str, b: &str, json_mode: bool) -> Result<Value> {
    use atrain_core::diff::{diff_json, diff_sessions, diff_text};
    use atrain_core::export::{resolve_session, session_records};

    let ea = resolve_session(repo, a)?;
    let eb = resolve_session(repo, b)?;
    if ea.session_id == eb.session_id {
        return Err(Error::Config("cannot diff a session with itself".into()));
    }
    let ra = session_records(repo, &ea.session_id)?;
    let rb = session_records(repo, &eb.session_id)?;
    let diffs = diff_sessions(&ra, &rb)?;

    if json_mode {
        let mut out = diff_json(&diffs);
        out["a"] = json!(ea.session_id);
        out["b"] = json!(eb.session_id);
        return Ok(out);
    }
    println!("diff {} -> {}", ea.session_id, eb.session_id);
    print!("{}", diff_text(&diffs));
    Ok(json!({
        "a": ea.session_id,
        "b": eb.session_id,
        "turns": diffs.len(),
    }))
}

/// P4-5: append a tag or note to a session.
pub fn annotate(
    repo: &Repo,
    session: &str,
    tag: Option<&str>,
    note: Option<&str>,
    quiet: bool,
    json_mode: bool,
) -> Result<Value> {
    let entry = atrain_core::export::resolve_session(repo, session)?;
    let annotation = match (tag, note) {
        (Some(t), None) => atrain_core::annotations::tag(repo, &entry.session_id, t)?,
        (None, Some(n)) => atrain_core::annotations::note(repo, &entry.session_id, n)?,
        _ => return Err(Error::Config("provide --tag or --note".into())),
    };
    // Materialize into the query DB when it exists.
    if repo.query_db_path().exists() {
        let conn = QueryDb::connect(repo)?;
        atrain_core::annotations::sync(repo, &conn)?;
    }
    if !quiet && !json_mode {
        println!(
            "added {} {} to {}",
            annotation.kind, annotation.value, entry.session_id
        );
    }
    Ok(json!(annotation))
}

/// P4-5: list annotations with optional filters.
pub fn annotations_list(
    repo: &Repo,
    session: Option<&str>,
    kind: Option<&str>,
    value: Option<&str>,
    json_mode: bool,
) -> Result<Value> {
    // Read the catalog directly so listings work without a query DB.
    let mut items = atrain_core::annotations::load(repo)?;
    if let Some(sid) = session {
        items.retain(|a| a.session_id == sid);
    }
    if let Some(k) = kind {
        items.retain(|a| a.kind == k);
    }
    if let Some(v) = value {
        items.retain(|a| a.value == v);
    }
    if !json_mode {
        if items.is_empty() {
            println!("no annotations");
        }
        for a in &items {
            println!("[{}] {} — {}", a.kind, a.session_id, a.value);
        }
    }
    Ok(json!({ "annotations": items, "shown": items.len() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_urls_become_browsable_links() {
        assert_eq!(
            normalize_remote_url("git@github.com:liyu1981/suwu-dev.git"),
            "https://github.com/liyu1981/suwu-dev"
        );
        assert_eq!(
            normalize_remote_url("https://github.com/atrain/atrain.git"),
            "https://github.com/atrain/atrain"
        );
        assert_eq!(
            normalize_remote_url("https://example.com/x"),
            "https://example.com/x"
        );
    }

    #[test]
    fn repo_names_come_from_remote_urls() {
        assert_eq!(
            repo_name_from_url("https://github.com/liyu1981/suwu"),
            Some("suwu".into())
        );
        // An unnormalised scp-style URL still yields the repository name.
        assert_eq!(
            repo_name_from_url("git@github.com:liyu1981/suwu.git"),
            Some("suwu".into())
        );
        // A bare host:repo with no path is not a project name.
        assert_eq!(repo_name_from_url("git@host:repo"), None);
        assert_eq!(repo_name_from_url(""), None);
    }

    #[test]
    fn manifest_strings_survive_quotes_and_newlines() {
        assert_eq!(toml_string("plain"), "\"plain\"");
        assert_eq!(toml_string("say \"hi\"\nnext"), "\"say \\\"hi\\\"\\nnext\"");
        assert_eq!(toml_string(""), "\"\"");
    }
}
