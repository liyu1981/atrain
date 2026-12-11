//! P5-9: TestBackend snapshot tests covering every view, plus keybinding
//! documentation coverage (every key in the app appears in KEY_HELP).

use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

use atrain_cli::tui::app::{App, View};
use atrain_cli::tui::render::draw;

fn press(app: &mut App, code: KeyCode) {
    app.on_key(crossterm::event::KeyEvent::new(code, KeyModifiers::NONE));
}

fn snap(app: &App) -> String {
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| draw(f, app, false)).unwrap();
    let buf = terminal.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..24_u16 {
        for x in 0..80_u16 {
            out.push_str(buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "));
        }
        out.push('\n');
    }
    out
}

fn seeded_app() -> App {
    // Empty repo: enough for shell-level snapshots of every view.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("atrain.toml"), "manifest_version = 1\n").unwrap();
    let mut app = App::new();
    app.open_repo(dir.path().to_path_buf());
    // Keep the tempdir alive for the process lifetime of the test.
    std::mem::forget(dir);
    app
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
fn snapshot_actions() {
    let mut app = seeded_app();
    press(&mut app, KeyCode::Char('a'));
    assert_eq!(app.view, View::Actions);
    let s = snap(&app);
    assert!(s.contains("atrain · Scan / Seal / Save"));
    assert!(s.contains("Staging"));
    assert!(s.contains("Seal staged sessions into shards"));
}

#[test]
fn snapshot_stats() {
    let mut app = seeded_app();
    press(&mut app, KeyCode::Char('t'));
    assert_eq!(app.view, View::Stats);
    let s = snap(&app);
    assert!(s.contains("atrain · Stats & budget"));
    assert!(s.contains("Storage"));
}

#[test]
fn snapshot_maintenance() {
    let mut app = seeded_app();
    press(&mut app, KeyCode::Char('m'));
    assert_eq!(app.view, View::Maintenance);
    let s = snap(&app);
    assert!(s.contains("atrain · Maintenance"));
    assert!(s.contains("doctor"));
    assert!(s.contains("operations"));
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
fn detail_view_snapshot_placeholder_without_session() {
    let mut app = seeded_app();
    app.view = View::Detail;
    let s = snap(&app);
    assert!(s.contains("atrain · Session detail"));
    assert!(s.contains("no session open"));
}

#[test]
fn every_documented_key_is_bound() {
    // Keys that must exist in KEY_HELP (P5-9: all keys documented).
    let documented: Vec<&str> = atrain_cli::tui::keys::KEY_HELP
        .iter()
        .map(|(k, _)| *k)
        .collect();
    for required in [
        "?", "q / Esc", "Ctrl-C", "1 / d", "2 / s", "3 / f", "4 / a", "5 / t", "6 / m", "r",
        "y / n",
    ] {
        assert!(
            documented.contains(&required),
            "KEY_HELP missing {required}"
        );
    }
    // View-specific rows exist.
    assert!(documented.iter().any(|k| k.contains("sessions")));
    assert!(documented.iter().any(|k| k.contains("detail")));
    assert!(documented.iter().any(|k| k.contains("search")));
    assert!(documented.iter().any(|k| k.contains("actions")));
    assert!(documented.iter().any(|k| k.contains("maint")));
}

#[test]
fn every_view_reachable_by_number_and_letter_keys() {
    let mut app = seeded_app();
    for (key, view) in [
        ('d', View::Dashboard),
        ('s', View::Sessions),
        ('f', View::Search),
        ('a', View::Actions),
        ('t', View::Stats),
        ('m', View::Maintenance),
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
        (crossterm::event::KeyCode::F(3), View::Search),
        (crossterm::event::KeyCode::F(4), View::Actions),
        (crossterm::event::KeyCode::F(5), View::Stats),
        (crossterm::event::KeyCode::F(6), View::Maintenance),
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
