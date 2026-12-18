import { useNavigate, useSearch } from '@tanstack/react-router';
import { useEffect, useMemo, useRef, useState } from 'react';
import { SegmentedControl } from 'glisse';
import { authorLabel, parseAuthors } from '~/app/authors';
import { Picker } from '~/components/Picker';
import { useArchiveContext } from '~/app/context';
import {
  harnessColor,
  modelColor,
  modelRanks,
  UNKNOWN_COLOR,
  type SessionNode,
} from '~/app/linksGraph';
import { buildGraphLayout } from '~/app/gitGraph';
import { useDbQuery, useLinksGraph } from '~/app/hooks';
import { getCommitsByCommitter } from '~/db/queries';
import { Panel } from '~/components/Glass';
import { ErrorPanel, LoadingPanel } from '~/components/States';

// Vertical layout (natural pixels; the container scrolls, nothing is
// fit-down): three vertical streams — commits | messages | sessions. The left
// panel picks commits; the diagram then shows only their messages and
// sessions. Pitches/dots are sized for direct reading and the canvas starts
// pre-zoomed (K0) so the first paint is legible.
const PAD = 24;
const PC = 30; // commits row pitch (sha7 label + dot)
const PM = 16; // messages row pitch (dot only; tooltip on hover)
const PS = 24; // sessions row pitch (dot + title)
const X1 = 150; // commits column centre (labels live to the left)
const X2 = 420; // messages column centre
const X3 = 700; // sessions column centre (titles to the right)
const K0 = 1.5; // initial zoom — big on first paint, scroll from there
// Row pitch of the commit list; the git-graph gutter (vscode-git-graph
// algorithm ported in app/gitGraph.ts) aligns its lanes to these rows.
const ROWH = 50;
const GIT_LANE_W = 16;

// Column identity colours: commits stay blue, messages a fixed yellow, both
// outside the warm-first harness/model palette so the three streams never
// read as the same entity. Sessions keep the harness/model palette; ribbons
// stay session-coloured.
const COMMIT_COLOR = '#4f7cff';
const MESSAGE_COLOR = '#eab308';

type Hover = { kind: 'commit' | 'message' | 'session'; id: string } | null;

/** How many of the newest commits the view selects before the user picks. */
const DEFAULT_SELECTION_COUNT = 10;

/**
 * Selection cache, keyed per archive+ref. Module scope (not localStorage):
 * it survives tab switches and remounts within the session but dies with the
 * page, so a reload starts fresh.
 */
const selectionCache = new Map<string, Set<string>>();

