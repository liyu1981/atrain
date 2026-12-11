#![allow(dead_code)]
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

use crate::tui::app::{App, View};
use crate::tui::keys::KEY_HELP;
use crate::tui::util::{now_hhmm, truncate};

/// Frame rows owned by the shell (title, tab bar, separator, …, status,
/// hints). Mouse hit-testing uses the same constants as `draw`.
pub const TAB_ROW: u16 = 1;
pub const BODY_TOP: u16 = 3;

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

    // Body: help overlay wins. It is a full-frame modal so the (long) key
    // table is never clipped by the shell rows.
    if app.help_open {
        render_help(frame, frame.area(), no_color);
    } else {
        render_body(frame, chunks[3], app, no_color);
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
        chunks[4],
    );

    // Key hints.
    let hints = if no_color {
        Line::from(" ? help · Tab or 1-6 views · r refresh · q quit · mouse: click + wheel ")
    } else {
        Line::from(
            " ? help · Tab or 1-6 views · r refresh · q quit · mouse: click + wheel ".dim(),
        )
    };
    frame.render_widget(Paragraph::new(hints), chunks[5]);
}

/// Render the tab bar from `tab_layout`, so click hit-testing and drawing
/// always agree. Each tab shows its number trigger (e.g. ` 2 Sessions `).
fn render_tabs(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    let layout = tab_layout(area.width);
    let active = crate::tui::app::tab_of(app.view);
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

fn render_body(frame: &mut Frame, area: Rect, app: &App, no_color: bool) {
    let mut lines = match app.view {
        View::Dashboard => dashboard_lines(app, area),
        View::Sessions => sessions_lines(app, area),
        View::Detail => detail_lines(app, area),
        View::Search => search_lines(app, area),
        View::Actions => actions_lines(app, area),
        View::Stats => stats_lines(app, area),
        View::Maintenance => maintenance_lines(app, area),
    };
    let style = if no_color {
        Style::default()
    } else {
        Style::default().fg(Color::Gray)
    };
    if app.repo.is_none() {
        lines.push(Line::from(""));
        lines.push(Line::from(
            "Run `atrain init` first, or start with --repo <path>.",
        ));
    }
    frame.render_widget(Paragraph::new(lines).style(style), area);
}

fn placeholder(text: &str) -> Line<'static> {
    Line::from(text.to_string())
}

/// Maintenance body (P5-8): doctor checks, media/LFS state, op list.
fn maintenance_lines(app: &App, area: Rect) -> Vec<Line<'static>> {
    let w = area.width as usize;
    let mut out = Vec::new();
    let st = &app.maintenance;
    if let Some(report) = &st.doctor {
        out.push(Line::from(format!(
            "doctor: {}",
            if report.ok {
                "all checks passed"
            } else {
                "CHECKS FAILED"
            }
        )));
        for c in report.checks.iter().take(8) {
            out.push(Line::from(crate::tui::util::truncate(
                &format!(
                    "  [{}] {}: {}",
                    if c.ok { "ok" } else { "FAIL" },
                    c.name,
                    c.detail
                ),
                w,
            )));
        }
        for warn in report.warnings.iter().take(3) {
            out.push(Line::from(crate::tui::util::truncate(
                &format!("  ! {warn}"),
                w,
            )));
        }
    }
    if let Some(m) = &st.media {
        out.push(Line::from(format!(
            " media: {} on disk, {} index entries; git-lfs: {} (tracking: {})",
            crate::tui::util::human_bytes(m.media_dir_bytes),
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
        )));
    }
    out.push(Line::from(""));
    out.push(Line::from("operations (Enter asks y/N — nothing pushes):"));
    for (i, (label, _)) in crate::tui::maintenance::OPS.iter().enumerate() {
        let marker = if i == st.selected { "▸ " } else { "  " };
        out.push(Line::from(crate::tui::util::truncate(
            &format!("{marker}{i}. {label}"),
            w,
        )));
    }
    if let Some(r) = &st.last_result {
        out.push(Line::from(""));
        out.push(Line::from(crate::tui::util::truncate(
            &format!(" last: {r}"),
            w,
        )));
    }
    out
}

