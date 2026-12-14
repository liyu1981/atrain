import { createFileRoute, useNavigate } from '@tanstack/react-router';
import { useEffect, useState } from 'react';
import { useDbQuery } from '~/app/hooks';
import { useArchiveContext } from '~/app/context';
import { searchParts } from '~/db/queries';
import { formatTimestamp, shortId } from '~/utils/format';
import { Panel, Button } from '~/components/Glass';
import { SearchField, Select } from 'glisse';
import { HighlightSnippet } from '~/components/HighlightSnippet';
import { ErrorPanel } from '~/components/States';

interface SearchParams {
  ref: string;
  q: string;
  source: string;
  role: string;
  kind: string;
  page: number;
}

const PAGE_SIZE = 25;

export const Route = createFileRoute('/r/$owner/$repo/search')({
  validateSearch: (search: Record<string, unknown>): SearchParams => ({
    ref: typeof search.ref === 'string' && search.ref ? search.ref : 'HEAD',
    q: typeof search.q === 'string' ? search.q : '',
    source: typeof search.source === 'string' ? search.source : '',
    role: typeof search.role === 'string' ? search.role : '',
    kind: typeof search.kind === 'string' ? search.kind : '',
    page: Number.isFinite(Number(search.page)) && Number(search.page) > 0 ? Number(search.page) : 0,
  }),
  component: SearchView,
});

