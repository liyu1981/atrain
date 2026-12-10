//! Command implementations for the `atrain` CLI.
//!
//! Human output goes to stdout/stderr; `--json` output is assembled by
//! `main.rs` from the returned `serde_json::Value` data.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use atrain_core::archive;
use atrain_core::catalog::{self, SessionCatalogEntry, ShardIndexEntry};
use atrain_core::config::Repo;
use atrain_core::error::{Error, Result};
use atrain_core::ids;
use atrain_core::model::{
    MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionRecord, Usage,
};
use atrain_core::query::QueryDb;
use atrain_core::seal::{self, SealReport};
use atrain_core::staging::{SessionFragment, StagingStore};
use atrain_core::util::epoch_ms_to_rfc3339;

const DEFAULT_MANIFEST: &str = include_str!("../../../atrain.toml");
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

    let manifest_path = root.join("atrain.toml");
    if !manifest_path.exists() {
        std::fs::write(&manifest_path, DEFAULT_MANIFEST)?;
        created.push("atrain.toml".into());
    }

    let gitignore = root.join(".gitignore");
    let ignore_text = std::fs::read_to_string(&gitignore).unwrap_or_default();
    if !ignore_text.lines().any(|l| l.trim() == "/.atrain/") {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&gitignore)?;
        writeln!(f, "\n# atrain local state\n/.atrain/\n*.db-wal\n*.db-shm\n")?;
        created.push(".gitignore entries".into());
    }

    let gitattributes = root.join(".gitattributes");
    if !gitattributes.exists() {
        std::fs::write(&gitattributes, DEFAULT_GITATTRIBUTES)?;
        created.push(".gitattributes".into());
    }

    for name in [
        "atrain.index.jsonl",
        "atrain.sessions.jsonl",
        "annotations.jsonl",
        "media.index.jsonl",
    ] {
        let path = root.join(name);
        if !path.exists() {
            std::fs::write(&path, "")?;
            created.push(name.into());
        }
    }

    // Local state directories + instance ID.
    let repo = Repo::open(&root)?;
    repo.ensure_local_dirs()?;
    repo.instance_id()?;

    if git_lfs {
        let lfs = std::process::Command::new("git")
            .args(["lfs", "install"])
            .output();
        match lfs {
            Ok(out) if out.status.success() => {
                for pattern in ["/shards/**/*.jsonl.zst", "/media/**/*.pack.zst"] {
                    let _ = std::process::Command::new("git")
                        .args(["lfs", "track", pattern])
                        .current_dir(&root)
                        .output();
                }
            }
            _ => warnings.push("git-lfs not available; skipped `git lfs install`".into()),
        }
    }

    if !quiet && !json_mode {
        println!("initialized atrain archive at {}", root.display());
        for c in &created {
            println!("  created {c}");
        }
        for w in &warnings {
            eprintln!("warning: {w}");
        }
    }
    Ok(json!({"root": root.display().to_string(), "created": created, "warnings": warnings}))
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
    quiet: bool,
    json_mode: bool,
) -> Result<Value> {
    let report: SealReport = seal::seal_staged(repo, max_sessions, dry_run)?;
    if report.shards.is_empty() && !dry_run {
        if !quiet && !json_mode {
            println!("nothing to seal");
        }
        return Ok(json!({"sealed": 0, "sessions": 0, "dry_run": false}));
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
        println!(
            "sealed {} session(s) into {} shard(s), {} uncompressed / {} compressed bytes",
            report.sessions_sealed,
            report.shards.len(),
            report.uncompressed_bytes,
            report.compressed_bytes
        );
    }
    Ok(json!({
        "sealed": if dry_run { 0 } else { report.shards.len() },
        "sessions": report.sessions_sealed,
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
    }))
}

