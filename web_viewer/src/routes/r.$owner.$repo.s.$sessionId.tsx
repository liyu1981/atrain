import { createFileRoute, Link } from '@tanstack/react-router';
import { useEffect, useState } from 'react';
import { useDbQuery } from '~/app/hooks';
import { useArchiveContext } from '~/app/context';
import { getSession } from '~/db/queries';
import {
  formatDuration,
  formatNumber,
  formatTimestamp,
  formatUsd,
  safeJsonParse,
  shortId,
} from '~/utils/format';
import { Panel, Button } from '~/components/Glass';
import { LoadingPanel, ErrorPanel } from '~/components/States';
import { PartView, type PartData } from '~/components/PartView';

export const Route = createFileRoute('/r/$owner/$repo/s/$sessionId')({
  validateSearch: (search: Record<string, unknown>): { ref: string } => ({
    ref: typeof search.ref === 'string' && search.ref ? search.ref : 'HEAD',
  }),
  component: SessionDetail,
});

function SessionDetail() {
  const { owner, repo, sessionId } = Route.useParams();
  const { ref } = Route.useSearch();
  const { archive } = useArchiveContext();
  const [selected, setSelected] = useState(0);
  const [showEvents, setShowEvents] = useState(false);

  const q = useDbQuery(`session:${sessionId}`, (db) => getSession(db, sessionId));

  const messages = q.data?.messages ?? [];

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)) return;
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === 'j' || e.key === 'ArrowDown') {
        e.preventDefault();
        setSelected((s) => {
          const next = Math.min(messages.length - 1, s + 1);
          document.getElementById(`message-${next}`)?.scrollIntoView({ block: 'nearest' });
          return next;
        });
      } else if (e.key === 'k' || e.key === 'ArrowUp') {
        e.preventDefault();
        setSelected((s) => {
          const prev = Math.max(0, s - 1);
          document.getElementById(`message-${prev}`)?.scrollIntoView({ block: 'nearest' });
          return prev;
        });
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [messages.length]);

  if (q.isLoading) return <LoadingPanel label="Loading session…" />;
  if (q.error) return <ErrorPanel error={q.error} />;
  if (!q.data) {
    return (
      <Panel>
        <p>Session not found in this archive.</p>
        <Link
          to="/r/$owner/$repo/sessions"
          params={{ owner, repo }}
          search={{ ref, source: '', project: '', agent: '', provider: '', page: 0 }}
          className="mt-2 inline-block text-sm underline"
        >
          ← Back to sessions
        </Link>
      </Panel>
    );
  }
  const { session, events } = q.data;
  const tokens = session.tokens_json ? safeJsonParse(session.tokens_json) : null;

  return (
    <div className="flex flex-col gap-3">
      <Panel>
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <h2 className="text-lg font-semibold">
              {session.title || <span className="atrain-muted">(untitled session)</span>}
            </h2>
            <div className="atrain-muted mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
              <span className="rounded-full bg-emerald-500/15 px-2 py-0.5 text-emerald-700 dark:text-emerald-300">
                {session.source_kind}
              </span>
              {session.model_id ? (
                <span className="atrain-mono">
                  {session.model_provider ? `${session.model_provider} / ` : ''}
                  {session.model_id}
                </span>
              ) : null}
              <span>started {formatTimestamp(session.started_at)}</span>
              <span>duration {formatDuration(session.started_at, session.ended_at)}</span>
              <span className="atrain-mono">{formatNumber(session.message_count)} msgs</span>
              <span className="atrain-mono">{formatNumber(session.record_count)} records</span>
              {session.cost_usd ? <span>{formatUsd(Number(session.cost_usd))}</span> : null}
            </div>
            <div className="atrain-muted atrain-mono mt-1 text-[11px] break-all">
              id {session.id} · shard {session.shard_id.slice(0, 8)} · hash{' '}
              {shortId(session.session_hash, 12)}
              {session.cwd ? ` · cwd ${session.cwd}` : ''}
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Link
              to="/r/$owner/$repo/search"
              params={{ owner, repo }}
              search={{ ref, q: '', source: '', role: '', kind: '', page: 0 }}
              className="text-sm underline"
            >
              Search archive
            </Link>
            <Link
              to="/r/$owner/$repo/sessions"
              params={{ owner, repo }}
              search={{ ref, source: '', project: '', agent: '', provider: '', page: 0 }}
              className="text-sm underline"
            >
              ← Sessions
            </Link>
          </div>
        </div>
        {tokens && typeof tokens === 'object' ? (
          <div className="atrain-muted mt-2 flex flex-wrap gap-x-3 text-xs">
            {Object.entries(tokens as Record<string, unknown>).map(([k, v]) => (
              <span key={k} className="atrain-mono">
                {k}: {String(v)}
              </span>
            ))}
          </div>
        ) : null}
      </Panel>

      <Panel>
        <div className="flex items-center justify-between gap-2">
          <h3 className="font-semibold">Timeline</h3>
          <span className="atrain-muted text-xs">j/k move between messages</span>
        </div>
        {messages.length === 0 ? (
          <p className="atrain-muted mt-2 text-sm">No messages in this session.</p>
        ) : (
          <ol className="mt-3 flex flex-col gap-3">
            {messages.map((m, idx) => (
              <li
                key={m.id}
                id={`message-${idx}`}
                className={`rounded-2xl border p-3 transition ${
                  idx === selected ? 'ring-2 ring-emerald-400/70' : ''
                }`}
                style={{ borderColor: 'var(--atrain-border)' }}
                onMouseEnter={() => setSelected(idx)}
              >
                <div className="mb-2 flex flex-wrap items-center gap-2 text-xs">
                  <span
                    className={`rounded-full px-2 py-0.5 font-medium uppercase ${
                      m.role === 'assistant'
                        ? 'bg-sky-500/15 text-sky-700 dark:text-sky-300'
                        : m.role === 'user'
                          ? 'bg-amber-500/15 text-amber-700 dark:text-amber-300'
                          : 'bg-black/10 dark:bg-white/10'
                    }`}
                  >
                    {m.role}
                  </span>
                  <span className="atrain-muted atrain-mono">#{m.seq}</span>
                  <span className="atrain-muted atrain-mono">
                    {formatTimestamp(m.timestamp)}
                  </span>
                  {m.model_id ? <span className="atrain-muted atrain-mono">{m.model_id}</span> : null}
                  {m.duration_ms != null ? (
                    <span className="atrain-muted atrain-mono">
                      {formatDuration(0, m.duration_ms)}
                    </span>
                  ) : null}
                  {m.total_tokens != null ? (
                    <span className="atrain-muted atrain-mono">{formatNumber(m.total_tokens)} tok</span>
                  ) : null}
                  {m.cost_usd ? (
                    <span className="atrain-muted atrain-mono">{formatUsd(Number(m.cost_usd))}</span>
                  ) : null}
                  {m.stop_reason ? (
                    <span className="atrain-muted atrain-mono">{m.stop_reason}</span>
                  ) : null}
                </div>
                {m.parts.length === 0 ? (
                  <p className="atrain-muted text-xs">(no parts recorded)</p>
                ) : (
                  <div className="flex flex-col gap-2">
                    {m.parts.map((p) => (
                      <PartView key={p.id} part={p as PartData} />
                    ))}
                  </div>
                )}
                {m.metadata_json ? (
                  <details className="mt-2 text-xs">
                    <summary className="atrain-muted cursor-pointer">message metadata</summary>
                    <pre className="atrain-mono mt-1 overflow-auto whitespace-pre-wrap">
                      {JSON.stringify(safeJsonParse(m.metadata_json), null, 2)}
                    </pre>
                  </details>
                ) : null}
              </li>
            ))}
          </ol>
        )}
      </Panel>

      <Panel>
        <div className="flex items-center justify-between gap-2">
          <h3 className="font-semibold">Events ({events.length})</h3>
          <Button size="sm" variant="glass" onClick={() => setShowEvents((v) => !v)}>
            {showEvents ? 'Hide events' : 'Show events'}
          </Button>
        </div>
        {showEvents ? (
          events.length === 0 ? (
            <p className="atrain-muted mt-2 text-sm">No session events recorded.</p>
          ) : (
            <ul className="mt-3 flex flex-col gap-2 text-sm">
              {events.map((e) => (
                <li
                  key={e.id}
                  className="rounded-xl border p-2"
                  style={{ borderColor: 'var(--atrain-border)' }}
                >
                  <div className="flex flex-wrap items-center gap-2 text-xs">
                    <span className="atrain-mono font-medium">{e.type}</span>
                    <span className="atrain-muted atrain-mono">seq {e.seq}</span>
                    <span className="atrain-muted atrain-mono">{formatTimestamp(e.timestamp)}</span>
                  </div>
                  <pre className="atrain-mono mt-1 overflow-auto text-xs whitespace-pre-wrap">
                    {JSON.stringify(safeJsonParse(e.data_json), null, 2)}
                  </pre>
                </li>
              ))}
            </ul>
          )
        ) : null}
      </Panel>
    </div>
  );
}
