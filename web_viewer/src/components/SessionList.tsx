// Left pane of the session viewer: filter bar + scrollable session list.
// TUI-like: click the pane to focus it, then j/k to move, Enter to open.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useNavigate, useSearch } from '@tanstack/react-router';
import { useDbQuery } from '~/app/hooks';
import { getFilterOptions, listSessions } from '~/db/queries';
import {
  sessionSearchFrom,
  sessionListKey,
  SESSION_PAGE_SIZE,
  type SessionSearch,
} from '~/app/sessionSearch';
import { formatDuration, formatNumber, formatTimestamp, formatUsd, safeJsonParse } from '~/utils/format';
import { Button, Glass } from '~/components/Glass';
import { GlassSelect } from '@/components/liquid-glass/glass-select';
import { useArchiveContext } from '~/app/context';
import { authorLabel, parseAuthors } from '~/app/authors';
import { useTranslation } from 'react-i18next';

function sourcePillClass(source: string): string {
  const colors: Record<string, string> = {
    pi: 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-300',
    pig: 'bg-cyan-500/15 text-cyan-700 dark:text-cyan-300',
    codex: 'bg-blue-500/15 text-blue-700 dark:text-blue-300',
    'claude-code': 'bg-orange-500/15 text-orange-700 dark:text-orange-300',
    opencode: 'bg-violet-500/15 text-violet-700 dark:text-violet-300',
    antigravity: 'bg-fuchsia-500/15 text-fuchsia-700 dark:text-fuchsia-300',
    'deepseek-harness': 'bg-rose-500/15 text-rose-700 dark:text-rose-300',
  };
  return colors[source] ?? 'bg-slate-500/15 text-slate-700 dark:text-slate-300';
}

