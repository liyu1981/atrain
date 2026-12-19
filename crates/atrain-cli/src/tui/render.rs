#![allow(dead_code)]
//! Rendering (Phase 5, P5-1 shell; card-based body since the UI refresh).
//!
//! Frame layout (80x24 minimum):
//!
//! - line 0: title bar (view name + repo)
//! - line 1: tab bar (trigger keys visible, clickable)
//! - line 2: separator
//! - middle: view body — composed of rounded-border *cards*
//! - second-to-last: status line
//! - last: key hints
//!
//! The help overlay replaces the whole frame when open.
//!
//! Card geometry is shared with `tui::mouse` hit-testing through the
//! public constants/helpers below (`SESSION_TOOLBAR_H`,
//! `sessions_cards_fit`, `maintenance_sections`, …) so drawing and click
//! targets can never drift apart.

use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Margin, Rect},
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph},
};

use crate::tui::app::{App, Toast, View};
use crate::tui::keys::KEY_HELP;
use crate::tui::maintenance::MaintenanceState;
use crate::tui::util::{fmt_ts, human_bytes, now_hhmm, truncate};

/// Frame rows owned by the shell (title, tab bar, separator, status,
/// hints). Mouse hit-testing uses the same constants as `draw`.
pub const TAB_ROW: u16 = 1;
pub const BODY_TOP: u16 = 3;
/// Rows consumed by the shell above/below the body.
pub const SHELL_ROWS: u16 = 5;

/// Card geometry shared with `tui::mouse`.
pub const SESSION_TOOLBAR_H: u16 = 3;
pub const SESSION_CARD_H: u16 = 5;
pub const SEARCH_QUERY_H: u16 = 5;
pub const SEARCH_HIT_H: u16 = 4;
/// Height of the dashboard's media/LFS card.
pub const DASHBOARD_MEDIA_H: u16 = 3;

/// Drawer geometry (shared with `tui::mouse` and the drawer key routing).
/// Height of the drawer's header card.
pub const DRAWER_HEADER_H: u16 = 3;
/// Height of the drawer's message-list panel (6 rows + borders).
pub const DRAWER_MSG_PANEL_H: u16 = 8;

/// Usable content rows of the drawer's bottom (content) panel for a
/// terminal `height` (shell rows + header + message panel + borders).
pub fn drawer_content_viewport(term_height: u16) -> usize {
    term_height.saturating_sub(SHELL_ROWS + DRAWER_HEADER_H + DRAWER_MSG_PANEL_H + 2) as usize
}

/// The text of one tab, including its trigger-key number and padding.
pub fn tab_text(view: View) -> String {
    format!(" {} {} ", view.tab_key(), view.tab_label())
}

/// Clickable spans of the tab bar for a given terminal width: each tab is
/// `(view, start_x, end_x_exclusive)`. Tabs that do not fit are dropped.
pub fn tab_layout(width: u16) -> Vec<(View, u16, u16)> {
    let mut out = Vec::new();
    let mut x = 0u16;
    for view in View::TABS {
        let w = tab_text(view).chars().count() as u16;
        if x + w + 1 > width {
            break;
        }
        out.push((view, x, x + w));
        x += w + 1; // + separator
    }
    out
}

/// Which tab (if any) contains character cell `x`.
pub fn tab_at(width: u16, x: u16) -> Option<View> {
    tab_layout(width)
        .into_iter()
        .find(|(_, start, end)| x >= *start && x < *end)
        .map(|(view, _, _)| view)
}

/// How many session cards fit in a list area of `list_height`.
pub fn sessions_cards_fit(list_height: u16) -> usize {
    (list_height / SESSION_CARD_H) as usize
}

/// Scroll window for a card list: first visible card so that `selected`
/// stays on screen (0 when the selection fits above the fold).
pub fn card_scroll(selected: usize, cards_fit: usize) -> usize {
    selected.saturating_sub(cards_fit.saturating_sub(1))
}

/// The dashboard's section heights for a body of `height` rows, in render
/// order. Each section gets its full height or none: once one does not
/// fit, the rest are dropped — a half-drawn card is worse than a missing
/// one, and it keeps the mouse hit-test geometry predictable.
pub struct DashboardSections {
    pub stat1: u16,
    pub stat2: u16,
    pub seal: u16,
    pub ops: u16,
    pub doctor: u16,
    pub media: u16,
    pub repo: u16,
}

impl DashboardSections {
    /// Body-relative top of the operations card (the clickable one): the
    /// sections rendered above it.
    pub fn ops_top(&self) -> u16 {
        self.stat1 + self.stat2 + self.seal + self.doctor
    }
}

/// Allocate `height` rows to the dashboard's sections in render order.
pub fn dashboard_sections(
    st: &MaintenanceState,
    ops_lines: usize,
    height: u16,
) -> DashboardSections {
    let doctor_need = match &st.doctor {
        Some(report) => 2 + report.checks.len() as u16 + report.warnings.len().min(3) as u16,
        None => 0,
    };
    let ops_full = ops_lines as u16 + 2;
    let mut left = height;
    let mut exhausted = false;
    let stat1 = take_section(5, &mut left, &mut exhausted);
    let stat2 = take_section(5, &mut left, &mut exhausted);
    let seal = take_section(3, &mut left, &mut exhausted);
    // The doctor sits above the operations card but yields to it: whenever
    // both could fit, the doctor is clamped so the operations card keeps
    // its full height — a card with a truncated operation list would hide
    // operations the list claims to offer. When the operations card cannot
    // fit at all, the doctor takes what is left instead of showing nothing.
    let doctor = if exhausted {
        0
    } else if left > ops_full {
        doctor_need.min(left - ops_full)
    } else {
        doctor_need.min(left)
    };
    left = left.saturating_sub(doctor);
    let ops = take_section(ops_full, &mut left, &mut exhausted);
    let media = if st.media.is_some() {
        take_section(DASHBOARD_MEDIA_H, &mut left, &mut exhausted)
    } else {
        0
    };
    let repo = take_section(3, &mut left, &mut exhausted);
    DashboardSections {
        stat1,
        stat2,
        seal,
        ops,
        doctor,
        media,
        repo,
    }
}

/// `want` rows, or 0 once the layout is exhausted.
fn take_section(want: u16, left: &mut u16, exhausted: &mut bool) -> u16 {
    if *exhausted || *left < want {
        *exhausted = true;
        0
    } else {
        *left -= want;
        want
    }
}

/// Session drawer geometry (shared with the mouse handler).
///
/// The drawer is a right-aligned overlay of the body area: 55% of the
/// width, clamped to [40, 110] columns (and to the area itself), full body
/// height.
pub fn drawer_rect(area: Rect) -> Rect {
    let width = drawer_width(area.width);
    Rect::new(
        area.right().saturating_sub(width),
        area.top(),
        width,
        area.height,
    )
}

/// Drawer width for a terminal `width` columns.
pub fn drawer_width(width: u16) -> u16 {
    ((width as u32 * 80 / 100) as u16).clamp(60, 140).min(width)
}

/// Text width inside the drawer (borders + horizontal padding).
pub fn drawer_content_width(width: u16) -> usize {
    drawer_width(width).saturating_sub(4) as usize
}

/// Message lines visible inside the drawer for a terminal `height` rows:
/// body height minus the drawer's header card (3 rows) and the messages
/// card border (2 rows).
pub fn drawer_visible_lines(height: u16) -> usize {
    height.saturating_sub(SHELL_ROWS).saturating_sub(5) as usize
}

/// The message card's title: `message (<[p] 1/19 [n]>)`. The page count
/// lives with the messages rather than the drawer header, and `[p]`/`[n]`
/// are clickable (`mouse::pager_click`), so both build the same string.
pub fn message_card_label(total: u64, offset: i64) -> String {
    let pages = total.div_ceil(crate::tui::detail::PAGE as u64);
    let page = if pages == 0 {
        0
    } else {
        (offset / crate::tui::detail::PAGE) + 1
    };
    format!("message (<[p] {page}/{pages} [n]>)")
}

/// The drawer header's single content line: session id, counts and key
/// hints, truncated to `width`. Shared with the mouse hit-test so the
/// clickable `close` targets the word that is actually drawn.
pub fn drawer_header_line(session_id: &str, staged: bool, total: u64, width: usize) -> String {
    truncate(
        &format!(
            "{session_id}{} · {total} message(s) · Tab panel · j/k · PgUp/PgDn · space expand · c canonical · Esc close",
            if staged { " (staged)" } else { "" },
        ),
        width,
    )
}

/// A line whose `words` are drawn as clickable labels: dim (plain in mono
/// mode) around them, cyan and underlined on them.
fn labeled_line(text: &str, words: &[&str], no_color: bool) -> Line<'static> {
    Line::from(clickable_spans(
        text,
        words,
        if no_color {
            Style::default()
        } else {
            Style::default().dim()
        },
        clickable_style(no_color),
    ))
}

