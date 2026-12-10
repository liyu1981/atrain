#!/usr/bin/env python3
"""Generate anonymized/synthetic atrain test fixtures.

Everything here is synthetic: fake paths, fake IDs, fake models, and fake
secrets that are obviously not real. Never put real session data or real
credentials in fixtures.

Outputs (relative to the fixtures/ directory):

  pi/sessions/example-project/       two synthetic pi session v3 JSONL files
  pi/sessions/example-project/       + edge_cases.jsonl (malformed/truncated/unknown)
  pig/sessions/example-project/      one synthetic PiG session with an embedded image
  secrets/sessions/example-project/  one session laden with fake secrets
  opencode/legacy.db                 legacy-only synthetic opencode DB
  opencode/v2.db                     v2-only synthetic opencode DB
  opencode/both.db                   both table families, overlapping IDs
  opencode/regenerate.sh             re-runs this script

Usage: python3 make_fixtures.py   (idempotent; overwrites its outputs)
"""

import base64
import json
import os
import sqlite3
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.dirname(HERE)

# A real, minimal 1x1 transparent PNG (not sensitive; used as image fixture).
PNG_1PX_B64 = (
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4"
    "2mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
)

TS0 = "2026-11-01T10:00:00.000Z"


def ts(offset_ms: int) -> str:
    # Deterministic ISO timestamps derived from TS0 + offset.
    import datetime

    base = datetime.datetime(2026, 11, 1, 10, 0, 0, tzinfo=datetime.timezone.utc)
    return (base + datetime.timedelta(milliseconds=offset_ms)).strftime(
        "%Y-%m-%dT%H:%M:%S.%f"
    )[:-3] + "Z"


def epoch_ms(offset_ms: int) -> int:
    import datetime

    base = datetime.datetime(2026, 11, 1, 10, 0, 0, tzinfo=datetime.timezone.utc)
    return int((base + datetime.timedelta(milliseconds=offset_ms)).timestamp() * 1000)


def write_jsonl(path: str, lines: list[str]) -> None:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        for line in lines:
            f.write(line if line.endswith("\n") else line + "\n")


def j(obj) -> str:
    return json.dumps(obj, separators=(",", ":"), sort_keys=False)


# --------------------------------------------------------------------------
# pi / PiG session v3 fixtures
# --------------------------------------------------------------------------


def session_header(sid: str, cwd: str) -> dict:
    return {
        "type": "session",
        "version": 3,
        "id": sid,
        "timestamp": TS0,
        "cwd": cwd,
    }


def model_change(eid, parent, off, provider, model) -> dict:
    return {
        "type": "model_change",
        "id": eid,
        "parentId": parent,
        "timestamp": ts(off),
        "provider": provider,
        "modelId": model,
    }


def thinking_level_change(eid, parent, off, level) -> dict:
    return {
        "type": "thinking_level_change",
        "id": eid,
        "parentId": parent,
        "timestamp": ts(off),
        "thinkingLevel": level,
    }


def user_message(eid, parent, off, text) -> dict:
    return {
        "type": "message",
        "id": eid,
        "parentId": parent,
        "timestamp": ts(off),
        "message": {"role": "user", "content": [{"type": "text", "text": text}]},
    }


def assistant_message(
    eid, parent, off, parts, model="example-model", stop="stopReason"
) -> dict:
    usage = {
        "input": 100,
        "output": 50,
        "cacheRead": 0,
        "cacheWrite": 0,
        "reasoning": 10,
        "totalTokens": 150,
        "cost": {
            "input": "0.000100",
            "output": "0.000200",
            "total": "0.000300",
            "totalFromProvider": False,
        },
    }
    return {
        "type": "message",
        "id": eid,
        "parentId": parent,
        "timestamp": ts(off),
        "message": {
            "role": "assistant",
            "content": parts,
            "api": "openai-chat",
            "provider": "example-provider",
            "model": model,
            "usage": usage,
            "stopReason": stop,
            "durationMs": 1234,
            "thinkingLevel": "high",
        },
    }


def tool_result_message(eid, parent, off, call_id, tool_name, text, is_error=False) -> dict:
    return {
        "type": "message",
        "id": eid,
        "parentId": parent,
        "timestamp": ts(off),
        "message": {
            "role": "toolResult",
            "toolCallId": call_id,
            "toolName": tool_name,
            "content": [{"type": "text", "text": text}],
            "isError": is_error,
            "durationMs": 60,
        },
    }


