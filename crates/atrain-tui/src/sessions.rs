//! Sessions list view state (P5-3).
//!
//! Data comes only from the query layer (`listing::list_sessions`), never
//! from shard scans. Pagination is SQL LIMIT/OFFSET; the fuzzy filter runs
//! client-side over the loaded page so typing stays instant while the
//! 10k-row list never loads fully.

use atrain_core::listing::{SessionFilter, SessionRow, SortOrder};

/// How many rows to fetch per page.
pub const PAGE_SIZE: usize = 20;

/// Subsequence fuzzy match: every char of `needle` appears in `haystack`
/// (case-insensitive), in order. Empty needle matches everything.
pub fn fuzzy_match(needle: &str, haystack: &str) -> bool {
    let mut it = haystack.chars().flat_map(|c| c.to_lowercase());
    for nc in needle.chars().flat_map(|c| c.to_lowercase()) {
        match it.find(|&h| h == nc) {
            Some(_) => {}
            None => return false,
        }
    }
    true
}

pub struct SessionsState {
    /// Current page rows (post-fuzzy-filter).
    pub rows: Vec<SessionRow>,
    /// Total rows matching the SQL filter (pre-pagination).
    pub total: u64,
    pub offset: u64,
    pub sort: SortOrder,
    pub filter: SessionFilter,
    /// Fuzzy filter text (`/` to edit).
    pub input: String,
    /// True while the filter input is being edited.
    pub inputting: bool,
    pub selected: usize,
    /// Source filter cycle: None = all, then pi, pig, opencode.
    pub source_cycle: usize,
    pub error: Option<String>,
}

impl Default for SessionsState {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            total: 0,
            offset: 0,
            sort: SortOrder::StartedDesc,
            filter: SessionFilter::default(),
            input: String::new(),
            inputting: false,
            selected: 0,
            source_cycle: 0,
            error: None,
        }
    }
}

const SOURCES: [&str; 3] = ["pi", "pig", "opencode"];

impl SessionsState {
    /// Re-run the SQL listing for the current filter/sort/offset.
    pub fn reload(&mut self, conn: &atrain_core::query::QueryConnection) {
        self.filter.source_kind = match self.source_cycle {
            0 => None,
            i => Some(SOURCES[(i - 1) % SOURCES.len()].to_string()),
        };
        let req = atrain_core::listing::ListRequest {
            filter: self.filter.clone(),
            sort: self.sort,
            limit: PAGE_SIZE as u64,
            offset: self.offset,
        };
        match atrain_core::listing::list_sessions(conn, &req) {
            Ok(rows) => {
                self.total = atrain_core::listing::count_sessions(conn, &self.filter)
                    .unwrap_or(rows.len() as u64);
                self.rows = rows;
                self.selected = self.selected.min(self.rows.len().saturating_sub(1));
                self.error = None;
            }
            Err(e) => {
                self.rows = Vec::new();
                self.total = 0;
                self.error = Some(e.to_string());
            }
        }
    }

    /// Rows after the client-side fuzzy filter (what the UI shows).
    pub fn visible(&self) -> Vec<&SessionRow> {
        if self.input.is_empty() {
            return self.rows.iter().collect();
        }
        self.rows
            .iter()
            .filter(|r| {
                let hay = format!(
                    "{} {} {}",
                    r.session_id,
                    r.title.as_deref().unwrap_or(""),
                    r.project_id.as_deref().unwrap_or("")
                );
                fuzzy_match(&self.input, &hay)
            })
            .collect()
    }

    pub fn cycle_sort(&mut self) {
        self.sort = match self.sort {
            SortOrder::StartedDesc => SortOrder::StartedAsc,
            SortOrder::StartedAsc => SortOrder::TitleAsc,
            SortOrder::TitleAsc => SortOrder::StartedDesc,
        };
    }

    pub fn cycle_source(&mut self) {
        self.source_cycle = (self.source_cycle + 1) % (SOURCES.len() + 1);
        self.offset = 0;
        self.selected = 0;
    }

