// Search dialog of the /r viewer: FTS5 over message parts.
import { useNavigate, useSearch } from '@tanstack/react-router';
import { useEffect, useMemo, useState } from 'react';
import { useDbQuery, useLinksGraph } from '~/app/hooks';
import { useArchiveContext } from '~/app/context';
import { searchParts } from '~/db/queries';
import { formatTimestamp, shortId } from '~/utils/format';
import { Panel, Button } from '~/components/Glass';
import { GlassInput } from '@/components/liquid-glass/glass-input';
import { authorLabel, parseAuthors } from '~/app/authors';
import { Picker } from '~/components/Picker';
import { HighlightSnippet } from '~/components/HighlightSnippet';
import { ErrorPanel } from '~/components/States';
import { linkMessageKey } from '~/app/linksGraph';
import { Trans, useTranslation } from 'react-i18next';

const PAGE_SIZE = 25;

export function SearchView() {
  const { t } = useTranslation();
  const sp = useSearch({ from: '/r' });
  const { graph } = useLinksGraph();
  /** message id → position within its session's message order. */
  const sessionMsgOrder = useMemo(() => {
    const m = new Map<string, string[]>();
    for (const msg of graph.messages) {
      if (!msg.session) continue;
      const list = m.get(msg.session) ?? [];
      list.push(msg.id);
      m.set(msg.session, list);
    }
    return m;
  }, [graph.messages]);
  /** Commits for a hit: its own mentions, else the first following
   *  message in the session that mentions commits (bounded scan). */
  const linkedCommitsFor = (hit: { session_id: string; message_id: string | null }): string[] => {
    const mid = hit.message_id;
    if (!mid) return [];
    const order = sessionMsgOrder.get(hit.session_id) ?? [];
    const start = Math.max(order.indexOf(mid), 0);
    for (let i = start; i < Math.min(start + 50, order.length); i += 1) {
      const shas = (graph.messageIndex.get(linkMessageKey(hit.session_id, order[i]))?.mentions ?? [])
        .map((mm) => mm.sha)
        .filter((x): x is string => Boolean(x));
      if (shas.length > 0) return shas;
    }
    return [];
  };
  const navigate = useNavigate();
  const { archive } = useArchiveContext();
  const [draft, setDraft] = useState(sp.q ?? '');

  useEffect(() => setDraft(sp.q ?? ''), [sp.q]);

  const q = sp.q ?? '';
  const source = sp.source ?? '';
  const role = sp.role ?? '';
  const kind = sp.kind ?? '';
  const committer = sp.committer ?? '';
  // Strictly registered-only committer options (manifest `[[authors]]`).
  const authors = parseAuthors(archive.catalogs?.toml);
  const page = sp.page ?? 0;
  // Optional scope: restrict the FTS pass to one session (search-within-a-
  // session); reuses the sessions tab's `session` param so opening a session
  // elsewhere and coming back keeps the scope.
  const session = sp.session ?? '';

  const hits = useDbQuery(
    `search:${JSON.stringify({ q, source, role, kind, committer, page, session })}`,
    (db) =>
      searchParts(db, {
        query: q,
        source_kind: source || undefined,
        author: committer || undefined,
        role: role || undefined,
        kind: kind || undefined,
        session_id: session || undefined,
        limit: PAGE_SIZE,
        offset: page * PAGE_SIZE,
      }),
    { enabled: q.trim().length > 0 },
  );

  const submit = (e?: React.FormEvent) => {
    e?.preventDefault();
    navigate({ to: '/r', search: (prev) => ({ ...prev, q: draft, page: 0 }) });
  };

  const setParam = (patch: Record<string, unknown>) => {
    navigate({ to: '/r', search: (prev) => ({ ...prev, ...patch, page: 0 }) });
  };

  const rows = hits.data ?? [];

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-hidden">
      <Panel className="shrink-0">
        <form onSubmit={submit} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-2">
          <div className="min-w-0">
            <GlassInput
              aria-label={t('search.queryAria')}
              placeholder={t('search.placeholder')}
              className="w-full"
              value={draft}
              onValueChange={(v: string) => setDraft(v)}
            />
          </div>
          <Button type="submit" variant="filled">
            {t('search.submit')}
          </Button>
        </form>
        <div className="mt-3 flex flex-wrap items-end gap-2">
          <div className="min-w-[160px] flex-1">
            <label className="atrain-muted mb-1 block text-xs">{t('search.session')}</label>
            <Picker
              aria-label={t('search.sessionAria')}
              items={[
                { value: '', label: t('search.allSessions') },
                ...(archive.catalogs?.sessions ?? [])
                  .map((s) => ({
                    value: s.session_id,
                    label: (s.title ?? s.session_id).slice(0, 48),
                  }))
                  .filter((v, i, a) => a.findIndex((x) => x.value === v.value) === i),
              ]}
              value={session}
              onValueChange={(v) => setParam({ session: v })}
            />
          </div>
          <div className="min-w-[140px] flex-1">
            <label className="atrain-muted mb-1 block text-xs">{t('search.source')}</label>
            <Picker
              aria-label={t('search.sourceAria')}
              items={[
                { value: '', label: t('search.anySource') },
                ...(archive.catalogs?.sessions ?? [])
                  .map((s) => s.source_kind)
                  .filter((v, i, a) => v && a.indexOf(v) === i)
                  .map((v) => ({ value: v, label: v })),
              ]}
              value={source}
              onValueChange={(v) => setParam({ source: v })}
            />
          </div>
          <div className="min-w-[140px] flex-1">
            <label className="atrain-muted mb-1 block text-xs">{t('search.committer')}</label>
            <Picker
              aria-label={t('search.committerAria')}
              items={[
                { value: '', label: t('search.anyCommitter') },
                ...authors.map((a) => ({ value: a.hash, label: authorLabel(a) })),
              ]}
              value={committer}
              onValueChange={(v) => setParam({ committer: v })}
            />
          </div>
          <div className="min-w-[140px] flex-1">
            <label className="atrain-muted mb-1 block text-xs">{t('search.role')}</label>
            <Picker
              aria-label={t('search.roleAria')}
              items={[
                { value: '', label: t('search.anyRole') },
                { value: 'user', label: 'user' },
                { value: 'assistant', label: 'assistant' },
                { value: 'system', label: 'system' },
                { value: 'tool_result', label: 'tool_result' },
              ]}
              value={role}
              onValueChange={(v) => setParam({ role: v })}
            />
          </div>
          <div className="min-w-[140px] flex-1">
            <label className="atrain-muted mb-1 block text-xs">{t('search.kind')}</label>
            <Picker
              aria-label={t('search.kindAria')}
              items={[
                { value: '', label: t('search.anyKind') },
                { value: 'text', label: 'text' },
                { value: 'thinking', label: 'thinking' },
                { value: 'tool_call', label: 'tool_call' },
                { value: 'tool_result', label: 'tool_result' },
                { value: 'image', label: 'image' },
              ]}
              value={kind}
              onValueChange={(v) => setParam({ kind: v })}
            />
          </div>
        </div>
        <p className="atrain-muted mt-2 text-xs">
          <Trans
            i18nKey="search.hint"
            components={{ mono: <code className="atrain-mono" /> }}
          />
        </p>
      </Panel>

      {!q.trim() ? (
        <Panel className="atrain-muted text-sm">
          {t('search.empty')}
        </Panel>
      ) : hits.isLoading ? (
        <Panel className="text-sm">{t('search.searching')}</Panel>
      ) : hits.error ? (
        <ErrorPanel title={t('search.failed')} error={hits.error} />
      ) : rows.length === 0 ? (
        <Panel className="atrain-muted text-sm">
          <Trans
            i18nKey="search.noMatches"
            values={{ q }}
            components={{ mono: <code className="atrain-mono" /> }}
          />
        </Panel>
      ) : (
        <Panel className="flex min-h-0 flex-1 flex-col overflow-hidden p-2">
          <ul className="min-h-0 flex-1 space-y-2 overflow-y-auto">
            {rows.map((h) => {
            const linked = linkedCommitsFor(h);
            return (
              <li
                key={`${h.part_id}`}
                className="rounded-xl border p-3"
                style={{ borderColor: 'var(--atrain-border)' }}
              >
                <div className="flex flex-wrap items-center gap-2 text-xs">
                  <span className="rounded-full bg-emerald-500/15 px-2 py-0.5 text-emerald-700 dark:text-emerald-300">
                    {h.source_kind ?? t('search.unknown')}
                  </span>
                  {h.role ? <span className="atrain-mono">{h.role}</span> : null}
                  {h.kind ? <span className="atrain-muted atrain-mono">{h.kind}</span> : null}
                  {h.tool_name ? (
                    <span className="atrain-mono rounded bg-sky-500/15 px-1.5 py-0.5 text-sky-700 dark:text-sky-300">
                      {h.tool_name}
                    </span>
                  ) : null}
                  <span className="atrain-muted atrain-mono">{formatTimestamp(h.timestamp)}</span>
                  <span className="atrain-muted atrain-mono">{t('search.rank', { score: h.rank.toFixed(2) })}</span>
                </div>
                <p className="mt-1.5 text-sm leading-relaxed whitespace-pre-wrap">
                  <HighlightSnippet text={h.snippet} />
                </p>
                <div className="mt-1.5 flex flex-wrap items-center gap-2 text-xs">
                  {linked.length > 0 ? (
                    <button
                      type="button"
                      className="underline"
                      title={linked.join(' ')}
                      onClick={() =>
                        navigate({
                          to: '/r',
                          search: (prev) => ({
                            ...prev,
                            tab: 'commits',
                            sel: linked.join(','),
                          }),
                        })
                      }
                    >
                      {t('search.viewByCommit', { sha: linked[0]?.slice(0, 7) })}
                      {linked.length > 1 ? ' …' : ''} ↗
                    </button>
                  ) : null}
                  {h.session_title ? (
                    <span className="truncate font-medium">{h.session_title}</span>
                  ) : null}
                  <button
                    type="button"
                    className="underline"
                    onClick={() =>
                      // Functional form: keep repo/ref (and the rest) in the URL.
                      navigate({
                        to: '/r',
                        search: (prev) => ({
                          ...prev,
                          tab: 'sessions',
                          session: h.session_id,
                          // Anchor the right pane on the exact matched message.
                          msg: h.message_id ?? undefined,
                          stab: 'messages',
                        }),
                      })
                    }
                  >
                    {t('search.openInSession', { id: shortId(h.session_id) })}
                  </button>
                </div>
              </li>
            );
            })}
          </ul>
          <div className="flex items-center justify-between gap-2 px-2 py-2">
            <Button
              variant="glass"
              disabled={page <= 0}
              onClick={() => navigate({ to: '/r', search: (prev) => ({ ...prev, page: Math.max(0, page - 1) }) })}
            >
              {t('search.prev')}
            </Button>
            <span className="atrain-muted text-xs">
              {t('search.page', { page: page + 1 })}
              {rows.length === PAGE_SIZE ? '' : t('search.lastPage')}
            </span>
            <Button
              variant="glass"
              disabled={rows.length < PAGE_SIZE}
              onClick={() => navigate({ to: '/r', search: (prev) => ({ ...prev, page: page + 1 }) })}
            >
              {t('search.next')}
            </Button>
          </div>
        </Panel>
      )}
    </div>
  );
}
