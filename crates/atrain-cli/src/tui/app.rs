#![allow(dead_code)]
//! TUI application state (Phase 5).
//!
//! `App` owns the view stack, key handling, and data snapshots. It never
//! performs archive writes itself: mutating operations (seal/save/verify/
//! rebuild) go through `atrain-core` service functions and require explicit
//! confirmation (decisions.md: the TUI never auto-pushes).

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use atrain_core::config::Repo;
use atrain_core::progress::{Progress, ProgressSink};
use atrain_core::query::QueryConnection;
use atrain_core::status::{StatsSnapshot, StatusSnapshot};

use crate::tui::actions::ActionsState;
use crate::tui::detail::{DetailState, Panel};
use crate::tui::maintenance::MaintenanceState;
use crate::tui::search::SearchState;
use crate::tui::sessions::SessionsState;

/// Top-level views. The help overlay and the action-result dialog are
/// orthogonal (bools/options on `App`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    /// Archive/staging/query status plus the doctor report and every
    /// operation (P5-2, merged with the old Actions and Maintenance views).
    #[default]
    Dashboard,
    /// Filterable session list (P5-3).
    Sessions,
    /// FTS search (P5-5).
    Search,
    /// Stats rollups and archive budget (P5-7).
    Stats,
    /// Commit ↔ message mention maps (atrain/links): commit list plus, per
    /// commit, the mentioning messages in the drawer's left panel.
    Commits,
}

impl View {
    pub fn title(&self) -> &'static str {
        match self {
            View::Dashboard => "Dashboard",
            View::Sessions => "Sessions",
            View::Search => "Search",
            View::Stats => "Stats",
            View::Commits => "Commits",
        }
    }

    /// Views shown in the tab bar, in trigger-key order (1-5): Commits sits
    /// after Sessions and before Search, matching the web viewer. The session
    /// drawer (opened with Enter from the session list) overlays these.
    pub const TABS: [View; 5] = [
        View::Dashboard,
        View::Sessions,
        View::Commits,
        View::Search,
        View::Stats,
    ];

    /// Compact tab-bar label.
    pub fn tab_label(self) -> &'static str {
        self.title()
    }

    /// Number-key trigger for this view (1-6, tab-bar order).
    pub fn tab_key(self) -> char {
        let idx = View::TABS.iter().position(|v| *v == self).unwrap_or(0);
        (b'1' + idx as u8) as char
    }
}

/// Application state.
/// Which sessions-toolbar field a picker dialog edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerField {
    Source,
    Committer,
    Sort,
}

/// Modal value picker state: a titled list with one selected entry.
#[derive(Debug, Clone)]
pub struct PickerState {
    pub title: String,
    pub field: PickerField,
    pub items: Vec<String>,
    pub selected: usize,
}

pub struct App {
    /// Repository root (None until resolved; dashboard shows guidance).
    pub repo: Option<Repo>,
    pub repo_root: PathBuf,
    pub view: View,
    /// Help overlay visibility.
    pub help_open: bool,
    /// Result of the last confirmed operation, shown as a popup dialog —
    /// it never parks in the status line.
    pub action_result: Option<String>,
    /// Status/error line shown in the footer.
    pub status: String,
    /// Set when the app should quit.
    pub quit: bool,
    /// Pending confirmation prompt (Actions/Maintenance operations).
    pub confirm: Option<Confirm>,
    /// Modal value picker opened by clicking a sessions-toolbar word.
    pub picker: Option<PickerState>,
    /// Latest status snapshot for the dashboard (P5-2), refreshed on `r`.
    pub status_snapshot: Option<StatusSnapshot>,
    /// Errors from the last refresh (source health, P5-2).
    pub errors: Vec<String>,
    /// Sessions list view state (P5-3).
    pub sessions: SessionsState,
    /// Session drawer state (P5-4): `Some` while the right-side drawer is
    /// open, overlaying whatever view is active.
    pub detail: Option<DetailState>,
    /// Search view state (P5-5).
    pub search: SearchState,
    /// Scan/Seal/Save control surface state (P5-6).
    pub actions: ActionsState,
    /// Stats/budget snapshot (P5-7), same source as `atrain stats --json`.
    pub stats_snapshot: Option<StatsSnapshot>,
    /// Committer rollup rows (author hash → sessions/messages), refreshed
    /// with the stats snapshot; only registered authors are displayed.
    pub committer_rows: Vec<atrain_core::listing::CommitterRow>,
    /// Registered committers: hash → display label (name <email> (hash7)).
    pub committer_labels: std::collections::BTreeMap<String, String>,
    /// Registered committer hashes in manifest order (filter cycles).
    pub committer_hashes: Vec<String>,
    /// Mention maps loaded from `atrain/links` (Commits tab + drawer card).
    pub links: atrain_core::links::LinksData,
    /// Selected commit index in the Commits tab list.
    pub links_sel: usize,
    /// Maintenance view state (P5-8).
    pub maintenance: MaintenanceState,
    /// Lazily-opened query DB connection (the UI reads only the query
    /// layer; the DB auto-materializes if missing).
    pub query_conn: Option<QueryConnection>,
    /// Latest progress update from the running background operation (shown
    /// in the status line while `running` is `Some`).
    pub progress: Option<Progress>,
    /// A running operation: its action plus the receiver the worker thread
    /// reports progress/completion through. Drained by `drain_progress`.
    pub running: Option<(ConfirmAction, mpsc::Receiver<OpMsg>)>,
    /// Transient overlay message (clipboard capture result, …), shown as a
    /// floating card until it expires. Cleared by `expire_toast`.
    pub toast: Option<Toast>,
    /// Last known terminal width (kept for mouse hit-testing; updated on
    /// resize events).
    pub term_width: u16,
    /// Last known terminal height (mouse hit-testing; updated on resize).
    pub term_height: u16,
}

/// Messages a background operation's worker thread sends to the UI.
pub enum OpMsg {
    Progress(Progress),
    /// `Ok(status)` / `Err(message)` — the final status-line text.
    Done(Result<String, String>),
}

/// How long a toast stays on screen before [`App::expire_toast`] removes it.
pub const TOAST_DURATION: Duration = Duration::from_secs(3);

/// A transient overlay message (clipboard capture result, …), rendered as
/// a small floating card by `render::draw` until `expires`.
#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub expires: Instant,
}

impl Toast {
    pub fn expired(&self) -> bool {
        Instant::now() >= self.expires
    }
}

/// A destructive/expensive operation awaiting explicit confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirm {
    pub action: ConfirmAction,
    pub prompt: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmAction {
    Scan,
    Seal,
    SavePush,
    QueryRebuild,
    Verify,
    DoctorFix,
    PruneCache,
}

impl App {
    pub fn new() -> App {
        App {
            repo: None,
            repo_root: PathBuf::new(),
            view: View::default(),
            help_open: false,
            action_result: None,
            status: String::new(),
            quit: false,
            confirm: None,
            picker: None,
            status_snapshot: None,
            errors: Vec::new(),
            sessions: SessionsState::default(),
            detail: None,
            search: SearchState::default(),
            actions: ActionsState::default(),
            stats_snapshot: None,
            committer_rows: Vec::new(),
            committer_labels: Default::default(),
            committer_hashes: Vec::new(),
            links: atrain_core::links::LinksData::default(),
            links_sel: 0,
            maintenance: MaintenanceState::default(),
            query_conn: None,
            progress: None,
            running: None,
            toast: None,
            term_width: 80,
            term_height: 24,
        }
    }

