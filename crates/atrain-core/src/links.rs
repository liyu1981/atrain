//! Commit ↔ conversation mention map (doc/commit-session-link-research.md,
//! approach M).
//!
//! Scans the human-visible text of canonical parts inside sealed shards for
//! hex tokens that look like commit hashes, validates them against the repo's
//! git history, and emits two generated files under `links/`:
//!
//! - `messages.jsonl`: one line per mentioning message,
//!   `{message_id, session_id, ts, mentions: [{token, form, sha, kind}]}`
//! - `commits.jsonl`: the reverse map,
//!   `{sha, subject, date, parents, committer, messages: [{session_id, message_id}, …]}` —
//!   `date` is the ISO-8601 commit date and `parents` the parent shas, both
//!   stamped from one `git log --all` pass so viewers can order history (and
//!   show lineage) without a git round-trip; `committer` is the 8-char hash
//!   of the commit's author when that author is registered in
//!   `atrain/atrain.toml` (empty otherwise).
//!
//! Matching is lexical + vocabulary-validated, never fuzzy: long forms must
//! be exactly-40 hex runs present in `git rev-list --all`; short forms (7–12
//! hex runs) resolve only when the prefix is unique among commits. Boundary-
//! aware lookarounds make the scan language-agnostic and exclude sha256 runs.
//! v1 rescans every shard per run; the per-session incremental cache is a
//! documented follow-up.

use std::collections::BTreeMap;
use std::path::Path;

use regex::Regex;
use serde_json::{Value, json};
use walkdir::WalkDir;

use crate::error::{Error, Result};

/// Maximal hex runs of >=7 chars. The run *is* the boundary: lookarounds are
/// unnecessary (and unsupported by the regex crate), and length classification
/// splits forms — exactly 40 = long, 7..=12 = short, anything else (5-runs
/// never match, 64-runs are sha256, 13-runs are noise) is dropped.
pub const RUN_RE: &str = "[0-9a-fA-F]{7,}";

/// One hash-like token found in message text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    /// Token as written, lowercased.
    pub token: String,
    /// `"long"` (40 hex) or `"short"` (7–12 hex).
    pub form: &'static str,
    /// Resolved commit sha, or null when unresolved/ambiguous.
    pub sha: Option<String>,
    /// `"url"` when the token sits right after `/commit/`, else `"text"`.
    pub kind: &'static str,
}

/// All mentions found in one conversation message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageMentions {
    pub message_id: String,
    pub session_id: Option<String>,
    pub ts: Option<i64>,
    pub mentions: Vec<Mention>,
}

/// A message reference used in links is always session scoped.
pub type MessageRef = (String, String); // (session_id, message_id)

/// Internal map key for a session-scoped message identity.
pub fn message_key(session_id: &str, message_id: &str) -> String {
    format!("{session_id}\0{message_id}")
}

/// Sorted commit shas the map resolves against (doc rev 3, step 1).
#[derive(Debug, Clone, Default)]
pub struct CommitVocab {
    shas: Vec<String>,
}