pub fn status(repo: &Repo, json_mode: bool) -> Result<Value> {
    let store = StagingStore::new(repo)?;
    let staging = store.stats()?;
    let index = catalog::read_entries::<ShardIndexEntry>(&repo.index_path()).unwrap_or_default();
    let sessions =
        catalog::read_entries::<SessionCatalogEntry>(&repo.sessions_path()).unwrap_or_default();

    let shard_bytes = dir_size(&repo.shard_dir())?;
    let query: Option<Value> = if repo.query_db_path().exists() {
        let db = QueryDb::open(&repo.query_db_path())?;
        let c = db.counts()?;
        Some(json!({
            "shards": c.shards, "sessions": c.sessions,
            "messages": c.messages, "parts": c.parts,
        }))
    } else {
        None
    };

    let mut warnings = Vec::new();
    if staging.sessions > 0 && staging.bytes >= repo.manifest.seal.shard_target_uncompressed_bytes {
        warnings.push(format!(
            "staging ({} bytes) has reached the seal trigger ({} bytes); run `atrain seal`",
            staging.bytes, repo.manifest.seal.shard_target_uncompressed_bytes
        ));
    }
    if let Some(q) = &query {
        let applied = q["shards"].as_u64().unwrap_or(0);
        if applied < index.len() as u64 {
            warnings.push(format!(
                "query db has {applied} shard(s) but the index has {}; run `atrain query rebuild` or `atrain sync`",
                index.len()
            ));
        }
    }

    let data = json!({
        "repo": repo.root.display().to_string(),
        "staging": {"sessions": staging.sessions, "bytes": staging.bytes, "records": staging.records},
        "seal_trigger_bytes": repo.manifest.seal.shard_target_uncompressed_bytes,
        "shards_indexed": index.len(),
        "shard_dir_bytes": shard_bytes,
        "session_catalog_entries": sessions.len(),
        "query_db": query,
        "warnings": warnings,
    });
    if !json_mode {
        println!("{}", serde_json::to_string_pretty(&data)?);
    }
    Ok(data)
}

