//! CLI integration tests (P1-8): init, seal, status, doctor, verify,
//! query rebuild, ls, show — plus the JSON envelope and exit codes.

use assert_cmd::Command;
use serde_json::{Value, json};

fn atrain(args: &[&str]) -> Command {
    let mut c = Command::cargo_bin("atrain").unwrap();
    c.args(args);
    c
}

/// Run a `--json` command, assert success, and parse the envelope.
fn run_json(args: &[&str]) -> Value {
    let out = atrain(args).assert().success().get_output().stdout.clone();
    let text = String::from_utf8_lossy(&out).to_string();
    serde_json::from_str(&text).unwrap_or_else(|e| {
        panic!("stdout is not a JSON envelope for {args:?}: {e}\nstdout was: {text:?}")
    })
}

#[test]
fn init_creates_manifest_dirs_and_catalogs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success();

    assert!(root.join("atrain").join("atrain.toml").is_file());
    assert!(root.join(".gitattributes").is_file());
    assert!(root.join(".gitignore").is_file());
    let ignore = std::fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(ignore.contains("/.atrain/"));
    assert!(
        root.join("atrain").is_dir(),
        "atrain/ archive dir should exist"
    );
    for name in [
        "atrain/atrain.index.jsonl",
        "atrain/atrain.sessions.jsonl",
        "atrain/annotations.jsonl",
        "atrain/media/media.index.jsonl",
    ] {
        assert!(root.join(name).is_file(), "{name} should exist");
    }
    assert!(root.join(".atrain/staging").is_dir());
    assert!(root.join(".atrain/instance.toml").is_file());
}

#[test]
fn init_writes_the_projects_own_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("suwu-dev");
    std::fs::create_dir_all(&root).unwrap();
    // A project with its own name and its own origin remote.
    std::process::Command::new("git")
        .arg("init")
        .arg(&root)
        .output()
        .unwrap();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .output()
            .unwrap()
    };
    git(&["config", "user.email", "test@test.test"]);
    git(&["config", "user.name", "test"]);
    git(&[
        "remote",
        "add",
        "origin",
        "git@github.com:liyu1981/suwu-dev.git",
    ]);

    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success();

    let manifest = std::fs::read_to_string(root.join("atrain").join("atrain.toml")).unwrap();
    assert!(manifest.contains("name = \"suwu-dev\""), "{manifest}");
    assert!(
        manifest.contains("repository = \"https://github.com/liyu1981/suwu-dev\""),
        "{manifest}"
    );
    // It must not describe atrain's own project.
    assert!(!manifest.contains("github.com/atrain/atrain"), "{manifest}");
    assert!(
        !manifest.contains("Agentic Trajectory Information"),
        "{manifest}"
    );
}

#[test]
fn init_prints_project_and_author() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("suwu-dev");
    std::fs::create_dir_all(&root).unwrap();
    std::process::Command::new("git")
        .arg("init")
        .arg(&root)
        .output()
        .unwrap();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .output()
            .unwrap()
    };
    git(&["config", "user.email", "liyu1981@gmail.com"]);
    git(&["config", "user.name", "Yu Li"]);

    // Human output ends with the project and the current author.
    let out = atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8_lossy(&out);
    assert!(out.contains("project: suwu-dev"), "{out}");
    assert!(
        out.contains("author: Yu Li <liyu1981@gmail.com> ("),
        "{out}"
    );

    // The JSON envelope carries the same facts for agents, on a re-init
    // too (the values are read back from the manifest, not recomputed).
    let v = run_json(&["--repo", root.to_str().unwrap(), "--json", "init"]);
    let data = &v["data"];
    assert_eq!(data["project"]["name"], "suwu-dev");
    assert_eq!(data["project"]["description"], "");
    assert_eq!(data["author"]["name"], "Yu Li");
    assert_eq!(data["author"]["email"], "liyu1981@gmail.com");
    assert!(!data["author"]["hash"].as_str().unwrap().is_empty(), "{v}");
}