/// The message card's title: [`message_card_label`] with `[p]`/`[n]`
/// drawn as clickable labels.
fn message_card_title(total: u64, offset: i64, no_color: bool) -> Line<'static> {
    Line::from(clickable_spans(
        &message_card_label(total, offset),
        &["[p]", "[n]"],
        Style::default(),
        clickable_style(no_color),
    ))
}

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
            Constraint::Length(1), // tab bar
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

    // Tab bar: every view is visible and clickable; the active tab (the
    // trigger-key row) is highlighted.
    render_tabs(frame, chunks[1], app, no_color);

    // Separator.
    frame.render_widget(
        Paragraph::new("─".repeat((area.width as usize).min(80))),
        chunks[2],
    );

    // Body: the key help renders last, as a popup over everything.
    render_body(frame, chunks[3], app, no_color);

    // Status line: the idle status only — the confirmation prompt and a
    // running operation's progress are dialogs (rendered last, on top).
    let status = if app.status.is_empty() {
        "ready".to_string()
    } else {
        app.status.clone()
    };
    frame.render_widget(
        Paragraph::new(truncate(&status, area.width as usize - 1)),
        chunks[4],
    );

    // Key hints. The words `help`, `refresh` and `quit` are clickable
    // (`mouse::hint_click`) and drawn as labels: render and hit-test share
    // `HINT_LINE`, so the styling cannot drift from the hit-test.
    let hints = labeled_line(HINT_LINE, &["help", "refresh", "quit"], no_color);
    frame.render_widget(Paragraph::new(hints), chunks[5]);

    // Session drawer: Enter from the session list (or a search jump) opens
    // the session's details as a right-side overlay; the view underneath
    // stays visible on the left.
    if app.detail.is_some() {
        let rect = drawer_rect(chunks[3]);
        frame.render_widget(Clear, rect);
        render_detail(frame, rect, app, no_color);
    }

    // Toast overlay: transient messages (clipboard capture result, …) float
    // just above the status line until they expire.
    if let Some(toast) = &app.toast
        && !toast.expired()
    {
        render_toast(frame, area, toast, no_color);
    }

    // Key help: a centered popup dialog, rendered last so it sits above
    // the body, the drawer and toasts alike.
    if app.help_open {
        render_help(frame, frame.area(), no_color);
    }

    // Operation result: a centered popup instead of parking it in the
    // status line (any key or mouse event closes it).
    if let Some(result) = &app.action_result {
        render_result_dialog(frame, frame.area(), result, no_color);
    }

    // Confirmation and progress are dialogs too: the status line carries
    // only the idle status.
    if let Some(p) = &app.picker {
        let mut lines: Vec<Line> = p
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let line = Line::from(format!(
                    "{}{item}",
                    if i == p.selected { "▸ " } else { "  " }
                ));
                if i == p.selected { line.cyan() } else { line }
            })
            .collect();
        lines.push(Line::from(""));
        lines.push(meta("j/k move · Enter select · Esc cancel", no_color));
        render_centered_dialog(frame, frame.area(), &p.title, lines, no_color);
    }
    if let Some(c) = &app.confirm {
        render_centered_dialog(
            frame,
            frame.area(),
            "confirm",
            vec![
                Line::from(truncate(
                    &c.prompt,
                    frame.area().width.saturating_sub(6) as usize,
                )),
                Line::from(""),
                meta("[y/N] — press y to run, n to cancel", no_color),
            ],
            no_color,
        );
    } else if let Some(p) = &app.progress {
        let bar = match p.fraction() {
            Some(f) => {
                let filled = (f * 10.0).round() as usize;
                format!("[{}{}] ", "█".repeat(filled), "░".repeat(10 - filled))
            }
            None => String::new(),
        };
        render_centered_dialog(
            frame,
            frame.area(),
            "working",
            vec![
                Line::from(truncate(
                    &progress_line(p, &bar),
                    frame.area().width.saturating_sub(6) as usize,
                )),
                Line::from(""),
                meta("q / Esc quits — the operation stops", no_color),
            ],
            no_color,
        );
    }
}

/// Render a transient toast: a small rounded card centred one row above the
/// status line. The area underneath is cleared first so the toast reads as
/// an overlay; over-long messages are truncated with an ellipsis.
fn render_toast(frame: &mut Frame, area: Rect, toast: &Toast, no_color: bool) {
    let max_text = (area.width as usize).saturating_sub(6);
    let chars: Vec<char> = toast.message.chars().collect();
    let mut text: String = chars.iter().take(max_text).collect();
    if chars.len() > max_text {
        text.push('…');
    }
    // 2 borders + 2 horizontal padding around the text.
    let width = ((text.chars().count() as u16) + 4)
        .min(area.width.saturating_sub(2))
        .max(3);
    let height = 3u16.min(area.height);
    let x = area.width.saturating_sub(width) / 2;
    // Float one row above the status line (second-to-last row); tiny
    // terminals simply push the toast towards the top.
    let y = area.height.saturating_sub(height + 2);
    let rect = Rect::new(x, y, width, height);
    frame.render_widget(Clear, rect);
    let border_style = if no_color {
        Style::default()
    } else {
        Style::default().fg(Color::Yellow)
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border_style)
        .padding(Padding::horizontal(1));
    frame.render_widget(block, rect);
    let text_style = if no_color {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Yellow)
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(text, text_style))),
        rect.inner(Margin::new(1, 1)),
    );
}

/// Render the tab bar from `tab_layout`, so click hit-testing and drawing
/// always agree. Each tab shows its number trigger (e.g. ` 2 Sessions `).
fn render_tabs(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    let layout = tab_layout(area.width);
    let active = app.view;
    let mut spans = Vec::new();
    for (i, (view, _, _)) in layout.iter().enumerate() {
        let style = if *view == active {
            if no_color {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            }
        } else if no_color {
            Style::default()
        } else {
            Style::default().fg(Color::Gray)
        };
        spans.push(Span::styled(tab_text(*view), style));
        if i + 1 < layout.len() {
            let sep = if no_color {
                Style::default()
            } else {
                Style::default().fg(Color::DarkGray)
            };
            spans.push(Span::styled("│", sep));
        }
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

// ---------------------------------------------------------------------------
// Card primitives
// ---------------------------------------------------------------------------

/// A rounded-border card block. `active` marks the selected/highlighted
/// card (cyan border + bold title; reversed in no-color mode).
fn card(title: &str, active: bool, no_color: bool) -> Block<'static> {
    card_line(Line::from(title.to_string()), active, no_color)
}

/// Like [`card`], but the title is a pre-styled line: clickable labels
/// (`[p]`, `help`, …) colour and underline their own spans. The one-cell
/// padding around the title is added here — the mouse hit-tests rely on
/// it, so there must be exactly one place that adds it.
fn card_line(title: Line<'static>, active: bool, no_color: bool) -> Block<'static> {
    let border = if active {
        if no_color {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default().fg(Color::Cyan)
        }
    } else if no_color {
        Style::default()
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let title_style = if active {
        if no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        }
    } else {
        Style::default()
    };
    let mut spans = vec![Span::raw(" ")];
    spans.extend(title.spans);
    spans.push(Span::raw(" "));
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border)
        .padding(Padding::horizontal(1))
        .title(Line::from(spans))
        .title_style(title_style)
}

/// How a clickable label is drawn: cyan and underlined. Underlining alone
/// when colors are off — it is a text attribute, not a color, so mono
/// terminals keep the affordance.
fn clickable_style(no_color: bool) -> Style {
    let style = Style::default().add_modifier(Modifier::UNDERLINED);
    if no_color { style } else { style.cyan() }
}

/// Split `text` at every occurrence of `words`, styling the words with
/// `accent` and the rest with `base`. The rendered text is byte-for-byte
/// `text`, so the mouse hit-test (which searches the plain string) stays
/// in sync with what is drawn.
fn clickable_spans(text: &str, words: &[&str], base: Style, accent: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        // The earliest remaining word wins.
        let next = words
            .iter()
            .filter_map(|w| rest.find(w).map(|i| (i, *w)))
            .min_by_key(|(i, _)| *i);
        match next {
            Some((i, word)) => {
                if i > 0 {
                    spans.push(Span::styled(rest[..i].to_string(), base));
                }
                spans.push(Span::styled(word.to_string(), accent));
                rest = &rest[i + word.len()..];
            }
            None => {
                spans.push(Span::styled(rest.to_string(), base));
                break;
            }
        }
    }
    spans
}

/// Usable content width inside a card (borders + horizontal padding).
fn inner_width(rect: Rect) -> usize {
    rect.width.saturating_sub(4) as usize
}

/// Render `lines` inside a titled card. Empty areas are skipped (tiny
/// terminals must not panic).
fn card_lines(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    lines: Vec<Line<'static>>,
    active: bool,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    frame.render_widget(
        Paragraph::new(lines).block(card(title, active, no_color)),
        area,
    );
}

/// Dim meta text (plain when colors are off).
fn meta(text: impl Into<String>, no_color: bool) -> Line<'static> {
    let text = text.into();
    if no_color {
        Line::from(text)
    } else {
        Line::from(text).dark_gray()
    }
}

/// The `STAGED` tag on a session card: bold so it reads as a label rather
/// than part of the title, yellow so it stands out from the card chrome.
/// Bold survives mono mode; the color does not.
fn staged_tag(no_color: bool) -> Style {
    let style = Style::default().add_modifier(Modifier::BOLD);
    if no_color {
        style
    } else {
        style.fg(Color::Yellow)
    }
}

fn render_body(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    if app.repo.is_none() {
        card_lines(
            frame,
            area,
            "atrain",
            vec![
                Line::from("no repo open"),
                Line::from(""),
                Line::from("Run `atrain init` first, or start with --repo <path>."),
            ],
            false,
            no_color,
        );
        return;
    }
    match app.view {
        View::Dashboard => render_dashboard(frame, area, app, no_color),
        View::Sessions => render_sessions(frame, area, app, no_color),
        View::Search => render_search(frame, area, app, no_color),
        View::Stats => render_stats(frame, area, app, no_color),
        View::Commits => render_links(frame, area, app, no_color),
    }
}
// ---------------------------------------------------------------------------
// Views
// ---------------------------------------------------------------------------

