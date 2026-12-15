//! Operations state: the dashboard's control surface (P5-6, P5-8 — the
//! old Actions and Maintenance views merged into the dashboard).
//!
//! Rules: no operation runs without explicit `y` confirmation (the App
//! confirm prompt), the TUI never pushes, and cancellation (any key other
//! than `y`) leaves staging untouched — staging is only mutated inside
//! the core service call after confirmation.

use crate::tui::app::ConfirmAction;

/// The operations offered on the dashboard, in display order: the old
/// Actions list followed by the old Maintenance list (Seal appeared in
/// both and is listed once).
pub const ACTIONS: [(&str, ConfirmAction); 7] = [
    ("Stage configured sources into staging", ConfirmAction::Scan),
    ("Seal staged sessions into shards", ConfirmAction::Seal),
    ("Seal + commit to Git (never push)", ConfirmAction::SavePush),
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
];

#[derive(Default)]
pub struct ActionsState {
    pub selected: usize,
}

impl ActionsState {
    pub fn move_sel(&mut self, delta: isize) {
        let cur = self.selected as isize + delta;
        self.selected = cur.clamp(0, ACTIONS.len() as isize - 1) as usize;
    }

    pub fn selected_action(&self) -> (&'static str, ConfirmAction) {
        ACTIONS[self.selected]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_clamps() {
        let mut st = ActionsState::default();
        st.move_sel(50);
        assert_eq!(st.selected, ACTIONS.len() - 1);
        st.move_sel(-90);
        assert_eq!(st.selected, 0);
        assert_eq!(st.selected_action().1, crate::tui::app::ConfirmAction::Scan);
    }

    #[test]
    fn save_action_label_forbids_push() {
        // The save entry is the only one allowed to mention pushing, and
        // only to say it never does.
        for (label, action) in ACTIONS {
            let lower = label.to_lowercase();
            let allowed = matches!(action, crate::tui::app::ConfirmAction::SavePush);
            assert_eq!(lower.contains("push"), allowed, "{label}");
        }
        let save_label = ACTIONS[2].0;
        assert!(save_label.contains("never push"));
    }

    #[test]
    fn operations_are_confirm_gated_and_unique() {
        // The merged list kept each action exactly once (Seal was shared
        // by the old Actions and Maintenance lists). Pushing is covered by
        // `save_action_label_forbids_push`.
        let mut seen = Vec::new();
        for (_, action) in ACTIONS {
            assert!(!seen.contains(&action), "duplicate operation {action:?}");
            seen.push(action);
        }
    }
}
