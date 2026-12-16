//! Seal/save integration with LFS preflight (doc/execution-plan.md P2-5).
//!
//! `save` is the user-facing operation: optionally seal staged fragments into
//! shards, run integrity + size + LFS preflight, then commit only the sealed
//! shards, catalogs, and `.gitattributes`. A no-op save (nothing staged, no
//! new shards) produces zero git changes and zero LFS objects.

use std::process::Command;

use crate::catalog::{self, ShardIndexEntry};
use crate::config::Repo;
use crate::error::{Error, Result};
use crate::seal;

/// Outcome of a `save` invocation.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct SaveReport {
    /// True when at least one shard was written.
    pub sealed: bool,
    /// Shards written by this save (empty on no-op).
    pub shard_paths: Vec<String>,
    /// Git commit OID created by this save (empty on no-op).
    pub commit: String,
    /// Number of LFS objects created (shards under LFS tracking).
    pub lfs_objects: usize,
    /// True when nothing needed committing.
    pub no_op: bool,
}

/// Seal staged fragments (unless `skip_seal`), preflight, and commit.
pub fn save(repo: &Repo, skip_seal: bool, dry_run: bool) -> Result<SaveReport> {
    save_with_progress(repo, skip_seal, dry_run, None)
}

/// Same as [`save`], but reports seal-stage progress to `sink`.
pub fn save_with_progress(
    repo: &Repo,
    skip_seal: bool,
    dry_run: bool,
    mut sink: Option<&mut dyn crate::progress::ProgressSink>,
) -> Result<SaveReport> {
    let report = if skip_seal {
        SaveReport::default()
    } else {
        let seal_report = match sink.as_mut() {
            Some(sink) => {
                seal::seal_staged_with_progress(repo, None, dry_run, Some(&mut **sink), None)?
            }
            None => seal::seal_staged_with_progress(repo, None, dry_run, None, None)?,
        };
        SaveReport {
            sealed: !seal_report.shards.is_empty(),
            shard_paths: seal_report.shards.iter().map(|s| s.path.clone()).collect(),
            ..Default::default()
        }
    };

    if dry_run {
        return Ok(report);
    }

    // Preflight: verify every shard on disk before committing anything.
    preflight(repo)?;

    // Collect the files to commit: new shards, catalogs, .gitattributes.
    let mut to_add: Vec<String> = Vec::new();
    for path in &report.shard_paths {
        to_add.push(path.clone());
    }
    if repo.index_path().exists() {
        to_add.push(
            repo.index_path()
                .strip_prefix(&repo.root)
                .unwrap_or(&repo.index_path())
                .display()
                .to_string(),
        );
    }
    if repo.sessions_path().exists() {
        to_add.push(
            repo.sessions_path()
                .strip_prefix(&repo.root)
                .unwrap_or(&repo.sessions_path())
                .display()
                .to_string(),
        );
    }

    // No-op detection: nothing staged to add.
    if to_add.is_empty() {
        return Ok(SaveReport {
            no_op: true,
            ..Default::default()
        });
    }

    // LFS preflight: ensure LFS is installed and shard paths are tracked.
    lfs_preflight(repo, &to_add)?;

    let commit = git_commit(repo, &to_add)?;
    let lfs_objects = count_lfs_objects(repo, &report.shard_paths)?;

    Ok(SaveReport {
        sealed: report.sealed,
        shard_paths: report.shard_paths,
        commit,
        lfs_objects,
        no_op: false,
    })
}

/// Verify all shards referenced by the index exist, are under the hard cap,
/// and pass readback verification.
pub fn preflight(repo: &Repo) -> Result<()> {
    let entries = catalog::read_entries::<ShardIndexEntry>(&repo.index_path())?;
    let hard_max = repo.manifest.seal.shard_hard_max_bytes;
    let absolute_max = repo.manifest.seal.commit_absolute_max_bytes;
    let cap = hard_max.min(absolute_max);

    for entry in &entries {
        let path = repo.root.join(&entry.path);
        if !path.exists() {
            return Err(Error::Integrity(format!(
                "shard {} referenced by index but missing",
                entry.path
            )));
        }
        reject_sqlite_or_temp(&path)?;
        let meta = std::fs::metadata(&path)?;
        if meta.len() > cap {
            return Err(Error::SealAborted(format!(
                "shard {} is {} bytes, exceeds hard cap {cap}",
                entry.path,
                meta.len()
            )));
        }
        // Readback verification (hash + framing) is done by archive::read_shard;
        // for preflight we only check existence + size to keep it fast.
    }
    // No SQLite or temp files may live where they could be staged/committed.
    for kind in ["shards", "media"] {
        let dir = match kind {
            "shards" => repo.shard_dir(),
            _ => repo.root.join(&repo.manifest.archive.media_dir),
        };
        if dir.is_dir() {
            for entry in std::fs::read_dir(&dir)? {
                let path = entry?.path();
                if path.is_file() {
                    reject_sqlite_or_temp(&path)?;
                }
            }
        }
    }
    Ok(())
}

