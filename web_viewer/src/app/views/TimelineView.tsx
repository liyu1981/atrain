// Timeline tab: one d3-milestones lane per registered committer, one node per
// session (source pill + truncated title at its start time), with the git
// commits each session mentioned rendered as chips on the node label.
//
// Interaction mirrors the Commits tab: zoom buttons scale the natural-size
// canvas, drag-to-pan moves native scroll offsets, fit scales to the area.
//
// Data: sessions + committer attribution from the query DB
// (`getTimelineSessions`), commit mentions from the links graph (`useLinksGraph`
// guarantees the links tables are ingested before we read them).
import { useNavigate } from '@tanstack/react-router';
import { createPortal } from 'react-dom';
import milestones from 'd3-milestones';
import 'd3-milestones/build/d3-milestones.css';
import { useEffect, useMemo, useRef, useState } from 'react';
import { GlassButton, GlassCard, GlassTabs } from '@/components/liquid-glass';
import { GlassInput } from '@/components/liquid-glass/glass-input';
import {
  GlassMenu,
  GlassMenuCheckboxItem,
  GlassMenuContent,
  GlassMenuTrigger,
} from '@/components/liquid-glass/glass-menu';
import { Checkbox } from '@/components/liquid-glass/controls/Checkbox';
import { useArchiveContext } from '~/app/context';
import { useDbQuery, useLinksGraph } from '~/app/hooks';
import { getTimelineSessions } from '~/db/queries';
import { parseAuthors, authorLabel } from '~/app/authors';
import {
  COMMIT_CHIPS_MAX,
  SESSION_ITEMS_MAX,
  UNREGISTERED,
  aggUnitMs,
  buildTimelineData,
  committerColor,
  formatAggBound,
  formatEventTimestamp,
  truncateTitle,
  type TimelineCommitRef,
} from '~/app/timeline';
import { harnessColor } from '~/app/linksGraph';
import { ErrorPanel, LoadingPanel } from '~/components/States';
import { Trans, useTranslation } from 'react-i18next';
import '~/styles/timeline.css';

const AGGREGATIONS = ['minute', 'hour', 'day', 'week', 'month'] as const;
type Aggregation = (typeof AGGREGATIONS)[number];

/** Default "last N <units>" window per aggregation — the view filters
 *  sessions to this window before building, so dense aggregations stay
 *  readable instead of drawing every bucket the archive holds. */
const DEFAULT_RANGE: Record<Aggregation, number> = {
  minute: 60,
  hour: 24,
  day: 7,
  week: 4,
  month: 6,
};

/** Plural unit labels for the range input live in the i18n catalog
 *  (timeline.unit.<agg>). */

/** Zoom bounds, same as the Commits tab's canvas. */
const K_MIN = 0.15;
const K_MAX = 4;
const ZOOM_STEP = 1.25;
/** Characters of each commit subject shown inline after its chip (kept
 *  short — the `+N…` popup carries the full text). */
const COMMIT_SNIPPET_MAX = 20;
/** Drag-to-pan threshold (px) before pointer capture kicks in. */
const DRAG_THRESHOLD = 4;

interface PopupState {
  sessionId: string;
  x: number;
  y: number;
}

