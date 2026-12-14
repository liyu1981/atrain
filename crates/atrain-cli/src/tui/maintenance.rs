//! Doctor and media/LFS state for the dashboard (P5-8 — the old
//! Maintenance view merged into the dashboard).
//!
//! The operations themselves live in [`crate::tui::actions::ACTIONS`];
//! this module only holds the report the dashboard renders. Nothing here
//! pushes to Git.

#[derive(Default)]
pub struct MaintenanceState {
    /// Cached doctor report + media/LFS state for rendering.
    pub doctor: Option<atrain_core::doctor::DoctorReport>,
    pub media: Option<atrain_core::doctor::MediaLfsState>,
}

impl MaintenanceState {
    /// Refresh the doctor report and media/LFS state (file reads only).
    pub fn refresh(&mut self, repo: &atrain_core::config::Repo) {
        self.doctor = atrain_core::doctor::run(repo, false).ok();
        self.media = atrain_core::doctor::media_lfs_state(repo).ok();
    }
}