def context_edit(eid, parent, off, target, replacement) -> dict:
    return {
        "type": "context_edit",
        "id": eid,
        "parentId": parent,
        "timestamp": ts(off),
        "targetId": target,
        "replacement": replacement,
    }


def build_pi_session_1() -> list[str]:
    """Text + thinking + toolCall + toolResult + model/thinking changes."""
    lines = [j(session_header("11111111-1111-4111-8111-111111111111", "/home/dev/example-project"))]
    lines.append(j(model_change("e0001", None, 1_000, "example-provider", "example-model-v1")))
    lines.append(j(thinking_level_change("e0002", "e0001", 1_100, "high")))
    lines.append(
        j(user_message("e0003", "e0002", 2_000, "Please list the files in the project root."))
    )
    lines.append(
        j(
            assistant_message(
                "e0004",
                "e0003",
                3_000,
                [
                    {"type": "thinking", "thinking": "I should run ls.", "thinkingSignature": "sig-fake"},
                    {
                        "type": "toolCall",
                        "id": "call_0001",
                        "name": "bash",
                        "arguments": {"command": "ls -la", "timeout": 30},
                    },
                ],
                stop="toolUse",
            )
        )
    )
    lines.append(
        j(tool_result_message("e0005", "e0004", 4_000, "call_0001", "bash", "Cargo.toml\nREADME.md\n"))
    )
    lines.append(
        j(
            assistant_message(
                "e0006",
                "e0005",
                5_000,
                [{"type": "text", "text": "The project root contains Cargo.toml and README.md."}],
            )
        )
    )
    lines.append(j(model_change("e0007", "e0006", 6_000, "example-provider", "example-model-v2")))
    lines.append(
        j(
            assistant_message(
                "e0008",
                "e0007",
                7_000,
                [{"type": "text", "text": "Switched models; continuing."}],
                model="example-model-v2",
            )
        )
    )
    return lines


def build_pi_session_2() -> list[str]:
    """Failed tool result + context_edit + system message."""
    lines = [j(session_header("22222222-2222-4222-8222-222222222222", "/home/dev/example-project"))]
    lines.append(j(model_change("f0001", None, 1_000, "example-provider", "example-model-v1")))
    lines.append(
        j(
            {
                "type": "message",
                "id": "f0000",
                "parentId": "f0001",
                "timestamp": ts(500),
                "message": {
                    "role": "system",
                    "content": "You are a synthetic fixture assistant for atrain tests.",
                },
            }
        )
    )
    lines.append(j(user_message("f0002", "f0000", 2_000, "Read the missing file.")))
    lines.append(
        j(
            assistant_message(
                "f0003",
                "f0002",
                3_000,
                [
                    {
                        "type": "toolCall",
                        "id": "call_0101",
                        "name": "read",
                        "arguments": {"path": "/home/dev/example-project/does_not_exist.txt"},
                    }
                ],
                stop="toolUse",
            )
        )
    )
    lines.append(
        j(tool_result_message("f0004", "f0003", 4_000, "call_0101", "read", "file not found", is_error=True))
    )
    lines.append(j(context_edit("f0005", "f0004", 5_000, "f0003", "trimmed context")))
    lines.append(
        j(assistant_message("f0006", "f0005", 6_000, [{"type": "text", "text": "That file does not exist."}]))
    )
    return lines


def build_pi_edge_cases() -> list[str]:
    """Unknown event type, string content, malformed line, truncated final line."""
    lines = [j(session_header("33333333-3333-4333-8333-333333333333", "/home/dev/example-project"))]
    lines.append(j(model_change("g0001", None, 1_000, "example-provider", "example-model-v1")))
    # Unknown future event type: adapters must keep raw JSON, never drop.
    lines.append(
        j(
            {
                "type": "future_widget_event",
                "id": "g0002",
                "parentId": "g0001",
                "timestamp": ts(2_000),
                "widget": {"kind": "progress", "pct": 42},
            }
        )
    )
    # String content (observed in real pi sessions).
    lines.append(
        j(
            {
                "type": "message",
                "id": "g0003",
                "parentId": "g0002",
                "timestamp": ts(3_000),
                "message": {"role": "system", "content": "plain string content"},
            }
        )
    )
    # A deliberately malformed line (not valid JSON).
    lines.append('{"type":"message","id":"g0004", truncated')
    return lines  # final line intentionally lacks a trailing newline (partial write)


