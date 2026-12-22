// Query DB schema. Authoritative source: crates/atrain-core/src/query.rs
// (QUERY_SCHEMA_VERSION = 4). The golden tests in tests/ projection.test.ts and
// crates/atrain-wasm compare this schema + projection against the CLI.
export const QUERY_SCHEMA_VERSION = 4;

export const SCHEMA_SQL = `
CREATE TABLE IF NOT EXISTS query_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS shards (
    shard_id                 TEXT PRIMARY KEY,
    path                     TEXT NOT NULL,
    record_codec             TEXT NOT NULL,
    logical_sha256           TEXT NOT NULL,
    file_sha256              TEXT NOT NULL,
    bytes                    INTEGER NOT NULL,
    uncompressed_bytes       INTEGER NOT NULL,
    record_count             INTEGER NOT NULL,
    session_count            INTEGER NOT NULL,
    session_first_started_at INTEGER NOT NULL,
    session_last_started_at  INTEGER NOT NULL,
    created_at               INTEGER NOT NULL,
    applied_at               INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
    id              TEXT PRIMARY KEY,
    shard_id        TEXT NOT NULL,
    source_kind     TEXT NOT NULL,
    project_id      TEXT,
    external_id     TEXT,
    parent_session_id TEXT,
    root_session_id TEXT,
    title           TEXT,
    cwd             TEXT,
    agent           TEXT,
    model_provider  TEXT,
    model_id        TEXT,
    started_at      INTEGER NOT NULL,
    ended_at        INTEGER,
    tokens_json     TEXT,
    cost_usd        TEXT,
    raw_path        TEXT,
    raw_hash        TEXT,
    record_count    INTEGER NOT NULL,
    message_count   INTEGER NOT NULL,
    session_hash    TEXT NOT NULL,
    imported_at     INTEGER NOT NULL,
    metadata_json   TEXT
);
CREATE INDEX IF NOT EXISTS idx_sessions_shard ON sessions(shard_id);
CREATE INDEX IF NOT EXISTS idx_sessions_started ON sessions(started_at);
CREATE TABLE IF NOT EXISTS session_events (
    id         TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    seq        INTEGER NOT NULL,
    type       TEXT NOT NULL,
    timestamp  INTEGER NOT NULL,
    data_json  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_events_session ON session_events(session_id, seq);
CREATE TABLE IF NOT EXISTS messages (
    id              TEXT NOT NULL,
    session_id      TEXT NOT NULL,
    external_id     TEXT,
    seq             INTEGER NOT NULL,
    parent_id       TEXT,
    role            TEXT NOT NULL,
    timestamp       INTEGER NOT NULL,
    model_provider  TEXT,
    model_id        TEXT,
    stop_reason     TEXT,
    duration_ms     INTEGER,
    input_tokens    INTEGER,
    output_tokens   INTEGER,
    cache_read_tokens  INTEGER,
    cache_write_tokens INTEGER,
    reasoning_tokens   INTEGER,
    total_tokens       INTEGER,
    cost_usd        TEXT,
    response_id     TEXT,
    metadata_json   TEXT,
    PRIMARY KEY (session_id, id)
);
CREATE INDEX IF NOT EXISTS idx_messages_session ON messages(session_id, seq, id);
CREATE TABLE IF NOT EXISTS parts (
    id             TEXT NOT NULL,
    message_id     TEXT NOT NULL,
    session_id     TEXT NOT NULL,
    seq            INTEGER NOT NULL,
    kind           TEXT NOT NULL,
    text           TEXT,
    media_id       TEXT,
    tool_call_id   TEXT,
    tool_name      TEXT,
    tool_args_json TEXT,
    is_error       INTEGER,
    duration_ms    INTEGER,
    metadata_json  TEXT,
    PRIMARY KEY (session_id, id)
);
CREATE INDEX IF NOT EXISTS idx_parts_message ON parts(session_id, message_id, seq);
CREATE INDEX IF NOT EXISTS idx_parts_session ON parts(session_id);
CREATE VIRTUAL TABLE IF NOT EXISTS parts_fts USING fts5(
    part_id UNINDEXED,
    session_id UNINDEXED,
    tool_name,
    text
);
-- Web-only projection (not part of the CLI query schema): one row per line
-- of the archive's media.index.jsonl, ingested at sync time so image refs
-- can resolve pack/offset/length without re-fetching the index.
CREATE TABLE IF NOT EXISTS media (
    id         TEXT PRIMARY KEY,
    media_type TEXT NOT NULL,
    raw_size   INTEGER NOT NULL,
    pack       TEXT NOT NULL,
    offset     INTEGER NOT NULL,
    length     INTEGER NOT NULL
);
`;

export const META_SCHEMA_VERSION_SQL = `
INSERT INTO query_meta (key, value) VALUES ('schema_version', '${QUERY_SCHEMA_VERSION}')
  ON CONFLICT(key) DO UPDATE SET value = excluded.value;
PRAGMA user_version = ${QUERY_SCHEMA_VERSION};
`;