#[test]
fn init_takes_identity_from_the_tracking_remote() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("suwu-dev");
    std::fs::create_dir_all(&root).unwrap();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .output()
            .unwrap()
    };
    std::process::Command::new("git")
        .arg("init")
        .arg(&root)
        .output()
        .unwrap();
    git(&["config", "user.email", "test@test.test"]);
    git(&["config", "user.name", "test"]);
    git(&["commit", "--allow-empty", "-m", "init"]);
    git(&[
        "remote",
        "add",
        "origin",
        "git@github.com:liyu1981/suwu.git",
    ]);
    // Make master track origin/master without touching the network.
    git(&["update-ref", "refs/remotes/origin/master", "HEAD"]);
    git(&["branch", "--set-upstream-to=origin/master"]);
    // …and let the project describe itself.
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"suwu","description":"A terminal thing","license":"MIT"}"#,
    )
    .unwrap();

    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success();

    let manifest = std::fs::read_to_string(root.join("atrain").join("atrain.toml")).unwrap();
    // Upstream wins over the folder name; the rest comes from the project.
    assert!(manifest.contains("name = \"suwu\""), "{manifest}");
    assert!(
        manifest.contains("description = \"A terminal thing\""),
        "{manifest}"
    );
    assert!(manifest.contains("license = \"MIT\""), "{manifest}");
    assert!(
        manifest.contains("repository = \"https://github.com/liyu1981/suwu\""),
        "{manifest}"
    );
    assert!(!manifest.contains("github.com/atrain/atrain"), "{manifest}");
}

#[test]
fn init_is_idempotent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_str().unwrap();
    atrain(&["--repo", root, "init"]).assert().success();
    atrain(&["--repo", root, "init"]).assert().success();
    // Second run must not duplicate .gitignore entries.
    let ignore = std::fs::read_to_string(tmp.path().join(".gitignore")).unwrap();
    assert_eq!(ignore.matches("/.atrain/").count(), 1);
}

#[test]
fn commands_before_init_fail_with_exit_code_2() {
    let tmp = tempfile::tempdir().unwrap();
    atrain(&["--repo", tmp.path().to_str().unwrap(), "status"])
        .assert()
        .code(2);
    let out = atrain(&["--repo", tmp.path().to_str().unwrap(), "--json", "status"])
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_str(&String::from_utf8_lossy(&out)).unwrap();
    assert_eq!(v["ok"], Value::Bool(false));
    assert!(v["errors"][0].as_str().unwrap().contains("atrain init"));
}

#[test]
fn scan_author_hash_selects_the_acting_committer() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success();
    // init registered the current git user; `register` is idempotent and
    // reports that committer's hash.
    let v = run_json(&[
        "--repo",
        root.to_str().unwrap(),
        "--json",
        "setup",
        "register",
    ]);
    let hash = v["data"]["hash"].as_str().unwrap().to_string();
    assert_eq!(hash.len(), 8);
    // Disable every source so the scan never touches the real ~/.pi or
    // ~/.pig stores.
    let manifest = root.join("atrain").join("atrain.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, text.replace("enabled = true", "enabled = false")).unwrap();

    let v = run_json(&[
        "--repo",
        root.to_str().unwrap(),
        "--json",
        "stage",
        "--author-hash",
        &hash,
    ]);
    assert_eq!(v["data"]["author_hash"], Value::String(hash.clone()));
    assert_eq!(v["data"]["discovered"], Value::Number(0.into()));

    // A malformed hash is rejected outright.
    atrain(&[
        "--repo",
        root.to_str().unwrap(),
        "stage",
        "--author-hash",
        "ZZ",
    ])
    .assert()
    .failure();
    // An unregistered (well-formed) hash is rejected with a registration hint.
    let out = atrain(&[
        "--repo",
        root.to_str().unwrap(),
        "stage",
        "--author-hash",
        "deadbeef",
    ])
    .assert()
    .failure()
    .get_output()
    .stderr
    .clone();
    let err = String::from_utf8_lossy(&out).to_string();
    assert!(err.contains("atrain setup register"), "{err}");
}

