//! P1-9: synthetic end-to-end vertical slice.
//!
//! Proves the full P1 slice works: 3 synthetic sessions -> staging -> seal ->
//! shard + catalogs -> query materialization -> `ls`/`show`.
//!
//! Also proves the phase-1 invariants:
//! - identical staging content seals to identical session hashes (reproducible),
//! - no SQLite files anywhere in the archive except `.atrain/query.db`,
//! - no state leaks into `~/.atrain` (everything lives under the repo),
//! - the query DB is disposable: rebuilding twice yields identical counts.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

fn atrain(home: &Path, repo: &Path, args: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_atrain"))
        .arg("--repo")
        .arg(repo)
        .args(args)
        .env("HOME", home)
        .env_remove("ATRAIN_REPO")
        .env("ATRAIN_DEV", "1")
        .output()
        .expect("run atrain");
    assert!(
        out.status.success(),
        "atrain {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if args.contains(&"--json") {
        serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("not a JSON envelope for {args:?}: {e}\n{text}"))
    } else {
        Value::String(text)
    }
}

fn session_hashes(root: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(root.join("atrain/atrain.sessions.jsonl")).unwrap();
    let mut hashes: Vec<String> = text
        .lines()
        .map(|line| {
            let v: Value = serde_json::from_str(line).unwrap();
            v["session_hash"].as_str().unwrap().to_string()
        })
        .collect();
    hashes.sort();
    hashes
}

fn walk_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn vertical_slice_is_clean_and_reproducible() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let root_a = tmp.path().join("repo-a");
    let root_b = tmp.path().join("repo-b");

    // Two independent repos seal the same synthetic staging content.
    for root in [&root_a, &root_b] {
        std::fs::create_dir_all(root).unwrap();
        Command::new("git").arg("init").arg(root).output().unwrap();
        Command::new("git")
            .arg("-C")
            .arg(root)
            .arg("config")
            .arg("user.name")
            .arg("Test User")
            .output()
            .unwrap();
        Command::new("git")
            .arg("-C")
            .arg(root)
            .arg("config")
            .arg("user.email")
            .arg("test@example.com")
            .output()
            .unwrap();
        atrain(&home, root, &["init"]);
        let env = atrain(
            &home,
            root,
            &["--json", "stage-synthetics", "--sessions", "3"],
        );
        assert_eq!(env["data"]["staged"].as_array().unwrap().len(), 3);
        let env = atrain(&home, root, &["--json", "seal"]);
        assert_eq!(env["data"]["sealed"], serde_json::json!(1));
        assert_eq!(env["data"]["sessions"], serde_json::json!(3));
    }

    // Reproducibility: identical staging -> identical session content hashes.
    let hashes_a = session_hashes(&root_a);
    let hashes_b = session_hashes(&root_b);
    assert_eq!(hashes_a.len(), 3);
    assert_eq!(hashes_a, hashes_b);

    // Materialize the query DB and read back through ls/show.
    let rebuild = atrain(&home, &root_a, &["--json", "cache", "rebuild"]);
    assert_eq!(rebuild["data"]["sessions"], serde_json::json!(3));
    assert_eq!(rebuild["data"]["messages"], serde_json::json!(6));
    assert_eq!(rebuild["data"]["parts"], serde_json::json!(9));

    let env = atrain(&home, &root_a, &["--json", "archive", "ls"]);
    let rows = env["data"]["sessions"].as_array().unwrap().clone();
    assert_eq!(rows.len(), 3);

    let session_id = rows[0]["session_id"].as_str().unwrap().to_string();
    let shown = atrain(&home, &root_a, &["--json", "archive", "show", &session_id]);
    assert_eq!(shown["data"]["session_id"], serde_json::json!(session_id));
    assert_eq!(shown["data"]["records"].as_array().unwrap().len(), 6);

    // Human-readable show works too.
    let text = atrain(&home, &root_a, &["archive", "show", &session_id]);
    let Value::String(text) = text else {
        panic!("expected text")
    };
    assert!(text.contains("SYNTH-UNIQUE"), "{text}");

    // Disposable query DB: rebuild again, identical counts.
    let env2 = atrain(&home, &root_a, &["--json", "cache", "rebuild"]);
    assert_eq!(env2["data"], rebuild["data"]);

    // Invariant: no state in the fake HOME.
    assert!(!home.join(".atrain").exists(), "must not create ~/.atrain");

    // Invariant: the only SQLite files live under .atrain/.
    let mut files = Vec::new();
    walk_files(&root_a, &mut files);
    for f in &files {
        let rel = f.strip_prefix(&root_a).unwrap();
        let is_sqlite = matches!(
            f.extension().and_then(|e| e.to_str()),
            Some("db") | Some("db-wal") | Some("db-shm")
        );
        if is_sqlite {
            assert!(
                rel.starts_with(".atrain/"),
                "SQLite file outside .atrain/: {}",
                rel.display()
            );
        }
    }
    // And the query DB is exactly where the manifest says.
    assert!(root_a.join(".atrain/query.db").is_file());
}

