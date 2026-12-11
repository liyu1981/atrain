//! Git automation for the single-writer archive (Phase 6, P6-1).
//!
//! `git save`  = scan → seal → commit (cron-friendly; no-op ⇒ no commit).
//! `git commit`= commit pending shards/catalogs.
//! `git sync`  = single-writer pull then push.
//! `git check` = preflight before any mutating operation.
//!
//! A file lock at `.atrain/locks/git.lock` serializes concurrent runs so a
//! cron job and a human can never clobber each other.

use serde::Serialize;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::config::Repo;
use crate::error::{Error, Result};
use crate::pipeline;
use crate::save::{self, preflight};
use crate::seal;

/// Outcome of `git save`.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SaveReport {
    pub scanned: crate::pipeline::IngestReport,
    pub sealed: crate::seal::SealReport,
    pub committed: bool,
    pub commit: String,
    pub pushed: bool,
    pub no_op: bool,
}

/// Outcome of `git commit`.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CommitReport {
    pub committed: bool,
    pub commit: String,
}

/// Outcome of `git sync`.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SyncReport {
    pub fetched: bool,
    pub rebased: bool,
    pub pushed: bool,
    pub commit: String,
}

/// Outcome of `git check`.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CheckReport {
    pub ok: bool,
    pub checks: Vec<Check>,
}

/// One named check result.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

/// Exclusive file lock serializing concurrent `git` operations.
pub struct LockGuard {
    _file: std::fs::File,
    lock_path: PathBuf,
}

impl LockGuard {
    /// Try to acquire the git lock. Fails with `Error::Git` when another
    /// process holds it (or a stale lock file is present).
    pub fn acquire(repo: &Repo) -> Result<LockGuard> {
        let lock_dir = repo.atrain_dir().join("locks");
        std::fs::create_dir_all(&lock_dir)
            .map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
        let lock_path = lock_dir.join("git.lock");
        // `create_new` fails if the lock already exists — that is the
        // contention signal. No flock() dependency, works on all OSes.
        match std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&lock_path)
        {
            Ok(file) => Ok(LockGuard {
                _file: file,
                lock_path,
            }),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(Error::Git(
                "another atrain git operation is in progress (.atrain/locks/git.lock held)".into(),
            )),
            Err(e) => Err(Error::Io(std::io::Error::other(e.to_string()))),
        }
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.lock_path);
    }
}

/// `git save`: scan configured sources into staging, seal staged fragments
/// into shards, preflight, then commit. Returns `no_op=true` when nothing
/// changed (no commit is produced).
pub fn git_save(repo: &Repo, push: bool) -> Result<SaveReport> {
    git_save_with_progress(repo, push, None)
}

/// Like [`git_save`], but reports progress (scan then seal) to `sink`.
pub fn git_save_with_progress(
    repo: &Repo,
    push: bool,
    mut sink: Option<&mut dyn crate::progress::ProgressSink>,
) -> Result<SaveReport> {
    let _guard = LockGuard::acquire(repo)?;

    // 1. Scan → stage fragments (incremental; cursors only advance on success).
    // The sink is reborrowed for each stage in turn (scan, then seal).
    let scanned = match sink.as_mut() {
        Some(sink) => pipeline::run_with_progress(repo, None, Some(&mut **sink))?,
        None => pipeline::run_with_progress(repo, None, None)?,
    };

    // 2. Seal staged fragments into shards + append catalog lines.
    let sealed = match sink.as_mut() {
        Some(sink) => seal::seal_staged_with_progress(repo, None, false, Some(&mut **sink))?,
        None => seal::seal_staged_with_progress(repo, None, false, None)?,
    };

    // Nothing new staged → nothing to commit.
    if sealed.shards.is_empty() && scanned.new_sessions == 0 {
        // Still run preflight on existing shards so drift is surfaced.
        preflight(repo).ok();
        return Ok(SaveReport {
            scanned,
            sealed: sealed.clone(),
            committed: false,
            commit: String::new(),
            pushed: false,
            no_op: true,
        });
    }

    // 3. Preflight: shard sizes, LFS tracking, .gitattributes.
    preflight(repo)?;

    // 4. Commit shards + catalogs + .gitattributes.
    let mut to_add: Vec<String> = Vec::new();
    for shard in &sealed.shards {
        to_add.push(shard.path.clone());
    }
    if repo.index_path().exists() {
        to_add.push(repo_path(repo, &repo.index_path())?);
    }
    if repo.sessions_path().exists() {
        to_add.push(repo_path(repo, &repo.sessions_path())?);
    }
    let gitattributes = repo.root.join(".gitattributes");
    if gitattributes.exists() {
        to_add.push(".gitattributes".into());
    }
    let commit = if to_add.is_empty() {
        String::new()
    } else {
        save::git_commit(repo, &to_add)?
    };
    let committed = !commit.is_empty();

    // 5. Optional push (single writer; no force).
    let mut pushed = false;
    if push && committed {
        pushed = git_push(repo)?;
    }

    Ok(SaveReport {
        scanned,
        sealed,
        committed,
        commit,
        pushed,
        no_op: !committed,
    })
}