def build_pig_session_with_image() -> list[str]:
    """Same v3 schema as pi, with an embedded base64 image part."""
    lines = [j(session_header("44444444-4444-4444-8444-444444444444", "/home/dev/pig-project"))]
    lines.append(j(model_change("h0001", None, 1_000, "example-provider", "example-model-v1")))
    lines.append(j(user_message("h0002", "h0001", 2_000, "What does this image show?")))
    lines.append(
        j(
            {
                "type": "message",
                "id": "h0003",
                "parentId": "h0002",
                "timestamp": ts(3_000),
                "message": {
                    "role": "user",
                    "content": [
                        {"type": "text", "text": "See attached:"},
                        {
                            "type": "image",
                            "mediaType": "image/png",
                            "data": PNG_1PX_B64,
                        },
                    ],
                },
            }
        )
    )
    lines.append(
        j(assistant_message("h0004", "h0003", 4_000, [{"type": "text", "text": "A 1x1 transparent pixel."}]))
    )
    return lines


# --------------------------------------------------------------------------
# secret-laden fixture (all secrets are obviously fake)
# --------------------------------------------------------------------------

FAKE_SECRETS = [
    "sk-FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE",
    "sk-or-v1-FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE",
    "ghp_FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE12",
    "github_pat_11FAKEFAKEFAKEFAKE_FAKEFAKEFAKEFAKEFAKEFAKE",
    "AKIAFAKEFAKEFAKEFAKEFA",
    "wJalrXUtnF/APLFAKEFAKEFAKEFAKEFAKEFAKEFAKE123",
    "Bearer FAKEFAKEFAKEFAKEFAKEFAKEBEARERTOKEN",
    "OPENAI_API_KEY=sk-FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE",
    "MY_TOKEN=ghp_FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE34",
    "DB_SECRET=notarealsecret-but-looks-like-one",
]

PRIVATE_KEY_BLOCK = (
    "-----BEGIN FAKE PRIVATE KEY-----\n"
    "RkFLRUtFWUZBS0VLRVlGQUtFS0VZRkFLRUtFWUZBS0VLRVlGQUtFS0VZ\n"
    "RkFLRUtFWUZBS0VLRVlGQUtFS0VZRkFLRUtFWUZBS0VLRVlGQUtFS0VZ\n"
    "-----END FAKE PRIVATE KEY-----"
)


def build_secrets_session() -> list[str]:
    lines = [j(session_header("55555555-5555-4555-8555-555555555555", "/home/dev/example-project"))]
    lines.append(j(model_change("k0001", None, 1_000, "example-provider", "example-model-v1")))
    lines.append(j(user_message("k0002", "k0001", 2_000, "Print the environment and curl headers.")))
    env_blob = "\\n".join(FAKE_SECRETS[:8])
    header_blob = "\\n".join(FAKE_SECRETS[6:])
    lines.append(
        j(
            assistant_message(
                "k0003",
                "k0002",
                3_000,
                [
                    {"type": "toolCall", "id": "call_9001", "name": "bash", "arguments": {"command": "env | grep -E 'KEY|TOKEN|SECRET'"}},
                ],
                stop="toolUse",
            )
        )
    )
    lines.append(
        j(tool_result_message("k0004", "k0003", 4_000, "call_9001", "bash", env_blob))
    )
    lines.append(
        j(
            assistant_message(
                "k0005",
                "k0004",
                5_000,
                [{"type": "toolCall", "id": "call_9002", "name": "bash", "arguments": {"command": "curl -H 'Authorization: Bearer FAKEFAKEFAKEFAKEFAKEFAKEBEARERTOKEN' https://example.invalid"}}],
                stop="toolUse",
            )
        )
    )
    lines.append(
        j(tool_result_message("k0006", "k0005", 6_000, "call_9002", "bash", header_blob))
    )
    lines.append(
        j(
            assistant_message(
                "k0007",
                "k0006",
                7_000,
                [{"type": "text", "text": "Also found in the repo:\n" + PRIVATE_KEY_BLOCK}],
            )
        )
    )
    return lines