#[test]
fn register_adds_author_and_sources_idempotently() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success();
    // Register a second committer with an explicit identity.
    let v = run_json(&[
        "--repo",
        root.to_str().unwrap(),
        "--json",
        "setup",
        "register",
        "--name",
        "Test Person",
        "--email",
        "test@example.com",
    ]);
    assert_eq!(v["data"]["already_registered"], Value::Bool(false));
    let hash = v["data"]["hash"].as_str().unwrap().to_string();
    let text = std::fs::read_to_string(root.join("atrain").join("atrain.toml")).unwrap();
    assert!(text.contains("Test Person"));
    assert!(text.contains(&format!("[sources.{hash}.pi]")));
    assert!(text.contains(&format!("[sources.{hash}.pig]")));
    // Idempotent: a second register changes nothing and reports so.
    let v2 = run_json(&[
        "--repo",
        root.to_str().unwrap(),
        "--json",
        "setup",
        "register",
        "--name",
        "Test Person",
        "--email",
        "test@example.com",
    ]);
    assert_eq!(v2["data"]["already_registered"], Value::Bool(true));
    // The manifest still parses and the repo stays healthy.
    atrain(&["--repo", root.to_str().unwrap(), "status"])
        .assert()
        .success();
}

/// P1 gate: stage synthetics -> seal -> verify -> query rebuild -> ls -> show.
#[test]
fn synthetic_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_str().unwrap();
    atrain(&["--repo", root, "init"]).assert().success();

    // Stage 3 synthetic sessions (dev-only command).
    let env = atrain(&[
        "--repo",
        root,
        "--json",
        "stage-synthetics",
        "--sessions",
        "3",
    ])
    .env("ATRAIN_DEV", "1")
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let env: Value = serde_json::from_slice(&env).unwrap();
    assert_eq!(env["ok"], Value::Bool(true));
    assert_eq!(env["data"]["staged"].as_array().unwrap().len(), 3);

    // Seal (dry run first: nothing written).
    let env = run_json(&["--repo", root, "--json", "seal", "--dry-run"]);
    assert_eq!(env["data"]["sessions"], serde_json::json!(3));
    assert_eq!(env["data"]["dry_run"], Value::Bool(true));
    assert_eq!(env["data"]["sealed"], serde_json::json!(0));
    assert!(!tmp.path().join("atrain").join("shards").exists());

    // Real seal.
    let env = run_json(&["--repo", root, "--json", "seal"]);
    assert_eq!(env["data"]["sealed"], serde_json::json!(1));
    assert_eq!(env["data"]["sessions"], serde_json::json!(3));
    let shard_path = tmp
        .path()
        .join(env["data"]["shards"][0]["path"].as_str().unwrap());
    assert!(shard_path.is_file());

    // Verify passes.
    let env = run_json(&["--repo", root, "--json", "archive", "verify"]);
    assert_eq!(env["data"]["shards_verified"], serde_json::json!(1));
    assert_eq!(env["data"]["session_lines"], serde_json::json!(3));

    // Query rebuild.
    let env = run_json(&["--repo", root, "--json", "cache", "rebuild"]);
    assert_eq!(env["data"]["sessions"], serde_json::json!(3));
    assert_eq!(env["data"]["messages"], serde_json::json!(6));
    assert_eq!(env["data"]["parts"], serde_json::json!(9));

    // Status reports everything.
    let env = run_json(&["--repo", root, "--json", "status"]);
    assert_eq!(env["data"]["shards_indexed"], serde_json::json!(1));
    assert_eq!(env["data"]["staging"]["sessions"], serde_json::json!(0));
    assert_eq!(env["data"]["query_db"]["sessions"], serde_json::json!(3));

    // ls lists the 3 sessions (newest first).
    let env = run_json(&["--repo", root, "--json", "archive", "ls"]);
    let rows = env["data"]["sessions"].as_array().unwrap().clone();
    assert_eq!(rows.len(), 3);
    let first_id = rows[0]["session_id"].as_str().unwrap().to_string();
    assert!(rows[0]["started_at"].as_i64().unwrap() >= rows[2]["started_at"].as_i64().unwrap());

    // show by prefix, text format.
    let prefix: String = first_id.chars().take(8).collect();
    let out = atrain(&["--repo", root, "archive", "show", &prefix])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("session "), "{text}");
    assert!(text.contains("SYNTH-UNIQUE"), "{text}");

    // show --format jsonl emits canonical lines.
    let out = atrain(&[
        "--repo", root, "archive", "show", &first_id, "--format", "jsonl",
    ])
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let text = String::from_utf8_lossy(&out);
    let lines: Vec<&str> = text.trim().lines().collect();
    assert_eq!(lines.len(), 6); // 1 session + 2 messages + 3 parts
    for line in &lines {
        let v: Value = serde_json::from_str(line).expect("canonical JSONL");
        assert!(v["type"].is_string());
        assert!(line.ends_with('}'), "compact canonical line: {line}");
    }

    // doctor passes.
    atrain(&["--repo", root, "doctor"]).assert().success();
}

