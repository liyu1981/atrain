//! Session drawer state (P5-4, drawer since the card refresh).
//!
//! Virtualized timeline: only a page of messages is loaded at a time, and
//! parts are loaded lazily per message (cached, full text — the drawer
//! wraps it instead of truncating). Collapsible parts, a canonical
//! inspector (raw metadata JSON of the selected message) and a line scroll
//! offset are included. All data comes from the query layer.

use std::collections::{HashMap, HashSet};

use atrain_core::listing::{MessageRow, PartRow};
use atrain_core::query::QueryConnection;

/// Messages loaded per page.
pub const PAGE: i64 = 25;

pub struct DetailState {
    pub session_id: String,
    pub title: Option<String>,
    pub total: u64,
    pub offset: i64,
    /// Current page of messages.
    pub messages: Vec<MessageRow>,
    /// Parts cache keyed by message id (loaded on demand).
    pub parts: HashMap<String, Vec<PartRow>>,
    /// Selected message index within the page (top panel selection).
    pub selected: usize,
    /// Scroll offset within the top message-list panel (for scrollbar).
    pub msg_scroll: usize,
    /// Message ids whose parts are expanded (collapsible parts in bottom panel).
    pub expanded: HashSet<String>,
    /// Canonical inspector content for the selected message (`c` toggles).
    pub canonical: Option<String>,
    /// Scroll offset within the bottom content panel.
    pub content_scroll: usize,
    /// Which panel has focus: 0 = message list, 1 = content panel.
    pub panel_focus: usize,
    pub error: Option<String>,
}

impl DetailState {
    pub fn open(conn: &QueryConnection, session_id: &str, title: Option<String>) -> DetailState {
        let mut st = DetailState {
            session_id: session_id.into(),
            title,
            total: 0,
            offset: 0,
            messages: Vec::new(),
            parts: HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
        };
        st.total = atrain_core::listing::session_message_count(conn, session_id).unwrap_or(0);
        st.reload_page(conn);
        st
    }

    /// Re-fetch the current page of messages.
    pub fn reload_page(&mut self, conn: &QueryConnection) {
        match atrain_core::listing::session_messages(conn, &self.session_id, self.offset, PAGE) {
            Ok(msgs) => {
                self.messages = msgs;
                self.selected = self.selected.min(self.messages.len().saturating_sub(1));
                self.msg_scroll = 0;
                self.error = None;
            }
            Err(e) => {
                self.error = Some(e.to_string());
                self.messages = Vec::new();
            }
        }
    }

    /// Ensure parts for message index `i` are loaded; returns them.
    pub fn parts_for(&mut self, conn: &QueryConnection, i: usize) -> &[PartRow] {
        let Some(msg) = self.messages.get(i) else {
            return &[];
        };
        if !self.parts.contains_key(&msg.id) {
            // Full text: the drawer wraps part text to its width instead of
            // truncating it to a preview.
            let parts =
                atrain_core::listing::message_parts(conn, &msg.id, usize::MAX).unwrap_or_default();
            self.parts.insert(msg.id.clone(), parts);
        }
        self.parts.get(&msg.id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Borrow parts for message `i` without loading (None if not cached).
    pub fn cached_parts(&self, i: usize) -> Option<&Vec<PartRow>> {
        self.messages.get(i).and_then(|m| self.parts.get(&m.id))
    }

    /// Selected message row, if any.
    pub fn selected_message(&self) -> Option<&MessageRow> {
        self.messages.get(self.selected)
    }

    pub fn toggle_expand(&mut self, i: usize) {
        if let Some(m) = self.messages.get(i) {
            let id = m.id.clone();
            if !self.expanded.remove(&id) {
                self.expanded.insert(id);
            }
        }
    }

    /// Toggle the canonical inspector for message `i`: pretty-printed
    /// metadata + usage JSON (what the canonical record carries).
    pub fn toggle_canonical(&mut self, i: usize) {
        if self.canonical.is_some() {
            self.canonical = None;
            return;
        }
        let Some(m) = self.messages.get(i) else {
            return;
        };
        // The inspector is fresh content: start at its top.
        self.content_scroll = 0;
        let mut map = serde_json::Map::new();
        map.insert("id".into(), serde_json::json!(m.id));
        map.insert("session_id".into(), serde_json::json!(m.session_id));
        map.insert("seq".into(), serde_json::json!(m.seq));
        map.insert("role".into(), serde_json::json!(m.role));
        map.insert("timestamp".into(), serde_json::json!(m.timestamp));
        if let Some(v) = &m.model_id {
            map.insert("model_id".into(), serde_json::json!(v));
        }
        if let Some(v) = m.input_tokens {
            map.insert("input_tokens".into(), serde_json::json!(v));
        }
        if let Some(v) = m.output_tokens {
            map.insert("output_tokens".into(), serde_json::json!(v));
        }
        if let Some(v) = &m.cost_usd {
            map.insert("cost_usd".into(), serde_json::json!(v));
        }
        let parsed = m
            .metadata_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
        if let Some(v) = parsed {
            map.insert("metadata".into(), v);
        }
        self.canonical =
            Some(serde_json::to_string_pretty(&serde_json::Value::Object(map)).unwrap_or_default());
    }

    pub fn next_page(&mut self) {
        if (self.offset + PAGE) < self.total as i64 {
            self.offset += PAGE;
            self.selected = 0;
            self.msg_scroll = 0;
        }
    }

    pub fn prev_page(&mut self) {
        self.offset = (self.offset - PAGE).max(0);
        self.selected = 0;
        self.msg_scroll = 0;
    }

    pub fn move_sel(&mut self, delta: isize) {
        if self.messages.is_empty() {
            self.selected = 0;
            return;
        }
        let cur = self.selected as isize + delta;
        self.selected = cur.clamp(0, self.messages.len() as isize - 1) as usize;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, seq: i64) -> MessageRow {
        MessageRow {
            id: id.into(),
            session_id: "s".into(),
            seq,
            role: "user".into(),
            timestamp: 0,
            model_id: None,
            input_tokens: Some(3),
            output_tokens: None,
            cost_usd: None,
            metadata_json: Some(r#"{"k":"v"}"#.into()),
        }
    }

    #[test]
    fn expand_toggle_and_canonical() {
        let mut st = DetailState {
            session_id: "s".into(),
            title: None,
            total: 2,
            offset: 0,
            messages: vec![msg("m0", 0), msg("m1", 1)],
            parts: HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
        };
        st.toggle_expand(0);
        assert!(st.expanded.contains("m0"));
        st.toggle_expand(0);
        assert!(st.expanded.is_empty());
        st.toggle_canonical(0);
        let c = st.canonical.clone().unwrap();
        assert!(c.contains("\"role\": \"user\""));
        assert!(c.contains("\"input_tokens\": 3"));
        assert!(c.contains("\"k\": \"v\""));
        st.toggle_canonical(0);
        assert!(st.canonical.is_none());
    }

    #[test]
    fn paging_clamps() {
        let mut st = DetailState {
            session_id: "s".into(),
            title: None,
            total: 60,
            offset: 0,
            messages: vec![msg("m", 0)],
            parts: HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
        };
        st.next_page();
        st.next_page();
        assert_eq!(st.offset, 50);
        st.next_page();
        assert_eq!(st.offset, 50);
        st.prev_page();
        assert_eq!(st.offset, 25);
        st.move_sel(5);
        assert_eq!(st.selected, 0);
    }
}