impl CommitVocab {
    /// The repo's commit vocabulary from `git rev-list --all`.
    pub fn from_git(repo: &Path) -> Result<Self> {
        let out = std::process::Command::new("git")
            .args(["rev-list", "--all"])
            .current_dir(repo)
            .output()
            .map_err(|e| Error::Io(std::io::Error::other(format!("git rev-list: {e}"))))?;
        if !out.status.success() {
            return Err(Error::Io(std::io::Error::other(format!(
                "git rev-list failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))));
        }
        let mut shas: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_string)
            .collect();
        shas.sort();
        shas.dedup();
        Ok(Self { shas })
    }

    /// Test vocabulary from explicit shas (tests).
    pub fn from_shas(shas: &[&str]) -> Self {
        let mut v: Vec<String> = shas.iter().map(|s| (*s).to_string()).collect();
        v.sort();
        v.dedup();
        Self { shas: v }
    }

    /// Long-form membership: exact sha in the vocabulary.
    pub fn contains(&self, sha: &str) -> bool {
        self.shas.binary_search(&sha.to_string()).is_ok()
    }

    /// Short-form resolution: unique prefix wins (git's abbreviation rule);
    /// ambiguous or unknown prefixes yield None.
    pub fn resolve_short(&self, token: &str) -> Option<String> {
        let start = self.shas.partition_point(|s| s.as_str() < token);
        let mut found: Option<&String> = None;
        for s in &self.shas[start..] {
            if !s.starts_with(token) {
                break;
            }
            if found.is_some() {
                return None;
            }
            found = Some(s);
        }
        found.cloned()
    }
}

/// One extracted candidate token before resolution.
struct RawToken {
    start: usize,
    token: String,
    form: &'static str,
    url: bool,
}

/// Hex-run extraction over one text, classified by run length. No word
/// boundaries are involved, so CJK- or emoji-adjacent tokens still match.
fn extract_tokens(text: &str, run: &Regex) -> Vec<RawToken> {
    run.find_iter(text)
        .filter_map(|m| {
            let len = m.as_str().len();
            let form = if len == 40 {
                Some("long")
            } else if (7..=12).contains(&len) {
                Some("short")
            } else {
                None
            }?;
            Some(RawToken {
                start: m.start(),
                token: m.as_str().to_ascii_lowercase(),
                form,
                url: text[..m.start()].ends_with("/commit/"),
            })
        })
        .collect()
}

/// Resolve raw candidates against the vocabulary; unresolved tokens are
/// dropped (the reverse map only ever carries validated shas).
fn resolve_tokens(tokens: Vec<RawToken>, vocab: &CommitVocab) -> Vec<(Mention, usize)> {
    let mut out = Vec::new();
    for t in tokens {
        let sha = if t.form == "long" {
            vocab.contains(&t.token).then(|| t.token.clone())
        } else {
            vocab.resolve_short(&t.token)
        };
        if sha.is_none() {
            continue;
        }
        out.push((
            Mention {
                token: t.token,
                form: t.form,
                sha,
                kind: if t.url { "url" } else { "text" },
            },
            t.start,
        ));
    }
    out
}

/// Scan every sealed shard under `<repo>/atrain/shards` for validated commit
/// mentions, aggregated per (session id, message id) (deterministic order).
pub fn scan_shards(repo: &Path, vocab: &CommitVocab) -> Result<Vec<MessageMentions>> {
    let run = Regex::new(RUN_RE).expect("valid run regex");
    // (session_id, message_id) -> timestamp from message records; parts follow.
    let mut messages: BTreeMap<MessageRef, Option<i64>> = BTreeMap::new();
    let mut mentions: PendingMentions = BTreeMap::new();

    let shards = repo.join("atrain").join("shards");
    if shards.is_dir() {
        for entry in WalkDir::new(&shards).follow_links(false) {
            let entry = entry.map_err(|e| Error::Io(std::io::Error::other(e)))?;
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if !path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.ends_with(".jsonl.zst"))
            {
                continue;
            }
            let file = std::fs::File::open(path)?;
            let mut decoder = zstd::Decoder::new(file).map_err(|e| {
                Error::Io(std::io::Error::other(format!("{}: {e}", path.display())))
            })?;
            let mut reader = std::io::BufReader::new(&mut decoder);
            let mut line = String::new();
            loop {
                line.clear();
                let n = std::io::BufRead::read_line(&mut reader, &mut line)?;
                if n == 0 {
                    break;
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let rec: Value = match serde_json::from_str(trimmed) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let rec_type = rec.get("v").and_then(Value::as_u64);
                let kind = rec.get("kind").and_then(Value::as_str);
                match kind {
                    Some(_) => {
                        // Part record: scan its human-visible text only.
                        let Some(message_id) = rec.get("message_id").and_then(Value::as_str) else {
                            continue;
                        };
                        let Some(text) = rec.get("text").and_then(Value::as_str) else {
                            continue;
                        };
                        if text.is_empty() {
                            continue;
                        }
                        let session_id = rec
                            .get("session_id")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        let Some(session_id) = session_id else {
                            continue;
                        };
                        let key = (session_id.clone(), message_id.to_string());
                        let resolved = resolve_tokens(extract_tokens(text, &run), vocab);
                        if resolved.is_empty() {
                            continue;
                        }
                        let ts = messages.get(&key).copied().flatten();
                        let entry = mentions.entry(key).or_insert((ts, Vec::new()));
                        entry.1.extend(resolved);
                    }
                    None => {
                        // Not a part; look for message records carrying ts.
                        if rec_type.is_some()
                            && rec.get("role").is_some()
                            && let Some(id) = rec.get("id").and_then(Value::as_str)
                            && let Some(session_id) = rec.get("session_id").and_then(Value::as_str)
                        {
                            messages.insert(
                                (session_id.to_string(), id.to_string()),
                                rec.get("timestamp").and_then(Value::as_i64),
                            );
                        }
                    }
                }
            }
        }
    }

    let mut out: Vec<MessageMentions> = Vec::new();
    for ((session_id, message_id), (ts, mut resolved)) in mentions {
        resolved.sort_by_key(|(_, start)| *start);
        out.push(MessageMentions {
            message_id,
            session_id: Some(session_id),
            ts,
            mentions: resolved.into_iter().map(|(m, _)| m).collect(),
        });
    }
    Ok(out)
}

/// (session_id, message_id) -> (timestamp, resolved mentions with positions).
type PendingMentions = BTreeMap<MessageRef, (Option<i64>, Vec<(Mention, usize)>)>;

/// What a links run produced.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LinksReport {
    pub messages: usize,
    pub commits: usize,
    pub mentions: usize,
    pub out_dir: String,
}

/// Scan + write `messages.jsonl` and `commits.jsonl` under
/// `<repo>/atrain/links` (default) or `<repo>/<out>`.
///
/// Errors when the repo has no sealed shards: an empty map is meaningless and
/// silently writing one would mask a misconfigured repo.
/// True when the repo has at least one sealed shard file.
pub fn any_shards(repo: &Path) -> bool {
    let shards = repo.join("atrain").join("shards");
    shards.is_dir()
        && WalkDir::new(&shards)
            .into_iter()
            .filter_map(std::result::Result::ok)
            .any(|e| {
                e.file_type().is_file()
                    && e.path()
                        .file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.ends_with(".jsonl.zst"))
            })
}

pub fn run(repo: &Path, out_rel: Option<&str>) -> Result<LinksReport> {
    if !any_shards(repo) {
        return Err(Error::Config(
            "no sealed shards found under atrain/shards; stage and commit sessions first".into(),
        ));
    }
    let vocab = CommitVocab::from_git(repo)?;
    let messages = scan_shards(repo, &vocab)?;
    let out_dir = match out_rel {
        Some(out) => repo.join(out),
        None => repo.join("atrain").join("links"),
    };
    std::fs::create_dir_all(&out_dir)?;

    // Forward map.
    let mut forward = String::new();
    let mut mention_count = 0usize;
    for m in &messages {
        mention_count += m.mentions.len();
        let line = json!({
            "message_id": m.message_id,
            "session_id": m.session_id,
            "ts": m.ts,
            "mentions": m.mentions.iter().map(|x| json!({
                "token": x.token,
                "form": x.form,
                "sha": x.sha,
                "kind": x.kind,
            })).collect::<Vec<_>>(),
        });
        forward.push_str(&serde_json::to_string(&line)?);
        forward.push('\n');
    }
    std::fs::write(out_dir.join("messages.jsonl"), forward)?;

    // Reverse map: sha -> sorted session-scoped message refs.
    let mut reverse: BTreeMap<String, Vec<MessageRef>> = BTreeMap::new();
    for m in &messages {
        for x in &m.mentions {
            if let Some(sha) = &x.sha {
                reverse.entry(sha.clone()).or_default().push((
                    m.session_id.clone().unwrap_or_default(),
                    m.message_id.clone(),
                ));
            }
        }
    }
    let commit_count = reverse.len();
    // Subjects, dates and parents ride along so a single commits.jsonl
    // download gives viewers (and the web graph) a glanceable, orderable
    // history without a git round-trip. Rows sort newest-commit-date first.
    let meta = commit_meta(repo);
    /// One commits.jsonl row: (sha, session-scoped message refs, subject, date, parents,
    /// committer hash).
    type CommitRow = (String, Vec<MessageRef>, String, String, Vec<String>, String);
    let mut rows: Vec<CommitRow> = reverse
        .into_iter()
        .map(|(sha, mut ids)| {
            ids.sort();
            ids.dedup();
            let m = meta.get(&sha);
            (
                sha.clone(),
                ids,
                m.map(|m| m.subject.clone()).unwrap_or_default(),
                m.map(|m| m.date.clone()).unwrap_or_default(),
                m.map(|m| m.parents.clone()).unwrap_or_default(),
                m.map(|m| m.committer.clone()).unwrap_or_default(),
            )
        })
        .collect();
    rows.sort_by(|a, b| b.3.cmp(&a.3).then(a.0.cmp(&b.0)));
    let mut reverse_text = String::new();
    for (sha, ids, subject, date, parents, committer) in rows {
        let line = json!({
            "sha": sha,
            "subject": subject,
            "date": date,
            "parents": parents,
            "committer": committer,
            "messages": ids.into_iter().map(|(session_id, message_id)| json!({
                "session_id": session_id,
                "message_id": message_id,
            })).collect::<Vec<_>>(),
        });
        reverse_text.push_str(&serde_json::to_string(&line)?);
        reverse_text.push('\n');
    }
    std::fs::write(out_dir.join("commits.jsonl"), reverse_text)?;

    Ok(LinksReport {
        messages: messages.len(),
        commits: commit_count,
        mentions: mention_count,
        out_dir: out_dir.display().to_string(),
    })
}

/// Loaded mention maps for UI consumers: forward (message -> mentions),
/// reverse (commit -> session-scoped message refs), plus commit subjects.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LinksData {
    /// Keyed by [`message_key`] so a bare message ID cannot alias another session.
    pub by_message: BTreeMap<String, Vec<Mention>>,
    pub by_commit: BTreeMap<String, Vec<MessageRef>>,
    /// Commit sha -> subject line (one `git log` pass; empty off-git).
    pub subjects: BTreeMap<String, String>,
}

