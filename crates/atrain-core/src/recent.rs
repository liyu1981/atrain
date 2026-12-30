//! `atrain recent`: the N most recent messages across the whole repo state
//! (doc/recent-plan.md).
//!
//! Messages come from three tiers, merged oldest → newest and capped at the
//! requested limit:
//!
//! 1. **sealed** — the derived query DB (`messages` JOIN `sessions`),
//!    filtered to the acting committer's shards.
//! 2. **staged** — `.atrain/staging/sessions/*.jsonl` fragments not yet
//!    sealed.
//! 3. **unstaged** — session files under the registered sources that the
//!    scan cursors have not consumed yet. Pi/PiG files are read with a
//!    backward tail scan (bounded by the cursor, a timestamp cutoff, and a
//!    byte cap); other source kinds fall back to a full canonical parse of
//!    files with new bytes (TODO: per-kind tail scans).
//!
//! `recent` is read-only: it never advances cursors, writes fragments, or
//! touches shards. Text is redacted like the ingest pipeline does, so
//! unstaged raw text never leaks secrets into the output.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::adapter::{PiAdapter, SourceKind};
use crate::config::Repo;
use crate::error::{Error, Result};
use crate::ids;
use crate::ingest::{self, ScanAction};
use crate::model::{Record, normalize_model_fields};
use crate::pipeline;
use crate::query::QueryDb;
use crate::redact;
use crate::staging::{CursorState, SessionFragment, StagingStore};
use crate::util::{epoch_ms_to_rfc3339, rfc3339_to_epoch_ms};

/// Where a message was read from. The merge prefers sealed > staged >
/// unstaged when the same message id appears in more than one tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceScope {
    Sealed,
    Staged,
    Unstaged,
}

impl SourceScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            SourceScope::Sealed => "sealed",
            SourceScope::Staged => "staged",
            SourceScope::Unstaged => "unstaged",
        }
    }
}

/// One content part of a recent message, in full (never truncated).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecentPart {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_id: Option<String>,
}

/// One recent message with its full ordered parts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecentMessage {
    /// UTC epoch ms.
    pub timestamp: i64,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub source_kind: String,
    pub source_scope: SourceScope,
    pub role: String,
    pub message_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    pub parts: Vec<RecentPart>,
}

impl RecentMessage {
    /// The message timestamp as an RFC 3339 string.
    pub fn rfc3339(&self) -> String {
        epoch_ms_to_rfc3339(self.timestamp).unwrap_or_else(|_| "?".into())
    }
}

/// Filters and cap for [`run_recent`].
#[derive(Debug, Clone, Default)]
pub struct RecentRequest {
    /// Maximum messages to return (0 means the default, 50).
    pub limit: u64,
    /// Exact source kind: `pi`, `pig`, `opencode`, ...
    pub source_kind: Option<String>,
    /// Inclusive lower bound on message timestamp (epoch ms).
    pub since: Option<i64>,
    /// Inclusive upper bound on message timestamp (epoch ms).
    pub until: Option<i64>,
    /// Session id prefix (like `atrain archive show`).
    pub session: Option<String>,
}

/// Outcome of one [`run_recent`] call.
#[derive(Debug, Clone, Default)]
pub struct RecentReport {
    /// The selected messages, oldest → newest, capped at the limit.
    pub messages: Vec<RecentMessage>,
    /// Non-fatal problems (skipped files, unscanned source kinds).
    pub warnings: Vec<String>,
    /// Candidate messages found per tier (before merge/dedup/cap).
    pub sealed_candidates: usize,
    pub staged_candidates: usize,
    pub unstaged_candidates: usize,
    /// Unstaged files actually scanned and bytes read from them.
    pub unstaged_files: usize,
    pub unstaged_bytes: u64,
}

/// Default message limit when the request carries none.
const DEFAULT_LIMIT: u64 = 50;
/// Bytes read per chunk of a backward tail scan.
const TAIL_CHUNK: u64 = 64 * 1024;
/// Safety cap on bytes read from a single pi/pig file in one scan.
const MAX_TAIL_BYTES: u64 = 16 * 1024 * 1024;
/// Files larger than this are not fully parsed for the non-pi fallback tier
/// (the user can `atrain stage` them instead).
const MAX_FULL_PARSE_BYTES: u64 = 64 * 1024 * 1024;

/// Gather the most recent messages across sealed, staged, and unstaged
/// sources for one committer, oldest → newest, capped at `req.limit`.
pub fn run_recent(repo: &Repo, author_hash: &str, req: &RecentRequest) -> Result<RecentReport> {
    let limit = if req.limit == 0 {
        DEFAULT_LIMIT
    } else {
        req.limit
    };
    let mut warnings = Vec::new();

    // Tier 1: sealed (query DB), newest first, capped at the limit.
    let sealed = sealed_messages(repo, req, author_hash, limit)?;
    // Tier 2: staged fragments.
    let staged = staged_messages(repo, req, limit)?;

    // Dedup sealed+staged first so the unstaged cutoff is exact: with at
    // least `limit` candidates already known, unstaged messages older than
    // the limit-th newest cannot reach the top and the tail scans can stop
    // at that timestamp.
    let base = dedupe_by_id(&sealed, &staged);
    let cutoff = if (base.len() as u64) >= limit {
        let mut ts: Vec<i64> = base.iter().map(|m| m.timestamp).collect();
        ts.sort_unstable();
        Some(ts[ts.len() - limit as usize])
    } else {
        None
    };

    let mut stats = (0usize, 0u64);
    let unstaged = unstaged_messages(
        repo,
        author_hash,
        req,
        limit,
        cutoff,
        &mut stats,
        &mut warnings,
    )?;

    let mut all = dedupe_by_id(&base, &unstaged);
    // Oldest → newest, deterministic tie-breaks; keep the newest `limit`.
    all.sort_by(|a, b| {
        a.timestamp
            .cmp(&b.timestamp)
            .then_with(|| a.session_id.cmp(&b.session_id))
            .then_with(|| a.message_id.cmp(&b.message_id))
    });
    if (all.len() as u64) > limit {
        all.drain(..all.len() - limit as usize);
    }

    Ok(RecentReport {
        messages: all,
        warnings,
        sealed_candidates: sealed.len(),
        staged_candidates: staged.len(),
        unstaged_candidates: unstaged.len(),
        unstaged_files: stats.0,
        unstaged_bytes: stats.1,
    })
}

