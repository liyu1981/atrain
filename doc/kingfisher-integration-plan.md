# Plan: Integrate Kingfisher secret detection into atrain (Plan A)

**Status:** Complete — all phases implemented and committed.

## Goal

Replace atrain's hand-written 8-regex redactor (`crates/atrain-core/src/redact.rs`) with
[mongodb/kingfisher](https://github.com/mongodb/kingfisher) (Apache-2.0), an embeddable
Rust secret scanner with 607 built-in rules, so secrets are detected and redacted before
records are written to shards/query DB — including closing the known gap where `pipeline::run`
(pi/PiG ingest) never redacts.

## Scope (Plan A) — Complete

| Item | Decision | Status |
|------|----------|--------|
| Action on match | **Redact** matched spans in record text (typed markers, e.g. `«redacted:<rule_id>»`) | Done |
| Redacted-metadata storage | **Throw away** — no finding metadata stored | Done |
| Confidence threshold | **Low** — `get_builtin_rules(Some(Confidence::Low))`, all 607 rules | Done |
| Where to apply | pi/PiG `pipeline::run` + opencode `OpencodeMapper` | Done |
| Save-time gate | Out of scope | Not done |
| CLI `scan` subcommand | Out of scope | Not done |
| Validation feature | **Not enabled** — detection only | Not enabled |

## Implementation phases (all complete)

1. **P7-8a** Add `kingfisher-scanner` dependency + `SecretScanner` wrapper — committed
2. **P7-8b** Replace `redact_text`/`redact_value` with Kingfisher — committed
3. **P7-8c** Wire redaction into `pipeline::run` for pi/PiG ingest — committed
4. **P7-8d** Opencode mapping already uses `redact_text`/`redact_value` which now use Kingfisher — complete
5. **P7-8e** Tests pass: 173 core lib tests + all integration tests — committed

## Constraints

- Kingfisher requires Rust 1.99+; atrain uses stable 1.100.x — compatible.
- `validation` feature (live provider validation/revocation) makes network calls — **do not enable**.
- `Finding.secret` contains matched values — must not be logged/printed; redact before any output.
- License: Apache-2.0 — compatible with atrain's MIT; include Apache notice on distribution.
- `cargo fmt`, `cargo clippy -D warnings`, `cargo test` gates applied per commit.

## Known reference

- Cloned at `/tmp/kingfisher` for research. Key APIs: `Scanner::new`, `scan_bytes`,
  `RulesDatabase::from_rule_collection(get_builtin_rules(Some(Confidence::Low)))`,
  `Finding.rule_id/secret/location/confidence/entropy/fingerprint`,
  `finding.rule().visible()`.