# --------------------------------------------------------------------------
# synthetic opencode DBs
# --------------------------------------------------------------------------

LEGACY_SCHEMA = """
CREATE TABLE project (
  id TEXT PRIMARY KEY, worktree TEXT, vcs TEXT, name TEXT,
  time_created INTEGER, time_updated INTEGER
);
CREATE TABLE session (
  id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, slug TEXT,
  directory TEXT, title TEXT, version INTEGER,
  time_created INTEGER, time_updated INTEGER,
  agent TEXT, model TEXT, cost REAL,
  tokens_input INTEGER, tokens_output INTEGER, metadata TEXT
);
CREATE TABLE message (
  id TEXT PRIMARY KEY, session_id TEXT,
  time_created INTEGER, time_updated INTEGER, data TEXT
);
CREATE TABLE part (
  id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT,
  time_created INTEGER, time_updated INTEGER, data TEXT
);
CREATE TABLE account (id TEXT PRIMARY KEY, email TEXT);
CREATE TABLE credential (id TEXT PRIMARY KEY, account_id TEXT, value TEXT);
"""

V2_SCHEMA = """
CREATE TABLE project (
  id TEXT PRIMARY KEY, worktree TEXT, vcs TEXT, name TEXT,
  time_created INTEGER, time_updated INTEGER
);
CREATE TABLE session_v2 (
  id TEXT PRIMARY KEY, project_id TEXT, workspace_id TEXT, parent_id TEXT,
  fork_session_id TEXT, slug TEXT, directory TEXT, title TEXT, version INTEGER,
  cost REAL, tokens_input INTEGER, tokens_output INTEGER,
  agent TEXT, model TEXT, time_created INTEGER, time_updated INTEGER
);
CREATE TABLE session_message (
  id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER,
  time_created INTEGER, time_updated INTEGER, data TEXT
);
CREATE TABLE session_part (
  message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT,
  time_created INTEGER, time_updated INTEGER, data TEXT
);
CREATE TABLE account (id TEXT PRIMARY KEY, email TEXT);
CREATE TABLE credential (id TEXT PRIMARY KEY, account_id TEXT, value TEXT);
"""


def oc_rows(conn: sqlite3.Connection, legacy: bool, v2: bool, sessions: list[str]) -> None:
    """Populate a synthetic opencode DB.

    `sessions` are session IDs to write. When both families are present, the
    same session/message IDs exist in both (the migration-era duplication that
    the adapter must reconcile).
    """
    if legacy:
        conn.executescript(LEGACY_SCHEMA)
    if v2:
        conn.executescript(
            V2_SCHEMA.replace("CREATE TABLE project", "CREATE TABLE IF NOT EXISTS project")
            .replace("CREATE TABLE account", "CREATE TABLE IF NOT EXISTS account")
            .replace("CREATE TABLE credential", "CREATE TABLE IF NOT EXISTS credential")
        )
    # project row (same table shape in both schemas)
    conn.execute(
        "INSERT INTO project VALUES ('proj-1', '/home/dev/example-project', 'git', 'example-project', ?, ?)",
        (epoch_ms(0), epoch_ms(9_000_000)),
    )
    # Credential tables: deliberately populated with fake data. Adapters use an
    # allowlist and must never read these tables.
    conn.execute("INSERT INTO account VALUES ('acct-1', 'fake@example.invalid')")
    conn.execute("INSERT INTO credential VALUES ('cred-1', 'acct-1', 'DO_NOT_INGEST_FAKE_SECRET')")

    for i, sid in enumerate(sessions):
        title = f"Synthetic session {sid[-4:]}"
        created, updated = epoch_ms(i * 10_000), epoch_ms(i * 10_000 + 8_000)
        if legacy:
            conn.execute(
                "INSERT INTO session VALUES ('sess-" + sid + "', 'proj-1', NULL, ?, "
                "'/home/dev/example-project', ?, 3, ?, ?, 'build', "
                "'opencode/example-model', 0.01, 120, 60, '{}')",
                (f"synthetic-{sid[-4:]}", title, created, updated),
            )
        if v2:
            conn.execute(
                "INSERT INTO session_v2 VALUES ('sess-" + sid + "', 'proj-1', 'ws-1', NULL, "
                "NULL, ?, '/home/dev/example-project', ?, 3, 0.01, 120, 60, "
                "'build', 'opencode/example-model', ?, ?)",
                (f"synthetic-{sid[-4:]}", title, created, updated),
            )

        msgs = [
            ("msg-" + sid + "-u", "user", 1, {"role": "user", "text": "Summarize the diff."}),
            ("msg-" + sid + "-a", "assistant", 2, {"role": "assistant", "text": "Here is the summary."}),
        ]
        for mid, mtype, seq, data in msgs:
            data_json = json.dumps(data)
            if legacy:
                conn.execute(
                    "INSERT INTO message VALUES (?, ?, ?, ?, ?)",
                    (mid, "sess-" + sid, created, updated, data_json),
                )
            if v2:
                conn.execute(
                    "INSERT INTO session_message VALUES (?, ?, ?, ?, ?, ?, ?)",
                    (mid, "sess-" + sid, mtype, seq, created, updated, data_json),
                )

        parts = [
            {"type": "step-start"},
            {"type": "text", "text": "Working on it."},
            {"type": "reasoning", "text": "Let me check the diff.", "time": {"start": created, "end": created + 500}},
            {
                "type": "tool",
                "callID": "call-" + sid,
                "tool": "bash",
                "state": {"status": "completed", "input": {"command": "git diff"}, "output": "diff --git a/x b/x\n+fake line\n"},
            },
            {"type": "patch", "diff": "diff --git a/x b/x\n+fake line\n"},
        ]
        for ordinal, part in enumerate(parts):
            part_json = json.dumps(part)
            ptype = part.get("type", "unknown")
            call_id = part.get("callID")
            if legacy:
                conn.execute(
                    "INSERT INTO part VALUES (?, ?, ?, ?, ?, ?)",
                    (f"part-{sid}-{ordinal}", "msg-" + sid + "-a", "sess-" + sid, created, updated, part_json),
                )
            if v2:
                conn.execute(
                    "INSERT INTO session_part VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                    ("msg-" + sid + "-a", "sess-" + sid, ordinal, ptype, call_id, created, updated, part_json),
                )
    conn.commit()


