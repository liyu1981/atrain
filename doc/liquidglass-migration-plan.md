# Plan: migrate the web viewer UI to Liquid Glass (liquidglass on shadcn)

Branch: `liquidglass-exp`. Status: **done** — phases 0–5 complete
(components installed, seam rebuilt, views migrated, `glisse` removed,
verified in both themes and with WebGL2 disabled; client JS delta ≈ +100 KB
minified, 3.9 MB → 4.0 MB).

Goal: replace the current `glisse`-based glass styling in `web_viewer/` with
[Liquid Glass UI](https://liquidglass.onemorethink.dev/) components (React,
installed via the shadcn registry), following the kit's own rules for agents.

## 0. Current state (audited)

- Stack already satisfies liquidglass's hard requirements: React 19.3,
  Tailwind CSS v4, Vite 8, TypeScript (`web_viewer/package.json`).
- Existing glass layer: `glisse` v1.0.2, used in six files —
  `src/components/Glass.tsx` (wrappers `Panel`, `Button`, `Glass`, `Progress`,
  `Spinner`), `src/routes/r.tsx`, and the `SearchView`, `TimelineView`,
  `CommitsView`, `StatsView` views — with `.atrain-glass` / `.atrain-panel`
  CSS fallbacks in `src/styles/app.css`.
- Gaps: no shadcn setup (no `components.json`); the tsconfig alias is `~/*`,
  while liquidglass expects the shadcn-default `@/*`; no icon library; no
  `@ui-sdk/*` dependencies.
- liquidglass degrades to plain CSS without WebGL2, honours reduced motion,
  and reads its colours from the page CSS, so it follows the viewer's
  `data-theme` light/dark switching. All compatible with the static
  GitHub-Pages deployment.

## 1. Kit rules that bind this migration

- Install with the pinned CLI (`npx shadcn@4.24.1 add
  https://liquidglass.onemorethink.dev/r/liquid-glass.json`) or copy
  `src/components/liquid-glass/` from
  https://github.com/bilalgursen/liquid-glass verbatim. **Never re-implement,
  port, or "simplify" the engine or shaders**; customise only through props
  and class names (`className`, `bg-*`, `text-*`, `--glass-tint`).
- Requirements: React 19, Tailwind v4, an `@/` alias to the source folder.
- Layout rules (`docs/layout.md`): glass is for **controls**, not layout
  boxes — panels stay plain elements; one control-row height (40/48 px, or
  32 px compact) per row; ≥8 px between glass buttons; `GlassActionButton`
  only once per screen; clear glass needs something to bend (colour/image),
  otherwise use `material="tinted"` with a `bg-*` class; icons for actions
  (with `aria-label`), words for choices.
- Dependencies: most interactive components need `@ui-sdk/core` and
  `@ui-sdk/react`; `RangeSlider`, `Switch`, `Checkbox` (from `controls/`)
  additionally need `three`. The kit ships no icons.

## 2. Phases

### Phase 0 — Setup (small, isolated)

1. Add `@/*` → `./src/*` to `tsconfig.json` `paths` (keep `~/*` for now;
   `vite-tsconfig-paths` picks the new alias up automatically).
2. Init a minimal shadcn config (`components.json`, Tailwind v4 preset) and
   install the components with the **pinned** CLI command above (never
   `@latest`). Fallback if the CLI fights the Vite setup: copy the
   `liquid-glass` folder by hand — explicitly allowed by the kit.
3. Add `@ui-sdk/core` + `@ui-sdk/react`. **Defer `three`** (only
   RangeSlider/Switch/Checkbox need it; ~600 KB bundle cost on a static
   Pages app) and defer an icon pack (`@hugeicons/react` +
   `@hugeicons/core-free-icons`) until a toolbar actually needs icons.

### Phase 1 — Audit & mapping (before touching views)

4. Inventory every `glisse` import and `.atrain-glass` / `.atrain-panel`
   usage; produce the mapping table:
   - `Button` → `GlassButton` (tinted + `bg-*` where the backdrop is flat;
     clear glass over a flat panel reads as a grey pill).
   - `Panel` / `Glass` used as layout boxes → plain panels, **no glass**;
     `GlassCard` only for content cards over colour/motion.
   - `Progress` / `Spinner` → no liquidglass equivalent; keep as-is.
5. Keep `src/components/Glass.tsx` as the seam: re-implement its exports on
   top of liquidglass so views migrate incrementally instead of in one
   big-bang change.

### Phase 2 — Pilot (one view end-to-end)

6. Pilot on **SearchView**: swap its controls to `GlassButton` / `GlassInput`
   (or `GlassSearch` if the layered search UI is wanted), and set one global
   `GlassSurfaceProvider surface="hybrid"` (hybrid ≈ liquid on the dark
   theme, adapts in light).
7. Verify: WebGL2 rendering, light/dark theme switching, the 40/48 px row
   rule, ≥8 px gaps, vitest/jsdom behaviour (no WebGL2 in tests → the CSS
   fallback must not break existing tests), and perf with many surfaces.

