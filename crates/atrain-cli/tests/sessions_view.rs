//! P5-3 integration tests: the sessions list view against a real repo with
//! sealed shards and a materialized query DB.

use std::time::{Duration, Instant};

use atrain_core::model::{
    MessageRecord, PartKind, PartRecord, RECORD_VERSION, Record, SessionRecord, Usage,
};
use atrain_core::staging::SessionFragment;
use serde_json::{Map, json};

fn seed(dir: &std::path::Path, n: usize) {
    std::fs::create_dir_all(dir.join("atrain")).unwrap();
    std::fs::create_dir_all(dir.join("atrain")).unwrap();
    std::fs::write(
        dir.join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();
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
    let written = atrain_core::archive::write_shard(&repo, "00000000", &fragments).unwrap();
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

fn render_rows_sized(app: &atrain_cli::tui::App, width: u16, height: u16) -> String {
    let backend = ratatui::backend::TestBackend::new(width, height);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal
        .draw(|f| atrain_cli::tui::render::draw(f, app, false))
        .unwrap();
    let buf = terminal.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..height {
        for x in 0..width {
            out.push_str(buf.cell((x, y)).map(|c| c.symbol()).unwrap_or(" "));
        }
        out.push('\n');
    }
    out
}

fn render_rows(app: &atrain_cli::tui::App) -> String {
    render_rows_sized(app, 80, 24)
}

/// The operation-result dialog is modal: any key closes it, so tests that
/// run several operations must dismiss it between them.
fn dismiss_result(app: &mut atrain_cli::tui::App) {
    assert!(app.action_result.is_some(), "no result dialog to close");
    // `z` is unbound: it closes the dialog and does nothing else.
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('z'),
        crossterm::event::KeyModifiers::NONE,
    ));
    assert!(app.action_result.is_none());
}

/// Drain progress/completion messages until any running operation finishes.
/// Confirmed actions now run on a worker thread, so tests must wait rather
/// than assert on `app.status` immediately after pressing `y`. The generous
/// deadline covers the one-time Kingfisher rule compilation (debug builds
/// take ~10s for the secret scanner's first use on a thread).
fn wait_idle(app: &mut atrain_cli::tui::App) {
    let deadline = Instant::now() + Duration::from_secs(90);
    while app.running.is_some() {
        app.drain_progress();
        if Instant::now() > deadline {
            panic!("operation did not finish within 90s");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn sessions_view_lists_rows_and_paginates() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path(), 55);
    let mut app = atrain_cli::tui::App::new();
    app.open_repo(dir.path().to_path_buf());
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('s'),
        crossterm::event::KeyModifiers::NONE,
    ));
    assert_eq!(app.view, atrain_cli::tui::View::Sessions);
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
    let mut app = atrain_cli::tui::App::new();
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
    let mut app = atrain_cli::tui::App::new();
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

