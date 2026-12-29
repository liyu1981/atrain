//! `atrain` binary: clap command tree, `--json` envelope, exit codes.
//!
//! Exit codes (doc/plan.md section 10): 0 success, 1 runtime/IO/parse,
//! 2 usage/config, 3 integrity, 4 git/LFS precondition, 5 seal aborted.
//! Progress goes to stderr; JSON goes to stdout.
//!
//! Command layout: the daily flow (`init`, `stage`, `seal`, `commit`) lives
//! at the top level; local `.atrain` state maintenance lives under `cache`;
//! sealed-archive reads and integrity checks live under `archive`.

mod commands;
mod progress;
pub mod tui;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};

use atrain_core::error::Error;

/// The agent skill shipped to agents via `atrain skill` (and the website).
const SKILL_MD: &str = include_str!("../../../website/skills/atrain/SKILL.md");

#[derive(Parser)]
#[command(name = "atrain", version, about = "Agentic Trajectory Information")]
struct Cli {
    /// Repository root (default: current git worktree root).
    #[arg(long, global = true)]
    repo: Option<std::path::PathBuf>,

    /// Emit the stable JSON envelope on stdout.
    #[arg(long, global = true)]
    json: bool,

    /// Suppress non-error human output.
    #[arg(long, global = true)]
    quiet: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create the archive manifest, catalogs, and local state directories.
    Init {
        /// Run `git lfs install` and track shards/ and media/ (when git-lfs exists).
        #[arg(long)]
        git_lfs: bool,
    },
    /// Stage configured sources into the ingest staging area.
    Stage {
        /// Act as this committer (8-char hash): use its
        /// `[sources.<hash>.*]` configuration. Default: the current git user.
        #[arg(long, value_name = "HASH")]
        author_hash: Option<String>,
    },
    /// Setup: initialize the archive, register authors, keep sources in sync.
    Setup {
        #[command(subcommand)]
        action: SetupAction,
    },
    /// Stage synthetic sessions into staging (dev/test aid; real ingest is P2).
    #[command(hide = true)]
    StageSynthetics {
        /// Number of sessions to stage.
        #[arg(long, default_value_t = 3)]
        sessions: u64,
    },
    /// Seal staged sessions into immutable shards and append catalog lines.
    Seal {
        /// Cap how many sessions this run seals (testing convenience).
        #[arg(long)]
        max_sessions: Option<usize>,
        /// Plan only; write nothing.
        #[arg(long)]
        dry_run: bool,
        /// Skip the automatic mention-map regeneration after sealing.
        #[arg(long)]
        no_links: bool,
        /// Prefix shards as this committer (8-char hash). Default: the
        /// current git user.
        #[arg(long, value_name = "HASH")]
        author_hash: Option<String>,
    },
    /// Merge all shards into one big shard (rewrites catalogs, deletes the
    /// old shard files, rebuilds the query DB).
    Compact {
        /// Plan only; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Report staged vs sealed state, catalogs, and query DB health.
    Status,
    /// Show the N most recent messages across sealed, staged, and unstaged
    /// sources, oldest → newest. Read-only.
    Recent {
        /// Maximum number of messages to show (default: 50).
        #[arg(short = 'n', long, default_value_t = 50)]
        limit: u64,
        /// Act as this committer (8-char hash): use its
        /// `[sources.<hash>.*]` configuration. Default: the current git user.
        #[arg(long, value_name = "HASH")]
        author_hash: Option<String>,
        /// Restrict to one source kind (pi, pig, opencode, codex, antigravity, claude-code, deepseek-harness).
        #[arg(long)]
        source: Option<String>,
        /// Only messages at/after this epoch ms.
        #[arg(long)]
        since: Option<i64>,
        /// Only messages at/before this epoch ms.
        #[arg(long)]
        until: Option<i64>,
        /// Session id prefix (like `atrain archive show`).
        #[arg(long)]
        session: Option<String>,
        /// Print the plain document instead of opening the TUI viewer.
        #[arg(long, conflicts_with = "json")]
        no_tui: bool,
    },
    /// Check repo-local state, manifest/catalog drift, and shard integrity.
    Doctor {
        /// Apply safe repairs (create missing local state).
        #[arg(long)]
        fix: bool,
    },
    /// Commit pending shards/catalogs/.gitattributes (LFS-aware).
    Commit {
        /// Commit message; without it, git opens the editor.
        #[arg(short = 'm', long = "message")]
        message: Option<String>,
    },
    /// Git automation for the single-writer archive.
    Git {
        #[command(subcommand)]
        action: GitAction,
    },
    /// Maintain local `.atrain` state (stage cursors, query DB).
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },
    /// Read the sealed archive and check shard integrity.
    Archive {
        #[command(subcommand)]
        action: ArchiveAction,
    },
    /// Export sealed-archive sessions to ATIF v2.0 `trajectories` NDJSON.
    Atif {
        #[command(subcommand)]
        action: AtifAction,
    },
    /// Print the embedded agent skill (SKILL.md) to stdout.
    Skill,
    /// Start the interactive terminal user interface.
    Tui {
        /// Repository root (default: current git worktree root).
        #[arg(long)]
        repo: Option<std::path::PathBuf>,
        /// Disable color styling (also honoured via NO_COLOR).
        #[arg(long)]
        no_color: bool,
        /// Print the keybinding reference and exit (no terminal needed).
        #[arg(long)]
        print_keys: bool,
    },
}