/// Stats & budget body (P5-7): rollups, compression ratio, projected LFS
/// growth — same numbers as `atrain stats --json`.
fn stats_lines(app: &App, area: Rect) -> Vec<Line<'static>> {
    let w = area.width as usize;
    let mut out = Vec::new();
    let Some(snap) = &app.stats_snapshot else {
        out.push(placeholder("no stats — open a repo first"));
        return out;
    };
    out.push(Line::from(format!(
        " {} shard(s), {} session(s), {} record(s)",
        snap.shards, snap.sessions, snap.records
    )));
    out.push(Line::from(format!(
        " storage: {} uncompressed / {} compressed ({:.1}%) / {} media",
        crate::tui::util::human_bytes(snap.uncompressed_bytes),
        crate::tui::util::human_bytes(snap.compressed_bytes),
        snap.compression_ratio * 100.0,
        crate::tui::util::human_bytes(snap.media_bytes),
    )));
    out.push(Line::from(format!(
        " projected LFS growth if staging sealed now: {}",
        crate::tui::util::human_bytes(snap.projected_lfs_bytes)
    )));
    let Some(rollups) = &snap.rollups else {
        out.push(Line::from(""));
        out.push(Line::from(
            " query db not materialized — rollups unavailable",
        ));
        return out;
    };
    out.push(Line::from(""));
    out.push(Line::from(" by source:"));
    if let Some(obj) = rollups["by_source"].as_object() {
        for (k, v) in obj {
            out.push(Line::from(format!(
                "   {k}: {} session(s), {} message(s)",
                v["sessions"].as_u64().unwrap_or(0),
                v["messages"].as_u64().unwrap_or(0),
            )));
        }
    }
    out.push(Line::from(" by model:"));
    if let Some(arr) = rollups["by_model"].as_array() {
        for row in arr.iter().take(5) {
            out.push(Line::from(crate::tui::util::truncate(
                &format!(
                    "   {}: {} session(s), {} message(s), ${:.2}",
                    row["key"].as_str().unwrap_or("?"),
                    row["sessions"].as_u64().unwrap_or(0),
                    row["messages"].as_u64().unwrap_or(0),
                    row["cost_usd"].as_f64().unwrap_or(0.0),
                ),
                w,
            )));
        }
    }
    out.push(Line::from(" tool usage:"));
    if let Some(arr) = rollups["tool_usage"].as_array() {
        for t in arr.iter().take(5) {
            out.push(Line::from(format!(
                "   {}: {} call(s), {} error(s)",
                t["tool"].as_str().unwrap_or("?"),
                t["calls"].as_u64().unwrap_or(0),
                t["errors"].as_u64().unwrap_or(0),
            )));
        }
    }
    out.push(Line::from(""));
    out.push(Line::from(" sessions by day (latest 5):"));
    if let Some(arr) = rollups["sessions_by_day"].as_array() {
        for row in arr.iter().rev().take(5) {
            out.push(Line::from(format!(
                "   {}: {} session(s), {} message(s)",
                row["key"].as_str().unwrap_or("?"),
                row["sessions"].as_u64().unwrap_or(0),
                row["messages"].as_u64().unwrap_or(0),
            )));
        }
    }
    out
}