#[test]
fn doctor_fix_creates_missing_state() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    // Hand-made manifest only; no .atrain/, no .gitignore entry.
    std::fs::create_dir_all(root.join("atrain")).unwrap();
    std::fs::create_dir_all(root.join("atrain")).unwrap();
    std::fs::write(
        root.join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();

    atrain(&["--repo", root.to_str().unwrap(), "doctor", "--fix"])
        .assert()
        .success();

    assert!(root.join(".atrain/staging").is_dir());
    assert!(root.join(".atrain/instance.toml").is_file());
    let ignore = std::fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(ignore.contains("/.atrain/"));

    // Second doctor run passes without --fix.
    atrain(&["--repo", root.to_str().unwrap(), "doctor"])
        .assert()
        .success();
}

#[test]
fn verify_detects_tampered_shard() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_str().unwrap();
    atrain(&["--repo", root, "init"]).assert().success();
    atrain(&["--repo", root, "stage-synthetics", "--sessions", "1"])
        .env("ATRAIN_DEV", "1")
        .assert()
        .success();
    atrain(&["--repo", root, "seal"]).assert().success();

    // Corrupt one byte in the middle of the compressed shard.
    let shard = atrain_shard_path(tmp.path());
    let mut bytes = std::fs::read(&shard).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    std::fs::write(&shard, bytes).unwrap();

    // verify must fail with exit code 3 (integrity).
    atrain(&["--repo", root, "archive", "verify"])
        .assert()
        .code(3);
}

fn atrain_shard_path(root: &std::path::Path) -> std::path::PathBuf {
    let index = std::fs::read_to_string(root.join("atrain/atrain.index.jsonl")).unwrap();
    let line = index.lines().next().unwrap();
    let v: Value = serde_json::from_str(line).unwrap();
    root.join(v["path"].as_str().unwrap())
}

#[test]
fn unknown_command_exits_2() {
    atrain(&["definitely-not-a-command"]).assert().code(2);
}

#[test]
fn stats_command_reports_archive_totals() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");

    // Init, stage synthetics, seal, rebuild query db.
    let _ = assert_cmd::Command::cargo_bin("atrain")
        .unwrap()
        .args(["--repo", repo.to_str().unwrap(), "init"])
        .output()
        .unwrap();
    let _ = assert_cmd::Command::cargo_bin("atrain")
        .unwrap()
        .args([
            "--repo",
            repo.to_str().unwrap(),
            "stage-synthetics",
            "--sessions",
            "2",
        ])
        .env("ATRAIN_DEV", "1")
        .output()
        .unwrap();
    let _ = assert_cmd::Command::cargo_bin("atrain")
        .unwrap()
        .args(["--repo", repo.to_str().unwrap(), "seal"])
        .output()
        .unwrap();

    // Stats should report the sealed archive.
    let out = assert_cmd::Command::cargo_bin("atrain")
        .unwrap()
        .args([
            "--repo",
            repo.to_str().unwrap(),
            "--json",
            "archive",
            "stats",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let env: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(env["ok"], true);
    assert_eq!(env["command"], "archive stats");
    let data = &env["data"];
    assert!(data["shards"].as_u64().unwrap() >= 1);
    assert!(data["sessions"].as_u64().unwrap() >= 1);
    assert!(data["records"].as_u64().unwrap() >= 1);
    assert!(data["uncompressed_bytes"].as_u64().unwrap() > 0);
    assert!(data["compressed_bytes"].as_u64().unwrap() > 0);
}

#[test]
fn cursors_reset_drops_tracked_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success();

    // Cursor state tracking two source files: one with images, one without.
    let cursors_path = root.join(".atrain").join("staging").join("cursors.json");
    let cursor = || {
        serde_json::json!({
            "size": 1,
            "mtime_ns": 1,
            "inode": 1,
            "prefix_hash": "h",
            "last_offset": 1,
            "session_id": null,
            "last_seen": 0
        })
    };
    let state = serde_json::json!({
        "files": {
            "/x/a.jsonl": cursor(),
            "/x/img/b.jsonl": cursor(),
        }
    });
    std::fs::write(&cursors_path, serde_json::to_string(&state).unwrap()).unwrap();

    // Filtered reset: only the matching cursor goes.
    let env = run_json(&[
        "--repo",
        root.to_str().unwrap(),
        "--json",
        "cache",
        "cursors",
        "--path",
        "img",
    ]);
    assert_eq!(env["data"]["removed"], serde_json::json!(1));
    let text = std::fs::read_to_string(&cursors_path).unwrap();
    assert!(text.contains("/x/a.jsonl"));
    assert!(!text.contains("/x/img/b.jsonl"));

    // Full reset: everything goes.
    let env = run_json(&[
        "--repo",
        root.to_str().unwrap(),
        "--json",
        "cache",
        "cursors",
    ]);
    assert_eq!(env["data"]["removed"], serde_json::json!(1));
    let text = std::fs::read_to_string(&cursors_path).unwrap();
    assert!(!text.contains("/x/a.jsonl"));
}