    pub fn next_page(&mut self) {
        if self.offset + (PAGE_SIZE as u64) < self.total {
            self.offset += PAGE_SIZE as u64;
            self.selected = 0;
        }
    }

    pub fn prev_page(&mut self) {
        self.offset = self.offset.saturating_sub(PAGE_SIZE as u64);
        self.selected = 0;
    }

    pub fn move_sel(&mut self, delta: isize) {
        let n = self.visible().len();
        if n == 0 {
            self.selected = 0;
            return;
        }
        let cur = self.selected as isize + delta;
        self.selected = cur.clamp(0, n as isize - 1) as usize;
    }

    /// Selected session id (for opening the detail view), if any.
    pub fn selected_session(&self) -> Option<&SessionRow> {
        self.visible().get(self.selected).map(|r| *r as &SessionRow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_subsequence() {
        assert!(fuzzy_match("", "anything"));
        assert!(fuzzy_match("abc", "a-b-c"));
        assert!(fuzzy_match("AT", "Agent Trajectory"));
        assert!(fuzzy_match("abc", "a-b-c"));
        assert!(!fuzzy_match("axc", "cab"));
        assert!(!fuzzy_match("abc", "cab"));
        assert!(fuzzy_match("ü", "grüße"));
    }

    #[test]
    fn visible_applies_fuzzy() {
        let mk = |id: &str| SessionRow {
            session_id: id.into(),
            source_kind: "pi".into(),
            project_id: None,
            title: Some(format!("session about {id}")),
            cwd: None,
            agent: None,
            model_provider: None,
            model_id: None,
            started_at: 0,
            ended_at: None,
            cost_usd: None,
            message_count: 0,
            record_count: 0,
        };
        let mut st = SessionsState {
            rows: vec![mk("alpha"), mk("beta"), mk("gamma")],
            input: "bet".into(),
            ..Default::default()
        };
        assert_eq!(st.visible().len(), 1);
        st.input = "am".into(); // matches "gamma"? g-a-m-m-a yes subsequence
        assert_eq!(st.visible().len(), 1);
        st.input = String::new();
        assert_eq!(st.visible().len(), 3);
    }

    #[test]
    fn pagination_clamps() {
        let mut st = SessionsState {
            total: 45, // 3 pages of 20
            ..Default::default()
        };
        st.next_page();
        st.next_page();
        assert_eq!(st.offset, 40);
        st.next_page(); // no-op: would exceed
        assert_eq!(st.offset, 40);
        st.prev_page();
        assert_eq!(st.offset, 20);
        for _ in 0..5 {
            st.prev_page();
        }
        assert_eq!(st.offset, 0);
    }

    #[test]
    fn selection_moves_within_visible() {
        let mk = |id: &str| SessionRow {
            session_id: id.into(),
            source_kind: "pi".into(),
            project_id: None,
            title: None,
            cwd: None,
            agent: None,
            model_provider: None,
            model_id: None,
            started_at: 0,
            ended_at: None,
            cost_usd: None,
            message_count: 0,
            record_count: 0,
        };
        let mut st = SessionsState {
            rows: vec![mk("a"), mk("b"), mk("c")],
            ..Default::default()
        };
        st.move_sel(1);
        assert_eq!(st.selected, 1);
        st.move_sel(-5);
        assert_eq!(st.selected, 0);
        st.input = "zzz".into();
        st.move_sel(1); // empty visible: resets
        assert_eq!(st.selected, 0);
        assert!(st.selected_session().is_none());
    }

    #[test]
    fn sort_and_source_cycle() {
        let mut st = SessionsState::default();
        assert_eq!(st.sort, SortOrder::StartedDesc);
        st.cycle_sort();
        assert_eq!(st.sort, SortOrder::StartedAsc);
        st.cycle_sort();
        assert_eq!(st.sort, SortOrder::TitleAsc);
        st.cycle_sort();
        assert_eq!(st.sort, SortOrder::StartedDesc);
        st.cycle_source();
        st.cycle_source();
        st.cycle_source();
        st.cycle_source(); // wraps to all
        assert_eq!(st.source_cycle, 0);
    }
}