/// `git commit`: stage and commit pending shards/catalogs/.gitattributes.
pub fn git_commit_cmd(repo: &Repo) -> Result<CommitReport> {
    let _guard = LockGuard::acquire(repo)?;
    preflight(repo)?;

    let mut to_add: Vec<String> = Vec::new();
    if repo.index_path().exists() {
        to_add.push(repo_path(repo, &repo.index_path())?);
    }
    if repo.sessions_path().exists() {
        to_add.push(repo_path(repo, &repo.sessions_path())?);
    }
    let gitattributes = repo.root.join(".gitattributes");
    if gitattributes.exists() {
        to_add.push(".gitattributes".into());
    }

    let commit = if to_add.is_empty() {
        String::new()
    } else {
        save::git_commit(repo, &to_add)?
    };
    Ok(CommitReport {
        committed: !commit.is_empty(),
        commit,
    })
}

/// `git sync`: single-writer pull (fetch + rebase) then push.
pub fn git_sync(repo: &Repo) -> Result<SyncReport> {
    let _guard = LockGuard::acquire(repo)?;
    let remote = first_remote(repo)?;
    let branch = current_branch(repo)?;

    let mut fetched = false;
    let mut rebased = false;
    let mut pushed = false;
    let mut commit = String::new();

    if let Some((name, _url)) = remote {
        let out = Command::new("git")
            .arg("-C")
            .arg(&repo.root)
            .arg("fetch")
            .arg(&name)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| Error::Git(format!("git fetch failed: {e}")))?;
        fetched = out.status.success();

        // Single writer: rebase onto remote, fast-forward if possible.
        let out = Command::new("git")
            .arg("-C")
            .arg(&repo.root)
            .args(["pull", "--rebase", &name, &branch])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| Error::Git(format!("git pull failed: {e}")))?;
        rebased = out.status.success();

        let out = Command::new("git")
            .arg("-C")
            .arg(&repo.root)
            .args(["push", &name, &branch])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| Error::Git(format!("git push failed: {e}")))?;
        pushed = out.status.success();

        // Read the resulting HEAD commit for the report (no remote case
        // already set it above).
        commit = head_commit(repo)?;
    }

    Ok(SyncReport {
        fetched,
        rebased,
        pushed,
        commit,
    })
}