export default function TimelineView() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { archive } = useArchiveContext();
  const authors = useMemo(() => parseAuthors(archive.catalogs?.toml), [archive.catalogs]);

  const sessionsQ = useDbQuery('timeline-sessions', (db) => getTimelineSessions(db));
  const { graph } = useLinksGraph();

  const [agg, setAgg] = useState<Aggregation>('day');
  // "last N <agg-units>" window; switching aggregation resets to that
  // agg's default (the user can then type their own value).
  const [range, setRange] = useState(DEFAULT_RANGE.day);
  const [showUnregistered, setShowUnregistered] = useState(false);

  const onAggChange = (v: Aggregation) => {
    setAgg(v);
    setRange(DEFAULT_RANGE[v]);
  };

  // Sessions inside the window: the diagram (and every stat derived from
  // it) only covers "now - range × unit" onwards.
  const cutoffMs = useMemo(() => Date.now() - range * aggUnitMs(agg), [agg, range]);
  const sessionsInRange = useMemo(
    () => (sessionsQ.data ?? []).filter((s) => s.started_at >= cutoffMs),
    [sessionsQ.data, cutoffMs],
  );

  const built = useMemo(
    () =>
      buildTimelineData({
        sessions: sessionsInRange,
        mentions: graph.edges
          .filter((e) => e.session)
          .map((e) => ({ session: e.session as string, sha: e.commit })),
        commitMeta: new Map(graph.commits.map((c) => [c.sha, { subject: c.subject, date: c.date }])),
        authors,
        includeUnregistered: showUnregistered,
        agg,
      }),
    [sessionsInRange, graph, authors, showUnregistered, agg],
  );

  // Committers ranked by contribution over the FULL session list (not the
  // range window): the selector must stay populated even when the current
  // window holds no sessions, otherwise an archive older than "last 24h"
  // would offer no committers to pick. Default selection = top 5.
  const committerOptions = useMemo(() => {
    const all = sessionsQ.data ?? [];
    const opts = authors.map((a) => ({
      value: a.hash,
      label: authorLabel(a),
      color: committerColor(a.hash),
      count: all.filter((s) => s.committer === a.hash).length,
    }));
    // Trailing `unregistered` option when that lane is shown.
    if (showUnregistered) {
      const count = all.filter(
        (s) => !s.committer || !new Set(authors.map((a) => a.hash)).has(s.committer),
      ).length;
      opts.push({
        value: UNREGISTERED,
        label: t('timeline.unregistered'),
        color: '#94a3b8',
        count,
      });
    }
    // Stable sort: contribution desc; ties keep author order.
    return opts.sort((a, b) => b.count - a.count);
  }, [authors, sessionsQ.data, showUnregistered, t]);

  const defaultSelected = useMemo(
    () => new Set(committerOptions.slice(0, 5).map((o) => o.value)),
    [committerOptions],
  );
  // null = untouched (follows the top-5 default); a Set once the user picks.
  const [selectedOverride, setSelectedOverride] = useState<Set<string> | null>(null);
  const selected = selectedOverride ?? defaultSelected;

  // Toggle one committer lane from the GlassMenu's checkbox rows.
  const toggleCommitter = (hash: string, on: boolean) => {
    const next = new Set(selected);
    if (on) next.add(hash);
    else next.delete(hash);
    setSelectedOverride(next);
  };

  const lanes = useMemo(
    () => built.lanes.filter((l) => selected.has(l.committer)),
    [built, selected],
  );

  // session id -> its commit refs (for the overflow popup). Built from the
  // FULL per-bucket lists, not the truncated lane entries: sessions hidden
  // behind a card's `+N sessions…` chip still need their commit popup.
  const commitIndex = useMemo(() => {
    const m = new Map<string, TimelineCommitRef[]>();
    for (const laneBuckets of built.sessionBuckets.values()) {
      for (const list of laneBuckets.values()) {
        for (const ev of list) {
          if (ev.commits.length > 0) m.set(ev.id, ev.commits);
        }
      }
    }
    return m;
  }, [built]);

  // Legend sources = the ones actually present in the archive.
  const sources = useMemo(
    () => [...new Set((sessionsQ.data ?? []).map((s) => s.source_kind))].sort(),
    [sessionsQ.data],
  );

  const scrollRef = useRef<HTMLDivElement>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const [natW, setNatW] = useState(0);
  const [natH, setNatH] = useState(0);
  const [k, setK] = useState(1);
  const [popup, setPopup] = useState<PopupState | null>(null);
  // The bucket-overflow dialog (modal): lists every session in the period
  // as card-style cells in a grid.
  const [sessionDialog, setSessionDialog] = useState<{
    committer: string;
    bucket: string;
  } | null>(null);

  // The lib reads the container's inline width; track the available space.
  // Re-run when loading finishes: while pending we render the LoadingPanel
  // branch, so scrollRef is null on the first mount and the observer would
  // otherwise never attach (timeline blank until a tab switch remounts us).
  useEffect(() => {
    const box = scrollRef.current;
    if (!box) return;
    const ro = new ResizeObserver((entries) => {
      setNatW(Math.floor(entries[0]?.contentRect.width ?? 0));
    });
    ro.observe(box);
    return () => ro.disconnect();
  }, [sessionsQ.isPending]);

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    // Nothing to draw (still measuring, or no sessions in the window): clear
    // any stale canvas and drop the reserved scroll height. The lib's
    // ResizeObserver is silenced by the previous cleanup (autoResize(false)).
    if (natW === 0 || lanes.length === 0) {
      el.innerHTML = '';
      setNatH(0);
      return;
    }
    el.innerHTML = '';
    el.style.width = `${natW}px`;

    // After each render: upgrade every session label to a source pill +
    // truncated title, and append commit chips (first MAX_CHIPS, then a
    // `+N…` overflow chip opening the full list).
    const decorate = () => {
      for (const lane of lanes) {
        for (const ev of lane.entries) {
          const item = el.querySelector<HTMLElement>(`#${CSS.escape(ev.id)}`);
          if (!item) continue;
          const n = ev.commits.length;
          item.title =
            `${ev.sourceKind} · ${formatEventTimestamp(ev.startedAt)}` +
            (n > 0 ? ` · ${t('timeline.commitMentions', { count: n })}` : '');

          // Source pill + title (the lib only renders plain text).
          const color = harnessColor(ev.sourceKind);
          const pill = document.createElement('span');
          pill.className = 'tl-source-pill';
          pill.style.color = color;
          pill.style.background = `${color}24`;
          pill.textContent = ev.sourceKind;
          const title = document.createElement('span');
          title.className = 'tl-node-title';
          title.textContent = ev.title;
          item.textContent = '';
          item.append(pill, document.createTextNode(' '), title);

          // Commit refs go below the title, one line per commit (hash chip +
          // short subject). Entries with commits carry a matching
          // `textStyle.minHeight` (builder-side `labelMinHeight`) so the lib
          // measures this multi-line height before its layout pass.
          if (n > 0) {
            const row = document.createElement('span');
            row.className = 'tl-commit-row';
            for (const c of ev.commits.slice(0, COMMIT_CHIPS_MAX)) {
              const line = document.createElement('span');
              line.className = 'tl-commit-item';
              const chip = document.createElement('span');
              chip.className = 'tl-commit-chip atrain-mono';
              chip.dataset.sha = c.sha;
              chip.title = `${c.subject}${c.date ? ` (${c.date})` : ''}`;
              chip.textContent = `⎇ ${c.sha.slice(0, 7)}`;
              line.append(chip);
              if (c.subject) {
                const subj = document.createElement('span');
                subj.className = 'tl-commit-subject';
                subj.textContent = truncateTitle(c.subject, COMMIT_SNIPPET_MAX);
                line.append(subj);
              }
              row.append(line);
            }
            if (n > COMMIT_CHIPS_MAX) {
              const more = document.createElement('span');
              more.className = 'tl-commit-chip tl-more-chip atrain-mono';
              more.dataset.session = ev.id;
              more.title = t('timeline.showAllCommits');
              more.textContent = `+${n - COMMIT_CHIPS_MAX}…`;
              row.append(more);
            }
            item.append(row);
          }

          // Bucket overflow: week/month cards can hold many sessions, so the
          // builder keeps only the first SESSION_ITEMS_MAX on the card. The
          // last shown item carries a `+N…` chip (its extra line is reserved
          // via `labelMinHeight`) opening a dialog with the full list.
          if (
            ev.bucketSize > SESSION_ITEMS_MAX &&
            ev.posInBucket === SESSION_ITEMS_MAX - 1
          ) {
            const row = document.createElement('span');
            row.className = 'tl-commit-row';
            const more = document.createElement('span');
            more.className =
              'tl-commit-chip tl-more-chip tl-session-more-chip atrain-mono';
            more.dataset.committer = lane.committer;
            more.dataset.bucket = ev.bucketKey;
            const hiddenCount = ev.bucketSize - SESSION_ITEMS_MAX;
            more.title = t('timeline.showAllSessions', { count: ev.bucketSize });
            more.textContent = t('timeline.moreSessions', { count: hiddenCount });
            row.append(more);
            item.append(row);
          }
        }
      }
      // The lib writes an inline `width` on each label's text box (the gap
      // to the next entry — often 0px in dense clusters) and zeroes its
      // top/bottom padding inline. Inline styles beat any CSS selector, so
      // without this the card's border/background/padding only covered a
      // zero-width sliver (dense cards looked unformatted while sparse ones
      // looked fine) and the CSS padding never applied. renderCallback runs
      // after the lib's styling and height passes, so restore content-sized
      // boxes and let the CSS padding win here.
      for (const w of el.querySelectorAll<HTMLElement>(
        '.milestones__group__label__text-horizontal',
      )) {
        w.style.width = 'max-content';
        w.style.removeProperty('padding-top');
        w.style.removeProperty('padding-bottom');
      }
      // Stacking: later (newer) sessions cover earlier ones. The time axis
      // is reversed (newest at the left), so rank labels by x position —
      // smallest x (newest) gets the highest rank. The rank goes into a CSS
      // variable (not an inline z-index) so the :hover rule in timeline.css
      // can still raise a hovered card above everything.
      const labels = Array.from(
        el.querySelectorAll<HTMLElement>('.milestones__group__label-horizontal'),
      );
      labels
        .sort(
          (a, b) =>
            a.getBoundingClientRect().left - b.getBoundingClientRect().left,
        )
        .forEach((label, i) => {
          label.style.setProperty('--tl-z', String(labels.length - i));
        });
      // The lib sizes each lane from its labels; re-measure for the scroll
      // sizer so drag/fit know the natural height.
      setNatH(el.offsetHeight);
    };

    const onClick = (e: MouseEvent) => {
      const target = e.target as HTMLElement;
      // The `+N…` sessions chip (bucket overflow) — checked first, since it
      // also carries `.tl-commit-chip` for styling.
      const sessionMore = target.closest?.('.tl-session-more-chip');
      if (sessionMore) {
        e.stopPropagation();
        e.preventDefault();
        setSessionDialog({
          committer: sessionMore.getAttribute('data-committer') ?? '',
          bucket: sessionMore.getAttribute('data-bucket') ?? '',
        });
        return;
      }
      const chip = target.closest?.('.tl-commit-chip');
      if (!chip) return;
      e.stopPropagation();
      e.preventDefault();
      const sha = chip.getAttribute('data-sha');
      if (sha) {
        navigate({ to: '/r', search: (prev) => ({ ...prev, tab: 'commits', sel: sha }) });
        return;
      }
      const sessionId = chip.getAttribute('data-session');
      if (sessionId) {
        const rect = chip.getBoundingClientRect();
        setPopup({ sessionId, x: rect.left, y: rect.bottom + 4 });
      }
    };

    // Reversed time domain: newest at the left, oldest at the right. The lib
    // maps `.range()` values through its aggregate parser into the scale
    // domain; d3 time scales interpolate an unsorted [newest, oldest] domain
    // just fine, flipping the axis. Computed over all sessions so the axis
    // stays stable when lanes are toggled. Computed over the in-range
    // sessions so the axis matches the filtered window.
    const times = sessionsInRange.map((s) => s.started_at);
    const axisRange =
      times.length > 0
        ? ([
            formatAggBound(Math.max(...times), agg),
            formatAggBound(Math.min(...times), agg),
          ] as [string, string])
        : undefined;

    let vis = milestones(el)
      // Category mode requires an explicit mapping: the lib's defaults leave
      // `category`/`entries` undefined, which would render a flat timeline.
      // Lane/event field names match the builder's output, so the mapping is
      // identity-shaped.
      .mapping({
        category: 'category',
        entries: 'entries',
        timestamp: 'timestamp',
        text: 'text',
        id: 'id',
        textStyle: 'textStyle',
        bulletStyle: 'bulletStyle',
        categoryStyle: 'categoryStyle',
      })
      .parseTime('%Y-%m-%d %H:%M:%S')
      .aggregateBy(agg)
      // Keep the lib's collision optimizer OFF: it measures labels before
      // our render callback decorates them, shrinks them to ~100px, then
      // stacks hundreds of px of padding trying to resolve "collisions" —
      // producing 900px+ labels and a super-tall lane (the "node stuck way
      // down" bug). Without it, labels sit at natural alternating positions
      // and overlaps are handled by opaque backgrounds + hover-to-front.
      .optimize(false)
      .onEventClick((d) => {
        const id = d?.attributes?.id;
        if (typeof id === 'string') {
          navigate({ to: '/r', search: (prev) => ({ ...prev, tab: 'sessions', session: id }) });
        }
      })
      .renderCallback(decorate);
    if (axisRange) vis = vis.range(axisRange);
    vis.render(lanes);
    el.addEventListener('click', onClick);
    return () => {
      // The lib keeps a ResizeObserver on the container that re-renders its
      // cached data on the next frame; without disabling autoResize a later
      // container resize (empty-state message appearing, width changes)
      // would repaint the STALE diagram into the cleared container.
      vis.autoResize(false);
      el.removeEventListener('click', onClick);
      el.innerHTML = '';
    };
  }, [lanes, agg, sessionsInRange, natW, navigate, t]);

  // Close the commit popup on outside click or Escape. The popup is
  // portaled to <body>, so clicks inside it are excluded by attribute rather
  // than event stopPropagation (which the document listener wouldn't see).
  useEffect(() => {
    if (!popup) return;
    const onPointer = (e: PointerEvent) => {
      const t = e.target as HTMLElement | null;
      if (t?.closest?.('[data-tl-popup]')) return;
      setPopup(null);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setPopup(null);
    };
    window.addEventListener('keydown', onKey);
    // Defer so the opening click doesn't immediately close it.
    const t = setTimeout(() => document.addEventListener('pointerdown', onPointer), 0);
    return () => {
      clearTimeout(t);
      document.removeEventListener('pointerdown', onPointer);
      window.removeEventListener('keydown', onKey);
    };
  }, [popup]);

  // Close the bucket dialog on Escape (backdrop click + ✕ handled inline).
  useEffect(() => {
    if (!sessionDialog) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setSessionDialog(null);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [sessionDialog]);

  const zoomBy = (factor: number) =>
    setK((prev) => Math.min(K_MAX, Math.max(K_MIN, prev * factor)));
  const fitArea = () => {
    const el = scrollRef.current;
    if (!el || natH === 0) return;
    setK(
      Math.min(
        Math.max(K_MIN, el.clientWidth / Math.max(1, natW)),
        Math.max(K_MIN, el.clientHeight / Math.max(1, natH)),
      ),
    );
  };

  // Drag-to-pan moves the native scroll offsets (Commits-tab pattern: only
  // capture past the movement threshold so node clicks survive).
  const dragRef = useRef<{ x: number; y: number; sl: number; st: number; pid: number; moved: boolean } | null>(null);
  const onPointerDown = (e: React.PointerEvent) => {
    const el = scrollRef.current;
    if (!el || e.button !== 0) return;
    dragRef.current = { x: e.clientX, y: e.clientY, sl: el.scrollLeft, st: el.scrollTop, pid: e.pointerId, moved: false };
  };
  const onPointerMove = (e: React.PointerEvent) => {
    const el = scrollRef.current;
    const d = dragRef.current;
    if (!el || !d) return;
    const dx = e.clientX - d.x;
    const dy = e.clientY - d.y;
    if (!d.moved) {
      if (Math.hypot(dx, dy) < DRAG_THRESHOLD) return;
      d.moved = true;
      el.setPointerCapture(d.pid);
    }
    el.scrollLeft = d.sl - dx;
    el.scrollTop = d.st - dy;
  };
  const onPointerUp = (e: React.PointerEvent) => {
    const d = dragRef.current;
    dragRef.current = null;
    if (d?.moved) scrollRef.current?.releasePointerCapture(e.pointerId);
  };

  const goCommit = (sha: string) => {
    setPopup(null);
    setSessionDialog(null);
    navigate({ to: '/r', search: (prev) => ({ ...prev, tab: 'commits', sel: sha }) });
  };

  const goSession = (id: string) => {
    setPopup(null);
    setSessionDialog(null);
    navigate({ to: '/r', search: (prev) => ({ ...prev, tab: 'sessions', session: id }) });
  };

  if (sessionsQ.isError) return <ErrorPanel error={sessionsQ.error} />;
  if (sessionsQ.isPending) return <LoadingPanel />;

  const popupCommits = popup ? (commitIndex.get(popup.sessionId) ?? []) : [];

  return (
    <GlassCard surface="clear" className="flex min-h-0 flex-1 flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <GlassMenu>
          <GlassMenuTrigger
            aria-label={t('timeline.committersAria')}
            className="h-8! max-w-64! px-3! text-xs!"
          >
            <span className="truncate">
              {selected.size === 0
                ? t('timeline.noCommitters')
                : t('timeline.committersSelected', { count: selected.size })}
            </span>
          </GlassMenuTrigger>
          <GlassMenuContent>
            {committerOptions.map((o) => (
              <GlassMenuCheckboxItem
                key={o.value}
                value={o.value}
                checked={selected.has(o.value)}
                onCheckedChange={(next) => toggleCommitter(o.value, next === true)}
              >
                <span
                  aria-hidden
                  className="size-2.5 shrink-0 rounded-full"
                  style={{ background: o.color }}
                />
                <span className="min-w-0 truncate">{o.label}</span>
                <span className="atrain-muted ml-2 shrink-0 text-xs">{o.count}</span>
              </GlassMenuCheckboxItem>
            ))}
          </GlassMenuContent>
        </GlassMenu>
        <GlassTabs
          aria-label={t('timeline.aggregationAria')}
          value={agg}
          onValueChange={(v) => onAggChange(v)}
          size="sm"
          options={AGGREGATIONS.map((a) => ({ value: a, label: a }))}
        />
        <GlassInput
          size="sm"
          type="number"
          min={1}
          step={1}
          start={<span className="atrain-muted text-xs">{t('timeline.rangeLast')}</span>}
          end={<span className="atrain-muted text-xs">{t(`timeline.unit.${agg}`)}</span>}
          value={String(range)}
          onValueChange={(v: string) => {
            const n = Math.floor(Number(v));
            setRange(Number.isFinite(n) && n >= 1 ? n : 1);
          }}
          aria-label={t('timeline.rangeAria', { unit: t(`timeline.unit.${agg}`) })}
          clearable={false}
          className="w-44!"
          inputClassName="text-center [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none [&::-webkit-outer-spin-button]:appearance-none"
        />
        <Checkbox
          checked={showUnregistered}
          onChange={setShowUnregistered}
          label={t('timeline.showUnregistered')}
          size="sm"
        />
        <span className="atrain-muted text-xs">
          {t('timeline.sessionsCount', { count: built.sessionCount })} ·{' '}
          {t('timeline.committersCount', { count: built.lanes.length })}
          {built.skippedUnregistered > 0 && !showUnregistered
            ? ` ${t('timeline.skipped', { count: built.skippedUnregistered })}`
            : ''}
        </span>
        <span className="ml-auto flex items-center gap-1">
          <GlassButton
            size="sm"
            material="clear"
            aria-label={t('timeline.zoomIn')}
            title={t('timeline.zoomIn')}
            onClick={() => zoomBy(ZOOM_STEP)}
          >
            +
          </GlassButton>
          <GlassButton
            size="sm"
            material="clear"
            aria-label={t('timeline.zoomOut')}
            title={t('timeline.zoomOut')}
            onClick={() => zoomBy(1 / ZOOM_STEP)}
          >
            −
          </GlassButton>
          <GlassButton
            size="sm"
            material="clear"
            aria-label={t('timeline.fit')}
            title={t('timeline.fit')}
            onClick={fitArea}
          >
            <svg viewBox="0 0 16 16" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
              <path d="M2 6V2h4M14 6V2h-4M2 10v4h4M14 10v4h-4" />
            </svg>
          </GlassButton>
          <span className="atrain-muted ml-1 text-xs">{t('timeline.dragHint')}</span>
        </span>
      </div>

      {authors.length === 0 ? (
        <p className="atrain-muted p-4 text-sm">
          <Trans
            i18nKey="timeline.noAuthors"
            components={{ mono: <span className="atrain-mono" /> }}
          />
        </p>
      ) : built.lanes.length === 0 ? (
        sessionsInRange.length === 0 ? (
          <p className="atrain-muted p-4 text-sm">
            {t('timeline.noSessionsInRange', {
              range,
              unit: t(`timeline.unit.${agg}`),
              total: (sessionsQ.data ?? []).length,
              count: (sessionsQ.data ?? []).length,
            })}
          </p>
        ) : (
          <p className="atrain-muted p-4 text-sm">
            {t('timeline.noCommittersBase')}
            {built.skippedUnregistered > 0
              ? ` (${t('timeline.noCommittersSkipped', { count: built.skippedUnregistered })}).`
              : '.'}
          </p>
        )
      ) : selected.size === 0 ? (
        <p className="atrain-muted p-4 text-sm">
          {t('timeline.noCommittersSelected')}
        </p>
      ) : null}

      <div
        ref={scrollRef}
        className="relative min-h-0 flex-1 cursor-grab overflow-auto active:cursor-grabbing"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      >
        {/* Sizer reserves the scroll extent of the scaled canvas; the lib
            canvas itself keeps its natural size and is transform-scaled. */}
        <div style={{ width: natW * k || undefined, height: natH * k || undefined }}>
          <div
            ref={wrapRef}
            className="tl-wrap"
            style={{
              width: natW || undefined,
              transform: `scale(${k})`,
              transformOrigin: '0 0',
            }}
          />
        </div>
      </div>

      {lanes.length > 0 ? (
        <div className="atrain-muted flex flex-wrap items-center gap-3 text-xs">
          <span>{t('timeline.sources')}</span>
          {sources.map((s) => (
            <span
              key={s}
              className="rounded px-1.5 py-0.5"
              style={{ color: harnessColor(s), background: `${harnessColor(s)}24` }}
            >
              {s}
            </span>
          ))}
          <span className="ml-auto">
            {t('timeline.legendHint')}
          </span>
        </div>
      ) : null}

      {sessionDialog
        ? (() => {
            const list =
              built.sessionBuckets.get(sessionDialog.committer)?.get(sessionDialog.bucket) ??
              [];
            if (list.length === 0) return null;
            // Portal to <body>: the glass Panel has backdrop-filter, which
            // would become the containing block for a `fixed` dialog and skew
            // its viewport coordinates.
            return createPortal(
              <div
                role="dialog"
                aria-modal="true"
                aria-label={t('timeline.periodSessionsAria')}
                data-tl-popup
                className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4"
                onClick={() => setSessionDialog(null)}
              >
                <div
                  className="atrain-panel flex max-h-[85vh] w-full max-w-3xl flex-col gap-3 overflow-auto p-4 text-xs"
                  style={{ borderColor: 'var(--atrain-border)' }}
                  onClick={(e) => e.stopPropagation()}
                >
                  <div className="flex items-center justify-between gap-2">
                    <p className="font-medium">
                      {t('timeline.periodCount', { count: list.length })} ·{' '}
                      {sessionDialog.bucket}
                    </p>
                    <GlassButton
                      size="sm"
                      material="clear"
                      aria-label={t('viewer.close')}
                      title={t('viewer.close')}
                      onClick={() => setSessionDialog(null)}
                      className="w-8! px-0!"
                    >
                      <svg viewBox="0 0 16 16" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
                        <path d="M4 4l8 8M12 4l-8 8" />
                      </svg>
                    </GlassButton>
                  </div>
                  {/* One card-style cell per session — same shape as the
                      timeline node labels (source pill + title, commit
                      chips below) — in a responsive grid. */}
                  <div className="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-2">
                    {list.map((s) => {
                      const color = harnessColor(s.sourceKind);
                      return (
                        <div
                          key={s.id}
                          role="button"
                          tabIndex={0}
                          onClick={() => goSession(s.id)}
                          onKeyDown={(e) => {
                            if (e.key === 'Enter' || e.key === ' ') {
                              e.preventDefault();
                              goSession(s.id);
                            }
                          }}
                          className="flex cursor-pointer flex-col items-start gap-1.5 rounded-lg border p-2 text-left hover:bg-black/[0.04] dark:hover:bg-white/[0.05]"
                          style={{
                            borderColor: 'var(--atrain-border)',
                            background: 'var(--atrain-surface)',
                          }}
                        >
                          <span className="flex w-full items-center gap-1.5">
                            <span
                              className="tl-source-pill shrink-0"
                              style={{ color, background: `${color}24` }}
                            >
                              {s.sourceKind}
                            </span>
                            <span className="truncate">{s.title}</span>
                            <span className="atrain-muted ml-auto shrink-0">
                              {formatEventTimestamp(s.startedAt).slice(5, 16)}
                            </span>
                          </span>
                          {/* Commit rows mirror the diagram exactly: one line
                              per commit (hash chip + short subject), then a
                              dashed `+N…` chip opening the commit popup. */}
                          {s.commits.length > 0 ? (
                            <span className="tl-commit-row">
                              {s.commits.slice(0, 3).map((c) => (
                                <span key={c.sha} className="tl-commit-item">
                                  <button
                                    type="button"
                                    title={`${c.subject}${c.date ? ` (${c.date})` : ''}`}
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      goCommit(c.sha);
                                    }}
                                    className="tl-commit-chip atrain-mono"
                                  >
                                    ⎇ {c.sha.slice(0, 7)}
                                  </button>
                                  {c.subject ? (
                                    <span className="tl-commit-subject">
                                      {truncateTitle(c.subject, COMMIT_SNIPPET_MAX)}
                                    </span>
                                  ) : null}
                                </span>
                              ))}
                              {s.commits.length > 3 ? (
                                <button
                                  type="button"
                                  title={t('timeline.showAllCommits')}
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    const rect = e.currentTarget.getBoundingClientRect();
                                    setPopup({ sessionId: s.id, x: rect.left, y: rect.bottom + 4 });
                                  }}
                                  className="tl-commit-chip tl-more-chip atrain-mono"
                                >
                                  +{s.commits.length - 3}…
                                </button>
                              ) : null}
                            </span>
                          ) : null}
                        </div>
                      );
                    })}
                  </div>
                </div>
              </div>,
              document.body,
            );
          })()
        : null}

      {popup && popupCommits.length > 0
        ? // Portal to <body>: the glass Panel has backdrop-filter, which would
          // become the containing block for a `fixed` popup and skew its
          // viewport coordinates.
          createPortal(
            <div
              role="dialog"
              aria-label={t('timeline.mentionedCommitsAria')}
              data-tl-popup
              className="atrain-panel fixed z-50 max-h-72 w-80 overflow-auto p-2 text-xs"
              style={{
                left: Math.min(popup.x, (typeof window !== 'undefined' ? window.innerWidth : 800) - 336),
                top: Math.min(popup.y, (typeof window !== 'undefined' ? window.innerHeight : 600) - 296),
                // Opaque (not the translucent --atrain-card): the popup can
                // sit on top of the dialog's card cells, and the underlying
                // content must not bleed through the commit list.
                background: 'var(--atrain-surface)',
                borderColor: 'var(--atrain-border)',
              }}
            >
              <p className="atrain-muted mb-1 font-medium">
                {t('timeline.commitsMentioned', { count: popupCommits.length })}
              </p>
              {popupCommits.map((c) => (
                <button
                  key={c.sha}
                  type="button"
                  onClick={() => goCommit(c.sha)}
                  className="flex w-full items-baseline gap-2 rounded px-1.5 py-1 text-left hover:bg-black/[0.05] dark:hover:bg-white/[0.06]"
                >
                  <span className="atrain-mono shrink-0 text-sky-600 dark:text-sky-300">
                    {c.sha.slice(0, 7)}
                  </span>
                  <span className="truncate">{c.subject}</span>
                  {c.date ? <span className="atrain-muted ml-auto shrink-0">{c.date}</span> : null}
                </button>
              ))}
            </div>,
            document.body,
          )
        : null}
    </GlassCard>
  );
}