#[test]
fn compact_merges_sealed_shards() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let root = tmp.path().join("repo");
    std::fs::create_dir_all(&root).unwrap();
    Command::new("git").arg("init").arg(&root).output().unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&root)
        .arg("config")
        .arg("user.name")
        .arg("Test User")
        .output()
        .unwrap();
    Command::new("git")
        .arg("-C")
        .arg(&root)
        .arg("config")
        .arg("user.email")
        .arg("test@example.com")
        .output()
        .unwrap();
    atrain(&home, &root, &["init"]);
    atrain(
        &home,
        &root,
        &["--json", "stage-synthetics", "--sessions", "3"],
    );
    // Three 1-session shards.
    for _ in 0..3 {
        let env = atrain(&home, &root, &["--json", "seal", "--max-sessions", "1"]);
        assert_eq!(env["data"]["sealed"], serde_json::json!(1));
    }

    let env = atrain(&home, &root, &["--json", "compact"]);
    assert_eq!(env["data"]["shards_before"], serde_json::json!(3));
    assert_eq!(env["data"]["shards_after"], serde_json::json!(1));
    assert_eq!(env["data"]["sessions"], serde_json::json!(3));
    assert_eq!(env["data"]["removed_shards"], serde_json::json!(3));

    // Integrity and reads still work off the single merged shard.
    let v = atrain(&home, &root, &["--json", "archive", "verify"]);
    assert_eq!(v["ok"], serde_json::json!(true), "{v}");
    let ls = atrain(&home, &root, &["--json", "archive", "ls"]);
    assert_eq!(ls["data"]["sessions"].as_array().unwrap().len(), 3);

    // Commit records the shard deletions: only the merged shard stays
    // tracked, and the worktree is clean under atrain/.
    let commit = atrain(&home, &root, &["--json", "commit", "-m", "compact"]);
    assert_eq!(commit["ok"], serde_json::json!(true), "{commit}");
    let ls_files = Command::new("git")
        .args(["-C", root.to_str().unwrap(), "ls-files"])
        .output()
        .unwrap();
    let tracked: Vec<String> = String::from_utf8_lossy(&ls_files.stdout)
        .lines()
        .filter(|l| l.contains("shards"))
        .map(str::to_string)
        .collect();
    assert_eq!(tracked.len(), 1, "{tracked:?}");
    let status = Command::new("git")
        .args([
            "-C",
            root.to_str().unwrap(),
            "status",
            "--short",
            "--",
            "atrain",
        ])
        .output()
        .unwrap();
    assert!(
        status.stdout.iter().all(|b| *b == b'\n'),
        "unexpected pending changes: {}",
        String::from_utf8_lossy(&status.stdout)
    );

    // A second compact is a no-op.
    let env = atrain(&home, &root, &["--json", "compact"]);
    assert_eq!(env["data"]["shards_before"], serde_json::json!(1));
    assert_eq!(env["data"]["shards_after"], serde_json::json!(1));
}
