# AGENTS.md

## Commit rule

- Do **not** create a Git commit on your own initiative.
- Only commit when the user explicitly asks you to commit.
- When asked, make **one** commit for that request, then return to waiting for the next
  explicit commit request.
- Do not make follow-up, cleanup, or "while I'm here" commits without a new request.
- Do not amend, rebase, push, or rewrite history unless the user explicitly asks for
  that as well.
- When asked to commit, **always include any changes to `TODO.md`** in that commit,
  even if they are the user's own edits and unrelated to the code change being committed.

## Versioning

- The npm wrapper package in `npm/atrain/` does **not** follow the overall atrain
  project version. It is versioned independently in `npm/atrain/package.json`.
- When bumping the atrain project version (workspace `Cargo.toml` and `Cargo.lock`),
  leave `npm/atrain/package.json` out of the bump.