#[test]
fn skill_command_prints_embedded_skill() {
    let tmp = tempfile::tempdir().unwrap();
    let out = atrain(&["--repo", tmp.path().to_str().unwrap(), "skill"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("name: atrain"));
    assert!(text.contains("atrain stage"));
}

#[test]
fn stage_warns_about_existing_unregistered_source_stores() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let home = tmp.path().join("home");
    std::fs::create_dir_all(home.join(".codex/sessions")).unwrap();
    std::fs::create_dir_all(home.join(".claude/projects")).unwrap();
    std::fs::write(
        home.join(".gitconfig"),
        "[user]\n\tname = Stage Tester\n\temail = stage@example.com\n",
    )
    .unwrap();
    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .env("HOME", &home)
        .assert()
        .success();

    // The default codex and claude stores exist but are not in init's
    // manifest: stage warns and points at the command that adds them.
    let out = atrain(&["--repo", root.to_str().unwrap(), "--json", "stage"])
        .env("HOME", &home)
        .assert()
        .success()
        .get_output()
        .clone();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("warning:"), "{stderr}");
    assert!(stderr.contains("atrain setup update-sources"), "{stderr}");
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let warnings = v["warnings"].as_array().unwrap();
    assert!(
        warnings.iter().any(|w| {
            let s = w.as_str().unwrap();
            s.contains("codex") && s.contains("claude") && s.contains("atrain setup update-sources")
        }),
        "expected codex/claude warning, got {warnings:?}"
    );

    // Register the stores, then stage again: nothing left to warn about.
    atrain(&[
        "--repo",
        root.to_str().unwrap(),
        "--json",
        "setup",
        "update-sources",
        "--clean-not-found",
    ])
    .env("HOME", &home)
    .assert()
    .success();
    let out = atrain(&["--repo", root.to_str().unwrap(), "--json", "stage"])
        .env("HOME", &home)
        .assert()
        .success()
        .get_output()
        .clone();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["warnings"].as_array().unwrap().len(), 0, "{v}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("warning:"), "{stderr}");
}

