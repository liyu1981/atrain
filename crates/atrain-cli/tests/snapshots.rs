//! P5-9: TestBackend snapshot tests covering every view, plus keybinding
//! documentation coverage (every key in the app appears in KEY_HELP).

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

use atrain_cli::tui::app::{App, View};
use atrain_cli::tui::render::{HINT_LINE, draw};

fn press(app: &mut App, code: KeyCode) {
    app.on_key(crossterm::event::KeyEvent::new(code, KeyModifiers::NONE));
}

fn snap(app: &App) -> String {
    snap_sized(app, 80, 24)
}

fn snap_sized(app: &App, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| draw(f, app, false)).unwrap();
    let buf = terminal.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..height {
        for x in 0..width {
            out.push_str(buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "));
        }
        out.push('\n');
    }
    out
}

fn seeded_app() -> App {
    // Empty repo: enough for shell-level snapshots of every view.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();
    let mut app = App::new();
    app.open_repo(dir.path().to_path_buf());
    // Keep the tempdir alive for the process lifetime of the test.
    std::mem::forget(dir);
    app
}

#[test]
fn search_filter_focus_and_cycle() {
    let mut app = seeded_app();
    app.view = View::Search;
    app.search.inputting = false;
    app.search.options = atrain_core::search::SearchFilterOptions {
        source_kind: vec!["pi".into(), "pig".into()],
        ..Default::default()
    };
    app.committer_hashes = vec!["aaaaaaaa".into(), "bbbbbbbb".into()];
    // Tab moves the focus brackets across the seven filter fields.
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.search.focus, 1);
    press(&mut app, KeyCode::BackTab);
    press(&mut app, KeyCode::BackTab);
    assert_eq!(app.search.focus, 6);
    // Left/Right cycle the focused field's value, wrapping through "all".
    press(&mut app, KeyCode::Char('3'));
    assert_eq!(app.view, View::Commits);
    app.view = View::Search;
    app.search.inputting = false;
    // The committer field cycles the registered authors.
    press(&mut app, KeyCode::Right);
    assert_eq!(app.search.filters.value(6), Some("aaaaaaaa"));
    press(&mut app, KeyCode::Right);
    assert_eq!(app.search.filters.value(6), Some("bbbbbbbb"));
    press(&mut app, KeyCode::Right);
    assert_eq!(app.search.filters.value(6), None);
    // kind has no distinct values, so it stays on "all".
    press(&mut app, KeyCode::BackTab);
    assert_eq!(app.search.focus, 5);
    press(&mut app, KeyCode::Right);
    assert_eq!(app.search.filters.value(5), None);
    press(&mut app, KeyCode::BackTab);
    press(&mut app, KeyCode::BackTab);
    press(&mut app, KeyCode::BackTab);
    press(&mut app, KeyCode::BackTab);
    press(&mut app, KeyCode::BackTab);
    assert_eq!(app.search.focus, 0);
    press(&mut app, KeyCode::Right);
    assert_eq!(app.search.filters.value(0), Some("pi"));
    press(&mut app, KeyCode::Right);
    assert_eq!(app.search.filters.value(0), Some("pig"));
    press(&mut app, KeyCode::Right);
    assert_eq!(app.search.filters.value(0), None);
}

#[test]
fn snapshot_dashboard() {
    let app = seeded_app();
    let s = snap(&app);
    assert!(s.contains("atrain · Dashboard"));
    // Card-based dashboard: stat cards + contents.
    assert!(s.contains("Staging"));
    assert!(s.contains("0 session(s)"));
    assert!(s.contains("Health"));
}

#[test]
fn snapshot_sessions_empty() {
    let mut app = seeded_app();
    press(&mut app, KeyCode::Char('s'));
    assert_eq!(app.view, View::Sessions);
    let s = snap(&app);
    assert!(s.contains("atrain · Sessions"));
    assert!(s.contains("source: all"));
    assert!(s.contains("no sessions match") || s.contains("session"));
}

#[test]
fn snapshot_search() {
    let mut app = seeded_app();
    press(&mut app, KeyCode::Char('f'));
    assert_eq!(app.view, View::Search);
    let s = snap(&app);
    assert!(s.contains("atrain · Search"));
    assert!(s.contains("query:"));
}

