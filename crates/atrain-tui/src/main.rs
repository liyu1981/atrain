//! `atrain-tui` binary: P5-1 shell entry point.
//!
//! Flags: `--repo <path>`, `--print-keys`, `--no-color` (`NO_COLOR` also
//! honoured). Exit is always clean: the alternate screen is left and raw
//! mode disabled even on errors.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // --print-keys: document the keymap and exit (no terminal needed).
    if args.iter().any(|a| a == "--print-keys") {
        print!("{}", atrain_tui::keys::print_keys());
        return ExitCode::SUCCESS;
    }

    let mut repo = None;
    let mut no_color = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" => {
                if i + 1 < args.len() {
                    repo = Some(PathBuf::from(&args[i + 1]));
                    i += 1;
                } else {
                    eprintln!("error: --repo needs a path");
                    return ExitCode::from(2);
                }
            }
            "--no-color" => no_color = true,
            "--help" | "-h" => {
                println!(
                    "usage: atrain-tui [--repo <path>] [--no-color] [--print-keys]\n\
                     \n\
                     Interactive browser and scan/seal/save surface for atrain.\n\
                     The TUI never pushes to Git automatically."
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("error: unknown argument {other:?}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let app = atrain_tui::App::new();
    match atrain_tui::run(app, repo, no_color) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn print_keys_output_is_complete() {
        // The binary path just prints; exercise the library function.
        let out = atrain_tui::keys::print_keys();
        assert!(out.contains("q / Esc"));
        assert!(out.contains("y / n"));
    }
}