#[test]
fn detail_view_pages_and_expands_without_loading_all_rows() {
    use atrain_core::model::{PartKind, PartRecord};
    let dir = tempfile::tempdir().unwrap();
    // Seed a session with 60 messages, each with one part.
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();
    let repo = atrain_core::config::Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();
    let base = 1_761_984_000_000i64;
    let sid = "detail-s";
    let mut records = vec![atrain_core::model::Record::Session(
        atrain_core::model::SessionRecord {
            v: atrain_core::model::RECORD_VERSION,
            id: sid.into(),
            source_id: "src".into(),
            source_kind: "pi".into(),
            project_id: None,
            external_id: None,
            parent_session_id: None,
            root_session_id: None,
            title: Some("detail session".into()),
            cwd: None,
            agent: None,
            model_provider: None,
            model_id: None,
            started_at: base,
            ended_at: None,
            tokens: None,
            cost: None,
            raw_path: None,
            raw_hash: None,
            metadata: Map::new(),
            extra: Map::new(),
        },
    )];
    for m in 0..60 {
        records.push(atrain_core::model::Record::Message(
            atrain_core::model::MessageRecord {
                v: atrain_core::model::RECORD_VERSION,
                id: format!("{sid}-m{m:02}"),
                session_id: sid.into(),
                external_id: None,
                seq: m,
                parent_id: None,
                role: "user".into(),
                timestamp: base + m as i64,
                model_provider: None,
                model_id: None,
                stop_reason: None,
                duration_ms: None,
                tokens: None,
                cost: None,
                response_id: None,
                metadata: Map::new(),
                extra: Map::new(),
            },
        ));
        records.push(atrain_core::model::Record::Part(PartRecord {
            v: atrain_core::model::RECORD_VERSION,
            id: format!("{sid}-m{m:02}-p0"),
            message_id: format!("{sid}-m{m:02}"),
            session_id: sid.into(),
            seq: 0,
            kind: PartKind::Text,
            text: Some(format!("payload of message {m}")),
            media_id: None,
            tool_call_id: None,
            tool_name: None,
            arguments: None,
            is_error: None,
            duration_ms: None,
            metadata: Map::new(),
            extra: Map::new(),
        }));
    }
    let written = atrain_core::archive::write_shard(
        &repo,
        "00000000",
        &[atrain_core::staging::SessionFragment {
            session_id: sid.into(),
            records,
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
    atrain_core::query::QueryDb::rebuild(&repo).unwrap();

    let mut app = atrain_cli::tui::App::new();
    app.open_repo(dir.path().to_path_buf());
    let view_before = app.view;
    app.open_detail(sid, Some("detail session".into()), false);
    // The drawer opens over the current view; it does not switch views.
    assert_eq!(app.view, view_before);
    assert!(app.detail.is_some());
    let d = app.detail.as_ref().unwrap();
    assert_eq!(d.total, 60);
    assert_eq!(d.messages.len(), 25); // one page, not all 60
    assert!(d.parts.is_empty(), "parts load lazily, not eagerly");
    // The paging readout lives on the message card: 60 messages / 25 per
    // page = 3 pages, starting on page 1.
    let out = render_rows(&app);
    assert!(out.contains("message (<[p] 1/3 [n]>)"), "{out}");

    // Expand message 0: parts load for it only.
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char(' '),
        crossterm::event::KeyModifiers::NONE,
    ));
    let d = app.detail.as_ref().unwrap();
    assert_eq!(d.parts.len(), 1, "only the expanded message's parts loaded");
    assert_eq!(d.expanded.len(), 1);

    // Canonical inspector.
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('c'),
        crossterm::event::KeyModifiers::NONE,
    ));
    assert!(app.detail.as_ref().unwrap().canonical.is_some());
    let out = render_rows(&app);
    assert!(out.contains("canonical inspector"), "{out}");
    // Close inspector. PageDown pages the focused panel only (the message
    // list here), never the DB page; `n` pages through DB pages.
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('c'),
        crossterm::event::KeyModifiers::NONE,
    ));
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::PageDown,
        crossterm::event::KeyModifiers::NONE,
    ));
    assert_eq!(
        app.detail.as_ref().unwrap().offset,
        0,
        "PageDown stays in-panel"
    );
    assert_eq!(
        app.detail.as_ref().unwrap().selected,
        6,
        "PageDown moved the selection one viewport"
    );
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('n'),
        crossterm::event::KeyModifiers::NONE,
    ));
    assert_eq!(app.detail.as_ref().unwrap().offset, 25);
    let out = render_rows(&app);
    assert!(out.contains("message (<[p] 2/3 [n]>)"), "{out}");

    // Esc closes the drawer; the view underneath is unchanged.
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Esc,
        crossterm::event::KeyModifiers::NONE,
    ));
    assert_eq!(app.view, view_before);
    assert!(app.detail.is_none());
}

