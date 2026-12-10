//! Rendering (Phase 5, P5-1 shell).
//!
//! Frame layout (80x24 minimum):
//!
//! - line 0: title bar (view name + repo)
//! - line 1: separator
//! - middle: view body (placeholder until P5-2+)
//! - second-to-last: status line
//! - last: key hints
//!
//! The help overlay replaces the body when open.

use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

use crate::app::{App, View};
use crate::keys::KEY_HELP;
use crate::util::{now_hhmm, truncate};

/// True when colors should be suppressed (`NO_COLOR` env, no-color flag).
pub fn colors_disabled(no_color: bool) -> bool {
    no_color
        || std::env::var("NO_COLOR")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
}

/// Render the whole frame.
pub fn draw(frame: &mut Frame, app: &App, no_color: bool) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // title
            Constraint::Length(1), // separator
            Constraint::Min(1),    // body
            Constraint::Length(1), // status
            Constraint::Length(1), // hints
        ])
        .split(area);

    // Title bar.
    let repo = app
        .repo
        .as_ref()
        .map(|r| format!(" — {}", r.root.display()))
        .unwrap_or_default();
    let title = Line::from(vec![
        Span::styled(
            format!(" atrain · {} ", app.view.title()),
            if no_color {
                Style::default()
            } else {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            },
        ),
        Span::raw(truncate(&repo, area.width as usize - 20)),
        Span::raw(format!("{} ", now_hhmm())),
    ]);
    frame.render_widget(Paragraph::new(title), chunks[0]);

    // Separator.
    frame.render_widget(
        Paragraph::new("─".repeat((area.width as usize).min(80))),
        chunks[1],
    );

    // Body: help overlay wins.
    if app.help_open {
        render_help(frame, chunks[2], no_color);
    } else {
        render_body(frame, chunks[2], app, no_color);
    }

    // Status line.
    let status = if let Some(c) = &app.confirm {
        format!("{} [y/N]", c.prompt)
    } else if app.status.is_empty() {
        "ready".to_string()
    } else {
        app.status.clone()
    };
    frame.render_widget(
        Paragraph::new(truncate(&status, area.width as usize - 1)),
        chunks[3],
    );

    // Key hints.
    let hints = if no_color {
        Line::from(" ? help · 1-7 views · r refresh · q quit ")
    } else {
        Line::from(" ? help · 1-7 views · r refresh · q quit ".dim())
    };
    frame.render_widget(Paragraph::new(hints), chunks[4]);
}

fn render_body(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    let text = match app.view {
        View::Dashboard => "Dashboard lands in P5-2.".to_string(),
        View::Sessions => "Session list lands in P5-3.".to_string(),
        View::Detail => "Session detail lands in P5-4.".to_string(),
        View::Search => "Search lands in P5-5.".to_string(),
        View::Actions => "Scan/Seal/Save lands in P5-6.".to_string(),
        View::Stats => "Stats lands in P5-7.".to_string(),
        View::Maintenance => "Maintenance lands in P5-8.".to_string(),
    };
    let mut lines = vec![Line::from(text)];
    if app.repo.is_none() {
        lines.push(Line::from(""));
        lines.push(Line::from(
            "Run `atrain init` first, or start with --repo <path>.",
        ));
    }
    let style = if no_color {
        Style::default()
    } else {
        Style::default().fg(Color::Gray)
    };
    let _ = app;
    frame.render_widget(Paragraph::new(lines).style(style), area);
}

fn render_help(frame: &mut Frame, area: Rect, no_color: bool) {
    let mut lines: Vec<Line> = vec![Line::from(Span::styled(
        "Keys",
        if no_color {
            Style::default()
        } else {
            Style::default().add_modifier(Modifier::BOLD)
        },
    ))];
    for (keys, description) in KEY_HELP {
        lines.push(Line::from(vec![
            Span::styled(format!(" {keys:<12}"), Style::default().cyan()),
            Span::raw(*description),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from("press any of ? h Esc to close"));
    frame.render_widget(
        Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title(" help ")),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, buffer::Buffer};

    fn render_app(app: &App, no_color: bool) -> Buffer {
        let backend = TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, app, no_color)).unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn renders_at_80x24_with_title_and_hints() {
        let app = App::new();
        let buf = render_app(&app, false);
        assert_eq!(*buf.area(), ratatui::layout::Rect::new(0, 0, 80, 24));
        // Title on line 0, hints on the last line.
        let title: String = (0..80)
            .map(|x| buf.cell((x, 0)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        assert!(title.contains("atrain"));
        assert!(title.contains("Dashboard"));
        let hints: String = (0..80)
            .map(|x| buf.cell((x, 23)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        assert!(hints.contains("help"));
    }

    #[test]
    fn help_overlay_replaces_body() {
        let mut app = App::new();
        app.on_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('?'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let buf = render_app(&app, false);
        let body: String = (0..80)
            .map(|x| buf.cell((x, 3)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        assert!(body.contains("help") || body.contains("Help") || body.contains("Keys"));
    }

    #[test]
    fn no_color_mode_renders() {
        let app = App::new();
        let buf = render_app(&app, true);
        assert_eq!(buf.area().width, 80);
    }

    #[test]
    fn status_line_shows_confirmation_prompt() {
        let mut app = App::new();
        app.request_confirm(crate::app::ConfirmAction::Seal);
        let buf = render_app(&app, false);
        let status: String = (0..80)
            .map(|x| buf.cell((x, 22)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        assert!(status.contains("[y/N]"));
    }
}