/// Prefer `primary` (sealed) over `secondary` (staged/unstaged) when the
/// same message id appears in both; order within each tier is preserved.
fn dedupe_by_id(primary: &[RecentMessage], secondary: &[RecentMessage]) -> Vec<RecentMessage> {
    let mut seen: BTreeSet<String> = primary.iter().map(|m| m.message_id.clone()).collect();
    let mut out = primary.to_vec();
    for m in secondary {
        if seen.insert(m.message_id.clone()) {
            out.push(m.clone());
        }
    }
    out
}

/// Escape LIKE metacharacters in a prefix for a `LIKE ? ESCAPE '\'` match.
fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Tier 1: sealed messages from the query DB, newest first, capped at
/// `limit`. Restricted to the acting committer's shards.
fn sealed_messages(
    repo: &Repo,
    req: &RecentRequest,
    author_hash: &str,
    limit: u64,
) -> Result<Vec<RecentMessage>> {
    // Do not materialize a query DB on a repo that has nothing to project.
    if !repo.query_db_path().exists() && !repo.shard_dir().is_dir() {
        return Ok(Vec::new());
    }
    let conn = QueryDb::connect(repo)?;

    let mut sql = String::from(
        "SELECT m.id, m.session_id, m.role, m.timestamp, m.model_id,
                s.title, s.source_kind
         FROM messages m JOIN sessions s ON s.id = m.session_id
         WHERE 1=1",
    );
    let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
    if let Some(kind) = &req.source_kind {
        sql.push_str(" AND s.source_kind = ?");
        args.push(Box::new(kind.clone()));
    }
    if let Some(prefix) = &req.session {
        sql.push_str(" AND s.id LIKE ? ESCAPE '\\'");
        args.push(Box::new(format!("{}%", like_escape(prefix))));
    }
    if let Some(since) = req.since {
        sql.push_str(" AND m.timestamp >= ?");
        args.push(Box::new(since));
    }
    if let Some(until) = req.until {
        sql.push_str(" AND m.timestamp <= ?");
        args.push(Box::new(until));
    }
    // Author attribution lives in the shard path: `atrain/shards/<hash>/...`.
    sql.push_str(
        " AND s.id IN (SELECT s2.id FROM sessions s2 \
         JOIN shards sh ON sh.shard_id = s2.shard_id \
         WHERE substr(sh.path, 15, instr(substr(sh.path, 15), '/') - 1) = ?)",
    );
    args.push(Box::new(author_hash.to_string()));
    sql.push_str(" ORDER BY m.timestamp DESC, m.id ASC LIMIT ?");
    args.push(Box::new(limit as i64));

    let mut stmt = conn.prepare(&sql).map_err(crate::query::rusqlite_err)?;
    let rows = stmt
        .query_map(
            rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, String>(6)?,
                ))
            },
        )
        .map_err(crate::query::rusqlite_err)?;
    let mut out = Vec::new();
    for row in rows {
        let (id, session_id, role, ts, model_id, title, source_kind) =
            row.map_err(crate::query::rusqlite_err)?;
        let parts = message_parts_from_db(&conn, &session_id, &id)?;
        out.push(RecentMessage {
            timestamp: ts,
            session_id,
            title,
            source_kind,
            source_scope: SourceScope::Sealed,
            role,
            message_id: id,
            model_id: model_id.and_then(|m| normalize_model_fields(None, Some(m.as_str())).1),
            parts,
        });
    }
    Ok(out)
}

/// Full parts of one message from the query DB, in part order. The
/// synthesized `:system-prompt` projection parts are excluded: they carry
/// the whole system prompt, which would drown the recent feed (the
/// canonical record has no such part).
fn message_parts_from_db(
    conn: &rusqlite::Connection,
    session_id: &str,
    message_id: &str,
) -> Result<Vec<RecentPart>> {
    let mut stmt = conn
        .prepare(
            "SELECT kind, text, tool_name, tool_args_json, is_error, media_id
             FROM parts
             WHERE session_id = ?1 AND message_id = ?2 AND id NOT LIKE '%:system-prompt'
             ORDER BY seq",
        )
        .map_err(crate::query::rusqlite_err)?;
    let rows = stmt
        .query_map(rusqlite::params![session_id, message_id], |r| {
            let args_json: Option<String> = r.get(3)?;
            let arguments = args_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<Value>(s).ok());
            Ok(RecentPart {
                kind: r.get(0)?,
                text: r.get(1)?,
                tool_name: r.get(2)?,
                arguments,
                is_error: r.get::<_, Option<i64>>(4)?.map(|v| v != 0),
                media_id: r.get(5)?,
            })
        })
        .map_err(crate::query::rusqlite_err)?;
    let mut out = Vec::new();
    for part in rows {
        out.push(part.map_err(crate::query::rusqlite_err)?);
    }
    Ok(out)
}