#[test]
fn search_view_runs_and_jumps_to_detail_row() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();
    let repo = atrain_core::config::Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();
    let base = 1_761_984_000_000i64;
    // Two sessions; session B has the distinctive token on its 3rd message.
    let mut frags = Vec::new();
    for (sid, special) in [("s-a", false), ("s-b", true)] {
        let mut records = vec![atrain_core::model::Record::Session(
            atrain_core::model::SessionRecord {
                v: atrain_core::model::RECORD_VERSION,
                id: sid.into(),
                source_id: "src".into(),
                source_kind: "pi".into(),
                project_id: None,
                external_id: None,
                parent_session_id: None,
                root_session_id: None,
                title: Some(format!("search {sid}")),
                cwd: None,
                agent: None,
                model_provider: None,
                model_id: None,
                started_at: base,
                ended_at: None,
                tokens: None,
                cost: None,
                raw_path: None,
                raw_hash: None,
                metadata: Map::new(),
                extra: Map::new(),
            },
        )];
        for m in 0..6 {
            let text = if special && m == 2 {
                "zebrafish quantum flux capacitor"
            } else {
                "ordinary filler text"
            };
            records.push(atrain_core::model::Record::Message(
                atrain_core::model::MessageRecord {
                    v: atrain_core::model::RECORD_VERSION,
                    id: format!("{sid}-m{m}"),
                    session_id: sid.into(),
                    external_id: None,
                    seq: m,
                    parent_id: None,
                    role: "user".into(),
                    timestamp: base + m as i64,
                    model_provider: None,
                    model_id: None,
                    stop_reason: None,
                    duration_ms: None,
                    tokens: None,
                    cost: None,
                    response_id: None,
                    metadata: Map::new(),
                    extra: Map::new(),
                },
            ));
            records.push(atrain_core::model::Record::Part(PartRecord {
                v: atrain_core::model::RECORD_VERSION,
                id: format!("{sid}-m{m}-p0"),
                message_id: format!("{sid}-m{m}"),
                session_id: sid.into(),
                seq: 0,
                kind: PartKind::Text,
                text: Some(text.to_string()),
                media_id: None,
                tool_call_id: None,
                tool_name: None,
                arguments: None,
                is_error: None,
                duration_ms: None,
                metadata: Map::new(),
                extra: Map::new(),
            }));
        }
        frags.push(atrain_core::staging::SessionFragment {
            session_id: sid.into(),
            records,
        });
    }
    let written = atrain_core::archive::write_shard(&repo, "00000000", &frags).unwrap();
    let entries: Vec<_> = written
        .iter()
        .map(atrain_core::catalog::ShardIndexEntry::from_written)
        .collect();
    atrain_core::catalog::append_entries(&repo.index_path(), &entries).unwrap();
    atrain_core::query::QueryDb::rebuild(&repo).unwrap();

    let mut app = atrain_cli::tui::App::new();
    app.open_repo(dir.path().to_path_buf());
    // Enter search view, type query, run.
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Char('f'),
        crossterm::event::KeyModifiers::NONE,
    ));
    assert_eq!(app.view, atrain_cli::tui::View::Search);
    assert!(app.search.inputting);
    for c in "zebrafish".chars() {
        app.on_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char(c),
            crossterm::event::KeyModifiers::NONE,
        ));
    }
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    ));
    assert_eq!(app.search.hits.len(), 1);
    assert_eq!(app.search.hits[0].session_id, "s-b");

    // Rendered results show the snippet.
    let out = render_rows(&app);
    assert!(out.contains("search s-b"), "{out}");

    // Enter on the hit opens the drawer with the right row selected; the
    // search view stays underneath.
    app.on_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    ));
    assert_eq!(app.view, atrain_cli::tui::View::Search);
    assert!(app.detail.is_some());
    let d = app.detail.as_ref().unwrap();
    assert_eq!(d.session_id, "s-b");
    let sel = &d.messages[d.selected];
    assert_eq!(sel.id, "s-b-m2", "selected row is the hit's message");
}

