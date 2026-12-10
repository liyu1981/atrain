#![allow(dead_code)]
//! TUI application state (Phase 5).
//!
//! `App` owns the view stack, key handling, and data snapshots. It never
//! performs archive writes itself: mutating operations (seal/save/verify/
//! rebuild) go through `atrain-core` service functions and require explicit
//! confirmation (decisions.md: the TUI never auto-pushes).

use std::path::PathBuf;

use atrain_core::config::Repo;
use atrain_core::query::QueryConnection;
use atrain_core::status::{StatsSnapshot, StatusSnapshot};

use crate::tui::actions::ActionsState;
use crate::tui::detail::DetailState;
use crate::tui::maintenance::MaintenanceState;
use crate::tui::search::SearchState;
use crate::tui::sessions::SessionsState;

/// Top-level views. The help overlay is orthogonal (a bool on `App`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    /// Archive/staging/query status (P5-2).
    #[default]
    Dashboard,
    /// Filterable session list (P5-3).
    Sessions,
    /// One session's timeline (P5-4).
    Detail,
    /// FTS search (P5-5).
    Search,
    /// Scan/seal/save control surface (P5-6).
    Actions,
    /// Stats rollups and archive budget (P5-7).
    Stats,
    /// Maintenance/doctor operations (P5-8).
    Maintenance,
}

impl View {
    pub fn title(&self) -> &'static str {
        match self {
            View::Dashboard => "Dashboard",
            View::Sessions => "Sessions",
            View::Detail => "Session detail",
            View::Search => "Search",
            View::Actions => "Scan / Seal / Save",
            View::Stats => "Stats & budget",
            View::Maintenance => "Maintenance",
        }
    }
}