#[test]
fn snapshot_dashboard_carries_operations_and_doctor() {
    let mut app = seeded_app();
    press(&mut app, KeyCode::Char('d'));
    assert_eq!(app.view, View::Dashboard);
    // Tall body: the merged operations card and the doctor report both fit
    // (they used to be the Actions and Maintenance views).
    let s = snap_sized(&app, 80, 40);
    assert!(s.contains("atrain · Dashboard"));
    assert!(s.contains("Staging"));
    assert!(
        s.contains("Seal staged sessions into shards"),
        "the old Actions list is on the dashboard"
    );
    assert!(
        s.contains("Verify every indexed shard"),
        "the old Maintenance list is on the dashboard"
    );
    assert!(s.contains("doctor"), "doctor report");
    assert!(s.contains("operations"), "operations card");
    // The doctor card sits above the operations card.
    let doctor_at = s.find("doctor").unwrap();
    let ops_at = s.find("operations (Enter").unwrap();
    assert!(
        doctor_at < ops_at,
        "doctor card must render above the operations card"
    );
}

#[test]
fn snapshot_stats() {
    let mut app = seeded_app();
    press(&mut app, KeyCode::Char('t'));
    assert_eq!(app.view, View::Stats);
    let s = snap(&app);
    assert!(s.contains("atrain · Stats"));
    assert!(s.contains("Storage"));
}

#[test]
fn clickable_labels_are_styled() {
    use ratatui::style::{Color, Modifier};

    let app = seeded_app();
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| draw(f, &app, false)).unwrap();
    let buf = terminal.backend().buffer();

    // The hint line's `help` is drawn as a clickable label: cyan and
    // underlined, while the plain text around it is not.
    let y = 23;
    let x = HINT_LINE.find("help").unwrap() as u16;
    let label = buf.cell((x, y)).unwrap();
    assert!(
        label.style().add_modifier.contains(Modifier::UNDERLINED),
        "help must be underlined"
    );
    assert_eq!(label.style().fg, Some(Color::Cyan), "help must be cyan");
    let plain = buf.cell((x - 1, y)).unwrap();
    assert!(
        !plain.style().add_modifier.contains(Modifier::UNDERLINED),
        "the text around the label must stay plain"
    );
}

#[test]
fn snapshot_help_overlay() {
    let mut app = seeded_app();
    press(&mut app, KeyCode::Char('?'));
    assert!(app.help_open);
    let s = snap(&app);
    assert!(s.contains("Keys"));
    // The overlay lists every documented key group.
    for (keys, _) in atrain_cli::tui::keys::KEY_HELP {
        let first = keys.split(' ').next().unwrap();
        assert!(s.contains(first), "help missing {keys}");
    }
    // On a screen tall enough for the table it is a popup dialog: the
    // shell around it — title bar and bottom hint line — stays visible.
    // (A 24-row terminal clamps the dialog to the screen; every key wins
    // over the surrounding chrome there.)
    let tall = snap_sized(&app, 80, 40);
    assert!(tall.contains("atrain ·"), "title bar hidden by help");
    assert!(
        tall.contains("? help · Tab or 1-5 views"),
        "hint line hidden by help"
    );
}

#[test]
fn snapshot_confirmation_prompt() {
    let mut app = seeded_app();
    app.request_confirm(atrain_cli::tui::app::ConfirmAction::Seal);
    let s = snap(&app);
    assert!(s.contains("[y/N]"));
    assert!(s.contains("Seal staged sessions into a shard?"));
}

#[test]
fn session_drawer_snapshot() {
    let mut app = seeded_app();
    press(&mut app, KeyCode::Char('s'));
    // Open the drawer over the sessions view (hand-built state, no DB).
    app.detail = Some(manual_detail());
    let s = snap(&app);
    // The underlying view does not change; the drawer overlays it.
    assert!(s.contains("atrain · Sessions"), "{s}");
    assert!(s.contains("drawer session"), "{s}");
    assert!(s.contains("drawer content here"), "{s}");
}