#[test]
fn staged_sessions_show_in_browse_search_and_detail() {
    use crossterm::event::KeyCode;

    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();
    let repo = atrain_core::config::Repo::open(dir.path()).unwrap();
    repo.ensure_local_dirs().unwrap();
    let base = 1_761_984_000_000i64;

    fn session_rec(id: &str, started: i64, title: &str) -> Record {
        Record::Session(SessionRecord {
            v: RECORD_VERSION,
            id: id.into(),
            source_id: "src".into(),
            source_kind: "pig".into(),
            project_id: None,
            external_id: None,
            parent_session_id: None,
            root_session_id: None,
            title: Some(title.into()),
            cwd: None,
            agent: None,
            model_provider: Some("example".into()),
            model_id: Some("model-a".into()),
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
    fn msg_rec(sid: &str, seq: u64, ts: i64) -> Record {
        Record::Message(MessageRecord {
            v: RECORD_VERSION,
            id: format!("{sid}-m{seq}"),
            session_id: sid.into(),
            external_id: None,
            seq,
            parent_id: None,
            role: "user".into(),
            timestamp: ts,
            model_provider: None,
            model_id: None,
            stop_reason: None,
            duration_ms: None,
            tokens: None,
            cost: None,
            response_id: None,
            metadata: Map::new(),
            extra: Map::new(),
        })
    }
    fn text_part(sid: &str, msg: &str, text: &str) -> Record {
        Record::Part(PartRecord {
            v: RECORD_VERSION,
            id: format!("{msg}-p0"),
            message_id: msg.into(),
            session_id: sid.into(),
            seq: 0,
            kind: PartKind::Text,
            text: Some(text.into()),
            media_id: None,
            tool_call_id: None,
            tool_name: None,
            arguments: None,
            is_error: None,
            duration_ms: None,
            metadata: Map::new(),
            extra: Map::new(),
        })
    }

    // Sealed session (shard + rebuilt DB).
    let sealed = SessionFragment {
        session_id: "s-sealed".into(),
        records: vec![
            session_rec("s-sealed", base, "Sealed session"),
            msg_rec("s-sealed", 0, base),
            text_part("s-sealed", "s-sealed-m0", "sealed content"),
        ],
    };
    let written = atrain_core::archive::write_shard(&repo, "00000000", &[sealed]).unwrap();
    let entries: Vec<_> = written
        .iter()
        .map(atrain_core::catalog::ShardIndexEntry::from_written)
        .collect();
    atrain_core::catalog::append_entries(&repo.index_path(), &entries).unwrap();
    atrain_core::query::QueryDb::rebuild(&repo).unwrap();

    // Staged session: scanned into staging, not sealed.
    let store = atrain_core::staging::StagingStore::new(&repo).unwrap();
    store
        .write_fragment(&SessionFragment {
            session_id: "g-staged".into(),
            records: vec![
                session_rec("g-staged", base + 10, "Staged session"),
                msg_rec("g-staged", 0, base + 10),
                text_part("g-staged", "g-staged-m0", "needles and haystacks"),
            ],
        })
        .unwrap();

    let mut app = atrain_cli::tui::App::new();
    app.open_repo(dir.path().to_path_buf());
    let key = |code| crossterm::event::KeyEvent::new(code, crossterm::event::KeyModifiers::NONE);
    app.on_key(key(KeyCode::Char('s')));
    assert_eq!(app.view, atrain_cli::tui::View::Sessions);

    // Browse: the staged session lists alongside the sealed one, newest
    // first, and is marked.
    let ids: Vec<String> = app
        .sessions
        .rows
        .iter()
        .map(|r| r.session_id.clone())
        .collect();
    assert_eq!(ids, vec!["g-staged".to_string(), "s-sealed".to_string()]);
    assert!(app.sessions.rows[0].staged);
    assert!(!app.sessions.rows[1].staged);
    assert_eq!(app.sessions.total, 2);
    let out = render_rows(&app);
    // The tag sits in front of the id, so a pending session is unmistakable.
    assert!(out.contains("STAGED [g-staged]"), "{out}");

    // The drawer opens from the fragment; parts load without a DB row.
    app.on_key(key(KeyCode::Enter));
    let d = app.detail.as_ref().unwrap();
    assert!(d.staged);
    assert_eq!(d.session_id, "g-staged");
    assert_eq!(d.total, 1);
    let parts = app
        .detail
        .as_mut()
        .unwrap()
        .parts_for(app.query_conn.as_ref(), 0);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].text.as_deref(), Some("needles and haystacks"));
    app.on_key(key(KeyCode::Esc)); // close the drawer
    assert!(app.detail.is_none());

    // Search finds the staged text; the hit is marked and jumps to the row.
    app.on_key(key(KeyCode::Char('f')));
    assert_eq!(app.view, atrain_cli::tui::View::Search);
    for c in "needles".chars() {
        app.on_key(key(KeyCode::Char(c)));
    }
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.search.hits.len(), 1);
    assert_eq!(app.search.hits[0].session_id, "g-staged");
    assert!(app.search.hits[0].staged);
    let out = render_rows(&app);
    assert!(out.contains("staged"), "{out}");
    app.on_key(key(KeyCode::Enter));
    let d = app.detail.as_ref().unwrap();
    assert!(d.staged);
    assert_eq!(d.session_id, "g-staged");
    assert_eq!(d.messages[d.selected].id, "g-staged-m0");
}