pub fn doctor(
    repo: &Repo,
    fix: bool,
    quiet: bool,
    json_mode: bool,
) -> Result<(Value, Vec<String>)> {
    let mut checks: Vec<(String, bool, String)> = Vec::new(); // (name, ok, detail)
    let mut warnings = Vec::new();

    // Manifest parsed (we got here, so yes).
    checks.push((
        "manifest".into(),
        true,
        repo.root.join("atrain.toml").display().to_string(),
    ));

    // Local state dirs.
    let atrain_dir = repo.atrain_dir();
    if atrain_dir.is_dir() {
        checks.push((".atrain/".into(), true, atrain_dir.display().to_string()));
    } else if fix {
        repo.ensure_local_dirs()?;
        checks.push((".atrain/".into(), true, "created".into()));
    } else {
        checks.push((
            ".atrain/".into(),
            false,
            "missing (run `atrain doctor --fix`)".into(),
        ));
    }

    // .gitignore covers /.atrain/.
    let gitignore = repo.root.join(".gitignore");
    let covered = std::fs::read_to_string(&gitignore)
        .map(|t| t.lines().any(|l| l.trim() == "/.atrain/"))
        .unwrap_or(false);
    if covered {
        checks.push((".gitignore".into(), true, "/.atrain/ ignored".into()));
    } else if fix {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&gitignore)?;
        writeln!(f, "\n# atrain local state\n/.atrain/\n*.db-wal\n*.db-shm\n")?;
        checks.push((".gitignore".into(), true, "appended /.atrain/".into()));
    } else {
        checks.push((".gitignore".into(), false, "/.atrain/ not ignored".into()));
    }

    // Instance ID.
    match repo.instance_id() {
        Ok(_) => checks.push(("instance.toml".into(), true, "present".into())),
        Err(e) => checks.push(("instance.toml".into(), false, e.to_string())),
    }

    // Catalogs parse.
    let index = match catalog::read_entries::<ShardIndexEntry>(&repo.index_path()) {
        Ok(v) => {
            checks.push((
                "atrain.index.jsonl".into(),
                true,
                format!("{} entries", v.len()),
            ));
            Some(v)
        }
        Err(e) => {
            checks.push(("atrain.index.jsonl".into(), false, e.to_string()));
            None
        }
    };
    match catalog::read_entries::<SessionCatalogEntry>(&repo.sessions_path()) {
        Ok(v) => checks.push((
            "atrain.sessions.jsonl".into(),
            true,
            format!("{} entries", v.len()),
        )),
        Err(e) => checks.push(("atrain.sessions.jsonl".into(), false, e.to_string())),
    };

    // Indexed shards exist on disk.
    if let Some(index) = &index {
        let mut missing = 0;
        for e in index {
            if !repo.root.join(&e.path).is_file() {
                missing += 1;
            }
        }
        if missing == 0 {
            checks.push((
                "shard files".into(),
                true,
                format!("{} present", index.len()),
            ));
        } else {
            checks.push(("shard files".into(), false, format!("{missing} missing")));
            warnings.push("run `atrain sync` or `atrain verify` for details".into());
        }
    }

    // Query DB staleness.
    if repo.query_db_path().exists() {
        let db = QueryDb::open(&repo.query_db_path())?;
        let c = db.counts()?;
        let indexed = index.map(|v| v.len() as u64).unwrap_or(0);
        if c.shards < indexed {
            warnings.push(format!(
                "query db stale: {} of {indexed} shards applied",
                c.shards
            ));
        }
        checks.push((
            "query.db".into(),
            true,
            format!("{} shards applied", c.shards),
        ));
    } else {
        checks.push((
            "query.db".into(),
            false,
            "missing (run `atrain query rebuild`)".into(),
        ));
    }

    // Stale locks.
    let locks_dir = atrain_dir.join("locks");
    if locks_dir.is_dir() {
        let locks: Vec<String> = std::fs::read_dir(&locks_dir)?
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        if locks.is_empty() {
            checks.push(("locks".into(), true, "none held".into()));
        } else {
            warnings.push(format!("lock files present (possibly stale): {locks:?}"));
        }
    }

    let failed = checks.iter().filter(|(_, ok, _)| !ok).count();
    if !quiet && !json_mode {
        for (name, ok, detail) in &checks {
            println!("[{}] {name}: {detail}", if *ok { "ok" } else { "FAIL" });
        }
        for w in &warnings {
            eprintln!("warning: {w}");
        }
        println!(
            "{}",
            if failed == 0 {
                "doctor: all checks passed"
            } else {
                "doctor: checks failed"
            }
        );
    }
    let data = json!({
        "ok": failed == 0,
        "checks": checks.into_iter().map(|(name, ok, detail)| json!({"name": name, "ok": ok, "detail": detail})).collect::<Vec<_>>(),
        "warnings": warnings,
    });
    Ok((data, warnings))
}