#[test]
fn update_sources_discovers_stores_and_cleans_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success();
    // A fake home with only the pi store present; its .gitconfig gives the
    // git identity update-sources reads (the fake HOME hides the real one).
    let home = tmp.path().join("home");
    std::fs::create_dir_all(home.join(".pi/agent/sessions")).unwrap();
    std::fs::write(
        home.join(".gitconfig"),
        "[user]\n\tname = Update Tester\n\temail = update@example.com\n",
    )
    .unwrap();
    let out = atrain(&[
        "--repo",
        root.to_str().unwrap(),
        "--json",
        "setup",
        "update-sources",
    ])
    .env("HOME", &home)
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    let hash = v["data"]["hash"].as_str().unwrap().to_string();
    let added = v["data"]["added"].as_array().unwrap();
    assert!(
        added.iter().any(|a| a == "sources.pi"),
        "pi store should be discovered: {added:?}"
    );

    // A registered source whose folder vanished: --clean-not-found drops it
    // without prompting.
    let manifest = root.join("atrain").join("atrain.toml");
    let mut text = std::fs::read_to_string(&manifest).unwrap();
    text.push_str(&format!(
        "\n[sources.{hash}.codex]\nenabled = true\nroot = \"~/nope/codex\"\n"
    ));
    std::fs::write(&manifest, text).unwrap();
    let out = atrain(&[
        "--repo",
        root.to_str().unwrap(),
        "--json",
        "setup",
        "update-sources",
        "--clean-not-found",
    ])
    .env("HOME", &home)
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    let removed = v["data"]["removed"].as_array().unwrap();
    assert!(
        removed.iter().any(|r| r == "sources.codex"),
        "vanished source should be cleaned: {removed:?}"
    );
    let text = std::fs::read_to_string(&manifest).unwrap();
    assert!(!text.contains(&format!("[sources.{hash}.codex]")));
    // Still a valid manifest.
    atrain(&["--repo", root.to_str().unwrap(), "status"])
        .assert()
        .success();
}

// ---- `atrain recent` (doc/recent-plan.md) ----

/// Init a repo, register the ambient git user as its author, then point the
/// pi source at `pi_root` and disable every other source so the test never
/// touches the real ~/.pi, ~/.pig, or opencode stores. Returns the acting
/// committer's 8-char hash.
fn init_recent_repo(root: &std::path::Path, pi_root: &std::path::Path) -> String {
    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success();
    let v = run_json(&[
        "--repo",
        root.to_str().unwrap(),
        "--json",
        "setup",
        "register",
    ]);
    let hash = v["data"]["hash"].as_str().unwrap().to_string();
    let manifest = root.join("atrain").join("atrain.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let text = text.replace("enabled = true", "enabled = false");
    let pi_old = format!("[sources.{hash}.pi]\nenabled = false\nroot = \"~/.pi/agent/sessions\"");
    // Escape the root like `commands::toml_string` does: Windows temp paths
    // contain backslashes (and a `\\?\` verbatim prefix) that are invalid
    // TOML escapes inside a raw quoted string.
    let pi_new = format!(
        "[sources.{hash}.pi]\nenabled = true\nroot = {}",
        serde_json::to_string(&pi_root.display().to_string()).unwrap()
    );
    assert!(text.contains(&pi_old), "manifest layout changed: {text}");
    std::fs::write(&manifest, text.replace(&pi_old, &pi_new)).unwrap();
    hash
}

/// A minimal pi v3 session file: one header plus one text message per
/// `(external_id, text, timestamp_ms)` entry.
fn write_pi_session(path: &std::path::Path, cwd: &str, messages: &[(&str, &str, i64)]) {
    // Build the JSON with serde_json so the cwd (a canonicalized path that
    // on Windows carries backslashes and a `\\?\` prefix) and any message
    // text are escaped correctly.
    let header = json!({
        "type": "session",
        "version": 3,
        "id": "ext-session-1",
        "timestamp": "2026-01-01T00:00:00.000Z",
        "cwd": cwd,
    });
    let mut s = format!("{header}\n");
    for (id, text, ts) in messages {
        let event = json!({
            "type": "message",
            "id": id,
            "timestamp": ts,
            "message": {
                "role": "user",
                "content": [{"type": "text", "text": text}],
            },
        });
        s.push_str(&format!("{event}\n"));
    }
    std::fs::write(path, s).unwrap();
}

/// Run `atrain recent --json` and parse the JSONL output (one object per
/// line — the command owns stdout in JSON mode, no envelope).
fn run_recent_jsonl(root: &std::path::Path, extra: &[&str]) -> Vec<Value> {
    let mut args = vec!["--repo", root.to_str().unwrap(), "--json", "recent"];
    args.extend_from_slice(extra);
    let out = atrain(&args).assert().success().get_output().stdout.clone();
    let text = String::from_utf8_lossy(&out).to_string();
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            serde_json::from_str(l)
                .unwrap_or_else(|e| panic!("stdout is not JSONL for {extra:?}: {e}\nline: {l}"))
        })
        .collect()
}