/// Actions body (P5-6): staged/sealed byte counts, action list, results.
fn actions_lines(app: &App, area: Rect) -> Vec<Line<'static>> {
    let w = area.width as usize;
    let mut out = Vec::new();
    if let Some(snap) = &app.status_snapshot {
        out.push(Line::from(format!(
            " staging: {} session(s), {} bytes ({} records)",
            snap.staging.sessions, snap.staging.bytes, snap.staging.records
        )));
        out.push(Line::from(format!(
            " sealed:  {} shard(s), {} bytes; catalog: {} session(s)",
            snap.shards_indexed, snap.shard_dir_bytes, snap.session_catalog_entries
        )));
        out.push(Line::from(""));
    } else {
        out.push(placeholder("no repo open"));
        return out;
    }
    out.push(Line::from(
        "operations (Enter runs; every one asks y/N — nothing pushes):",
    ));
    for (i, (label, _)) in crate::tui::actions::ACTIONS.iter().enumerate() {
        let marker = if i == app.actions.selected {
            "▸ "
        } else {
            "  "
        };
        out.push(Line::from(crate::tui::util::truncate(
            &format!("{marker}{i}. {label}"),
            w,
        )));
    }
    out.push(Line::from(""));
    if let Some(r) = &app.actions.last_result {
        out.push(Line::from(format!(" last: {r}")));
    }
    out
}

/// Search body (P5-5): query line, hit list with snippets, page indicator.
fn search_lines(app: &App, area: Rect) -> Vec<Line<'static>> {
    let st = &app.search;
    let w = area.width as usize;
    let mut out = Vec::new();
    if let Some(err) = &st.error {
        out.push(Line::from(format!(" query error: {err}")));
        return out;
    }
    let mark = if st.inputting { "▏" } else { "" };
    out.push(Line::from(format!(
        " query: {}{mark}  (/ edit · Enter run · n/p pages · Enter-on-hit opens)",
        st.query
    )));
    out.push(Line::from(format!(
        " {} hit(s), page {} [n/p]",
        st.total,
        st.offset / crate::tui::search::PAGE + 1
    )));
    if st.hits.is_empty() {
        out.push(Line::from(""));
        out.push(Line::from(
            "   (no hits — type a query and press Enter; \"*\" matches all)",
        ));
        return out;
    }
    for (i, hit) in st.hits.iter().enumerate() {
        let marker = if i == st.selected { "▸ " } else { "  " };
        let head = format!(
            "{marker}{} [{}] {}{}",
            hit.session_title.as_deref().unwrap_or(&hit.session_id),
            hit.source_kind.as_deref().unwrap_or("?"),
            hit.kind,
            hit.tool_name
                .as_ref()
                .map(|t| format!(":{t}"))
                .unwrap_or_default()
        );
        out.push(Line::from(crate::tui::util::truncate(&head, w)));
        for seg in hit.snippet.lines().take(2) {
            out.push(Line::from(crate::tui::util::truncate(
                &format!("    {seg}"),
                w,
            )));
        }
    }
    out
}

/// Session detail body (P5-4): virtualized message timeline with
/// collapsible parts and a canonical inspector pane.
fn detail_lines(app: &App, area: Rect) -> Vec<Line<'static>> {
    let w = area.width as usize;
    let mut out = Vec::new();
    let Some(d) = &app.detail else {
        out.push(placeholder("no session open"));
        return out;
    };
    if let Some(err) = &d.error {
        out.push(Line::from(format!(" error: {err}")));
        return out;
    }
    out.push(Line::from(crate::tui::util::truncate(
        &format!(
            " {}  [{}]  messages {}/{}  page {} [n/p]  space expand · c canonical · Esc back",
            d.title.as_deref().unwrap_or(&d.session_id),
            d.session_id,
            d.offset + 1,
            d.total,
            (d.offset / crate::tui::detail::PAGE) + 1,
        ),
        w,
    )));
    if let Some(c) = &d.canonical {
        out.push(Line::from(" ── canonical inspector ──"));
        for line in c.lines().take(area.height.saturating_sub(3) as usize) {
            out.push(Line::from(crate::tui::util::truncate(line, w)));
        }
        return out;
    }
    for (i, m) in d.messages.iter().enumerate() {
        let marker = if i == d.selected { "▸ " } else { "  " };
        let expanded = d.expanded.contains(&m.id);
        let tok = match (m.input_tokens, m.output_tokens) {
            (Some(a), Some(b)) => format!(" [{a}→{b}]"),
            (Some(a), None) => format!(" [{a}]"),
            _ => String::new(),
        };
        out.push(Line::from(crate::tui::util::truncate(
            &format!(
                "{marker}#{} {}{} {}",
                m.seq,
                m.role,
                tok,
                crate::tui::util::fmt_ts(m.timestamp)
            ),
            w,
        )));
        if expanded {
            if let Some(parts) = d.cached_parts(i) {
                for p in parts {
                    let head = match p.kind.as_str() {
                        "tool_call" => format!(
                            "    ⚙ {}({})",
                            p.tool_name.as_deref().unwrap_or("?"),
                            p.tool_args_json.as_deref().unwrap_or("")
                        ),
                        "tool_result" => "    ⮐ result".to_string(),
                        _ => "    ✎".to_string(),
                    };
                    out.push(Line::from(crate::tui::util::truncate(&head, w)));
                    if let Some(t) = &p.text {
                        for (n, chunk) in t.lines().enumerate() {
                            if n >= 4 {
                                out.push(Line::from("      … more".to_string()));
                                break;
                            }
                            out.push(Line::from(crate::tui::util::truncate(
                                &format!("      {chunk}"),
                                w,
                            )));
                        }
                    }
                    if p.chunked {
                        out.push(Line::from(
                            "      (payload chunked; use export to see the full text)",
                        ));
                    }
                }
            } else {
                out.push(Line::from("    (loading parts…)"));
            }
        }
    }
    out
}