### Phase 3 — View-by-view migration

8. `r.tsx` top bar/nav → `GlassButton` / `GlassTabs`. `ThemeToggle` stays
   as-is unless `Switch` is adopted (that pulls in `three` — decide after
   the pilot).
9. `TimelineView`, `CommitsView`, `StatsView`: strip glisse panels to plain
   elements; glass only on control rows; charts (`@tanstack/charts`,
   `d3-milestones`) untouched.
10. Optional stretches (separate commits, easy to drop): `Lightbox` →
    `GlassDialog`; toasts → `GlassToaster`; session-list checkboxes →
    liquidglass `Checkbox`.

### Phase 4 — Cleanup

11. Remove `glisse` from `package.json`, delete the dead `.atrain-glass`
    fallback CSS, update `web_viewer/README.md`.

### Phase 5 — Verification

12. `pnpm typecheck && pnpm test && pnpm build`; visual pass in both themes;
    force-disable WebGL2 to confirm the plain-CSS fallbacks; check the
    bundle-size delta (ui-sdk in, glisse out).

## 3. Audit results & mapping (phase 1, filled in during migration)

Inventory of every `glisse` / glass-CSS usage and its destination:

| Current usage                                     | Where                                             | Destination                                                              |
| ------------------------------------------------- | ------------------------------------------------- | ------------------------------------------------------------------------ |
| `Panel` (Glass.tsx → glisse `Glass`)              | Stats, Timeline, Commits, Search views; `index`, `r` routes | Plain `.atrain-panel` div (layout rule: no glass on containers) — done in the seam |
| `Glass` (glisse)                                  | SessionViewer ×3, StatCard, SessionList           | Plain element (all uses are layout boxes) — done in the seam             |
| `Button variant="filled"` (3)                     | Search, index                                     | `GlassButton material="tinted"` + ribbon background — done in the seam   |
| `Button variant="glass"` (9)                      | Search, SessionList, index, `r`                   | `GlassButton material="clear"` — done in the seam                        |
| `Button destructive loading` (evict)              | index                                             | `GlassButton tinted` red, `disabled` while loading — done in the seam    |
| `Progress`, `Spinner`                             | `r`, index                                        | Plain CSS replacements (no liquidglass equivalent) — done in the seam    |
| `SegmentedControl` (glisse)                       | Stats, Timeline, Commits, `r`                     | `GlassTabs` (phase 3)                                                    |
| `SearchField` (glisse)                            | Search                                            | `GlassInput` (phase 3; `GlassSearch` optional)                          |
| `Dialog` (glisse)                                 | `r`                                               | `GlassDialog` (phase 3)                                                  |
| Raw `.atrain-glass` on `<input>`s                 | index (repo URL + ref fields)                     | `GlassInput` (phase 3)                                                   |
| Raw `.atrain-glass` on 28 px mini-buttons         | Timeline, Commits (zoom/step controls)            | Keep plain or `GlassButton size="sm"` (32 px) — decide per view in phase 3 |
| Raw `.atrain-glass` on popovers/dialogs           | Timeline (popover, modal), `r` (card)             | Plain panels; `GlassDialog`/`GlassPopover` where they are real dialogs    |
| `.lg-*` overrides in app.css (glisse internals)   | app.css                                           | Delete with glisse (phase 4)                                             |

Notes:

- The seam (`src/components/Glass.tsx`) keeps its export API (`Panel`,
  `Button`, `Glass`, `Progress`, `Spinner`), so views migrate incrementally.
- Row heights: the viewer's 28 px (`h-7`) mini-button rows do not match any
  kit size (32/40/48); phase 3 either keeps them plain or moves the row to
  `size="sm"` (32 px).
- `controls/` (RangeSlider/Switch/Checkbox + `three`) shipped with the
  registry but is unused and unbundled; adopting any of them is a phase-3
  decision.

## 4. Risks and open questions

- **Bundle size** on the static Pages viewer — mitigated by deferring
  `three` and icon packs; re-check after each phase.
- **Verbatim rule**: local edits to engine/shader constants break the look
  and violate the kit's rules; customisation is props/`className` only.
- **Surface count**: one shared WebGL2 context, but many glass surfaces still
  cost frames; the "glass on controls, plain panels" layout rule doubles as
  the perf guardrail. The engine's render loop is idle at rest.
- **Tests**: no WebGL2 under jsdom; component-level vitest stays at logic
  level, visual verification stays manual/headless.
- **Out of scope**: the embedded ReAgent tab keeps its own Tailwind UI; only
  its theme-token sync with `data-theme` is relevant here.
- **Open**: whether to adopt `Switch`/`Checkbox` (and therefore `three`) at
  all; whether `GlassSearch` replaces the custom SearchView field; final
  `surface` choice (`hybrid` vs `liquid`) after the pilot.