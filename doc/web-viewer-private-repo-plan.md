# Private repo access for the web viewer — findings and decision

**Status: investigated, implemented, then removed.** The web viewer is
public-repos only. This document records why, with every empirical result, so
the work is not repeated and the next attempt starts informed.

## 1. Goal and constraints

Allow the static web viewer (`web_viewer/`, a 100% client-side SPA deployed to
GitHub Pages) to open **private** atrain archives on GitHub. Hard constraints:

- No backend, no secrets in the bundle, no server-side state.
- Read-only browsing; archive data stays in the user's browser (OPFS).
- Any token the user provides must never leave the browser except to
  `api.github.com` (and the LFS/media hosts, as verified below).

## 2. What was built (and then removed)

A complete private-repo implementation existed in the viewer for a while:

- An OPFS-backed token store (`src/auth/tokenStore.ts`, `auth.json` under the
  viewer's OPFS root; never localStorage/sessionStorage/cookies).
- An auth panel on the home page with a "private repo" checkbox, token status,
  and a forget action.
- A fetch layer that switched transports when a token was present: sha
  resolution and file reads via `api.github.com` (contents/blobs), LFS blobs
  via the LFS batch API's pre-signed download actions.
- Attempts at three authorization methods, in order: OAuth **device flow**
  (in-browser, then "print the curl commands for the terminal"), a **callback
  web flow** (`response_type=token`), and a pasted **fine-grained PAT**.

All of it was removed when the findings below proved client-only access
impossible. The viewer keeps only its public transports.

## 3. Empirical findings

All probes were run against `github.com` from both `curl` (server-side) and a
real browser origin; results were identical in shape every time.

### 3.1 Device flow (OAuth 2.0 device / RFC 8628)

- `POST https://github.com/login/device/code` and
  `POST https://github.com/login/oauth/access_token` send **no CORS headers**.
  In the browser the preflight/actual request fails with
  "No 'Access-Control-Allow-Origin' header is present".
- GitHub's own documentation states the same: for browser SPAs/PWAs the device
  endpoints require "a lightweight backend proxy or native app wrapper".
- A terminal workaround (printing the two `curl` commands and accepting a
  pasted `access_token`) was built and then dropped: it is a dead end UX for a
  viewer whose audience is not living in a terminal for auth.
- A GitHub App is also required for the device flow, and an App only sees repos
  it is **installed** on — every private-repo user would have to install the
  operator's App. Unacceptable friction for a public viewer.

### 3.2 Callback web flow

- GitHub requires a GitHub App to be configured with a **callback URL** for the
  web flow. We do not want to configure one, and a redirect flow adds a
  registered-origin surface we would have to maintain per deployment.
- `response_type=token` (implicit) would avoid a code exchange but ships a
  token through the URL fragment; combined with the callback-URL requirement
  it was rejected.

### 3.3 Fine-grained PAT as a transport key

A pasted PAT *works* for some endpoints, which is what made this attempt
tempting:

| Endpoint | Auth from browser? | Notes |
|---|---|---|
| `api.github.com` (commits, trees, contents, blobs) | **Yes** | CORS preflight passes (`Access-Control-Allow-Origin: *`, authorization allowed). |
| `raw.githubusercontent.com` | **No** | OPTIONS preflight with `Access-Control-Request-Headers: authorization` → 403, even for public repos. |
| `media.githubusercontent.com` | **No** | Same; no query-param auth either (404 with `?Authorization=` / `?access_token=`). |
| `*.git/info/lfs/objects/batch` | **No** | Actual responses carry `Access-Control-Allow-Origin: *`, but the **OPTIONS preflight returns 204 with no CORS headers**; query-param auth is rejected (401). |

The LFS row is the killer: an atrain archive stores its shards in Git LFS (the
format spec's `.gitattributes` rules), so the shard bytes — the actual data —
are only reachable through the batch endpoint (or the auth-less media host,
which is public-only). `api.github.com` serves LFS *pointers*, never bytes,
and the blobs API returns the pointer file for LFS-backed paths.

Consequence: with or without a PAT, a client-only app cannot fetch the shards
of a private LFS archive. The PAT path could at best carry non-LFS files
(manifest, index, session catalogs), which is not a usable archive.

### 3.4 Things that do work (public only)

- `raw.githubusercontent.com` + `media.githubusercontent.com` (CORS `*`),
  unauthenticated — the current public transports.
- `api.github.com` unauthenticated for sha/branch resolution (CORS `*`).

## 4. Conclusion

Private atrain archives cannot be synced by a static, no-backend web viewer.
Every authenticated path that could carry the data fails in the browser:

1. device endpoints: no CORS at all;
2. web flow: requires a configured callback URL (and a GitHub App per-user
   install);
3. PAT + `api.github.com`: CORS-clean, but serves no LFS bytes;
4. PAT + LFS batch: preflight fails;
5. PAT + raw/media: headers rejected, query auth unsupported.

Therefore, to support private repos, one of the following is **necessary**:

- a **hosted app** (the operator's backend proxies authenticated GitHub reads,
  or the operator hosts the archive server-side), or
- a **thin proxy server** run by the user (forwards archive fetches to GitHub
  with the user's token and adds CORS headers), or
- the archive being published **publicly** (status quo).

A format-side variant (shards as regular git blobs instead of LFS) would make
the blobs API sufficient, but that changes the archive format for all users to
solve a private-only problem, and git-blob shards still lose to LFS for size.
It is not recommended as the primary fix.

## 5. Decision

- Remove all private-repo code from the viewer: OPFS token store, auth panel,
  private checkbox, token status/forget, authenticated transports
  (contents/blobs/LFS-batch), and their tests.
- The viewer stays public-repos only; home page copy says so.
- `doc/repo-host-scheme-plan.md` and `doc/web-app-plan.md` already state the
  viewer is public-only; this document supersedes their "future auth" notes
  with the findings above.

## 6. If this is revisited

The least-bad design, when a proxy or hosted app becomes acceptable:

- The proxy holds no secrets: the user's token stays in the browser (OPFS) and
  is sent per-request over HTTPS to the user's own proxy, which forwards it to
  GitHub with `Authorization: Bearer …` and returns the body with CORS headers.
- The proxy needs only two routes: a pass-through for `api.github.com` reads
  and one for the LFS batch endpoint; pre-signed download hrefs can be fetched
  by the browser directly.
- Prefer a GitHub App (contents read-only) over a PAT so permissions are
  minimal; accept the per-user install step, or use the user's PAT with the
  proxy to avoid installs.