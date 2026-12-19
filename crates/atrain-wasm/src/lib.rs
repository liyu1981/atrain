//! WASM bindings for the atrain web viewer.
//!
//! Only the pure decode/projection half of `atrain-core` is exposed: the
//! shard bytes come in from JS (fetched from GitHub / read from OPFS), and
//! projected query-DB rows go out as JSON. SQLite itself lives in JS
//! (wa-sqlite) — see `doc/web-app-plan.md` §3.

use wasm_bindgen::prelude::*;

use atrain_core::archive::decompress_shard;
use atrain_core::canonical::file_hash;
use atrain_core::project::project_shard as core_project_shard;

/// Decode one compressed shard (`.jsonl.zst` bytes) and return the projected
/// query-DB rows as a JSON `ShardProjection` object.
///
/// Errors are thrown as JS exceptions with the atrain error message.
#[wasm_bindgen]
pub fn project_shard(compressed: &[u8]) -> Result<String, JsError> {
    let projection = core_project_shard(compressed).map_err(|e| JsError::new(&e.to_string()))?;
    serde_json::to_string(&projection).map_err(|e| JsError::new(&e.to_string()))
}

/// Decompress a shard into canonical JSONL bytes (uncompressed).
#[wasm_bindgen]
pub fn decompress_shard_bytes(compressed: &[u8]) -> Result<Vec<u8>, JsError> {
    decompress_shard(compressed).map_err(|e| JsError::new(&e.to_string()))
}

/// blake3 hex of the compressed shard bytes (the `file_sha256` in the shard
/// index), used to verify downloads in the browser.
#[wasm_bindgen]
pub fn file_sha256(compressed: &[u8]) -> String {
    file_hash(compressed)
}

/// Extract one blob from compressed media pack bytes (`.pack.zst`).
/// `offset`/`length` are positions within the decompressed pack stream, as
/// recorded in `media.index.jsonl`; the result must hash to `expected_id`.
fn read_media_blob_inner(
    pack: &[u8],
    offset: u64,
    length: u64,
    expected_id: &str,
) -> std::result::Result<Vec<u8>, String> {
    atrain_core::media::extract_blob(pack, offset, length, expected_id).map_err(|e| e.to_string())
}

