//! Search view state (P5-5).
//!
//! Runs FTS queries through `atrain_core::search` (query layer only),
//! paginates hits, and jumps to the correct detail row on Enter: the hit's
//! message is located in the detail timeline and selected. Sealed sessions
//! come from the query DB; staged (not yet sealed) sessions are matched
//! against their fragments and appended after the DB hits.

use atrain_core::query::QueryConnection;
use atrain_core::search::{SearchHit, SearchRequest};
use atrain_core::staging::StagingStore;

/// Hits per page in the results list.
pub const PAGE: u64 = 20;

#[derive(Default)]
pub struct SearchState {
    pub query: String,
    pub inputting: bool,
    pub hits: Vec<SearchHit>,
    pub total: u64,
    pub offset: u64,
    pub selected: usize,
    pub error: Option<String>,
}

impl SearchState {
    /// Run the query (empty query = match-all browse). Staged sessions are
    /// matched against their fragments and appended after the DB hits.
    pub fn run(&mut self, conn: &QueryConnection, store: Option<&StagingStore>) {
        let req = SearchRequest {
            query: if self.query.trim().is_empty() {
                "*".into()
            } else {
                self.query.clone()
            },
            limit: Some(PAGE),
            offset: Some(self.offset),
            ..Default::default()
        };
        let result = match store {
            Some(store) => atrain_core::search::search_with_staged(conn, store, &req),
            None => atrain_core::search::search(conn, &req),
        };
        match result {
            Ok(hits) => {
                let count_req = SearchRequest {
                    query: req.query.clone(),
                    ..Default::default()
                };
                self.total = match store {
                    Some(store) => {
                        atrain_core::search::count_matches_with_staged(conn, store, &count_req)
                            .unwrap_or(0)
                    }
                    None => atrain_core::search::count_matches(conn, &count_req).unwrap_or(0),
                };
                self.hits = hits;
                self.selected = self.selected.min(self.hits.len().saturating_sub(1));
                self.error = None;
            }
            Err(e) => {
                self.hits = Vec::new();
                self.total = 0;
                self.error = Some(e.to_string());
            }
        }
    }

    pub fn next_page(&mut self) {
        if self.offset + PAGE < self.total {
            self.offset += PAGE;
            self.selected = 0;
        }
    }

    pub fn prev_page(&mut self) {
        self.offset = self.offset.saturating_sub(PAGE);
        self.selected = 0;
    }

    pub fn move_sel(&mut self, delta: isize) {
        if self.hits.is_empty() {
            self.selected = 0;
            return;
        }
        let cur = self.selected as isize + delta;
        self.selected = cur.clamp(0, self.hits.len() as isize - 1) as usize;
    }

    pub fn selected_hit(&self) -> Option<&SearchHit> {
        self.hits.get(self.selected)
    }
}

/// Locate a hit's message within the detail timeline: the message's index
/// on its page, given the detail state's current offset. Returns None when
/// the message is on a different page (caller pages until found).
pub fn locate_message_in_page(
    messages: &[atrain_core::listing::MessageRow],
    message_id: &str,
) -> Option<usize> {
    messages.iter().position(|m| m.id == message_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locate_message() {
        let mk = |id: &str| atrain_core::listing::MessageRow {
            id: id.into(),
            session_id: "s".into(),
            seq: 0,
            role: "user".into(),
            timestamp: 0,
            model_id: None,
            input_tokens: None,
            output_tokens: None,
            cost_usd: None,
            metadata_json: None,
        };
        let msgs = vec![mk("a"), mk("b"), mk("c")];
        assert_eq!(locate_message_in_page(&msgs, "b"), Some(1));
        assert_eq!(locate_message_in_page(&msgs, "z"), None);
    }

    #[test]
    fn paging_and_selection() {
        let mut st = SearchState {
            total: 45,
            ..Default::default()
        };
        st.next_page();
        st.next_page();
        assert_eq!(st.offset, 40);
        st.next_page();
        assert_eq!(st.offset, 40);
        st.prev_page();
        assert_eq!(st.offset, 20);
        st.move_sel(3);
        assert_eq!(st.selected, 0);
        assert!(st.selected_hit().is_none());
    }
}