    /// Switch to a view and run its entry side effects (the same work the
    /// per-view trigger keys do). Switching views closes the session drawer.
    pub fn goto(&mut self, view: View) {
        self.detail = None;
        self.view = view;
        match view {
            View::Sessions => self.reload_sessions(),
            View::Search => {
                if let Some(conn) = self.query_conn.as_ref() {
                    self.search.options =
                        atrain_core::search::filter_options(conn).unwrap_or_default();
                }
                self.search.inputting = self.search.hits.is_empty();
                if !self.search.inputting {
                    self.run_search();
                }
            }
            View::Stats => self.refresh_quiet(),
            View::Commits => self.reload_links(),
            View::Dashboard => {
                // The dashboard carries the doctor report and the
                // operations, so entering it refreshes both.
                if let Some(repo) = self.repo.clone() {
                    self.maintenance.refresh(&repo);
                }
            }
        }
    }

    /// Cycle through the tab bar by `delta` tabs.
    pub fn cycle_tab(&self, delta: isize) -> View {
        let n = View::TABS.len() as isize;
        let idx = View::TABS.iter().position(|v| *v == self.view).unwrap_or(0) as isize;
        View::TABS[((((idx + delta) % n) + n) % n) as usize]
    }

    /// Open the query DB connection on first use (any view may need it:
    /// sessions, search, and the commits tab all read through it).
    pub fn ensure_query_conn(&mut self) -> Result<(), String> {
        if self.query_conn.is_some() {
            return Ok(());
        }
        let Some(repo) = self.repo.clone() else {
            return Err("no repo open".to_string());
        };
        match atrain_core::query::QueryDb::connect(&repo) {
            Ok(conn) => {
                self.query_conn = Some(conn);
                Ok(())
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// Re-run the sessions listing (SQL filter/sort/page), connecting the
    /// query DB on first use.
    pub fn reload_sessions(&mut self) {
        if let Err(e) = self.ensure_query_conn() {
            self.sessions.error = Some(e);
            return;
        }
        if let Some(conn) = self.query_conn.as_ref() {
            // Staged sessions ride along with the DB listing; the staging
            // store is optional (a broken staging dir only drops them).
            let store = self
                .repo
                .as_ref()
                .and_then(|repo| atrain_core::staging::StagingStore::new(repo).ok());
            self.sessions.reload(conn, store.as_ref());
        }
    }

    /// Try to open the repo at `root`; failures land in the status line
    /// instead of crashing the TUI.
    /// Open the modal value picker for a sessions-toolbar field.
    pub fn open_picker(&mut self, field: PickerField) {
        let (title, items, selected) = match field {
            PickerField::Source => {
                let mut items = vec!["all".to_string()];
                items.extend(super::sessions::SOURCES.iter().map(|s| (*s).to_string()));
                let selected = self.sessions.source_cycle.min(items.len() - 1);
                ("source".to_string(), items, selected)
            }
            PickerField::Committer => {
                let mut items = vec!["all".to_string()];
                items.extend(
                    self.sessions
                        .authors
                        .iter()
                        .map(|h| self.committer_label(h)),
                );
                let selected = self.sessions.author_cycle.min(items.len() - 1);
                ("committer".to_string(), items, selected)
            }
            PickerField::Sort => {
                let selected = match self.sessions.sort {
                    atrain_core::listing::SortOrder::StartedDesc => 0,
                    atrain_core::listing::SortOrder::StartedAsc => 1,
                    atrain_core::listing::SortOrder::TitleAsc => 2,
                };
                (
                    "sort order".to_string(),
                    vec![
                        "started_desc".to_string(),
                        "started_asc".to_string(),
                        "title_asc".to_string(),
                    ],
                    selected,
                )
            }
        };
        self.picker = Some(PickerState {
            title,
            field,
            items,
            selected,
        });
    }

    /// Keyboard handling while the picker dialog is open.
    fn on_picker_key(&mut self, key: crossterm::event::KeyEvent) {
        use crossterm::event::KeyCode;
        match key.code {
            KeyCode::Esc => self.picker = None,
            KeyCode::Down | KeyCode::Char('j') => {
                if let Some(p) = self.picker.as_mut() {
                    p.selected = (p.selected + 1) % p.items.len().max(1);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if let Some(p) = self.picker.as_mut() {
                    p.selected =
                        (p.selected + p.items.len().saturating_sub(1)) % p.items.len().max(1);
                }
            }
            KeyCode::Enter => self.apply_picker(),
            _ => {}
        }
    }

    /// Apply the picker selection and re-run the listing.
    fn apply_picker(&mut self) {
        let Some(p) = self.picker.take() else { return };
        match p.field {
            PickerField::Source => self.sessions.source_cycle = p.selected,
            PickerField::Committer => self.sessions.author_cycle = p.selected,
            PickerField::Sort => {
                self.sessions.sort = match p.selected {
                    1 => atrain_core::listing::SortOrder::StartedAsc,
                    2 => atrain_core::listing::SortOrder::TitleAsc,
                    _ => atrain_core::listing::SortOrder::StartedDesc,
                };
            }
        }
        self.reload_sessions();
    }

    pub fn open_repo(&mut self, root: PathBuf) {
        match Repo::resolve(Some(&root)) {
            Ok(repo) => {
                self.repo_root = root;
                // Registered committers drive every committer filter cycle
                // and the by-committer stats card (strictly registered-only).
                self.committer_hashes = repo
                    .manifest
                    .authors
                    .iter()
                    .map(|a| a.hash.clone())
                    .filter(|h| !h.is_empty())
                    .collect();
                self.sessions.authors = self.committer_hashes.clone();
                self.committer_labels = repo
                    .manifest
                    .authors
                    .iter()
                    .filter(|a| !a.hash.is_empty())
                    .map(|a| {
                        (
                            a.hash.clone(),
                            format!(
                                "{} <{}> ({})",
                                a.name,
                                a.email,
                                crate::tui::util::hash7(&a.hash)
                            ),
                        )
                    })
                    .collect();
                self.repo = Some(repo);
                self.status = format!("repo: {}", self.repo_root.display());
                self.refresh();
            }
            Err(e) => {
                self.repo = None;
                self.status = format!("no repo at {}: {e}", root.display());
            }
        }
    }

    /// Handle one key event. Returns false when the app should quit.
    pub fn on_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};

        // The picker dialog owns the keyboard while open.
        if self.picker.is_some() {
            self.on_picker_key(key);
            return !self.quit;
        }
        // Confirmation prompts own the keyboard while open.
        if self.confirm.is_some() {
            match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    // Post-completion handling (status line, refreshes)
                    // happens in `finish_action` once the worker is done.
                    if let Some(c) = self.confirm.take() {
                        self.run_confirmed(c.action);
                    }
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.confirm = None;
                    self.status = "cancelled".into();
                }
                _ => {}
            }
            return !self.quit;
        }

        // Help overlay: any of these keys close it.
        if self.help_open {
            match key.code {
                KeyCode::Char('?') | KeyCode::Char('h') | KeyCode::Esc | KeyCode::Char('q') => {
                    if key.code == KeyCode::Char('q')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        self.quit = true;
                    } else {
                        self.help_open = false;
                    }
                }
                _ => {}
            }
            return !self.quit;
        }