#[wasm_bindgen]
pub fn read_media_blob(
    pack: &[u8],
    offset: u64,
    length: u64,
    expected_id: &str,
) -> Result<Vec<u8>, JsError> {
    read_media_blob_inner(pack, offset, length, expected_id).map_err(|m| JsError::new(&m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use atrain_core::archive;
    use atrain_core::config::Repo;
    use atrain_core::model::{
        MessageRecord, PartKind, PartRecord, RECORD_VERSION, SessionEventRecord, SessionRecord,
        Usage,
    };
    use atrain_core::query::QueryDb;
    use atrain_core::staging::SessionFragment;
    use serde_json::Map;

    fn fragment(id: &str, started: i64, key: &str) -> SessionFragment {
        let session = SessionRecord {
            v: RECORD_VERSION,
            id: id.into(),
            source_id: "src".into(),
            source_kind: "pi".into(),
            project_id: None,
            external_id: Some(format!("ext-{id}")),
            parent_session_id: None,
            root_session_id: None,
            title: Some(format!("session {id}")),
            cwd: Some("/home/dev/proj".into()),
            agent: None,
            model_provider: Some("example".into()),
            model_id: Some("model-x".into()),
            started_at: started,
            ended_at: Some(started + 1000),
            tokens: Some(Usage {
                input: Some(10),
                output: Some(20),
                ..Default::default()
            }),
            cost: Some("0.001".into()),
            raw_path: None,
            raw_hash: None,
            metadata: Map::new(),
            extra: Map::new(),
        };
        let msg = MessageRecord {
            v: RECORD_VERSION,
            id: format!("m-{id}"),
            session_id: id.into(),
            external_id: None,
            seq: 1,
            parent_id: None,
            role: "assistant".into(),
            timestamp: started + 10,
            model_provider: Some("example".into()),
            model_id: Some("model-x".into()),
            stop_reason: Some("stop".into()),
            duration_ms: Some(5),
            tokens: Some(Usage {
                input: Some(1),
                output: Some(2),
                total: Some(3),
                ..Default::default()
            }),
            cost: Some("0.0001".into()),
            response_id: Some("resp-1".into()),
            metadata: Map::new(),
            extra: Map::new(),
        };
        let text_part = PartRecord {
            v: RECORD_VERSION,
            id: format!("p-{id}-1"),
            message_id: format!("m-{id}"),
            session_id: id.into(),
            seq: 0,
            kind: PartKind::Text,
            text: Some(format!("hello {key} world")),
            media_id: None,
            tool_call_id: None,
            tool_name: None,
            arguments: None,
            is_error: None,
            duration_ms: None,
            metadata: Map::new(),
            extra: Map::new(),
        };
        let tool_part = PartRecord {
            v: RECORD_VERSION,
            id: format!("p-{id}-2"),
            message_id: format!("m-{id}"),
            session_id: id.into(),
            seq: 1,
            kind: PartKind::ToolCall,
            text: None,
            media_id: None,
            tool_call_id: Some("call-1".into()),
            tool_name: Some("read_file".into()),
            arguments: Some(serde_json::json!({"path": "/tmp/x"})),
            is_error: Some(false),
            duration_ms: Some(12),
            metadata: Map::new(),
            extra: Map::new(),
        };
        let event = SessionEventRecord {
            v: RECORD_VERSION,
            id: format!("e-{id}"),
            session_id: id.into(),
            seq: 2,
            event_type: "model_change".into(),
            timestamp: started + 5,
            data: serde_json::json!({"model": "model-x"}),
            metadata: Map::new(),
            extra: Map::new(),
        };
        SessionFragment {
            session_id: id.into(),
            records: vec![
                atrain_core::model::Record::Session(session),
                atrain_core::model::Record::Message(msg),
                atrain_core::model::Record::Part(text_part),
                atrain_core::model::Record::Part(tool_part),
                atrain_core::model::Record::SessionEvent(event),
            ],
        }
    }

    fn dump_db(db_path: &std::path::Path) -> String {
        let conn = rusqlite::Connection::open(db_path).unwrap();
        let mut out = String::new();
        let queries = [
            "SELECT shard_id, record_codec, logical_sha256, file_sha256, bytes, record_count, session_count, session_first_started_at, session_last_started_at, created_at FROM shards ORDER BY shard_id",
            "SELECT id, source_kind, project_id, external_id, parent_session_id, root_session_id, title, cwd, agent, model_provider, model_id, started_at, ended_at, tokens_json, cost_usd, raw_path, raw_hash, record_count, message_count, session_hash FROM sessions ORDER BY id",
            "SELECT id, session_id, seq, type, timestamp, data_json FROM session_events ORDER BY id",
            "SELECT id, session_id, external_id, seq, parent_id, role, timestamp, model_provider, model_id, stop_reason, duration_ms, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, reasoning_tokens, total_tokens, cost_usd, response_id, metadata_json FROM messages ORDER BY session_id, id",
            "SELECT id, message_id, session_id, seq, kind, text, media_id, tool_call_id, tool_name, tool_args_json, is_error, duration_ms, metadata_json FROM parts ORDER BY session_id, id",
            "SELECT part_id, session_id, tool_name, text FROM parts_fts ORDER BY session_id, part_id",
        ];
        for q in queries {
            let mut stmt = conn.prepare(q).unwrap();
            let cols = stmt.column_count();
            let mut rows = stmt.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                out.push('{');
                for c in 0..cols {
                    if c > 0 {
                        out.push(',');
                    }
                    let v: rusqlite::types::Value = row.get(c).unwrap();
                    out.push_str(&sql_value_json(&v));
                }
                out.push_str("}\n");
            }
            out.push_str("--\n");
        }
        out
    }

    fn sql_value_json(v: &rusqlite::types::Value) -> String {
        use rusqlite::types::Value as V;
        match v {
            V::Null => "null".into(),
            V::Integer(i) => i.to_string(),
            V::Real(f) => f.to_string(),
            V::Text(s) => serde_json::to_string(s).unwrap(),
            V::Blob(_) => unimplemented!(),
        }
    }

    #[test]
    fn golden_matches_cli_query_db() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("atrain").join("shards")).unwrap();
        std::fs::write(
            root.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n[project]\nname = \"t\"\n",
        )
        .unwrap();
        let repo = Repo::open(root).unwrap();
        let frags = vec![fragment("s1", 1000, "alpha"), fragment("s2", 2000, "beta")];
        let written = archive::write_shard(&repo, "author", &frags).unwrap();
        let shard = &written[0];
        let shard_path = repo.root.join(&shard.path);

        // CLI path: QueryDb::apply_shard.
        let mut db = QueryDb::open(&repo.query_db_path()).unwrap();
        db.apply_shard(&repo, &shard_path, Some(&shard.file_sha256))
            .unwrap();
        let cli_dump = dump_db(&repo.query_db_path());

        // WASM path: project_shard + inserts in the same schema.
        let compressed = std::fs::read(&shard_path).unwrap();
        let p_json = project_shard(&compressed).unwrap();
        let p: atrain_core::project::ShardProjection = serde_json::from_str(&p_json).unwrap();

        // Verify row-for-row by writing the projection into a fresh DB with
        // the CLI schema DDL.
        let db2_path = root.join("proj.db");
        let conn = rusqlite::Connection::open(&db2_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE shards (shard_id TEXT PRIMARY KEY, path TEXT NOT NULL, record_codec TEXT NOT NULL, logical_sha256 TEXT NOT NULL, file_sha256 TEXT NOT NULL, bytes INTEGER NOT NULL, uncompressed_bytes INTEGER NOT NULL, record_count INTEGER NOT NULL, session_count INTEGER NOT NULL, session_first_started_at INTEGER NOT NULL, session_last_started_at INTEGER NOT NULL, created_at INTEGER NOT NULL, applied_at INTEGER NOT NULL);
             CREATE TABLE sessions (id TEXT PRIMARY KEY, shard_id TEXT NOT NULL, source_kind TEXT NOT NULL, project_id TEXT, external_id TEXT, parent_session_id TEXT, root_session_id TEXT, title TEXT, cwd TEXT, agent TEXT, model_provider TEXT, model_id TEXT, started_at INTEGER NOT NULL, ended_at INTEGER, tokens_json TEXT, cost_usd TEXT, raw_path TEXT, raw_hash TEXT, record_count INTEGER NOT NULL, message_count INTEGER NOT NULL, session_hash TEXT NOT NULL, imported_at INTEGER NOT NULL, metadata_json TEXT);
             CREATE TABLE session_events (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, seq INTEGER NOT NULL, type TEXT NOT NULL, timestamp INTEGER NOT NULL, data_json TEXT NOT NULL);
             CREATE TABLE messages (id TEXT NOT NULL, session_id TEXT NOT NULL, external_id TEXT, seq INTEGER NOT NULL, parent_id TEXT, role TEXT NOT NULL, timestamp INTEGER NOT NULL, model_provider TEXT, model_id TEXT, stop_reason TEXT, duration_ms INTEGER, input_tokens INTEGER, output_tokens INTEGER, cache_read_tokens INTEGER, cache_write_tokens INTEGER, reasoning_tokens INTEGER, total_tokens INTEGER, cost_usd TEXT, response_id TEXT, metadata_json TEXT, PRIMARY KEY (session_id, id));
             CREATE TABLE parts (id TEXT NOT NULL, message_id TEXT NOT NULL, session_id TEXT NOT NULL, seq INTEGER NOT NULL, kind TEXT NOT NULL, text TEXT, media_id TEXT, tool_call_id TEXT, tool_name TEXT, tool_args_json TEXT, is_error INTEGER, duration_ms INTEGER, metadata_json TEXT, PRIMARY KEY (session_id, id));
             CREATE VIRTUAL TABLE parts_fts USING fts5(part_id UNINDEXED, session_id UNINDEXED, tool_name, text);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO shards VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            rusqlite::params![
                p.shard.shard_id,
                shard.path,
                p.shard.record_codec,
                p.shard.logical_sha256,
                p.shard.file_sha256,
                p.shard.bytes,
                p.shard.uncompressed_bytes,
                p.shard.record_count,
                p.shard.session_count,
                p.shard.session_first_started_at,
                p.shard.session_last_started_at,
                p.shard.created_at,
                0_i64
            ],
        )
        .unwrap();
        for s in &p.sessions {
            conn.execute(
                "INSERT OR REPLACE INTO sessions (id, shard_id, source_kind, project_id, external_id, parent_session_id, root_session_id, title, cwd, agent, model_provider, model_id, started_at, ended_at, tokens_json, cost_usd, raw_path, raw_hash, record_count, message_count, session_hash, imported_at, metadata_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,0,NULL)",
                rusqlite::params![
                    s.id, p.shard.shard_id, s.source_kind, s.project_id, s.external_id, s.parent_session_id,
                    s.root_session_id, s.title, s.cwd, s.agent, s.model_provider, s.model_id, s.started_at,
                    s.ended_at, s.tokens_json, s.cost_usd, s.raw_path, s.raw_hash, s.record_count,
                    s.message_count, s.session_hash
                ],
            )
            .unwrap();
        }
        for e in &p.events {
            conn.execute(
                "INSERT OR REPLACE INTO session_events VALUES (?1,?2,?3,?4,?5,?6)",
                rusqlite::params![
                    e.id,
                    e.session_id,
                    e.seq,
                    e.event_type,
                    e.timestamp,
                    e.data_json
                ],
            )
            .unwrap();
        }
        for m in &p.messages {
            conn.execute(
                "INSERT OR REPLACE INTO messages VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
                rusqlite::params![
                    m.id, m.session_id, m.external_id, m.seq, m.parent_id, m.role, m.timestamp,
                    m.model_provider, m.model_id, m.stop_reason, m.duration_ms, m.input_tokens,
                    m.output_tokens, m.cache_read_tokens, m.cache_write_tokens, m.reasoning_tokens,
                    m.total_tokens, m.cost_usd, m.response_id, m.metadata_json
                ],
            )
            .unwrap();
        }
        for pt in &p.parts {
            conn.execute(
                "INSERT OR REPLACE INTO parts VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                rusqlite::params![
                    pt.id,
                    pt.message_id,
                    pt.session_id,
                    pt.seq,
                    pt.kind,
                    pt.text,
                    pt.media_id,
                    pt.tool_call_id,
                    pt.tool_name,
                    pt.tool_args_json,
                    pt.is_error,
                    pt.duration_ms,
                    pt.metadata_json
                ],
            )
            .unwrap();
        }
        for f in &p.fts {
            conn.execute(
                "INSERT INTO parts_fts (part_id, session_id, tool_name, text) VALUES (?1,?2,?3,?4)",
                rusqlite::params![f.part_id, f.session_id, f.tool_name, f.text],
            )
            .unwrap();
        }
        for sid in &p.touched_sessions {
            conn.execute(
                "UPDATE sessions SET message_count = (SELECT COUNT(*) FROM messages WHERE session_id = ?1), record_count = 1 + (SELECT COUNT(*) FROM messages WHERE session_id = ?1) + (SELECT COUNT(*) FROM parts WHERE session_id = ?1) + (SELECT COUNT(*) FROM session_events WHERE session_id = ?1) WHERE id = ?1",
                rusqlite::params![sid],
            )
            .unwrap();
        }
        drop(conn);
        let proj_dump = dump_db(&db2_path);
        assert_eq!(cli_dump, proj_dump, "projection differs from CLI query DB");
    }

    #[test]
    fn file_hash_matches_cli() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("atrain").join("shards")).unwrap();
        std::fs::write(
            root.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n[project]\nname = \"t\"\n",
        )
        .unwrap();
        let repo = Repo::open(root).unwrap();
        let written =
            archive::write_shard(&repo, "author", &[fragment("s1", 1000, "alpha")]).unwrap();
        let bytes = std::fs::read(repo.root.join(&written[0].path)).unwrap();
        assert_eq!(file_sha256(&bytes), written[0].file_sha256);
    }

    #[test]
    fn read_media_blob_roundtrips() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("atrain")).unwrap();
        std::fs::write(
            root.join("atrain").join("atrain.toml"),
            "manifest_version = 1\n[project]\nname = \"t\"\n",
        )
        .unwrap();
        let repo = Repo::open(root).unwrap();
        let data: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let mut writer = atrain_core::media::MediaPackWriter::new(
            &repo,
            atrain_core::media::MediaPolicy::Separate,
        )
        .unwrap();
        let entry = writer.add_blob("image/png", &data).unwrap().unwrap();
        writer.finish().unwrap();
        let pack = std::fs::read(repo.root.join(&entry.pack)).unwrap();
        assert_eq!(
            read_media_blob_inner(&pack, entry.offset, entry.length, &entry.id).unwrap(),
            data
        );
        // A wrong expected id must fail blake3 verification.
        let other = atrain_core::ids::media_id(&[7u8; 10]);
        let err = read_media_blob_inner(&pack, entry.offset, entry.length, &other).unwrap_err();
        assert!(err.contains("hashes"), "{err}");
    }
}
