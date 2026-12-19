//! Session drawer state (P5-4, drawer since the card refresh).
//!
//! Virtualized timeline: only a page of messages is loaded at a time, and
//! parts are loaded lazily per message (cached, full text — the drawer
//! wraps it instead of truncating). Collapsible parts, a canonical
//! inspector (raw metadata JSON of the selected message) and a line scroll
//! offset are included. Sealed sessions read from the query layer; staged
//! (not yet sealed) sessions read from their staging fragment instead.

use std::collections::{HashMap, HashSet};

pub fn message_key(session_id: &str, message_id: &str) -> String {
    format!("{session_id}\0{message_id}")
}

pub fn tool_call_key(session_id: &str, tool_call_id: &str) -> String {
    format!("{session_id}\0{tool_call_id}")
}

use atrain_core::listing::{MessageRow, PartRow};
use atrain_core::query::QueryConnection;
use atrain_core::staging::{SessionFragment, StagingStore};

/// Messages loaded per page.
pub const PAGE: i64 = 25;

/// The drawer's two scrollable panels. The focused panel owns the scroll
/// keys (up/down, PageUp/PageDown) and the wheel scrolls the hovered panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    /// Top panel: the message list (selection-driven; it scrolls with the
    /// selection).
    Messages,
    /// Bottom panel: the selected message's content (scroll-driven).
    Content,
}

/// Rows visible in the messages panel (panel height minus borders); keep
/// in sync with `render::DRAWER_MSG_PANEL_H`.
pub const MSG_VIEWPORT: usize = 6;

