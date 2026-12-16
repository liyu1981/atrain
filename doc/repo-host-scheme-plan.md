# Host-qualified repo references (multi-forge scheme) — plan

Status: **R1–R4 implemented** (viewer); one more forge = one `hosts/` module.

## Problem

The viewer's archive URL is `/r?repo=<owner/repo>&ref=<hash>`, and
`parseRepoInput` (`web_viewer/src/github/github.ts`) returns
`RepoRef { owner, repo, ref }` with the forge implicit: GitHub. `rawUrl`,
`mediaUrl`, and `fetchLatestCommitSha` hardcode `raw.githubusercontent.com`,
`media.githubusercontent.com`, and `api.github.com`. The cache slug is
`<owner>__<repo>@<ref>`, so the same owner/repo on two forges would collide.

Future forges (GitLab incl. subgroups, Gitea, Codeberg, self-hosted) need the
repo reference to carry its host. Target canonical form:

```
/r?repo=github.com/liyu1981/atrain&ref=<sha>&tab=…
```

## Design

### R1 — `RepoRef` gains `host`

- `interface RepoRef { host: string; owner: string; repo: string; ref: string }`,
  `host` defaults to `github.com` when absent from input.
- `parseRepoInput` accepts, in order:
  1. full URLs on any known host (`https://github.com/o/r`, `https://gitlab.com/o/r/-/tree/<ref>` shapes per host adapter),
  2. ssh URLs (`git@host:owner/repo.git` per host),
  3. `host/owner/repo` (three segments, first containing a `.` → hostname),
  4. bare `owner/repo` → `github.com` (legacy links keep working).
- Ambiguity rule: two segments are never a host; three-or-more segments are
  split by the host adapter (`HostAdapter.parseSegments`), because GitLab
  subgroups make the owner path nested (`gitlab.com/group/sub/repo`).
- Unknown host → parse error with a clear message (no silent guess).

### R2 — host adapter registry

New `web_viewer/src/hosts/`:

- `hosts/types.ts`: `HostAdapter { id; host; parseSegments(segments): {owner, repo, ref} | null; resolveSha(owner, repo, path): Promise<string>; rawUrl(ref, path): string; mediaUrl(ref, path): string; lfsPointer(text): ... }`.
- `hosts/github.ts`: current `github.ts` content moved behind the interface
  (raw/media hosts, unauthenticated `api.github.com` sha resolution, LFS
  pointer format).
- Future forges add one module each; nothing else in the app changes.
- `github.ts` re-exports for now or is deleted with call sites updated
  (`sync/sync.ts`, `app/archive.ts`, views) — no compat shims, per project rule.

### R3 — canonical URL form + rewrite

- The URL the viewer writes after resolution/normalization is
  `repo=<host>/<owner>/<repo>` (host always present).
- On load, a legacy `owner/repo` link parses fine (R1.4) and the URL is
  rewritten to the canonical three-segment form, same pattern as the existing
  `ref=HEAD` → concrete-sha rewrite. Old shared links keep working forever;
  new links are host-explicit.
- Slashes inside a query-param value are legal; no encoding needed.

### R4 — cache identity

- `repoSlug` becomes `<host>__<owner>__<repo>@<ref>`; `meta.json` gains `host`.
- Legacy two-part caches (no host) are purged on home load, reusing the
  existing legacy-`HEAD`-purge effect pattern; caches are disposable by design.
- `RepoStore.open/delete` signatures take the full `RepoRef`.

## Phases

1. **R1+R2 together**: model + registry + parse/canonical rewrite (one PR; the
   parse change is meaningless without adapters threading `host` everywhere).
2. **R3**: URL canonicalization + rewrite + tests (parse cases incl. legacy,
   subgroup, unknown host; rewrite effect).
3. **R4**: slug/meta/purge + tests.
4. Then the README button (see `doc/readme-viewer-button-plan.md`) ships with
   the canonical `repo=github.com/liyu1981/atrain&ref=HEAD` form.

## Out of scope

- Auth for private repos on any forge (viewer is public-repos only today).
- Non-git forges (e.g. hosting without git remote).
- Rewriting the Rust CLI: the archive repo's own remote is orthogonal; this
  scheme is viewer-side browsing only.

## Risks

- Legacy links in the wild keep working via R1.4 + R3 rewrite, so the change is
  backward compatible; the only breakage is local OPFS caches (purged by design).
- Hostname detection (`contains "."`) misclassifies an exotic owner name with a
  dot in a two-segment link? No: two segments are owner/repo by rule, so a dot
  in the owner is safe; only three-segment links are host-split.
- GitLab subgroup paths make owner/repo non-round-trippable for github-shaped
  code; the adapter interface owns that ambiguity from the start.