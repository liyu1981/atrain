//! Sessions list view state (P5-3).
//!
//! Data comes from the query layer (`listing::list_sessions`) plus the
//! staging store for sessions that are scanned but not yet sealed; staged
//! rows are merged into the first page and marked `staged`. Never from
//! shard scans. Pagination is SQL LIMIT/OFFSET; the fuzzy filter runs
//! client-side over the loaded page so typing stays instant while the
//! 10k-row list never loads fully.

use atrain_core::listing::{SessionFilter, SessionRow, SortOrder};
use atrain_core::staging::StagingStore;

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
    /// Source filter cycle: None = all, then every known source kind.
    pub source_cycle: usize,
    /// Registered author hashes (manifest order); the committer cycle
    /// indexes into this list, 0 = all.
    pub authors: Vec<String>,
    /// Committer filter cycle: 0 = all, then one registered author each.
    pub author_cycle: usize,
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
            authors: Vec::new(),
            author_cycle: 0,
            error: None,
        }
    }
}

pub(crate) const SOURCES: [&str; 7] = [
    "pi",
    "pig",
    "opencode",
    "codex",
    "antigravity",
    "claude-code",
    "deepseek-harness",
];

/// Sort a merged page in memory like the SQL ORDER BY (staged rows never
/// pass through SQL). Ties break on session id for a stable display.
fn sort_rows(rows: &mut [SessionRow], sort: SortOrder) {
    use std::cmp::Ordering;
    rows.sort_by(|a, b| {
        match sort {
            SortOrder::StartedDesc => b.started_at.cmp(&a.started_at),
            SortOrder::StartedAsc => a.started_at.cmp(&b.started_at),
            SortOrder::TitleAsc => match (&a.title, &b.title) {
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (None, None) => Ordering::Equal,
                (Some(x), Some(y)) => x.cmp(y),
            },
        }
        .then_with(|| a.session_id.cmp(&b.session_id))
    });
}

