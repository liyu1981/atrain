//! Git automation for the single-writer archive (Phase 6, P6-1).
//!
//! `atrain commit` = the LFS-aware archive commit: stages pending archive
//! data (shards, catalogs, manifest, media, `.gitattributes`, and
//! `.gitignore` while its pending change is atrain's own), commits with
//! `-m` or the git editor.
//! Pull and push are plain git commands and are deliberately not wrapped.
//! Staging and sealing stay separate, explicit commands (`atrain stage`,
//! `atrain seal`); the archive loop composes them:
//! `atrain stage && atrain seal && atrain commit && git push`.
//! `atrain git check` = preflight before any mutating operation.
//!
//! A file lock at `.atrain/locks/git.lock` serializes concurrent runs so a
//! cron job and a human can never clobber each other.

use serde::Serialize;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::config::Repo;
use crate::error::{Error, Result};
use crate::save::preflight;

/// Outcome of `git commit`.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct CommitReport {
    pub committed: bool,
    /// HEAD commit OID (empty when nothing was committed).
    pub commit: String,
    /// Repo-relative paths handed to `git add` (empty on a no-op).
    pub staged: Vec<String>,
    /// Whether git-lfs repo configuration was (re)installed by this run.
    pub lfs_installed: bool,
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

/// `atrain commit`: the LFS-aware archive commit. Ensures git-lfs is configured
/// for this repo, runs preflight, stages pending archive data (shards +
/// catalogs + manifest + media + `.gitattributes`, and `.gitignore` while
/// its pending change is atrain's own — never a blanket `git add -A`, so
/// unrelated files stay untouched), and commits with `message` or lets git
/// open the editor. Pull/push are plain git commands, not wrapped here.
pub fn git_commit_cmd(repo: &Repo, message: Option<&str>) -> Result<CommitReport> {
    let _guard = LockGuard::acquire(repo)?;

    // A git worktree is required — say so plainly instead of failing later
    // behind an opaque LFS error.
    let inside = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()
        .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "true")
        .unwrap_or(false);
    if !inside {
        return Err(Error::Git(format!(
            "{} is not a git worktree; run `git init` first",
            repo.root.display()
        )));
    }

    // Collect the paths to stage: the shard dir (new, modified and removed
    // shards), the catalogs, the files `atrain init` creates, and
    // .gitattributes.
    let mut to_add: Vec<String> = Vec::new();
    let shard_dir = repo.shard_dir();
    if shard_dir.is_dir() {
        push_staged(&mut to_add, repo_path(repo, &shard_dir)?);
    }
    let mut catalogs = vec![repo.index_path(), repo.sessions_path()];
    if let Ok(path) = repo.annotations_path() {
        catalogs.push(path);
    }
    for path in catalogs {
        if path.exists() {
            push_staged(&mut to_add, repo_path(repo, &path)?);
        }
    }
    // The manifest and the media packs: archive data that only a blanket
    // `git add -A` used to pick up, so a fresh `atrain init` could not be
    // committed with the archive it defines.
    let manifest = repo.manifest_path();
    if manifest.exists() {
        push_staged(&mut to_add, repo_path(repo, &manifest)?);
    }
    let media_dir = repo.media_dir();
    if media_dir.is_dir() {
        push_staged(&mut to_add, repo_path(repo, &media_dir)?);
    }
    // Generated mention maps (atrain links): derived archive artifacts that
    // ship with the archive so viewers can read them without regenerating.
    let links_dir = repo.root.join("atrain").join("links");
    if links_dir.is_dir() {
        push_staged(&mut to_add, repo_path(repo, &links_dir)?);
    }
    let gitattributes = repo.root.join(".gitattributes");
    if gitattributes.exists() {
        push_staged(&mut to_add, ".gitattributes".into());
    }
    // `.gitignore`: `atrain init` appends the `.atrain/` block. Stage it
    // only while every pending change in it is atrain's own, so the commit
    // never sweeps unrelated ignore rules the project edited.
    if gitignore_pending_is_atrain_only(&repo.root) {
        push_staged(&mut to_add, ".gitignore".into());
    }

    // Nothing to stage at all (fresh repo, no archive data yet): no-op.
    if to_add.is_empty() {
        return Ok(CommitReport::default());
    }

    // LFS: install the repo-local filter config and pre-push hook so shards
    // go through the LFS filter on commit and plain `git push` uploads them.
    ensure_lfs(repo)?;

    // Preflight: shard caps, no SQLite/temp files where they could be staged.
    preflight(repo)?;

    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(&repo.root)
        .arg("add")
        .args(&to_add)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = cmd.output()?;
    if !out.status.success() {
        return Err(Error::Git(format!(
            "git add failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }

    // Nothing staged (paths unchanged since the last commit) ⇒ no-op, not
    // an error.
    let staged = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .args(["diff", "--cached", "--quiet"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if staged {
        return Ok(CommitReport {
            committed: false,
            commit: String::new(),
            staged: to_add,
            lfs_installed: true,
        });
    }

    // Commit: with `-m` when a message is given; otherwise inherit the
    // terminal so git can open $EDITOR (the lock is held while editing —
    // fine for a single-writer archive).
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(&repo.root).arg("commit");
    // Marker for the pre-commit hook's `atrain git check`: the lock below is
    // held by *this* commit, so the hook must not read it as contention.
    cmd.env("ATRAIN_GIT_COMMIT", "1");
    if let Some(msg) = message {
        cmd.arg("-m").arg(msg);
        let out = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).output()?;
        if !out.status.success() {
            return Err(Error::Git(format!(
                "git commit failed: {}",
                String::from_utf8_lossy(&out.stderr)
            )));
        }
    } else {
        let status = cmd.status()?;
        if !status.success() {
            return Err(Error::Git(
                "git commit failed (editor exited non-zero)".into(),
            ));
        }
    }

    Ok(CommitReport {
        committed: true,
        commit: head_commit(repo)?,
        staged: to_add,
        lfs_installed: true,
    })
}

/// Ensure git-lfs is configured for this repo: `git lfs install --local`
/// writes the filter/clean/smudge config and the pre-push hook. Idempotent.
/// Fails with install instructions when git-lfs is missing.
fn ensure_lfs(repo: &Repo) -> Result<()> {
    let available = Command::new("git")
        .args(["lfs", "version"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !available {
        return Err(Error::Git(
            "git-lfs is not installed or not in PATH; install git-lfs before committing shards (https://git-lfs.com)".into(),
        ));
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .args(["lfs", "install", "--local"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()?;
    if !out.status.success() {
        return Err(Error::Git(format!(
            "git lfs install --local failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(())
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

    // Lock not held by another process. A commit's pre-commit hook runs
    // inside a held lock; the marker env says so.
    match LockGuard::acquire(repo) {
        Ok(_guard) => push("lock", true, "free".into()),
        Err(_) if std::env::var_os("ATRAIN_GIT_COMMIT").is_some() => {
            push("lock", true, "held by the calling atrain commit".into())
        }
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

/// Repo-relative path for a repo-absolute path.
fn repo_path(repo: &Repo, path: &std::path::Path) -> Result<String> {
    path.strip_prefix(&repo.root)
        .map(|p| {
            // `/` separators on every platform (git accepts them on
            // Windows too), so the staged list is platform-stable.
            p.components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .map_err(|_| {
            Error::Config(format!(
                "path {} is not under repo root {}",
                path.display(),
                repo.root.display()
            ))
        })
}

/// Add `path` to the staging list unless an entry already covers it, so a
/// directory absorbs the paths beneath it instead of listing them twice.
fn push_staged(to_add: &mut Vec<String>, path: String) {
    if to_add
        .iter()
        .any(|e| path == *e || path.starts_with(&format!("{e}/")))
    {
        return;
    }
    to_add.push(path);
}

/// True when the pending `.gitignore` changes are only the rules atrain
/// itself manages (the block `config::ensure_gitignore_rule` appends).
/// Unrelated ignore rules the project edited stay unstaged for the user.
fn gitignore_pending_is_atrain_only(root: &std::path::Path) -> bool {
    let path = root.join(".gitignore");
    if !path.exists() {
        return false;
    }
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .ok()
    };
    // Untracked: stage it only when atrain is all that is in it.
    let tracked = git(&["ls-files", "--error-unmatch", "--", ".gitignore"])
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !tracked {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        return text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .all(atrain_gitignore_line);
    }
    // Tracked: inspect the pending diff (staged and unstaged).
    let Some(out) = git(&["diff", "HEAD", "--", ".gitignore"]) else {
        return false;
    };
    let patch = String::from_utf8_lossy(&out.stdout);
    let changed: Vec<&str> = patch
        .lines()
        .filter(|l| {
            (l.starts_with('+') || l.starts_with('-'))
                && !l.starts_with("+++")
                && !l.starts_with("---")
        })
        .map(|l| l[1..].trim())
        .collect();
    !changed.is_empty() && changed.iter().all(|l| atrain_gitignore_line(l))
}

/// One of the lines `config::ensure_gitignore_rule` writes.
fn atrain_gitignore_line(line: &str) -> bool {
    matches!(
        line,
        "" | "# atrain local state" | "/.atrain/" | ".atrain/" | "*.db-wal" | "*.db-shm"
    )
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

/// pre-commit: block commits that fail the git preflight (size/LFS/state),
/// and block shard blobs that would be committed outside Git LFS (the
/// plain-`git commit` trap after staging).
const PRE_COMMIT_HOOK: &str = r#"#!/bin/sh
# atrain-managed hook
# atrain pre-commit: block commits that fail the git preflight, and block
# shard blobs that would be committed outside Git LFS.
if ! atrain git check >/dev/null 2>&1; then
  echo "atrain: pre-commit check failed; run 'atrain git check' to see details" >&2
  exit 1
fi
for f in $(git diff --cached --name-only --diff-filter=ACM | grep -E '\.jsonl\.zst$'); do
  if [ "$(git check-attr filter -- "$f" | awk '{print $NF}')" != "lfs" ]; then
    echo "atrain: $f is staged but not tracked by Git LFS — it would be" >&2
    echo "atrain: committed as a plain blob. Use 'atrain commit' (installs LFS" >&2
    echo "atrain: tracking) or 'git lfs install --local' plus .gitattributes." >&2
    exit 1
  fi
done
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_serializes_concurrent_acquires() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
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
    fn gitignore_is_staged_only_while_pending_changes_are_atrains() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        Command::new("git").arg("init").arg(root).output().unwrap();
        let git = |args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(root)
                .args(args)
                .output()
                .unwrap()
        };
        git(&["config", "user.email", "test@test.test"]);
        git(&["config", "user.name", "test"]);

        // A project's own ignore rules, committed.
        let path = root.join(".gitignore");
        std::fs::write(&path, "target/\n").unwrap();
        git(&["add", ".gitignore"]);
        git(&["commit", "-m", "base"]);
        assert!(!gitignore_pending_is_atrain_only(root), "nothing pending");

        // atrain's own block: safe to take.
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n# atrain local state\n/.atrain/\n*.db-wal\n*.db-shm\n");
        std::fs::write(&path, text).unwrap();
        assert!(gitignore_pending_is_atrain_only(root));

        // An unrelated rule pending next to it: left for the user.
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("build/\n");
        std::fs::write(&path, text).unwrap();
        assert!(!gitignore_pending_is_atrain_only(root));
    }

    #[test]
    fn git_check_reports_lock_and_lfs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(dir.path()).unwrap();
        // No git repo here: checks report missing git gracefully.
        let report = git_check(&repo).unwrap();
        assert!(!report.checks.is_empty());
        assert!(report.checks.iter().any(|c| c.name == "git"));
    }

    #[test]
    fn git_commit_noop_when_nothing_pending() {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(args)
                .output()
                .unwrap()
        };
        Command::new("git")
            .arg("init")
            .arg(dir.path())
            .output()
            .unwrap();
        git(&["config", "user.email", "test@test.test"]);
        git(&["config", "user.name", "test"]);
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        // Opening the repo writes the `.atrain/` ignore rule, so commit the
        // manifest and that rule together: nothing is left afterwards.
        let repo = Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        git(&["add", "atrain/atrain.toml", ".gitignore"]);
        git(&["commit", "-m", "base"]);

        let report = git_commit_cmd(&repo, Some("unused")).unwrap();
        assert!(!report.committed);
        assert!(report.commit.is_empty());
    }

    #[test]
    fn git_commit_requires_a_git_worktree() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(dir.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        // The manifest is archive data, so this gets past "nothing to stage"
        // and must report the missing worktree rather than an LFS error.
        let err = git_commit_cmd(&repo, Some("x")).unwrap_err();
        assert!(
            matches!(&err, Error::Git(m) if m.contains("git init")),
            "{err}"
        );
    }

    #[test]
    fn repo_path_must_be_under_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(dir.path()).unwrap();
        let outside = std::path::Path::new("/tmp/outside-not-under-repo");
        assert!(repo_path(&repo, outside).is_err());
    }
}
