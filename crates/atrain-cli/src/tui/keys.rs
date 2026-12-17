#![allow(dead_code)]
//! Keymap documentation (P5-1). `atrain-tui --print-keys` prints this list;
//! the help overlay renders the same table (P5-9 asserts full coverage).

/// `(keys, description)` pairs, in help-overlay order.
pub const KEY_HELP: &[(&str, &str)] = &[
    ("?", "toggle this help overlay"),
    ("q / Esc", "quit from any view (q) or go back (Esc)"),
    ("Ctrl-C", "quit from anywhere"),
    ("Ctrl-Y", "copy the current screen to the clipboard"),
    ("1 / d", "dashboard (stats, operations, doctor)"),
    ("2 / s", "session list"),
    ("3 / c", "commits (commit ↔ message mention maps)"),
    ("4 / f", "search"),
    ("5 / t", "stats"),
    ("1-5", "jump to a view (tab-bar order)"),
    ("Tab / Shift-Tab", "cycle through the tab bar"),
    (
        "Tab / ← →  (search)",
        "focus a filter field and cycle its value (source, project, agent, provider, role, kind, committer)",
    ),
    (
        "/  (drawer)",
        "filter messages inside the open session; n/p walk the matches",
    ),
    (
        "mouse",
        "click tabs, cards and labels · wheel moves the selection",
    ),
    ("r", "refresh current view"),
    ("(sessions)", "/ filter · j/k or ↑/↓ move · n/p pages"),
    (
        "(sessions)",
        "o cycle sort · c cycle source · a cycle committer · Enter open",
    ),
    (
        "(drawer)",
        "Enter open · j/k move · space expand · c canonical · n/p pages · Esc close",
    ),
    (
        "(search)",
        "/ edit query · Enter run · j/k select · Enter jump",
    ),
    (
        "(commits)",
        "j/k move · Enter opens the commit's messages in the drawer",
    ),
    (
        "(dashboard)",
        "j/k select an operation · Enter ask y/N (never pushes)",
    ),
    ("y / n", "answer a confirmation prompt"),
    ("any key", "close the operation result dialog"),
];

/// Render the key table as plain text (for `--print-keys`).
pub fn print_keys() -> String {
    let mut out = String::from("atrain-tui keys:\n");
    for (keys, description) in KEY_HELP {
        out.push_str(&format!("  {keys:<12} {description}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_a_description() {
        for (keys, description) in KEY_HELP {
            assert!(!keys.is_empty());
            assert!(!description.is_empty());
        }
    }

    #[test]
    fn print_keys_is_stable() {
        let a = print_keys();
        let b = print_keys();
        assert_eq!(a, b);
        assert!(a.contains("atrain-tui keys:"));
        assert!(a.lines().count() == KEY_HELP.len() + 1);
    }
}
