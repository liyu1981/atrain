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
pub mod clipboard;
pub mod detail;
pub mod keys;
pub mod maintenance;
pub mod mouse;
pub mod recent;
pub mod render;
pub mod search;
pub mod sessions;
pub mod util;

use std::io;
use std::path::PathBuf;

use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
};
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{execute, terminal};

/// Run the TUI event loop against the current terminal.
///
/// `no_color` disables color styling (also honoured via `NO_COLOR`).
pub use app::{App, View};

pub fn run(mut app: App, repo_arg: Option<PathBuf>, no_color: bool) -> io::Result<()> {
    if let Some(root) = repo_arg {
        app.open_repo(root);
    }

    terminal::enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(stdout))?;

    // Track the terminal size for mouse hit-testing of the tab bar/cards.
    if let Ok((w, h)) = terminal::size() {
        app.term_width = w;
        app.term_height = h;
    }

    let result = event_loop(&mut terminal, &mut app, no_color);

    // Always restore the terminal, even on error.
    disable_raw_mode();
    let _ = execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    );
    terminal.show_cursor()?;
    result
}

fn event_loop(
    terminal: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<io::Stdout>>,
    app: &mut App,
    no_color: bool,
) -> io::Result<()> {
    loop {
        // `completed` references the frame that was just drawn (what is on
        // screen right now); the Ctrl-Y capture below reads it. It is only
        // valid until the next `draw`, i.e. until the next loop iteration.
        let completed = terminal.draw(|f| render::draw(f, app, no_color))?;
        if app.quit {
            return Ok(());
        }
        if event::poll(std::time::Duration::from_millis(if app.running.is_some() {
            // Poll faster while an operation runs so progress updates feel
            // live; the worker reports through the channel.
            60
        } else {
            250
        }))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        return Ok(());
                    }
                    // Ctrl-Y: capture the current screen as plain text and
                    // copy it to the clipboard via OSC 52 (the terminal
                    // emulator does the copy, so this also works over SSH
                    // and in headless sessions). Handled here — before the
                    // per-view dispatch — so it works in *any* state: help
                    // overlay, confirmation prompt, or a running operation.
                    if key.code == KeyCode::Char('y')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        let text = clipboard::screen_text(completed.buffer);
                        match clipboard::copy_to_clipboard(&text) {
                            Ok(()) => app.show_toast("screen copied to clipboard (OSC 52)"),
                            Err(e) => app.show_toast(format!("clipboard failed: {e}")),
                        }
                        continue;
                    }
                    if !app.on_key(key) {
                        return Ok(());
                    }
                }
                Event::Resize(w, h) => {
                    app.term_width = w;
                    app.term_height = h;
                }
                Event::Mouse(mouse) => {
                    let keep_running = mouse::on_mouse(app, mouse);
                    if !keep_running {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        // Apply progress/completion updates from a running operation; the
        // next `terminal.draw` (top of loop) shows them.
        app.drain_progress();
        // Drop the toast once its deadline passed (the next draw removes it).
        app.expire_toast();
    }
}

fn disable_raw_mode() {
    // Ignore errors: the terminal may already be gone.
    let _ = terminal::disable_raw_mode();
}

/// Entry point for `atrain tui`. Creates an app, resolves the repo, and
/// runs the event loop. Returns an exit-code-friendly result.
pub fn run_tui(repo: atrain_core::config::Repo, no_color: bool) -> std::io::Result<()> {
    let mut app = App::new();
    app.repo = Some(repo);
    app.refresh();
    run(app, None, no_color)
}

#[cfg(test)]
pub fn test_press(app: &mut App, code: KeyCode) -> bool {
    use crossterm::event::KeyEvent;
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}
