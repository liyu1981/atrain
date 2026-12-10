# Privacy and redaction

Agent sessions are unusually sensitive: they can contain source code, internal
hostnames, customer data, credentials, and half-finished thoughts. atrain is designed
to reduce accidental exposure, but it is not a guarantee. Treat an archive as sensitive
data.

## What atrain does

### Redaction before storage

Redaction runs during scan, before records reach staging. It covers message text,
thinking, tool arguments, and tool results. Matches are replaced with stable typed
markers derived from the scanner's rule ID:

```text
«redacted:openai-api-key»
«redacted:github-token»
«redacted:private-key»
```

Built-in patterns include:

- OpenAI/Anthropic keys (`sk-...`, `sk-or-v1-...`)
- GitHub tokens (`ghp_`, `gho_`, `github_pat_`)
- GitLab tokens (`glpat-`)
- AWS access keys (`AKIA...`)
- Bearer tokens
- `*_API_KEY=`, `*_TOKEN=`, `*_SECRET=` assignments
- Private key blocks

The current scanner uses Kingfisher's built-in rule catalog. The manifest carries
`[privacy].extra_patterns` for future custom rules, but the CLI scan pipeline does not
apply them yet; treat the built-in catalog as the current coverage.

### Credential stores are never read

Source adapters read only session/message/part data. For opencode, only allowlisted
tables are touched; `account`, `credential`, and other auth tables are never read.

### Local state stays local

`.atrain/` is gitignored and never committed. It contains staging, the query database,
caches, locks, logs, and a per-checkout instance ID. It is not part of archive identity.

### Binary media is separate

Images and attachments are stored as content-addressed blobs in separate packs, never
inline or base64 in records. Duplicate blobs are stored once.

### Cost is not a float

Cost is stored as a decimal string. Float casts are used only for display rollups, so
sums do not silently drift.

## What atrain does not do

- **It is not a secret scanner guarantee.** Redaction is pattern-based. Novel token
  formats, unusual encodings, secrets split across messages, or secrets in binary media
  may not be caught.
- **It does not encrypt the archive.** Shards are compressed, not encrypted. Anyone
  with repository access can read them.
- **It does not scrub media.** Image and attachment bytes are stored as-is (after
  content hashing and packing).
- **It does not prevent you from committing `.atrain/`.** The generated `.gitignore`
  covers it; do not remove those lines.
- **It does not rewrite history.** If a secret is committed, rotate it and treat the
  archive as exposed; rewriting immutable shard history is out of scope.

## Recommendations

1. Keep `redact = true`.
2. Review a sample of sealed sessions before pushing to a shared remote.
3. Use a **private** repository for personal archives.
4. Review redaction output for your organization's token formats; the built-in rules
   are not exhaustive.
5. Do not store the archive in a public repository unless you have reviewed the
   content and accept the exposure.
6. Rotate any credential that may have been captured, even if redaction appears to have
   caught it.
7. Back up `.atrain/` only if you need local staging or the query database; it is
   rebuildable, but it may contain unredacted source data from a failed scan.

## Disabling redaction

The current CLI scan pipeline always redacts; there is no supported `atrain` flag that
turns it off. The core opencode mapper exposes `with_redaction(false)` as an audit
escape hatch for library callers. If you use it, do so in an isolated repository,
review the output, and re-enable redaction afterwards.

Next: [Recovery and troubleshooting](recovery.md).
