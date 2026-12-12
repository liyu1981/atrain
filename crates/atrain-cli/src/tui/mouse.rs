//! Mouse support: click tab-bar tabs to switch views, click list rows to
//! open/select entries, and use the wheel to move the current selection.
//!
//! Hit-testing mirrors `render::draw`: the tab bar lives on `TAB_ROW` and
//! the view body starts at `BODY_TOP`. Row offsets below are kept in sync
//! with the corresponding `*_lines` render functions.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use crate::tui::app::{App, View};
use crate::tui::render::{
    ACTIONS_OPS_TOP, BODY_TOP, SESSION_CARD_H, SESSION_TOOLBAR_H, SHELL_ROWS, TAB_ROW, card_scroll,
    maintenance_sections, sessions_cards_fit, tab_at,
};

/// Handle one mouse event. Returns false when the app should quit.
pub fn on_mouse(app: &mut App, mouse: MouseEvent) -> bool {
    // Confirmation prompts, the help overlay, and a running operation own
    // the keyboard; ignore the mouse while any of them is active.
    if app.confirm.is_some() || app.help_open || app.running.is_some() {
        return !app.quit;
    }
    // The session drawer overlays the view and owns the mouse while open:
    // the wheel scrolls its content, clicks do nothing (Esc closes it).
    if app.detail.is_some() {
        match mouse.kind {
            MouseEventKind::ScrollDown => {
                if let Some(d) = app.detail.as_mut() {
                    d.content_scroll = d.content_scroll.saturating_add(3);
                }
            }
            MouseEventKind::ScrollUp => {
                if let Some(d) = app.detail.as_mut() {
                    d.content_scroll = d.content_scroll.saturating_sub(3);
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
    let row = y - BODY_TOP;
    match app.view {
        View::Sessions => click_session_row(app, row),
        View::Actions => click_action(app, row),
        View::Maintenance => click_maintenance_op(app, row),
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
        app.open_detail(&r.session_id, r.title);
    }
}

/// Actions body: [stat cards row, operations card (border + ops…),
/// result].
fn click_action(app: &mut App, row: u16) {
    if app.status_snapshot.is_none() {
        return;
    }
    let Some(idx) = row.checked_sub(ACTIONS_OPS_TOP) else {
        return;
    };
    let idx = idx as usize;
    if idx >= crate::tui::actions::ACTIONS.len() {
        return;
    }
    app.actions.selected = idx;
    let (_, action) = app.actions.selected_action();
    app.request_confirm(action);
}

/// Maintenance body: [doctor card?, media card?, operations card, last
/// result?]. The operations card position comes from the same layout
/// helper the renderer uses.
fn click_maintenance_op(app: &mut App, row: u16) {
    let st = &app.maintenance;
    let body_h = app.term_height.saturating_sub(SHELL_ROWS);
    let (_, _, ops_top) = maintenance_sections(st, body_h);
    // First operations line = card border row + 1.
    let Some(idx) = row.checked_sub(ops_top + 1) else {
        return;
    };
    let idx = idx as usize;
    if idx >= crate::tui::maintenance::OPS.len() {
        return;
    }
    app.maintenance.selected = idx;
    let (_, action) = crate::tui::maintenance::OPS[idx];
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
        assert_eq!(app.view, View::Search);
        // Clicks outside the tab bar do not switch views.
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 15, 0),
        );
        assert_eq!(app.view, View::Search);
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
        app.view = View::Actions;
        // No crash on views without data; the wheel just routes to the
        // up/down keys and the view stays put.
        on_mouse(&mut app, mouse(MouseEventKind::ScrollDown, 0, 5));
        on_mouse(&mut app, mouse(MouseEventKind::ScrollUp, 0, 5));
        assert_eq!(app.view, View::Actions);
        assert_eq!(app.actions.selected, 0);
    }

    #[test]
    fn drawer_owns_the_wheel_and_ignores_clicks() {
        let mut app = App::new();
        app.view = View::Sessions;
        app.detail = Some(crate::tui::detail::DetailState {
            session_id: "s".into(),
            title: None,
            total: 0,
            offset: 0,
            messages: Vec::new(),
            parts: std::collections::HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: std::collections::HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
        });
        // The wheel scrolls the drawer content.
        on_mouse(&mut app, mouse(MouseEventKind::ScrollDown, 60, 10));
        assert_eq!(app.detail.as_ref().unwrap().content_scroll, 3);
        on_mouse(&mut app, mouse(MouseEventKind::ScrollUp, 60, 10));
        assert_eq!(app.detail.as_ref().unwrap().content_scroll, 0);
        // Clicks do nothing — they never reach the view underneath.
        on_mouse(
            &mut app,
            mouse(MouseEventKind::Down(MouseButton::Left), 10, 10),
        );
        assert_eq!(app.view, View::Sessions);
        assert!(app.detail.is_some());
    }
}
