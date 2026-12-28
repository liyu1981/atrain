//! `atrain recent` viewer: a minimal `less`-like reader for the rendered
//! recent document (doc/recent-plan.md).
//!
//! Deliberately standalone from the main TUI view tree: no repo state, no
//! actions, no tabs — just scrolling through an already-rendered document.
//! The document comes from `atrain_core::recent::render_document`, the same
//! renderer `--no-tui` uses, so the two never diverge; the viewer only adds
//! styling per [`DocLineKind`], word wrapping, and scrolling.
//!
//! Wrapping is TUI-only: long lines are wrapped into display rows here
//! (scrolling moves by display rows, so wrapped lines stay fully readable),
//! while `--no-tui` prints the document lines verbatim.

use std::io;

use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
    MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::{Frame, Terminal};

use atrain_core::recent::{DocLine, DocLineKind};

const HELP: &str = "q/Esc quit · j/k or wheel up/down · d/u half-page · f/b page · g/G top/bottom";

/// Run the `recent` viewer over a rendered document until the user quits.
pub fn run_recent_tui(lines: Vec<DocLine>) -> io::Result<()> {
    terminal::enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;

    let result = viewer_loop(&mut terminal, lines);

    // Always restore the terminal, even on error.
    let _ = terminal::disable_raw_mode();
    let _ = execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    );
    terminal.show_cursor()?;
    result
}

fn viewer_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    lines: Vec<DocLine>,
) -> io::Result<()> {
    // Index of the first visible display row.
    let mut offset = 0usize;
    loop {
        let size = terminal.size()?;
        let height = size.height as usize;
        // Expand to display rows at the current width; scrolling moves by
        // rows, so wrapped content never gets stranded below the viewport.
        let rows = expand_lines(&lines, size.width as usize);
        let body = height.saturating_sub(1); // one footer line
        let max_offset = rows.len().saturating_sub(body);
        if offset > max_offset {
            offset = max_offset;
        }

        terminal.draw(|f| draw(f, &rows, offset))?;
        if !event::poll(std::time::Duration::from_millis(250))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                    break;
                }
                let page = body.max(1);
                let half = page / 2;
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => break,
                    KeyCode::Char('j') | KeyCode::Down => offset += 1,
                    KeyCode::Char('k') | KeyCode::Up => offset = offset.saturating_sub(1),
                    KeyCode::Char('d') => offset += half,
                    KeyCode::Char('u') => offset = offset.saturating_sub(half),
                    KeyCode::Char('f') | KeyCode::PageDown => offset += page,
                    KeyCode::Char('b') | KeyCode::PageUp => offset = offset.saturating_sub(page),
                    KeyCode::Char('g') | KeyCode::Home => offset = 0,
                    KeyCode::Char('G') | KeyCode::End => offset = max_offset,
                    _ => {}
                }
            }
            Event::Mouse(mouse) => match mouse.kind {
                MouseEventKind::ScrollDown => offset += 3,
                MouseEventKind::ScrollUp => offset = offset.saturating_sub(3),
                _ => {}
            },
            Event::Resize(_, _) => {}
            _ => {}
        }
    }
    Ok(())
}

/// One display row: a wrapped fragment of a document line, with the kind
/// used for styling.
type Row = (DocLineKind, String);

/// Wrap every document line into display rows for `width` columns. Empty
/// lines stay one empty row; short lines pass through unchanged.
fn expand_lines(lines: &[DocLine], width: usize) -> Vec<Row> {
    let mut out = Vec::new();
    for l in lines {
        if l.text.is_empty() {
            out.push((l.kind, String::new()));
            continue;
        }
        for fragment in wrap_line(&l.text, width) {
            out.push((l.kind, fragment));
        }
    }
    out
}

/// Greedy word wrap: break at spaces when possible, hard-break words longer
/// than `width` at character boundaries (unicode-safe).
fn wrap_line(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![text.to_string()];
    }
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for word in text.split_inclusive(' ') {
        let wl = word.chars().count();
        if wl > width {
            // Word alone exceeds the width: flush what we have, then
            // hard-break the word into width-sized character chunks.
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                cur_len = 0;
            }
            let mut chars = word.chars().peekable();
            while chars.peek().is_some() {
                let mut chunk = String::new();
                for _ in 0..width {
                    match chars.next() {
                        Some(c) => chunk.push(c),
                        None => break,
                    }
                }
                out.push(chunk);
            }
            continue;
        }
        if cur_len > 0 && cur_len + wl > width {
            out.push(std::mem::take(&mut cur));
            cur_len = 0;
        }
        cur.push_str(word);
        cur_len += wl;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn draw(f: &mut Frame, rows: &[Row], offset: usize) {
    let area = f.area();
    let body_height = area.height.saturating_sub(1); // one footer line
    if rows.is_empty() {
        f.render_widget(
            Paragraph::new(Line::from(Span::raw(
                "no recent messages — press q to quit",
            ))),
            area,
        );
        return;
    }
    let start = offset.min(rows.len());
    let mut body_lines: Vec<Line> = Vec::new();
    for (kind, text) in rows[start..].iter().take(body_height as usize) {
        body_lines.push(Line::from(Span::styled(text.clone(), style_for(*kind))));
    }
    f.render_widget(
        Paragraph::new(body_lines),
        Rect::new(area.x, area.y, area.width, body_height),
    );
    let end = (start + body_height as usize).min(rows.len());
    let footer = format!(" {}–{} / {}   {HELP}", start + 1, end, rows.len());
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            footer,
            Style::new().add_modifier(Modifier::DIM),
        ))),
        Rect::new(area.x, area.y + body_height, area.width, 1),
    );
}

fn style_for(kind: DocLineKind) -> Style {
    match kind {
        DocLineKind::Header => Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        DocLineKind::Separator => Style::new().add_modifier(Modifier::DIM),
        DocLineKind::Blank => Style::new(),
        DocLineKind::Text => Style::new(),
        DocLineKind::Thinking => Style::new().fg(Color::Magenta),
        DocLineKind::ToolCall => Style::new().fg(Color::Yellow),
        DocLineKind::ToolResult => Style::new().fg(Color::Green),
        DocLineKind::ToolResultError => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
        DocLineKind::Image => Style::new().fg(Color::Blue),
        DocLineKind::Other => Style::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_breaks_at_spaces() {
        assert_eq!(
            wrap_line("hello world foo", 11),
            vec!["hello ", "world foo"]
        );
    }

    #[test]
    fn wrap_hard_breaks_long_words() {
        assert_eq!(wrap_line("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
    }

    #[test]
    fn wrap_mixes_words_and_long_words() {
        assert_eq!(wrap_line("ab cdefghijkl", 5), vec!["ab ", "cdefg", "hijkl"]);
    }

    #[test]
    fn wrap_leaves_short_lines_alone() {
        assert_eq!(wrap_line("short", 80), vec!["short"]);
    }

    #[test]
    fn wrap_is_unicode_safe() {
        assert_eq!(wrap_line("你好世界", 2), vec!["你好", "世界"]);
    }

    #[test]
    fn expand_keeps_kinds_and_empty_lines() {
        let lines = vec![
            DocLine {
                kind: DocLineKind::Header,
                text: "aa bb".into(),
            },
            DocLine {
                kind: DocLineKind::Blank,
                text: String::new(),
            },
        ];
        let rows = expand_lines(&lines, 10);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], (DocLineKind::Header, "aa bb".into()));
        assert_eq!(rows[1], (DocLineKind::Blank, String::new()));
    }
}