/// Local `.atrain` state maintenance: nothing here touches sealed shards or
/// git; everything is disposable and rebuildable from the archive.
#[derive(Subcommand)]
enum CacheAction {
    /// Reset stage cursors so sources are re-staged in full (e.g. to
    /// re-archive media after a parser fix).
    Cursors {
        /// Only reset cursors whose source path contains this substring
        /// (omitted: reset every tracked cursor).
        #[arg(long)]
        path: Option<String>,
    },
    /// Delete and rebuild .atrain/query.db from all shards.
    Rebuild,
    /// Map commit hashes mentioned in conversation text to message ids.
    LinkCommits {
        /// Output directory for the generated maps, relative to the repo root
        /// (default `atrain/links`).
        #[arg(long)]
        out: Option<String>,
    },
    /// Merge all shards into one big shard (rewrites catalogs, deletes the
    /// old shard files, rebuilds the query DB).
    Compact {
        /// Plan only; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
}

/// One-off repository setup: manifest init, author registration, and
/// source-folder discovery.
#[derive(Subcommand)]
enum SetupAction {
    /// Create the archive manifest, catalogs, and local state directories.
    Init {
        /// Run `git lfs install` and track shards/ and media/ (when git-lfs exists).
        #[arg(long)]
        git_lfs: bool,
    },
    /// Register the current git user (or --name/--email) as an author with
    /// their session sources in atrain/atrain.toml.
    Register {
        /// Author name (default: git user.name).
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        /// Author email (default: git user.email).
        #[arg(long, value_name = "EMAIL")]
        email: Option<String>,
        /// pi session store root (default: ~/.pi/agent/sessions).
        #[arg(long, value_name = "PATH")]
        pi_root: Option<String>,
        /// pig session store root (default: ~/.pig/agent/sessions).
        #[arg(long, value_name = "PATH")]
        pig_root: Option<String>,
    },
    /// Scan well-known adapter folders for the current user and add the ones
    /// missing from atrain/atrain.toml. Registered sources whose folder
    /// vanished are reported; --clean-not-found drops them without prompting.
    UpdateSources {
        /// Drop registered sources whose folder is gone (no prompting).
        #[arg(long)]
        clean_not_found: bool,
    },
}

/// Sealed-archive operations: reads over the query DB / shards, and shard
/// integrity maintenance.
#[derive(Subcommand)]
enum ArchiveAction {
    /// List sessions from the query DB (filters compose in SQL).
    Ls {
        /// Maximum rows to show.
        #[arg(long, default_value_t = 50)]
        limit: u64,
        /// Skip this many rows (pagination).
        #[arg(long, default_value_t = 0)]
        offset: u64,
        /// Restrict to one source kind (pi, pig, opencode, codex, antigravity, claude-code, deepseek-harness).
        #[arg(long)]
        source: Option<String>,
        /// Restrict to one project id.
        #[arg(long)]
        project: Option<String>,
        /// Restrict to one model id.
        #[arg(long)]
        model: Option<String>,
        /// Only sessions started at/after this epoch ms.
        #[arg(long)]
        since: Option<i64>,
        /// Only sessions started at/before this epoch ms.
        #[arg(long)]
        until: Option<i64>,
        /// Substring match on title (case-insensitive).
        #[arg(long)]
        title: Option<String>,
        /// Sort order: started_desc, started_asc, title_asc.
        #[arg(long, default_value = "started_desc")]
        sort: String,
    },
    /// Full-text search over indexed part text and tool names.
    Search {
        /// FTS5 match expression (or "*" for everything).
        query: String,
        /// Maximum hits to show.
        #[arg(long, default_value_t = 20)]
        limit: u64,
        /// Skip this many hits (pagination).
        #[arg(long, default_value_t = 0)]
        offset: u64,
        /// Restrict to one source kind.
        #[arg(long)]
        source: Option<String>,
        /// Restrict to one session id.
        #[arg(long)]
        session: Option<String>,
        /// Restrict to message roles.
        #[arg(long)]
        role: Option<String>,
        /// Restrict to part kinds.
        #[arg(long)]
        kind: Option<String>,
    },
    /// Show one session's timeline (query DB preferred, shard fallback).
    Show {
        /// Session ID (full or unique prefix).
        session: String,
        /// Output format.
        #[arg(long, default_value = "text")]
        format: String,
    },
    /// Show archive statistics (shards, sessions, messages, parts, storage).
    Stats,
    /// Export sessions as md/json/jsonl (canonical stream with --canonical).
    Export {
        /// Session ID (full or unique prefix). Omit to export a filtered set.
        session: Option<String>,
        /// Output format: md, json, jsonl.
        #[arg(long, default_value = "md")]
        format: String,
        /// Emit the canonical JSONL record stream (re-importable).
        #[arg(long)]
        canonical: bool,
        /// Write to this file instead of stdout.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// Filter: source kind (for filtered-set exports).
        #[arg(long)]
        source: Option<String>,
        /// Filter: model id.
        #[arg(long)]
        model: Option<String>,
        /// Filter: max sessions in a filtered-set export.
        #[arg(long, default_value_t = 100)]
        max_sessions: u64,
    },
    /// Add a tag or note to a session (annotations.jsonl; no shard rewrite).
    Annotate {
        /// Session ID (full or unique prefix).
        session: String,
        /// Tag value.
        #[arg(long, conflicts_with = "note")]
        tag: Option<String>,
        /// Note text.
        #[arg(long, conflicts_with = "tag")]
        note: Option<String>,
    },
    /// Compare two sessions by turn/tool structure.
    Diff {
        /// First session ID (full or unique prefix).
        a: String,
        /// Second session ID (full or unique prefix).
        b: String,
    },
    /// List annotations (tags/notes).
    Annotations {
        /// Filter by session id.
        #[arg(long)]
        session: Option<String>,
        /// Filter by kind (tag or note).
        #[arg(long)]
        kind: Option<String>,
        /// Filter by exact value.
        #[arg(long)]
        value: Option<String>,
    },
    /// Verify every indexed shard against the catalogs (hashes, header/footer).
    Verify,
    /// Repair the archive: drop corrupt/missing shards and rebuild the query DB.
    Repair,
}

/// ATIF v2.0 export: sealed-archive → Agent Trajectory Interchange Format.
#[derive(Subcommand)]
enum AtifAction {
    /// Export sessions as ATIF v2.0 `trajectories` NDJSON.
    Export {
        /// Session ID (full or unique prefix). Omit to export a filtered set.
        session: Option<String>,
        /// Maximum sessions/trajectories to export.
        #[arg(short = 'n', long, default_value_t = 50)]
        limit: u64,
        /// Restrict to one source kind.
        #[arg(long)]
        source: Option<String>,
        /// Only sessions started at/after this epoch ms.
        #[arg(long)]
        since: Option<i64>,
        /// Only sessions started at/before this epoch ms.
        #[arg(long)]
        until: Option<i64>,
        /// Write to this file instead of stdout.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// Output format: atif-jsonl (default) or atif-tar-zst.
        #[arg(long, default_value = "atif-jsonl")]
        format: String,
    },
}

/// Git automation subcommands (P6-1).
///
/// Staging and sealing stay separate, explicit commands; pull/push are plain
/// git. The LFS-aware commit lives at the top level as `atrain commit`.
#[derive(Subcommand, Debug, Clone)]
enum GitAction {
    /// Preflight checks before mutating operations.
    Check,
    /// Install atrain-managed git hooks (idempotent).
    HookInstall,
    /// Uninstall atrain-managed git hooks (never removes user hooks).
    HookUninstall,
}

fn main() {
    let cli = Cli::parse();
    let code = run(cli);
    std::process::exit(code);
}

fn run(cli: Cli) -> i32 {
    let result = dispatch(&cli);
    match result {
        Ok(()) => 0,
        Err(e) => {
            if cli.json {
                let envelope = json!({
                    "ok": false,
                    "command": command_name(&cli.command),
                    "data": null,
                    "warnings": [],
                    "errors": [e.to_string()],
                });
                println!("{}", serde_json::to_string(&envelope).unwrap());
            } else {
                eprintln!("error: {e}");
            }
            e.exit_code()
        }
    }
}

/// Stable JSON envelope label for every command path (success and errors).
fn command_name(cmd: &Command) -> &'static str {
    match cmd {
        Command::Init { .. } => "init",
        Command::Stage { .. } => "stage",
        Command::Setup { action } => match action {
            SetupAction::Init { .. } => "setup init",
            SetupAction::Register { .. } => "setup register",
            SetupAction::UpdateSources { .. } => "setup update-sources",
        },
        Command::StageSynthetics { .. } => "stage-synthetics",
        Command::Seal { .. } => "seal",
        Command::Compact { .. } => "compact",
        Command::Status => "status",
        Command::Recent { .. } => "recent",
        Command::Doctor { .. } => "doctor",
        Command::Commit { .. } => "commit",
        Command::Git { action } => match action {
            GitAction::Check => "git check",
            GitAction::HookInstall => "git hook install",
            GitAction::HookUninstall => "git hook uninstall",
        },
        Command::Cache { action } => match action {
            CacheAction::Cursors { .. } => "cache cursors",
            CacheAction::Rebuild => "cache rebuild",
            CacheAction::LinkCommits { .. } => "cache link-commits",
            CacheAction::Compact { .. } => "cache compact",
        },
        Command::Archive { action } => match action {
            ArchiveAction::Ls { .. } => "archive ls",
            ArchiveAction::Search { .. } => "archive search",
            ArchiveAction::Show { .. } => "archive show",
            ArchiveAction::Stats => "archive stats",
            ArchiveAction::Export { .. } => "archive export",
            ArchiveAction::Annotate { .. } => "archive annotate",
            ArchiveAction::Diff { .. } => "archive diff",
            ArchiveAction::Annotations { .. } => "archive annotations",
            ArchiveAction::Verify => "archive verify",
            ArchiveAction::Repair => "archive repair",
        },
        Command::Skill => "skill",
        Command::Atif { .. } => "atif",
        Command::Tui { .. } => "tui",
    }
}

