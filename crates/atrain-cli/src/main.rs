//! `atrain` binary: clap command tree, `--json` envelope, exit codes.
//!
//! Exit codes (doc/plan.md section 10): 0 success, 1 runtime/IO/parse,
//! 2 usage/config, 3 integrity, 4 git/LFS precondition, 5 seal aborted.
//! Progress goes to stderr; JSON goes to stdout.

mod commands;
mod progress;
pub mod tui;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};

use atrain_core::error::Error;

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
        /// Prefix shards as this committer (8-char hash). Default: the
        /// current git user.
        #[arg(long, value_name = "HASH")]
        author_hash: Option<String>,
    },
    /// Report staged vs sealed state, catalogs, and query DB health.
    Status,
    /// Check repo-local state, manifest/catalog drift, and shard integrity.
    Doctor {
        /// Apply safe repairs (create missing local state).
        #[arg(long)]
        fix: bool,
    },
    /// Verify every indexed shard against the catalogs (hashes, header/footer).
    Verify,
    /// Rebuild the local query DB from all shards.
    Query {
        #[command(subcommand)]
        action: QueryAction,
    },
    /// List sessions from the query DB (filters compose in SQL).
    Ls {
        /// Maximum rows to show.
        #[arg(long, default_value_t = 50)]
        limit: u64,
        /// Skip this many rows (pagination).
        #[arg(long, default_value_t = 0)]
        offset: u64,
        /// Restrict to one source kind (pi, pig, opencode).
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
    /// Commit pending shards/catalogs/.gitattributes (LFS-aware).
    Commit {
        /// Commit message; without it, git opens the editor.
        #[arg(short = 'm', long = "message")]
        message: Option<String>,
    },
    /// Git automation for the single-writer archive (Phase 6).
    Git {
        #[command(subcommand)]
        action: GitAction,
    },
    /// Repair the archive: drop corrupt/missing shards and rebuild the query DB.
    Repair,
    /// Reset scan cursors so sources are re-scanned in full.
    Cursors {
        #[command(subcommand)]
        action: CursorsAction,
    },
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

/// Cursor maintenance subcommands.
#[derive(Subcommand, Debug, Clone)]
enum CursorsAction {
    /// Drop cursors so the next `scan` fully re-parses and re-stages the
    /// source files (e.g. to re-archive media after a parser fix).
    Reset {
        /// Only reset cursors whose source path contains this substring
        /// (omitted: reset every tracked cursor).
        #[arg(long)]
        path: Option<String>,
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

#[derive(Subcommand)]
enum QueryAction {
    /// Delete and rebuild .atrain/query.db from all shards.
    Rebuild,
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

fn command_name(cmd: &Command) -> &'static str {
    match cmd {
        Command::Init { .. } => "init",
        Command::Stage { .. } => "stage",
        Command::Register { .. } => "register",
        Command::StageSynthetics { .. } => "stage-synthetics",
        Command::Seal { .. } => "seal",
        Command::Status => "status",
        Command::Doctor { .. } => "doctor",
        Command::Verify => "verify",
        Command::Query { .. } => "query",
        Command::Ls { .. } => "ls",
        Command::Search { .. } => "search",
        Command::Show { .. } => "show",
        Command::Stats => "stats",
        Command::Export { .. } => "export",
        Command::Annotate { .. } => "annotate",
        Command::Diff { .. } => "diff",
        Command::Annotations { .. } => "annotations",
        Command::Commit { .. } => "commit",
        Command::Git { .. } => "git",
        Command::Repair => "repair",
        Command::Cursors { .. } => "cursors",
        Command::Tui { .. } => "tui",
    }
}

fn dispatch(cli: &Cli) -> Result<(), Error> {
    match &cli.command {
        Command::Init { git_lfs } => {
            let data = commands::init(cli.repo.as_deref(), *git_lfs, cli.quiet, cli.json)?;
            emit(cli, "init", data, vec![]);
            Ok(())
        }
        Command::Stage { author_hash } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::stage(&repo, author_hash.as_deref(), cli.quiet, cli.json)?;
            emit(cli, "stage", data, vec![]);
            Ok(())
        }
        Command::Register {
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
            emit(cli, "register", data, vec![]);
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
            emit(cli, "stage-synthetics", data, vec![]);
            Ok(())
        }
        Command::Seal {
            max_sessions,
            dry_run,
            author_hash,
        } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::seal(
                &repo,
                *max_sessions,
                *dry_run,
                author_hash.as_deref(),
                cli.quiet,
                cli.json,
            )?;
            emit(cli, "seal", data, vec![]);
            Ok(())
        }
        Command::Status => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::status(&repo, cli.json)?;
            emit(cli, "status", data, vec![]);
            Ok(())
        }
        Command::Doctor { fix } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let (data, warnings) = commands::doctor(&repo, *fix, cli.quiet, cli.json)?;
            emit(cli, "doctor", data, warnings);
            Ok(())
        }
        Command::Verify => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::verify(&repo, cli.quiet, cli.json)?;
            emit(cli, "verify", data, vec![]);
            Ok(())
        }
        Command::Query { action } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            match action {
                QueryAction::Rebuild => {
                    let data = commands::query_rebuild(&repo, cli.quiet, cli.json)?;
                    emit(cli, "query-rebuild", data, vec![]);
                }
            }
            Ok(())
        }
        Command::Ls {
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
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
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
            emit(cli, "ls", data, vec![]);
            Ok(())
        }
        Command::Search {
            query,
            limit,
            offset,
            source,
            session,
            role,
            kind,
        } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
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
            emit(cli, "search", data, vec![]);
            Ok(())
        }
        Command::Show { session, format } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::show(&repo, session, format, cli.json)?;
            emit(cli, "show", data, vec![]);
            Ok(())
        }
        Command::Stats => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::stats(&repo, cli.json)?;
            emit(cli, "stats", data, vec![]);
            Ok(())
        }
        Command::Export {
            session,
            format,
            canonical,
            out,
            source,
            model,
            max_sessions,
        } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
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
            emit(cli, "export", data, vec![]);
            Ok(())
        }
        Command::Annotate { session, tag, note } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::annotate(
                &repo,
                session,
                tag.as_deref(),
                note.as_deref(),
                cli.quiet,
                cli.json,
            )?;
            emit(cli, "annotate", data, vec![]);
            Ok(())
        }
        Command::Diff { a, b } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::diff(&repo, a, b, cli.json)?;
            emit(cli, "diff", data, vec![]);
            Ok(())
        }
        Command::Annotations {
            session,
            kind,
            value,
        } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::annotations_list(
                &repo,
                session.as_deref(),
                kind.as_deref(),
                value.as_deref(),
                cli.json,
            )?;
            emit(cli, "annotations", data, vec![]);
            Ok(())
        }
        Command::Commit { message } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::git_commit_cmd(&repo, message.as_deref(), cli.json)?;
            emit(cli, "commit", data, vec![]);
            Ok(())
        }
        Command::Git { action } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            match action {
                GitAction::Check => {
                    let data = commands::git_check(&repo, cli.json)?;
                    emit(cli, "git-check", data, vec![]);
                    Ok(())
                }
                GitAction::HookInstall => {
                    let data = commands::git_hook_install(&repo, cli.json)?;
                    emit(cli, "git-hook-install", data, vec![]);
                    Ok(())
                }
                GitAction::HookUninstall => {
                    let data = commands::git_hook_uninstall(&repo, cli.json)?;
                    emit(cli, "git-hook-uninstall", data, vec![]);
                    Ok(())
                }
            }
        }
        Command::Repair => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::repair(&repo, cli.json)?;
            emit(cli, "repair", data, vec![]);
            Ok(())
        }
        Command::Cursors { action } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            match action {
                CursorsAction::Reset { path } => {
                    let data =
                        commands::cursors_reset(&repo, path.as_deref(), cli.quiet, cli.json)?;
                    emit(cli, "cursors reset", data, vec![]);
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