/// Commit subjects for the whole repo in one `git log` pass
/// (`%H %x1f %s`); missing/non-git repos yield an empty map.
pub fn commit_subjects(repo: &Path) -> BTreeMap<String, String> {
    commit_meta(repo)
        .into_iter()
        .map(|(sha, meta)| (sha, meta.subject))
        .collect()
}

/// Per-commit metadata stamped into commits.jsonl: subject, ISO-8601 commit
/// date, parent shas, and the committer hash (the commit author's registered
/// `[[authors]]` hash from `atrain/atrain.toml`, empty when unregistered).
/// One `git log --all` pass; empty off-git.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommitMeta {
    pub subject: String,
    pub date: String,
    pub parents: Vec<String>,
    pub committer: String,
}

/// Minimal `atrain.toml` view for committer resolution — only `[[authors]]`
/// matters here, so an unknown or partial manifest never breaks the scan.
#[derive(serde::Deserialize)]
struct ManifestAuthors {
    #[serde(default)]
    authors: Vec<AuthorRow>,
}

#[derive(serde::Deserialize)]
struct AuthorRow {
    #[serde(default)]
    name: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    hash: String,
}

fn manifest_authors(repo: &Path) -> Vec<AuthorRow> {
    std::fs::read_to_string(repo.join("atrain").join("atrain.toml"))
        .ok()
        .and_then(|text| toml::from_str::<ManifestAuthors>(&text).ok())
        .map(|m| m.authors)
        .unwrap_or_default()
}