pub fn verify(repo: &Repo, quiet: bool, json_mode: bool) -> Result<Value> {
    let index = catalog::read_entries::<ShardIndexEntry>(&repo.index_path())?;
    let sessions = catalog::read_entries::<SessionCatalogEntry>(&repo.sessions_path())?;
    let mut warnings = Vec::new();
    let mut verified = 0;

    let mut index = catalog::dedupe_index(index)?;
    index.sort_by(|a, b| a.shard_id.cmp(&b.shard_id));

    for entry in &index {
        let path = repo.root.join(&entry.path);
        if !path.is_file() {
            return Err(Error::Integrity(format!(
                "indexed shard missing on disk: {}",
                entry.path
            )));
        }
        archive::verify_shard_file(
            repo,
            &path,
            Some(&entry.file_sha256),
            Some(&entry.logical_sha256),
        )
        .map_err(|e| Error::Integrity(format!("{}: {e}", entry.path)))?;
        verified += 1;
        if !quiet && !json_mode {
            println!("[ok] {} ({} sessions)", entry.shard_id, entry.session_count);
        }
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
    let stats = QueryDb::rebuild(repo)?;
    if !quiet && !json_mode {
        println!(
            "rebuilt query db: {} shard(s), {} sessions, {} messages, {} parts",
            stats.shards_applied, stats.sessions, stats.messages, stats.parts
        );
    }
    Ok(json!({
        "shards_applied": stats.shards_applied,
        "sessions": stats.sessions,
        "messages": stats.messages,
        "parts": stats.parts,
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

fn dir_size(dir: &Path) -> Result<u64> {
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(meta) = std::fs::metadata(&path) {
                total += meta.len();
            }
        }
    }
    Ok(total)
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
    let index = catalog::read_entries::<ShardIndexEntry>(&repo.index_path())?;
    let sessions = catalog::read_entries::<SessionCatalogEntry>(&repo.sessions_path())?;
    let total_uncompressed: u64 = index.iter().map(|s| s.uncompressed_bytes).sum();
    let total_compressed: u64 = index.iter().map(|s| s.bytes).sum();
    let total_records: u64 = index.iter().map(|s| s.record_count).sum();
    let media_bytes = dir_size(&repo.root.join(&repo.manifest.archive.media_dir)).unwrap_or(0);

    // Rollups come from the query DB when materialized (P4-3); they are
    // derived, so a missing DB simply omits them rather than failing.
    let rollups = if repo.query_db_path().exists() {
        let conn = QueryDb::connect(repo)?;
        use atrain_core::rollup;
        Some(json!({
            "sessions_by_day": rollup::sessions_by_day(&conn)?,
            "messages_by_day": rollup::messages_by_day(&conn)?,
            "by_source": rollup::by_source(&conn)?,
            "by_project": rollup::by_project(&conn)?,
            "by_model": rollup::by_model(&conn)?,
            "tool_usage": rollup::tool_usage(&conn)?,
        }))
    } else {
        None
    };

    let data = json!({
        "shards": index.len(),
        "sessions": sessions.len(),
        "records": total_records,
        "uncompressed_bytes": total_uncompressed,
        "compressed_bytes": total_compressed,
        "media_bytes": media_bytes,
        "compression_ratio": if total_uncompressed > 0 {
            total_compressed as f64 / total_uncompressed as f64
        } else {
            0.0
        },
        "rollups": rollups,
    });

    if !json_mode {
        println!("archive stats:");
        println!("  shards: {}", index.len());
        println!("  sessions: {}", sessions.len());
        println!("  records: {total_records}");
        println!(
            "  storage: {} uncompressed / {} compressed ({:.1}%) / {} media",
            human_bytes(total_uncompressed),
            human_bytes(total_compressed),
            human_bytes(media_bytes),
            if total_uncompressed > 0 {
                total_compressed as f64 / total_uncompressed as f64 * 100.0
            } else {
                0.0
            }
        );
        if let Some(r) = &rollups
            && let Some(tools) = r["tool_usage"].as_array()
            && !tools.is_empty()
        {
            println!("  tool usage:");
            for t in tools {
                println!(
                    "    {}: {} call(s), {} error(s)",
                    t["tool"].as_str().unwrap_or("?"),
                    t["calls"].as_u64().unwrap_or(0),
                    t["errors"].as_u64().unwrap_or(0)
                );
            }
        }
    }
    Ok(data)
}

/// P4-4 export args for `atrain export`.
pub struct ExportArgs {
    pub session: Option<String>,
    pub format: String,
    pub canonical: bool,
    pub out: Option<PathBuf>,
    pub source: Option<String>,
    pub model: Option<String>,
    pub max_sessions: u64,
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

fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut val = n as f64;
    let mut unit = 0;
    while val >= 1024.0 && unit < UNITS.len() - 1 {
        val /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} {}", UNITS[0])
    } else {
        format!("{val:.1} {}", UNITS[unit])
    }
}