        // While an operation runs on the worker thread the UI stays
        // responsive but input is mostly ignored: quitting (q/Esc/Ctrl-C)
        // and the help overlay remain available; everything else is
        // swallowed until the operation finishes.
        if self.running.is_some() {
            match key.code {
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.quit = true;
                }
                // `q`/Esc quit (the detached worker dies with the process);
                // Ctrl-Q lands here too.
                KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
                KeyCode::Char('?') | KeyCode::Char('h') => self.help_open = true,
                _ => {}
            }
            return !self.quit;
        }

        // The operation-result dialog is modal: any key closes it (the
        // result lives there instead of in the status line).
        if self.action_result.is_some() {
            self.action_result = None;
            return !self.quit;
        }

        // Sessions view owns printable keys while its filter input is active.
        if self.view == View::Sessions && self.sessions.inputting {
            match key.code {
                KeyCode::Esc | KeyCode::Enter => {
                    self.sessions.inputting = false;
                    self.reload_sessions();
                }
                KeyCode::Backspace => {
                    self.sessions.input.pop();
                    self.reload_sessions();
                }
                KeyCode::Char(c) => {
                    self.sessions.input.push(c);
                    self.reload_sessions();
                }
                _ => {}
            }
            return !self.quit;
        }
        // View switching works from any view: the tab bar (Tab/BackTab
        // cycling, number keys 1-6), trigger letters (d/s/f/a/t/m), and
        // function keys F1-F6. Function keys and tab cycling always navigate;
        // printable characters are suppressed while the search input owns the
        // keyboard (there they type into the query).
        let search_typing = self.view == View::Search && self.search.inputting;
        let target = match key.code {
            KeyCode::Tab => {
                // If detail is open, cycle focus between the two panels.
                // If detail is closed, cycle session selection forward.
                if let Some(d) = self.detail.as_mut() {
                    // Toggle panel focus: messages <-> content.
                    d.set_panel(match d.focused_panel() {
                        Panel::Messages => Panel::Content,
                        Panel::Content => Panel::Messages,
                    });
                    None // view stays the same, focus moved internally
                } else {
                    // Cycle session selection forward
                    if !self.sessions.rows.is_empty() {
                        let new_sel = (self.sessions.selected as isize + 1)
                            .clamp(0, self.sessions.rows.len() as isize - 1)
                            as usize;
                        self.sessions.selected = new_sel;
                    }
                    None
                }
            }
            KeyCode::BackTab => {
                // If detail is open, cycle focus between the two panels in
                // reverse. If detail is closed, cycle session selection
                // backward.
                if let Some(d) = self.detail.as_mut() {
                    // Toggle panel focus backward: content <-> messages.
                    d.set_panel(match d.focused_panel() {
                        Panel::Messages => Panel::Content,
                        Panel::Content => Panel::Messages,
                    });
                    None // view stays the same, focus moved internally
                } else {
                    if !self.sessions.rows.is_empty() {
                        let new_sel = (self.sessions.selected as isize - 1)
                            .clamp(0, self.sessions.rows.len() as isize - 1)
                            as usize;
                        self.sessions.selected = new_sel;
                    }
                    None
                }
            }
            KeyCode::F(1) => Some(View::Dashboard),
            KeyCode::F(2) => Some(View::Sessions),
            KeyCode::F(3) => Some(View::Commits),
            KeyCode::F(4) => Some(View::Search),
            KeyCode::F(5) => Some(View::Stats),
            code if !search_typing && key.modifiers.is_empty() => {
                match code {
                    KeyCode::Char('1') => Some(View::Dashboard),
                    KeyCode::Char('2') => Some(View::Sessions),
                    KeyCode::Char('3') => Some(View::Commits),
                    KeyCode::Char('4') => Some(View::Search),
                    KeyCode::Char('5') => Some(View::Stats),
                    KeyCode::Char('d') => Some(View::Dashboard),
                    KeyCode::Char('s') => Some(View::Sessions),
                    KeyCode::Char('f') => Some(View::Search),
                    KeyCode::Char('t') => Some(View::Stats),
                    // Plain `c` belongs to the drawer's canonical inspector
                    // while it is up, so the jump only fires with the drawer
                    // closed.
                    KeyCode::Char('c') if self.detail.is_none() => Some(View::Commits),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(view) = target {
            self.goto(view);
            return !self.quit;
        }

        // `?` opens the help overlay from any view — with the drawer open
        // too — because the bottom hint line promises it. Typing inputs
        // keep the character for their query/filter.
        if !search_typing && matches!(key.code, KeyCode::Char('?') | KeyCode::Char('h')) {
            self.help_open = true;
            return !self.quit;
        }

        // `q` quits from any view. The search input owns printable keys
        // while it is typing (there `q` goes into the query); the sessions
        // filter already returned above, and the help overlay/confirm
        // prompt own the keyboard before we get here.
        if key.code == KeyCode::Char('q') && !search_typing {
            self.quit = true;
            return false;
        }

        // `r` refreshes from any view — the hint line advertises it as a
        // global key, not a dashboard-only one.
        if key.code == KeyCode::Char('r') && !search_typing {
            self.refresh();
            if self.view == View::Stats {
                self.refresh_quiet();
            }
            return !self.quit;
        }

        // The session drawer overlays whatever view is open and owns the
        // keyboard while it is up (Esc closes it; view switches close it).
        if self.detail.is_some() {
            return self.on_detail_key(key);
        }
        if self.view == View::Search {
            return self.on_search_key(key);
        }
        if self.view == View::Sessions {
            return self.on_sessions_key(key);
        }
        if self.view == View::Commits {
            return self.on_links_key(key);
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Char('c')
                if key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                self.quit = true
            }
            KeyCode::Esc => {
                // Esc goes up a level; from the dashboard it quits.
                if self.view == View::Dashboard {
                    self.quit = true;
                } else {
                    self.view = View::Dashboard;
                }
            }
            // The dashboard's operations card owns j/k/Enter — the old
            // Actions and Maintenance views merged into it.
            KeyCode::Down | KeyCode::Char('j') if self.view == View::Dashboard => {
                self.actions.move_sel(1);
            }
            KeyCode::Up | KeyCode::Char('k') if self.view == View::Dashboard => {
                self.actions.move_sel(-1);
            }
            KeyCode::Enter if self.view == View::Dashboard => {
                let (_, action) = self.actions.selected_action();
                self.request_confirm(action);
            }
            _ => {}
        }
        !self.quit
    }

    /// Cheap refresh: re-collect the status snapshot (used by `r` and on
    /// dashboard entry).
    pub fn refresh(&mut self) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        match atrain_core::status::snapshot(&repo) {
            Ok(snap) => {
                self.status_snapshot = Some(snap);
                self.errors.clear();
                self.status = format!("refreshed at {}", crate::tui::util::now_hhmm());
            }
            Err(e) => {
                self.errors = vec![e.to_string()];
                self.status = "refresh failed".into();
            }
        }
        // The dashboard renders the doctor report and the media/LFS state
        // alongside the stats, so a refresh updates those too.
        self.maintenance.refresh(&repo);
        self.reload_links();
    }

    /// Reload the mention maps from `atrain/links` (generated artifacts);
    /// clamps the commit-list selection.
    pub fn reload_links(&mut self) {
        let Some(repo) = &self.repo else {
            return;
        };
        self.links = atrain_core::links::load_prefer_query(&repo.root);
        let n = self.links.by_commit.len();
        self.links_sel = self.links_sel.min(n.saturating_sub(1));
    }

    /// Quiet refresh: update the snapshot without touching the status line
    /// (used after confirmed actions so their result stays visible).
    pub fn refresh_quiet(&mut self) {
        if let Some(repo) = &self.repo {
            if let Ok(snap) = atrain_core::status::snapshot(repo) {
                self.status_snapshot = Some(snap);
                self.errors.clear();
            }
            if let Ok(snap) = atrain_core::status::stats_snapshot(repo) {
                self.stats_snapshot = Some(snap);
            }
            if let Some(conn) = self.query_conn.as_ref() {
                self.committer_rows =
                    atrain_core::listing::committer_rollup(conn).unwrap_or_default();
            }
        }
    }

    /// Load the stats snapshot if missing (stats view auto-loads).
    pub fn ensure_stats(&mut self) {
        if self.repo.is_some() && self.stats_snapshot.is_none() {
            self.refresh_quiet();
        }
    }

    /// Load the status snapshot if missing (dashboard auto-refresh on entry).
    pub fn ensure_status(&mut self) {
        if self.repo.is_some() && self.status_snapshot.is_none() {
            self.refresh();
        }
    }

    /// Display label for a committer hash: `name <email> (hash7)`.
    pub fn committer_label(&self, hash: &str) -> String {
        self.committer_labels
            .get(hash)
            .cloned()
            .unwrap_or_else(|| crate::tui::util::hash7(hash))
    }

    /// Run the search query against the query layer.
    pub fn run_search(&mut self) {
        if self.query_conn.is_none() {
            self.reload_sessions();
        }
        if let Some(conn) = self.query_conn.as_ref() {
            let store = self
                .repo
                .as_ref()
                .and_then(|repo| atrain_core::staging::StagingStore::new(repo).ok());
            self.search.run(conn, store.as_ref());
        }
    }

    /// Keys owned by the search view (P5-5).
    fn on_search_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::KeyCode;
        if self.search.inputting {
            match key.code {
                KeyCode::Esc => {
                    self.search.inputting = false;
                }
                KeyCode::Enter => {
                    self.search.inputting = false;
                    self.run_search();
                }
                KeyCode::Backspace => {
                    self.search.query.pop();
                }
                KeyCode::Char(c) => {
                    self.search.query.push(c);
                }
                _ => {}
            }
            return !self.quit;
        }
        match key.code {
            KeyCode::Esc => {
                self.search.inputting = true;
            }
            KeyCode::Char('/') => {
                self.search.inputting = true;
            }
            // Filter row: Tab focuses a field, Left/Right cycle its value.
            KeyCode::Tab => {
                self.search.focus =
                    (self.search.focus + 1) % crate::tui::search::FILTER_FIELDS.len();
            }
            KeyCode::BackTab => {
                self.search.focus = (self.search.focus + crate::tui::search::FILTER_FIELDS.len()
                    - 1)
                    % crate::tui::search::FILTER_FIELDS.len();
            }
            KeyCode::Right => {
                self.search.filters.cycle(
                    self.search.focus,
                    &self.search.options,
                    &self.committer_hashes,
                    1,
                );
                self.run_search();
            }
            KeyCode::Left => {
                self.search.filters.cycle(
                    self.search.focus,
                    &self.search.options,
                    &self.committer_hashes,
                    -1,
                );
                self.run_search();
            }
            KeyCode::Enter => {
                // Jump to the hit's session and select its message.
                if let Some(hit) = self.search.selected_hit().cloned() {
                    let title = hit.session_title.clone();
                    let msg_id = hit.message_id.clone();
                    let staged = hit.staged;
                    self.open_detail(&hit.session_id, title, staged);
                    if let Some(d) = self.detail.as_mut() {
                        // Locate the message's seq to page the detail view:
                        // staged hits resolve against the fragment, sealed
                        // hits against the query DB.
                        let seq = if staged {
                            d.message_seq(&msg_id).unwrap_or(0)
                        } else {
                            self.query_conn
                                .as_ref()
                                .and_then(|conn| {
                                    atrain_core::listing::message_seq(conn, &d.session_id, &msg_id)
                                        .ok()
                                })
                                .unwrap_or(0)
                        };
                        d.offset =
                            (seq / crate::tui::detail::PAGE).max(0) * crate::tui::detail::PAGE;
                        d.reload_page(self.query_conn.as_ref());
                        if let Some(i) =
                            crate::tui::search::locate_message_in_page(&d.messages, &msg_id)
                        {
                            d.selected = i;
                        }
                    }
                    self.scroll_detail_to_selection();
                }
            }
            KeyCode::Down | KeyCode::Char('j') => self.search.move_sel(1),
            KeyCode::Up | KeyCode::Char('k') => self.search.move_sel(-1),
            KeyCode::PageDown | KeyCode::Char('n') => {
                self.search.next_page();
                self.run_search();
            }
            KeyCode::PageUp | KeyCode::Char('p') => {
                self.search.prev_page();
                self.run_search();
            }
            _ => {}
        }
        !self.quit
    }

    /// Open the session drawer for a session (P5-4). The drawer overlays
    /// whatever view is active; the view itself does not change.
    pub fn open_detail(&mut self, session_id: &str, title: Option<String>, staged: bool) {
        if self.query_conn.is_none() {
            self.reload_sessions(); // ensures the connection exists
        }
        if staged {
            // Staged sessions read straight from their fragment; the query
            // DB does not know them yet.
            let Some(repo) = self.repo.clone() else {
                self.status = "no repo open; cannot open staged session".into();
                return;
            };
            match atrain_core::staging::StagingStore::new(&repo)
                .and_then(|store| DetailState::open_staged(&store, session_id, title))
            {
                Ok(d) => self.detail = Some(d),
                Err(e) => self.status = format!("cannot open staged session: {e}"),
            }
            return;
        }
        match self.query_conn.as_ref() {
            Some(conn) => self.detail = Some(DetailState::open(conn, session_id, title)),
            None => self.status = "query db unavailable; cannot open detail".into(),
        }
    }

    /// Recompute the drawer's in-session match list (sealed: query DB,
    /// staged: fragment scan) and jump to the first match.
    fn apply_drawer_filter(&mut self) {
        let needle = self
            .detail
            .as_ref()
            .map(|d| d.filter.clone())
            .unwrap_or_default();
        let ids = if needle.trim().is_empty() {
            Vec::new()
        } else if self.detail.as_ref().is_some_and(|d| d.staged) {
            let lower = needle.to_lowercase();
            let mut out = Vec::new();
            if let Some(frag) = self.detail.as_ref().and_then(|d| d.fragment.as_ref()) {
                for rec in &frag.records {
                    if let atrain_core::model::Record::Message(m) = rec {
                        let hit = frag.records.iter().any(|r| {
                            matches!(r, atrain_core::model::Record::Part(p)
                                if p.message_id == m.id && p.text.as_deref().is_some_and(|t| t.to_lowercase().contains(&lower)))
                        });
                        if hit && !out.contains(&m.id) {
                            out.push(m.id.clone());
                        }
                    }
                }
            }
            out
        } else {
            self.query_conn
                .as_ref()
                .and_then(|conn| {
                    let sid = self.detail.as_ref().map(|d| d.session_id.clone())?;
                    atrain_core::listing::search_message_ids(conn, &sid, &needle).ok()
                })
                .unwrap_or_default()
        };
        if let Some(d) = self.detail.as_mut() {
            d.match_ids = ids;
        }
        if self
            .detail
            .as_ref()
            .is_some_and(|d| !d.match_ids.is_empty())
        {
            self.walk_drawer_match(1);
        }
    }

    /// Move the drawer selection to the next/previous in-session match,
    /// paging to it when it lives on another page.
    fn walk_drawer_match(&mut self, dir: isize) {
        let Some(d) = self.detail.as_ref() else {
            return;
        };
        let ids = d.match_ids.clone();
        if ids.is_empty() {
            return;
        }
        let sel_id = d.selected_message().map(|m| m.id.clone());
        let n = ids.len() as isize;
        let pos = sel_id
            .as_deref()
            .and_then(|id| ids.iter().position(|x| x == id));
        let next = match pos {
            Some(p) => (p as isize + dir).rem_euclid(n) as usize,
            None if dir > 0 => 0,
            None => n.saturating_sub(1) as usize,
        };
        let msg_id = ids[next].clone();
        let session_id = d.session_id.clone();
        let seq = if self.detail.as_ref().is_some_and(|d| d.staged) {
            self.detail
                .as_ref()
                .and_then(|d| d.message_seq(&msg_id))
                .unwrap_or(0)
        } else {
            self.query_conn
                .as_ref()
                .and_then(|conn| atrain_core::listing::message_seq(conn, &session_id, &msg_id).ok())
                .unwrap_or(0)
        };
        if let Some(d) = self.detail.as_mut() {
            d.offset = (seq / crate::tui::detail::PAGE).max(0) * crate::tui::detail::PAGE;
            d.reload_page(self.query_conn.as_ref());
            if let Some(i) = crate::tui::search::locate_message_in_page(&d.messages, &msg_id) {
                d.selected = i;
            }
        }
        self.scroll_detail_to_selection();
    }

    /// Keys owned by the session drawer (P5-4).
    fn on_detail_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};
        if key.code == KeyCode::Esc {
            // Esc while editing the in-session filter cancels the input;
            // otherwise it closes the drawer.
            if self.detail.as_ref().is_some_and(|d| d.filter_inputting) {
                if let Some(d) = self.detail.as_mut() {
                    d.filter_inputting = false;
                }
                return true;
            }
            self.detail = None;
            return !self.quit;
        }
        // In-session search input: printable keys type the filter.
        if self.detail.as_ref().is_some_and(|d| d.filter_inputting) {
            match key.code {
                KeyCode::Enter => {
                    if let Some(d) = self.detail.as_mut() {
                        d.filter_inputting = false;
                    }
                    self.apply_drawer_filter();
                }
                KeyCode::Backspace => {
                    if let Some(d) = self.detail.as_mut() {
                        d.filter.pop();
                    }
                }
                KeyCode::Char(c) => {
                    if let Some(d) = self.detail.as_mut() {
                        d.filter.push(c);
                    }
                }
                _ => {}
            }
            return true;
        }
        // Scroll keys follow panel focus: up/down move the focused panel
        // (selection in the message list, scroll offset in the content
        // panel); PageUp/PageDown page the focused panel by a viewport.
        // n/p page through the message database pages regardless of focus.
        let content_vp = crate::tui::render::drawer_content_viewport(self.term_height);
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                if let Some(d) = self.detail.as_mut() {
                    d.move_focused(1, content_vp);
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if let Some(d) = self.detail.as_mut() {
                    d.move_focused(-1, content_vp);
                }
            }
            KeyCode::PageDown => {
                if let Some(d) = self.detail.as_mut() {
                    d.page_focused(false, content_vp);
                }
            }
            KeyCode::PageUp => {
                if let Some(d) = self.detail.as_mut() {
                    d.page_focused(true, content_vp);
                }
            }
            KeyCode::Char(' ') | KeyCode::Enter => {
                if let Some(i) = self.detail.as_ref().map(|d| d.selected) {
                    // Ensure parts loaded before toggling expansion (staged
                    // sessions read from their fragment; sealed ones need
                    // the query DB).
                    if let Some(d) = self.detail.as_mut() {
                        d.parts_for(self.query_conn.as_ref(), i);
                    }
                    self.detail_as_mut().toggle_expand(i);
                }
                self.scroll_detail_to_selection();
            }
            KeyCode::Char('c') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some(i) = self.detail.as_ref().map(|d| d.selected) {
                    self.detail_as_mut().toggle_canonical(i);
                }
            }
            KeyCode::Char('/') => {
                if let Some(d) = self.detail.as_mut() {
                    d.filter_inputting = true;
                }
            }
            KeyCode::Char('n') if self.detail.as_ref().is_some_and(|d| !d.filter.is_empty()) => {
                self.walk_drawer_match(1);
            }
            KeyCode::Char('p') if self.detail.as_ref().is_some_and(|d| !d.filter.is_empty()) => {
                self.walk_drawer_match(-1);
            }
            KeyCode::Char('n') => {
                self.detail_as_mut().next_page();
                if let Some(d) = self.detail.as_mut() {
                    d.reload_page(self.query_conn.as_ref());
                }
                self.scroll_detail_to_selection();
            }
            KeyCode::Char('p') => {
                self.detail_as_mut().prev_page();
                if let Some(d) = self.detail.as_mut() {
                    d.reload_page(self.query_conn.as_ref());
                }
                self.scroll_detail_to_selection();
            }
            _ => {}
        }
        !self.quit
    }

    /// Scroll the drawer's panels so the selected message stays in view.
    /// `msg_scroll` is the first visible row in the top message-list panel;
    /// `content_scroll` is the first visible line in the bottom content
    /// panel.
    fn scroll_detail_to_selection(&mut self) {
        let Some(d) = self.detail.as_mut() else {
            return;
        };
        if d.canonical.is_some() {
            return; // the canonical inspector owns the scroll instead
        }
        d.ensure_selected_visible(crate::tui::detail::MSG_VIEWPORT);
        // Content panel: a fresh selection starts at its top.
        d.content_scroll = 0;
    }

    fn detail_as_mut(&mut self) -> &mut DetailState {
        // detail is always Some while the drawer is open (keys route there).
        self.detail.get_or_insert_with(|| DetailState {
            session_id: String::new(),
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
            error: Some("no session open".into()),
            staged: false,
            fragment: None,
            filter: String::new(),
            filter_inputting: false,
            match_ids: Vec::new(),
        })
    }

    /// Keys owned by the links list view: move commits, open their messages.
    fn on_links_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::KeyCode;
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.links_sel = self.links_sel.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let n = self.links.by_commit.len();
                if n > 0 {
                    self.links_sel = (self.links_sel + 1).min(n - 1);
                }
            }
            KeyCode::Enter => self.open_commit_detail(),
            _ => {}
        }
        true
    }

    /// Open the session drawer on a commit's mentioning messages: the
    /// drawer's left panel lists them, the right shows the selected one.
    pub fn open_commit_detail(&mut self) {
        let entries: Vec<(String, Vec<(String, String)>)> = self
            .links
            .by_commit
            .iter()
            .map(|(sha, ids)| (sha.clone(), ids.clone()))
            .collect();
        let Some((sha, ids)) = entries.get(self.links_sel) else {
            self.status = "no linked commits".into();
            return;
        };
        if let Err(e) = self.ensure_query_conn() {
            self.status = format!("query db unavailable: {e}");
            return;
        }
        let Some(conn) = self.query_conn.as_ref() else {
            self.status = "query db unavailable".into();
            return;
        };
        let rows = match atrain_core::listing::message_rows_by_ids(conn, ids) {
            Ok(rows) if !rows.is_empty() => rows,
            Ok(_) => {
                self.status = "linked messages are not sealed".into();
                return;
            }
            Err(e) => {
                self.status = format!("links query failed: {e}");
                return;
            }
        };
        let short = &sha[..7.min(sha.len())];
        self.status = format!("commit {short}: {} message(s)", rows.len());
        self.detail = Some(DetailState {
            session_id: rows[0].session_id.clone(),
            title: Some(format!("commit {short}")),
            total: rows.len() as u64,
            offset: 0,
            messages: rows,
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
    }

    /// Keys owned by the sessions list view (P5-3).
    fn on_sessions_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};
        match key.code {
            KeyCode::Esc => self.view = View::Dashboard,
            KeyCode::Char('/') => {
                self.sessions.inputting = true;
            }
            KeyCode::Down | KeyCode::Char('j') => self.sessions.move_sel(1),
            KeyCode::Up | KeyCode::Char('k') => self.sessions.move_sel(-1),
            KeyCode::PageDown | KeyCode::Char('n') => {
                self.sessions.next_page();
                self.reload_sessions();
            }
            KeyCode::PageUp | KeyCode::Char('p') => {
                self.sessions.prev_page();
                self.reload_sessions();
            }
            KeyCode::Char('o') => {
                self.sessions.cycle_sort();
                self.reload_sessions();
            }
            KeyCode::Char('c') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.sessions.cycle_source();
                self.reload_sessions();
            }
            KeyCode::Char('a') => {
                self.sessions.cycle_author();
                self.reload_sessions();
            }
            KeyCode::Enter => {
                if let Some(row) = self.sessions.selected_session().cloned() {
                    self.open_detail(&row.session_id, row.title.clone(), row.staged);
                }
            }
            _ => {}
        }
        !self.quit
    }

    /// Run a confirmed action on a worker thread and stream its progress to
    /// the UI. The event loop stays responsive; `drain_progress` applies the
    /// updates. Quitting mid-operation is allowed (scans are resumable, seal
    /// and rebuild are idempotent); the detached worker then dies with the
    /// process.
    fn run_confirmed(&mut self, action: ConfirmAction) {
        let Some(repo) = self.repo.clone() else {
            self.status = "no repo open".into();
            return;
        };
        let (tx, rx) = mpsc::channel();
        // The progress dialog shows what is starting until the first real
        // update lands; results and progress both live in dialogs, so the
        // status line is never used for either.
        let op = match action {
            ConfirmAction::Scan => "stage",
            ConfirmAction::Seal => "seal",
            ConfirmAction::SavePush => "save",
            ConfirmAction::QueryRebuild => "rebuild",
            ConfirmAction::Verify => "verify",
            ConfirmAction::DoctorFix => "doctor",
            ConfirmAction::PruneCache => "prune",
        };
        self.progress = Some(atrain_core::progress::Progress {
            op,
            item: "starting…".into(),
            done: 0,
            total: None,
        });
        self.running = Some((action, rx));
        std::thread::spawn(move || {
            // Adapter shipping progress updates over the channel. Sends
            // after quit are dropped silently (`let _ =`).
            struct Sender(mpsc::Sender<OpMsg>);
            impl ProgressSink for Sender {
                fn report(&mut self, p: &Progress) {
                    let _ = self.0.send(OpMsg::Progress(p.clone()));
                }
            }
            let mut sink = Sender(tx.clone());
            let result = execute_action(&repo, action, Some(&mut sink));
            let _ = tx.send(OpMsg::Done(result));
        });
    }

    /// Apply the outcome of a finished operation: status line, query-cache
    /// invalidation, and the refreshes the pre-thread version did inline.
    fn finish_action(&mut self, action: ConfirmAction, result: Result<String, String>) {
        self.running = None;
        self.progress = None;
        // Invalidate the cached query connection when the archive may
        // have changed (harmless when nothing changed: it reopens lazily).
        if result.is_ok()
            && matches!(
                action,
                ConfirmAction::Scan | ConfirmAction::Seal | ConfirmAction::SavePush
            )
        {
            self.query_conn = None;
        }
        let status = match result {
            Ok(s) => s,
            Err(e) => e,
        };
        // The result belongs to a popup dialog, not the status line.
        self.action_result = Some(status);
        if matches!(
            action,
            ConfirmAction::Scan | ConfirmAction::Seal | ConfirmAction::SavePush
        ) {
            self.refresh_quiet();
        }
        if matches!(
            action,
            ConfirmAction::DoctorFix
                | ConfirmAction::Verify
                | ConfirmAction::QueryRebuild
                | ConfirmAction::PruneCache
        ) && let Some(repo) = self.repo.clone()
        {
            self.maintenance.refresh(&repo);
        }
    }

    /// Apply pending progress/completion messages from the running
    /// operation. Returns true when something changed (the event loop then
    /// redraws). `Done` finalizes via `finish_action`.
    pub fn drain_progress(&mut self) -> bool {
        let Some((action, rx)) = self.running.as_ref() else {
            return false;
        };
        let action = *action;
        // Keep only the latest message: progress updates are transient and
        // `Done` is always sent last.
        let mut latest = None;
        while let Ok(msg) = rx.try_recv() {
            latest = Some(msg);
        }
        match latest {
            Some(OpMsg::Progress(p)) => {
                self.progress = Some(p);
                true
            }
            Some(OpMsg::Done(result)) => {
                self.finish_action(action, result);
                true
            }
            None => false,
        }
    }

    /// Show a transient toast (auto-expires after [`TOAST_DURATION`]).
    pub fn show_toast(&mut self, message: impl Into<String>) {
        self.toast = Some(Toast {
            message: message.into(),
            expires: Instant::now() + TOAST_DURATION,
        });
    }

    /// Drop the toast once it has expired. Returns `true` when the toast
    /// state changed (so the event loop knows a redraw is warranted).
    pub fn expire_toast(&mut self) -> bool {
        if self.toast.as_ref().is_some_and(Toast::expired) {
            self.toast = None;
            true
        } else {
            false
        }
    }

    /// Ask for confirmation before an action (P5-6/P5-8 rule).
    pub fn request_confirm(&mut self, action: ConfirmAction) {
        self.confirm = Some(Confirm {
            action,
            prompt: match action {
                ConfirmAction::Scan => "Stage configured sources into staging?".into(),
                ConfirmAction::Seal => "Seal staged sessions into a shard?".into(),
                ConfirmAction::SavePush => {
                    "Seal (if staged) and commit the archive to Git (no push)?".into()
                }
                ConfirmAction::QueryRebuild => "Rebuild the query DB from all shards?".into(),
                ConfirmAction::Verify => "Verify every indexed shard?".into(),
                ConfirmAction::DoctorFix => "Run doctor checks and apply safe repairs?".into(),
                ConfirmAction::PruneCache => {
                    "Prune the disposable local cache (.atrain/cache)?".into()
                }
            },
        });
    }
}