/// Dashboard: a 2×2 grid of stat cards (staging / sealed / query db /
/// health), a seal trigger progress card, and the repo card.
fn render_dashboard(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    let Some(snap) = &app.status_snapshot else {
        card_lines(
            frame,
            area,
            "atrain",
            vec![Line::from("no status yet — press r to refresh")],
            false,
            no_color,
        );
        return;
    };
    // Sections are placed manually: each gets its full height or none, so
    // a section that does not fit never renders as a half-drawn card.
    let sections = dashboard_sections(
        &app.maintenance,
        crate::tui::actions::ACTIONS.len(),
        area.height,
    );
    let content_w = inner_width(area);
    let two = [Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)];
    let mut y = area.y;
    let cols1 = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(two)
        .split(Rect::new(area.x, y, area.width, sections.stat1));
    y += sections.stat1;
    let cols2 = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(two)
        .split(Rect::new(area.x, y, area.width, sections.stat2));
    y += sections.stat2;

    card_lines(
        frame,
        cols1[0],
        "Staging",
        vec![
            Line::from(format!("{} session(s)", snap.staging.sessions)),
            Line::from(format!("{} record(s)", snap.staging.records)),
            meta(human_bytes(snap.staging.bytes), no_color),
        ],
        false,
        no_color,
    );
    card_lines(
        frame,
        cols1[1],
        "Sealed",
        vec![
            Line::from(format!("{} shard(s) indexed", snap.shards_indexed)),
            meta(
                format!("{} in shard dir", human_bytes(snap.shard_dir_bytes)),
                no_color,
            ),
            meta(
                format!("{} catalog entries", snap.session_catalog_entries),
                no_color,
            ),
        ],
        false,
        no_color,
    );
    let query_lines = match &snap.query_db {
        Some(q) => vec![
            Line::from(format!("{} shard(s) · {} session(s)", q.shards, q.sessions)),
            Line::from(format!("{} message(s) · {} part(s)", q.messages, q.parts)),
        ],
        None => vec![
            Line::from("not materialized"),
            meta("open Sessions/Search, or", no_color),
            meta("rebuild with op 5 below", no_color),
        ],
    };
    card_lines(frame, cols2[0], "Query DB", query_lines, false, no_color);

    let mut health = Vec::new();
    if app.errors.is_empty() && snap.warnings.is_empty() {
        health.push(if no_color {
            Line::from("ok")
        } else {
            Line::from("ok").green()
        });
    }
    for e in &app.errors {
        health.push(if no_color {
            Line::from(format!("ERROR {e}"))
        } else {
            Line::from(format!("ERROR {e}")).red()
        });
    }
    for warn in &snap.warnings {
        health.push(if no_color {
            Line::from(format!("! {warn}"))
        } else {
            Line::from(format!("! {warn}")).yellow()
        });
    }
    card_lines(frame, cols2[1], "Health", health, false, no_color);

    // Seal trigger progress card.
    let pct = if snap.seal_trigger_bytes > 0 {
        (snap.staging.bytes as f64 / snap.seal_trigger_bytes as f64 * 100.0).min(999.9)
    } else {
        0.0
    };
    let ready = snap.staging.sessions > 0 && snap.staging.bytes >= snap.seal_trigger_bytes;
    let badge = if ready { "  READY TO SEAL" } else { "" };
    let label = format!(
        "{} / {} ({pct:.1}%)",
        human_bytes(snap.staging.bytes),
        human_bytes(snap.seal_trigger_bytes),
    );
    let bar_w = content_w
        .saturating_sub(label.chars().count() + badge.len() + 2)
        .clamp(6, 32);
    let filled = ((pct.min(100.0) / 100.0) * bar_w as f64) as usize;
    let bar = format!("{}{}", "█".repeat(filled), "░".repeat(bar_w - filled));
    let mut bar_line = vec![Span::raw(format!("{label} {bar}"))];
    if ready {
        bar_line.push(Span::styled(
            badge,
            if no_color {
                Style::default().add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            },
        ));
    }
    let seal_rect = Rect::new(area.x, y, area.width, sections.seal);
    y += sections.seal;
    card_lines(
        frame,
        seal_rect,
        "Seal trigger",
        vec![Line::from(bar_line)],
        ready,
        no_color,
    );

    // The doctor report sits above the operations card.
    let doctor_rect = Rect::new(area.x, y, area.width, sections.doctor);
    y += sections.doctor;
    render_dashboard_doctor(frame, doctor_rect, app, no_color);
    let ops_rect = Rect::new(area.x, y, area.width, sections.ops);
    y += sections.ops;
    render_dashboard_operations(frame, ops_rect, app, no_color);
    let media_rect = Rect::new(area.x, y, area.width, sections.media);
    y += sections.media;
    render_dashboard_media(frame, media_rect, app, no_color);

    card_lines(
        frame,
        Rect::new(area.x, y, area.width, sections.repo),
        "Repo",
        vec![meta(truncate(&snap.repo, content_w), no_color)],
        false,
        no_color,
    );
}

/// The dashboard's operations card: every operation (the old Actions and
/// Maintenance views merged), Enter asks y/N — nothing pushes.
fn render_dashboard_operations(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    if area.is_empty() {
        return;
    }
    let content_w = inner_width(area);
    let lines: Vec<Line> = crate::tui::actions::ACTIONS
        .iter()
        .enumerate()
        .map(|(i, (label, _))| {
            let active = i == app.actions.selected;
            let text = truncate(
                &format!("{}{}. {label}", if active { "▸ " } else { "  " }, i),
                content_w,
            );
            if active {
                Line::from(text).style(if no_color {
                    Style::default().add_modifier(Modifier::REVERSED)
                } else {
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD)
                })
            } else {
                Line::from(text)
            }
        })
        .collect();
    card_lines(
        frame,
        area,
        "operations (Enter asks y/N — nothing pushes)",
        lines,
        false,
        no_color,
    );
}

/// The dashboard's doctor report card (was the Maintenance view's).
fn render_dashboard_doctor(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    if area.is_empty() {
        return;
    }
    let Some(report) = &app.maintenance.doctor else {
        return;
    };
    let content_w = inner_width(area);
    let title = if report.ok {
        "doctor — all checks passed"
    } else {
        "doctor — CHECKS FAILED"
    };
    let warns = report.warnings.len().min(3);
    let room = area.height.saturating_sub(2 + warns as u16) as usize;
    let mut lines = Vec::new();
    for c in report.checks.iter().take(room) {
        let text = truncate(
            &format!(
                "  [{}] {}: {}",
                if c.ok { "ok" } else { "FAIL" },
                c.name,
                c.detail
            ),
            content_w,
        );
        lines.push(if !c.ok && !no_color {
            Line::from(text).red()
        } else {
            Line::from(text)
        });
    }
    for warn in report.warnings.iter().take(3) {
        let text = truncate(&format!("  ! {warn}"), content_w);
        lines.push(if no_color {
            Line::from(text)
        } else {
            Line::from(text).yellow()
        });
    }
    card_lines(frame, area, title, lines, !report.ok, no_color);
}

/// The dashboard's media/LFS card (was the Maintenance view's).
fn render_dashboard_media(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    if area.is_empty() {
        return;
    }
    let Some(m) = &app.maintenance.media else {
        return;
    };
    let content_w = inner_width(area);
    card_lines(
        frame,
        area,
        "media / lfs",
        vec![meta(
            truncate(
                &format!(
                    "{} on disk · {} index entries · git-lfs: {} · tracking: {}",
                    human_bytes(m.media_dir_bytes),
                    m.media_index_entries,
                    if m.lfs_installed {
                        "installed"
                    } else {
                        "MISSING"
                    },
                    if m.lfs_tracking_ok {
                        "ok"
                    } else {
                        "not configured"
                    },
                ),
                content_w,
            ),
            no_color,
        )],
        false,
        no_color,
    );
}

/// Sessions: a filters toolbar card plus one card per visible session.
/// The card list scrolls so the selected card stays on screen.
/// The sessions toolbar line. Shared with the mouse hit-testing so the
/// clickable words (`[p]`, `[n]`, `source:`, `committer:`, `sort:`) sit at
/// predictable columns in both the renderer and `mouse.rs`.
pub fn sessions_toolbar_line(app: &App) -> String {
    let st = &app.sessions;
    let src = match st.source_cycle {
        0 => "all".to_string(),
        i => super::sessions::SOURCES[(i - 1) % super::sessions::SOURCES.len()].to_string(),
    };
    let comm = if st.authors.is_empty() || st.author_cycle == 0 {
        "all".to_string()
    } else {
        app.committer_label(&st.authors[(st.author_cycle - 1) % st.authors.len()])
    };
    // While editing, the cursor sits inside the quotes, at the text end
    // (`filter: "fo▏"`), not after the closing quote.
    let filter = if st.inputting {
        format!("\"{}▏\"", st.input)
    } else {
        format!("{:?}", st.input)
    };
    let page = st.offset / crate::tui::sessions::PAGE_SIZE as u64 + 1;
    let pages = (st.total as usize)
        .div_ceil(crate::tui::sessions::PAGE_SIZE)
        .max(1);
    format!(
        "[p] page {page} of {pages} [n] · source: {src} [c] · committer: {comm} [a] · sort: {:?} [o] · filter: {filter} [/]",
        st.sort
    )
}

fn render_sessions(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    let st = &app.sessions;
    if let Some(err) = &st.error {
        card_lines(
            frame,
            area,
            "sessions",
            vec![if no_color {
                Line::from(format!("query error: {err}"))
            } else {
                Line::from(format!("query error: {err}")).red()
            }],
            false,
            no_color,
        );
        return;
    }
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(SESSION_TOOLBAR_H), Constraint::Min(0)])
        .split(area);

    let toolbar = Line::from(sessions_toolbar_line(app));
    card_lines(
        frame,
        rows[0],
        "filters",
        vec![toolbar],
        st.inputting,
        no_color,
    );

    let visible = st.visible();
    if visible.is_empty() {
        card_lines(
            frame,
            rows[1],
            "sessions",
            vec![meta("(no sessions match)", no_color)],
            false,
            no_color,
        );
        return;
    }
    let fit = sessions_cards_fit(rows[1].height);
    let scroll = card_scroll(st.selected, fit);
    for (n, row) in visible.iter().enumerate().skip(scroll).take(fit) {
        let card_area = Rect::new(
            rows[1].x,
            rows[1].y + (n - scroll) as u16 * SESSION_CARD_H,
            rows[1].width,
            SESSION_CARD_H,
        );
        let active = n == st.selected;
        let short_id = &row.session_id[..12.min(row.session_id.len())];
        let title = row.title.as_deref().unwrap_or(&row.session_id);
        // The card border shows the session title; untitled sessions show
        // their start time, and the id is the last resort when there is no
        // timestamp either.
        let started = (row.started_at > 0).then(|| fmt_ts(row.started_at));
        let border_title = row
            .title
            .as_deref()
            .or(started.as_deref())
            .unwrap_or(&row.session_id);
        // The identity line leads with the selection marker and, while the
        // session's newer records are not sealed yet, a bold STAGED tag in
        // front of the id. Tag and id always keep their width; the title is
        // what yields when the card is narrow.
        let marker = if active { "▸ " } else { "  " };
        let head = format!(
            "{}{}[{short_id}] ",
            marker,
            if row.staged { "STAGED " } else { "" }
        );
        let width = card_area.width.saturating_sub(4) as usize;
        let shown_title = truncate(title, width.saturating_sub(head.chars().count()));
        let mut spans = vec![Span::raw(marker)];
        if row.staged {
            spans.push(Span::styled("STAGED ", staged_tag(no_color)));
        }
        spans.push(Span::raw(format!("[{short_id}] {shown_title}")));
        let title_line = Line::from(spans);
        let model = row.model_id.as_deref().unwrap_or("-");
        let line2 = truncate(
            &format!(
                "started {} · {} · {} msg(s) · {}",
                fmt_ts(row.started_at),
                row.source_kind,
                row.message_count,
                model,
            ),
            inner_width(card_area),
        );
        let line3 = truncate(
            &format!(
                "cost {} · cwd {}",
                row.cost_usd.as_deref().unwrap_or("-"),
                row.cwd.as_deref().unwrap_or("-"),
            ),
            inner_width(card_area),
        );
        let lines = vec![title_line, meta(line2, no_color), meta(line3, no_color)];
        card_lines(frame, card_area, border_title, lines, active, no_color);
    }
}