/// The registered committer hash whose author email matches the git author,
/// or empty when the author is not in `atrain.toml`. Emails compare
/// case-insensitively; the recorded hash (computed as `blake3(name|email)`
/// at registration) is echoed verbatim, and recomputed when a legacy entry
/// lacks one.
fn committer_hash(authors: &[AuthorRow], email: &str) -> String {
    let email = email.trim().to_ascii_lowercase();
    authors
        .iter()
        .find(|a| !email.is_empty() && a.email.trim().to_ascii_lowercase() == email)
        .map(|a| {
            if a.hash.is_empty() {
                crate::util::blake3_hex(format!("{}|{}", a.name, a.email).as_bytes())
                    .get(..8)
                    .unwrap_or("00000000")
                    .to_string()
            } else {
                a.hash.clone()
            }
        })
        .unwrap_or_default()
}

pub fn commit_meta(repo: &Path) -> BTreeMap<String, CommitMeta> {
    let mut out = BTreeMap::new();
    let Ok(output) = std::process::Command::new("git")
        .args([
            "log",
            "--all",
            "--format=%H%x1f%cI%x1f%P%x1f%an%x1f%ae%x1f%s",
        ])
        .current_dir(repo)
        .output()
    else {
        return out;
    };
    if !output.status.success() {
        return out;
    }
    let authors = manifest_authors(repo);
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        // Subject stays last so a stray \x1f inside it can only degrade the
        // subject, never shift the structured fields.
        let mut fields = line.splitn(6, '\x1f');
        let (Some(sha), Some(date), Some(parents), Some(_name), Some(email), Some(subject)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        if sha.len() != 40 {
            continue;
        }
        out.insert(
            sha.to_string(),
            CommitMeta {
                subject: subject.to_string(),
                date: date.to_string(),
                parents: parents.split_whitespace().map(str::to_string).collect(),
                committer: committer_hash(&authors, email),
            },
        );
    }
    out
}