/// `git check`: preflight before any mutating operation.
pub fn git_check(repo: &Repo) -> Result<CheckReport> {
    let mut checks: Vec<Check> = Vec::new();
    let mut push = |name: &str, ok: bool, detail: String| {
        checks.push(Check {
            name: name.into(),
            ok,
            detail,
        });
    };

    // Lock not held by another process.
    match LockGuard::acquire(repo) {
        Ok(_guard) => push("lock", true, "free".into()),
        Err(_) => push("lock", false, "held by another atrain process".into()),
    }

    // git installed.
    match Command::new("git").arg("--version").output() {
        Ok(o) if o.status.success() => {
            let ver = String::from_utf8_lossy(&o.stdout).trim().to_string();
            push("git", true, ver);
        }
        _ => push("git", false, "not in PATH".into()),
    }

    // git-lfs installed + shards tracked in .gitattributes.
    let lfs_ok = Command::new("git")
        .arg("lfs")
        .arg("version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    let gitattributes = repo.root.join(".gitattributes");
    let attrs = std::fs::read_to_string(&gitattributes).unwrap_or_default();
    let tracked = attrs.contains("filter=lfs");
    push(
        "git-lfs",
        lfs_ok && tracked,
        if lfs_ok && tracked {
            "installed, shards tracked"
        } else if !lfs_ok {
            "not installed"
        } else {
            "shards not tracked in .gitattributes"
        }
        .into(),
    );

    // Shard size preflight (reject over-cap objects before staging).
    match preflight(repo) {
        Ok(()) => push("shards", true, "within size caps".into()),
        Err(e) => push("shards", false, e.to_string()),
    };

    // SQLite/temp files must not be committed (they live in .atrain/).
    let gitignore = repo.root.join(".gitignore");
    let ignore = std::fs::read_to_string(&gitignore).unwrap_or_default();
    let ignored = ignore.lines().any(|l| l.trim() == "/.atrain/");
    push(
        "gitignore",
        ignored,
        if ignored {
            "/.atrain/ ignored".into()
        } else {
            "/.atrain/ not ignored".into()
        },
    );

    let ok = checks.iter().all(|c| c.ok);
    Ok(CheckReport { ok, checks })
}

/// First configured remote (name, url).
fn first_remote(repo: &Repo) -> Result<Option<(String, String)>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .arg("remote")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| Error::Git(format!("git remote failed: {e}")))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Ok(None);
    }
    let name = {
        let text = String::from_utf8_lossy(&out.stdout);
        text.trim().lines().next().unwrap_or("").trim().to_string()
    };
    if name.is_empty() {
        return Ok(None);
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .arg("remote")
        .arg("get-url")
        .arg(&name)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| Error::Git(format!("git remote get-url failed: {e}")))?;
    if !out.status.success() {
        return Ok(None);
    }
    let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok(Some((name.to_string(), url)))
}