export function SessionListPane({ selectedId }: { selectedId?: string | null }) {
  const { t } = useTranslation();
  const search = useSearch({ from: '/r' });
  const { archive } = useArchiveContext();
  // Strictly registered-only committer options (manifest `[[authors]]`).
  const authors = parseAuthors(archive.catalogs?.toml);
  const ss = sessionSearchFrom(search);
  const navigate = useNavigate();
  const listRef = useRef<HTMLDivElement | null>(null);
  const [cursor, setCursor] = useState(0);

  const options = useDbQuery('filter-options', getFilterOptions);

  const filter = useMemo(
    () => ({
      source_kind: search.source || undefined,
      project_id: search.project || undefined,
      model_provider: search.provider || undefined,
      author: search.committer || undefined,
    }),
    [search.source, search.project, search.provider, search.committer],
  );

  const list = useDbQuery(sessionListKey(ss), (db) =>
    listSessions(db, { filter, limit: SESSION_PAGE_SIZE, offset: ss.page * SESSION_PAGE_SIZE }),
  );
  const rows = list.data?.rows ?? [];

  // Keep the cursor on the open session (or at the top for a new page/filter).
  useEffect(() => {
    const idx = selectedId ? rows.findIndex((r) => r.id === selectedId) : -1;
    setCursor(idx >= 0 ? idx : 0);
  }, [rows, selectedId]);

  // Nothing open yet (no remembered selection): open the first row so the
  // sessions tab always shows a session instead of the empty pane.
  useEffect(() => {
    if (selectedId || list.isLoading) return;
    const first = rows[0];
    if (first) {
      navigate({
        to: '/r',
        search: (prev) => ({ ...prev, session: first.id }),
        replace: true,
      });
    }
  }, [selectedId, rows, list.isLoading, navigate]);

  const setSearch = useCallback(
    (patch: Partial<Pick<SessionSearch, 'source' | 'project' | 'provider' | 'committer'>>) => {
      navigate({
        to: '/r',
        search: (prev) => ({ ...prev, tab: 'sessions', page: 0, ...patch }),
      });
    },
    [navigate],
  );

  const setPage = useCallback(
    (page: number) => {
      navigate({ to: '/r', search: (prev) => ({ ...prev, tab: 'sessions', page }) });
    },
    [navigate],
  );

  const open = useCallback(
    (id: string) => {
      navigate({ to: '/r', search: (prev) => ({ ...prev, tab: 'sessions', session: id }) });
    },
    [navigate],
  );

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === 'j' || e.key === 'ArrowDown') {
      e.preventDefault();
      setCursor((c) => {
        const next = Math.min(rows.length - 1, c + 1);
        document.getElementById(`session-row-${next}`)?.scrollIntoView({ block: 'nearest' });
        return next;
      });
    } else if (e.key === 'k' || e.key === 'ArrowUp') {
      e.preventDefault();
      setCursor((c) => {
        const prev = Math.max(0, c - 1);
        document.getElementById(`session-row-${prev}`)?.scrollIntoView({ block: 'nearest' });
        return prev;
      });
    } else if (e.key === 'Enter' && rows[cursor]) {
      e.preventDefault();
      open(rows[cursor].id);
    }
  };

  const total = list.data?.total ?? 0;
  const pages = Math.max(1, Math.ceil(total / SESSION_PAGE_SIZE));
  const opts = options.data;
  const dedupe = (values: string[]) => values.filter((v) => v);

  return (
    <Glass
      data-pane="sessions"
      tabIndex={0}
      onKeyDown={onKeyDown}
      aria-label={t('sessionList.title')}
      className="atrain-panel flex min-h-0 flex-col gap-2 p-3 outline-none focus-visible:ring-2 focus-visible:ring-emerald-400/70"
    >
      <div className="atrain-muted flex items-center justify-between gap-2 text-xs">
        <span className="font-semibold tracking-wide uppercase">{t('sessionList.title')}</span>
        <span className="atrain-mono">
          {formatNumber(total)} · p{ss.page + 1}/{pages}
        </span>
      </div>

      <div className="grid grid-cols-2 gap-2">
        <GlassSelect
          label={t('sessionList.source')}
          className="atrain-select-sm atrain-select-labeled"
          options={[
            { value: '', label: t('sessionList.allSources') },
            ...dedupe(opts?.source_kinds ?? []).map((v) => ({ value: v, label: v })),
          ]}
          value={ss.source}
          onValueChange={(v) => setSearch({ source: v ?? '' })}
        />
        <GlassSelect
          label={t('sessionList.project')}
          className="atrain-select-sm atrain-select-labeled"
          options={[
            { value: '', label: t('sessionList.allProjects') },
            ...dedupe(opts?.projects ?? []).map((v) => ({ value: v, label: v })),
          ]}
          value={ss.project}
          onValueChange={(v) => setSearch({ project: v ?? '' })}
        />
        <GlassSelect
          label={t('sessionList.provider')}
          className="atrain-select-sm atrain-select-labeled"
          options={[
            { value: '', label: t('sessionList.allProviders') },
            ...dedupe(opts?.providers ?? []).map((v) => ({ value: v, label: v })),
          ]}
          value={ss.provider}
          onValueChange={(v) => setSearch({ provider: v ?? '' })}
        />
        <GlassSelect
          label={t('sessionList.committer')}
          className="atrain-select-sm atrain-select-labeled"
          search={t('sessionList.searchCommitters')}
          options={[
            { value: '', label: t('sessionList.allCommitters') },
            ...authors.map((a) => ({ value: a.hash, label: authorLabel(a) })),
          ]}
          value={ss.committer}
          onValueChange={(v) => setSearch({ committer: v ?? '' })}
        />
      </div>

      <div ref={listRef} className="atrain-pane-scroll atrain-scroll flex flex-col gap-1 pr-1">
        {list.isLoading ? (
          <p className="atrain-muted p-2 text-sm">{t('common.loading')}</p>
        ) : list.error ? (
          <p className="p-2 text-sm text-red-500">
            {list.error instanceof Error ? list.error.message : String(list.error)}
          </p>
        ) : rows.length === 0 ? (
          <p className="atrain-muted p-2 text-sm">{t('sessionList.noMatches')}</p>
        ) : (
          rows.map((s, idx) => {
            const active = s.id === selectedId;
            const tokens = s.tokens_json ? safeJsonParse(s.tokens_json) : null;
            const totalTokens =
              tokens && typeof tokens === 'object' && 'total' in tokens
                ? Number((tokens as { total?: number }).total ?? 0)
                : null;
            return (
              <div
                key={s.id}
                id={`session-row-${idx}`}
                className="rounded-xl border transition"
                style={{
                  borderColor: active || idx === cursor ? 'rgba(16,185,129,0.6)' : 'var(--atrain-border)',
                  background: active ? 'rgba(16,185,129,0.14)' : undefined,
                }}
              >
                <button
                  type="button"
                  className="w-full px-2.5 py-1.5 text-left"
                  onClick={() => open(s.id)}
                  onMouseEnter={() => setCursor(idx)}
                >
                  <div className="truncate text-sm font-medium">
                    {s.title || <span className="atrain-muted">{formatTimestamp(s.started_at)}</span>}
                  </div>
                  <div className="atrain-muted mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px]">
                    <span className={`rounded-full px-1.5 py-0.5 ${sourcePillClass(s.source_kind)}`}>
                      {s.source_kind}
                    </span>
                    <span className="atrain-mono">{formatTimestamp(s.started_at)}</span>
                    <span className="atrain-mono">{t('session.msgs', { count: s.message_count })}</span>
                    <span className="atrain-mono">
                      {formatDuration(s.started_at, s.ended_at)}
                    </span>
                    {totalTokens != null ? (
                      <span className="atrain-mono">{t('session.tok', { count: totalTokens })}</span>
                    ) : null}
                    {s.cost_usd ? <span className="atrain-mono">{formatUsd(Number(s.cost_usd))}</span> : null}
                  </div>
                </button>
              </div>
            );
          })
        )}
      </div>

      <div className="flex items-center justify-between gap-2">
        <Button
          size="sm"
          variant="glass"
          disabled={ss.page <= 0 || list.isLoading}
          onClick={() => setPage(Math.max(0, ss.page - 1))}
        >
          {t('sessionList.newer')}
        </Button>
        <Button
          size="sm"
          variant="glass"
          disabled={ss.page + 1 >= pages || list.isLoading}
          onClick={() => setPage(ss.page + 1)}
        >
          {t('sessionList.older')}
        </Button>
      </div>
      <p className="atrain-muted text-[10px]">{t('sessionList.hint')}</p>
    </Glass>
  );
}