export function CommitsView() {
  const navigate = useNavigate();
  const { archive } = useArchiveContext();
  const { graph, q } = useLinksGraph();

  const ranks = useMemo(() => modelRanks(graph.sessions), [graph.sessions]);

  const [colorMode, setColorMode] = useState<'harness' | 'model'>('harness');
  // Commit picker panel width, draggable via the right-edge handle.
  const [panelW, setPanelW] = useState(288);
  const panelDrag = useRef<{ startX: number; startW: number } | null>(null);
  const startPanelDrag = (e: React.PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    (e.target as HTMLElement).setPointerCapture(e.pointerId);
    panelDrag.current = { startX: e.clientX, startW: panelW };
  };
  const onPanelDragMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = panelDrag.current;
    if (!d) return;
    setPanelW(Math.min(640, Math.max(200, d.startW + (e.clientX - d.startX))));
  };
  const endPanelDrag = () => {
    panelDrag.current = null;
  };
  const [commitFilter, setCommitFilter] = useState('');
  const selKey = `${archive.key}@${archive.ref}`;
  const [selected, setSelected] = useState<Set<string>>(
    () => selectionCache.get(selKey) ?? new Set<string>(),
  );
  // The left list is newest-first: before any user interaction the view
  // selects the latest DEFAULT_SELECTION_COUNT commits. Once the user picks
  // or clears, that choice (kept in selectionCache) wins across tab switches.
  const pickedRef = useRef(selectionCache.has(selKey));
  useEffect(() => {
    if (pickedRef.current) return;
    // Wait for real data: the loading render has an empty graph, and locking
    // pickedRef on it would skip the default selection forever.
    if (graph.commits.length === 0) return;
    const next = new Set(graph.commits.slice(0, DEFAULT_SELECTION_COUNT).map((c) => c.sha));
    pickedRef.current = true;
    selectionCache.set(selKey, next);
    setSelected(next);
  }, [graph, selKey]);
  // Cross-links from search results carry `sel=<sha,sha>`: adopt it as the
  // selection (and remember it in the per-archive cache).
  const sp = useSearch({ from: '/r' });
  // Committer filter: shas whose mentioning messages belong to the selected
  // registered author's sessions (link tables → sessions → shard path).
  const committer = sp.committer ?? '';
  const committerAuthors = parseAuthors(archive.catalogs?.toml);
  const committerShas = useDbQuery(`commits-by-committer:${committer}`, (db) =>
    committer ? getCommitsByCommitter(db, committer) : Promise.resolve([] as string[]),
    { enabled: !!committer && !q.isLoading && !q.error },
  );
  const selParam = sp.sel ?? '';
  useEffect(() => {
    if (!selParam) return;
    const shas = selParam.split(',').map((x) => x.trim()).filter(Boolean);
    if (shas.length === 0) return;
    const next = new Set(shas);
    pickedRef.current = true;
    setSelected(next);
    selectionCache.set(selKey, next);
  }, [selParam, selKey]);

  const [hover, setHover] = useState<Hover>(null);
  // Click pins a node's card (click again or × closes it); the card then
  // stays put even as the mouse moves or the canvas scrolls.
  const [pinned, setPinned] = useState<Hover>(null);
  const [pinPos, setPinPos] = useState({ x: 0, y: 0 });
  const active: Hover = pinned ?? hover;
  const [mouse, setMouse] = useState({ x: 0, y: 0 });
  // Zoom is a scale on the natural-size canvas; panning is native scrolling.
  const [k, setK] = useState(K0);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const panelRef = useRef<HTMLDivElement | null>(null);
  // Pointer capture only once a real drag begins (past the movement
  // threshold): capturing on pointerdown would retarget the derived
  // click/dblclick events to the container and swallow node double-clicks.
  const dragRef = useRef<{
    x: number;
    y: number;
    sl: number;
    st: number;
    pid: number;
    moved: boolean;
  } | null>(null);

  const legend = useMemo(() => {
    if (colorMode === 'harness') {
      const seen = new Map<string, string>();
      for (const s of graph.sessions) {
        if (!seen.has(s.harness)) seen.set(s.harness, harnessColor(s.harness));
      }
      return [...seen.entries()];
    }
    const seen = new Map<string, string>();
    for (const s of graph.sessions) {
      if (s.model && !seen.has(s.model)) seen.set(s.model, modelColor(s.model, ranks));
    }
    return [...seen.entries()];
  }, [colorMode, graph.sessions, ranks]);

  // Diagram content: the committer filter first, then the picked subset.
  const committerSet = useMemo(
    () => new Set(committerShas.data ?? []),
    [committerShas.data],
  );
  const view = useMemo(() => {
    const base = committer
      ? graph.commits.filter((c) => committerSet.has(c.sha))
      : graph.commits;
    if (selected.size === 0) {
      return { commits: base, messages: graph.messages, sessions: graph.sessions };
    }
    const commits = base.filter((c) => selected.has(c.sha));
    const keepMsgs = new Set<string>();
    for (const c of commits) for (const id of c.messages) keepMsgs.add(id);
    const messages = graph.messages.filter((m) => keepMsgs.has(m.id));
    const sessIds = new Set(messages.map((m) => m.session).filter((s): s is string => !!s));
    const sessions = graph.sessions.filter((s) => sessIds.has(s.id));
    return { commits, messages, sessions };
  }, [graph, selected, committer, committerSet]);

  const commitIdx = useMemo(
    () => new Map(view.commits.map((c, i) => [c.sha, i] as const)),
    [view.commits],
  );
  /** message id → owning commit sha (pairing lives on the edges). */
  const msgCommit = useMemo(() => {
    const map = new Map<string, string>();
    for (const e of graph.edges) map.set(e.message, e.commit);
    return map;
  }, [graph.edges]);
  const messageIdx = useMemo(
    () => new Map(view.messages.map((m, i) => [m.id, i] as const)),
    [view.messages],
  );
  const sessionIdx = useMemo(
    () => new Map(view.sessions.map((s, i) => [s.id, i] as const)),
    [view.sessions],
  );

  // Date order (newest first) straight from the map: the lane layout links
  // parents lazily, so any order renders — no topological pre-pass needed.
  const orderedCommits = graph.commits;

  // Git-graph gutter layout: lane per branch, curved child→parent edges.
  const gitLayout = useMemo(
    () =>
      buildGraphLayout(
        orderedCommits.map((c) => ({
          hash: c.sha,
          parents: c.parents,
          author: '',
          date: 0,
          message: c.subject,
          heads: [],
          tags: [],
          remotes: [],
          stash: null,
        })),
        { x: GIT_LANE_W, y: ROWH, offsetX: 6, offsetY: ROWH / 2 },
      ),
    [orderedCommits],
  );
  const gutterW = Math.max(gitLayout.width, 24);

  if (q.isLoading) return <LoadingPanel label="Loading links…" />;
  if (q.error) return <ErrorPanel error={q.error} />;

  const sessionColor = (s: SessionNode | null | undefined): string => {
    if (!s) return UNKNOWN_COLOR;
    return colorMode === 'harness' ? harnessColor(s.harness) : modelColor(s.model, ranks);
  };

  const nC = view.commits.length;
  const nM = view.messages.length;
  const nS = view.sessions.length;
  const natW = X3 + 280;
  // Each column's stack is centred vertically against the tallest one, so
  // the three streams share a common middle line instead of top-aligning.
  const maxStack = Math.max(nC * PC, nM * PM, nS * PS);
  const natH = PAD * 2 + maxStack;
  const offC = (maxStack - nC * PC) / 2;
  const offM = (maxStack - nM * PM) / 2;
  const offS = (maxStack - nS * PS) / 2;
  const commitY = (i: number) => PAD + offC + i * PC + PC / 2;
  const messageY = (i: number) => PAD + offM + i * PM + PM / 2;
  const sessionY = (i: number) => PAD + offS + i * PS + PS / 2;

  /** Horizontal ribbon between two column points. */
  const ribbon = (x0: number, y0: number, x1: number, y1: number) => {
    const xm = (x0 + x1) / 2;
    return `M${x0},${y0}C${xm},${y0} ${xm},${y1} ${x1},${y1}`;
  };

  const highlighted = (e: { commit: string; message: string; session: string | null }) => {
    if (!active) return false;
    if (active.kind === 'commit') return e.commit === active.id;
    if (active.kind === 'message') return e.message === active.id;
    return e.session === active.id;
  };

  const trackMouse = (e: React.MouseEvent) => {
    const rect = panelRef.current?.getBoundingClientRect();
    if (rect) setMouse({ x: e.clientX - rect.left, y: e.clientY - rect.top });
  };

  const zoomBy = (factor: number) => setK((prev) => Math.min(4, Math.max(0.15, prev * factor)));
  const fitArea = () => {
    const el = scrollRef.current;
    if (!el) return;
    setK(
      Math.min(
        Math.max(0.15, el.clientWidth / natW),
        Math.max(0.15, el.clientHeight / natH),
      ),
    );
  };

  // Drag-to-pan moves the native scroll offsets.
  const DRAG_THRESHOLD = 4;
  const onPointerDown = (e: React.PointerEvent) => {
    const el = scrollRef.current;
    if (!el || e.button !== 0) return;
    dragRef.current = {
      x: e.clientX,
      y: e.clientY,
      sl: el.scrollLeft,
      st: el.scrollTop,
      pid: e.pointerId,
      moved: false,
    };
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

  if (graph.commits.length === 0 && graph.messages.length === 0) {
    return (
      <Panel className="p-4 text-sm">
        <p style={{ color: 'var(--atrain-muted)' }}>
          No links map at {archive.host}/{archive.owner}/{archive.repo}@{archive.ref} — run{' '}
          <code>atrain links</code> and commit <code>atrain/links/</code> to populate it.
        </p>
      </Panel>
    );
  }

  /** Jump to the Sessions tab located on a session (and optionally a
   *  message anchor inside it); undefined ids drop from the URL. */
  /** Click pins/unpins any node's card; the card stays at the click point. */
  const onNodeClick = (h: Exclude<Hover, null>) => {
    if (pinned && pinned.kind === h.kind && pinned.id === h.id) {
      setPinned(null);
      return;
    }
    setPinPos(mouse);
    setPinned(h);
  };

  const openInSessions = (sessionId: string | null, msgId?: string) =>
    navigate({
      to: '/r',
      search: (prev) => {
        const next = { ...prev, tab: 'sessions' as const };
        if (sessionId) next.session = sessionId;
        else delete next.session;
        if (sessionId && msgId) next.msg = msgId;
        else delete next.msg;
        return next;
      },
    });

  const toggleCommit = (sha: string) => {
    pickedRef.current = true;
    const next = new Set(selected);
    if (next.has(sha)) next.delete(sha);
    else next.add(sha);
    setSelected(next);
    selectionCache.set(selKey, next);
  };

  // Text filter over hash + title; the diagram still follows `selected`.
  const filter = commitFilter.trim().toLowerCase();
  const committerCommits = committer
    ? orderedCommits.filter((c) => committerSet.has(c.sha))
    : orderedCommits;
  const filteredCommits = filter
    ? committerCommits.filter(
        (c) => c.sha.toLowerCase().includes(filter) || c.subject.toLowerCase().includes(filter),
      )
    : committerCommits;

  const hoverNode =
    active?.kind === 'commit'
      ? view.commits.find((c) => c.sha === active.id)
      : active?.kind === 'message'
        ? view.messages[messageIdx.get(active.id) ?? -1]
        : active?.kind === 'session'
          ? view.sessions[sessionIdx.get(active.id) ?? -1]
          : null;

  const pos = pinned ? pinPos : mouse;
  // Ribbons read as solid by default; hover/selection thickens the matching
  // ones and fades the rest so the path stays legible.
  const edgeDim = active ? 0.08 : 0;

  return (
    <div className="flex gap-3">
        {/* Left panel: commit picker (hash + title, truncated). */}
        <aside
          className="relative flex shrink-0 flex-col overflow-hidden rounded-xl border"
          style={{
            borderColor: 'var(--atrain-border)',
            height: '72vh',
            background: 'var(--atrain-card)',
            width: panelW,
          }}
        >
          {/* Drag handle: resize the commit picker panel. */}
          <div
            role="separator"
            aria-label="Resize commits panel"
            onPointerDown={startPanelDrag}
            onPointerMove={onPanelDragMove}
            onPointerUp={endPanelDrag}
            className="absolute top-0 right-0 h-full w-1.5 cursor-col-resize"
          />
          <div className="min-h-0 flex-1 overflow-auto">
            <div className="relative">
              <div
                className="sticky top-0 z-10 flex items-center gap-1 border-b py-1.5 pr-2"
                style={{
                  borderColor: 'var(--atrain-border)',
                  background: 'var(--atrain-card)',
                  paddingLeft: gutterW + 6,
                }}
              >
                <input
                  type="search"
                  value={commitFilter}
                  onChange={(e) => setCommitFilter(e.target.value)}
                  placeholder="Filter commits (hash or title)"
                  aria-label="Filter commits"
                  className="w-full min-w-0 rounded-lg border px-2 py-1 text-xs"
                  style={{ borderColor: 'var(--atrain-border)', background: 'var(--atrain-bg)' }}
                />
                {commitFilter ? (
                  <button
                    type="button"
                    aria-label="Clear commit filter"
                    title="Clear filter"
                    onClick={() => setCommitFilter('')}
                    className="atrain-glass h-6 w-6 shrink-0 rounded-lg border text-xs leading-none"
                    style={{ borderColor: 'var(--atrain-border)', background: 'var(--atrain-card)' }}
                  >
                    ×
                  </button>
                ) : null}
              </div>
              <div className="relative">
              {filter === '' ? (
              <svg
                className="absolute left-0 top-0"
                width={gitLayout.width}
                height={gitLayout.height}
                viewBox={`0 0 ${gitLayout.width} ${gitLayout.height}`}
                role="img"
                aria-label="Commit history tree"
              >
                {Array.from({ length: Object.keys(gitLayout.branchColors).length }, (_, lane) => (
                  lane % 2 === 1 ? (
                    <rect
                      key={`lane-bg-${lane}`}
                      x={6 + lane * GIT_LANE_W}
                      y={0}
                      width={GIT_LANE_W}
                      height={gitLayout.height}
                      fill="rgba(127, 127, 127, 0.08)"
                    />
                  ) : null
                ))}
                {gitLayout.edges.map((e, i) => (
                  <path
                    key={i}
                    d={e.path}
                    fill="none"
                    stroke={e.color}
                    strokeWidth={1.5}
                    strokeOpacity={0.68}
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                ))}
                {gitLayout.nodes.map((n) => {
                  const on = selected.has(n.hash);
                  return (
                    <g key={n.hash}>
                      {on ? (
                        <circle
                          cx={n.x}
                          cy={n.y}
                          r={7.5}
                          fill={COMMIT_COLOR}
                          fillOpacity={0.14}
                          stroke={COMMIT_COLOR}
                          strokeWidth={1.4}
                          strokeOpacity={0.85}
                        />
                      ) : null}
                      <circle
                        cx={n.x}
                        cy={n.y}
                        r={on ? 3.5 : 3}
                        fill={n.color}
                        stroke="var(--atrain-card)"
                        strokeWidth={1.5}
                      />
                      <circle
                        cx={n.x}
                        cy={n.y}
                        r={9}
                        fill="transparent"
                        className="cursor-pointer"
                        onClick={() => toggleCommit(n.hash)}
                      >
                        <title>{`${n.hash.slice(0, 7)}  ${
                          graph.commits.find((c) => c.sha === n.hash)?.subject ?? ''
                        }`}</title>
                      </circle>
                    </g>
                  );
                })}
              </svg>
              ) : null}
              <ul className="flex flex-col">
                {filteredCommits.map((c) => {
                  const on = selected.has(c.sha);
                  return (
                    <li key={c.sha}>
                      <button
                        type="button"
                        onClick={() => toggleCommit(c.sha)}
                        title={`${c.sha}\n${c.date ?? ''}\n${c.subject}`}
                        className="flex w-full flex-col gap-0.5 py-1.5 pr-2 text-left transition-colors hover:bg-white/[0.035]"
                        style={{
                          paddingLeft: gutterW + 6,
                          ...(on ? { background: 'rgba(79, 124, 255, 0.14)' } : {}),
                        }}
                      >
                        <span
                          className="flex w-full items-center gap-2 text-xs"
                          style={{ color: 'var(--atrain-muted)' }}
                        >
                          <span className="shrink-0 font-mono">{c.sha.slice(0, 7)}</span>
                          {c.date ? (
                            <span className="truncate font-mono">
                              {c.date.slice(0, 16).replace('T', ' ')}
                            </span>
                          ) : null}
                        </span>
                        <span className="w-full truncate text-sm">
                          {c.subject || '(no subject)'}
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
              </div>
            </div>
          </div>
        </aside>
      <section
        ref={panelRef}
        className="relative flex min-w-0 flex-1 flex-col overflow-hidden rounded-xl border"
        style={{ borderColor: 'var(--atrain-border)', height: '72vh' }}
      >
        <div
          className="flex flex-wrap items-center gap-x-4 gap-y-1 border-b px-3 py-2 text-xs"
          style={{ borderColor: 'var(--atrain-border)', color: 'var(--atrain-muted)' }}
        >
        {selected.size > 0 ? (
          <button
            type="button"
            onClick={() => {
              pickedRef.current = true;
              setSelected(new Set());
              selectionCache.set(selKey, new Set());
            }}
            className="atrain-glass inline-flex h-7 w-7 items-center justify-center rounded-lg border text-xs leading-none"
            style={{ borderColor: 'var(--atrain-border)', background: 'var(--atrain-card)' }}
            aria-label="Clear commits selection"
            title="Clear commits selection"
          >
            <svg viewBox="0 0 16 16" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
              <circle cx="8" cy="8" r="6" />
              <path d="M5.9 5.9l4.2 4.2M10.1 5.9l-4.2 4.2" />
            </svg>
          </button>
        ) : null}
        <Picker
          aria-label="Filter committer"
          className="w-56"
          items={[
            { value: '', label: 'All committers' },
            ...committerAuthors.map((a) => ({ value: a.hash, label: authorLabel(a) })),
          ]}
          value={committer}
          onValueChange={(v) =>
            navigate({ to: '/r', search: (prev) => ({ ...prev, tab: 'commits', committer: v }) })
          }
        />
        <SegmentedControl
          aria-label="Session color mode"
          value={colorMode}
          onValueChange={(v) => setColorMode(v as 'harness' | 'model')}
          className="self-start"
          style={{ '--lg-tab-width': '84px' } as React.CSSProperties}
          items={[
            { value: 'harness', label: 'Harness' },
            { value: 'model', label: 'Model' },
          ]}
        />
        <span className="ml-auto flex items-center gap-1">
          <button
            type="button"
            aria-label="Zoom in"
            title="Zoom in"
            onClick={() => zoomBy(1.25)}
            className="atrain-glass h-7 w-7 rounded-lg border text-sm leading-none"
            style={{ borderColor: 'var(--atrain-border)', background: 'var(--atrain-card)' }}
          >
            +
          </button>
          <button
            type="button"
            aria-label="Zoom out"
            title="Zoom out"
            onClick={() => zoomBy(1 / 1.25)}
            className="atrain-glass h-7 w-7 rounded-lg border text-sm leading-none"
            style={{ borderColor: 'var(--atrain-border)', background: 'var(--atrain-card)' }}
          >
            −
          </button>
          <button
            type="button"
            aria-label="Fit diagram in area"
            title="Fit diagram in area"
            onClick={fitArea}
            className="atrain-glass inline-flex h-7 w-7 items-center justify-center rounded-lg border text-xs leading-none"
            style={{ borderColor: 'var(--atrain-border)', background: 'var(--atrain-card)' }}
          >
            <svg viewBox="0 0 16 16" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
              <path d="M2 6V2h4M14 6V2h-4M2 10v4h4M14 10v4h-4" />
            </svg>
          </button>
          <span>drag or scroll to move · click a node to pin its card</span>
        </span>
        </div>
        {/* Right: diagram of the selection (or everything). */}
        <div
          ref={scrollRef}
          className="relative flex min-w-0 flex-1 overflow-auto cursor-grab active:cursor-grabbing min-h-0"
          onMouseMove={trackMouse}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
        >
          <svg
            width={natW * k}
            height={natH * k}
            viewBox={`0 0 ${natW} ${natH}`}
            role="img"
            aria-label="Commit to message to session flow diagram"
            // margin:auto centres the canvas when it is smaller than the
            // viewport (and collapses to start-alignment, staying scrollable,
            // when it is larger).
            style={{ display: 'block', margin: 'auto', flexShrink: 0 }}
          >
            {/* commit → message ribbons */}
            {view.messages.map((m, i) => {
              const ci = commitIdx.get(msgCommit.get(m.id) ?? '');
              if (ci === undefined) return null;
              const session = m.session ? view.sessions[sessionIdx.get(m.session) ?? -1] : null;
              const on = highlighted({
                commit: msgCommit.get(m.id) ?? '',
                message: m.id,
                session: m.session,
              });
              return (
                <path
                  key={`c-${m.id}`}
                  d={ribbon(X1 + 6, commitY(ci), X2 - 5, messageY(i))}
                  fill="none"
                  style={{ stroke: 'var(--atrain-ribbon)' }}
                  strokeOpacity={active ? (on ? 1 : edgeDim) : 1}
                  strokeWidth={on ? 2.6 : 1.2}
                />
              );
            })}
            {/* message → session threads */}
            {view.messages.map((m, i) => {
              const si = m.session ? sessionIdx.get(m.session) : undefined;
              if (si === undefined) return null;
              const session = view.sessions[si];
              const on =
                active?.kind === 'message'
                  ? active.id === m.id
                  : active?.kind === 'session'
                    ? active.id === m.session
                    : false;
              return (
                <path
                  key={`s-${m.id}`}
                  d={ribbon(X2 + 5, messageY(i), X3 - 6, sessionY(si))}
                  fill="none"
                  style={{ stroke: 'var(--atrain-ribbon)' }}
                  strokeOpacity={active ? (on ? 1 : edgeDim) : 1}
                  strokeWidth={on ? 2.2 : 1.2}
                />
              );
            })}
            {/* commits column */}
            {view.commits.map((c, i) => {
              const on = active?.kind === 'commit' ? active.id === c.sha : false;
              return (
                <g key={c.sha}>
                  <text
                    x={X1 - 10}
                    y={commitY(i) - 1}
                    textAnchor="end"
                    fontSize={11}
                    fill={on ? 'var(--atrain-fg)' : 'var(--atrain-muted)'}
                  >
                    {(c.subject || '(no subject)').slice(0, 24)}
                  </text>
                  <text
                    x={X1 - 10}
                    y={commitY(i) + 10}
                    textAnchor="end"
                    fontSize={9}
                    fill="var(--atrain-muted)"
                    fillOpacity={0.7}
                  >
                    {c.sha.slice(0, 7)}
                  </text>
                  <rect
                    x={X1 - (on ? 6 : 4.5)}
                    y={commitY(i) - (on ? 6 : 4.5)}
                    width={on ? 12 : 9}
                    height={on ? 12 : 9}
                    rx={2}
                    fill={COMMIT_COLOR}
                    fillOpacity={active && !on ? 0.25 : 0.9}
                    className="cursor-pointer"
                    onMouseEnter={() => setHover({ kind: 'commit', id: c.sha })}
                    onMouseLeave={() => setHover(null)}
                    onClick={() => onNodeClick({ kind: 'commit', id: c.sha })}
                  />
                </g>
              );
            })}
            {/* messages column */}
            {view.messages.map((m, i) => {
              const session = m.session ? view.sessions[sessionIdx.get(m.session) ?? -1] : null;
              const on = active?.kind === 'message' ? active.id === m.id : false;
              return (
                <circle
                  key={m.id}
                  cx={X2}
                  cy={messageY(i)}
                  r={on ? 5 : 3.5}
                  fill={MESSAGE_COLOR}
                  fillOpacity={active && !on ? 0.25 : 0.9}
                  className="cursor-pointer"
                  onMouseEnter={() => setHover({ kind: 'message', id: m.id })}
                  onMouseLeave={() => setHover(null)}
                  onClick={() => onNodeClick({ kind: 'message', id: m.id })}
                />
              );
            })}
            {/* sessions column */}
            {view.sessions.map((s, i) => {
              const on = active?.kind === 'session' ? active.id === s.id : false;
              // Label follows the colour mode: harness name or model name,
              // with the session's short hash as second-line subtext.
              const name =
                colorMode === 'harness' ? s.harness : (s.model || 'unknown');
              return (
                <g key={s.id}>
                  <path
                    d={`M${X3},${sessionY(i) - (on ? 7.5 : 5.5)}L${X3 + (on ? 7.5 : 5.5)},${sessionY(i)}L${X3},${sessionY(i) + (on ? 7.5 : 5.5)}L${X3 - (on ? 7.5 : 5.5)},${sessionY(i)}Z`}
                    fill={sessionColor(s)}
                    fillOpacity={active && !on ? 0.3 : 0.95}
                    stroke="var(--atrain-card)"
                    strokeWidth={1}
                    className="cursor-pointer"
                    onMouseEnter={() => setHover({ kind: 'session', id: s.id })}
                    onMouseLeave={() => setHover(null)}
                    onClick={() => onNodeClick({ kind: 'session', id: s.id })}
                  />
                  <text
                    x={X3 + 10}
                    y={sessionY(i) - 1}
                    fontSize={11}
                    fill={on ? 'var(--atrain-fg)' : 'var(--atrain-muted)'}
                  >
                    {name}
                  </text>
                  <text
                    x={X3 + 10}
                    y={sessionY(i) + 10}
                    fontSize={9}
                    fill="var(--atrain-muted)"
                    fillOpacity={0.7}
                  >
                    {s.id.slice(0, 7)}
                  </text>
                </g>
              );
            })}
          </svg>

        </div>
          {active && hoverNode ? (
            <div
              className={`absolute z-10 max-w-xs rounded-lg border p-2 text-xs ${pinned ? "" : "pointer-events-none"}`}
              style={{
                borderColor: 'var(--atrain-border)',
                background: 'var(--atrain-surface)',
                boxShadow: '0 8px 24px rgba(2, 6, 23, 0.25)',
                left: Math.min(pos.x + 12, (panelRef.current?.clientWidth ?? 400) - 260),
                top: pos.y + 12,
              }}
            >
              {active.kind === 'commit' && 'subject' in (hoverNode as object) ? (
                <>
                  <div className="font-medium">
                    {(hoverNode as { subject: string }).subject || '(no subject)'}
                  </div>
                  <div style={{ color: 'var(--atrain-muted)' }}>
                    {(hoverNode as { sha: string }).sha.slice(0, 12)} ·{' '}
                    {(hoverNode as { messages: string[] }).messages.length} message(s)
                  </div>
                </>
              ) : null}
              {active.kind === 'message' && 'mentions' in (hoverNode as object) ? (
                <>
                  <div className="font-medium break-all">{(hoverNode as { id: string }).id}</div>
                  <div style={{ color: 'var(--atrain-muted)' }}>
                    session:{' '}
                    {view.sessions[sessionIdx.get((hoverNode as { session: string | null }).session ?? '') ?? -1]?.title ??
                      (hoverNode as { session: string | null }).session ??
                      '—'}
                  </div>
                  {(
                    hoverNode as { mentions: { token: string; sha: string | null; form: string }[] }
                  ).mentions
                    .slice(0, 4)
                    .map((m, i) => (
                      <div key={i} className="break-all">
                        {m.token} → {(m.sha ?? '').slice(0, 12)} ({m.form})
                      </div>
                    ))}
                </>
              ) : null}
              {pinned ? (
                <button
                  type="button"
                  aria-label="Close card"
                  title="Close"
                  onClick={() => setPinned(null)}
                  className="absolute top-0.5 right-1 rounded px-1 text-sm leading-none"
                  style={{ color: 'var(--atrain-muted)' }}
                >
                  ×
                </button>
              ) : null}
              {active.kind === 'session' && 'count' in (hoverNode as object) ? (
                <>
                  <div className="font-medium">
                    {(hoverNode as { title: string | null }).title ??
                      (hoverNode as { id: string }).id}
                  </div>
                  <div style={{ color: 'var(--atrain-muted)' }}>
                    {(hoverNode as { count: number }).count} message(s) · harness{' '}
                    {(hoverNode as { harness: string }).harness}
                    {(hoverNode as { model: string | null }).model
                      ? ` · model ${(hoverNode as { model: string }).model}`
                      : ''}
                  </div>
                </>
              ) : null}
              {active.kind === 'message' && (hoverNode as { session: string | null }).session ? (
                <button
                  type="button"
                  className="mt-1 underline"
                  onClick={() =>
                    openInSessions(
                      (hoverNode as { session: string }).session,
                      (hoverNode as { id: string }).id,
                    )
                  }
                >
                  open in session ↗
                </button>
              ) : null}
              {active.kind === 'session' ? (
                <button
                  type="button"
                  className="mt-1 underline"
                  onClick={() => openInSessions((hoverNode as { id: string }).id)}
                >
                  open in session ↗
                </button>
              ) : null}
            </div>
          ) : null}

        {/* Status bar: counts and legends live here, not in the header. */}
        <div
          className="flex flex-wrap items-center gap-x-4 gap-y-1 border-t px-3 py-1.5 text-xs"
          style={{ borderColor: 'var(--atrain-border)', color: 'var(--atrain-muted)' }}
        >
        <span>
          {nC} commits · {nM} messages · {nS} sessions
          {selected.size > 0 ? ` · ${selected.size} selected` : ''}
        </span>
        <span className="flex flex-wrap items-center gap-2" aria-label="Shape legend">
          <span className="inline-flex items-center gap-1">
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden>
              <rect x="1" y="1" width="8" height="8" rx="2" fill={COMMIT_COLOR} />
            </svg>
            commit
          </span>
          <span className="inline-flex items-center gap-1">
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden>
              <circle cx="5" cy="5" r="4" fill={MESSAGE_COLOR} />
            </svg>
            message
          </span>
          <span className="inline-flex items-center gap-1">
            <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden>
              <path d="M5,0.5L9.5,5L5,9.5L0.5,5Z" fill="var(--atrain-muted)" />
            </svg>
            session
          </span>
        </span>
        <span className="flex flex-wrap items-center gap-2">
          {legend.map(([name, color]) => (
            <span key={name} className="inline-flex items-center gap-1">
              <span className="inline-block h-2 w-2 rounded-full" style={{ background: color }} />
              {name}
            </span>
          ))}
        </span>
        </div>
      </section>
    </div>
  );
}