#[test]
fn recent_lists_unstaged_messages_oldest_first() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let pi_root = root.join("pi-store");
    std::fs::create_dir_all(pi_root.join("proj")).unwrap();
    init_recent_repo(&root, &pi_root);
    write_pi_session(
        &pi_root.join("proj").join("session.jsonl"),
        &root.display().to_string(),
        &[
            ("m1", "first", 1000),
            ("m2", "second", 2000),
            ("m3", "third", 3000),
        ],
    );

    let msgs = run_recent_jsonl(&root, &[]);
    assert_eq!(msgs.len(), 3);
    // Oldest → newest.
    let ts: Vec<i64> = msgs
        .iter()
        .map(|m| m["timestamp"].as_i64().unwrap())
        .collect();
    assert_eq!(ts, vec![1000, 2000, 3000]);
    for m in &msgs {
        assert_eq!(m["source_scope"], json!("unstaged"));
        assert_eq!(m["source_kind"], json!("pi"));
        assert_eq!(m["role"], json!("user"));
        assert_eq!(m["session_id"].as_str().unwrap().len(), 36);
        assert_eq!(m["parts"][0]["kind"], json!("text"));
    }
    assert_eq!(msgs[0]["parts"][0]["text"], json!("first"));
    assert_eq!(msgs[2]["parts"][0]["text"], json!("third"));
}

#[test]
fn recent_shows_staged_messages_after_stage() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let pi_root = root.join("pi-store");
    std::fs::create_dir_all(pi_root.join("proj")).unwrap();
    init_recent_repo(&root, &pi_root);
    write_pi_session(
        &pi_root.join("proj").join("session.jsonl"),
        &root.display().to_string(),
        &[("m1", "first", 1000), ("m2", "second", 2000)],
    );

    atrain(&["--repo", root.to_str().unwrap(), "stage"])
        .assert()
        .success();
    let msgs = run_recent_jsonl(&root, &[]);
    assert_eq!(msgs.len(), 2);
    for m in &msgs {
        assert_eq!(m["source_scope"], json!("staged"));
    }
    assert_eq!(msgs[0]["parts"][0]["text"], json!("first"));
    assert_eq!(msgs[1]["parts"][0]["text"], json!("second"));
}

#[test]
fn recent_shows_sealed_messages_after_seal() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let pi_root = root.join("pi-store");
    std::fs::create_dir_all(pi_root.join("proj")).unwrap();
    init_recent_repo(&root, &pi_root);
    write_pi_session(
        &pi_root.join("proj").join("session.jsonl"),
        &root.display().to_string(),
        &[("m1", "first", 1000), ("m2", "second", 2000)],
    );

    atrain(&["--repo", root.to_str().unwrap(), "stage"])
        .assert()
        .success();
    atrain(&["--repo", root.to_str().unwrap(), "seal"])
        .assert()
        .success();
    // Seal removes the staging fragments; the query DB rebuilds itself on
    // connect, so the sealed tier is the only one left.
    let msgs = run_recent_jsonl(&root, &[]);
    assert_eq!(msgs.len(), 2);
    for m in &msgs {
        assert_eq!(m["source_scope"], json!("sealed"));
        assert_eq!(m["parts"][0]["kind"], json!("text"));
    }
    assert_eq!(msgs[0]["parts"][0]["text"], json!("first"));
    assert_eq!(msgs[1]["parts"][0]["text"], json!("second"));
}

#[test]
fn recent_dedupes_messages_present_in_multiple_tiers() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let pi_root = root.join("pi-store");
    std::fs::create_dir_all(pi_root.join("proj")).unwrap();
    init_recent_repo(&root, &pi_root);
    write_pi_session(
        &pi_root.join("proj").join("session.jsonl"),
        &root.display().to_string(),
        &[("m1", "first", 1000), ("m2", "second", 2000)],
    );
    atrain(&["--repo", root.to_str().unwrap(), "stage"])
        .assert()
        .success();
    atrain(&["--repo", root.to_str().unwrap(), "seal"])
        .assert()
        .success();
    // Reset the cursors: the file becomes "unstaged" again while the sealed
    // tier still holds the same messages (canonical ids match), so every
    // message exists in two tiers and must appear exactly once — sealed.
    atrain(&["--repo", root.to_str().unwrap(), "cache", "cursors"])
        .assert()
        .success();
    let msgs = run_recent_jsonl(&root, &[]);
    assert_eq!(msgs.len(), 2, "each message must appear exactly once");
    for m in &msgs {
        assert_eq!(m["source_scope"], json!("sealed"));
    }
}