/// Tier 2: staged messages from `.atrain/staging/sessions/`, newest first,
/// capped at `limit`. Chunked parts are reassembled from their `part_chunk`
/// records.
fn staged_messages(repo: &Repo, req: &RecentRequest, limit: u64) -> Result<Vec<RecentMessage>> {
    let store = StagingStore::new(repo)?;
    let mut out = Vec::new();
    for frag in store.list_fragments()? {
        // Skip malformed fragments (no session header); fragment_messages
        // would skip them too, but this keeps the loop honest.
        let Some(Record::Session(_)) = frag.records.first() else {
            continue;
        };
        let store_home_paths = repo.manifest.privacy.store_home_paths;
        for m in fragment_messages(&frag, SourceScope::Staged, true, store_home_paths) {
            if msg_passes_req(&m, req) {
                out.push(m);
            }
        }
    }
    // Newest `limit` first, then flip to oldest → newest for the merge.
    out.sort_by_key(|m| std::cmp::Reverse(m.timestamp));
    out.truncate(limit as usize);
    out.sort_by_key(|m| m.timestamp);
    Ok(out)
}

/// Messages of one canonical fragment (staged or fully parsed source), each
/// with its parts in order. `redact` applies the ingest redaction to text
/// and arguments (source files are raw; staged/sealed records are already
/// redacted, but re-redacting is a no-op on redacted text).
fn fragment_messages(
    frag: &SessionFragment,
    scope: SourceScope,
    redact: bool,
    store_home_paths: bool,
) -> Vec<RecentMessage> {
    let Some(Record::Session(s)) = frag.records.first() else {
        return Vec::new();
    };
    let session_model =
        normalize_model_fields(s.model_provider.as_deref(), s.model_id.as_deref()).1;

    // Chunked oversized text: reassemble by part id in chunk order.
    let mut chunks: BTreeMap<String, Vec<(u64, String)>> = BTreeMap::new();
    for r in &frag.records {
        if let Record::PartChunk(c) = r {
            chunks
                .entry(c.part_id.clone())
                .or_default()
                .push((c.chunk_index, c.text.clone()));
        }
    }
    let mut parts_by_msg: BTreeMap<String, Vec<(u64, RecentPart)>> = BTreeMap::new();
    for r in &frag.records {
        let Record::Part(p) = r else {
            continue;
        };
        if p.session_id != frag.session_id {
            continue;
        }
        let chunked = p.metadata.get("chunked").and_then(|v| v.as_bool()) == Some(true);
        let text = if chunked && p.text.is_none() {
            let mut cs = chunks.get(&p.id).cloned().unwrap_or_default();
            cs.sort_by_key(|(i, _)| *i);
            Some(cs.into_iter().map(|(_, t)| t).collect::<String>())
        } else {
            p.text.clone()
        };
        let text = text.map(|t| clean_text(&t, redact, store_home_paths));
        let arguments = p.arguments.as_ref().map(|v| {
            if redact {
                redact::redact_value(v).0
            } else {
                v.clone()
            }
        });
        parts_by_msg.entry(p.message_id.clone()).or_default().push((
            p.seq,
            RecentPart {
                kind: p.kind.as_str().to_string(),
                text,
                tool_name: p.tool_name.clone(),
                arguments,
                is_error: p.is_error,
                media_id: p.media_id.clone(),
            },
        ));
    }

    let mut out = Vec::new();
    for r in &frag.records {
        let Record::Message(m) = r else {
            continue;
        };
        if m.session_id != frag.session_id {
            continue;
        }
        let mut seqed = parts_by_msg.remove(&m.id).unwrap_or_default();
        // Keep part order by seq (fragments are normally seq-ordered, but
        // the sort makes the output deterministic regardless).
        seqed.sort_by_key(|(seq, _)| *seq);
        let parts: Vec<RecentPart> = seqed.into_iter().map(|(_, p)| p).collect();
        let model = normalize_model_fields(m.model_provider.as_deref(), m.model_id.as_deref()).1;
        out.push(RecentMessage {
            timestamp: m.timestamp,
            session_id: frag.session_id.clone(),
            title: s.title.clone(),
            source_kind: s.source_kind.clone(),
            source_scope: scope,
            role: m.role.clone(),
            message_id: m.id.clone(),
            model_id: model.or_else(|| session_model.clone()),
            parts,
        });
    }
    out
}

/// Redact secrets (and optionally home paths) from display text.
fn clean_text(text: &str, redact: bool, store_home_paths: bool) -> String {
    if !redact {
        return text.to_string();
    }
    let (t, _) = redact::redact_text(text);
    let (t, _) = redact::redact_home_paths(&t, store_home_paths);
    t
}

