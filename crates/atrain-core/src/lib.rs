//! Core library for atrain (Agent Trajectory Index).
//!
//! This crate will host the canonical record model, source adapters, ingest,
//! staging, the archive shard codec, catalogs, the SQLite query layer,
//! redaction, and git helpers. It must never depend on the CLI or TUI crates.
//!
//! See `doc/plan.md` for the architecture. The workspace bootstrap lands in
//! Phase 0; real modules start in Phase 1.

#[cfg(test)]
mod tests {
    #[test]
    fn workspace_builds() {
        // Placeholder so `cargo test` has something to run on an empty workspace.
        assert_eq!(2 + 2, 4);
    }
}
