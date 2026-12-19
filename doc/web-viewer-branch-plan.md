# User-specified branches in the web viewer — plan

Status: **planned** (TODO: `support user specificed branch in web viewer`).
Rev 2: home-page checkbox + branch-name input (replaces the branch-picker
dropdown idea); source string remembered for display; dedicated invalid-branch
error page.

## Problem

The viewer already carries a `ref` end-to-end (`RepoRef.ref`, cache slug
`host__owner__repo@ref`, `tree/<ref>` URL parsing in the GitHub adapter), but
branches are second-class:

1. **No discoverable input syntax.** Only `https://github.com/o/r/tree/<ref>`
   URLs parse to a non-`HEAD` ref. The home form advertises `owner/repo`, and
   there is no `owner/repo@branch` sugar — the user must already know the
   branch name and hand-build a tree URL.
2. **`resolveSha` only knows the default branch.** It calls
   `GET /repos/{o}/{r}/commits?per_page=1` with no `sha=` parameter, so it
   always returns the default-branch head. Two consequences:
   - A branch-name ref is never resolved to a sha, so the cache pins a
     *mutable* branch name — against the app's stated policy ("the app always
     pins a concrete hash now", `routes/index.tsx` legacy-HEAD purge).
   - The cached-repo card's **Update** button resolves the default branch even
     for a cache of a non-default branch, silently switching branches or
     failing.
3. **Slash-containing branch names break raw fetches.** `rawUrl`/`mediaUrl`
   do `encodeURIComponent(r.ref)`, turning `feature/x` into `feature%2Fx`;
   `raw.githubusercontent.com` 404s on that. `parseSegments` already joins
   `tree/...` segments back with `/`, so the parser is fine — the encoders
   are not.
4. **No branch is shown or switchable in the viewer.** The header shows only
   `ref <sha>`, which is meaningless to a user who thinks in branches.

## Design decisions

- **Keep "pin a concrete sha" as the invariant.** A branch is *input sugar*,
  not a storable identity: at load time (online only), resolve
  branch → HEAD sha via the API and rewrite the URL, exactly like today's
  `HEAD` resolution. Cache keys, slugs, and deep links stay sha-only, so two
  branches of one repo never collide (slug already includes the ref).
- **Remember the source string.** When a load is branch-initiated, store the
  user's original input — e.g. `github.com/liyu1981/suwu@branch_a` — in
  `RepoMeta.source`. It is display-only (card + header), so the user can read
  which branch a pinned-sha cache came from. Legacy/sha-only caches simply
  have no `source`.
- **Invalid branch → error page, not a silent fallback.** If resolving the
  branch fails because it does not exist (API 404), show an error page saying
  the branch is invalid, with a link back to the viewer home page. Do not
  fall back to the default branch.
- **Ambiguity rule for `owner/repo@X`:** if `X` matches `/^[0-9a-f]{6,40}$/i`
  treat it as a sha; otherwise a branch/tag name. Rare false positives
  (a branch literally named `abcdef`) are acceptable and can be forced via
  the `tree/` URL form.

## Flows

### Scenario 1 — URL with a branch

`/r?repo=github.com/liyu1981/suwu@branch_a` (or the `tree/branch_a` URL form):

1. Parse → `{ host: github.com, owner: liyu1981, repo: suwu, ref: branch_a,
   source: 'github.com/liyu1981/suwu@branch_a' }`.
2. Online, `ref` is not a sha → "checkout" the branch: resolve its HEAD sha
   via `GET /repos/liyu1981/suwu/commits/branch_a`.
3. Rewrite the URL to the sha (`?repo=github.com/liyu1981/suwu&ref=<sha>`),
   carry `source` through, then run the normal sync/cache flow keyed on the
   sha; persist `source` in the cache meta.
4. **Branch not found (404):** error page — "Branch `branch_a` does not exist
   in `liyu1981/suwu`" — plus a **Back to home** link (viewer home). No cache
   is created. (Non-404 failures — rate limit, offline — keep the existing
   generic error/loading treatment, not the invalid-branch page.)
5. Offline with an unresolved branch ref: cannot check out; bounce home with
   the input prefilled and a notice ("branch names need one online load; open
   the cached commit or retry online").

### Scenario 2 — home page input

Form layout:

```
<repo url input>  [ ] custom branch  [Load]
```

Checked:

```
<repo url input>  [x] custom branch  <branch name input>  [Load]
```

- Unchecked: today's behavior (default branch / `HEAD` resolution); the
  branch input is unmounted and its value ignored.
- Checked: on submit the app composes `<repo>@<branch>` from the two fields
  (repo field may be `owner/repo` or a full URL) and navigates exactly as in
  Scenario 1 — resolve branch HEAD to sha, rewrite URL, remember source.
- Validation: with the checkbox on, an empty branch name disables Load (or
  shows the same inline error as an invalid repo); branch names are otherwise
  free text (slashes allowed).
- Pre-fill symmetry: a bounced-back cache (`Not cached yet… press Load`)
  restores both the repo input and, if the pending ref was branch-initiated,
  the checkbox + branch name.

## Work items

### W1 — Host adapter: ref-aware sha resolution (+ encoding fix)

`web_viewer/src/hosts/{types,github,index}.ts`

- `HostAdapter.resolveSha(owner, repo, ref?, signal)`: when `ref` is given and
  is not a bare sha, resolve via `GET /repos/{o}/{r}/commits/{ref}` (accepts
  branch, tag, or sha); keep the existing default-branch call when absent.
  Keep the `HEAD` sentinel resolving to the default branch. Surface 404
  distinctly (reuse/extend `NotFoundError`) so `/r` can tell "invalid branch"
  from transport failures.
- Fix slash encoding: encode ref *per path segment* (`ref.split('/').map(
  encodeURIComponent).join('/')`) in `rawUrl` and `mediaUrl`; verify
  `api.github.com/.../commits/{ref}` behavior for slash refs the same way.
- No branch-listing API needed (the user types the branch name; no picker).

### W2 — Input syntax + load flow (Scenario 1)

`web_viewer/src/hosts/index.ts`, `web_viewer/src/routes/r.tsx`

- `parseRepoInput` accepts `owner/repo@branch` (bare form → default host, and
  `host/owner/repo@branch`); strip `@branch` before segment splitting; reuse
  the ambiguity rule above to fill `RepoRef.ref`. `tree/<ref>` URLs keep
  working and normalize to the same path.
- `RepoRef`/`RepoInput` gains an optional `source` (the original input string,
  set when a branch was named) so the label survives parse → /r → sync.
- Generalize the `HEAD`-resolution effect in `/r` to "resolve any non-sha ref
  to a sha while online, then rewrite the URL" (rename `headSha` state
  accordingly). While pending, hold the sync as today.