/// Tier 3: messages in source files the cursors have not consumed yet.
/// Pi/PiG files use a backward tail scan; other kinds fall back to a full
/// canonical parse of files with new bytes.
#[allow(clippy::too_many_arguments)]
fn unstaged_messages(
    repo: &Repo,
    author_hash: &str,
    req: &RecentRequest,
    limit: u64,
    cutoff: Option<i64>,
    stats: &mut (usize, u64),
    warnings: &mut Vec<String>,
) -> Result<Vec<RecentMessage>> {
    let mut out = Vec::new();
    let adapters = PiAdapter::from_manifest_for_author(repo, author_hash)?;
    if adapters.is_empty() {
        // opencode is a database source, not files: recent cannot tail-scan
        // it; point the user at `stage` instead of silently missing it.
        let opencode_enabled = repo
            .source_set(author_hash)
            .is_some_and(|s| s.opencode.as_ref().is_some_and(|o| o.enabled));
        if opencode_enabled {
            warnings.push(
                "opencode is a database source: `recent` does not scan it yet; run `atrain stage` to archive its new messages"
                    .into(),
            );
        }
        return Ok(out);
    }
    let cursors = CursorState::load(repo)?;
    let store_home_paths = repo.manifest.privacy.store_home_paths;

    for adapter in adapters {
        let kind = adapter.kind();
        let files = adapter.discover()?;
        // Mirror PiAdapter::source_id so tail-scanned pi/pig messages carry
        // the same canonical ids the staged/sealed tiers use (dedup works).
        let pi_source_id = match kind {
            SourceKind::Pi | SourceKind::Pig => {
                let canonical = adapter
                    .root()
                    .canonicalize()
                    .unwrap_or_else(|_| adapter.root().to_path_buf());
                ids::source_id(kind.as_str(), &canonical.display().to_string())
            }
            _ => uuid::Uuid::nil(),
        };
        for d in files {
            // The cursor decision is the same one the ingest pipeline makes:
            // Skip means the file has no unstaged bytes at all (the common
            // case, and a stat-only fast path).
            let action = ingest::decide(&d.path, &d, &cursors)?;
            if action == ScanAction::Skip {
                continue;
            }
            // Foreign encoded project directories can never hold this
            // repo's sessions (mirrors the pipeline's discovery-time skip);
            // legacy `extra_roots` files are adopted regardless.
            if !d.legacy && pipeline::in_foreign_project_dir(&d.path, adapter.root(), &repo.root) {
                continue;
            }

            let from_offset = match action {
                ScanAction::Append { start_offset, .. } => start_offset,
                _ => 0,
            };
            if matches!(kind, SourceKind::Pi | SourceKind::Pig) {
                match pi_tail_scan(
                    &d.path,
                    from_offset,
                    cutoff,
                    limit,
                    pi_source_id,
                    kind,
                    &repo.root,
                    d.legacy,
                    store_home_paths,
                ) {
                    Ok((msgs, bytes)) => {
                        stats.0 += 1;
                        stats.1 += bytes;
                        out.extend(msgs.into_iter().filter(|m| msg_passes_req(m, req)));
                    }
                    Err(e) => warnings.push(format!("skipping {}: {e}", d.path.display())),
                }
            } else {
                // TODO(recent): per-kind backward tail scans. Until they
                // land, files with new bytes are fully parsed (bounded by
                // MAX_FULL_PARSE_BYTES); untouched files still cost only a
                // stat via the cursor fast path above.
                if d.size > MAX_FULL_PARSE_BYTES {
                    warnings.push(format!(
                        "skipping {} ({} bytes exceeds the {} MiB full-parse cap; run `atrain stage` to archive it)",
                        d.path.display(),
                        d.size,
                        MAX_FULL_PARSE_BYTES / (1024 * 1024)
                    ));
                    continue;
                }
                match adapter.read_session(&d) {
                    Ok((frag, _media)) => {
                        if !d.legacy && !pipeline::in_repo_scope(&frag, &repo.root) {
                            continue;
                        }
                        stats.0 += 1;
                        stats.1 += d.size;
                        out.extend(
                            fragment_messages(&frag, SourceScope::Unstaged, true, store_home_paths)
                                .into_iter()
                                .filter(|m| msg_passes_req(m, req)),
                        );
                    }
                    Err(e) => warnings.push(format!("skipping {}: {e}", d.path.display())),
                }
            }
        }
    }
    Ok(out)
}

/// True when a message passes the request's source/session/time filters.
/// (The sealed tier filters in SQL and the staged tier inline; this keeps
/// the file-scan tiers consistent with them.)
fn msg_passes_req(m: &RecentMessage, req: &RecentRequest) -> bool {
    if req
        .source_kind
        .as_ref()
        .is_some_and(|k| *k != m.source_kind)
    {
        return false;
    }
    if req
        .session
        .as_ref()
        .is_some_and(|p| !m.session_id.starts_with(p.as_str()))
    {
        return false;
    }
    if req.since.is_some_and(|since| m.timestamp < since) {
        return false;
    }
    if req.until.is_some_and(|until| m.timestamp > until) {
        return false;
    }
    true
}

