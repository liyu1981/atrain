# README "Open Web Viewer" button — plan

Status: **planned** (no code yet).

## Goal

A button at the top of `README.md` that takes a GitHub visitor straight into the
atrain web viewer, already pointed at this repository's archive — no typing, no
copy-paste of repo URLs.

## Current state

- Viewer lives at `https://liyu1981.github.io/atrain/app/` (Pages deploy of
  `web_viewer`, see `.github/workflows/pages.yml`).
- The one archive URL is `/r?repo=<owner/repo>&ref=<ref>`; all view state rides
  in query params.
- `/r` already supports `ref=HEAD`: while online it resolves HEAD to the
  concrete commit sha via the GitHub API and **rewrites the URL**, so the local
  cache and any shared link pin a concrete hash. The "never HEAD" rule applies
  to stored/shared links, not to this entry point.
- `/r` with *no* ref redirects back to the home page, so a ref-less deep link is
  not "direct".
- `README.md` currently links the viewer only in prose (line ~52, "Browse what
  you archived with … the web viewer") and in the links section (line ~122).

## Options

### A. Deep link with `ref=HEAD` (recommended)

Badge/link to (host-qualified canonical form, see
`doc/repo-host-scheme-plan.md` R1/R3):

```
https://liyu1981.github.io/atrain/app/r?repo=github.com/liyu1981/atrain&ref=HEAD
```

- Zero viewer changes; reuses the existing HEAD-resolution path.
- Never goes stale: every click resolves to the current default-branch sha and
  the URL rewrites itself to the pinned hash.
- Renders as the archive route immediately (Loading/Sync panels while it
  downloads), which is exactly "directly go to the viewer".

### B. Deep link with a pinned sha

`.../r?repo=liyu1981/atrain&ref=<sha>` with the sha baked into the README.
Always lands on a concrete hash, but the README goes stale on every push
unless a workflow rewrites it — extra CI churn for no benefit over A. Rejected.

### C. Home-page prefill (`app/?repo=…`)

Requires adding `validateSearch` to the home route to seed `repoInputAtom` /
`repoRefAtom`; the user still clicks **Load**. More viewer work for a worse
entry point. Rejected (keep as a possible future nicety for the home form).

## Button rendering

GitHub renders markdown links as plain text links, so a "button" look needs an
image badge. Two variants:

1. **shields.io static badge** (button-like, one line):

   ```md
   [![Open in Web Viewer](https://img.shields.io/badge/Open_in_Web_Viewer-4f7cff?style=for-the-badge)](https://liyu1981.github.io/atrain/app/r?repo=github.com/liyu1981/atrain&ref=HEAD)
   ```

   Color `#4f7cff` matches the site's `--accent-strong`. Downside: depends on
   shields.io being up (alt text shows otherwise).

2. **Pure-markdown fallback** (no third-party dependency):

   ```md
   [**▶ Open the web viewer**](https://liyu1981.github.io/atrain/app/r?repo=github.com/liyu1981/atrain&ref=HEAD)
   ```

Recommendation: variant 1, with variant 2's text kept inside the existing
prose sentence at line ~52 so the link survives even if badges fail to render.

## Dependency

The three-segment `repo=github.com/owner/repo` form is not accepted by the
viewer yet (`parseRepoInput` only knows `owner/repo` and github URLs). Land
phases R1–R3 of `doc/repo-host-scheme-plan.md` first, or ship the button with
the legacy two-segment form and switch it in R3. Preferred order: scheme first,
button second — the button then uses the canonical form once and never changes.

## Changes (when approved)

1. `README.md`: add the badge line directly under the H1 / status paragraph
   (before `## Install`).
2. `README.md` line ~52: keep the prose link but point it at the same deep link
   (or leave it at the app root — decide at implementation; deep link is
   consistent).
3. No viewer, workflow, or Pages changes.

## Verification

- `curl -sI` the badge target URL → 200 from Pages.
- Open the deep link in a browser: expect the archive route to resolve HEAD,
  rewrite the URL to a concrete sha, and sync `liyu1981/atrain`.
- Markdown lint: README still renders (badge line is a single markdown link).

## Risks

- shields.io outage degrades the badge to alt text; mitigated by the prose link.
- Unauthenticated GitHub API rate limits during HEAD resolution: existing
  behavior, already handled with a fallback in `r.tsx`; unchanged by this plan.