- 404 during resolution → render the invalid-branch error page (ErrorPanel +
  home link); never create a cache for it.
- Offline + non-sha ref: bounce home prefilled + notice (see Scenario 1.5).

### W3 — Home page checkbox + branch input (Scenario 2)

`web_viewer/src/routes/index.tsx`, `web_viewer/src/app/atoms.ts`

- Add a "custom branch" checkbox + conditional branch-name text input to the
  form row; compose `<repo>@<branch>` on submit and navigate with
  `source` attached.
- Persist the checkbox/branch state in atoms (`repoBranchAtom`,
  `useCustomBranchAtom` or a single composite) so the bounce-back prefill in
  W2/Scenario 2 restores it.
- Unchecked path is byte-for-byte today's behavior.

### W4 — Source display + branch-aware Update

`web_viewer/src/storage/repoStore.ts`, `web_viewer/src/app/archive.ts`,
`web_viewer/src/sync/sync.ts`, `web_viewer/src/routes/index.tsx`

- `RepoMeta` gains `source?: string`; sync persists it when the load was
  branch-initiated (thread through `ArchiveRequest`). Additive/optional — no
  cache migration.
- Cached-repo card: show the source line (e.g. `source github.com/liyu1981/
  suwu@branch_a`) above/beside `ref <sha>` when present.
- Viewer header (`/r`): show the source string next to the ref display when
  the archive meta has one, so the user always sees the human-readable
  origin of the pinned sha.
- **Update** button: when the cache has a branch-initiated source, resolve
  that branch's head (tooltip: "sync to latest commit on `<branch>`") instead
  of the default branch; default-branch Update otherwise. Reuse the existing
  `replace=<stale sha>` eviction flow.

### W5 — Tests + docs

- `tests/github.test.ts` (or new `hosts.test.ts`): `owner/repo@branch`,
  `host/owner/repo@branch`, `tree/a/b/c` (release branches with slashes),
  sha-vs-branch disambiguation (`@<sha>` vs `@<name>`); `rawUrl`/`mediaUrl`
  no longer `%2F`-encode ref slashes; mocked `resolveSha(ref)` — success,
  404 (`NotFoundError`), and transport error are distinguishable.
- Route-level test (if harness allows; otherwise manual QA checklist):
  branch URL resolves → URL rewritten to sha → cache meta carries `source`;
  404 branch renders the invalid-branch page with home link; checkbox flow
  composes the same URL as typing it.
- `web_viewer/README.md`: document the `@branch` syntax, the checkbox,
  source display, Update semantics, and the invalid-branch behavior.
- Mark the TODO item done when shipped.

## Rev 3 addendum — duplicate-cache prompt (shipped)

Repeatedly opening a `?ref=HEAD` link after HEAD moved created a new
sha-keyed cache each time, piling up duplicate cards for one repo. Now, when
`/r` finds the exact ref is **not** cached but a cache for the same
`host/owner/repo` exists at a different ref, it pauses before syncing and
prompts:

- **Upgrade existing cache** — sync the requested ref, then evict the old
  cache (reuses the Update button's `replace=<stale ref>` flow);
- **Create a new cache** — keep both side by side (previous behavior);
- plus a *Back to repo picker* link.

The prompt is skipped in the Update flow (`replace` already set) and when
offline (the existing bounce-home applies). The most recently synced sibling
is offered; extra siblings are only counted.

## Out of scope

- Branch *listing/picker* UI (user types the branch name; may revisit).
- Tags as a separate concept (the same `commits/{ref}` path covers tags for
  free; no dedicated tag UI).
- Branch *tracking* (auto-follow a branch head over time) — Update is manual,
  as today.
- Private-repo auth (separate TODO) — resolution uses the same
  unauthenticated API as sha resolution today.
- Non-GitHub forges beyond adding the ref-aware `resolveSha` (no other
  adapters exist yet).

## Rollout

W1 → W2 is the minimal useful slice (typed/pasted branch URLs just work, pin
shas, and error cleanly on bad branches). W3 adds the friendly home-page form;
W4 adds the source memory and correct Update. No cache format migration
needed (`source` is additive and optional).