pub struct DetailState {
    pub session_id: String,
    pub title: Option<String>,
    pub total: u64,
    pub offset: i64,
    /// Current page of messages.
    pub messages: Vec<MessageRow>,
    /// Parts cache keyed by `message_key(session_id, message_id)` (loaded
    /// on demand via `parts_for`).
    pub parts: HashMap<String, Vec<PartRow>>,
    /// Tool-call parts referenced by cached parts (keyed by tool_call_id):
    /// tool results carry the id of the call they answer, so the drawer
    /// can show what a result came from.
    pub tool_calls: HashMap<String, PartRow>,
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
    /// True when the session is staged-only (read from the fragment, not
    /// the query DB).
    pub staged: bool,
    /// The staging fragment backing a staged session (None otherwise).
    pub fragment: Option<SessionFragment>,
    /// In-session search: substring filter text (empty = off).
    pub filter: String,
    /// True while the filter input is being edited.
    pub filter_inputting: bool,
    /// Message ids matching the filter, in message order (recomputed on
    /// Enter; n/p walk them).
    pub match_ids: Vec<String>,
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
            tool_calls: HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
            staged: false,
            fragment: None,
            filter: String::new(),
            filter_inputting: false,
            match_ids: Vec::new(),
        };
        st.total = atrain_core::listing::session_message_count(conn, session_id).unwrap_or(0);
        st.reload_page(Some(conn));
        st
    }

    /// Open a staged (not yet sealed) session: messages and parts come from
    /// the staging fragment instead of the query DB.
    pub fn open_staged(
        store: &StagingStore,
        session_id: &str,
        title: Option<String>,
    ) -> Result<DetailState, atrain_core::Error> {
        let Some(fragment) = store.read_fragment(session_id)? else {
            return Err(atrain_core::Error::Config(format!(
                "session {session_id} is not staged"
            )));
        };
        let messages = atrain_core::listing::fragment_message_rows(&fragment);
        let total = messages.len() as u64;
        Ok(DetailState {
            session_id: session_id.into(),
            title,
            total,
            offset: 0,
            messages,
            parts: HashMap::new(),
            tool_calls: HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
            staged: true,
            fragment: Some(fragment),
            filter: String::new(),
            filter_inputting: false,
            match_ids: Vec::new(),
        })
    }

    /// Seq of a message in this session (staged sessions only: from the
    /// fragment). Used to page the drawer to a search hit's message.
    pub fn message_seq(&self, msg_id: &str) -> Option<i64> {
        if !self.staged {
            return None;
        }
        self.fragment.as_ref().and_then(|f| {
            atrain_core::listing::fragment_message_rows(f)
                .into_iter()
                .find(|m| m.id == msg_id)
                .map(|m| m.seq)
        })
    }

    /// Re-fetch the current page of messages. Staged sessions page their
    /// fragment in memory; sealed sessions need the query DB connection.
    pub fn reload_page(&mut self, conn: Option<&QueryConnection>) {
        if self.staged {
            let all = match &self.fragment {
                Some(f) => atrain_core::listing::fragment_message_rows(f),
                None => Vec::new(),
            };
            self.total = all.len() as u64;
            let start = self.offset.max(0) as usize;
            self.messages = all.into_iter().skip(start).take(PAGE as usize).collect();
            self.selected = self.selected.min(self.messages.len().saturating_sub(1));
            self.msg_scroll = 0;
            self.error = None;
            return;
        }
        let Some(conn) = conn else {
            // No connection to reload from (a hand-built detail without a
            // query DB): keep the page as it is rather than fail the drawer.
            return;
        };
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
    /// Staged sessions read parts from their fragment (no DB needed).
    pub fn parts_for(&mut self, conn: Option<&QueryConnection>, i: usize) -> &[PartRow] {
        let Some(msg) = self.messages.get(i) else {
            return &[];
        };
        let key = message_key(&msg.session_id, &msg.id);
        if !self.parts.contains_key(&key) {
            // Full text: the drawer wraps part text to its width instead of
            // truncating it to a preview.
            let parts = if self.staged {
                self.fragment
                    .as_ref()
                    .map(|f| atrain_core::listing::fragment_part_rows(f, &msg.id, usize::MAX))
                    .unwrap_or_default()
            } else if let Some(conn) = conn {
                atrain_core::listing::message_parts(conn, &msg.session_id, &msg.id, usize::MAX)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            self.parts.insert(key.clone(), parts);
            // Tool results reference their tool call by id: preload those
            // calls so the drawer can show what a result came from.
            let ids: Vec<String> = self.parts[&key]
                .iter()
                .filter_map(|p| p.tool_call_id.clone())
                .collect();
            for id in ids {
                let call = if self.staged {
                    self.fragment
                        .as_ref()
                        .and_then(|f| atrain_core::listing::fragment_tool_call(f, &id))
                } else {
                    conn.and_then(|c| {
                        atrain_core::listing::tool_call_by_id(c, &msg.session_id, &id)
                            .ok()
                            .flatten()
                    })
                };
                if let Some(call) = call {
                    self.tool_calls
                        .entry(tool_call_key(&msg.session_id, &id))
                        .or_insert(call);
                }
            }
        }
        self.parts.get(&key).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Borrow parts for message `i` without loading (None if not cached).
    /// Keyed like `parts_for`: session-scoped, since message ids repeat
    /// across sessions.
    pub fn cached_parts(&self, i: usize) -> Option<&Vec<PartRow>> {
        self.messages
            .get(i)
            .and_then(|m| self.parts.get(&message_key(&m.session_id, &m.id)))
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

    /// The panel that owns the scroll keys.
    pub fn focused_panel(&self) -> Panel {
        if self.panel_focus == 1 {
            Panel::Content
        } else {
            Panel::Messages
        }
    }

    /// Move keyboard/mouse focus to `panel`.
    pub fn set_panel(&mut self, panel: Panel) {
        self.panel_focus = match panel {
            Panel::Messages => 0,
            Panel::Content => 1,
        };
    }

    /// Move the focused panel by `delta` rows (see `move_panel`).
    pub fn move_focused(&mut self, delta: isize, content_viewport: usize) {
        let panel = self.focused_panel();
        self.move_panel(panel, delta, content_viewport);
    }

    /// Move one panel by `delta` rows, regardless of focus: the message
    /// list moves its selection (keeping it visible and resetting the
    /// content scroll); the content panel scrolls its offset. The canonical
    /// inspector replaces both panels, so it always scrolls.
    pub fn move_panel(&mut self, panel: Panel, delta: isize, _content_viewport: usize) {
        if self.canonical.is_some() {
            self.scroll_content(delta);
            return;
        }
        match panel {
            Panel::Messages => {
                if delta != 0 && !self.messages.is_empty() {
                    self.move_sel(delta);
                    self.ensure_selected_visible(MSG_VIEWPORT);
                    // New selection: the content panel starts at its top.
                    self.content_scroll = 0;
                }
            }
            Panel::Content => self.scroll_content(delta),
        }
    }

    /// Page the focused panel by one viewport (`up` = PageUp).
    pub fn page_focused(&mut self, up: bool, content_viewport: usize) {
        let content = self.canonical.is_some() || self.focused_panel() == Panel::Content;
        let step = if content {
            content_viewport.max(1) as isize
        } else {
            MSG_VIEWPORT as isize
        };
        let delta = if up { -step } else { step };
        self.move_focused(delta, content_viewport);
    }

    /// Scroll the content panel by `delta` rows (clamped at 0).
    fn scroll_content(&mut self, delta: isize) {
        if delta >= 0 {
            self.content_scroll = self.content_scroll.saturating_add(delta as usize);
        } else {
            self.content_scroll = self.content_scroll.saturating_sub((-delta) as usize);
        }
    }

    /// Scroll the message list so the selected row stays in view.
    ///
    /// The panel shares its last inner row with the scroll indicators: when
    /// the list is scrolled (`msg_scroll > 0`) the renderer prepends the
    /// "▲ more above" row, so only `viewport - 1` message rows render. The
    /// selection must stay inside that reduced window, otherwise it is
    /// clipped just below the display (the "selected row one line off-screen"
    /// bug).
    pub fn ensure_selected_visible(&mut self, viewport: usize) {
        if self.selected < self.msg_scroll {
            self.msg_scroll = self.selected;
        } else if self.selected >= self.msg_scroll.saturating_add(viewport) {
            self.msg_scroll = self.selected.saturating_sub(viewport.saturating_sub(1));
        }
        // ▲ indicator row: when scrolled, keep the selection within the first
        // `viewport - 1` rows of the window.
        if self.msg_scroll > 0
            && self
                .selected
                .saturating_sub(self.msg_scroll)
                .saturating_add(1)
                >= viewport
        {
            self.msg_scroll = self.selected.saturating_sub(viewport.saturating_sub(2));
        }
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
            tool_calls: HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
            staged: false,
            fragment: None,
            filter: String::new(),
            filter_inputting: false,
            match_ids: Vec::new(),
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
            tool_calls: HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: HashSet::new(),
            canonical: None,
            content_scroll: 0,
            panel_focus: 0,
            error: None,
            staged: false,
            fragment: None,
            filter: String::new(),
            filter_inputting: false,
            match_ids: Vec::new(),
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

    fn drawer_msgs(n: usize) -> DetailState {
        DetailState {
            session_id: "s".into(),
            title: None,
            total: n as u64,
            offset: 0,
            messages: (0..n).map(|i| msg(&format!("m{i}"), i as i64)).collect(),
            parts: HashMap::new(),
            tool_calls: HashMap::new(),
            selected: 0,
            msg_scroll: 0,
            expanded: HashSet::new(),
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
    fn panel_focus_routing() {
        let mut st = drawer_msgs(20);
        assert_eq!(st.focused_panel(), Panel::Messages);
        // Messages focused: movement moves the selection and keeps it
        // visible; the content scroll stays at 0.
        st.move_focused(1, 10);
        assert_eq!(st.selected, 1);
        for _ in 0..20 {
            st.move_focused(1, 10);
        }
        assert_eq!(st.selected, 19);
        assert!(st.msg_scroll > 0);
        // Content focused: movement scrolls the content only.
        st.set_panel(Panel::Content);
        st.move_focused(3, 10);
        assert_eq!(st.content_scroll, 3);
        assert_eq!(st.selected, 19);
        st.move_focused(-1, 10);
        assert_eq!(st.content_scroll, 2);
        // Moving back to the messages panel restores selection movement
        // and resets the content scroll.
        st.set_panel(Panel::Messages);
        st.move_focused(-1, 10);
        assert_eq!(st.selected, 18);
        assert_eq!(st.content_scroll, 0);
    }

    /// The message panel shares its last inner row with the scroll
    /// indicators: whenever the list is scrolled the ▲ row is prepended, so
    /// only `MSG_VIEWPORT - 1` message rows render. Walking the selection
    /// down (and back up) must never leave the selected row outside that
    /// window — the "selected row one line off-screen" bug.
    #[test]
    fn selected_row_never_leaves_the_rendered_window() {
        let n = 40;
        let mut st = drawer_msgs(n);
        // Mirrors render.rs: the ▲ indicator occupies one panel row when the
        // list is scrolled, shrinking the message window by one row.
        let assert_visible = |st: &DetailState| {
            let cap = if st.msg_scroll > 0 {
                MSG_VIEWPORT - 1
            } else {
                MSG_VIEWPORT
            };
            assert!(
                st.selected >= st.msg_scroll && st.selected < st.msg_scroll + cap,
                "selection {} outside window {}..{}",
                st.selected,
                st.msg_scroll,
                st.msg_scroll + cap
            );
        };
        assert_visible(&st);
        for _ in 0..n {
            st.move_focused(1, 10);
            assert_visible(&st);
        }
        assert_eq!(st.selected, n - 1);
        for _ in 0..n {
            st.move_focused(-1, 10);
            assert_visible(&st);
        }
        assert_eq!(st.selected, 0);
        assert_eq!(st.msg_scroll, 0);
    }

    #[test]
    fn page_keys_page_the_focused_panel() {
        let mut st = drawer_msgs(40);
        // Messages focused: PageDown moves the selection one viewport.
        st.page_focused(false, 10);
        assert_eq!(st.selected, MSG_VIEWPORT);
        st.page_focused(true, 10);
        assert_eq!(st.selected, 0);
        // Content focused: PageDown scrolls one content viewport.
        st.set_panel(Panel::Content);
        st.page_focused(false, 10);
        assert_eq!(st.content_scroll, 10);
        st.page_focused(true, 10);
        assert_eq!(st.content_scroll, 0);
        // The canonical inspector always scrolls, whatever the focus.
        st.set_panel(Panel::Messages);
        st.toggle_canonical(0);
        st.page_focused(false, 10);
        assert_eq!(st.content_scroll, 10);
    }

    #[test]
    fn open_staged_reads_messages_and_parts_from_the_fragment() {
        use atrain_core::config::Repo;
        use atrain_core::model::{
            MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionRecord,
        };
        use atrain_core::staging::{SessionFragment, StagingStore};
        use serde_json::Map;

        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("atrain")).unwrap();
        std::fs::write(
            tmp.path().join("atrain").join("atrain.toml"),
            "manifest_version = 1\n",
        )
        .unwrap();
        let repo = Repo::open(tmp.path()).unwrap();
        repo.ensure_local_dirs().unwrap();
        let store = StagingStore::new(&repo).unwrap();
        let frag = SessionFragment {
            session_id: "g1".into(),
            records: vec![
                Record::Session(SessionRecord {
                    v: RECORD_VERSION,
                    id: "g1".into(),
                    source_id: "src".into(),
                    source_kind: "pig".into(),
                    project_id: None,
                    external_id: None,
                    parent_session_id: None,
                    root_session_id: None,
                    title: Some("Staged session".into()),
                    cwd: Some("/home/dev/proj".into()),
                    agent: None,
                    model_provider: Some("example".into()),
                    model_id: Some("model-a".into()),
                    started_at: 100,
                    ended_at: None,
                    tokens: None,
                    cost: None,
                    raw_path: None,
                    raw_hash: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Message(MessageRecord {
                    v: RECORD_VERSION,
                    id: "g1-m0".into(),
                    session_id: "g1".into(),
                    external_id: None,
                    seq: 0,
                    parent_id: None,
                    role: "user".into(),
                    timestamp: 100,
                    model_provider: None,
                    model_id: None,
                    stop_reason: None,
                    duration_ms: None,
                    tokens: None,
                    cost: None,
                    response_id: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
                Record::Part(PartRecord {
                    v: RECORD_VERSION,
                    id: "g1-m0-p0".into(),
                    message_id: "g1-m0".into(),
                    session_id: "g1".into(),
                    seq: 0,
                    kind: PartKind::Text,
                    text: Some("hello staged".into()),
                    media_id: None,
                    tool_call_id: None,
                    tool_name: None,
                    arguments: None,
                    is_error: None,
                    duration_ms: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                }),
            ],
        };
        store.write_fragment(&frag).unwrap();

        let mut st = DetailState::open_staged(&store, "g1", Some("t".into())).unwrap();
        assert!(st.staged);
        assert_eq!(st.total, 1);
        assert_eq!(st.messages.len(), 1);
        assert_eq!(st.messages[0].id, "g1-m0");
        assert_eq!(st.messages[0].role, "user");
        // Parts load from the fragment without a DB connection.
        let parts = st.parts_for(None, 0);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].text.as_deref(), Some("hello staged"));
        // The canonical inspector works off the row.
        st.toggle_canonical(0);
        let c = st.canonical.clone().unwrap();
        assert!(c.contains("\"role\": \"user\""));
        // message_seq resolves for jump-to-hit.
        assert_eq!(st.message_seq("g1-m0"), Some(0));
        // A session that isn't staged is an error, not a panic.
        assert!(DetailState::open_staged(&store, "nope", None).is_err());
    }
}