/// Sessions list body (P5-3): filter line, header, rows, page indicator.
fn sessions_lines(app: &App, area: Rect) -> Vec<Line<'static>> {
    let st = &app.sessions;
    let w = area.width as usize;
    let mut out = Vec::new();
    if let Some(err) = &st.error {
        out.push(Line::from(format!(" query error: {err}")));
        return out;
    }
    let src = match st.source_cycle {
        0 => "all".to_string(),
        i => vec!["pi", "pig", "opencode"][(i - 1) % 3].to_string(),
    };
    let input_mark = if st.inputting { " (editing)" } else { "" };
    out.push(Line::from(format!(
        " source: {src} [c]  sort: {:?} [o]  filter: {:?}{input_mark} [/]  page {} of {} [n/p]",
        st.sort,
        st.input,
        st.offset / crate::tui::sessions::PAGE_SIZE as u64 + 1,
        (st.total as usize)
            .div_ceil(crate::tui::sessions::PAGE_SIZE)
            .max(1),
    )));
    out.push(Line::from(crate::tui::util::truncate(
        &format!(
            " {:<14} {:<6} {:<38} {:>5} {:>10}  started",
            "session", "src", "title", "msgs", "cost"
        ),
        w,
    )));
    let visible = st.visible();
    if visible.is_empty() {
        out.push(Line::from("   (no sessions match)"));
        return out;
    }
    for (i, row) in visible.iter().enumerate() {
        let marker = if i == st.selected { "▸ " } else { "  " };
        let line = format!(
            "{marker}{:<14} {:<6} {:<38} {:>5} {:>10}  {}",
            crate::tui::util::truncate(&row.session_id, 14),
            row.source_kind,
            crate::tui::util::truncate(row.title.as_deref().unwrap_or("-"), 38),
            row.message_count,
            row.cost_usd.as_deref().unwrap_or("-"),
            crate::tui::util::fmt_ts(row.started_at),
        );
        out.push(Line::from(crate::tui::util::truncate(&line, w)));
    }
    out
}

