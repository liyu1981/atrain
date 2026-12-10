//! TUI library for atrain.
//!
//! The ratatui application: app shell (P5-1), dashboard (P5-2), session
//! list (P5-3), detail (P5-4), search (P5-5), scan/seal/save (P5-6),
//! stats (P5-7), maintenance (P5-8), snapshot tests (P5-9).
//!
//! Rules (doc/execution-plan.md, Phase 5 exit checklist):
//! - The UI reads only the query layer (plus catalogs for listings).
//! - Archive writes go through `atrain-core` service functions.
//! - The TUI never pushes to Git/LFS automatically; every mutating
//!   operation requires explicit `y` confirmation.
//!
//! This crate must never be depended on by `atrain-core` or `atrain-cli`.

pub mod actions;
pub mod app;
pub mod detail;
pub mod keys;
pub mod maintenance;
pub mod render;
pub mod search;
pub mod sessions;
pub mod util;

pub use app::{App, ConfirmAction, View};

use std::io;
use std::path::PathBuf;

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{execute, terminal};

/// Run the TUI event loop against the current terminal.
///
/// `no_color` disables color styling (also honoured via `NO_COLOR`).
pub fn run(mut app: App, repo_arg: Option<PathBuf>, no_color: bool) -> io::Result<()> {
    if let Some(root) = repo_arg {
        app.open_repo(root);
    }

    terminal::enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(stdout))?;

    let result = event_loop(&mut terminal, &mut app, no_color);

    // Always restore the terminal, even on error.
    disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    terminal.show_cursor()?;
    result
}

fn event_loop(
    terminal: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<io::Stdout>>,
    app: &mut App,
    no_color: bool,
) -> io::Result<()> {
    loop {
        terminal.draw(|f| render::draw(f, app, no_color))?;
        if app.quit {
            return Ok(());
        }
        if event::poll(std::time::Duration::from_millis(250))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        return Ok(());
                    }
                    if !app.on_key(key) {
                        return Ok(());
                    }
                }
                Event::Resize(_, _) => {}
                _ => {}
            }
        }
    }
}

fn disable_raw_mode() {
    // Ignore errors: the terminal may already be gone.
    let _ = terminal::disable_raw_mode();
}

/// Event-loop step usable from tests with a synthetic key.
#[cfg(test)]
pub fn test_press(app: &mut App, code: KeyCode) -> bool {
    use crossterm::event::KeyEvent;
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}