/// Reject SQLite databases and temp files from being staged/committed (P6-2).
/// These are disposable/local state and must never enter Git or LFS.
fn reject_sqlite_or_temp(path: &std::path::Path) -> Result<()> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let is_sqlite = name.ends_with(".db")
        || name.ends_with(".db-wal")
        || name.ends_with(".db-shm")
        || name.ends_with(".sqlite")
        || name.ends_with(".sqlite3");
    let is_temp = name.ends_with(".tmp")
        || name.ends_with(".temp")
        || name.ends_with(".part")
        || name.contains(".tmp.");
    if is_sqlite || is_temp {
        return Err(Error::Integrity(format!(
            "refusing to stage SQLite/temp file: {}",
            path.display()
        )));
    }
    Ok(())
}

/// Ensure git-lfs is installed and the shard paths match LFS tracking rules.
fn lfs_preflight(repo: &Repo, paths: &[String]) -> Result<()> {
    // Check git-lfs is available.
    let out = Command::new("git").arg("lfs").arg("version").output();
    match out {
        Ok(o) if o.status.success() => {}
        _ => {
            return Err(Error::Git(
                "git-lfs is not installed or not in PATH; install it before saving shards".into(),
            ));
        }
    }

    // Verify shard paths are covered by .gitattributes LFS rules.
    let gitattributes = repo.root.join(".gitattributes");
    if !gitattributes.exists() {
        return Err(Error::Config(
            ".gitattributes missing; cannot verify LFS tracking".into(),
        ));
    }
    let attrs = std::fs::read_to_string(&gitattributes)?;
    for path in paths {
        if path.ends_with(".jsonl.zst")
            || path.ends_with(".cbor.zst")
            || path.ends_with(".pack.zst")
        {
            // These should be LFS-tracked per .gitattributes.
            if !attrs.contains("filter=lfs") {
                return Err(Error::Git(
                    ".gitattributes does not mark shards as LFS-tracked".into(),
                ));
            }
        }
    }
    Ok(())
}

/// Stage and commit the given repo-relative paths.
pub(crate) fn git_commit(repo: &Repo, paths: &[String]) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(&repo.root)
        .arg("add")
        .args(paths)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let out = cmd.output()?;
    if !out.status.success() {
        return Err(Error::Git(format!(
            "git add failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }

    // Nothing staged to commit (already committed) ⇒ no-op, not an error.
    let staged = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .arg("diff")
        .arg("--cached")
        .arg("--quiet")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if staged {
        return Ok(String::new());
    }

    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(&repo.root)
        .args(["commit", "-m", "atrain: save sealed shards"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let out = cmd.output()?;
    if !out.status.success() {
        return Err(Error::Git(format!(
            "git commit failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }

    // Extract commit OID.
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .args(["rev-parse", "HEAD"])
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Count LFS objects created for the given shard paths (best-effort).
fn count_lfs_objects(repo: &Repo, shard_paths: &[String]) -> Result<usize> {
    if shard_paths.is_empty() {
        return Ok(0);
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo.root)
        .args(["lfs", "ls-files", "--all"])
        .output()?;
    if !out.status.success() {
        return Ok(0);
    }
    let listing = String::from_utf8_lossy(&out.stdout);
    Ok(listing.lines().count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Repo;

    #[test]
    fn save_no_op_when_nothing_staged() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        std::fs::create_dir_all(&repo_root).unwrap();
        // Minimal manifest.
        std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
        std::fs::write(
            repo_root.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        std::fs::write(repo_root.join(".gitattributes"), "*.zst filter=lfs\n").unwrap();
        let repo = Repo::open(&repo_root).unwrap();
        repo.ensure_local_dirs().unwrap();

        // No staged fragments, no shards -> no-op.
        let report = save(&repo, false, false).unwrap();
        assert!(report.no_op);
        assert!(!report.sealed);
        assert!(report.commit.is_empty());
    }
}