/// Session detail: two-panel drawer.
/// Top: header card + message list (select which message to read).
/// Bottom: content of the selected message (parts expanded inline).
fn render_detail(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    let Some(d) = &app.detail else {
        card_lines(
            frame,
            area,
            "session",
            vec![Line::from("no session open")],
            false,
            no_color,
        );
        return;
    };
    if let Some(err) = &d.error {
        card_lines(
            frame,
            area,
            "session",
            vec![if no_color {
                Line::from(format!("error: {err}"))
            } else {
                Line::from(format!("error: {err}")).red()
            }],
            false,
            no_color,
        );
        return;
    }
    let content_w = inner_width(area);
    let mut head = drawer_header_line(&d.session_id, d.staged, d.total, content_w);
    // In-session search state rides in the header line.
    if d.filter_inputting || !d.filter.is_empty() {
        let mark = if d.filter_inputting { "▏" } else { "" };
        let n = d.match_ids.len();
        head = format!(
            "{head} · filter: {}{} ({n} match{})",
            d.filter,
            mark,
            if n == 1 { "" } else { "es" }
        );
    }
    // Commit hashes mentioned by the selected message (links forward map);
    // the bottom card collapses to zero height when there are none.
    let mentions: Vec<atrain_core::links::Mention> = d
        .selected_message()
        .and_then(|m| {
            app.links
                .by_message
                .get(&atrain_core::links::message_key(&m.session_id, &m.id))
                .cloned()
        })
        .unwrap_or_default();
    let link_card_h = if mentions.is_empty() {
        0
    } else {
        mentions.len() as u16 + 2
    };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(DRAWER_HEADER_H),    // header card
            Constraint::Length(DRAWER_MSG_PANEL_H), // message list panel
            Constraint::Min(0),                     // message content panel (gets the rest)
            Constraint::Length(link_card_h),        // linked commits card
        ])
        .split(area);
    if !mentions.is_empty() {
        let lines: Vec<Line> = mentions
            .iter()
            .map(|m| {
                let short = m.sha.as_deref().unwrap_or(&m.token);
                Line::from(truncate(
                    &format!("{} {} ({})", &short[..7.min(short.len())], m.form, m.kind),
                    content_w,
                ))
            })
            .collect();
        card_lines(frame, rows[3], "linked commits", lines, false, no_color);
    }

    // Header card.
    card_lines(
        frame,
        rows[0],
        d.title.as_deref().unwrap_or("session"),
        vec![labeled_line(&head, &["close"], no_color)],
        false,
        no_color,
    );

    // Canonical inspector replaces both panels.
    if let Some(c) = &d.canonical {
        let lines: Vec<Line> = c
            .lines()
            .skip(d.content_scroll)
            .take((rows[1].height + rows[2].height).saturating_sub(4) as usize)
            .map(|line| Line::from(truncate(line, content_w)))
            .collect();
        card_lines(
            frame,
            rows[1],
            "canonical inspector",
            lines,
            false,
            no_color,
        );
        return;
    }

    // Top panel: message list with scroll indicators.
    let msg_list_w = content_w;
    let msg_visible = rows[1].height.saturating_sub(2) as usize; // minus borders
    let total_msgs = d.messages.len();
    let visible_end = (d.msg_scroll + msg_visible).min(total_msgs);
    let visible_range = d.msg_scroll..visible_end;

    let is_msg_focused = d.panel_focus == 0; // 0 = message list has focus

    let mut msg_lines: Vec<Line> = Vec::new();
    for i in visible_range {
        let m = &d.messages[i];
        let selected = i == d.selected && is_msg_focused; // only highlight when message list has focus
        let tok = match (m.input_tokens, m.output_tokens) {
            (Some(a), Some(b)) => format!("[{a}→{b}]"),
            (Some(a), None) => format!("[{a}]"),
            _ => String::new(),
        };
        let head = truncate(
            &format!(
                "{}#{} {:<12} {} {}",
                if selected { "▸" } else { " " },
                m.seq,
                m.role,
                tok,
                fmt_ts(m.timestamp),
            ),
            msg_list_w,
        );
        let mut line = Line::from(head);
        if selected {
            line = line.style(if no_color {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            });
        }
        msg_lines.push(line);
    }

    // Scroll indicators at top/bottom of the message list panel.
    if total_msgs > msg_visible {
        if d.msg_scroll > 0 {
            // Add ▲ indicator at the top by prepending
            msg_lines.insert(0, Line::from("▲ more above").dim());
        }
        if visible_end < total_msgs {
            msg_lines.push(Line::from("▼ more below").dim());
        }
    }

    // The pager lives on the message card (and is clickable — see
    // `mouse::pager_click`), so the header can stay about the session.
    let msg_block = card_line(
        message_card_title(d.total, d.offset, no_color),
        d.panel_focus == 0,
        no_color,
    );
    frame.render_widget(Paragraph::new(msg_lines).block(msg_block), rows[1]);

    // Bottom panel: content of selected message.
    // Use focused card style when content panel has focus (panel_focus == 1)
    let content_block = if d.panel_focus == 1 {
        card("content", true, no_color)
    } else {
        card("content", false, no_color)
    };
    let mut content_lines: Vec<Line> = Vec::new();
    if let Some(m) = d.selected_message() {
        // Message header line.
        let role_style = match m.role.as_str() {
            "user" => Style::default().fg(Color::Green),
            "assistant" => Style::default().fg(Color::Blue),
            "system" => Style::default().fg(Color::Magenta),
            "tool_result" => Style::default().fg(Color::Yellow),
            _ => Style::default(),
        };
        content_lines.push(Line::from(vec![
            Span::styled(format!("{} #{} ", m.role, m.seq), role_style),
            Span::raw(fmt_ts(m.timestamp)),
            if let Some(mid) = &m.model_id {
                Span::styled(format!(" · {mid}"), Style::default().dim())
            } else {
                Span::raw("")
            },
        ]));
        content_lines.push(Line::from(""));

        if d.expanded.contains(&m.id) {
            if let Some(parts) = d.cached_parts(d.selected) {
                for p in parts {
                    let is_call = p.kind == "tool_call";
                    // Tool results are stored as text parts carrying the
                    // tool_call_id/tool_name of the call they answer.
                    let is_result =
                        !is_call && (p.kind == "tool_result" || p.tool_call_id.is_some());
                    let err = if p.is_error == Some(true) {
                        " (error)"
                    } else {
                        ""
                    };
                    let kind_head = if is_call {
                        format!(
                            "   ⚙ tool_call: {}{}",
                            p.tool_name.as_deref().unwrap_or("?"),
                            err
                        )
                    } else if is_result {
                        format!(
                            "   ⮐ tool_result: {}{}",
                            p.tool_name.as_deref().unwrap_or("?"),
                            err
                        )
                    } else {
                        "   ✎ part".to_string()
                    };
                    content_lines.push(Line::from(truncate(
                        &kind_head,
                        content_w.saturating_sub(2),
                    )));
                    // Tool payload: show what the tool actually ran (e.g.
                    // the bash command), pretty-printed and wrapped. A
                    // result shows the args of the call it answers.
                    let args = if is_call {
                        p.tool_args_json.as_deref().filter(|s| !s.trim().is_empty())
                    } else if is_result {
                        p.tool_call_id
                            .as_deref()
                            .and_then(|id| {
                                d.tool_calls
                                    .get(&crate::tui::detail::tool_call_key(&p.session_id, id))
                            })
                            .and_then(|c| c.tool_args_json.as_deref())
                            .filter(|s| !s.trim().is_empty())
                    } else {
                        None
                    };
                    if let Some(args) = args {
                        let rendered = serde_json::from_str::<serde_json::Value>(args)
                            .ok()
                            .and_then(|v| serde_json::to_string_pretty(&v).ok())
                            .unwrap_or_else(|| args.to_string());
                        for piece in wrap_text(&rendered, content_w.saturating_sub(6)) {
                            content_lines.push(meta(format!("      {piece}"), no_color));
                        }
                    }
                    if let Some(t) = &p.text
                        && !t.is_empty()
                    {
                        for piece in wrap_text(t, content_w.saturating_sub(6)) {
                            content_lines.push(Line::from(Span::raw(truncate(
                                &format!("      {piece}"),
                                content_w,
                            ))));
                        }
                    }
                    if p.chunked {
                        content_lines.push(meta(
                            "      (payload chunked; use export to see the full text)",
                            no_color,
                        ));
                    }
                }
            } else {
                content_lines.push(meta("   (loading parts…)", no_color));
            }
        } else {
            content_lines.push(meta("   (press space to expand parts)", no_color));
        }
    } else {
        content_lines.push(meta("(no message selected)", no_color));
    }

    // Apply content scroll. Pad with empty lines so the panel is fully
    // cleared (no leftover characters from previously drawn content).
    let visible_h = rows[2].height.saturating_sub(2) as usize;
    let skip = d.content_scroll.min(content_lines.len());
    let mut content_lines: Vec<Line> = content_lines
        .into_iter()
        .skip(skip)
        .take(visible_h)
        .collect();
    while content_lines.len() < visible_h {
        content_lines.push(Line::from(""));
    }

    frame.render_widget(Paragraph::new(content_lines).block(content_block), rows[2]);
}

/// The message timeline lines (kept for backward-compat / tests).
pub(crate) fn detail_message_lines(
    d: &crate::tui::detail::DetailState,
    w: usize,
    no_color: bool,
) -> (Vec<Line<'static>>, Vec<usize>) {
    let mut out = Vec::new();
    let mut headers = Vec::with_capacity(d.messages.len());
    for (i, m) in d.messages.iter().enumerate() {
        let selected = i == d.selected;
        let expanded = d.expanded.contains(&m.id);
        let tok = match (m.input_tokens, m.output_tokens) {
            (Some(a), Some(b)) => format!("[{a}→{b}] "),
            (Some(a), None) => format!("[{a}] "),
            _ => String::new(),
        };
        let head = truncate(
            &format!(
                "{}#{} {}{} {}",
                if selected { "▸" } else { " " },
                m.seq,
                m.role,
                tok,
                fmt_ts(m.timestamp),
            ),
            w,
        );
        let mut head = Line::from(head);
        if selected {
            head = head.style(if no_color {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            });
        }
        out.push(head);
        headers.push(out.len() - 1);
        if expanded {
            if let Some(parts) = d.cached_parts(i) {
                for p in parts {
                    let head = match p.kind.as_str() {
                        "tool_call" => format!(
                            "   ⚙ {}({})",
                            p.tool_name.as_deref().unwrap_or("?"),
                            p.tool_args_json.as_deref().unwrap_or("")
                        ),
                        "tool_result" => "   ⮐ result".to_string(),
                        _ => "   ✎".to_string(),
                    };
                    out.push(meta(truncate(&head, w), no_color));
                    if let Some(t) = &p.text {
                        // Full text, word-wrapped to the drawer width.
                        for chunk in t.lines() {
                            let indented = format!("      {chunk}");
                            for piece in wrap_text(&indented, w) {
                                out.push(meta(piece, no_color));
                            }
                        }
                    }
                    if p.chunked {
                        out.push(meta(
                            "      (payload chunked; use export to see the full text)".to_string(),
                            no_color,
                        ));
                    }
                }
            } else {
                out.push(meta("   (loading parts…)".to_string(), no_color));
            }
        }
    }
    (out, headers)
}