function SearchView() {
  const sp = Route.useSearch();
  const { owner, repo } = Route.useParams();
  const navigate = useNavigate();
  const { archive } = useArchiveContext();
  const [draft, setDraft] = useState(sp.q);

  useEffect(() => setDraft(sp.q), [sp.q]);

  const hits = useDbQuery(
    `search:${JSON.stringify({ q: sp.q, source: sp.source, role: sp.role, kind: sp.kind, page: sp.page })}`,
    (db) =>
      searchParts(db, {
        query: sp.q,
        source_kind: sp.source || undefined,
        role: sp.role || undefined,
        kind: sp.kind || undefined,
        limit: PAGE_SIZE,
        offset: sp.page * PAGE_SIZE,
      }),
    { enabled: sp.q.trim().length > 0 },
  );

  const submit = (e?: React.FormEvent) => {
    e?.preventDefault();
    navigate({
      to: '/r/$owner/$repo/search',
      params: { owner, repo },
      search: (prev) => ({ ...(prev as SearchParams), ref: sp.ref, q: draft, page: 0 }),
    });
  };

  const setParam = (patch: Partial<SearchParams>) => {
    navigate({
      to: '/r/$owner/$repo/search',
      params: { owner, repo },
      search: (prev) => ({ ...(prev as SearchParams), ...patch, page: 0 }),
    });
  };

  const rows = hits.data ?? [];

  return (
    <div className="flex flex-col gap-3">
      <Panel>
        <form onSubmit={submit} className="flex flex-wrap items-center gap-2">
          <div className="min-w-[220px] flex-1">
            <SearchField
              aria-label="Full-text search"
              placeholder='Search parts (FTS5): "parse error", token*, a AND b, * for all'
              value={draft}
              onValueChange={(v) => setDraft(v)}
            />
          </div>
          <Button type="submit" variant="filled">
            Search
          </Button>
        </form>
        <div className="mt-3 flex flex-wrap items-end gap-2">
          <div className="min-w-[140px] flex-1">
            <label className="atrain-muted mb-1 block text-xs">Source</label>
            <Select
              aria-label="Filter source"
              size="sm"
              items={[
                { value: '', label: 'Any source' },
                ...(archive.catalogs?.sessions ?? [])
                  .map((s) => s.source_kind)
                  .filter((v, i, a) => v && a.indexOf(v) === i)
                  .map((v) => ({ value: v, label: v })),
              ]}
              value={sp.source}
              onValueChange={(v) => setParam({ source: v })}
            />
          </div>
          <div className="min-w-[140px] flex-1">
            <label className="atrain-muted mb-1 block text-xs">Role</label>
            <Select
              aria-label="Filter role"
              size="sm"
              items={[
                { value: '', label: 'Any role' },
                { value: 'user', label: 'user' },
                { value: 'assistant', label: 'assistant' },
                { value: 'system', label: 'system' },
                { value: 'tool_result', label: 'tool_result' },
              ]}
              value={sp.role}
              onValueChange={(v) => setParam({ role: v })}
            />
          </div>
          <div className="min-w-[140px] flex-1">
            <label className="atrain-muted mb-1 block text-xs">Part kind</label>
            <Select
              aria-label="Filter part kind"
              size="sm"
              items={[
                { value: '', label: 'Any kind' },
                { value: 'text', label: 'text' },
                { value: 'thinking', label: 'thinking' },
                { value: 'tool_call', label: 'tool_call' },
                { value: 'tool_result', label: 'tool_result' },
                { value: 'image', label: 'image' },
              ]}
              value={sp.kind}
              onValueChange={(v) => setParam({ kind: v })}
            />
          </div>
        </div>
        <p className="atrain-muted mt-2 text-xs">
          Mirrors the CLI <code className="atrain-mono">atrain query search</code>: FTS5 over{' '}
          <code className="atrain-mono">parts_fts</code> (part text + tool names), ranked by bm25.
        </p>
      </Panel>

      {!sp.q.trim() ? (
        <Panel className="atrain-muted text-sm">
          Type a query above to search message parts across the archive.
        </Panel>
      ) : hits.isLoading ? (
        <Panel className="text-sm">Searching…</Panel>
      ) : hits.error ? (
        <ErrorPanel title="Search failed" error={hits.error} />
      ) : rows.length === 0 ? (
        <Panel className="atrain-muted text-sm">
          No matches for <code className="atrain-mono">{sp.q}</code>.
        </Panel>
      ) : (
        <Panel className="p-2">
          <ul className="flex flex-col gap-2">
            {rows.map((h) => (
              <li
                key={`${h.part_id}`}
                className="rounded-xl border p-3"
                style={{ borderColor: 'var(--atrain-border)' }}
              >
                <div className="flex flex-wrap items-center gap-2 text-xs">
                  <span className="rounded-full bg-emerald-500/15 px-2 py-0.5 text-emerald-700 dark:text-emerald-300">
                    {h.source_kind ?? 'unknown'}
                  </span>
                  {h.role ? <span className="atrain-mono">{h.role}</span> : null}
                  {h.kind ? <span className="atrain-muted atrain-mono">{h.kind}</span> : null}
                  {h.tool_name ? (
                    <span className="atrain-mono rounded bg-sky-500/15 px-1.5 py-0.5 text-sky-700 dark:text-sky-300">
                      {h.tool_name}
                    </span>
                  ) : null}
                  <span className="atrain-muted atrain-mono">{formatTimestamp(h.timestamp)}</span>
                  <span className="atrain-muted atrain-mono">rank {h.rank.toFixed(2)}</span>
                </div>
                <p className="mt-1.5 text-sm leading-relaxed whitespace-pre-wrap">
                  <HighlightSnippet text={h.snippet} />
                </p>
                <div className="mt-1.5 flex flex-wrap items-center gap-2 text-xs">
                  {h.session_title ? (
                    <span className="truncate font-medium">{h.session_title}</span>
                  ) : null}
                  <a
                    href={`/r/${owner}/${repo}/sessions/${h.session_id}?ref=${encodeURIComponent(sp.ref)}`}
                    className="underline"
                    onClick={(e) => {
                      e.preventDefault();
                      navigate({
                        to: '/r/$owner/$repo/sessions/$sessionId',
                        params: { owner, repo, sessionId: h.session_id },
                        search: { ref: sp.ref, source: '', project: '', agent: '', provider: '', page: 0, tab: 'messages' },
                      });
                    }}
                  >
                    open session {shortId(h.session_id)} →
                  </a>
                </div>
              </li>
            ))}
          </ul>
          <div className="flex items-center justify-between gap-2 px-2 py-2">
            <Button
              size="sm"
              variant="glass"
              disabled={sp.page <= 0}
              onClick={() =>
                navigate({
                  to: '/r/$owner/$repo/search',
                  params: { owner, repo },
                  search: (prev) => ({ ...(prev as SearchParams), page: Math.max(0, sp.page - 1) }),
                })
              }
            >
              ← Previous
            </Button>
            <span className="atrain-muted text-xs">
              page {sp.page + 1}
              {rows.length === PAGE_SIZE ? '' : ' (last page)'}
            </span>
            <Button
              size="sm"
              variant="glass"
              disabled={rows.length < PAGE_SIZE}
              onClick={() =>
                navigate({
                  to: '/r/$owner/$repo/search',
                  params: { owner, repo },
                  search: (prev) => ({ ...(prev as SearchParams), page: sp.page + 1 }),
                })
              }
            >
              Next →
            </Button>
          </div>
        </Panel>
      )}
    </div>
  );
}