/// Backward tail scan of one pi/pig v3 session file (doc/recent-plan.md
/// §6): read chunks from EOF toward `from_offset`, collecting `type:
/// "message"` lines newest-first.
///
/// Stops early when: a message is older than `cutoff` (it cannot reach the
/// global top-N), `max_messages` messages are collected, the byte cap is
/// hit, or the cursor boundary (`from_offset`) is reached. The session
/// header (first line) supplies the session id and cwd for the repo scope
/// check; sessions outside the repo (and those without a cwd) contribute
/// nothing, mirroring the ingest pipeline.
#[allow(clippy::too_many_arguments)]
fn pi_tail_scan(
    path: &Path,
    from_offset: u64,
    cutoff: Option<i64>,
    max_messages: u64,
    source_id: uuid::Uuid,
    kind: SourceKind,
    repo_root: &Path,
    legacy: bool,
    store_home_paths: bool,
) -> Result<(Vec<RecentMessage>, u64)> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let mut out: Vec<RecentMessage> = Vec::new();
    if size == 0 || size <= from_offset {
        return Ok((out, 0));
    }

    // Header line: session identity + cwd (scope check).
    let mut header_line = String::new();
    std::io::BufReader::new(file.try_clone()?)
        .read_line(&mut header_line)
        .map_err(Error::Io)?;
    let header: Value = serde_json::from_str(header_line.trim())
        .map_err(|e| Error::InvalidRecord(format!("session header is not JSON: {e}")))?;
    if header.get("type").and_then(Value::as_str) != Some("session") {
        return Err(Error::InvalidRecord(
            "first line is not a session header".into(),
        ));
    }
    if header.get("version").and_then(Value::as_i64).unwrap_or(0) != 3 {
        return Err(Error::InvalidRecord(
            "unsupported pi session version; only v3 is readable".into(),
        ));
    }
    let external_id = header
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::InvalidRecord("session header has no id".into()))?;
    // Scope: only this repo's folder is archived (legacy extra_roots are
    // adopted regardless), exactly like the pipeline.
    if !legacy {
        let cwd = header.get("cwd").and_then(Value::as_str);
        if !cwd.is_some_and(|c| pipeline::path_in_scope(Path::new(c), repo_root)) {
            return Ok((out, 0));
        }
    }
    let session_uuid = ids::session_id(source_id, external_id);
    let session_id = session_uuid.to_string();

    // Backward scan state. Invariant: after a chunk is prepended, `buf`
    // spans file bytes [pos, old_pos) — i.e. buf[0] sits exactly at `pos` —
    // because extraction only ever drains from the END of buf. That makes
    // absolute line offsets `pos + line_start` without a separate base.
    let mut buf: Vec<u8> = Vec::new();
    let mut pos = size;
    let mut bytes_read = 0u64;
    let mut first = true;
    'outer: loop {
        // Nothing left above the cursor (from_offset is a line boundary
        // whenever the cursor exists, so a leftover buf without a newline
        // is a partial line: the file's trailing line, or one straddling
        // the cursor in a malformed/rewritten file — both are skipped).
        if pos <= from_offset {
            break;
        }
        let chunk_start = pos.saturating_sub(TAIL_CHUNK);
        let len = pos - chunk_start;
        file.seek(SeekFrom::Start(chunk_start))?;
        let mut chunk = vec![0u8; len as usize];
        file.read_exact(&mut chunk)?;
        bytes_read += len;
        let mut new_buf = Vec::with_capacity(chunk.len() + buf.len());
        new_buf.extend_from_slice(&chunk);
        new_buf.extend_from_slice(&buf);
        buf = new_buf;
        pos = chunk_start;

        // At EOF, drop the trailing partial line (a line being written
        // right now; the cursor never advances past it either).
        if first {
            first = false;
            if let Some(nl) = buf.iter().rposition(|b| *b == b'\n') {
                buf.truncate(nl + 1);
            }
        }

        // Extract complete lines, newest first.
        while let Some(nl) = buf.iter().rposition(|b| *b == b'\n') {
            let line_start = buf[..nl]
                .iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |p| p + 1);
            let abs_start = pos + line_start as u64;
            if abs_start < from_offset {
                // The line starts below the cursor: already staged/sealed.
                break 'outer;
            }
            let line = String::from_utf8_lossy(&buf[line_start..nl])
                .trim()
                .to_string();
            buf.drain(line_start..=nl);
            if line.is_empty() {
                continue;
            }
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue; // malformed line: skip, like a partial scan would
            };
            if event.get("type").and_then(Value::as_str) != Some("message") {
                continue;
            }
            let Some(msg) = event.get("message") else {
                continue;
            };
            let Some(ts) = raw_event_ts(&event, msg) else {
                continue;
            };
            if cutoff.is_some_and(|c| ts < c) {
                break 'outer;
            }
            let role_raw = msg.get("role").and_then(Value::as_str).unwrap_or("unknown");
            let role = if role_raw == "toolResult" {
                "tool_result"
            } else {
                role_raw
            };
            let model_id = msg.get("model").and_then(Value::as_str).map(str::to_string);
            // Canonical message id when the source provides an external id;
            // otherwise a stable id derived from the line's byte offset.
            // NB: the offset-derived id differs from the seq-based id a
            // full parse assigns, so dedup against the staged tier can miss
            // in the rare rewrite case (the message simply shows once).
            let external = event.get("id").and_then(Value::as_str).unwrap_or("");
            let message_id = if external.is_empty() {
                ids::message_id(session_uuid, &format!("tail-offset:{abs_start}")).to_string()
            } else {
                ids::message_id(session_uuid, external).to_string()
            };
            let parts = raw_parts(msg, role, store_home_paths);
            out.push(RecentMessage {
                timestamp: ts,
                session_id: session_id.clone(),
                title: None,
                source_kind: kind.as_str().to_string(),
                source_scope: SourceScope::Unstaged,
                role: role.to_string(),
                message_id,
                model_id,
                parts,
            });
            if (out.len() as u64) >= max_messages {
                break 'outer;
            }
        }
        if bytes_read > MAX_TAIL_BYTES {
            break;
        }
    }
    Ok((out, bytes_read))
}

/// Message timestamp of a raw pi/pig event, mirroring `pi::event_ts`:
/// inner epoch-ms `timestamp`, else the outer ISO-8601 string, else the
/// message body's own epoch-ms timestamp. `None` when unusable.
fn raw_event_ts(event: &Value, msg: &Value) -> Option<i64> {
    if let Some(ms) = event.get("timestamp").and_then(Value::as_i64) {
        return Some(ms);
    }
    if let Some(iso) = event.get("timestamp").and_then(Value::as_str)
        && let Ok(ms) = rfc3339_to_epoch_ms(iso)
    {
        return Some(ms);
    }
    msg.get("timestamp").and_then(Value::as_i64)
}

