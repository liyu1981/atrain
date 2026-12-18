//! Mouse support: click tab-bar tabs to switch views, click list rows to
//! open/select entries, and use the wheel to move the current selection.
//!
//! Hit-testing mirrors `render::draw`: the tab bar lives on `TAB_ROW` and
//! the view body starts at `BODY_TOP`. Row offsets below are kept in sync
//! with the corresponding `*_lines` render functions.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use crate::tui::app::{App, View};
use crate::tui::detail::Panel;
use crate::tui::render::{
    BODY_TOP, DRAWER_HEADER_H, DRAWER_MSG_PANEL_H, HINT_LINE, SESSION_CARD_H, SESSION_TOOLBAR_H,
    SHELL_ROWS, TAB_ROW, card_scroll, dashboard_sections, drawer_content_width, drawer_header_line,
    drawer_rect, message_card_label, sessions_cards_fit, tab_at,
};
use crate::tui::util::column_at;

/// Handle one mouse event. Returns false when the app should quit.
pub fn on_mouse(app: &mut App, mouse: MouseEvent) -> bool {
    // Confirmation prompts, the picker dialog, the help overlay, and a
    // running operation own the keyboard; ignore the mouse while any of
    // them is active.
    if app.confirm.is_some() || app.picker.is_some() || app.help_open || app.running.is_some() {
        return !app.quit;
    }
    // The operation-result dialog is modal for the mouse too: any event
    // closes it.
    if app.action_result.is_some() {
        app.action_result = None;
        return !app.quit;
    }
    // The bottom hint line is always clickable — it sits below the body,
    // so it never overlaps the drawer, and its words promise actions.
    if mouse.kind == MouseEventKind::Down(MouseButton::Left)
        && hint_click(app, mouse.column, mouse.row)
    {
        return !app.quit;
    }
    // The session drawer overlays the view and owns the mouse while open:
    // the wheel scrolls the panel under the cursor, a click focuses the
    // panel under the cursor (Esc closes the drawer).
    if app.detail.is_some() {
        match mouse.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let dir = if matches!(mouse.kind, MouseEventKind::ScrollDown) {
                    1
                } else {
                    -1
                };
                let panel = drawer_panel_at(app, mouse.column, mouse.row);
                if let Some(d) = app.detail.as_mut() {
                    match panel {
                        // Wheel over the message list moves the selection,
                        // exactly like j/k.
                        Some(Panel::Messages) => {
                            d.move_panel(Panel::Messages, dir, usize::MAX);
                        }
                        // Wheel over the content panel (or anywhere else in
                        // the drawer, e.g. the header or outside a tiny
                        // terminal) scrolls the content.
                        _ => {
                            d.content_scroll = if dir > 0 {
                                d.content_scroll.saturating_add(3)
                            } else {
                                d.content_scroll.saturating_sub(3)
                            };
                        }
                    }
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // Clickable labels inside the drawer: the pager in the
                // message card title, `close` in the header.
                if pager_click(app, mouse.column, mouse.row)
                    || header_close_click(app, mouse.column, mouse.row)
                {
                    return !app.quit;
                }
                // Left of the drawer the view underneath is still visible:
                // picking another session there swaps the drawer to it (a
                // tab click switches views, which closes the drawer).
                let inside = drawer_area(app).is_some_and(|r| {
                    r.x <= mouse.column
                        && mouse.column < r.right()
                        && r.y <= mouse.row
                        && mouse.row < r.bottom()
                });
                if !inside {
                    click(app, mouse.column, mouse.row);
                    return !app.quit;
                }
                // Clicking a drawer panel focuses it.
                if let (Some(panel), Some(d)) = (
                    drawer_panel_at(app, mouse.column, mouse.row),
                    app.detail.as_mut(),
                ) {
                    d.set_panel(panel);
                }
            }
            _ => {}
        }
        return !app.quit;
    }
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => click(app, mouse.column, mouse.row),
        // Wheel moves the selection exactly like the up/down keys, so every
        // view gets consistent behavior (and views without a selection,
        // like the dashboard, simply ignore it).
        MouseEventKind::ScrollUp => press(app, KeyCode::Up),
        MouseEventKind::ScrollDown => press(app, KeyCode::Down),
        _ => {}
    }
    !app.quit
}