fn dispatch(cli: &Cli) -> Result<(), Error> {
    let label = command_name(&cli.command);
    match &cli.command {
        Command::Init { git_lfs } => {
            let data = commands::init(cli.repo.as_deref(), *git_lfs, cli.quiet, cli.json)?;
            emit(cli, label, data, vec![]);
            Ok(())
        }
        Command::Stage { author_hash } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let (data, warnings) =
                commands::stage(&repo, author_hash.as_deref(), cli.quiet, cli.json)?;
            emit(cli, label, data, warnings);
            Ok(())
        }
        Command::Setup { action } => {
            match action {
                SetupAction::Init { git_lfs } => {
                    let data = commands::init(cli.repo.as_deref(), *git_lfs, cli.quiet, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
                SetupAction::Register {
                    name,
                    email,
                    pi_root,
                    pig_root,
                } => {
                    let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
                    let data = commands::register(
                        &repo,
                        name.as_deref(),
                        email.as_deref(),
                        pi_root.as_deref(),
                        pig_root.as_deref(),
                        cli.quiet,
                        cli.json,
                    )?;
                    emit(cli, label, data, vec![]);
                }
                SetupAction::UpdateSources { clean_not_found } => {
                    let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
                    let data =
                        commands::update_sources(&repo, *clean_not_found, cli.quiet, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
            }
            Ok(())
        }
        Command::StageSynthetics { sessions } => {
            if std::env::var("ATRAIN_DEV").is_err() {
                return Err(Error::Config(
                    "stage-synthetics is a dev-only command; set ATRAIN_DEV=1 to use it".into(),
                ));
            }
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::stage_synthetics(&repo, *sessions, cli.quiet, cli.json)?;
            emit(cli, label, data, vec![]);
            Ok(())
        }
        Command::Seal {
            max_sessions,
            dry_run,
            no_links,
            author_hash,
        } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let (data, warnings) = commands::seal(
                &repo,
                *max_sessions,
                *dry_run,
                *no_links,
                author_hash.as_deref(),
                cli.quiet,
                cli.json,
            )?;
            emit(cli, label, data, warnings);
            Ok(())
        }
        Command::Compact { dry_run } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::compact(&repo, *dry_run, cli.quiet, cli.json)?;
            emit(cli, label, data, vec![]);
            Ok(())
        }
        Command::Status => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::status(&repo, cli.json)?;
            emit(cli, label, data, vec![]);
            Ok(())
        }
        Command::Recent {
            limit,
            author_hash,
            source,
            since,
            until,
            session,
            no_tui,
        } => {
            // No `emit` here: `recent` owns stdout in every mode (JSONL
            // messages, the plain document, or the TUI viewer), so no
            // envelope line may pollute it.
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            commands::recent(
                &repo,
                author_hash.as_deref(),
                commands::RecentArgs {
                    limit: *limit,
                    source: source.clone(),
                    since: *since,
                    until: *until,
                    session: session.clone(),
                    no_tui: *no_tui,
                },
                cli.json,
                cli.quiet,
            )?;
            Ok(())
        }
        Command::Doctor { fix } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let (data, warnings) = commands::doctor(&repo, *fix, cli.quiet, cli.json)?;
            emit(cli, label, data, warnings);
            Ok(())
        }
        Command::Commit { message } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::git_commit_cmd(&repo, message.as_deref(), cli.json)?;
            emit(cli, label, data, vec![]);
            Ok(())
        }
        Command::Git { action } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            match action {
                GitAction::Check => {
                    let data = commands::git_check(&repo, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
                GitAction::HookInstall => {
                    let data = commands::git_hook_install(&repo, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
                GitAction::HookUninstall => {
                    let data = commands::git_hook_uninstall(&repo, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
            }
            Ok(())
        }
        Command::Cache { action } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            match action {
                CacheAction::Cursors { path } => {
                    let data =
                        commands::cursors_reset(&repo, path.as_deref(), cli.quiet, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
                CacheAction::Rebuild => {
                    let data = commands::query_rebuild(&repo, cli.quiet, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
                CacheAction::LinkCommits { out } => {
                    let (data, warnings) =
                        commands::link_commits(&repo, out.as_deref(), cli.quiet, cli.json)?;
                    emit(cli, label, data, warnings);
                }
                CacheAction::Compact { dry_run } => {
                    let data = commands::compact(&repo, *dry_run, cli.quiet, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
            }
            Ok(())
        }
        Command::Archive { action } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            match action {
                ArchiveAction::Ls {
                    limit,
                    offset,
                    source,
                    project,
                    model,
                    since,
                    until,
                    title,
                    sort,
                } => {
                    let data = commands::ls(
                        &repo,
                        commands::LsArgs {
                            limit: *limit,
                            offset: *offset,
                            source: source.clone(),
                            project: project.clone(),
                            model: model.clone(),
                            since: *since,
                            until: *until,
                            title: title.clone(),
                            sort: sort.clone(),
                        },
                        cli.json,
                    )?;
                    emit(cli, label, data, vec![]);
                }
                ArchiveAction::Search {
                    query,
                    limit,
                    offset,
                    source,
                    session,
                    role,
                    kind,
                } => {
                    let data = commands::search(
                        &repo,
                        commands::SearchArgs {
                            query: query.clone(),
                            limit: *limit,
                            offset: *offset,
                            source: source.clone(),
                            session: session.clone(),
                            role: role.clone(),
                            kind: kind.clone(),
                        },
                        cli.json,
                    )?;
                    emit(cli, label, data, vec![]);
                }
                ArchiveAction::Show { session, format } => {
                    let data = commands::show(&repo, session, format, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
                ArchiveAction::Stats => {
                    let data = commands::stats(&repo, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
                ArchiveAction::Export {
                    session,
                    format,
                    canonical,
                    out,
                    source,
                    model,
                    max_sessions,
                } => {
                    let data = commands::export(
                        &repo,
                        commands::ExportArgs {
                            session: session.clone(),
                            format: format.clone(),
                            canonical: *canonical,
                            out: out.clone(),
                            source: source.clone(),
                            model: model.clone(),
                            max_sessions: *max_sessions,
                        },
                        cli.quiet,
                        cli.json,
                    )?;
                    emit(cli, label, data, vec![]);
                }
                ArchiveAction::Annotate { session, tag, note } => {
                    let data = commands::annotate(
                        &repo,
                        session,
                        tag.as_deref(),
                        note.as_deref(),
                        cli.quiet,
                        cli.json,
                    )?;
                    emit(cli, label, data, vec![]);
                }
                ArchiveAction::Diff { a, b } => {
                    let data = commands::diff(&repo, a, b, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
                ArchiveAction::Annotations {
                    session,
                    kind,
                    value,
                } => {
                    let data = commands::annotations_list(
                        &repo,
                        session.as_deref(),
                        kind.as_deref(),
                        value.as_deref(),
                        cli.json,
                    )?;
                    emit(cli, label, data, vec![]);
                }
                ArchiveAction::Verify => {
                    let data = commands::verify(&repo, cli.quiet, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
                ArchiveAction::Repair => {
                    let data = commands::repair(&repo, cli.json)?;
                    emit(cli, label, data, vec![]);
                }
            }
            Ok(())
        }
        Command::Skill => {
            if cli.json {
                emit(cli, label, json!({ "content": SKILL_MD }), vec![]);
            } else {
                print!("{SKILL_MD}");
            }
            Ok(())
        }
        Command::Atif { action } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            match action {
                AtifAction::Export {
                    session,
                    limit,
                    source,
                    since,
                    until,
                    out,
                    format,
                } => {
                    commands::atif_export(
                        &repo,
                        None,
                        commands::AtifArgs {
                            limit: *limit,
                            source: source.clone(),
                            since: *since,
                            until: *until,
                            session: session.clone(),
                            out: out.clone(),
                            format: format.clone(),
                        },
                        cli.quiet,
                    )?;
                }
            }
            Ok(())
        }
        Command::Tui {
            repo,
            no_color,
            print_keys,
        } => {
            if *print_keys {
                print!("{}", tui::keys::print_keys());
                return Ok(());
            }
            let repo = atrain_core::config::Repo::resolve(repo.as_deref())?;
            tui::run_tui(repo, *no_color)?;
            Ok(())
        }
    }
}

fn emit(cli: &Cli, command: &str, data: Value, warnings: Vec<String>) {
    if cli.json {
        let envelope = json!({
            "ok": true,
            "command": command,
            "data": data,
            "warnings": warnings,
            "errors": [],
        });
        println!("{}", serde_json::to_string(&envelope).unwrap());
    } else if !cli.quiet {
        // Human summary; command implementations already printed details.
        let _ = (command, data);
    }
}
