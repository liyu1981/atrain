//! `atrain` binary entry point.
//!
//! The clap command tree, `--json` envelope, and exit codes land in Phase 1.
//! For now this is a build-check stub only.

fn main() {
    println!("atrain {} (bootstrap stub)", env!("CARGO_PKG_VERSION"));
}

#[cfg(test)]
mod tests {
    #[test]
    fn stub_runs() {
        // Keeps the binary target covered by `cargo test` on an empty workspace.
        let version = env!("CARGO_PKG_VERSION");
        assert!(!version.is_empty());
    }
}