/// Load `atrain/links/{messages,commits}.jsonl`. Missing or malformed lines
/// are skipped: the maps are generated artifacts, never hard state.
pub fn load(repo: &Path) -> LinksData {
    let mut data = LinksData::default();
    let mut legacy_sessions: BTreeMap<String, Option<String>> = BTreeMap::new();
    let links_dir = repo.join("atrain").join("links");
    if let Ok(text) = std::fs::read_to_string(links_dir.join("messages.jsonl")) {
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(message_id) = v.get("message_id").and_then(Value::as_str) else {
                continue;
            };
            let session_id = v.get("session_id").and_then(Value::as_str).unwrap_or("");
            legacy_sessions
                .entry(message_id.to_string())
                .and_modify(|old| {
                    if old.as_deref() != Some(session_id) {
                        *old = None;
                    }
                })
                .or_insert_with(|| Some(session_id.to_string()));
            // Owned strings first: Mention's form/kind are `&'static str`.
            #[derive(serde::Deserialize)]
            struct RawMention {
                token: String,
                form: String,
                sha: Option<String>,
                kind: String,
            }
            let mentions: Vec<Mention> = v
                .get("mentions")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| serde_json::from_value::<RawMention>(m.clone()).ok())
                        .map(|m| Mention {
                            token: m.token,
                            form: if m.form == "long" { "long" } else { "short" },
                            sha: m.sha,
                            kind: if m.kind == "url" { "url" } else { "text" },
                        })
                        .collect()
                })
                .unwrap_or_default();
            if !mentions.is_empty() {
                data.by_message
                    .insert(message_key(session_id, message_id), mentions);
            }
        }
    }
    let mut file_subjects: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(text) = std::fs::read_to_string(links_dir.join("commits.jsonl")) {
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(sha) = v.get("sha").and_then(Value::as_str) else {
                continue;
            };
            let ids: Vec<MessageRef> = v
                .get("messages")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| {
                            if let Some(message_id) = v.as_str() {
                                let session_id = legacy_sessions.get(message_id)?.as_ref()?;
                                return Some((session_id.clone(), message_id.to_string()));
                            }
                            Some((
                                v.get("session_id")?.as_str()?.to_string(),
                                v.get("message_id")?.as_str()?.to_string(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            if !ids.is_empty() {
                data.by_commit.insert(sha.to_string(), ids);
            }
            if let Some(subject) = v.get("subject").and_then(Value::as_str)
                && !subject.is_empty()
            {
                file_subjects.insert(sha.to_string(), subject.to_string());
            }
        }
    }
    // Prefer the subjects embedded in commits.jsonl (keeps one download
    // self-contained for viewers); older map files fall back to a git pass.
    data.subjects = if file_subjects.is_empty() {
        commit_subjects(repo)
    } else {
        file_subjects
    };
    data
}

/// Run the map only when sealed shards exist; `None` when the repo has none
/// yet (fresh repo), so post-seal automation stays silent instead of noisy.
pub fn run_if_sealed(repo: &Path, out_rel: Option<&str>) -> Result<Option<LinksReport>> {
    if !any_shards(repo) {
        return Ok(None);
    }
    run(repo, out_rel).map(Some)
}

// ---------------------------------------------------------------------------
// Query-DB mirror: the same maps live in `.atrain/query.db` as tables so
// consumers query SQLite instead of re-parsing the JSONL maps per refresh.
// The DB stays derived and disposable: `atrain cache rebuild` recreates it
// from the JSONL maps (the source of truth committed to the repo).
// ---------------------------------------------------------------------------

const LINKS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS link_commits (
  sha TEXT PRIMARY KEY,
  subject TEXT NOT NULL DEFAULT '',
  date TEXT,
  parents TEXT NOT NULL DEFAULT '[]',
  messages TEXT NOT NULL DEFAULT '[]'
);
CREATE TABLE IF NOT EXISTS link_messages (
  session TEXT NOT NULL DEFAULT '',
  id TEXT NOT NULL,
  ts INTEGER,
  PRIMARY KEY (session, id)
);
CREATE TABLE IF NOT EXISTS link_mentions (
  session TEXT NOT NULL DEFAULT '',
  message_id TEXT NOT NULL,
  commit_sha TEXT,
  token TEXT NOT NULL DEFAULT '',
  form TEXT NOT NULL DEFAULT 'short',
  kind TEXT NOT NULL DEFAULT 'text'
);
CREATE INDEX IF NOT EXISTS link_mentions_sha ON link_mentions(commit_sha);
CREATE INDEX IF NOT EXISTS link_mentions_msg ON link_mentions(session, message_id);
";

fn sql_err(context: &str, e: rusqlite::Error) -> Error {
    Error::Config(format!("{context}: {e}"))
}

/// Create the link tables in an open query-db connection.
pub fn ensure_links_schema(conn: &rusqlite::Connection) -> Result<()> {
    conn.execute_batch(LINKS_SCHEMA)
        .map_err(|e| sql_err("links schema", e))
}

/// Rebuild the link tables from `atrain/links/*.jsonl`. Returns
/// `(commits, messages)`. A no-op `(0, 0)` when the query db or the links
/// directory is absent: the DB is derived, never a reason to create shards.
pub fn rebuild_query_links(repo: &Path) -> Result<(usize, usize)> {
    let links_dir = repo.join("atrain").join("links");
    let db_path = repo.join(".atrain").join("query.db");
    if !db_path.exists() || !links_dir.exists() {
        return Ok((0, 0));
    }
    let conn = rusqlite::Connection::open(&db_path).map_err(|e| sql_err("open query db", e))?;
    ensure_links_schema(&conn)?;
    conn.execute("DELETE FROM link_commits", [])
        .map_err(|e| sql_err("clear", e))?;
    conn.execute("DELETE FROM link_messages", [])
        .map_err(|e| sql_err("clear", e))?;
    conn.execute("DELETE FROM link_mentions", [])
        .map_err(|e| sql_err("clear", e))?;

    let mut commits = 0usize;
    if let Ok(text) = std::fs::read_to_string(links_dir.join("commits.jsonl")) {
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(sha) = v.get("sha").and_then(Value::as_str) else {
                continue;
            };
            let subject = v.get("subject").and_then(Value::as_str).unwrap_or("");
            let date = v.get("date").and_then(Value::as_str);
            let parents = v.get("parents").unwrap_or(&json!([])).to_string();
            let messages = v.get("messages").unwrap_or(&json!([])).to_string();
            conn.execute(
                "INSERT OR REPLACE INTO link_commits (sha, subject, date, parents, messages) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![sha, subject, date, parents, messages],
            )
            .map_err(|e| sql_err("insert commit", e))?;
            commits += 1;
        }
    }

    let mut messages = 0usize;
    if let Ok(text) = std::fs::read_to_string(links_dir.join("messages.jsonl")) {
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(id) = v.get("message_id").and_then(Value::as_str) else {
                continue;
            };
            let session = v.get("session_id").and_then(Value::as_str).unwrap_or("");
            let ts = v.get("ts").and_then(Value::as_i64);
            conn.execute(
                "INSERT OR REPLACE INTO link_messages (id, session, ts) VALUES (?1, ?2, ?3)",
                rusqlite::params![id, session, ts],
            )
            .map_err(|e| sql_err("insert message", e))?;
            messages += 1;
            let Some(mentions) = v.get("mentions").and_then(Value::as_array) else {
                continue;
            };
            for m in mentions {
                let token = m.get("token").and_then(Value::as_str).unwrap_or("");
                let form = m.get("form").and_then(Value::as_str).unwrap_or("short");
                let kind = m.get("kind").and_then(Value::as_str).unwrap_or("text");
                let sha = m.get("sha").and_then(Value::as_str);
                conn.execute(
                    "INSERT INTO link_mentions (session, message_id, commit_sha, token, form, kind) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    rusqlite::params![session, id, sha, token, form, kind],
                )
                .map_err(|e| sql_err("insert mention", e))?;
            }
        }
    }
    Ok((commits, messages))
}

