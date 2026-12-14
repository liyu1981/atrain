import { createFileRoute, useNavigate } from '@tanstack/react-router';
import { useEffect, useMemo, useState } from 'react';
import { useDbQuery } from '~/app/hooks';
import { useArchiveContext } from '~/app/context';
import { getFilterOptions, listSessions } from '~/db/queries';
import { formatDuration, formatNumber, formatTimestamp, formatUsd, safeJsonParse } from '~/utils/format';
import { Panel, Button } from '~/components/Glass';
import { Select } from 'glisse';
import { LoadingPanel, ErrorPanel, EmptyState } from '~/components/States';

interface SessionSearch {
  ref: string;
  source: string;
  project: string;
  agent: string;
  provider: string;
  page: number;
}

const PAGE_SIZE = 50;

export const Route = createFileRoute('/r/$owner/$repo/sessions')({
  validateSearch: (search: Record<string, unknown>): SessionSearch => ({
    ref: typeof search.ref === 'string' && search.ref ? search.ref : 'HEAD',
    source: typeof search.source === 'string' ? search.source : '',
    project: typeof search.project === 'string' ? search.project : '',
    agent: typeof search.agent === 'string' ? search.agent : '',
    provider: typeof search.provider === 'string' ? search.provider : '',
    page: Number.isFinite(Number(search.page)) && Number(search.page) > 0 ? Number(search.page) : 0,
  }),
  component: Sessions,
});