/// Copy session fixtures into `dest` (preserving the relative layout),
/// rewriting each session header's `cwd` to `repo_root` so the scoped
/// ingest stages them.
fn scoped_fixtures(src: &std::path::Path, dest: &std::path::Path, repo_root: &std::path::Path) {
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let mut lines = text.lines();
            let Some(first) = lines.next() else { continue };
            let mut header: serde_json::Value = serde_json::from_str(first).unwrap();
            header["cwd"] = serde_json::Value::String(repo_root.display().to_string());
            let mut out = serde_json::to_string(&header).unwrap();
            for line in lines {
                out.push('\n');
                out.push_str(line);
            }
            // Preserve the original trailing-newline behaviour: a fixture's
            // unterminated final line is a "partial line" the parser leaves
            // for a later scan, and terminating it would turn it into an
            // invalid complete record.
            if text.ends_with('\n') {
                out.push('\n');
            }
            let rel = path.strip_prefix(src).unwrap();
            let target = dest.join(rel);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::write(&target, out).unwrap();
        }
    }
}

#[test]
fn actions_view_scan_seal_with_confirmation_and_cancel() {
    use crossterm::event::{KeyCode, KeyModifiers};
    let tmp = tempfile::tempdir().unwrap();
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pi/sessions");
    let repo_root = tmp.path().join("repo");
    std::fs::create_dir_all(&repo_root).unwrap();
    // Scoped copy: the ingest only archives the repo's own folder.
    let sessions = tmp.path().join("sessions");
    scoped_fixtures(&fixtures, &sessions, &repo_root);
    let manifest = format!(
        "manifest_version = 1\n[sources.aaaaaaaa.pi]\nroot = {}\n[sources.aaaaaaaa.pig]\nenabled = false\n[sources.aaaaaaaa.opencode]\nenabled = false\n",
        serde_json::to_string(&sessions.display().to_string()).unwrap()
    );
    std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
    std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
    std::fs::write(repo_root.join("atrain").join("atrain.toml"), manifest).unwrap();

    let mut app = atrain_cli::tui::App::new();
    app.open_repo(repo_root.clone());
    app.view = atrain_cli::tui::View::Dashboard;

    // Scan: confirm with y.
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    ));
    assert!(app.confirm.is_some());
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Char('y'),
        KeyModifiers::NONE,
    ));
    wait_idle(&mut app);
    assert!(
        app.action_result.as_deref().unwrap().contains("stage:"),
        "{:?}",
        app.action_result
    );
    // The result dialog is modal: close it before the next operation.
    dismiss_result(&mut app);
    let snap = app.status_snapshot.clone().unwrap();
    assert!(snap.staging.sessions > 0, "fixtures staged by scan");

    // Cancel path: select Seal, press Enter, answer n — staging unchanged.
    let before = app.status_snapshot.clone().unwrap().staging.sessions;
    app.actions.move_sel(1); // Seal
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    ));
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Char('n'),
        KeyModifiers::NONE,
    ));
    app.refresh();
    let after = app.status_snapshot.clone().unwrap().staging.sessions;
    assert_eq!(before, after, "cancel leaves staging consistent");

    // Seal for real.
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    ));
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Char('y'),
        KeyModifiers::NONE,
    ));
    wait_idle(&mut app);
    assert!(
        app.action_result.as_deref().unwrap().contains("sealed"),
        "{:?}",
        app.action_result
    );
    dismiss_result(&mut app);
    app.refresh();
    let snap = app.status_snapshot.clone().unwrap();
    assert!(snap.shards_indexed > 0);
    assert_eq!(snap.staging.sessions, 0, "staging drained by seal");

    // Rendered view shows byte counts (exit checklist: exact counts).
    let out = render_rows(&app);
    assert!(out.contains("Staging"), "{out}");
    assert!(out.contains("Sealed"), "{out}");
}