/// [`LinksData`] read back from the query db; `None` when the db is absent
/// or carries no link rows (callers fall back to the JSONL maps).
pub fn load_query_links(repo: &Path) -> Result<Option<LinksData>> {
    let db_path = repo.join(".atrain").join("query.db");
    if !db_path.exists() {
        return Ok(None);
    }
    let conn = rusqlite::Connection::open(&db_path).map_err(|e| sql_err("open query db", e))?;
    let n: i64 = match conn.query_row("SELECT count(*) FROM link_commits", [], |r| r.get(0)) {
        Ok(n) => n,
        // Tables missing (db predates the links schema): fall back.
        Err(_) => return Ok(None),
    };
    if n == 0 {
        return Ok(None);
    }
    let mut data = LinksData::default();
    let mut legacy_sessions: BTreeMap<String, Option<String>> = BTreeMap::new();
    if let Ok(mut st) = conn.prepare("SELECT id, session FROM link_messages")
        && let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
    {
        for (id, session) in rows.filter_map(|r| r.ok()) {
            legacy_sessions
                .entry(id)
                .and_modify(|old| {
                    if old.as_deref() != Some(session.as_str()) {
                        *old = None;
                    }
                })
                .or_insert_with(|| Some(session));
        }
    }
    {
        let mut st = conn
            .prepare("SELECT sha, subject FROM link_commits ORDER BY sha")
            .map_err(|e| sql_err("subjects", e))?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| sql_err("subjects", e))?;
        for (sha, subject) in rows.filter_map(|r| r.ok()) {
            data.subjects.insert(sha, subject);
        }
    }
    {
        let mut st = conn
            .prepare("SELECT sha, messages FROM link_commits ORDER BY sha")
            .map_err(|e| sql_err("by_commit", e))?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| sql_err("by_commit", e))?;
        for (sha, raw) in rows.filter_map(|r| r.ok()) {
            let ids: Vec<MessageRef> = serde_json::from_str::<Vec<Value>>(&raw)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| {
                    if let Some(id) = v.as_str() {
                        let session = legacy_sessions.get(id)?.as_ref()?;
                        return Some((session.clone(), id.to_string()));
                    }
                    Some((
                        v.get("session_id")?.as_str()?.to_string(),
                        v.get("message_id")?.as_str()?.to_string(),
                    ))
                })
                .collect();
            if !ids.is_empty() {
                data.by_commit.insert(sha, ids);
            }
        }
    }
    {
        let mut st = conn
            .prepare(
                "SELECT session, message_id, token, form, kind, commit_sha FROM link_mentions ORDER BY session, message_id, token",
            )
            .map_err(|e| sql_err("by_message", e))?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })
            .map_err(|e| sql_err("by_message", e))?;
        for (session, mid, token, form, kind, sha) in rows.filter_map(|r| r.ok()) {
            data.by_message
                .entry(message_key(&session, &mid))
                .or_insert_with(Vec::new)
                .push(Mention {
                    token,
                    form: if form == "long" { "long" } else { "short" },
                    sha,
                    kind: if kind == "url" { "url" } else { "text" },
                });
        }
    }
    Ok(Some(data))
}

