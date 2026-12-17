import { useQuery } from '@tanstack/react-query';
import { useEffect, useMemo, useRef, useState } from 'react';
import { SegmentedControl } from 'glisse';
import { useArchiveContext } from '~/app/context';
import {
  buildLinksGraph,
  harnessColor,
  modelColor,
  modelRanks,
  UNKNOWN_COLOR,
  type SessionNode,
} from '~/app/linksGraph';
import { fetchRawText, type RepoRef } from '~/hosts';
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

type Hover = { kind: 'commit' | 'message' | 'session'; id: string } | null;

export function LinksView() {
  const { archive } = useArchiveContext();
  const ref = useMemo<RepoRef>(
    () => ({ host: archive.host, owner: archive.owner, repo: archive.repo, ref: archive.ref }),
    [archive.host, archive.owner, archive.repo, archive.ref],
  );
  const q = useQuery({
    queryKey: ['links', archive.key, archive.ref],
    queryFn: async ({ signal }) => {
      // Both maps are small generated JSONL; fetch raw (404 → null).
      const [commits, messages] = await Promise.all([
        fetchRawText(ref, 'atrain/links/commits.jsonl', signal).catch(() => null),
        fetchRawText(ref, 'atrain/links/messages.jsonl', signal).catch(() => null),
      ]);
      return { commits, messages };
    },
    staleTime: Infinity,
    gcTime: Infinity,
  });

  const graph = useMemo(
    () =>
      buildLinksGraph(
        q.data?.commits ?? null,
        q.data?.messages ?? null,
        archive.catalogs?.sessions ?? [],
      ),
    [q.data, archive.catalogs],
  );
  const ranks = useMemo(() => modelRanks(graph.sessions), [graph.sessions]);

  const [colorMode, setColorMode] = useState<'harness' | 'model'>('harness');
  const [selected, setSelected] = useState<Set<string>>(new Set());
  // The left list is newest-first, so the default selection is its head
  // (the latest commit). Once the user picks or clears, that choice sticks
  // until the archive changes.
  const pickedRef = useRef(false);
  useEffect(() => {
    if (pickedRef.current) return;
    setSelected(new Set(graph.commits.length ? [graph.commits[0].sha] : []));
  }, [graph]);
  const [hover, setHover] = useState<Hover>(null);
  const [mouse, setMouse] = useState({ x: 0, y: 0 });
  // Zoom is a scale on the natural-size canvas; panning is native scrolling.
  const [k, setK] = useState(K0);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const dragRef = useRef<{ x: number; y: number; sl: number; st: number } | null>(null);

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

  // Diagram content: everything when nothing is picked, else only the
  // selected commits' messages and their sessions.
  const view = useMemo(() => {
    if (selected.size === 0) {
      return { commits: graph.commits, messages: graph.messages, sessions: graph.sessions };
    }
    const commits = graph.commits.filter((c) => selected.has(c.sha));
    const keepMsgs = new Set<string>();
    for (const c of commits) for (const id of c.messages) keepMsgs.add(id);
    const messages = graph.messages.filter((m) => keepMsgs.has(m.id));
    const sessIds = new Set(messages.map((m) => m.session).filter((s): s is string => !!s));
    const sessions = graph.sessions.filter((s) => sessIds.has(s.id));
    return { commits, messages, sessions };
  }, [graph, selected]);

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
  const natH = PAD * 2 + Math.max(nC * PC, nM * PM, nS * PS);
  const commitY = (i: number) => PAD + i * PC + PC / 2;
  const messageY = (i: number) => PAD + i * PM + PM / 2;
  const sessionY = (i: number) => PAD + i * PS + PS / 2;

  /** Horizontal ribbon between two column points. */
  const ribbon = (x0: number, y0: number, x1: number, y1: number) => {
    const xm = (x0 + x1) / 2;
    return `M${x0},${y0}C${xm},${y0} ${xm},${y1} ${x1},${y1}`;
  };

  const highlighted = (e: { commit: string; message: string; session: string | null }) => {
    if (!hover) return false;
    if (hover.kind === 'commit') return e.commit === hover.id;
    if (hover.kind === 'message') return e.message === hover.id;
    return e.session === hover.id;
  };

  const trackMouse = (e: React.MouseEvent) => {
    const rect = scrollRef.current?.getBoundingClientRect();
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
  const onPointerDown = (e: React.PointerEvent) => {
    const el = scrollRef.current;
    if (!el || e.button !== 0) return;
    dragRef.current = { x: e.clientX, y: e.clientY, sl: el.scrollLeft, st: el.scrollTop };
    el.setPointerCapture(e.pointerId);
  };
  const onPointerMove = (e: React.PointerEvent) => {
    const el = scrollRef.current;
    const d = dragRef.current;
    if (!el || !d) return;
    el.scrollLeft = d.sl - (e.clientX - d.x);
    el.scrollTop = d.st - (e.clientY - d.y);
  };
  const onPointerUp = (e: React.PointerEvent) => {
    dragRef.current = null;
    scrollRef.current?.releasePointerCapture(e.pointerId);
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

  const toggleCommit = (sha: string) => {
    pickedRef.current = true;
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(sha)) next.delete(sha);
      else next.add(sha);
      return next;
    });
  };

  const hoverNode =
    hover?.kind === 'commit'
      ? view.commits.find((c) => c.sha === hover.id)
      : hover?.kind === 'message'
        ? view.messages[messageIdx.get(hover.id) ?? -1]
        : hover?.kind === 'session'
          ? view.sessions[sessionIdx.get(hover.id) ?? -1]
          : null;

  const edgeDim = hover ? 0.05 : 0.16;
  const edgeOn = 0.85;

  return (
    <div className="flex flex-col gap-3">
      <div
        className="flex flex-wrap items-center gap-3 text-xs"
        style={{ color: 'var(--atrain-muted)' }}
      >
        <span>
          {nC} commits · {nM} messages · {nS} sessions
          {selected.size > 0 ? ` · ${selected.size} selected` : ''}
        </span>
        {selected.size > 0 ? (
          <button
            type="button"
            onClick={() => {
              pickedRef.current = true;
              setSelected(new Set());
            }}
            className="atrain-glass h-7 rounded-lg border px-2 text-xs leading-none"
            style={{ borderColor: 'var(--atrain-border)', background: 'var(--atrain-card)' }}
          >
            clear selection
          </button>
        ) : null}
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
        <span className="flex flex-wrap items-center gap-2">
          {legend.map(([name, color]) => (
            <span key={name} className="inline-flex items-center gap-1">
              <span className="inline-block h-2 w-2 rounded-full" style={{ background: color }} />
              {name}
            </span>
          ))}
        </span>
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
            aria-label="Fit in area"
            title="Fit in area"
            onClick={fitArea}
            className="atrain-glass h-7 rounded-lg border px-2 text-xs leading-none"
            style={{ borderColor: 'var(--atrain-border)', background: 'var(--atrain-card)' }}
          >
            fit
          </button>
          <span>drag or scroll to move</span>
        </span>
      </div>

      <div className="flex gap-3">
        {/* Left panel: commit picker (hash + title, truncated). */}
        <aside
          className="w-72 shrink-0 overflow-auto rounded-xl border"
          style={{
            borderColor: 'var(--atrain-border)',
            height: '72vh',
            background: 'var(--atrain-card)',
          }}
        >
          <ul className="flex flex-col py-1">
            {graph.commits.map((c) => {
              const on = selected.has(c.sha);
              return (
                <li key={c.sha}>
                  <button
                    type="button"
                    onClick={() => toggleCommit(c.sha)}
                    title={c.subject || c.sha}
                    className="flex w-full items-center gap-2 px-2 py-1.5 text-left text-xs"
                    style={on ? { background: 'rgba(79, 124, 255, 0.14)' } : undefined}
                  >
                    <span className="shrink-0 font-mono" style={{ color: 'var(--atrain-muted)' }}>
                      {c.sha.slice(0, 7)}
                    </span>
                    <span className="min-w-0 flex-1 truncate">
                      {c.subject || '(no subject)'}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        </aside>

        {/* Right: diagram of the selection (or everything). */}
        <div
          ref={scrollRef}
          className="relative min-w-0 flex-1 overflow-auto rounded-xl border cursor-grab active:cursor-grabbing"
          style={{ borderColor: 'var(--atrain-border)', height: '72vh' }}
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
            style={{ display: 'block' }}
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
                  stroke={sessionColor(session)}
                  strokeOpacity={hover ? (on ? edgeOn : edgeDim) : 0.16}
                  strokeWidth={on ? 1.8 : 1}
                />
              );
            })}
            {/* message → session threads */}
            {view.messages.map((m, i) => {
              const si = m.session ? sessionIdx.get(m.session) : undefined;
              if (si === undefined) return null;
              const session = view.sessions[si];
              const on =
                hover?.kind === 'message'
                  ? hover.id === m.id
                  : hover?.kind === 'session'
                    ? hover.id === m.session
                    : false;
              return (
                <path
                  key={`s-${m.id}`}
                  d={ribbon(X2 + 5, messageY(i), X3 - 6, sessionY(si))}
                  fill="none"
                  stroke={sessionColor(session)}
                  strokeOpacity={hover ? (on ? 0.7 : 0.04) : 0.12}
                  strokeWidth={on ? 1.4 : 0.8}
                />
              );
            })}
            {/* commits column */}
            {view.commits.map((c, i) => {
              const on = hover?.kind === 'commit' ? hover.id === c.sha : false;
              return (
                <g key={c.sha}>
                  <text
                    x={X1 - 10}
                    y={commitY(i) + 4}
                    textAnchor="end"
                    fontSize={11}
                    fill={on ? 'var(--atrain-fg)' : 'var(--atrain-muted)'}
                  >
                    {c.sha.slice(0, 7)}
                  </text>
                  <circle
                    cx={X1}
                    cy={commitY(i)}
                    r={on ? 6.5 : 5}
                    fill="#4f7cff"
                    fillOpacity={hover && !on ? 0.25 : 0.9}
                    onMouseEnter={() => setHover({ kind: 'commit', id: c.sha })}
                    onMouseLeave={() => setHover(null)}
                  />
                </g>
              );
            })}
            {/* messages column */}
            {view.messages.map((m, i) => {
              const session = m.session ? view.sessions[sessionIdx.get(m.session) ?? -1] : null;
              const on = hover?.kind === 'message' ? hover.id === m.id : false;
              return (
                <circle
                  key={m.id}
                  cx={X2}
                  cy={messageY(i)}
                  r={on ? 5 : 3.5}
                  fill={sessionColor(session)}
                  fillOpacity={hover && !on ? 0.25 : 0.9}
                  onMouseEnter={() => setHover({ kind: 'message', id: m.id })}
                  onMouseLeave={() => setHover(null)}
                />
              );
            })}
            {/* sessions column */}
            {view.sessions.map((s, i) => {
              const on = hover?.kind === 'session' ? hover.id === s.id : false;
              const title = (s.title ?? s.id).slice(0, 26);
              return (
                <g key={s.id}>
                  <circle
                    cx={X3}
                    cy={sessionY(i)}
                    r={on ? 6.5 : 5}
                    fill={sessionColor(s)}
                    fillOpacity={hover && !on ? 0.3 : 0.95}
                    stroke="var(--atrain-card)"
                    strokeWidth={1}
                    onMouseEnter={() => setHover({ kind: 'session', id: s.id })}
                    onMouseLeave={() => setHover(null)}
                  />
                  <text
                    x={X3 + 10}
                    y={sessionY(i) + 4}
                    fontSize={11}
                    fill={on ? 'var(--atrain-fg)' : 'var(--atrain-muted)'}
                  >
                    {title}
                  </text>
                </g>
              );
            })}
          </svg>

          {hover && hoverNode ? (
            <div
              className="atrain-glass pointer-events-none absolute z-10 max-w-xs rounded-lg border p-2 text-xs"
              style={{
                borderColor: 'var(--atrain-border)',
                left: Math.min(mouse.x + 12, (scrollRef.current?.clientWidth ?? 400) - 260),
                top: mouse.y + 12,
              }}
            >
              {hover.kind === 'commit' && 'subject' in (hoverNode as object) ? (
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
              {hover.kind === 'message' && 'mentions' in (hoverNode as object) ? (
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
              {hover.kind === 'session' && 'count' in (hoverNode as object) ? (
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
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );
}