def build_opencode_dbs() -> None:
    out = os.path.join(FIXTURES, "opencode")
    os.makedirs(out, exist_ok=True)
    for name, legacy, v2, sessions in [
        ("legacy.db", True, False, ["0001"]),
        ("v2.db", False, True, ["0002"]),
        ("both.db", True, True, ["0003", "0004"]),
    ]:
        path = os.path.join(out, name)
        if os.path.exists(path):
            os.remove(path)
        conn = sqlite3.connect(path)
        oc_rows(conn, legacy, v2, sessions)
        conn.close()
    with open(os.path.join(out, "regenerate.sh"), "w") as f:
        f.write("#!/bin/sh\n# Re-generates the synthetic opencode fixture DBs.\nexec python3 ../tools/make_fixtures.py\n")
    os.chmod(os.path.join(out, "regenerate.sh"), 0o755)


def main() -> int:
    pi_dir = os.path.join(FIXTURES, "pi", "sessions", "example-project")
    pig_dir = os.path.join(FIXTURES, "pig", "sessions", "example-project")
    sec_dir = os.path.join(FIXTURES, "secrets", "sessions", "example-project")

    write_jsonl(os.path.join(pi_dir, "session-01.jsonl"), build_pi_session_1())
    write_jsonl(os.path.join(pi_dir, "session-02.jsonl"), build_pi_session_2())
    # Edge cases are written raw so the malformed/partial lines stay exact.
    edge_path = os.path.join(pi_dir, "edge-cases.jsonl")
    with open(edge_path, "w", encoding="utf-8") as f:
        for line in build_pi_edge_cases():
            f.write(line + "\n")
    # Strip the final newline to simulate a truncated/partial final line.
    with open(edge_path, "rb") as f:
        data = f.read()
    if data.endswith(b"\n"):
        with open(edge_path, "wb") as f:
            f.write(data[:-1])

    write_jsonl(os.path.join(pig_dir, "session-01.jsonl"), build_pig_session_with_image())
    write_jsonl(os.path.join(sec_dir, "session-01.jsonl"), build_secrets_session())
    build_opencode_dbs()

    print("fixtures generated under", FIXTURES)
    return 0


if __name__ == "__main__":
    sys.exit(main())