/// Dashboard body (P5-2): staging/query sizes, counts, seal trigger,
/// source health, warnings — the same numbers as `atrain status --json`.
fn dashboard_lines(app: &App, area: Rect) -> Vec<Line<'static>> {
    let w = area.width as usize;
    let mut out = Vec::new();
    let Some(snap) = &app.status_snapshot else {
        out.push(placeholder(
            "no repo open — pass --repo <path> or run `atrain init`.",
        ));
        return out;
    };
    out.push(Line::from(format!(
        " repo: {}",
        crate::tui::util::truncate(&snap.repo, w.saturating_sub(1))
    )));
    out.push(Line::from(""));
    out.push(Line::from(format!(
        " staging: {} session(s), {} record(s), {} bytes",
        snap.staging.sessions, snap.staging.records, snap.staging.bytes
    )));
    let pct = if snap.seal_trigger_bytes > 0 {
        (snap.staging.bytes as f64 / snap.seal_trigger_bytes as f64 * 100.0).min(999.9)
    } else {
        0.0
    };
    out.push(Line::from(format!(
        " seal trigger: {} / {} bytes ({pct:.1}%){}",
        snap.staging.bytes,
        snap.seal_trigger_bytes,
        if snap.staging.sessions > 0 && snap.staging.bytes >= snap.seal_trigger_bytes {
            "  — READY TO SEAL"
        } else {
            ""
        }
    )));
    out.push(Line::from(format!(
        " shards: {} indexed, {} bytes in shard dir",
        snap.shards_indexed, snap.shard_dir_bytes
    )));
    out.push(Line::from(format!(
        " session catalog: {} entries",
        snap.session_catalog_entries
    )));
    match &snap.query_db {
        Some(q) => out.push(Line::from(format!(
            " query db: {} shard(s), {} session(s), {} message(s), {} part(s)",
            q.shards, q.sessions, q.messages, q.parts
        ))),
        None => out.push(Line::from(
            " query db: not materialized (open Sessions/Search or press rebuild in Maintenance)",
        )),
    }
    // Source health / errors.
    out.push(Line::from(""));
    if app.errors.is_empty() && snap.warnings.is_empty() {
        out.push(Line::from(" health: ok"));
    }
    for e in &app.errors {
        out.push(Line::from(format!(" ERROR {e}")));
    }
    for warn in &snap.warnings {
        out.push(Line::from(format!(" ! {warn}")));
    }
    out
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
    lines.push(Line::from("press any of ? h Esc to close"));
    frame.render_widget(
        Paragraph::new(lines).block(Block::default().borders(Borders::ALL).title(" help ")),
        area,
    );
}

// Note: render_help is called with the full frame area (modal).

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, buffer::Buffer};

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
        assert!(tabs.contains("3 Search"), "{tabs}");
        assert!(tabs.contains("4 Actions"), "{tabs}");
        assert!(tabs.contains("5 Stats"), "{tabs}");
        assert!(tabs.contains("6 Maintenance"), "{tabs}");
        // Hit-testing agrees with the drawn spans.
        assert_eq!(tab_at(80, 1), Some(View::Dashboard));
        assert_eq!(tab_at(80, 15), Some(View::Sessions));
        assert_eq!(tab_at(80, 31), Some(View::Search));
    }

    #[test]
    fn no_color_mode_renders() {
        let app = App::new();
        let buf = render_app(&app, true);
        assert_eq!(buf.area().width, 80);
    }

    #[test]
    fn dashboard_shows_snapshot_numbers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("atrain.toml"), "manifest_version = 1\n").unwrap();
        let mut app = App::new();
        app.open_repo(dir.path().to_path_buf());
        app.view = View::Dashboard;
        let buf = render_app(&app, false);
        let body = rows_text(&buf, 2..22);
        assert!(body.contains("staging: 0 session(s)"), "{body}");
        assert!(body.contains("shards: 0 indexed"));
        assert!(body.contains("query db: not materialized"));
        assert!(body.contains("health: ok"));
    }

    #[test]
    fn dashboard_matches_cli_status_json() {
        // The core snapshot IS the CLI's status output; verify they share
        // the same shape by round-tripping through serde.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("atrain.toml"), "manifest_version = 1\n").unwrap();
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
    fn status_line_shows_confirmation_prompt() {
        let mut app = App::new();
        app.request_confirm(crate::tui::app::ConfirmAction::Seal);
        let buf = render_app(&app, false);
        let status: String = (0..80)
            .map(|x| buf.cell((x, 22)).map(|c| c.symbol()).unwrap_or(" "))
            .collect();
        assert!(status.contains("[y/N]"));
    }
}