/// Content parts of a raw pi/pig message, mirroring the adapter's
/// `build_message`/`build_part` mapping (text/thinking/toolCall/toolResult/
/// image) with redaction applied.
fn raw_parts(msg: &Value, role: &str, store_home_paths: bool) -> Vec<RecentPart> {
    let mut parts = Vec::new();
    let tool_name = msg.get("toolName").and_then(Value::as_str);
    let is_error = msg.get("isError").and_then(Value::as_bool);
    let content = msg.get("content");
    match content {
        Some(Value::String(s)) => parts.push(RecentPart {
            kind: "text".into(),
            text: Some(clean_text(s, true, store_home_paths)),
            tool_name: None,
            arguments: None,
            is_error: None,
            media_id: None,
        }),
        Some(Value::Array(items)) => {
            for item in items {
                let ptype = item.get("type").and_then(Value::as_str).unwrap_or("");
                match ptype {
                    "text" => {
                        if let Some(t) = item.get("text").and_then(Value::as_str) {
                            parts.push(RecentPart {
                                kind: "text".into(),
                                text: Some(clean_text(t, true, store_home_paths)),
                                tool_name: None,
                                arguments: None,
                                is_error: None,
                                media_id: None,
                            });
                        }
                    }
                    "thinking" => {
                        if let Some(t) = item.get("thinking").and_then(Value::as_str) {
                            parts.push(RecentPart {
                                kind: "thinking".into(),
                                text: Some(clean_text(t, true, store_home_paths)),
                                tool_name: None,
                                arguments: None,
                                is_error: None,
                                media_id: None,
                            });
                        }
                    }
                    "toolCall" => {
                        let arguments = item.get("arguments").cloned();
                        parts.push(RecentPart {
                            kind: "tool_call".into(),
                            text: None,
                            tool_name: item.get("name").and_then(Value::as_str).map(str::to_string),
                            arguments: arguments.map(|v| redact::redact_value(&v).0),
                            is_error: None,
                            media_id: None,
                        });
                    }
                    "toolResult" => {
                        let text = item.get("text").and_then(Value::as_str);
                        parts.push(RecentPart {
                            kind: "tool_result".into(),
                            text: text.map(|t| clean_text(t, true, store_home_paths)),
                            tool_name: tool_name.map(str::to_string),
                            arguments: None,
                            is_error,
                            media_id: None,
                        });
                    }
                    "image" => {
                        // Image bytes are not decoded in the tail scan; the
                        // part shows as an image placeholder.
                        parts.push(RecentPart {
                            kind: "image".into(),
                            text: None,
                            tool_name: None,
                            arguments: None,
                            is_error: None,
                            media_id: None,
                        });
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    // Tool-result messages carry the call context at message level; mirror
    // the adapter by stamping it onto the parts.
    if role == "tool_result" {
        for p in &mut parts {
            if p.tool_name.is_none() {
                p.tool_name = tool_name.map(str::to_string);
            }
            if p.is_error.is_none() {
                p.is_error = is_error;
            }
        }
    }
    parts
}

/// Kind of a rendered document line; the TUI viewer styles by it, while
/// `--no-tui` prints only [`DocLine::text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocLineKind {
    /// Message header: timestamp, scope, source, role, session, model.
    Header,
    /// Visual separator between messages.
    Separator,
    /// Empty spacer line.
    Blank,
    /// Text part line.
    Text,
    /// Thinking part line.
    Thinking,
    /// Tool-call line.
    ToolCall,
    /// Tool-result line (success).
    ToolResult,
    /// Tool-result line (error).
    ToolResultError,
    /// Image placeholder.
    Image,
    /// Unknown/other part.
    Other,
}

/// One line of the rendered recent document.
#[derive(Debug, Clone, PartialEq)]
pub struct DocLine {
    pub kind: DocLineKind,
    pub text: String,
}

/// Render the recent messages as the human-readable document. This is the
/// single layout source shared by the TUI viewer and `--no-tui` (they must
/// never diverge): the TUI styles by [`DocLineKind`], plain output prints
/// [`DocLine::text`] only. Nothing is truncated.
pub fn render_document(messages: &[RecentMessage]) -> Vec<DocLine> {
    const SEP: &str =
        "────────────────────────────────────────────────────────────────────────────";
    let mut lines: Vec<DocLine> = Vec::new();
    let mut push = |kind: DocLineKind, text: String| lines.push(DocLine { kind, text });
    for (i, m) in messages.iter().enumerate() {
        if i > 0 {
            push(DocLineKind::Separator, SEP.to_string());
        }
        let sid: String = m.session_id.chars().take(8).collect();
        let mut header = format!(
            "{}  [{}] {}  {}",
            m.rfc3339(),
            m.source_scope.as_str(),
            m.source_kind,
            m.role
        );
        match &m.title {
            Some(t) => header.push_str(&format!("  (session {sid} · \"{t}\")")),
            None => header.push_str(&format!("  (session {sid})")),
        }
        if let Some(model) = &m.model_id {
            header.push_str(&format!("  [{model}]"));
        }
        push(DocLineKind::Header, header);
        push(DocLineKind::Blank, String::new());
        for p in &m.parts {
            match p.kind.as_str() {
                "text" => {
                    if let Some(t) = &p.text {
                        for l in t.lines() {
                            push(DocLineKind::Text, l.to_string());
                        }
                    }
                }
                "thinking" => {
                    if let Some(t) = &p.text {
                        let mut first = true;
                        for l in t.lines() {
                            if first {
                                push(DocLineKind::Thinking, format!("  thinking: {l}"));
                                first = false;
                            } else {
                                push(DocLineKind::Thinking, format!("    {l}"));
                            }
                        }
                        if t.is_empty() {
                            push(DocLineKind::Thinking, "  thinking:".to_string());
                        }
                    }
                }
                "tool_call" => {
                    let name = p.tool_name.as_deref().unwrap_or("?");
                    let args = p
                        .arguments
                        .as_ref()
                        .map(|v| v.to_string())
                        .unwrap_or_default();
                    push(DocLineKind::ToolCall, format!("  tool_call {name} {args}"));
                }
                "tool_result" => {
                    let mut head = String::from("  tool_result:");
                    let is_err = p.is_error == Some(true);
                    if is_err {
                        head.push_str(" [ERROR]");
                    }
                    push(
                        if is_err {
                            DocLineKind::ToolResultError
                        } else {
                            DocLineKind::ToolResult
                        },
                        head,
                    );
                    if let Some(t) = &p.text {
                        for l in t.lines() {
                            push(DocLineKind::ToolResult, format!("    {l}"));
                        }
                    }
                }
                "image" => push(DocLineKind::Image, "  [image]".to_string()),
                other => {
                    if let Some(t) = &p.text {
                        push(DocLineKind::Other, format!("  {other}: {t}"));
                    }
                }
            }
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MessageRecord, PartKind, PartRecord, RECORD_VERSION, SessionRecord};
    use serde_json::json;

    fn msg(id: &str, ts: i64, scope: SourceScope) -> RecentMessage {
        RecentMessage {
            timestamp: ts,
            session_id: format!("sess-{id}"),
            title: None,
            source_kind: "pi".into(),
            source_scope: scope,
            role: "user".into(),
            message_id: id.into(),
            model_id: None,
            parts: vec![],
        }
    }

    #[test]
    fn dedupe_prefers_primary() {
        let a = vec![msg("x", 100, SourceScope::Sealed)];
        let b = vec![
            msg("x", 100, SourceScope::Unstaged),
            msg("y", 200, SourceScope::Unstaged),
        ];
        let out = dedupe_by_id(&a, &b);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].message_id, "x");
        assert_eq!(out[0].source_scope, SourceScope::Sealed);
        assert_eq!(out[1].message_id, "y");
    }

    #[test]
    fn render_document_shows_full_parts_without_truncation() {
        let long = "y".repeat(500);
        let m = RecentMessage {
            timestamp: 1793109792701,
            session_id: "abcdef0123456789".into(),
            title: Some("Demo session".into()),
            source_kind: "pi".into(),
            source_scope: SourceScope::Staged,
            role: "assistant".into(),
            message_id: "m1".into(),
            model_id: Some("model-x".into()),
            parts: vec![
                RecentPart {
                    kind: "thinking".into(),
                    text: Some("first thought\nsecond thought".into()),
                    tool_name: None,
                    arguments: None,
                    is_error: None,
                    media_id: None,
                },
                RecentPart {
                    kind: "text".into(),
                    text: Some(long.clone()),
                    tool_name: None,
                    arguments: None,
                    is_error: None,
                    media_id: None,
                },
                RecentPart {
                    kind: "tool_call".into(),
                    text: None,
                    tool_name: Some("bash".into()),
                    arguments: Some(json!({"command": "ls"})),
                    is_error: None,
                    media_id: None,
                },
                RecentPart {
                    kind: "tool_result".into(),
                    text: Some("ok".into()),
                    tool_name: Some("bash".into()),
                    arguments: None,
                    is_error: Some(true),
                    media_id: None,
                },
                RecentPart {
                    kind: "image".into(),
                    text: None,
                    tool_name: None,
                    arguments: None,
                    is_error: None,
                    media_id: Some("abc".into()),
                },
            ],
        };
        let lines = render_document(&[m]);
        let joined = lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let expected_ts = epoch_ms_to_rfc3339(1793109792701).unwrap();
        assert!(
            joined.contains(&expected_ts),
            "missing {expected_ts} in:\n{joined}"
        );
        // Line kinds drive the TUI styling.
        assert_eq!(lines[0].kind, DocLineKind::Header);
        assert!(lines.iter().any(|l| l.kind == DocLineKind::Thinking));
        assert!(lines.iter().any(|l| l.kind == DocLineKind::ToolCall));
        assert!(lines.iter().any(|l| l.kind == DocLineKind::ToolResultError));
        assert!(lines.iter().any(|l| l.kind == DocLineKind::Image));
        assert!(joined.contains("[staged]"));
        assert!(joined.contains("(session abcdef01 · \"Demo session\")"));
        assert!(joined.contains("[model-x]"));
        // Full text, not truncated.
        assert!(joined.contains(&long));
        assert!(joined.contains("  thinking: first thought"));
        assert!(joined.contains("    second thought"));
        assert!(joined.contains("  tool_call bash {\"command\":\"ls\"}"));
        assert!(joined.contains("  tool_result: [ERROR]"));
        assert!(joined.contains("  [image]"));
    }

    // ---- pi tail scan ----

    fn write_pi_session(path: &Path, cwd: &str, messages: &[(&str, &str)]) {
        // messages: (external_id, text)
        // Build the JSON with serde_json so the cwd (a canonicalized path that
        // on Windows carries backslashes and a `\\?\` prefix) and the message
        // text are escaped correctly — raw backslashes are invalid JSON escapes.
        let header = json!({
            "type": "session",
            "version": 3,
            "id": "ext-session-1",
            "timestamp": "2026-12-27T10:00:00.000Z",
            "cwd": cwd,
        });
        let mut s = format!("{header}\n");
        for (i, (id, text)) in messages.iter().enumerate() {
            let ts = 1793109792701 + i as i64 * 1000;
            let event = json!({
                "type": "message",
                "id": id,
                "timestamp": ts,
                "message": {"role": "user", "content": [{"type": "text", "text": text}]},
            });
            s.push_str(&format!("{event}\n"));
        }
        std::fs::write(path, s).unwrap();
    }

    fn tail_test_repo(tmp: &tempfile::TempDir) -> Repo {
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        Repo::open(tmp.path()).unwrap()
    }

    #[test]
    fn tail_scan_collects_messages_newest_first_with_canonical_ids() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tail_test_repo(&tmp);
        let src = tmp.path().join("sessions");
        std::fs::create_dir_all(&src).unwrap();
        let path = src.join("s.jsonl");
        write_pi_session(
            &path,
            &tmp.path().display().to_string(),
            &[("m1", "hello"), ("m2", "world")],
        );
        let source_id = ids::source_id("pi", &src.canonicalize().unwrap().display().to_string());
        let (msgs, bytes) = pi_tail_scan(
            &path,
            0,
            None,
            50,
            source_id,
            SourceKind::Pi,
            &repo.root,
            false,
            true,
        )
        .unwrap();
        assert!(bytes > 0);
        // Newest first within the tier.
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].parts[0].text.as_deref(), Some("world"));
        assert_eq!(msgs[1].parts[0].text.as_deref(), Some("hello"));
        assert_eq!(msgs[0].source_scope, SourceScope::Unstaged);
        assert_eq!(msgs[0].source_kind, "pi");
        // Canonical message ids (external id present).
        let session_uuid = ids::session_id(source_id, "ext-session-1");
        assert_eq!(
            msgs[0].message_id,
            ids::message_id(session_uuid, "m2").to_string()
        );
    }

    #[test]
    fn tail_scan_stops_at_cutoff_and_respects_from_offset() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tail_test_repo(&tmp);
        let src = tmp.path().join("sessions");
        std::fs::create_dir_all(&src).unwrap();
        let path = src.join("s.jsonl");
        write_pi_session(
            &path,
            &tmp.path().display().to_string(),
            &[("m1", "a"), ("m2", "b"), ("m3", "c")],
        );
        let source_id = ids::source_id("pi", &src.canonicalize().unwrap().display().to_string());
        // Cutoff above all messages: nothing qualifies.
        let (msgs, _) = pi_tail_scan(
            &path,
            0,
            Some(1_793_109_800_000),
            50,
            source_id,
            SourceKind::Pi,
            &repo.root,
            false,
            true,
        )
        .unwrap();
        assert!(msgs.is_empty());
        // Cutoff between: only the newest.
        let (msgs, _) = pi_tail_scan(
            &path,
            0,
            Some(1793109794000),
            50,
            source_id,
            SourceKind::Pi,
            &repo.root,
            false,
            true,
        )
        .unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].parts[0].text.as_deref(), Some("c"));
        // from_offset at EOF: nothing to scan.
        let size = std::fs::metadata(&path).unwrap().len();
        let (msgs, bytes) = pi_tail_scan(
            &path,
            size,
            None,
            50,
            source_id,
            SourceKind::Pi,
            &repo.root,
            false,
            true,
        )
        .unwrap();
        assert!(msgs.is_empty());
        assert_eq!(bytes, 0);
    }

    #[test]
    fn tail_scan_skips_out_of_scope_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tail_test_repo(&tmp);
        let src = tmp.path().join("sessions");
        std::fs::create_dir_all(&src).unwrap();
        let path = src.join("s.jsonl");
        write_pi_session(&path, "/somewhere/else/entirely", &[("m1", "hello")]);
        let source_id = ids::source_id("pi", &src.canonicalize().unwrap().display().to_string());
        let (msgs, _) = pi_tail_scan(
            &path,
            0,
            None,
            50,
            source_id,
            SourceKind::Pi,
            &repo.root,
            false,
            true,
        )
        .unwrap();
        assert!(msgs.is_empty(), "out-of-repo sessions contribute nothing");
    }

    #[test]
    fn tail_scan_skips_trailing_partial_line() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tail_test_repo(&tmp);
        let src = tmp.path().join("sessions");
        std::fs::create_dir_all(&src).unwrap();
        let path = src.join("s.jsonl");
        write_pi_session(&path, &tmp.path().display().to_string(), &[("m1", "done")]);
        // Append a partial line (no newline): must be ignored.
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(b"{\"type\":\"message\",\"id\":\"m2\",")
            .unwrap();
        drop(f);
        let source_id = ids::source_id("pi", &src.canonicalize().unwrap().display().to_string());
        let (msgs, _) = pi_tail_scan(
            &path,
            0,
            None,
            50,
            source_id,
            SourceKind::Pi,
            &repo.root,
            false,
            true,
        )
        .unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].parts[0].text.as_deref(), Some("done"));
    }

    #[test]
    fn fragment_messages_reassemble_chunks_and_redact() {
        let sid = "s1";
        let frag = SessionFragment {
            session_id: sid.into(),
            records: vec![
                Record::Session(SessionRecord {
                    v: RECORD_VERSION,
                    id: sid.into(),
                    source_id: "src".into(),
                    source_kind: "pi".into(),
                    project_id: None,
                    external_id: None,
                    parent_session_id: None,
                    root_session_id: None,
                    title: Some("chunked".into()),
                    cwd: None,
                    agent: None,
                    model_provider: None,
                    model_id: None,
                    started_at: 100,
                    ended_at: None,
                    tokens: None,
                    cost: None,
                    raw_path: None,
                    raw_hash: None,
                    metadata: serde_json::Map::new(),
                    extra: serde_json::Map::new(),
                }),
                Record::Message(MessageRecord {
                    v: RECORD_VERSION,
                    id: "m0".into(),
                    session_id: sid.into(),
                    external_id: None,
                    seq: 0,
                    parent_id: None,
                    role: "assistant".into(),
                    timestamp: 100,
                    model_provider: None,
                    model_id: None,
                    stop_reason: None,
                    duration_ms: None,
                    tokens: None,
                    cost: None,
                    response_id: None,
                    metadata: serde_json::Map::new(),
                    extra: serde_json::Map::new(),
                }),
                Record::Part(PartRecord {
                    v: RECORD_VERSION,
                    id: "p0".into(),
                    message_id: "m0".into(),
                    session_id: sid.into(),
                    seq: 0,
                    kind: PartKind::Text,
                    text: None,
                    media_id: None,
                    tool_call_id: None,
                    tool_name: None,
                    arguments: None,
                    is_error: None,
                    duration_ms: None,
                    metadata: serde_json::Map::from_iter([(
                        "chunked".to_string(),
                        serde_json::Value::Bool(true),
                    )]),
                    extra: serde_json::Map::new(),
                }),
                Record::PartChunk(crate::model::PartChunkRecord {
                    v: RECORD_VERSION,
                    part_id: "p0".into(),
                    message_id: "m0".into(),
                    session_id: sid.into(),
                    seq: 0,
                    chunk_index: 1,
                    chunk_count: 2,
                    offset: 3,
                    text: "DEF".into(),
                    metadata: serde_json::Map::new(),
                    extra: serde_json::Map::new(),
                }),
                Record::PartChunk(crate::model::PartChunkRecord {
                    v: RECORD_VERSION,
                    part_id: "p0".into(),
                    message_id: "m0".into(),
                    session_id: sid.into(),
                    seq: 0,
                    chunk_index: 0,
                    chunk_count: 2,
                    offset: 0,
                    text: "ABC".into(),
                    metadata: serde_json::Map::new(),
                    extra: serde_json::Map::new(),
                }),
            ],
        };
        let msgs = fragment_messages(&frag, SourceScope::Staged, false, true);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].parts.len(), 1);
        assert_eq!(msgs[0].parts[0].text.as_deref(), Some("ABCDEF"));
        assert_eq!(msgs[0].title.as_deref(), Some("chunked"));
    }
}