impl SessionsState {
    /// Re-run the SQL listing for the current filter/sort/offset, merging in
    /// staged (not yet sealed) sessions on the first page. Staged rows are
    /// few, never in the query DB, and filtered in memory with the same
    /// predicates; the merged page is re-sorted so the current sort stays
    /// coherent.
    pub fn reload(
        &mut self,
        conn: &atrain_core::query::QueryConnection,
        store: Option<&StagingStore>,
    ) {
        self.filter.source_kind = match self.source_cycle {
            0 => None,
            i => Some(SOURCES[(i - 1) % SOURCES.len()].to_string()),
        };
        self.filter.author = if self.authors.is_empty() {
            None
        } else {
            match self.author_cycle {
                0 => None,
                i => Some(self.authors[(i - 1) % self.authors.len()].clone()),
            }
        };
        let req = atrain_core::listing::ListRequest {
            filter: self.filter.clone(),
            sort: self.sort,
            limit: PAGE_SIZE as u64,
            offset: self.offset,
        };
        match atrain_core::listing::list_sessions(conn, &req) {
            Ok(mut rows) => {
                // Staged sessions carry no committer attribution (the author
                // hash comes from the shard path at seal time), so a committer
                // filter excludes them rather than guessing.
                let staged_rows: Vec<SessionRow> = if self.filter.author.is_some() {
                    Vec::new()
                } else {
                    store
                        .map(|s| atrain_core::listing::staged_session_rows(s).unwrap_or_default())
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|r| atrain_core::listing::row_matches_filter(r, &self.filter))
                        .collect()
                };
                self.total = atrain_core::listing::count_sessions(conn, &self.filter)
                    .unwrap_or(rows.len() as u64)
                    + staged_rows.len() as u64;
                if self.offset == 0 && !staged_rows.is_empty() {
                    rows.extend(staged_rows);
                    sort_rows(&mut rows, self.sort);
                }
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

    /// Cycle the committer filter through the registered authors; no-op
    /// while no authors are registered.
    pub fn cycle_author(&mut self) {
        if self.authors.is_empty() {
            return;
        }
        self.author_cycle = (self.author_cycle + 1) % (self.authors.len() + 1);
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
            staged: false,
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
            staged: false,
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
        for _ in 0..SOURCES.len() {
            st.cycle_source();
        }
        st.cycle_source(); // wraps to all
        assert_eq!(st.source_cycle, 0);
        // The committer cycle is a no-op until authors are registered, then
        // wraps through all → authors → all.
        st.cycle_author();
        assert_eq!(st.author_cycle, 0);
        st.authors = vec!["aaaaaaaa".into(), "bbbbbbbb".into()];
        st.cycle_author();
        assert_eq!(st.author_cycle, 1);
        st.cycle_author();
        assert_eq!(st.author_cycle, 2);
        st.cycle_author();
        assert_eq!(st.author_cycle, 0);
    }

    #[test]
    fn reload_merges_staged_sessions_into_the_first_page() {
        use atrain_core::config::Repo;
        use atrain_core::model::{RECORD_VERSION, Record, SessionRecord};
        use atrain_core::query::QueryDb;
        use atrain_core::staging::{SessionFragment, StagingStore};
        use serde_json::Map;

        fn session_rec(id: &str, started: i64, kind: &str, title: &str) -> Record {
            Record::Session(SessionRecord {
                v: RECORD_VERSION,
                id: id.into(),
                source_id: "src".into(),
                source_kind: kind.into(),
                project_id: None,
                external_id: None,
                parent_session_id: None,
                root_session_id: None,
                title: Some(title.into()),
                cwd: None,
                agent: None,
                model_provider: None,
                model_id: None,
                started_at: started,
                ended_at: None,
                tokens: None,
                cost: None,
                raw_path: None,
                raw_hash: None,
                metadata: Map::new(),
                extra: Map::new(),
            })
        }

        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain").join("shards").join("00000000")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();
        repo.ensure_local_dirs().unwrap();

        // Sealed session (shard + rebuilt DB) and staged session (fragment).
        let written = atrain_core::archive::write_shard(
            &repo,
            "00000000",
            &[atrain_core::staging::SessionFragment {
                session_id: "s-sealed".into(),
                records: vec![session_rec("s-sealed", 200, "pi", "Sealed")],
            }],
        )
        .unwrap();
        atrain_core::catalog::append_entries(
            &repo.index_path(),
            &[atrain_core::catalog::ShardIndexEntry::from_written(
                &written[0],
            )],
        )
        .unwrap();
        QueryDb::rebuild(&repo).unwrap();
        // Connect after the rebuild: rebuild deletes and recreates the DB
        // file, so a connection opened earlier would see the stale file.
        let conn = QueryDb::connect(&repo).unwrap();

        let store = StagingStore::new(&repo).unwrap();
        store
            .write_fragment(&SessionFragment {
                session_id: "g-new".into(),
                records: vec![session_rec("g-new", 900, "pig", "Staged")],
            })
            .unwrap();

        let mut st = SessionsState::default();
        st.reload(&conn, Some(&store));
        assert!(st.error.is_none(), "{:?}", st.error);
        assert_eq!(st.total, 2);
        // Newest first; the staged row is merged and marked.
        assert_eq!(st.rows.len(), 2);
        assert_eq!(st.rows[0].session_id, "g-new");
        assert!(st.rows[0].staged);
        assert_eq!(st.rows[1].session_id, "s-sealed");
        assert!(!st.rows[1].staged);

        // The source cycle filters staged rows too.
        st.source_cycle = 1; // pi only
        st.reload(&conn, Some(&store));
        assert_eq!(st.rows.len(), 1);
        assert_eq!(st.rows[0].session_id, "s-sealed");
        assert_eq!(st.total, 1);

        // Without a staging store the list is DB-only (unchanged behavior).
        st.source_cycle = 0;
        st.reload(&conn, None);
        assert_eq!(st.rows.len(), 1);
        assert_eq!(st.total, 1);
    }
}