#[test]
fn recent_applies_limit_since_until_source_and_session_filters() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let pi_root = root.join("pi-store");
    std::fs::create_dir_all(pi_root.join("proj")).unwrap();
    init_recent_repo(&root, &pi_root);
    write_pi_session(
        &pi_root.join("proj").join("session.jsonl"),
        &root.display().to_string(),
        &[
            ("m1", "a", 1000),
            ("m2", "b", 2000),
            ("m3", "c", 3000),
            ("m4", "d", 4000),
            ("m5", "e", 5000),
        ],
    );

    // --limit keeps the newest N (oldest → newest order preserved).
    let msgs = run_recent_jsonl(&root, &["--limit", "2"]);
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["timestamp"], json!(4000));
    assert_eq!(msgs[1]["timestamp"], json!(5000));
    // -n is the short form.
    assert_eq!(run_recent_jsonl(&root, &["-n", "1"]).len(), 1);
    // --since / --until are inclusive epoch-ms bounds.
    assert_eq!(run_recent_jsonl(&root, &["--since", "3000"]).len(), 3);
    assert_eq!(run_recent_jsonl(&root, &["--until", "2000"]).len(), 2);
    assert_eq!(
        run_recent_jsonl(&root, &["--since", "2000", "--until", "4000"]).len(),
        3
    );
    // --source filters by canonical kind.
    assert!(run_recent_jsonl(&root, &["--source", "pig"]).is_empty());
    assert_eq!(run_recent_jsonl(&root, &["--source", "pi"]).len(), 5);
    // --session matches session-id prefixes.
    let full = run_recent_jsonl(&root, &[])[0]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let prefix: String = full.chars().take(8).collect();
    assert_eq!(run_recent_jsonl(&root, &["--session", &prefix]).len(), 5);
    let other = match prefix.strip_prefix('0') {
        Some(rest) => format!("1{rest}"),
        None => format!("0{prefix}"),
    };
    assert!(run_recent_jsonl(&root, &["--session", &other]).is_empty());
}

#[test]
fn recent_no_tui_conflicts_with_json() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success();
    atrain(&[
        "--repo",
        root.to_str().unwrap(),
        "recent",
        "--no-tui",
        "--json",
    ])
    .assert()
    .code(2);
}

#[test]
fn recent_falls_back_to_plain_document_without_a_tty() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let pi_root = root.join("pi-store");
    std::fs::create_dir_all(pi_root.join("proj")).unwrap();
    init_recent_repo(&root, &pi_root);
    write_pi_session(
        &pi_root.join("proj").join("session.jsonl"),
        &root.display().to_string(),
        &[("m1", "hello-recent", 1000)],
    );

    // assert_cmd runs without a TTY: recent must not try to open the viewer,
    // it prints the document on stdout and notes the fallback on stderr.
    let out = atrain(&["--repo", root.to_str().unwrap(), "recent"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8_lossy(&out).to_string();
    assert!(text.contains("hello-recent"), "{text}");
    assert!(text.contains("[unstaged]"), "{text}");
    assert!(text.contains("pi"), "{text}");
    let err = atrain(&["--repo", root.to_str().unwrap(), "recent"])
        .assert()
        .success()
        .get_output()
        .stderr
        .clone();
    let err = String::from_utf8_lossy(&err).to_string();
    assert!(err.contains("not a terminal"), "{err}");
}

#[test]
fn recent_on_a_repo_with_no_sources_outputs_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    atrain(&["--repo", root.to_str().unwrap(), "init"])
        .assert()
        .success();
    // Disable every source (same trick the scan test uses) so recent never
    // touches the real ~/.pi or ~/.pig stores.
    let manifest = root.join("atrain").join("atrain.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, text.replace("enabled = true", "enabled = false")).unwrap();

    assert!(run_recent_jsonl(root, &[]).is_empty());
    // Plain mode: no document lines, just the summary on stderr.
    let out = atrain(&["--repo", root.to_str().unwrap(), "recent", "--no-tui"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert!(out.is_empty(), "expected empty stdout: {:?}", out);
}