function Sessions() {
  const { ref, source, project, agent, provider, page } = Route.useSearch();
  const { owner, repo } = Route.useParams();
  const navigate = useNavigate();
  const { archive } = useArchiveContext();
  const [selected, setSelected] = useState(0);

  const options = useDbQuery('filter-options', getFilterOptions);

  const filter = useMemo(
    () => ({
      source_kind: source || undefined,
      project_id: project || undefined,
      agent: agent || undefined,
      model_provider: provider || undefined,
    }),
    [source, project, agent, provider],
  );

  const list = useDbQuery(
    `sessions:${JSON.stringify(filter)}:${page}`,
    (db) => listSessions(db, { filter, limit: PAGE_SIZE, offset: page * PAGE_SIZE }),
  );

  const rows = list.data?.rows ?? [];
  useEffect(() => {
    setSelected(0);
  }, [page, source, project, agent, provider]);

  const openSession = (id: string) => {
    navigate({
      to: '/r/$owner/$repo/s/$sessionId',
      params: { owner, repo, sessionId: id },
      search: { ref },
    });
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)) return;
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === 'j' || e.key === 'ArrowDown') {
        e.preventDefault();
        setSelected((s) => {
          const next = Math.min(rows.length - 1, s + 1);
          document.getElementById(`session-row-${next}`)?.scrollIntoView({ block: 'nearest' });
          return next;
        });
      } else if (e.key === 'k' || e.key === 'ArrowUp') {
        e.preventDefault();
        setSelected((s) => {
          const prev = Math.max(0, s - 1);
          document.getElementById(`session-row-${prev}`)?.scrollIntoView({ block: 'nearest' });
          return prev;
        });
      } else if (e.key === 'Enter' && rows[selected]) {
        e.preventDefault();
        openSession(rows[selected].id);
      } else if (e.key === 'Escape') {
        setSelected(0);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rows, selected, navigate, owner, repo, ref]);

  const setSearch = (patch: Partial<SessionSearch>) => {
    navigate({
      to: '/r/$owner/$repo/sessions',
      params: { owner, repo },
      search: (prev) => ({
        ...(prev as SessionSearch),
        ref,
        page: 0,
        ...patch,
      }),
    });
  };

  const opts = options.data;
  const dedupe = (values: string[]) => values.filter((v) => v);

  if (list.isLoading) return <LoadingPanel label="Loading sessions…" />;
  if (list.error) return <ErrorPanel error={list.error} />;
  const total = list.data?.total ?? 0;
  const pages = Math.max(1, Math.ceil(total / PAGE_SIZE));

  return (
    <div className="flex flex-col gap-3">
      <Panel className="flex flex-wrap items-end gap-2">
        <div className="min-w-[150px] flex-1">
          <label className="atrain-muted mb-1 block text-xs">Source</label>
          <Select
            aria-label="Filter by source"
            size="sm"
            items={[
              { value: '', label: 'All sources' },
              ...dedupe(opts?.source_kinds ?? []).map((v) => ({ value: v, label: v })),
            ]}
            value={source}
            onValueChange={(v) => setSearch({ source: v })}
          />
        </div>
        <div className="min-w-[150px] flex-1">
          <label className="atrain-muted mb-1 block text-xs">Project</label>
          <Select
            aria-label="Filter by project"
            size="sm"
            items={[
              { value: '', label: 'All projects' },
              ...dedupe(opts?.projects ?? []).map((v) => ({ value: v, label: v })),
            ]}
            value={project}
            onValueChange={(v) => setSearch({ project: v })}
          />
        </div>
        <div className="min-w-[150px] flex-1">
          <label className="atrain-muted mb-1 block text-xs">Agent</label>
          <Select
            aria-label="Filter by agent"
            size="sm"
            items={[
              { value: '', label: 'All agents' },
              ...dedupe(opts?.agents ?? []).map((v) => ({ value: v, label: v })),
            ]}
            value={agent}
            onValueChange={(v) => setSearch({ agent: v })}
          />
        </div>
        <div className="min-w-[150px] flex-1">
          <label className="atrain-muted mb-1 block text-xs">Provider</label>
          <Select
            aria-label="Filter by provider"
            size="sm"
            items={[
              { value: '', label: 'All providers' },
              ...dedupe(opts?.providers ?? []).map((v) => ({ value: v, label: v })),
            ]}
            value={provider}
            onValueChange={(v) => setSearch({ provider: v })}
          />
        </div>
        <Button
          size="sm"
          variant="glass"
          onClick={() => setSearch({ source: '', project: '', agent: '', provider: '' })}
        >
          Reset
        </Button>
      </Panel>

      {rows.length === 0 ? (
        <EmptyState>No sessions match the current filters.</EmptyState>
      ) : (
        <Panel className="p-2">
          <div className="atrain-muted flex flex-wrap items-center justify-between gap-2 px-2 py-1 text-xs">
            <span>
              {formatNumber(total)} sessions · page {page + 1} / {pages}
            </span>
            <span className="hidden sm:inline">j/k move · Enter open · keys 1–4 switch tabs</span>
          </div>
          <ul className="flex flex-col gap-1">
            {rows.map((s, idx) => {
              const tokens = s.tokens_json ? safeJsonParse(s.tokens_json) : null;
              const totalTokens =
                tokens && typeof tokens === 'object' && 'total' in tokens
                  ? Number((tokens as { total?: number }).total ?? 0)
                  : null;
              return (
                <li
                  key={s.id}
                  id={`session-row-${idx}`}
                  className={`rounded-xl border px-3 py-2 transition ${
                    idx === selected ? 'ring-2 ring-emerald-400/70' : ''
                  }`}
                  style={{
                    borderColor: 'var(--atrain-border)',
                    background: idx === selected ? 'rgba(16,185,129,0.08)' : undefined,
                  }}
                >
                  <button
                    type="button"
                    className="w-full text-left"
                    onClick={() => openSession(s.id)}
                    onMouseEnter={() => setSelected(idx)}
                  >
                    <div className="flex flex-wrap items-baseline justify-between gap-2">
                      <span className="truncate font-medium">
                        {s.title || <span className="atrain-muted">(untitled session)</span>}
                      </span>
                      <span className="atrain-muted atrain-mono text-xs">
                        {formatTimestamp(s.started_at)}
                      </span>
                    </div>
                    <div className="atrain-muted mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
                      <span className="rounded-full bg-emerald-500/15 px-2 py-0.5 text-emerald-700 dark:text-emerald-300">
                        {s.source_kind}
                      </span>
                      {s.model_id ? <span className="atrain-mono">{s.model_id}</span> : null}
                      <span>{formatNumber(s.message_count)} msgs</span>
                      <span>{formatNumber(s.record_count)} records</span>
                      <span>{formatDuration(s.started_at, s.ended_at)}</span>
                      {totalTokens != null ? <span>{formatNumber(totalTokens)} tok</span> : null}
                      {s.cost_usd ? <span>{formatUsd(Number(s.cost_usd))}</span> : null}
                      {s.cwd ? <span className="truncate">{s.cwd}</span> : null}
                    </div>
                  </button>
                </li>
              );
            })}
          </ul>
          <div className="flex items-center justify-between gap-2 px-2 py-2">
            <Button
              size="sm"
              variant="glass"
              disabled={page <= 0}
              onClick={() => {
                const p = Math.max(0, page - 1);
                navigate({
                  to: '/r/$owner/$repo/sessions',
                  params: { owner, repo },
                  search: (prev) => ({ ...(prev as SessionSearch), ref, page: p }),
                });
              }}
            >
              ← Previous
            </Button>
            <Button
              size="sm"
              variant="glass"
              disabled={page + 1 >= pages}
              onClick={() => {
                const p = page + 1;
                navigate({
                  to: '/r/$owner/$repo/sessions',
                  params: { owner, repo },
                  search: (prev) => ({ ...(prev as SessionSearch), ref, page: p }),
                });
              }}
            >
              Next →
            </Button>
          </div>
        </Panel>
      )}
    </div>
  );
}
