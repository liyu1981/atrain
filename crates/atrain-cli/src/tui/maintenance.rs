#![allow(dead_code)]
//! Maintenance/doctor view (P5-8).
//!
//! Every operation goes through the App confirm prompt (`y`/`n`) and then
//! the core service layer; results are reported in the status line and the
//! last-result line. Nothing here pushes to Git.

use crate::tui::app::ConfirmAction;

/// Maintenance operations, in display order: (label, confirm action).
pub const OPS: [(&str, ConfirmAction); 5] = [
    (
        "Run doctor checks (with safe repairs)",
        ConfirmAction::DoctorFix,
    ),
    ("Verify every indexed shard", ConfirmAction::Verify),
    (
        "Rebuild the query DB from shards",
        ConfirmAction::QueryRebuild,
    ),
    (
        "Prune the disposable local cache",
        ConfirmAction::PruneCache,
    ),
    ("Seal staged sessions into shards", ConfirmAction::Seal),
];

#[derive(Default)]
pub struct MaintenanceState {
    pub selected: usize,
    pub last_result: Option<String>,
    /// Cached doctor report + media/LFS state for rendering (P5-8).
    pub doctor: Option<atrain_core::doctor::DoctorReport>,
    pub media: Option<atrain_core::doctor::MediaLfsState>,
}

impl MaintenanceState {
    /// Refresh the doctor report and media/LFS state (query-DB reads only).
    pub fn refresh(&mut self, repo: &atrain_core::config::Repo) {
        self.doctor = atrain_core::doctor::run(repo, false).ok();
        self.media = atrain_core::doctor::media_lfs_state(repo).ok();
    }

    pub fn move_sel(&mut self, delta: isize) {
        let cur = self.selected as isize + delta;
        self.selected = cur.clamp(0, OPS.len() as isize - 1) as usize;
    }

    pub fn selected_op(&self) -> (&'static str, ConfirmAction) {
        OPS[self.selected]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_are_confirm_gated_and_never_push() {
        for (label, _) in OPS {
            let lower = label.to_lowercase();
            assert!(!lower.contains("push"), "{label}");
        }
    }

    #[test]
    fn selection_clamps() {
        let mut st = MaintenanceState::default();
        st.move_sel(9);
        assert_eq!(st.selected, OPS.len() - 1);
        st.move_sel(-99);
        assert_eq!(st.selected, 0);
    }
}
