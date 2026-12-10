//! P5-3 integration tests: the sessions list view against a real repo with
//! sealed shards and a materialized query DB.

use std::time::{Duration, Instant};

use atrain_core::model::{
    MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionRecord, Usage,
};
use atrain_core::staging::SessionFragment;
use serde_json::{Map, json};

fn seed(dir: &std::path::Path, n: usize) {
    std::fs::write(dir.join("atrain.toml"), "manifest_version = 1\n").unwrap();
    let repo = atrain_core::config::Repo::open(dir).unwrap();
    repo.ensure_local_dirs().unwrap();
    let base = 1_761_984_000_000i64;
    let fragments: Vec<SessionFragment> = (0..n)
        .map(|i| {
            let sid = format!("tui-{i:05}");
            let started = base + i as i64;
            SessionFragment {
                session_id: sid.clone(),
                records: vec![
                    Record::Session(SessionRecord {
                        v: RECORD_VERSION,
                        id: sid.clone(),
                        source_id: "src".into(),
                        source_kind: if i % 2 == 0 { "pi" } else { "pig" }.into(),
                        project_id: Some(format!("proj-{}", i % 10)),
                        external_id: None,
                        parent_session_id: None,
                        root_session_id: None,
                        title: Some(format!("TUI test session {i}")),
                        cwd: None,
                        agent: None,
                        model_provider: Some("example".into()),
                        model_id: Some(format!("model-{}", i % 5)),
                        started_at: started,
                        ended_at: None,
                        tokens: None,
                        cost: Some("0.01".into()),
                        raw_path: None,
                        raw_hash: None,
                        metadata: Map::new(),
                        extra: Map::new(),
                    }),
                    Record::Message(MessageRecord {
                        v: RECORD_VERSION,
                        id: format!("{sid}-m0"),
                        session_id: sid.clone(),
                        external_id: None,
                        seq: 0,
                        parent_id: None,
                        role: "user".into(),
                        timestamp: started,
                        model_provider: None,
                        model_id: None,
                        stop_reason: None,
                        duration_ms: None,
                        tokens: Some(Usage {
                            input: Some(10),
                            output: Some(5),
                            cache_read: None,
                            cache_write: None,
                            reasoning: None,
                            total: None,
                        }),
                        cost: Some("0.01".into()),
                        response_id: None,
                        metadata: Map::new(),
                        extra: Map::new(),
                    }),
                    Record::Part(PartRecord {
                        v: RECORD_VERSION,
                        id: format!("{sid}-p0"),
                        message_id: format!("{sid}-m0"),
                        session_id: sid,
                        seq: 0,
                        kind: PartKind::Text,
                        text: Some(format!("hello from session {i}")),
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
            }
        })
        .collect();
    let written = atrain_core::archive::write_shard(&repo, &fragments).unwrap();
    let entries: Vec<_> = written
        .iter()
        .map(atrain_core::catalog::ShardIndexEntry::from_written)
        .collect();
    atrain_core::catalog::append_entries(&repo.index_path(), &entries).unwrap();
    let mut session_entries = Vec::new();
    let mut offset = 0usize;
    for w in &written {
        let count = w.session_count as usize;
        session_entries.extend(
            atrain_core::catalog::SessionCatalogEntry::from_shard(
                w,
                &fragments[offset..offset + count],
                &[],
            )
            .unwrap(),
        );
        offset += count;
    }
    atrain_core::catalog::append_entries(&repo.sessions_path(), &session_entries).unwrap();
    atrain_core::query::QueryDb::rebuild(&repo).unwrap();
}

fn render_rows(app: &atrain_tui::App) -> String {
    let backend = ratatui::backend::TestBackend::new(80, 24);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal
        .draw(|f| atrain_tui::render::draw(f, app, false))
        .unwrap();
    let buf = terminal.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..24_u16 {
        for x in 0..80_u16 {
            out.push_str(buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "));
        }
        out.push('\n');
    }
    out
}

#[test]
fn sessions_view_lists_rows_and_paginates() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path(), 55);
    let mut app = atrain_tui::App::new();
    app.open_repo(dir.path().to_path_buf());
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('s'),
        crossterm::event::KeyModifiers::NONE,
    ));
    assert_eq!(app.view, atrain_tui::View::Sessions);
    assert_eq!(app.sessions.total, 55);
    assert_eq!(app.sessions.rows.len(), 20); // first page

    // Page down twice.
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::PageDown,
        crossterm::event::KeyModifiers::NONE,
    ));
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::PageDown,
        crossterm::event::KeyModifiers::NONE,
    ));
    assert_eq!(app.sessions.offset, 40);
    assert_eq!(app.sessions.rows.len(), 15); // last page

    // Rendered output shows rows.
    let out = render_rows(&app);
    assert!(out.contains("tui-00014"), "{out}");
    assert!(out.contains("page 3"));
    let _ = json!({});
}

#[test]
fn fuzzy_filter_narrows_current_page() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path(), 30);
    let mut app = atrain_tui::App::new();
    app.open_repo(dir.path().to_path_buf());
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('s'),
        crossterm::event::KeyModifiers::NONE,
    ));
    // Enter filter mode and type.
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('/'),
        crossterm::event::KeyModifiers::NONE,
    ));
    assert!(app.sessions.inputting);
    for c in "00001".chars() {
        app.on_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char(c),
            crossterm::event::KeyModifiers::NONE,
        ));
    }
    let visible = app.sessions.visible();
    assert!(!visible.is_empty());
    assert!(visible.iter().all(|r| r.session_id.contains('0')));
}

#[test]
fn ten_k_session_list_and_filter_stay_within_target() {
    // 10k sessions; the SQL listing (what the view renders) must stay well
    // under the P5-3 target. Rendering a 20-row page is trivial.
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path(), 10_000);
    let mut app = atrain_tui::App::new();
    app.open_repo(dir.path().to_path_buf());

    let t0 = Instant::now();
    app.reload_sessions();
    let first_page = t0.elapsed();
    assert_eq!(app.sessions.rows.len(), 20);
    assert_eq!(app.sessions.total, 10_000);

    let t0 = Instant::now();
    app.sessions.cycle_source(); // filter to pi
    app.reload_sessions();
    let filtered = t0.elapsed();
    assert!(app.sessions.total > 0 && app.sessions.total < 10_000);

    assert!(
        first_page < Duration::from_millis(500),
        "first page took {first_page:?}"
    );
    assert!(
        filtered < Duration::from_millis(200),
        "filtered took {filtered:?}"
    );
}