/// Application state.
pub struct App {
    /// Repository root (None until resolved; dashboard shows guidance).
    pub repo: Option<Repo>,
    pub repo_root: PathBuf,
    pub view: View,
    /// Help overlay visibility.
    pub help_open: bool,
    /// Status/error line shown in the footer.
    pub status: String,
    /// Set when the app should quit.
    pub quit: bool,
    /// Pending confirmation prompt (Actions/Maintenance operations).
    pub confirm: Option<Confirm>,
    /// Latest status snapshot for the dashboard (P5-2), refreshed on `r`.
    pub status_snapshot: Option<StatusSnapshot>,
    /// Errors from the last refresh (source health, P5-2).
    pub errors: Vec<String>,
    /// Sessions list view state (P5-3).
    pub sessions: SessionsState,
    /// Session detail view state (P5-4).
    pub detail: Option<DetailState>,
    /// Search view state (P5-5).
    pub search: SearchState,
    /// Scan/Seal/Save control surface state (P5-6).
    pub actions: ActionsState,
    /// Stats/budget snapshot (P5-7), same source as `atrain stats --json`.
    pub stats_snapshot: Option<StatsSnapshot>,
    /// Maintenance view state (P5-8).
    pub maintenance: MaintenanceState,
    /// Lazily-opened query DB connection (the UI reads only the query
    /// layer; the DB auto-materializes if missing).
    pub query_conn: Option<QueryConnection>,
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
            status: String::new(),
            quit: false,
            confirm: None,
            status_snapshot: None,
            errors: Vec::new(),
            sessions: SessionsState::default(),
            detail: None,
            search: SearchState::default(),
            actions: ActionsState::default(),
            stats_snapshot: None,
            maintenance: MaintenanceState::default(),
            query_conn: None,
        }
    }

    /// Re-run the sessions listing (SQL filter/sort/page), connecting the
    /// query DB on first use.
    pub fn reload_sessions(&mut self) {
        if self.query_conn.is_none() {
            let Some(repo) = self.repo.clone() else {
                return;
            };
            match atrain_core::query::QueryDb::connect(&repo) {
                Ok(conn) => self.query_conn = Some(conn),
                Err(e) => {
                    self.sessions.error = Some(e.to_string());
                    return;
                }
            }
        }
        if let Some(conn) = self.query_conn.as_ref() {
            self.sessions.reload(conn);
        }
    }

    /// Try to open the repo at `root`; failures land in the status line
    /// instead of crashing the TUI.
    pub fn open_repo(&mut self, root: PathBuf) {
        match Repo::resolve(Some(&root)) {
            Ok(repo) => {
                self.repo_root = root;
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

        // Confirmation prompts own the keyboard while open.
        if self.confirm.is_some() {
            match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    let action = self.confirm.take().map(|c| c.action);
                    if let Some(a) = action {
                        self.run_confirmed(a);
                        self.actions.last_result = Some(self.status.clone());
                        if matches!(
                            a,
                            ConfirmAction::Scan | ConfirmAction::Seal | ConfirmAction::SavePush
                        ) {
                            self.refresh_quiet();
                        }
                        if matches!(
                            a,
                            ConfirmAction::DoctorFix
                                | ConfirmAction::Verify
                                | ConfirmAction::QueryRebuild
                                | ConfirmAction::PruneCache
                        ) {
                            self.maintenance.last_result = Some(self.status.clone());
                            if let Some(repo) = self.repo.clone() {
                                self.maintenance.refresh(&repo);
                            }
                        }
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
        // Global view-switching keys work from any view. Function keys always
        // navigate; letter keys are suppressed while the search input owns
        // the keyboard.
        match key.code {
            KeyCode::Char('d') | KeyCode::F(1)
                if self.view != View::Dashboard
                    && !(self.view == View::Search
                        && self.search.inputting
                        && key.code == KeyCode::Char('d')) =>
            {
                self.view = View::Dashboard;
                return !self.quit;
            }
            KeyCode::Char('s') | KeyCode::F(2)
                if self.view != View::Sessions
                    && !(self.view == View::Search
                        && self.search.inputting
                        && key.code == KeyCode::Char('s')) =>
            {
                self.view = View::Sessions;
                self.reload_sessions();
                return !self.quit;
            }
            KeyCode::Char('f') | KeyCode::F(3)
                if self.view != View::Search
                    && !(self.view == View::Search
                        && self.search.inputting
                        && key.code == KeyCode::Char('f')) =>
            {
                self.view = View::Search;
                self.search.inputting = self.search.hits.is_empty();
                if !self.search.inputting {
                    self.run_search();
                }
                return !self.quit;
            }
            KeyCode::Char('a') | KeyCode::F(4)
                if self.view != View::Actions
                    && !(self.view == View::Search
                        && self.search.inputting
                        && key.code == KeyCode::Char('a')) =>
            {
                self.view = View::Actions;
                return !self.quit;
            }
            KeyCode::Char('t') | KeyCode::F(5)
                if self.view != View::Stats
                    && !(self.view == View::Search
                        && self.search.inputting
                        && key.code == KeyCode::Char('t')) =>
            {
                self.view = View::Stats;
                self.refresh_quiet();
                return !self.quit;
            }
            KeyCode::Char('m') | KeyCode::F(6)
                if self.view != View::Maintenance
                    && !(self.view == View::Search
                        && self.search.inputting
                        && key.code == KeyCode::Char('m')) =>
            {
                self.view = View::Maintenance;
                if let Some(repo) = self.repo.clone() {
                    self.maintenance.refresh(&repo);
                }
                return !self.quit;
            }
            _ => {}
        }

        if self.view == View::Search {
            return self.on_search_key(key);
        }
        if self.view == View::Sessions {
            return self.on_sessions_key(key);
        }
        if self.view == View::Detail {
            return self.on_detail_key(key);
        }
        if self.view == View::Actions {
            return self.on_actions_key(key);
        }
        if self.view == View::Maintenance {
            return self.on_maintenance_key(key);
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Char('c')
                if key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                self.quit = true
            }
            KeyCode::Char('q') | KeyCode::Esc => {
                // Esc goes up a level; q quits from the top view.
                if self.view == View::Dashboard {
                    self.quit = true;
                } else {
                    self.view = View::Dashboard;
                }
            }
            KeyCode::Char('?') | KeyCode::Char('h') => self.help_open = true,
            KeyCode::Char('d') | KeyCode::F(1) => self.view = View::Dashboard,
            KeyCode::Char('s') | KeyCode::F(2) => {
                self.view = View::Sessions;
                self.reload_sessions();
            }
            KeyCode::Char('f') | KeyCode::F(3) => {
                self.view = View::Search;
                self.search.inputting = self.search.hits.is_empty();
                if !self.search.inputting {
                    self.run_search();
                }
            }
            KeyCode::Char('a') | KeyCode::F(4) => self.view = View::Actions,
            KeyCode::Char('t') | KeyCode::F(5) => {
                self.view = View::Stats;
                self.refresh_quiet();
            }
            KeyCode::Char('m') | KeyCode::F(6) => {
                self.view = View::Maintenance;
                if let Some(repo) = self.repo.clone() {
                    self.maintenance.refresh(&repo);
                }
            }
            KeyCode::Char('r') => {
                self.refresh();
                if self.view == View::Stats {
                    self.refresh_quiet();
                }
            }
            _ => {}
        }
        !self.quit
    }

    /// Cheap refresh: re-collect the status snapshot (used by `r` and on
    /// dashboard entry).
    pub fn refresh(&mut self) {
        if let Some(repo) = &self.repo {
            match atrain_core::status::snapshot(repo) {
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
        }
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

    /// Keys owned by the maintenance view (P5-8).
    fn on_maintenance_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crate::tui::maintenance::OPS;
        use crossterm::event::KeyCode;
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => {
                let cur = self.maintenance.selected as isize + 1;
                self.maintenance.selected = cur.clamp(0, OPS.len() as isize - 1) as usize;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                let cur = self.maintenance.selected as isize - 1;
                self.maintenance.selected = cur.clamp(0, OPS.len() as isize - 1) as usize;
            }
            KeyCode::Enter => {
                let (_, action) = OPS[self.maintenance.selected];
                self.request_confirm(action);
            }
            _ => {}
        }
        !self.quit
    }

    /// Keys owned by the scan/seal/save view (P5-6).
    fn on_actions_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::KeyCode;
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.actions.move_sel(1),
            KeyCode::Up | KeyCode::Char('k') => self.actions.move_sel(-1),
            KeyCode::Enter => {
                let (_, action) = self.actions.selected_action();
                self.request_confirm(action);
            }
            _ => {}
        }
        !self.quit
    }

    /// Run the search query against the query layer.
    pub fn run_search(&mut self) {
        if self.query_conn.is_none() {
            self.reload_sessions();
        }
        if let Some(conn) = self.query_conn.as_ref() {
            self.search.run(conn);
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
            KeyCode::Enter => {
                // Jump to the hit's session and select its message.
                if let Some(hit) = self.search.selected_hit().cloned() {
                    let title = hit.session_title.clone();
                    let msg_id = hit.message_id.clone();
                    // Locate the message's seq to page the detail view.
                    let seq = self
                        .query_conn
                        .as_ref()
                        .and_then(|conn| atrain_core::listing::message_seq(conn, &msg_id).ok())
                        .unwrap_or(0);
                    self.open_detail(&hit.session_id, title);
                    if let (Some(d), Some(conn)) = (self.detail.as_mut(), self.query_conn.as_ref())
                    {
                        d.offset =
                            (seq / crate::tui::detail::PAGE).max(0) * crate::tui::detail::PAGE;
                        d.reload_page(conn);
                        if let Some(i) =
                            crate::tui::search::locate_message_in_page(&d.messages, &msg_id)
                        {
                            d.selected = i;
                        }
                    }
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

    /// Open the detail view for a session (P5-4).
    pub fn open_detail(&mut self, session_id: &str, title: Option<String>) {
        self.view = View::Detail;
        if self.query_conn.is_none() {
            self.reload_sessions(); // ensures the connection exists
        }
        match self.query_conn.as_ref() {
            Some(conn) => self.detail = Some(DetailState::open(conn, session_id, title)),
            None => self.status = "query db unavailable; cannot open detail".into(),
        }
    }

    /// Keys owned by the detail view (P5-4).
    fn on_detail_key(&mut self, key: crossterm::event::KeyEvent) -> bool {
        use crossterm::event::{KeyCode, KeyModifiers};
        if key.code == KeyCode::Esc {
            self.detail = None;
            self.view = View::Sessions;
            return !self.quit;
        }
        let conn = match self.query_conn.as_ref() {
            Some(c) => c,
            None => return !self.quit,
        };
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.detail_as_mut().move_sel(1),
            KeyCode::Up | KeyCode::Char('k') => self.detail_as_mut().move_sel(-1),
            KeyCode::Char(' ') | KeyCode::Enter => {
                if let Some(i) = self.detail.as_ref().map(|d| d.selected) {
                    // Ensure parts loaded before toggling expansion.
                    if let Some(d) = self.detail.as_mut() {
                        d.parts_for(conn, i);
                    }
                    self.detail_as_mut().toggle_expand(i);
                }
            }
            KeyCode::Char('c') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some(i) = self.detail.as_ref().map(|d| d.selected) {
                    self.detail_as_mut().toggle_canonical(i);
                }
            }
            KeyCode::PageDown | KeyCode::Char('n') => {
                self.detail_as_mut().next_page();
                if let (Some(conn), Some(d)) = (self.query_conn.as_ref(), self.detail.as_mut()) {
                    d.reload_page(conn);
                }
            }
            KeyCode::PageUp | KeyCode::Char('p') => {
                self.detail_as_mut().prev_page();
                if let (Some(conn), Some(d)) = (self.query_conn.as_ref(), self.detail.as_mut()) {
                    d.reload_page(conn);
                }
            }
            _ => {}
        }
        !self.quit
    }

    fn detail_as_mut(&mut self) -> &mut DetailState {
        // detail is always Some once the view is Detail.
        self.detail.get_or_insert_with(|| DetailState {
            session_id: String::new(),
            title: None,
            total: 0,
            offset: 0,
            messages: Vec::new(),
            parts: std::collections::HashMap::new(),
            selected: 0,
            expanded: std::collections::HashSet::new(),
            canonical: None,
            error: Some("no session open".into()),
        })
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
            KeyCode::Enter => {
                if let Some(row) = self.sessions.selected_session().cloned() {
                    self.open_detail(&row.session_id, row.title.clone());
                }
            }
            _ => {}
        }
        !self.quit
    }

    /// Execute a confirmed action through the core service layer.
    fn run_confirmed(&mut self, action: ConfirmAction) {
        let Some(repo) = self.repo.clone() else {
            self.status = "no repo open".into();
            return;
        };
        self.status = match action {
            ConfirmAction::QueryRebuild => match atrain_core::query::QueryDb::rebuild(&repo) {
                Ok(stats) => format!(
                    "rebuilt query db: {} shards, {} sessions",
                    stats.shards_applied, stats.sessions
                ),
                Err(e) => format!("rebuild failed: {e}"),
            },
            ConfirmAction::Verify => match atrain_core::catalog::read_entries::<
                atrain_core::catalog::ShardIndexEntry,
            >(&repo.index_path())
            {
                Ok(entries) => {
                    let mut bad = 0;
                    for e in &entries {
                        let path = repo.root.join(&e.path);
                        if atrain_core::archive::verify_shard_file(
                            &repo,
                            &path,
                            Some(&e.file_sha256),
                            None,
                        )
                        .is_err()
                        {
                            bad += 1;
                        }
                    }
                    format!("verified {} shard(s), {bad} bad", entries.len())
                }
                Err(e) => format!("verify failed: {e}"),
            },
            ConfirmAction::Scan => match atrain_core::pipeline::run(&repo, None) {
                Ok(report) => {
                    self.query_conn = None; // catalog may have changed
                    format!(
                        "scan: {} discovered, {} staged new, {} appended, {} skipped",
                        report.discovered, report.new_sessions, report.appended, report.skipped
                    )
                }
                Err(e) => format!("scan failed: {e}"),
            },
            ConfirmAction::Seal => match atrain_core::seal::seal_staged(&repo, None, false) {
                Ok(report) => {
                    self.query_conn = None;
                    format!(
                        "sealed {} session(s) into {} shard(s): {} -> {} bytes",
                        report.sessions_sealed,
                        report.shards.len(),
                        report.uncompressed_bytes,
                        report.compressed_bytes
                    )
                }
                Err(e) => format!("seal failed: {e}"),
            },
            ConfirmAction::DoctorFix => match atrain_core::doctor::run(&repo, true) {
                Ok(report) => {
                    let failed = report.checks.iter().filter(|c| !c.ok).count();
                    format!(
                        "doctor: {} check(s), {failed} failed, {} warning(s)",
                        report.checks.len(),
                        report.warnings.len()
                    )
                }
                Err(e) => format!("doctor failed: {e}"),
            },
            ConfirmAction::PruneCache => match atrain_core::doctor::prune_cache(&repo) {
                Ok((files, bytes)) => format!("pruned cache: {files} file(s), {bytes} bytes"),
                Err(e) => format!("prune failed: {e}"),
            },
            ConfirmAction::SavePush => {
                // Explicit, never automatic: the user confirmed. save()
                // commits locally; the TUI never pushes (decisions.md).
                match atrain_core::save::save(&repo, false, false) {
                    Ok(report) if report.no_op => "save: nothing to commit".to_string(),
                    Ok(report) => {
                        self.query_conn = None;
                        format!(
                            "save: {} shard(s) committed ({}), lfs objects: {}",
                            report.shard_paths.len(),
                            &report.commit[..8.min(report.commit.len())],
                            report.lfs_objects
                        )
                    }
                    Err(e) => format!("save failed: {e}"),
                }
            }
        };
    }

    /// Ask for confirmation before an action (P5-6/P5-8 rule).
    pub fn request_confirm(&mut self, action: ConfirmAction) {
        self.confirm = Some(Confirm {
            action,
            prompt: match action {
                ConfirmAction::Scan => "Scan configured sources into staging?".into(),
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
    fn missing_repo_is_a_status_not_a_crash() {
        let mut app = App::new();
        app.open_repo(PathBuf::from("/nonexistent/atrain/repo"));
        assert!(app.repo.is_none());
        assert!(app.status.contains("no repo"));
    }
}