/// Greedy word wrap: split `line` into chunks of at most `w` characters,
/// breaking at whitespace where possible; words longer than `w` are
/// hard-split. An empty line wraps to a single empty chunk (so blank lines
/// survive).
/// Commits tab: commit list on the left (reverse mention map), commit detail
/// on the right. Enter opens the commit's mentioning messages in the drawer.
fn render_links(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    let entries: Vec<(&String, &Vec<(String, String)>)> = app.links.by_commit.iter().collect();
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(48), Constraint::Min(0)])
        .split(area);
    if entries.is_empty() {
        card_lines(
            frame,
            cols[0],
            "commits",
            vec![meta("(no linked commits — run atrain links)", no_color)],
            false,
            no_color,
        );
    } else {
        let fit = cols[0].height.saturating_sub(2) as usize;
        let scroll = app.links_sel.saturating_sub(fit.saturating_sub(1));
        let lines: Vec<Line> = entries
            .iter()
            .enumerate()
            .skip(scroll)
            .take(fit)
            .map(|(i, (sha, ids))| {
                let selected = i == app.links_sel;
                let short = &sha[..7.min(sha.len())];
                let mut line = Line::from(truncate(
                    &format!(
                        "{}{short}  {} message(s)",
                        if selected { "▸ " } else { "  " },
                        ids.len()
                    ),
                    cols[0].width as usize,
                ));
                if selected {
                    line = line.style(if no_color {
                        Style::default().add_modifier(Modifier::REVERSED)
                    } else {
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    });
                }
                line
            })
            .collect();
        card_lines(
            frame,
            cols[0],
            &format!("commits ({})", entries.len()),
            lines,
            false,
            no_color,
        );
    }
    let right_w = cols[1].width as usize;
    let right_lines = match entries.get(app.links_sel) {
        Some((sha, ids)) => {
            let mut v = vec![Line::from(truncate(&format!("sha: {sha}"), right_w))];
            if let Some(subject) = app.links.subjects.get(sha.as_str())
                && !subject.is_empty()
            {
                v.push(Line::from(truncate(&format!("title: {subject}"), right_w)));
            }
            v.push(Line::from(format!("messages: {}", ids.len())));
            v.push(Line::from(""));
            for (session_id, message_id) in ids.iter().take(6) {
                v.push(Line::from(truncate(
                    &format!("  {session_id} / {message_id}"),
                    right_w,
                )));
            }
            if ids.len() > 6 {
                v.push(Line::from(format!("  … {} more", ids.len() - 6)));
            }
            v.push(Line::from(""));
            v.push(Line::from("j/k move · Enter opens messages").dim());
            v
        }
        None => vec![meta("(select a commit)", no_color)],
    };
    card_lines(frame, cols[1], "commit", right_lines, false, no_color);
}

fn wrap_text(line: &str, w: usize) -> Vec<String> {
    if w == 0 {
        return vec![line.to_string()];
    }
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0usize;
    for word in line.split_inclusive(char::is_whitespace) {
        let word_w = word.chars().count();
        if cur_w > 0 && cur_w + word_w > w {
            out.push(std::mem::take(&mut cur));
            cur_w = 0;
        }
        if word_w > w {
            // Hard-split a word longer than the whole line.
            let mut rest: Vec<char> = word.chars().collect();
            while rest.len() > w {
                let chunk: String = rest.drain(..w).collect();
                out.push(chunk);
            }
            cur = rest.into_iter().collect();
            cur_w = cur.chars().count();
        } else {
            cur.push_str(word);
            cur_w += word_w;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// Search: query card (active while editing) plus one card per hit.
fn render_search(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    let st = &app.search;
    if let Some(err) = &st.error {
        card_lines(
            frame,
            area,
            "search",
            vec![if no_color {
                Line::from(format!("query error: {err}"))
            } else {
                Line::from(format!("query error: {err}")).red()
            }],
            false,
            no_color,
        );
        return;
    }
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(SEARCH_QUERY_H), Constraint::Min(0)])
        .split(area);
    let mark = if st.inputting { "▏" } else { "" };
    let pages = ((st.total as usize).div_ceil(crate::tui::search::PAGE as usize)).max(1);
    // Filter chips: [Tab] moves the focus brackets, [← →] cycles the value.
    let chips: Vec<String> = crate::tui::search::FILTER_FIELDS
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let raw = st.filters.value(i);
            let shown = if *f == "committer" {
                raw.map(|h| app.committer_label(h))
                    .unwrap_or_else(|| "all".to_string())
            } else {
                raw.unwrap_or("all").to_string()
            };
            let label = format!("{}:{shown}", f);
            if i == st.focus {
                format!("[{label}]")
            } else {
                label
            }
        })
        .collect();
    card_lines(
        frame,
        rows[0],
        "search",
        vec![
            Line::from(format!("query: {}{}", st.query, mark)),
            meta(
                format!("filters {} [Tab] field · [← →] value", chips.join(" · ")),
                no_color,
            ),
            meta(
                format!(
                    "{} hit(s) · page {}/{} [n/p] · / edit · Enter run",
                    st.total,
                    st.offset / crate::tui::search::PAGE + 1,
                    pages
                ),
                no_color,
            ),
        ],
        st.inputting,
        no_color,
    );

    if st.hits.is_empty() {
        card_lines(
            frame,
            rows[1],
            "hits",
            vec![meta(
                "(no hits — type a query and press Enter; \"*\" matches all)".to_string(),
                no_color,
            )],
            false,
            no_color,
        );
        return;
    }
    let fit = (rows[1].height / SEARCH_HIT_H) as usize;
    let scroll = card_scroll(st.selected, fit);
    for (n, hit) in st.hits.iter().enumerate().skip(scroll).take(fit) {
        let card_area = Rect::new(
            rows[1].x,
            rows[1].y + (n - scroll) as u16 * SEARCH_HIT_H,
            rows[1].width,
            SEARCH_HIT_H,
        );
        let active = n == st.selected;
        let title = truncate(
            &format!(
                "{}{} [{}] {}{}{}",
                if active { "▸ " } else { "  " },
                hit.session_title.as_deref().unwrap_or(&hit.session_id),
                hit.source_kind.as_deref().unwrap_or("?"),
                hit.kind,
                hit.tool_name
                    .as_ref()
                    .map(|t| format!(":{t}"))
                    .unwrap_or_default(),
                if hit.staged { " · staged" } else { "" },
            ),
            card_area.width.saturating_sub(4) as usize,
        );
        let content_w = inner_width(card_area);
        let mut lines = Vec::new();
        for seg in hit.snippet.lines().take(SEARCH_HIT_H as usize - 2) {
            lines.push(snippet_line(seg, content_w, no_color));
        }
        card_lines(frame, card_area, &title, lines, active, no_color);
    }
}

/// A search-snippet line with the FTS `[match]` markers drawn as highlighted
/// text instead of literal square brackets: the matched span in yellow, the
/// rest dim like [`meta`]. No-color mode keeps the square brackets, as
/// before. `width` truncates the drawn text like the plain path did.
fn snippet_line(seg: &str, width: usize, no_color: bool) -> Line<'static> {
    if no_color {
        return meta(truncate(seg, width), no_color);
    }
    let base = Style::default().dark_gray();
    let accent = Style::default().yellow();
    let mut parts: Vec<(String, Style)> = Vec::new();
    let mut rest = seg;
    while !rest.is_empty() {
        let Some(open) = rest.find('[') else {
            parts.push((rest.to_string(), base));
            break;
        };
        let after = &rest[open + 1..];
        let Some(close) = after.find(']') else {
            // Unclosed marker: draw the bracket literally.
            parts.push(("[".to_string(), base));
            rest = after;
            continue;
        };
        if open > 0 {
            parts.push((rest[..open].to_string(), base));
        }
        parts.push((after[..close].to_string(), accent));
        rest = &after[close + 1..];
    }
    // Truncate the assembled spans to `width` characters.
    let mut spans = Vec::new();
    let mut used = 0usize;
    for (text, style) in parts {
        let count = text.chars().count();
        if used + count > width {
            let take = width.saturating_sub(used);
            if take > 0 {
                spans.push(Span::styled(
                    text.chars().take(take).collect::<String>(),
                    style,
                ));
            }
            break;
        }
        used += count;
        spans.push(Span::styled(text, style));
    }
    Line::from(spans)
}