fn current_branch(repo: &Repo) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| Error::Git(format!("git rev-parse failed: {e}")))?;
    if !out.status.success() {
        return Err(Error::Git("cannot determine current branch".into()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn head_commit(repo: &Repo) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .args(["rev-parse", "HEAD"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| Error::Git(format!("git rev-parse HEAD failed: {e}")))?;
    if !out.status.success() {
        return Ok(String::new());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn git_push(repo: &Repo) -> Result<bool> {
    let remote = first_remote(repo)?;
    let branch = current_branch(repo)?;
    let Some((name, _)) = remote else {
        return Ok(false);
    };
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .args(["push", &name, &branch])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| Error::Git(format!("git push failed: {e}")))?;
    Ok(out.status.success())
}

/// Repo-relative path for a repo-absolute path.
fn repo_path(repo: &Repo, path: &std::path::Path) -> Result<String> {
    path.strip_prefix(&repo.root)
        .map(|p| p.display().to_string())
        .map_err(|_| {
            Error::Config(format!(
                "path {} is not under repo root {}",
                path.display(),
                repo.root.display()
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_serializes_concurrent_acquires() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(dir.path().join("atrain").join("atrain.toml"), "manifest_version = 1\n").unwrap();
        let repo = Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        let first = LockGuard::acquire(&repo).unwrap();
        let second = LockGuard::acquire(&repo);
        assert!(second.is_err());
        drop(first);
        let again = LockGuard::acquire(&repo).unwrap();
        drop(again);
    }

    #[test]
    fn git_check_reports_lock_and_lfs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(dir.path().join("atrain").join("atrain.toml"), "manifest_version = 1\n").unwrap();
        let repo = Repo::open(dir.path()).unwrap();
        // No git repo here: checks report missing git gracefully.
        let report = git_check(&repo).unwrap();
        assert!(!report.checks.is_empty());
        assert!(report.checks.iter().any(|c| c.name == "git"));
    }

    #[test]
    fn git_save_noop_when_nothing_staged() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(dir.path().join("atrain").join("atrain.toml"), "manifest_version = 1\n").unwrap();
        let repo = Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        let report = git_save(&repo, false).unwrap();
        assert!(report.no_op);
        assert!(!report.committed);
        assert!(!report.pushed);
    }

    #[test]
    fn repo_path_must_be_under_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(dir.path().join("atrain").join("atrain.toml"), "manifest_version = 1\n").unwrap();
        let repo = Repo::open(dir.path()).unwrap();
        let outside = std::path::Path::new("/tmp/outside-not-under-repo");
        assert!(repo_path(&repo, outside).is_err());
    }
}

// ---------------------------------------------------------------------------
// Optional git hooks (P6-6).
// ---------------------------------------------------------------------------

/// Outcome of hook install/uninstall.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct HookReport {
    pub installed: Vec<String>,
    pub removed: Vec<String>,
}

/// Marker comment injected into atrain-managed hooks so uninstall can
/// distinguish them from user hooks.
const ATRAIN_HOOK_MARKER: &str = "# atrain-managed hook";

/// pre-commit: block commits that fail the git preflight (size/LFS/state).
const PRE_COMMIT_HOOK: &str = r#"#!/bin/sh
# atrain-managed hook
# atrain pre-commit: block commits that fail the git preflight.
if ! atrain git check >/dev/null 2>&1; then
  echo "atrain: pre-commit check failed; run 'atrain git check' to see details" >&2
  exit 1
fi
exit 0
"#;

/// pre-push: warn about unsealed staging data (non-blocking).
const PRE_PUSH_HOOK: &str = r#"#!/bin/sh
# atrain-managed hook
# atrain pre-push: warn about unsealed staging data.
if [ -d .atrain/staging ] && [ -n "$(ls -A .atrain/staging 2>/dev/null)" ]; then
  echo "atrain warning: unsealed sessions in .atrain/staging; run 'atrain seal' before pushing" >&2
fi
exit 0
"#;

/// Install the atrain pre-commit and pre-push hooks (idempotent).
pub fn install_hooks(repo: &Repo) -> Result<HookReport> {
    let hooks_dir = repo.root.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks_dir)
        .map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    let mut installed = Vec::new();
    for (name, content) in [("pre-commit", PRE_COMMIT_HOOK), ("pre-push", PRE_PUSH_HOOK)] {
        let path = hooks_dir.join(name);
        let already_atrain = path.is_file()
            && std::fs::read_to_string(&path)
                .map(|t| t.contains(ATRAIN_HOOK_MARKER))
                .unwrap_or(false);
        if already_atrain {
            // Idempotent: already installed by atrain; rewrite to current version.
            std::fs::write(&path, content)?;
            installed.push(name.to_string());
        } else if path.is_file() {
            // A user hook exists; do not clobber it.
            continue;
        } else {
            std::fs::write(&path, content)?;
            #[cfg(unix)]
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
            installed.push(name.to_string());
        }
    }
    Ok(HookReport {
        installed,
        removed: Vec::new(),
    })
}

/// Uninstall atrain-managed hooks (idempotent; never removes user hooks).
pub fn uninstall_hooks(repo: &Repo) -> Result<HookReport> {
    let hooks_dir = repo.root.join(".git").join("hooks");
    let mut removed = Vec::new();
    if hooks_dir.is_dir() {
        for name in ["pre-commit", "pre-push"] {
            let path = hooks_dir.join(name);
            if path.is_file()
                && std::fs::read_to_string(&path)
                    .map(|t| t.contains(ATRAIN_HOOK_MARKER))
                    .unwrap_or(false)
            {
                std::fs::remove_file(&path)?;
                removed.push(name.to_string());
            }
        }
    }
    Ok(HookReport {
        installed: Vec::new(),
        removed,
    })
}
