//! Scan/Seal/Save control surface state (P5-6).
//!
//! Rules: no operation runs without explicit `y` confirmation (the App
//! confirm prompt), the TUI never pushes, and cancellation (any key other
//! than `y`) leaves staging untouched — staging is only mutated inside the
//! core service call after confirmation.

/// The operations offered in this view, in display order.
pub const ACTIONS: [(&str, crate::tui::app::ConfirmAction); 3] = [
    (
        "Scan configured sources into staging",
        crate::tui::app::ConfirmAction::Scan,
    ),
    (
        "Seal staged sessions into shards",
        crate::tui::app::ConfirmAction::Seal,
    ),
    (
        "Seal + commit to Git (never push)",
        crate::tui::app::ConfirmAction::SavePush,
    ),
];

#[derive(Default)]
pub struct ActionsState {
    pub selected: usize,
    /// Last operation result line (also mirrored into App.status).
    pub last_result: Option<String>,
}

impl ActionsState {
    pub fn move_sel(&mut self, delta: isize) {
        let cur = self.selected as isize + delta;
        self.selected = cur.clamp(0, ACTIONS.len() as isize - 1) as usize;
    }

    pub fn selected_action(&self) -> (&'static str, crate::tui::app::ConfirmAction) {
        ACTIONS[self.selected]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_clamps() {
        let mut st = ActionsState::default();
        st.move_sel(5);
        assert_eq!(st.selected, 2);
        st.move_sel(-9);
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
}
