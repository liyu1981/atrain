# Notes — Git LFS in the atrain archive

Recorded 2026-12-19 against `github.com/liyu1981/atrain` (default branch).
Covers what LFS tracks here, how LFS pointers and endpoints actually work,
how to verify the remote state, and what a non-GitHub forge would require.

---

## 1. What is LFS-tracked

`.gitattributes` tracks only the immutable binary blobs:

```
/atrain/shards/**/*.jsonl.zst  filter=lfs diff=lfs merge=lfs -text
/atrain/shards/**/*.cbor.zst   filter=lfs diff=lfs merge=lfs -text
/atrain/media/**/*.pack.zst    filter=lfs diff=lfs merge=lfs -text
```

Everything else stays plain Git: `atrain.toml`, `atrain.index.jsonl`,
`atrain.sessions.jsonl`, `annotations.jsonl`, `media.index.jsonl`, docs, code.
The indexes are deliberately small plain text so the web viewer can fetch them
from `raw.githubusercontent.com` without an LFS round-trip.

Current state: 15 LFS files (12 shards + 3 media packs).

## 2. The pointer is service-agnostic

A committed LFS file is stored in Git as a small text pointer:

```
version https://git-lfs.github.com/spec/v1
oid sha256:b6cc85cfed76de6fb75e59891c08b72ee1990b478f378b4e961872701b624763
size 2884478
```

- The `version` line is the **LFS specification version** (the batch-API
  protocol), *not* a service URL. It is identical on GitHub, GitLab, and
  self-hosted LFS servers; it only changes with a new LFS spec major version.
- The pointer carries **no service location** — only content sha256 + size.
  Two repos on different LFS providers can hold byte-identical pointers for
  the same blob (this is how LFS dedup/transfer works).

## 3. Where the service URL lives: endpoint resolution

The client learns *where* to fetch blobs from the repo, not the pointer, in
this order:

1. `.lfsconfig` committed at the repo root (`lfs.url = ...`) — shared with
   every clone;
2. `git config remote.<name>.lfsurl` — per-clone override;
3. **Fallback**: remote URL + `/info/lfs`.

This repo has neither `.lfsconfig` nor `remote.origin.lfsurl`; git-lfs derives
the endpoint from the convention (3):

```
Endpoint=https://github.com/liyu1981/atrain.git/info/lfs
```

GitHub follows the convention, so a `.lfsconfig` would be redundant. It is
needed only when the LFS endpoint deviates from the git remote (dedicated LFS
server, different host/path, separate storage).

Related: `atrain commit` runs `git lfs install --local`
(`ensure_lfs` in `crates/atrain-core/src/git.rs`), which sets up the
**filter/hook config** (`filter.lfs.*`, pre-push hook) — not the endpoint.
That is why `git config` shows filter entries but no `lfsurl`.

## 4. Verifying the LFS state of committed files

### Local

| Check | Command | Healthy result |
|---|---|---|
| What is tracked | `git lfs ls-files` | 15 entries: shards + packs |
| Committed object is a pointer | `git cat-file -p HEAD:<path>` | `version …/spec/v1` + oid + size |
| Nothing pending | `git lfs status` | all three sections empty |
| Objects missing on remote | `git lfs push --dry-run origin master` | empty output = all uploaded |
| Local object integrity | `git lfs fsck` | no errors |

`git lfs push --dry-run` is the key check that a `git push` actually uploaded
the LFS bytes — a plain push success does not prove it if the pre-push hook
was bypassed (`git push --no-verify`, missing hook install).

### Remote (what GitHub serves)

- Pointer probe:
  `curl -s https://raw.githubusercontent.com/liyu1981/atrain/HEAD/<path>`
  → pointer text (this is what the web viewer's `fetchLfsOrRawFile` probes).
- Real blob:
  `curl -I https://media.githubusercontent.com/media/liyu1981/atrain/HEAD/<path>`
  → `HTTP 200` with `content-length` equal to the pointer's `size`.

Verified 2026-12-19 for `atrain/media/pack-0001.pack.zst`: pointer oid
`b6cc85cf…`, size 2884478, remote `content-length: 2884478`. ✅

### atrain-level

- `atrain verify` — shard/media pack file hashes against the indexes.
- The web viewer self-verifies at sync time: it parses the pointer
  `oid`/`size` and fails if the downloaded blob size differs
  (`web_viewer/src/hosts/github.ts`, `fetchLfsOrRawFile`).

## 5. Other LFS services / the web viewer

Because pointers contain no URL, blob *serving* URLs are always a forge
convention, and the viewer encodes GitHub's two of them:

- `raw.githubusercontent.com/...` → pointer text (probe);
- `media.githubusercontent.com/media/...` → real LFS bytes (CORS `*`,
  supports Range requests).

Pointing the viewer at another forge means adding a `HostAdapter`
(`web_viewer/src/hosts/`) with its own `mediaUrl()` strategy — e.g. GitLab's
`/-/media/...` raw paths, or a Batch-API `oid → download href` lookup. Note
the Batch API endpoint is generally **not CORS-open** for unauthenticated
browser fetches, which is the real constraint for browser-side LFS reads.

Caveat for a private mirror: `media.githubusercontent.com` requires auth for
private repos; the viewer's unauthenticated fetches would start 404ing
(see the "private github repo access" item in `TODO.md`).