#[test]
fn stats_view_matches_cli_stats_json() {
    // P5-7 done-when: numbers match the CLI JSON output. The CLI now prints
    // `status::stats_snapshot` directly, so both sides read the same struct;
    // verify the TUI renders its fields and the JSON shape is stable.
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path(), 12);
    let mut app = atrain_cli::tui::App::new();
    app.open_repo(dir.path().to_path_buf());
    app.view = atrain_cli::tui::View::Stats;
    app.refresh_quiet();

    let snap = app.stats_snapshot.clone().expect("stats snapshot");
    let json = serde_json::to_value(&snap).unwrap();
    assert_eq!(json["shards"].as_u64(), Some(1));
    assert_eq!(json["sessions"].as_u64(), Some(12));
    assert!(json["uncompressed_bytes"].as_u64().unwrap() > 0);
    assert!(json["compressed_bytes"].as_u64().unwrap() > 0);
    assert!(json["compression_ratio"].as_f64().unwrap() > 0.0);
    assert!(json.get("projected_lfs_bytes").is_some());
    let rollups = json["rollups"].as_object().expect("rollups materialized");
    assert!(rollups.contains_key("sessions_by_day"));
    assert!(rollups.contains_key("by_source"));
    assert!(rollups.contains_key("by_model"));
    assert!(rollups.contains_key("tool_usage"));

    let out = render_rows(&app);
    assert!(out.contains("Storage"), "{out}");
    assert!(out.contains("projected growth"), "{out}");
    assert!(out.contains("by source:"), "{out}");
    assert!(out.contains("tool usage:"), "{out}");
}

#[test]
fn dashboard_shows_doctor_and_confirm_gated_ops() {
    use crossterm::event::{KeyCode, KeyModifiers};
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::create_dir_all(dir.path().join("atrain")).unwrap();
    std::fs::write(
        dir.path().join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();
    let repo_root = dir.path().join("repo");
    std::fs::create_dir_all(&repo_root).unwrap();
    std::fs::create_dir_all(repo_root.join("atrain")).unwrap();
    std::fs::write(
        repo_root.join("atrain").join("atrain.toml"),
        "manifest_version = 1\n",
    )
    .unwrap();

    let mut app = atrain_cli::tui::App::new();
    app.open_repo(repo_root);
    // The doctor report lives on the dashboard now (the Maintenance view
    // merged into it); opening the view refreshes it.
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Char('d'),
        KeyModifiers::NONE,
    ));
    if let Some(repo) = app.repo.clone() {
        app.maintenance.refresh(&repo);
    }

    // Doctor report and operations rendered (tall body: both fit).
    let out = render_rows_sized(&app, 80, 40);
    assert!(out.contains("doctor"), "{out}");
    assert!(out.contains("operations"), "{out}");
    assert!(app.maintenance.doctor.is_some());

    // Op selection is clamped and confirm-gated.
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Char('j'),
        KeyModifiers::NONE,
    ));
    assert_eq!(app.actions.selected, 1);
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    ));
    assert!(app.confirm.is_some());
    // Cancel.
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Char('n'),
        KeyModifiers::NONE,
    ));
    assert!(app.confirm.is_none());

    // Confirm verify (empty repo: nothing to verify, succeeds). Verify is
    // index 4 in the merged operation list.
    app.actions.selected = 4;
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    ));
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Char('y'),
        KeyModifiers::NONE,
    ));
    wait_idle(&mut app);
    assert!(
        app.action_result.as_deref().unwrap().contains("verified"),
        "{:?}",
        app.action_result
    );
    dismiss_result(&mut app);

    // Doctor-fix op runs and repairs .atrain dirs (index 3 in the merged
    // operation list).
    app.actions.selected = 3;
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    ));
    app.on_key(crossterm::event::KeyEvent::new(
        KeyCode::Char('y'),
        KeyModifiers::NONE,
    ));
    wait_idle(&mut app);
    assert!(
        app.action_result.as_deref().unwrap().contains("doctor:"),
        "{:?}",
        app.action_result
    );
}