/// Run a confirmed action to completion, reporting progress through `sink`.
/// `Ok` carries the success status line, `Err` the failure message.
fn execute_action(
    repo: &Repo,
    action: ConfirmAction,
    sink: Option<&mut dyn ProgressSink>,
) -> Result<String, String> {
    match action {
        ConfirmAction::QueryRebuild => {
            atrain_core::query::QueryDb::rebuild_with_progress(repo, sink)
                .map(|stats| {
                    format!(
                        "rebuilt query db: {} shards, {} sessions",
                        stats.shards_applied, stats.sessions
                    )
                })
                .map_err(|e| format!("rebuild failed: {e}"))
        }
        ConfirmAction::Verify => verify_action(repo, sink),
        ConfirmAction::Scan => atrain_core::pipeline::run_with_progress(repo, None, sink, None)
            .map(|report| {
                format!(
                    "stage: {} discovered, {} staged new, {} appended ({} incremental), {} skipped, {} outside repo",
                    report.discovered,
                    report.new_sessions,
                    report.appended,
                    report.incremental,
                    report.skipped,
                    report.outside_repo
                )
            })
            .map_err(|e| format!("stage failed: {e}")),
        ConfirmAction::Seal => {
            let report = atrain_core::seal::seal_staged_with_progress(repo, None, false, sink, None)
                .map_err(|e| format!("seal failed: {e}"))?;
            let mut msg = format!(
                "sealed {} session(s) into {} shard(s): {} -> {} bytes",
                report.sessions_sealed,
                report.shards.len(),
                report.uncompressed_bytes,
                report.compressed_bytes
            );
            // Mention-map regeneration mirrors `atrain seal` (auto, best effort).
            match atrain_core::links::run_if_sealed(&repo.root, None) {
                Ok(Some(r)) => msg.push_str(&format!(
                    "; links: {} message(s) -> {} commit(s)",
                    r.messages, r.commits
                )),
                Ok(None) => {}
                Err(e) => msg.push_str(&format!("; links skipped: {e}")),
            }
            Ok(msg)
        }
        ConfirmAction::DoctorFix => atrain_core::doctor::run(repo, true)
            .map(|report| {
                let failed = report.checks.iter().filter(|c| !c.ok).count();
                format!(
                    "doctor: {} check(s), {failed} failed, {} warning(s)",
                    report.checks.len(),
                    report.warnings.len()
                )
            })
            .map_err(|e| format!("doctor failed: {e}")),
        ConfirmAction::PruneCache => atrain_core::doctor::prune_cache(repo)
            .map(|(files, bytes)| format!("pruned cache: {files} file(s), {bytes} bytes"))
            .map_err(|e| format!("prune failed: {e}")),
        ConfirmAction::SavePush => {
            // Explicit, never automatic: the user confirmed. save()
            // commits locally; the TUI never pushes (decisions.md).
            atrain_core::save::save_with_progress(repo, false, false, sink)
                .map(|report| {
                    if report.no_op {
                        "save: nothing to commit".to_string()
                    } else {
                        format!(
                            "save: {} shard(s) committed ({}), lfs objects: {}",
                            report.shard_paths.len(),
                            &report.commit[..8.min(report.commit.len())],
                            report.lfs_objects
                        )
                    }
                })
                .map_err(|e| format!("save failed: {e}"))
        }
    }
}