/// Stats & budget: archive/storage/budget cards on top, rollup cards
/// (source, model, tools, activity) below — same numbers as
/// `atrain stats --json`.
fn render_stats(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    let Some(snap) = &app.stats_snapshot else {
        card_lines(
            frame,
            area,
            "stats",
            vec![Line::from("no stats — open a repo first")],
            false,
            no_color,
        );
        return;
    };
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(5), Constraint::Min(0)])
        .split(area);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Ratio(1, 3); 3])
        .split(rows[0]);
    card_lines(
        frame,
        cols[0],
        "Archive",
        vec![
            Line::from(format!("{} shard(s)", snap.shards)),
            Line::from(format!("{} session(s)", snap.sessions)),
            Line::from(format!("{} record(s)", snap.records)),
        ],
        false,
        no_color,
    );
    card_lines(
        frame,
        cols[1],
        "Storage",
        vec![
            meta(
                format!("{} uncompressed", human_bytes(snap.uncompressed_bytes)),
                no_color,
            ),
            Line::from(format!(
                "{} compressed ({:.1}%)",
                human_bytes(snap.compressed_bytes),
                snap.compression_ratio * 100.0
            )),
            meta(format!("{} media", human_bytes(snap.media_bytes)), no_color),
        ],
        false,
        no_color,
    );
    card_lines(
        frame,
        cols[2],
        "LFS budget",
        vec![
            meta("projected growth:".to_string(), no_color),
            Line::from(human_bytes(snap.projected_lfs_bytes)),
            meta("if staging sealed now".to_string(), no_color),
        ],
        false,
        no_color,
    );

    let content_w = inner_width(area);
    let Some(rollups) = &snap.rollups else {
        card_lines(
            frame,
            rows[1],
            "rollups",
            vec![meta(
                "query db not materialized — rollups unavailable".to_string(),
                no_color,
            )],
            false,
            no_color,
        );
        return;
    };
    let cols2 = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Ratio(1, 3); 3])
        .split(rows[1]);

    // by_source/by_model rollups are `{"sessions": [row…], "messages":
    // [row…]}` with `key`-tagged rows; merge the two row lists per key.
    let merge_groups =
        |v: &serde_json::Value| -> std::collections::BTreeMap<String, (u64, u64, f64)> {
            let mut out: std::collections::BTreeMap<String, (u64, u64, f64)> =
                std::collections::BTreeMap::new();
            if let Some(obj) = v.as_object() {
                for row in obj["sessions"].as_array().into_iter().flatten() {
                    let e = out
                        .entry(row["key"].as_str().unwrap_or("?").to_string())
                        .or_default();
                    e.0 = row["sessions"].as_u64().unwrap_or(0);
                    e.2 += row["cost_usd"].as_f64().unwrap_or(0.0);
                }
                for row in obj["messages"].as_array().into_iter().flatten() {
                    let e = out
                        .entry(row["key"].as_str().unwrap_or("?").to_string())
                        .or_default();
                    e.1 = row["messages"].as_u64().unwrap_or(0);
                    e.2 += row["cost_usd"].as_f64().unwrap_or(0.0);
                }
            }
            out
        };

    let mut left = vec![Line::from("by source:")];
    for (k, (sessions, messages, _)) in merge_groups(&rollups["by_source"]).iter().take(5) {
        left.push(meta(
            truncate(
                &format!("  {k}: {sessions} session(s), {messages} message(s)"),
                content_w,
            ),
            no_color,
        ));
    }
    left.push(Line::from("by model:"));
    for (k, (sessions, messages, cost)) in merge_groups(&rollups["by_model"]).iter().take(5) {
        left.push(meta(
            truncate(
                &format!("  {k}: {sessions} session(s), {messages} message(s), ${cost:.2}"),
                content_w,
            ),
            no_color,
        ));
    }
    card_lines(frame, cols2[0], "sources & models", left, false, no_color);

    let mut right = vec![Line::from("tool usage:")];
    if let Some(arr) = rollups["tool_usage"].as_array() {
        for t in arr.iter().take(5) {
            right.push(meta(
                truncate(
                    &format!(
                        "  {}: {} call(s), {} error(s)",
                        t["tool"].as_str().unwrap_or("?"),
                        t["calls"].as_u64().unwrap_or(0),
                        t["errors"].as_u64().unwrap_or(0),
                    ),
                    content_w,
                ),
                no_color,
            ));
        }
    }
    right.push(Line::from("sessions by day:"));
    if let Some(arr) = rollups["sessions_by_day"].as_array() {
        for row in arr.iter().rev().take(5) {
            right.push(meta(
                truncate(
                    &format!(
                        "  {}: {} session(s), {} message(s)",
                        row["key"].as_str().unwrap_or("?"),
                        row["sessions"].as_u64().unwrap_or(0),
                        row["messages"].as_u64().unwrap_or(0),
                    ),
                    content_w,
                ),
                no_color,
            ));
        }
    }
    // By-committer card: strictly registered authors only; unregistered
    // shard hashes are excluded and `atrain doctor` warns about them.
    let committer = match &app.repo {
        None => vec![meta("(no repo)".to_string(), no_color)],
        Some(repo) if !repo.manifest.authors.iter().any(|a| !a.hash.is_empty()) => {
            vec![meta("(no registered committers)".to_string(), no_color)]
        }
        Some(repo) => repo
            .manifest
            .authors
            .iter()
            .filter(|a| !a.hash.is_empty())
            .map(|a| {
                let row = app.committer_rows.iter().find(|r| r.hash == a.hash);
                meta(
                    format!(
                        "{} <{}> ({}): {} session(s), {} message(s)",
                        a.name,
                        a.email,
                        crate::tui::util::hash7(&a.hash),
                        row.map(|r| r.sessions).unwrap_or(0),
                        row.map(|r| r.messages).unwrap_or(0)
                    ),
                    no_color,
                )
            })
            .collect(),
    };
    card_lines(frame, cols2[1], "by committer", committer, false, no_color);
    card_lines(frame, cols2[2], "tools & activity", right, false, no_color);
}

/// The last operation's result as a centered popup dialog. Any key or
/// mouse event closes it (`App::action_result`), so the result never
/// parks in the status line.
/// The progress dialog's line: `op: starting…` before the first update
/// lands, `bar op: 12/134 (9%) — item` once there is something to show.
fn progress_line(p: &atrain_core::progress::Progress, bar: &str) -> String {
    if p.total.is_none() && p.done == 0 {
        format!("{}: {}", p.op, p.item)
    } else {
        format!("{bar}{}: {} — {}", p.op, p.counter(), p.item)
    }
}

/// A centered popup dialog: `title` on the border, `lines` inside, sized
/// to the content and clamped to the screen. Shared by the operation
/// result, the confirmation prompt and the running-progress dialogs.
fn render_centered_dialog(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    lines: Vec<Line<'static>>,
    no_color: bool,
) {
    let text_w = lines.iter().map(|l| l.width()).max().unwrap_or(0) as u16;
    let width = (text_w + 4).min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    let border = if no_color {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default().cyan()
    };
    let title_style = if no_color {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default().cyan().add_modifier(Modifier::BOLD)
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border)
        .padding(Padding::horizontal(1))
        .title(format!(" {title} "))
        .title_style(title_style);
    frame.render_widget(Paragraph::new(lines).block(block), rect);
}

/// The last operation's result as a centered popup dialog. Any key or
/// mouse event closes it (`App::action_result`), so the result never
/// parks in the status line.
fn render_result_dialog(frame: &mut Frame, area: Rect, text: &str, no_color: bool) {
    let mut lines: Vec<Line> = Vec::new();
    for raw in text.lines() {
        lines.push(Line::from(truncate(
            raw,
            area.width.saturating_sub(6) as usize,
        )));
    }
    lines.push(Line::from(""));
    lines.push(meta("press any key to close", no_color));
    render_centered_dialog(frame, area, "result", lines, no_color);
}

/// The bottom hint line. Render and mouse hit-test share it, so clicking
/// `help`, `refresh` or `quit` targets exactly the words that are drawn.
pub const HINT_LINE: &str =
    " ? help · Tab or 1-5 views · r refresh · q quit · mouse: click + wheel ";