fn press(app: &mut App, code: KeyCode) {
    let _ = app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// Click on `help`, `refresh` or `quit` in the bottom hint line. Returns
/// true when the click was consumed.
fn hint_click(app: &mut App, x: u16, y: u16) -> bool {
    // The hint line is the last row of the six-chunk shell layout.
    if y != app.term_height.saturating_sub(1) {
        return false;
    }
    let hit = |word: &str| {
        HINT_LINE.find(word).is_some_and(|i| {
            // Byte offset → column: `·` is two bytes but one cell.
            let start = column_at(HINT_LINE, i) as u16;
            (start..start + word.chars().count() as u16).contains(&x)
        })
    };
    if hit("help") {
        app.help_open = true;
    } else if hit("refresh") {
        app.refresh();
    } else if hit("quit") {
        app.quit = true;
    } else {
        return false;
    }
    true
}

/// Clicks in the sessions toolbar: `[p]`/`[n]` page like the keys, and the
/// filter words (`source:`, `committer:`, `sort:`) open the modal value
/// picker. Returns true when the click was consumed.
fn toolbar_click(app: &mut App, x: u16, y: u16) -> bool {
    if app.view != View::Sessions || y != BODY_TOP + 1 {
        return false;
    }
    let line = crate::tui::render::sessions_toolbar_line(app);
    let hit = |word: &str| {
        line.find(word).is_some_and(|i| {
            let start = column_at(&line, i) as u16;
            (start..start + word.chars().count() as u16).contains(&x)
        })
    };
    if hit("[p]") {
        app.sessions.prev_page();
        app.reload_sessions();
    } else if hit("[n]") {
        app.sessions.next_page();
        app.reload_sessions();
    } else if hit("source:") {
        app.open_picker(crate::tui::app::PickerField::Source);
    } else if hit("committer:") {
        app.open_picker(crate::tui::app::PickerField::Committer);
    } else if hit("sort:") {
        app.open_picker(crate::tui::app::PickerField::Sort);
    } else {
        return false;
    }
    true
}

/// Click on `[p]` or `[n]` in the message card's title: page the drawer
/// exactly like the keys. Returns true when the click was consumed.
fn pager_click(app: &mut App, x: u16, y: u16) -> bool {
    let Some((total, offset)) = app.detail.as_ref().map(|d| (d.total, d.offset)) else {
        return false;
    };
    // The message card's top border row is the first row after the header.
    let Some(rect) = drawer_area(app) else {
        return false;
    };
    let title_row = rect.y + DRAWER_HEADER_H;
    if y != title_row || x < rect.x || x >= rect.right() {
        return false;
    }
    // The title text starts one cell past the top-left corner, plus the
    // space `card()` puts around titles.
    let label = message_card_label(total, offset);
    let base = rect.x + 2;
    let hit = |needle: &str| {
        label.find(needle).is_some_and(|i| {
            let start = base + column_at(&label, i) as u16;
            (start..start + needle.chars().count() as u16).contains(&x)
        })
    };
    if hit("[p]") {
        press(app, KeyCode::Char('p'));
        true
    } else if hit("[n]") {
        press(app, KeyCode::Char('n'));
        true
    } else {
        false
    }
}

/// The open drawer's rectangle, using the same geometry as
/// `render::render_detail`. `None` when no drawer is open.
fn drawer_area(app: &App) -> Option<Rect> {
    app.detail.as_ref()?;
    let body = Rect::new(
        0,
        BODY_TOP,
        app.term_width,
        app.term_height.saturating_sub(SHELL_ROWS),
    );
    Some(drawer_rect(body))
}

/// Which drawer panel (if any) contains the terminal cell `(col, row)`.
/// Mirrors the drawer layout in `render::render_detail` (header card, then
/// the message-list panel, then the content panel). The drawer header and
/// positions outside the drawer return `None`.
fn drawer_panel_at(app: &App, col: u16, row: u16) -> Option<Panel> {
    let rect = drawer_area(app)?;
    if col < rect.x || row < rect.y || row >= rect.bottom() {
        return None;
    }
    if row < rect.y + DRAWER_HEADER_H {
        return None; // header card: not scrollable
    }
    if row < rect.y + DRAWER_HEADER_H + DRAWER_MSG_PANEL_H {
        Some(Panel::Messages)
    } else {
        Some(Panel::Content)
    }
}

/// Click on `close` in the drawer header: closes it, exactly like Esc.
fn header_close_click(app: &mut App, x: u16, y: u16) -> bool {
    let Some((session_id, staged, total)) = app
        .detail
        .as_ref()
        .map(|d| (d.session_id.clone(), d.staged, d.total))
    else {
        return false;
    };
    let Some(rect) = drawer_area(app) else {
        return false;
    };
    // The header card's single content row, between its two borders.
    if y != rect.y + 1 || x < rect.x || x >= rect.right() {
        return false;
    }
    let head = drawer_header_line(
        &session_id,
        staged,
        total,
        drawer_content_width(app.term_width),
    );
    let Some(i) = head.find("close") else {
        return false; // truncated away: not visible, not clickable
    };
    // One cell of border + the card's horizontal padding, then the word —
    // in columns, not bytes (`·` before `close` is seven cells of drift).
    let start = rect.x + 2 + column_at(&head, i) as u16;
    if (start..start + "close".chars().count() as u16).contains(&x) {
        app.detail = None;
        true
    } else {
        false
    }
}

fn click(app: &mut App, x: u16, y: u16) {
    if y == TAB_ROW {
        if let Some(view) = tab_at(app.term_width, x) {
            app.goto(view);
        }
        return;
    }
    if y < BODY_TOP {
        return;
    }
    // While a filter/query input is active, body clicks would be surprising;
    // leave interaction to the keyboard.
    let typing = match app.view {
        View::Sessions => app.sessions.inputting,
        View::Search => app.search.inputting,
        _ => false,
    };
    if typing {
        return;
    }
    if toolbar_click(app, x, y) {
        return;
    }
    let row = y - BODY_TOP;
    match app.view {
        View::Sessions => click_session_row(app, row),
        View::Dashboard => click_dashboard_op(app, row),
        _ => {}
    }
}

/// Sessions body: [toolbar card, card list]. A click selects the card
/// under the cursor and opens its detail, like Enter does. The list
/// scrolls with the selection, so the window offset comes from the same
/// geometry helper the renderer uses.
fn click_session_row(app: &mut App, row: u16) {
    if app.sessions.error.is_some() {
        return;
    }
    if row < SESSION_TOOLBAR_H {
        return;
    }
    let body_h = app.term_height.saturating_sub(SHELL_ROWS);
    let fit = sessions_cards_fit(body_h.saturating_sub(SESSION_TOOLBAR_H));
    if fit == 0 {
        return;
    }
    let scroll = card_scroll(app.sessions.selected, fit);
    let in_window = (row - SESSION_TOOLBAR_H) / SESSION_CARD_H;
    if in_window as usize >= fit {
        return;
    }
    let idx = scroll + in_window as usize;
    if idx >= app.sessions.visible().len() {
        return;
    }
    app.sessions.selected = idx;
    if let Some(r) = app.sessions.selected_session().cloned() {
        app.open_detail(&r.session_id, r.title, r.staged);
    }
}

/// Click an operation in the dashboard's operations card: select it and
/// ask for confirmation, exactly like Enter does. The card position comes
/// from the same layout helper the renderer uses.
fn click_dashboard_op(app: &mut App, row: u16) {
    if app.status_snapshot.is_none() {
        return;
    }
    let body_h = app.term_height.saturating_sub(SHELL_ROWS);
    let sections = dashboard_sections(&app.maintenance, crate::tui::actions::ACTIONS.len(), body_h);
    let top = sections.ops_top();
    // Card border, then one row per operation, then the bottom border.
    if sections.ops == 0 || row < top + 1 || row >= top + sections.ops - 1 {
        return;
    }
    let idx = (row - (top + 1)) as usize;
    if idx >= crate::tui::actions::ACTIONS.len() {
        return;
    }
    app.actions.selected = idx;
    let (_, action) = app.actions.selected_action();
    app.request_confirm(action);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::ConfirmAction;
    use crossterm::event::MouseEvent;

    fn mouse(kind: MouseEventKind, x: u16, y: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn toolbar_click_pages_and_opens_pickers() {
        let mut app = App::new();
        app.view = View::Sessions;
        app.sessions.total = 40;
        let cols = {
            let line = crate::tui::render::sessions_toolbar_line(&app);
            let col = |word: &str| -> u16 {
                let i = line.find(word).expect(word);
                column_at(&line, i) as u16
            };
            (col("[n]"), col("[p]"), col("source:"), col("sort:"))
        };
        let (c_n, c_p, c_src, c_sort) = cols;
        let click = |app: &mut App, x: u16| {
            on_mouse(
                app,
                mouse(MouseEventKind::Down(MouseButton::Left), x, BODY_TOP + 1),
            )
        };
        // `[n]`/`[p]` page exactly like the keys.
        click(&mut app, c_n);
        assert_eq!(app.sessions.offset, 20);
        click(&mut app, c_p);
        assert_eq!(app.sessions.offset, 0);
        // The filter words open the modal picker; Enter applies the selection.
        click(&mut app, c_src);
        assert_eq!(app.picker.as_ref().unwrap().title, "source");
        app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.picker.is_none());
        assert_eq!(app.sessions.source_cycle, 1);
        // The sort picker opens too; Enter on the first entry keeps it.
        click(&mut app, c_sort);
        assert_eq!(app.picker.as_ref().unwrap().title, "sort order");
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(
            app.sessions.sort,
            atrain_core::listing::SortOrder::StartedDesc
        );
    }

    #[test]
    fn click_on_tab_switches_view() {
        let mut app = App::new();
        assert_eq!(app.view, View::Dashboard);
        // Sessions tab starts at x=14 in the 80-column layout.
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 15, TAB_ROW),
        );
        assert_eq!(app.view, View::Sessions);
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 31, TAB_ROW),
        );
        assert_eq!(app.view, View::Commits);
        // Clicks outside the tab bar do not switch views.
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 15, 0),
        );
        assert_eq!(app.view, View::Commits);
    }

    #[test]
    fn mouse_ignored_while_confirming_or_help_open() {
        let mut app = App::new();
        app.request_confirm(ConfirmAction::Seal);
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 15, TAB_ROW),
        );
        assert_eq!(app.view, View::Dashboard);
        assert!(app.confirm.is_some());

        let mut app = App::new();
        app.help_open = true;
        on_mouse(&mut app, mouse(MouseEventKind::ScrollDown, 10, 10));
        assert_eq!(app.view, View::Dashboard);
    }

    #[test]
    fn wheel_routes_to_selection_keys() {
        let mut app = App::new();
        app.view = View::Stats;
        // No crash on views without data; the wheel just routes to the
        // up/down keys and the view stays put.
        on_mouse(&mut app, mouse(MouseEventKind::ScrollDown, 0, 5));
        on_mouse(&mut app, mouse(MouseEventKind::ScrollUp, 0, 5));
        assert_eq!(app.view, View::Stats);
        assert_eq!(app.actions.selected, 0);
    }

    #[test]
    fn drawer_wheel_and_clicks_follow_panels() {
        use atrain_core::listing::MessageRow;
        let msgs: Vec<MessageRow> = (0..20)
            .map(|i| MessageRow {
                id: format!("m{i}"),
                session_id: "s".into(),
                seq: i,
                role: "user".into(),
                timestamp: 0,
                model_id: None,
                input_tokens: None,
                output_tokens: None,
                cost_usd: None,
                metadata_json: None,
            })
            .collect();
        let mut app = App::new();
        app.view = View::Sessions;
        // 120x40 terminal: drawer at x=24..120, header rows 3-5, message
        // panel rows 6-13, content panel rows 14-37.
        app.term_width = 120;
        app.term_height = 40;
        app.detail = Some(crate::tui::detail::DetailState {
            session_id: "s".into(),
            title: None,
            total: 20,
            offset: 0,
            messages: msgs,
            parts: std::collections::HashMap::new(),
            tool_calls: std::collections::HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: std::collections::HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
            staged: false,
            fragment: None,
            filter: String::new(),
            filter_inputting: false,
            match_ids: Vec::new(),
        });
        // The wheel over the content panel scrolls the content.
        on_mouse(&mut app, mouse(MouseEventKind::ScrollDown, 60, 20));
        assert_eq!(app.detail.as_ref().unwrap().content_scroll, 3);
        on_mouse(&mut app, mouse(MouseEventKind::ScrollUp, 60, 20));
        assert_eq!(app.detail.as_ref().unwrap().content_scroll, 0);
        // The wheel over the message panel moves the selection (like j/k),
        // not the content.
        on_mouse(&mut app, mouse(MouseEventKind::ScrollDown, 60, 8));
        let d = app.detail.as_ref().unwrap();
        assert_eq!(d.selected, 1);
        assert_eq!(d.content_scroll, 0);
        // A click focuses the panel under the cursor.
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 60, 20),
        );
        assert_eq!(app.detail.as_ref().unwrap().panel_focus, 1);
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 60, 8),
        );
        assert_eq!(app.detail.as_ref().unwrap().panel_focus, 0);
        // A click left of the drawer reaches the list underneath; with no
        // sessions loaded nothing changes and the drawer stays open.
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 10, 20),
        );
        assert_eq!(app.view, View::Sessions);
        assert!(app.detail.is_some());
    }

    #[test]
    fn clicking_the_message_pager_pages_the_drawer() {
        use atrain_core::listing::MessageRow;
        let msgs: Vec<MessageRow> = (0..20)
            .map(|i| MessageRow {
                id: format!("m{i}"),
                session_id: "s".into(),
                seq: i,
                role: "user".into(),
                timestamp: 0,
                model_id: None,
                input_tokens: None,
                output_tokens: None,
                cost_usd: None,
                metadata_json: None,
            })
            .collect();
        let mut app = App::new();
        app.view = View::Sessions;
        app.term_width = 120;
        app.term_height = 40;
        app.detail = Some(crate::tui::detail::DetailState {
            session_id: "s".into(),
            title: None,
            total: 60, // 3 pages of 25
            offset: 0,
            messages: msgs,
            parts: std::collections::HashMap::new(),
            tool_calls: std::collections::HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: std::collections::HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
            staged: false,
            fragment: None,
            filter: String::new(),
            filter_inputting: false,
            match_ids: Vec::new(),
        });

        // The title row and the pager cells, read back from the rendered
        // buffer so the click lands on the drawn glyphs (not on a byte
        // offset of our own string).
        let body = Rect::new(
            0,
            BODY_TOP,
            app.term_width,
            app.term_height.saturating_sub(SHELL_ROWS),
        );
        let rect = drawer_rect(body);
        let title_row = rect.y + DRAWER_HEADER_H;
        // Read back from the buffer so the click lands on the drawn glyphs.
        let p_x = drawn_in_row(&app, "[p]", 120, 40, title_row);
        let n_x = drawn_in_row(&app, "[n]", 120, 40, title_row);

        // Focus the content panel first, so paging is proven independent of
        // which panel has focus.
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 60, 20),
        );
        assert_eq!(app.detail.as_ref().unwrap().panel_focus, 1);

        // [n] pages forward, [p] pages back — exactly like the keys.
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), n_x, title_row),
        );
        assert_eq!(app.detail.as_ref().unwrap().offset, 25);
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), p_x, title_row),
        );
        assert_eq!(app.detail.as_ref().unwrap().offset, 0);

        // The title row outside the pager focuses the message panel, like
        // any other click on that card.
        on_mouse(
            &mut app,
            mouse(
                MouseEventKind::Down(MouseButton::Left),
                rect.x + 1,
                title_row,
            ),
        );
        assert_eq!(app.detail.as_ref().unwrap().panel_focus, 0);

        // Off the title row the pager never fires.
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), n_x, title_row + 1),
        );
        assert_eq!(app.detail.as_ref().unwrap().offset, 0);
    }

    /// A bare app with the drawer open (no DB, no messages needed).
    fn app_with_drawer() -> App {
        let mut app = App::new();
        app.detail = Some(crate::tui::detail::DetailState {
            session_id: "s".into(),
            title: None,
            total: 0,
            offset: 0,
            messages: Vec::new(),
            parts: std::collections::HashMap::new(),
            tool_calls: std::collections::HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: std::collections::HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
            staged: false,
            fragment: None,
            filter: String::new(),
            filter_inputting: false,
            match_ids: Vec::new(),
        });
        app
    }

    /// Render `app` at `width`×`height` and return the middle column of
    /// the first `needle` drawn **on `row`** — where a user would actually
    /// click. Deriving the position from the buffer instead of from our own
    /// formulas is what catches byte-vs-column hit-test bugs (`·` is two
    /// bytes but one cell, so `str::find` lands right of the label), and
    /// restricting the search to `row` pins it to the right widget.
    fn drawn_in_row(app: &App, needle: &str, width: u16, height: u16, row: u16) -> u16 {
        use ratatui::{Terminal, backend::TestBackend};
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| crate::tui::render::draw(f, app, false))
            .unwrap();
        let buf = terminal.backend().buffer();
        let n = needle.chars().count() as u16;
        for x in 0..=width.saturating_sub(n) {
            let text: String = (0..n)
                .map(|i| buf.cell((x + i, row)).map(|c| c.symbol()).unwrap_or(" "))
                .collect();
            if text == needle {
                return x + n / 2;
            }
        }
        panic!("{needle:?} was not drawn on row {row} at {width}x{height}");
    }

    #[test]
    fn hint_line_words_are_clickable() {
        // Click where each word is actually drawn: the hit-test must agree
        // with ratatui's cells, not with byte offsets (`·` is two bytes but
        // one cell, so `find` lands right of the label).
        // `help` opens the overlay.
        let mut app = App::new();
        let y = app.term_height - 1;
        let x = drawn_in_row(&app, "help", 80, 24, y);
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), x, y),
        );
        assert!(app.help_open);

        // `refresh` refreshes (the status line changes either way).
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let mut app = App::new();
        app.status = "ready".into();
        app.repo = Some(atrain_core::config::Repo::open(tmp.path()).unwrap());
        let y = app.term_height - 1;
        let x = drawn_in_row(&app, "refresh", 80, 24, y);
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), x, y),
        );
        assert_ne!(app.status, "ready", "refresh did not run");

        // `quit` quits.
        let mut app = App::new();
        let y = app.term_height - 1;
        let x = drawn_in_row(&app, "quit", 80, 24, y);
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), x, y),
        );
        assert!(app.quit);

        // A click on the hint row outside those words is not consumed.
        let mut app = App::new();
        let y = app.term_height - 1;
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 0, y),
        );
        assert!(!app.help_open);
        assert!(!app.quit);

        // The hint line stays clickable with the drawer open — it sits
        // below the body, so the drawer never covers it.
        let mut app = app_with_drawer();
        let y = app.term_height - 1;
        let x = drawn_in_row(&app, "quit", 80, 24, y);
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), x, y),
        );
        assert!(app.quit);
    }

    fn session_row(id: &str) -> atrain_core::listing::SessionRow {
        atrain_core::listing::SessionRow {
            session_id: id.into(),
            source_kind: "pi".into(),
            project_id: None,
            title: Some(format!("session {id}")),
            cwd: None,
            agent: None,
            model_provider: None,
            model_id: None,
            started_at: 0,
            ended_at: None,
            cost_usd: None,
            message_count: 0,
            record_count: 0,
            staged: false,
        }
    }

    #[test]
    fn clicking_close_in_the_drawer_header_closes_it() {
        let mut app = app_with_drawer();
        // A wide terminal: on 80 columns the header line truncates before
        // `close`, and a word that is not visible is not clickable either.
        app.term_width = 200;
        app.term_height = 40;
        // Click the drawn word, not a byte offset of the header string.
        let rect = drawer_area(&app).unwrap();
        let y = rect.y + 1;
        let x = drawn_in_row(&app, "close", 200, 40, y);
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), x, y),
        );
        assert!(app.detail.is_none(), "clicking close must close the drawer");

        // The header's other words are not `close`.
        let mut app = app_with_drawer();
        app.term_width = 200;
        app.term_height = 40;
        let rect = drawer_area(&app).unwrap();
        on_mouse(
            &mut app,
            mouse(
                MouseEventKind::Down(MouseButton::Left),
                rect.x + 3,
                rect.y + 1,
            ),
        );
        assert!(app.detail.is_some(), "the session id is not a close button");

        // Narrow terminal: `close` is truncated away, so there is no hit.
        let app = app_with_drawer();
        let head = drawer_header_line("s", false, 0, drawer_content_width(app.term_width));
        assert!(
            !head.contains("close"),
            "the narrow header must not show a close that cannot be clicked"
        );
    }

    #[test]
    fn clicking_a_card_left_of_the_drawer_switches_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = atrain_core::config::Repo::open(tmp.path()).unwrap();

        let mut app = App::new();
        app.repo = Some(repo);
        app.view = View::Sessions;
        app.open_detail("s1", None, false);
        assert_eq!(app.detail.as_ref().unwrap().session_id, "s1");
        // After the first open the query connection exists, so further
        // opens do not re-query (which would wipe these rows).
        app.sessions.rows = vec![session_row("s1"), session_row("s2"), session_row("s3")];

        // The second card's row, left of the drawer (the drawer starts at
        // x=36 on the default 80-column terminal).
        let y = BODY_TOP + SESSION_TOOLBAR_H + SESSION_CARD_H + 2;
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 5, y),
        );
        assert_eq!(app.sessions.selected, 1);
        assert_eq!(
            app.detail.as_ref().unwrap().session_id,
            "s2",
            "the drawer must follow the click"
        );

        // The same row *inside* the drawer never reaches the list: it only
        // focuses the drawer panel.
        app.sessions.selected = 0;
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 50, y),
        );
        assert_eq!(app.sessions.selected, 0);
        assert_eq!(app.detail.as_ref().unwrap().session_id, "s2");
    }
}