/// Query db first (fast, no JSONL parse), JSONL maps as fallback.
pub fn load_prefer_query(repo: &Path) -> LinksData {
    load_query_links(repo)
        .ok()
        .flatten()
        .unwrap_or_else(|| load(repo))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab() -> CommitVocab {
        CommitVocab::from_shas(&[
            "ff107c069e2626625678428533acaa43b0783a31",
            "20b8077619b6348baed9686e4155bd5544ed9bbd",
            "20b8077619b6348baed9686e4155bd5544ed9bbd"
                .replace("20b8", "20b9")
                .as_str(),
        ])
    }

    #[test]
    fn extraction_splits_forms_and_ignores_sha256() {
        let run = Regex::new(RUN_RE).unwrap();
        let text = "sealed ff107c069e2626625678428533acaa43b0783a31 and short 20b8077; \
                    hash 提交abc1234def完成; sha256 0000000000000000000000000000000000000000000000000000000000000000 \
                    date 20261216 here";
        let tokens = extract_tokens(text, &run);
        let forms: Vec<&str> = tokens.iter().map(|t| t.form).collect();
        assert_eq!(
            forms,
            vec!["long", "short", "short", "short"],
            "sha256 run excluded, date kept as short candidate"
        );
        assert!(tokens.iter().any(|t| t.token == "abc1234def"));
    }

    #[test]
    fn resolution_requires_unique_known_prefix() {
        let v = vocab();
        assert!(v.contains("ff107c069e2626625678428533acaa43b0783a31"));
        assert!(!v.contains("0000000000000000000000000000000000000000"));
        assert_eq!(
            v.resolve_short("20b8077").as_deref(),
            Some("20b8077619b6348baed9686e4155bd5544ed9bbd")
        );
        assert_eq!(
            v.resolve_short("ff107c0").as_deref(),
            Some("ff107c069e2626625678428533acaa43b0783a31")
        );
        // Unknown prefix and ambiguous prefix both resolve to None.
        assert_eq!(v.resolve_short("2026121"), None);
        assert_eq!(v.resolve_short("deadbee"), None);
        let dup = CommitVocab::from_shas(&[
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab",
        ]);
        assert_eq!(dup.resolve_short("aaaaaaaa"), None);
    }

    #[test]
    fn url_kind_detected_after_commit_slash() {
        let run = Regex::new(RUN_RE).unwrap();
        let tokens = extract_tokens(
            "see https://github.com/o/r/commit/20b8077619b6348baed9686e4155bd5544ed9bbd thanks",
            &run,
        );
        assert_eq!(tokens.len(), 1);
        assert!(tokens[0].url);
    }

    #[test]
    fn scan_reads_parts_from_shards() {
        let dir = tempfile::tempdir().unwrap();
        let shards = dir.path().join("atrain/shards/aa");
        std::fs::create_dir_all(&shards).unwrap();
        let lines = [
            json!({"v": 1, "id": "m-1", "session_id": "s-1", "role": "user", "timestamp": 100}),
            json!({"v": 1, "id": "p-1", "message_id": "m-1", "session_id": "s-1", "kind": "text",
                   "text": "committed 20b8077 and nothing else"}),
            json!({"v": 1, "id": "p-2", "message_id": "m-2", "session_id": "s-1", "kind": "text",
                   "text": "no hashes here"}),
        ];
        let raw: String = lines
            .iter()
            .map(|l| serde_json::to_string(l).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        std::fs::write(
            shards.join("shard-1.jsonl.zst"),
            zstd::bulk::compress(raw.as_bytes(), 3).unwrap(),
        )
        .unwrap();
        let found = scan_shards(dir.path(), &vocab()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].message_id, "m-1");
        assert_eq!(found[0].ts, Some(100));
        assert_eq!(found[0].mentions.len(), 1);
        assert_eq!(
            found[0].mentions[0].sha.as_deref(),
            Some("20b8077619b6348baed9686e4155bd5544ed9bbd")
        );
    }

    #[test]
    fn load_reads_both_maps_and_skips_garbage() {
        let dir = tempfile::tempdir().unwrap();
        let links = dir.path().join("atrain/links");
        std::fs::create_dir_all(&links).unwrap();
        std::fs::write(
            links.join("messages.jsonl"),
            "{\"message_id\":\"m-1\",\"session_id\":\"s-1\",\"ts\":1,\
             \"mentions\":[{\"token\":\"ff107c0\",\"form\":\"short\",\
             \"sha\":\"ff107c069e2626625678428533acaa43b0783a31\",\"kind\":\"text\"}]}\n             garbage line\n",
        )
        .unwrap();
        std::fs::write(
            links.join("commits.jsonl"),
            "{\"sha\":\"ff107c069e2626625678428533acaa43b0783a31\",\"messages\":[\"m-1\"]}\n",
        )
        .unwrap();
        let data = load(dir.path());
        assert_eq!(data.by_message.len(), 1);
        assert_eq!(
            data.by_message[&message_key("s-1", "m-1")][0].token,
            "ff107c0"
        );
        assert_eq!(
            data.by_commit["ff107c069e2626625678428533acaa43b0783a31"],
            vec![("s-1".to_string(), "m-1".to_string())]
        );
        // Missing files yield empty maps, not an error.
        assert_eq!(
            load(std::path::Path::new("/nonexistent")),
            LinksData::default()
        );
    }

    #[test]
    fn run_errors_without_sealed_shards() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        let err = run(dir.path(), None).unwrap_err();
        assert!(err.to_string().contains("no sealed shards"));
    }

    #[test]
    fn query_db_mirror_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let links = root.join("atrain").join("links");
        std::fs::create_dir_all(&links).unwrap();
        std::fs::write(
            links.join("commits.jsonl"),
            "{\"sha\":\"aaa\",\"subject\":\"first\",\"date\":\"2020-01-01T00:00:00+00:00\",\"parents\":[],\"messages\":[\"m1\"]}\n",
        )
        .unwrap();
        std::fs::write(
            links.join("messages.jsonl"),
            "{\"message_id\":\"m1\",\"session_id\":\"s1\",\"ts\":1,\"mentions\":[{\"token\":\"aaa\",\"form\":\"short\",\"sha\":\"aaa\",\"kind\":\"text\"}]}\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join(".atrain")).unwrap();
        rusqlite::Connection::open(root.join(".atrain").join("query.db")).unwrap();
        let (commits, messages) = super::rebuild_query_links(root).unwrap();
        assert_eq!((commits, messages), (1, 1));
        let from_db = super::load_query_links(root).unwrap().unwrap();
        let from_json = super::load(root);
        assert_eq!(from_db.by_commit, from_json.by_commit);
        assert_eq!(from_db.subjects, from_json.subjects);
        assert_eq!(from_db.by_message, from_json.by_message);
        // Absent db falls back to the JSONL maps.
        assert!(
            super::load_query_links(dir.path().join("nope").as_path())
                .unwrap()
                .is_none()
        );
        let _ = super::load_prefer_query(root);
    }

    #[test]
    fn run_writes_both_maps() {
        let dir = tempfile::tempdir().unwrap();
        // Minimal git repo so from_git works.
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .output()
                .unwrap()
        };
        // Pinned dates: without them both commits can land in the same
        // second and the newest-first tie-break becomes sha order.
        let git_at = |args: &[&str], date: &str| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .env("GIT_AUTHOR_DATE", date)
                .env("GIT_COMMITTER_DATE", date)
                .output()
                .unwrap()
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@t.t"]);
        git(&["config", "user.name", "t"]);
        // Register the git identity so commits.jsonl stamps its committer.
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain/atrain.toml"),
            "manifest_version = 1\n\n[[authors]]\nname = \"t\"\nemail = \"t@t.t\"\nhash = \"deadbeef\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("f.txt"), b"x").unwrap();
        git(&["add", "."]);
        git_at(&["commit", "-q", "-m", "init"], "2020-01-01T00:00:00+00:00");
        let sha = String::from_utf8_lossy(
            &std::process::Command::new("git")
                .args(["rev-parse", "HEAD"])
                .current_dir(dir.path())
                .output()
                .unwrap()
                .stdout,
        )
        .trim()
        .to_string();
        let shards = dir.path().join("atrain/shards/aa");
        std::fs::create_dir_all(&shards).unwrap();
        let raw = format!(
            "{{\"v\":1,\"id\":\"m-1\",\"session_id\":\"s-1\",\"role\":\"user\",\"timestamp\":100}}\n\
             {{\"v\":1,\"id\":\"p-1\",\"message_id\":\"m-1\",\"session_id\":\"s-1\",\"kind\":\"text\",\"text\":\"done in {sha}\"}}\n"
        );
        std::fs::write(
            shards.join("shard-1.jsonl.zst"),
            zstd::bulk::compress(raw.as_bytes(), 3).unwrap(),
        )
        .unwrap();
        // Second commit so the stamped map carries a parent and two dates.
        std::fs::write(dir.path().join("f.txt"), b"xy").unwrap();
        git(&["add", "."]);
        git_at(
            &["commit", "-q", "-m", "second"],
            "2021-01-01T00:00:00+00:00",
        );
        let sha2 = String::from_utf8_lossy(
            &std::process::Command::new("git")
                .args(["rev-parse", "HEAD"])
                .current_dir(dir.path())
                .output()
                .unwrap()
                .stdout,
        )
        .trim()
        .to_string();
        let shards = dir.path().join("atrain/shards/aa");
        std::fs::write(
            shards.join("shard-1.jsonl.zst"),
            zstd::bulk::compress(
                format!(
                    "{{\"v\":1,\"id\":\"m-1\",\"session_id\":\"s-1\",\"role\":\"user\",\"timestamp\":100}}\n\
                     {{\"v\":1,\"id\":\"p-1\",\"message_id\":\"m-1\",\"session_id\":\"s-1\",\"kind\":\"text\",\"text\":\"done in {sha} and {sha2}\"}}\n"
                )
                .as_bytes(),
                3,
            )
            .unwrap(),
        )
        .unwrap();
        let report = run(dir.path(), None).unwrap();
        assert_eq!(report.messages, 1);
        assert_eq!(report.commits, 2);
        assert_eq!(report.mentions, 2);
        let msgs = std::fs::read_to_string(dir.path().join("atrain/links/messages.jsonl")).unwrap();
        assert!(msgs.contains("\"m-1\""));
        let commits =
            std::fs::read_to_string(dir.path().join("atrain/links/commits.jsonl")).unwrap();
        let lines: Vec<serde_json::Value> = commits
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        // Newest commit first; its parents carry the first commit's sha.
        assert_eq!(lines[0]["sha"].as_str().unwrap(), sha2);
        assert_eq!(lines[0]["parents"][0].as_str().unwrap(), sha);
        assert!(lines[0]["date"].as_str().unwrap().len() > 10);
        assert_eq!(lines[1]["sha"].as_str().unwrap(), sha);
        assert_eq!(lines[1]["parents"].as_array().unwrap().len(), 0);
        assert!(commits.contains("\"m-1\""));
        // The registered author's hash rides along on every row.
        assert_eq!(lines[0]["committer"].as_str().unwrap(), "deadbeef");
        assert_eq!(lines[1]["committer"].as_str().unwrap(), "deadbeef");
    }
}
