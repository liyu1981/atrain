# Plan: Integrate Kingfisher secret detection into atrain (Plan A)

**Status:** Approved — low confidence selected, ready for implementation.

## Goal

Replace atrain's hand-written 8-regex redactor (`crates/atrain-core/src/redact.rs`) with
[mongodb/kingfisher](https://github.com/mongodb/kingfisher) (Apache-2.0), an embeddable
Rust secret scanner with 607 built-in rules, so secrets are detected and redacted before
records are written to shards/query DB — including closing the known gap where `pipeline::run`
(pi/PiG ingest) never redacts.

## Scope (Plan A)

| Item | Decision |
|------|----------|
| Action on match | **Redact** matched spans in record text (typed markers, e.g. `«redacted:<rule_id>»`), matching atrain's existing convention. |
| Redacted-metadata storage | **Throw away** — do not store finding metadata in part `metadata`. No audit trail of which rules matched. |
| Confidence threshold | **Low** — `get_builtin_rules(Some(Confidence::Low))`, includes all 607 rules (adds `betterleaks.generic-api-key` over medium). |
| Where to apply | pi/PiG `pipeline::run` (closes known gap) + opencode `OpencodeMapper` text parts, thinking, tool args/results. |
| Save-time gate | Out of scope for Plan A (can be added later as `git save --scan-secrets`). |
| CLI `scan` subcommand | Out of scope for Plan A. |
| Validation feature | **Not enabled** — detection only, fully offline. No provider API calls. |

## Rationale for low confidence

- Kingfisher compiles all rules into a single vectorscan database scanned in one pass; rule count does not linearly increase per-byte cost.
- Kingfisher benchmarks: detection-only runtime is seconds for multi-MB repositories (Linux kernel ~87ms, GitLab ~84ms).
- Low adds only ~1 rule over medium (`betterleaks.generic-api-key`), so perf impact is negligible while coverage is broadest.
- atrain can bear false positives, so broader coverage is preferred.

## Implementation phases (one commit each)

1. **P7-8a** Add `kingfisher-scanner` dependency to `atrain-core`; build internal `SecretScanner` wrapper
   that compiles `get_builtin_rules(Some(Confidence::Low))` once and exposes `scan_text(&str) -> Vec<Finding>`.
2. **P7-8b** Replace atrain's `redact_text`/`redact_value` with Kingfisher-based redaction; keep `redact`
   on/off toggle (`with_redaction(false)`).
3. **P7-8c** Wire redaction into `pipeline::run` for pi/PiG ingest (text per line/fragment before staging).
4. **P7-8d** Wire into opencode mapping (replace `redact: bool` with shared scanner).
5. **P7-8e** Tests: secrets in pi/opencode fixtures never appear in staged records/shards/canonical bytes;
   clean text unchanged; redaction off bypasses.

## Constraints

- Kingfisher requires Rust 1.99+; atrain uses stable 1.100.x — compatible.
- `validation` feature (live provider validation/revocation) makes network calls — **do not enable**.
- `Finding.secret` contains matched values — must not be logged/printed; redact before any output.
- License: Apache-2.0 — compatible with atrain's MIT; include Apache notice on distribution.
- `cargo fmt`, `cargo clippy -D warnings`, `cargo test` gates apply per commit.

## Known reference

- Cloned at `/tmp/kingfisher` for research. Key APIs: `Scanner::new`, `scan_bytes`, `ScannerConfig`,
  `RulesDatabase::from_rule_collection(get_builtin_rules(Some(Confidence::Low)))`,
  `Finding.rule_id/secret/location/confidence/entropy/fingerprint`, `finding.rule().visible()`.