/// Verify every indexed shard, reporting per-shard progress through `sink`.
fn verify_action(repo: &Repo, mut sink: Option<&mut dyn ProgressSink>) -> Result<String, String> {
    let entries = atrain_core::catalog::read_entries::<atrain_core::catalog::ShardIndexEntry>(
        &repo.index_path(),
    )
    .map_err(|e| format!("verify failed: {e}"))?;
    let mut bad = 0;
    let total = entries.len() as u64;
    for (idx, e) in entries.iter().enumerate() {
        if let Some(sink) = sink.as_deref_mut() {
            sink.report(&Progress {
                op: "verify",
                item: e.shard_id.clone(),
                done: idx as u64 + 1,
                total: Some(total),
            });
        }
        let path = repo.root.join(&e.path);
        if atrain_core::archive::verify_shard_file(repo, &path, Some(&e.file_sha256), None).is_err()
        {
            bad += 1;
        }
    }
    Ok(format!("verified {} shard(s), {bad} bad", entries.len()))
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEvent, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    use crossterm::event::KeyCode;

    #[test]
    fn toast_shows_and_expires() {
        let mut app = App::new();
        assert!(app.toast.is_none());
        app.show_toast("copied!");
        assert_eq!(app.toast.as_ref().unwrap().message, "copied!");
        // Fresh toast: nothing expires yet.
        assert!(!app.expire_toast());
        assert!(app.toast.is_some());
        // Simulate the deadline passing.
        app.toast.as_mut().unwrap().expires = Instant::now() - Duration::from_secs(1);
        assert!(app.expire_toast());
        assert!(app.toast.is_none());
        // Idempotent: no toast left to expire.
        assert!(!app.expire_toast());
    }

    /// A detail state with `n` collapsed messages (built by hand, no DB).
    fn manual_detail(n: usize) -> crate::tui::detail::DetailState {
        use atrain_core::listing::MessageRow;
        let messages: Vec<MessageRow> = (0..n)
            .map(|i| MessageRow {
                id: format!("m{i}"),
                session_id: "s0".into(),
                seq: i as i64,
                role: "user".into(),
                timestamp: 0,
                model_id: None,
                input_tokens: None,
                output_tokens: None,
                cost_usd: None,
                metadata_json: None,
            })
            .collect();
        crate::tui::detail::DetailState {
            session_id: "s0".into(),
            title: None,
            total: n as u64,
            offset: 0,
            messages,
            parts: std::collections::HashMap::new(),
            tool_calls: std::collections::HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: std::collections::HashSet::new(),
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
    fn drawer_owns_keys_esc_closes_and_view_switch_closes() {
        let mut app = App::new();
        app.view = View::Sessions;
        app.detail = Some(manual_detail(20));
        // Keys belong to the drawer: j moves the message selection.
        app.on_key(key(KeyCode::Char('j')));
        assert_eq!(app.detail.as_ref().unwrap().selected, 1);
        // Esc closes the drawer but keeps the view underneath.
        app.on_key(key(KeyCode::Esc));
        assert!(app.detail.is_none());
        assert_eq!(app.view, View::Sessions);
        // Reopen; switching views closes it.
        app.detail = Some(manual_detail(20));
        app.on_key(key(KeyCode::Char('4')));
        assert_eq!(app.view, View::Search);
        assert!(app.detail.is_none());
    }

    #[test]
    fn drawer_scroll_follows_selection() {
        let mut app = App::new();
        app.detail = Some(manual_detail(20));
        // With the two-panel drawer, j/k moves the message selection in
        // the top panel and content_scroll is reset to 0 on selection
        // change. content_scroll is controlled by mouse wheel only.
        for _ in 0..19 {
            app.on_key(key(KeyCode::Char('j')));
        }
        let d = app.detail.as_ref().unwrap();
        assert_eq!(d.selected, 19);
        assert_eq!(d.content_scroll, 0);
        // Back to the top.
        for _ in 0..19 {
            app.on_key(key(KeyCode::Char('k')));
        }
        let d = app.detail.as_ref().unwrap();
        assert_eq!(d.selected, 0);
        assert_eq!(d.content_scroll, 0);
    }

    #[test]
    fn drawer_tab_cycles_panel_focus_and_keys_follow_it() {
        let mut app = App::new();
        app.detail = Some(manual_detail(20));
        // Initially the message list (panel 0) has focus.
        assert_eq!(app.detail.as_ref().unwrap().panel_focus, 0);
        // Tab moves focus to the content panel (panel 1).
        app.on_key(key(KeyCode::Tab));
        assert_eq!(app.detail.as_ref().unwrap().panel_focus, 1);
        // With content focused, j scrolls the content instead of moving
        // the message selection.
        app.on_key(key(KeyCode::Char('j')));
        let d = app.detail.as_ref().unwrap();
        assert_eq!(d.content_scroll, 1);
        assert_eq!(d.selected, 0);
        // BackTab returns focus to the message list.
        app.on_key(key(KeyCode::BackTab));
        assert_eq!(app.detail.as_ref().unwrap().panel_focus, 0);
        // With the message list focused again, j moves the selection.
        app.on_key(key(KeyCode::Char('j')));
        let d = app.detail.as_ref().unwrap();
        assert_eq!(d.selected, 1);
        assert_eq!(d.content_scroll, 0); // reset by selection change
    }

    #[test]
    fn commits_tab_lists_commits_and_open_needs_query_db() {
        let mut app = App::new();
        let mut by_message = std::collections::BTreeMap::new();
        by_message.insert(
            atrain_core::links::message_key("s-1", "m-1"),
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
            vec![("s-1".to_string(), "m-1".to_string())],
        );
        app.links = atrain_core::links::LinksData {
            by_message,
            by_commit,
            subjects: std::collections::BTreeMap::new(),
        };
        assert!(app.on_key(key(KeyCode::Char('c'))));
        assert_eq!(app.view, View::Commits);
        // j/k move the commit list; Enter without a query db explains itself.
        app.on_key(key(KeyCode::Char('j')));
        assert_eq!(app.links_sel, 0); // clamped: single commit
        app.on_key(key(KeyCode::Enter));
        assert!(app.detail.is_none());
        assert!(app.status.contains("query db unavailable"));
    }

    #[test]
    fn links_enter_connects_query_db_on_first_use() {
        // Regression: entering the Commits tab without visiting Sessions used
        // to leave the query connection unopened ("query db unavailable").
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
        std::fs::write(
            dir.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let mut app = App::new();
        app.open_repo(dir.path().to_path_buf());
        app.goto(View::Commits);
        let mut by_commit = std::collections::BTreeMap::new();
        by_commit.insert("a".repeat(40), vec![("s-1".to_string(), "m-1".to_string())]);
        app.links = atrain_core::links::LinksData {
            by_message: std::collections::BTreeMap::new(),
            by_commit,
            subjects: std::collections::BTreeMap::new(),
        };
        app.on_key(key(KeyCode::Enter));
        // Connection opened on first use; the message is simply not sealed.
        assert!(app.query_conn.is_some());
        assert!(app.detail.is_none());
        assert!(app.status.contains("not sealed"), "{}", app.status);
    }

    #[test]
    fn starts_on_dashboard_and_quit_keys_work() {
        let mut app = App::new();
        assert_eq!(app.view, View::Dashboard);
        assert!(app.on_key(key(KeyCode::Char('s'))));
        assert_eq!(app.view, View::Sessions);
        // Esc returns to dashboard.
        assert!(app.on_key(key(KeyCode::Esc)));
        assert_eq!(app.view, View::Dashboard);
        // q quits from dashboard.
        assert!(!app.on_key(key(KeyCode::Char('q'))));
        assert!(app.quit);
        // Ctrl+C always quits.
        let mut app = App::new();
        app.view = View::Stats;
        assert!(!app.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
    }

    #[test]
    fn q_quits_from_every_view() {
        for view in [View::Dashboard, View::Sessions, View::Search, View::Stats] {
            let mut app = App::new();
            app.view = view;
            assert!(
                !app.on_key(key(KeyCode::Char('q'))),
                "q should quit from {view:?}"
            );
            assert!(app.quit);
        }
        // Esc still goes back instead of quitting.
        let mut app = App::new();
        app.view = View::Stats;
        assert!(app.on_key(key(KeyCode::Esc)));
        assert_eq!(app.view, View::Dashboard);
        assert!(!app.quit);
        // While the search input is typing, q goes into the query.
        let mut app = App::new();
        app.view = View::Search;
        app.search.inputting = true;
        assert!(app.on_key(key(KeyCode::Char('q'))));
        assert!(!app.quit);
        assert!(app.search.query.contains('q'));
    }

    #[test]
    fn help_overlay_toggles_and_closes() {
        let mut app = App::new();
        assert!(app.on_key(key(KeyCode::Char('?'))));
        assert!(app.help_open);
        // While help is open, view switches are ignored.
        app.on_key(key(KeyCode::Char('s')));
        assert_eq!(app.view, View::Dashboard);
        assert!(app.on_key(key(KeyCode::Esc)));
        assert!(!app.help_open);
    }

    #[test]
    fn help_opens_from_every_view_and_the_drawer() {
        // Every view answers `?` — the bottom hint line promises it.
        for view in [View::Dashboard, View::Sessions, View::Search, View::Stats] {
            let mut app = App::new();
            app.view = view;
            assert!(app.on_key(key(KeyCode::Char('?'))), "{view:?}");
            assert!(app.help_open, "{view:?}");
        }

        // …including with the session drawer open.
        let mut app = App::new();
        app.detail = Some(manual_detail(3));
        assert!(app.on_key(key(KeyCode::Char('?'))));
        assert!(app.help_open);

        // A typing input keeps `?` for its query instead of opening help.
        let mut app = App::new();
        app.view = View::Search;
        app.search.inputting = true;
        assert!(app.on_key(key(KeyCode::Char('?'))));
        assert!(!app.help_open);
        assert!(app.search.query.contains('?'));
    }

    #[test]
    fn tab_bar_cycling_and_number_keys() {
        let mut app = App::new();
        // When detail is closed, Tab cycles session selection within the
        // current tab (Sessions view). From other tabs, Tab has no effect
        // on the view (stays on the same view).
        // If detail is open, Tab closes it first.
        // Tab/BackTab no longer cycles through 6 views globally.
        // Assert that Tab does NOT change the view to Sessions globally.
        assert_eq!(app.view, View::Dashboard);
        // Press Tab - if detail is closed, it moves session selection.
        // If detail is open, it closes it.
        let _ = app.on_key(key(KeyCode::Tab));
        // View should stay on Dashboard since there's no detail open and
        // we're not globally cycling tabs.
        assert_eq!(app.view, View::Dashboard);
        // BackTab also stays on Dashboard.
        let _ = app.on_key(key(KeyCode::BackTab));
        assert_eq!(app.view, View::Dashboard);
        // Number keys still jump directly; they match the tab-bar order.
        app.on_key(key(KeyCode::Char('1')));
        assert_eq!(app.view, View::Dashboard);
        app.on_key(key(KeyCode::Char('5')));
        assert_eq!(app.view, View::Stats);
        // Letters still work.
        app.on_key(key(KeyCode::Char('d')));
        assert_eq!(app.view, View::Dashboard);
        assert_eq!(View::TABS[0].tab_key(), '1');
        assert_eq!(View::TABS[3].tab_key(), '4');
    }

    #[test]
    fn confirmation_flow() {
        let mut app = App::new();
        app.request_confirm(ConfirmAction::QueryRebuild);
        assert!(app.confirm.is_some());
        // 'n' cancels.
        app.on_key(key(KeyCode::Char('n')));
        assert!(app.confirm.is_none());
        assert_eq!(app.status, "cancelled");
        // 'y' without a repo just reports.
        app.request_confirm(ConfirmAction::Verify);
        app.on_key(key(KeyCode::Char('y')));
        assert!(app.confirm.is_none());
        assert!(app.status.contains("no repo"));
    }

    #[test]
    fn confirmed_action_runs_on_worker_thread() {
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
        assert!(app.running.is_none());
        app.request_confirm(ConfirmAction::Seal);
        app.on_key(key(KeyCode::Char('y')));
        // The action runs on a worker thread; view switching is ignored
        // while it runs.
        assert!(app.running.is_some());
        app.on_key(key(KeyCode::Char('s')));
        assert_eq!(app.view, View::Dashboard, "input ignored while running");
        // Drain until the worker reports Done.
        for _ in 0..600 {
            app.drain_progress();
            if app.running.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.running.is_none(), "seal completed");
        assert!(app.progress.is_none());
        assert!(
            app.action_result.as_deref().unwrap().contains("sealed"),
            "{:?}",
            app.action_result
        );
    }

    #[test]
    fn drain_progress_is_a_noop_when_nothing_runs() {
        let mut app = App::new();
        assert!(!app.drain_progress());
        assert!(app.progress.is_none());
    }

    #[test]
    fn missing_repo_is_a_status_not_a_crash() {
        let mut app = App::new();
        app.open_repo(PathBuf::from("/nonexistent/atrain/repo"));
        assert!(app.repo.is_none());
        assert!(app.status.contains("no repo"));
    }
}
