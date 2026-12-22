//! CLI integration tests (P1-8): init, seal, status, doctor, verify,
//! query rebuild, ls, show — plus the JSON envelope and exit codes.

use assert_cmd::Command;
use serde_json::Value;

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