/// The key help as a centered popup dialog, sized to its content and
/// clamped to the screen. Rendered last in [`draw`] so it overlays the
/// body, the drawer and toasts instead of replacing them.
fn render_help(frame: &mut Frame, area: Rect, no_color: bool) {
    let mut lines: Vec<Line> = vec![Line::from(Span::styled(
        "Keys",
        if no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default().cyan().add_modifier(Modifier::BOLD)
        },
    ))];
    for (keys, description) in KEY_HELP {
        lines.push(Line::from(vec![
            Span::styled(format!(" {keys:<12}"), Style::default().cyan()),
            Span::raw(*description),
        ]));
    }
    lines.push(Line::from("press any of ? h Esc to close"));

    // Size to the content, clamped to the screen: a small terminal gets a
    // truncated dialog rather than one drawn off-screen.
    let text_w = lines.iter().map(|l| l.width()).max().unwrap_or(0) as u16;
    let width = (text_w + 4).min(area.width); // borders + horizontal padding
    let height = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    let border = if no_color {
        Style::default().add_modifier(Modifier::REVERSED)
    } else {
        Style::default().cyan()
    };
    let title_style = if no_color {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default().cyan().add_modifier(Modifier::BOLD)
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border)
        .padding(Padding::horizontal(1))
        .title(" help ")
        .title_style(title_style);
    frame.render_widget(Paragraph::new(lines).block(block), rect);
}
// Note: render_help is called with the full frame area (modal).

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, buffer::Buffer};

    #[test]
    fn snippet_line_colors_matches_and_keeps_brackets_in_mono() {
        // Color: markers become yellow spans, brackets drop out.
        let line = snippet_line("Diff in /home/[atrain]/x.rs:", 40, false);
        let spans: Vec<&str> = line.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(spans, vec!["Diff in /home/", "atrain", "/x.rs:"]);
        assert_eq!(line.spans[1].style.fg, Some(Color::Yellow));
        // No color: the square brackets stay, as before.
        let mono = snippet_line("Diff in /home/[atrain]/x.rs:", 40, true);
        assert_eq!(mono.spans[0].content, "Diff in /home/[atrain]/x.rs:");
        // Truncation cuts the tail.
        let cut = snippet_line("[abc]def", 5, false);
        let text: String = cut.spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "abcde");
    }

    fn rows_text(buf: &Buffer, rows: std::ops::Range<usize>) -> String {
        let mut out = String::new();
        for y in rows {
            for x in 0..80_u16 {
                out.push_str(buf.cell((x, y as u16)).map(|c| c.symbol()).unwrap_or(" "));
            }
            out.push('\n');
        }
        out
    }

    fn render_app(app: &App, no_color: bool) -> Buffer {
        let backend = TestBackend::new(80, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, app, no_color)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn seeded_app() -> App {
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
        std::mem::forget(dir);
        app
    }

    #[test]
    fn links_tab_lists_commits_and_drawer_shows_linked_commits_card() {
        let mut app = seeded_app();
        let mut by_message = std::collections::BTreeMap::new();
        by_message.insert(
            atrain_core::links::message_key("s0", "m0"),
            vec![atrain_core::links::Mention {
                token: "ff107c0".to_string(),
                form: "short",
                sha: Some("ff107c069e2626625678428533acaa43b0783a31".to_string()),
                kind: "text",
            }],
        );
        let mut by_commit = std::collections::BTreeMap::new();
        by_commit.insert(
            "ff107c069e2626625678428533acaa43b0783a31".to_string(),
            vec![("s0".to_string(), "m0".to_string())],
        );
        // Commits tab: commit list left, commit detail right. goto() reloads
        // the maps from the repo first, so seed them afterwards.
        app.goto(View::Commits);
        let mut subjects = std::collections::BTreeMap::new();
        subjects.insert(
            "ff107c069e2626625678428533acaa43b0783a31".to_string(),
            "feat: example subject".to_string(),
        );
        app.links = atrain_core::links::LinksData {
            by_message,
            by_commit,
            subjects,
        };
        let buf = render_app(&app, true);
        let text = rows_text(&buf, 0..24);
        assert!(text.contains("commits (1)"), "{text}");
        assert!(text.contains("ff107c0"));
        // The commit subject renders in the right panel only.
        assert!(text.contains("title: feat: example subject"), "{text}");

        // Drawer over a mentioning message: bottom card lists the commit.
        app.detail = Some(manual_detail());
        let buf = render_app(&app, true);
        let text = rows_text(&buf, 0..24);
        assert!(text.contains("linked commits"), "{text}");
        assert!(text.contains("ff107c0"));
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
        // Full-frame modal: border title on line 0, "Keys" on line 1.
        let top: String = (0..80)
            .map(|x| buf.cell((x, 0)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        let body: String = (0..80)
            .map(|x| buf.cell((x, 1)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        assert!(top.contains("help"), "{top}");
        assert!(body.contains("Keys"), "{body}");
    }

    #[test]
    fn tab_bar_shows_views_with_trigger_keys() {
        let app = App::new();
        let buf = render_app(&app, false);
        let tabs: String = (0..80)
            .map(|x| buf.cell((x, TAB_ROW)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        assert!(tabs.contains("1 Dashboard"), "{tabs}");
        assert!(tabs.contains("2 Sessions"), "{tabs}");
        assert!(tabs.contains("3 Commits"), "{tabs}");
        assert!(tabs.contains("4 Search"), "{tabs}");
        assert!(tabs.contains("5 Stats"), "{tabs}");
        // Hit-testing agrees with the drawn spans (byte offsets → cells:
        // the tab separator `│` is multi-byte).
        let col_of = |needle: &str| {
            tabs.find(needle)
                .map(|b| crate::tui::util::column_at(&tabs, b) as u16)
                .unwrap_or_else(|| panic!("{needle} not in the tab bar"))
        };
        assert_eq!(tab_at(80, col_of("1 Dashboard")), Some(View::Dashboard));
        assert_eq!(tab_at(80, col_of("2 Sessions")), Some(View::Sessions));
        assert_eq!(tab_at(80, col_of("3 Commits")), Some(View::Commits));
        assert_eq!(tab_at(80, col_of("4 Search")), Some(View::Search));
        assert_eq!(tab_at(80, col_of("5 Stats")), Some(View::Stats));
    }

    #[test]
    fn no_color_mode_renders() {
        let app = App::new();
        let buf = render_app(&app, true);
        assert_eq!(buf.area().width, 80);
    }

    #[test]
    fn dashboard_renders_stat_cards() {
        let mut app = seeded_app();
        app.refresh();
        let buf = render_app(&app, false);
        let body = rows_text(&buf, 3..22);
        // Card titles.
        assert!(body.contains("Staging"), "{body}");
        assert!(body.contains("Sealed"));
        assert!(body.contains("Query DB"));
        assert!(body.contains("Health"));
        assert!(body.contains("Seal trigger"));
        // Card contents (same numbers as `atrain status --json`).
        assert!(body.contains("0 session(s)"));
        assert!(body.contains("0 shard(s) indexed"));
        assert!(body.contains("not materialized"));
    }

    #[test]
    fn dashboard_matches_cli_status_json() {
        // The core snapshot IS the CLI's status output; verify they share
        // the same shape by round-tripping through serde.
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = atrain_core::config::Repo::open(dir.path()).unwrap();
        let snap = atrain_core::status::snapshot(&repo).unwrap();
        let v = serde_json::to_value(&snap).unwrap();
        assert!(v.get("staging").is_some());
        assert!(v.get("seal_trigger_bytes").is_some());
        assert!(v.get("shards_indexed").is_some());
        assert!(v.get("shard_dir_bytes").is_some());
        assert!(v.get("session_catalog_entries").is_some());
        assert!(v.get("query_db").is_some());
        assert!(v.get("warnings").is_some());
    }

    #[test]
    fn confirmation_prompt_renders_as_a_dialog() {
        let mut app = App::new();
        app.request_confirm(crate::tui::app::ConfirmAction::Seal);
        let buf = render_app(&app, false);
        let screen: String = (0..24)
            .map(|y| {
                (0..80)
                    .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
                    .collect::<String>()
            })
            .collect();
        assert!(screen.contains("[y/N]"), "{screen}");
        assert!(screen.contains("confirm"), "the dialog is titled");
        // The status line carries only the idle status now.
        let status: String = (0..80)
            .map(|x| buf.cell((x, 22)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        assert!(!status.contains("[y/N]"), "{status}");
    }

    #[test]
    fn running_operation_progress_renders_as_a_dialog() {
        let mut app = App::new();
        app.progress = Some(atrain_core::progress::Progress {
            op: "stage",
            item: "session-01.jsonl".into(),
            done: 1,
            total: Some(2),
        });
        let buf = render_app(&app, false);
        let screen: String = (0..24)
            .map(|y| {
                (0..80)
                    .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
                    .collect::<String>()
            })
            .collect();
        assert!(screen.contains("stage: 1/2 (50%)"), "{screen}");
        assert!(screen.contains("session-01.jsonl"), "{screen}");
        // A progress bar is drawn when the total is known.
        assert!(screen.contains('█') && screen.contains('░'), "{screen}");
        assert!(screen.contains("working"), "the dialog is titled");
        // The status line carries only the idle status now.
        let status: String = (0..80)
            .map(|x| buf.cell((x, 22)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        assert!(!status.contains("stage: 1/2"), "{status}");
    }

    #[test]
    fn progress_line_shows_starting_before_the_first_update() {
        let p = atrain_core::progress::Progress {
            op: "stage",
            item: "starting…".into(),
            done: 0,
            total: None,
        };
        assert_eq!(progress_line(&p, ""), "stage: starting…");
        let p = atrain_core::progress::Progress {
            op: "stage",
            item: "a.jsonl".into(),
            done: 3,
            total: None,
        };
        assert_eq!(progress_line(&p, ""), "stage: 3 — a.jsonl");
    }

    #[test]
    fn toast_renders_as_overlay_card() {
        let mut app = App::new();
        app.show_toast("screen copied to clipboard (wl-copy)");
        let buf = render_app(&app, false);
        let screen: String = (0..24)
            .map(|y| {
                let row: String = (0..80)
                    .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
                    .collect();
                format!("{row}\n")
            })
            .collect();
        assert!(screen.contains("screen copied to clipboard"), "{screen}");
        // Rounded border drawn around the card.
        assert!(screen.contains('╭') && screen.contains('╯'), "{screen}");
        // The toast floats above the status line (row 22).
        let toast_row: String = (0..80)
            .map(|x| buf.cell((x, 20)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        assert!(toast_row.contains("screen copied"), "{toast_row}");
    }

    #[test]
    fn expired_toast_is_not_rendered() {
        let mut app = App::new();
        app.show_toast("zztoastzz");
        app.toast.as_mut().unwrap().expires =
            std::time::Instant::now() - std::time::Duration::from_secs(1);
        let buf = render_app(&app, false);
        let screen: String = (0..24 * 80)
            .map(|i| {
                buf.cell((i % 80, i / 80))
                    .map(|c| c.symbol())
                    .unwrap_or(" ")
            })
            .collect();
        assert!(!screen.contains("zztoastzz"), "{screen}");
    }

    #[test]
    fn wrap_text_breaks_at_word_boundaries() {
        assert_eq!(
            wrap_text("hello world foo", 11),
            vec!["hello ", "world foo"]
        );
        assert_eq!(wrap_text("short", 10), vec!["short"]);
        // Blank lines survive wrapping.
        assert_eq!(wrap_text("", 10), vec![""]);
    }

    #[test]
    fn wrap_text_hard_splits_overlong_words() {
        assert_eq!(wrap_text("abcdefgh", 3), vec!["abc", "def", "gh"]);
        assert_eq!(wrap_text("ab abcdefgh", 3), vec!["ab ", "abc", "def", "gh"]);
    }

    #[test]
    fn drawer_geometry_is_right_aligned_and_clamped() {
        let area = Rect::new(0, 3, 80, 19);
        let r = drawer_rect(area);
        assert_eq!(r.width, 64); // 80% of 80
        assert_eq!(r.right(), 80);
        assert_eq!(r.top(), 3);
        assert_eq!(r.height, 19);
        // Wide terminals cap at 140 columns; tiny ones never exceed the area.
        assert_eq!(drawer_rect(Rect::new(0, 3, 200, 19)).width, 140);
        assert_eq!(drawer_rect(Rect::new(0, 3, 30, 5)).width, 30);
        assert_eq!(drawer_content_width(80), 60);
        // 24-row terminal: 24 - 5 shell rows - 5 drawer chrome = 14 lines.
        assert_eq!(drawer_visible_lines(24), 14);
    }

    /// A detail state with one expanded message (built by hand, no DB).
    fn manual_detail() -> crate::tui::detail::DetailState {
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
        parts.insert(crate::tui::detail::message_key("s0", "m0"), vec![part]);
        let mut expanded = std::collections::HashSet::new();
        expanded.insert("m0".to_string());
        crate::tui::detail::DetailState {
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
            content_scroll: 0,
            panel_focus: 0,
            error: None,
            staged: false,
            fragment: None,
            filter: String::new(),
            filter_inputting: false,
            match_ids: Vec::new(),
        }
    }

    #[test]
    fn drawer_overlays_the_right_side_of_the_body() {
        let mut app = seeded_app();
        app.detail = Some(manual_detail());
        let buf = render_app(&app, false);
        let rows = |x0: u16, x1: u16| -> String {
            (3..22)
                .map(|y| {
                    let row: String = (x0..x1)
                        .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
                        .collect();
                    format!("{row}\n")
                })
                .collect()
        };
        // The drawer (right side, x >= 16 at 80 cols with 80% width) shows session content.
        let right = rows(16, 80);
        assert!(right.contains("drawer session"), "{right}");
        assert!(right.contains("drawer content here"), "{right}");
        // The underlying view stays visible on the left, untouched.
        let left = rows(0, 16);
        assert!(left.contains("Staging"), "{left}");
        assert!(!left.contains("drawer content"), "{left}");
    }

    #[test]
    fn expanded_part_text_wraps_inside_the_drawer() {
        let mut app = seeded_app();
        let mut d = manual_detail();
        // One long line: must wrap onto several lines, not truncate.
        d.parts
            .get_mut(&crate::tui::detail::message_key("s0", "m0"))
            .unwrap()[0]
            .text = Some("word ".repeat(40));
        app.detail = Some(d);
        let buf = render_app(&app, false);
        let right: String = (3..22)
            .map(|y| {
                let row: String = (16..80)
                    .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
                    .collect();
                format!("{row}\n")
            })
            .collect();
        // Content width is 50 (60 - 4 - 6); 200 chars need >= 3 wrapped lines
        // (smaller content panel since message panel is taller).
        let content_lines = right.lines().filter(|l| l.contains("word")).count();
        assert!(content_lines >= 3, "{right}");
        // Part text is no longer truncated with an ellipsis (the drawer's
        // one-line header still may be).
        assert!(
            !right.lines().any(|l| l.contains("word") && l.contains('…')),
            "{right}"
        );
    }

    #[test]
    fn tool_call_parts_show_their_payload() {
        let mut app = seeded_app();
        let mut d = manual_detail();
        // A tool_call part: the drawer must show its args (e.g. the bash
        // command), pretty-printed and wrapped.
        d.parts
            .get_mut(&crate::tui::detail::message_key("s0", "m0"))
            .unwrap()[0] = atrain_core::listing::PartRow {
            id: "p0".into(),
            message_id: "m0".into(),
            session_id: "s0".into(),
            seq: 0,
            kind: "tool_call".into(),
            tool_call_id: None,
            text: None,
            tool_name: Some("bash".into()),
            tool_args_json: Some(r#"{"command":"git status --short"}"#.into()),
            is_error: None,
            chunked: false,
        };
        app.detail = Some(d);
        let buf = render_app(&app, false);
        let right: String = (3..22)
            .map(|y| {
                let row: String = (16..80)
                    .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
                    .collect();
                format!("{row}\n")
            })
            .collect();
        assert!(right.contains("tool_call: bash"), "{right}");
        // The payload is rendered (pretty-printed JSON spans lines).
        assert!(right.contains("\"command\""), "{right}");
        assert!(right.contains("git status --short"), "{right}");
    }

    #[test]
    fn tool_result_parts_show_the_call_they_answer() {
        let mut app = seeded_app();
        let mut d = manual_detail();
        // A tool-result part (text kind + tool_call_id link) with the
        // matching call cached: the drawer names the tool and shows its
        // args (e.g. the bash command).
        d.parts
            .get_mut(&crate::tui::detail::message_key("s0", "m0"))
            .unwrap()[0] = atrain_core::listing::PartRow {
            id: "p0".into(),
            message_id: "m0".into(),
            session_id: "s0".into(),
            seq: 0,
            kind: "text".into(),
            tool_call_id: Some("call_1".into()),
            text: Some("---LOG--- ...".into()),
            tool_name: Some("bash".into()),
            tool_args_json: None,
            is_error: None,
            chunked: false,
        };
        d.tool_calls.insert(
            crate::tui::detail::tool_call_key("s0", "call_1"),
            atrain_core::listing::PartRow {
                id: "call-part".into(),
                message_id: "m-1".into(),
                session_id: "s0".into(),
                seq: 0,
                kind: "tool_call".into(),
                tool_call_id: Some("call_1".into()),
                text: None,
                tool_name: Some("bash".into()),
                tool_args_json: Some(r#"{"command":"git log --oneline"}"#.into()),
                is_error: None,
                chunked: false,
            },
        );
        app.detail = Some(d);
        let buf = render_app(&app, false);
        let right: String = (3..22)
            .map(|y| {
                let row: String = (16..80)
                    .map(|x| buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "))
                    .collect();
                format!("{row}\n")
            })
            .collect();
        assert!(right.contains("tool_result: bash"), "{right}");
        assert!(right.contains("\"command\""), "{right}");
        assert!(right.contains("git log --oneline"), "{right}");
    }

    #[test]
    fn stats_view_renders_source_and_model_rollups() {
        let mut app = seeded_app();
        app.view = View::Stats;
        // Rollups in the shape rollup::by_source/by_model produce:
        // {"sessions": [row…], "messages": [row…]} with key-tagged rows.
        app.stats_snapshot = Some(atrain_core::status::StatsSnapshot {
            shards: 0,
            sessions: 0,
            records: 0,
            uncompressed_bytes: 0,
            compressed_bytes: 0,
            media_bytes: 0,
            compression_ratio: 0.0,
            projected_lfs_bytes: 0,
            rollups: Some(serde_json::json!({
                "by_source": {
                    "sessions": [{ "key": "pi", "sessions": 2, "cost_usd": 0.5 }],
                    "messages": [{ "key": "pi", "messages": 10, "input_tokens": 0,
                                   "output_tokens": 0, "cost_usd": 0.1 }]
                },
                "by_model": {
                    "sessions": [
                        { "key": "model-a", "sessions": 1, "cost_usd": 0.2 },
                        { "key": "model-b", "sessions": 1, "cost_usd": 0.3 }
                    ],
                    "messages": [
                        { "key": "model-a", "messages": 6, "input_tokens": 0,
                          "output_tokens": 0, "cost_usd": 0.05 },
                        { "key": "model-b", "messages": 4, "input_tokens": 0,
                          "output_tokens": 0, "cost_usd": 0.04 }
                    ]
                },
                "tool_usage": [],
                "sessions_by_day": []
            })),
        });
        // Wide terminal so the half-card rows are not clipped.
        let backend = TestBackend::new(160, 24);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &app, false)).unwrap();
        let buf = terminal.backend().buffer().clone();
        let body = rows_text(&buf, 3..22);
        assert!(body.contains("by source:"), "{body}");
        assert!(body.contains("by committer"), "{body}");
        // Source rows merge the sessions/messages lists per key.
        assert!(body.contains("pi: 2 session(s), 10 message(s)"), "{body}");
        assert!(body.contains("by model:"), "{body}");
        // Model rows merge counts and cost across both lists.
        assert!(
            body.contains("model-a: 1 session(s), 6 message(s), $0.25"),
            "{body}"
        );
        assert!(
            body.contains("model-b: 1 session(s), 4 message(s), $0.34"),
            "{body}"
        );
        // Regression: the old renderer walked the top-level object and
        // printed zero rows for the literal "sessions"/"messages" keys.
        assert!(!body.contains("sessions: 0 session(s)"), "{body}");
    }

    #[test]
    fn sessions_render_one_card_per_row_and_scroll_with_selection() {
        // 80x24 body height = 19; toolbar 3 + 3 cards of 5 = 18 fits,
        // the 4th card scrolls in when the selection moves down.
        let fit = sessions_cards_fit(19 - SESSION_TOOLBAR_H);
        assert_eq!(fit, 3);
        assert_eq!(card_scroll(0, fit), 0);
        assert_eq!(card_scroll(2, fit), 0);
        assert_eq!(card_scroll(3, fit), 1);
        assert_eq!(card_scroll(5, fit), 3);
    }

    #[test]
    fn dashboard_sections_match_mouse_geometry() {
        let ops = crate::tui::actions::ACTIONS.len();
        let st = MaintenanceState::default();
        // A tall body: everything but the doctor (absent) and media fits.
        let s = dashboard_sections(&st, ops, 39);
        assert_eq!(s.stat1, 5);
        assert_eq!(s.stat2, 5);
        assert_eq!(s.seal, 3);
        assert_eq!(s.ops, ops as u16 + 2);
        assert_eq!(s.ops_top(), 13, "stats + seal precede the ops card");
        assert_eq!(s.doctor, 0);
        assert_eq!(s.repo, 3);

        // A tiny body runs out of rows: nothing is half-drawn, and the
        // sections that do not fit are simply absent.
        let s = dashboard_sections(&st, ops, 19);
        assert_eq!(s.stat1 + s.stat2 + s.seal, 13);
        assert_eq!(s.ops, 0, "the ops card cannot fit in the last 6 rows");
        assert_eq!(s.repo, 0);

        // A doctor report takes exactly what it needs when there is room.
        let st = MaintenanceState {
            doctor: Some(atrain_core::doctor::DoctorReport {
                ok: true,
                checks: vec![],
                warnings: vec![],
                shards: None,
            }),
            ..Default::default()
        };
        let s = dashboard_sections(&st, ops, 39);
        assert_eq!(s.doctor, 2, "header + footer, no checks to list");
        assert_eq!(
            s.ops_top(),
            13 + s.doctor,
            "the doctor card sits between the seal trigger and the operations"
        );
        assert!(s.repo > 0, "the leftover rows go to the trailing cards");
    }

    #[test]
    fn clickable_labels_split_and_style_the_words() {
        // The rendered text is byte-for-byte the input, so the mouse
        // hit-test — which searches the plain string — stays in sync.
        let spans = clickable_spans(
            "a help b refresh",
            &["help", "refresh"],
            Style::default(),
            Style::default().cyan(),
        );
        let text: String = spans.iter().map(|s| s.content.to_string()).collect();
        assert_eq!(text, "a help b refresh");
        assert_eq!(spans.len(), 4);
        assert!(spans[0].style.fg.is_none(), "plain text must not be styled");
        assert_eq!(spans[1].content, "help");
        assert!(spans[1].style.fg.is_some(), "the label must be coloured");
        assert_eq!(spans[3].content, "refresh");
        assert!(spans[3].style.fg.is_some());

        // The message card title keeps the exact label text for the
        // hit-test and marks [p]/[n] as clickable.
        let title = message_card_title(60, 0, false);
        let text: String = title.spans.iter().map(|s| s.content.to_string()).collect();
        assert_eq!(text, message_card_label(60, 0));
        assert_eq!(title.spans[1].content, "[p]");
        assert!(
            title.spans[1]
                .style
                .add_modifier
                .contains(Modifier::UNDERLINED),
            "[p] must be underlined"
        );

        // Mono mode keeps the underline (a text attribute) and drops the
        // colour.
        let mono = message_card_title(60, 0, true);
        assert!(
            mono.spans[1]
                .style
                .add_modifier
                .contains(Modifier::UNDERLINED)
        );
        assert!(mono.spans[1].style.fg.is_none());
    }
}
