//! `atrain` binary: clap command tree, `--json` envelope, exit codes.
//!
//! Exit codes (doc/plan.md section 10): 0 success, 1 runtime/IO/parse,
//! 2 usage/config, 3 integrity, 4 git/LFS precondition, 5 seal aborted.
//! Progress goes to stderr; JSON goes to stdout.

mod commands;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};

use atrain_core::error::Error;

#[derive(Parser)]
#[command(name = "atrain", version, about = "Agent Trajectory Index")]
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
    /// Stage synthetic sessions into staging (dev/test aid; real ingest is P2).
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
    /// List sessions from the session catalog.
    Ls {
        /// Maximum rows to show.
        #[arg(long, default_value_t = 50)]
        limit: u64,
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
        Command::StageSynthetics { .. } => "stage-synthetics",
        Command::Seal { .. } => "seal",
        Command::Status => "status",
        Command::Doctor { .. } => "doctor",
        Command::Verify => "verify",
        Command::Query { .. } => "query",
        Command::Ls { .. } => "ls",
        Command::Show { .. } => "show",
        Command::Stats => "stats",
    }
}

fn dispatch(cli: &Cli) -> Result<(), Error> {
    match &cli.command {
        Command::Init { git_lfs } => {
            let data = commands::init(cli.repo.as_deref(), *git_lfs, cli.quiet, cli.json)?;
            emit(cli, "init", data, vec![]);
            Ok(())
        }
        Command::StageSynthetics { sessions } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::stage_synthetics(&repo, *sessions, cli.quiet, cli.json)?;
            emit(cli, "stage-synthetics", data, vec![]);
            Ok(())
        }
        Command::Seal {
            max_sessions,
            dry_run,
        } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::seal(&repo, *max_sessions, *dry_run, cli.quiet, cli.json)?;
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
        Command::Ls { limit } => {
            let repo = atrain_core::config::Repo::resolve(cli.repo.as_deref())?;
            let data = commands::ls(&repo, *limit, cli.json)?;
            emit(cli, "ls", data, vec![]);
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