/// A detail state with one expanded message (built by hand, no DB).
fn manual_detail() -> atrain_cli::tui::detail::DetailState {
    use atrain_core::listing::{MessageRow, PartRow};
    let msg = MessageRow {
        id: "m0".into(),
        session_id: "s0".into(),
        seq: 0,
        role: "user".into(),
        timestamp: 0,
        model_id: None,
        input_tokens: None,
        output_tokens: None,
        cost_usd: None,
        metadata_json: None,
    };
    let part = PartRow {
        id: "p0".into(),
        message_id: "m0".into(),
        session_id: "s0".into(),
        seq: 0,
        kind: "text".into(),
        tool_call_id: None,
        text: Some("drawer content here".into()),
        tool_name: None,
        tool_args_json: None,
        is_error: None,
        chunked: false,
    };
    let mut parts = std::collections::HashMap::new();
    parts.insert(atrain_cli::tui::detail::message_key("s0", "m0"), vec![part]);
    let mut expanded = std::collections::HashSet::new();
    expanded.insert("m0".to_string());
    atrain_cli::tui::detail::DetailState {
        session_id: "s0".into(),
        title: Some("drawer session".into()),
        total: 1,
        offset: 0,
        messages: vec![msg],
        parts,
        tool_calls: std::collections::HashMap::new(),
        selected: 0,
        msg_scroll: 0,
        expanded,
        canonical: None,
        panel_focus: 0,
        content_scroll: 0,
        error: None,
        staged: false,
        fragment: None,
        filter: String::new(),
        filter_inputting: false,
        match_ids: Vec::new(),
    }
}

#[test]
fn every_documented_key_is_bound() {
    // Keys that must exist in KEY_HELP (P5-9: all keys documented).
    let documented: Vec<&str> = atrain_cli::tui::keys::KEY_HELP
        .iter()
        .map(|(k, _)| *k)
        .collect();
    for required in [
        "?", "q / Esc", "Ctrl-C", "1 / d", "2 / s", "3 / c", "4 / f", "5 / t", "r", "y / n",
    ] {
        assert!(
            documented.contains(&required),
            "KEY_HELP missing {required}"
        );
    }
    // View-specific rows exist.
    assert!(documented.iter().any(|k| k.contains("sessions")));
    assert!(documented.iter().any(|k| k.contains("drawer")));
    assert!(documented.iter().any(|k| k.contains("search")));
    assert!(documented.iter().any(|k| k.contains("dashboard")));
}

#[test]
fn every_view_reachable_by_number_and_letter_keys() {
    let mut app = seeded_app();
    for (key, view) in [
        ('d', View::Dashboard),
        ('s', View::Sessions),
        ('f', View::Search),
        ('t', View::Stats),
    ] {
        // Leave search input mode before letter navigation (letters type the
        // query while editing — that is the intended behavior).
        if app.view == View::Search && app.search.inputting {
            press(&mut app, KeyCode::Esc);
        }
        press(&mut app, KeyCode::Char(key));
        assert_eq!(app.view, view);
    }
    // While the search input is editing, letters type the query, not views.
    press(&mut app, KeyCode::Char('f'));
    assert!(app.search.inputting);
    press(&mut app, KeyCode::Char('a'));
    assert_eq!(app.view, View::Search);
    assert!(app.search.query.contains('a'));
    for (fkey, view) in [
        (crossterm::event::KeyCode::F(1), View::Dashboard),
        (crossterm::event::KeyCode::F(2), View::Sessions),
        (crossterm::event::KeyCode::F(3), View::Commits),
        (crossterm::event::KeyCode::F(4), View::Search),
        (crossterm::event::KeyCode::F(5), View::Stats),
    ] {
        press(&mut app, fkey);
        assert_eq!(app.view, view);
    }
}

#[test]
fn no_repo_guidance_renders() {
    let app = App::new();
    let s = snap(&app);
    assert!(s.contains("Run `atrain init` first"));
}

#[test]
fn renders_at_minimum_80x24_and_smaller_widths() {
    let mut app = seeded_app();
    press(&mut app, KeyCode::Char('s'));
    // 80x24 is the floor; narrower widths must not panic.
    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| draw(f, &app, false)).unwrap();
    let _ = snap(&app);
}
