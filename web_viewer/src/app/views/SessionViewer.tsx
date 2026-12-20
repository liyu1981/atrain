// Sessions tab: session list on the left, session content on the right.
// The open session comes from the `session` search param (absent = "pick one").
import { useNavigate, useSearch } from '@tanstack/react-router';
import { useEffect, useMemo, useState } from 'react';
import { useDbQuery } from '~/app/hooks';
import { useArchiveContext } from '~/app/context';
import { getSession, getOverview, type MessageRow, type PartRecordRow } from '~/db/queries';
import type { SessionTab } from '~/app/sessionSearch';
import {
  formatDuration,
  formatNumber,
  formatTimestamp,
  formatUsd,
  safeJsonParse,
  shortId,
} from '~/utils/format';
import { Button, Glass } from '~/components/Glass';
import { countOccurrences } from '~/components/Highlight';
import { LoadingPanel, ErrorPanel } from '~/components/States';
import { SessionListPane } from '~/components/SessionList';
import { PartView, type PartData } from '~/components/PartView';
import { Lightbox } from '~/components/Lightbox';

export function SessionViewer() {
  const search = useSearch({ from: '/r' });
  return (
    <div className="atrain-split">
      <SessionListPane selectedId={search.session} />
      <div className="atrain-pane min-h-0">
        {search.session ? <SessionDetail sessionId={search.session} /> : <SessionViewerEmpty />}
      </div>
    </div>
  );
}

/** Right pane when no session is open yet. */
function SessionViewerEmpty() {
  const search = useSearch({ from: '/r' });
  const overview = useDbQuery('overview', getOverview);

  return (
    <Glass className="atrain-panel atrain-glass flex min-h-0 flex-1 flex-col items-center justify-center gap-2 p-6 text-center">
      <h2 className="text-lg font-semibold">Pick a session</h2>
      <p className="atrain-muted max-w-md text-sm">
        Select a session in the left panel to read its messages. Press <span className="atrain-mono">j</span>{' '}
        / <span className="atrain-mono">k</span> to move through the list,{' '}
        <span className="atrain-mono">Enter</span> to open.
      </p>
      {overview.data ? (
        <p className="atrain-muted atrain-mono mt-2 text-xs">
          {formatNumber(overview.data.sessionCount)} sessions ·{' '}
          {formatNumber(overview.data.messageCount)} messages · {formatUsd(overview.data.costUsd)} · ref{' '}
          {search.ref}
        </p>
      ) : null}
      {overview.data?.lastStartedAt ? (
        <p className="atrain-muted text-xs">
          last activity {formatTimestamp(overview.data.lastStartedAt)}
        </p>
      ) : null}
    </Glass>
  );
}

/** Selected message index per session, so switching tabs and back restores
 *  the exact view (the open session itself lives in the URL). */
const messageSelBySession = new Map<string, number>();

const TAB_LABEL: Record<SessionTab, string> = {
  messages: 'Messages',
  events: 'Events',
  meta: 'Session',
};

/** Full text of a message (all parts), for the copy-to-clipboard button. */
function messageText(m: MessageRow & { parts: PartRecordRow[] }): string {
  const lines: string[] = [];
  for (const p of m.parts) {
    if (p.kind === 'tool_call') {
      const args = p.tool_args_json ? ` ${p.tool_args_json}` : '';
      lines.push(`→ ${p.tool_name ?? 'tool'}${args}`);
    } else if (p.text) {
      lines.push(p.text);
    }
  }
  return lines.join('\n\n');
}

/** Small icon copy-to-clipboard button with brief "Copied" feedback. */
function CopyButton({ getText }: { getText: () => string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      title={copied ? 'Copied' : 'Copy message text'}
      aria-label={copied ? 'Copied' : 'Copy message text'}
      className="atrain-muted shrink-0 transition hover:opacity-80"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(getText());
          setCopied(true);
          setTimeout(() => setCopied(false), 1500);
        } catch {
          /* clipboard unavailable (e.g. insecure context) — ignore */
        }
      }}
    >
      {copied ? (
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth={2.5}
          strokeLinecap="round"
          strokeLinejoin="round"
          className="size-3.5 text-emerald-600 dark:text-emerald-400"
          aria-hidden
        >
          <path d="M20 6 9 17l-5-5" />
        </svg>
      ) : (
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth={2}
          strokeLinecap="round"
          strokeLinejoin="round"
          className="size-3.5"
          aria-hidden
        >
          <rect width="13" height="13" x="9" y="9" rx="2" />
          <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
        </svg>
      )}
    </button>
  );
}

/** One-line preview of a message for the message list. */
function messagePreview(m: MessageRow & { parts: PartRecordRow[] }): string {
  for (const p of m.parts) {
    if (p.kind === 'tool_call' && p.tool_name) return `→ ${p.tool_name}`;
    if (p.text) {
      const flat = p.text.replace(/\s+/g, ' ').trim();
      if (flat) return flat.length > 120 ? `${flat.slice(0, 120)}…` : flat;
    }
  }
  return m.parts.length ? `${m.parts.length} part(s)` : '(no parts)';
}

/** Right pane of the session viewer: tabbed header (messages / events / meta). */
function SessionDetail({ sessionId }: { sessionId: string }) {
  const search = useSearch({ from: '/r' });
  const stab = search.stab ?? 'messages';
  const msgAnchor = search.msg;
  const navigate = useNavigate();
  const { archive } = useArchiveContext();
  const [selected, setSelected] = useState(() => messageSelBySession.get(sessionId) ?? 0);
  const [openMediaId, setOpenMediaId] = useState<string | null>(null);
  // In-message find box: highlights matches inside the open message's parts.
  const [find, setFind] = useState('');

  const q = useDbQuery(`session:${sessionId}`, (db) => getSession(db, sessionId));
  const messages = useMemo(() => q.data?.messages ?? [], [q.data]);

  // Per-session selection survives tab switches; scroll to it on (re)mount.
  useEffect(() => {
    const idx = messageSelBySession.get(sessionId) ?? 0;
    setSelected(idx);
    document.getElementById(`message-row-${idx}`)?.scrollIntoView({ block: 'nearest' });
  }, [sessionId]);
  useEffect(() => {
    messageSelBySession.set(sessionId, selected);
  }, [sessionId, selected]);

  // A search-result deep link (?msg=<message id>): select and scroll to the
  // exact matched message once the messages are loaded.
  useEffect(() => {
    if (!msgAnchor || messages.length === 0) return;
    const idx = messages.findIndex((m) => m.id === msgAnchor);
    if (idx < 0) return;
    setSelected(idx);
    const t = window.setTimeout(() => {
      document.getElementById(`message-row-${idx}`)?.scrollIntoView({ block: 'center' });
    }, 50);
    return () => window.clearTimeout(t);
  }, [msgAnchor, messages]);

  const setTab = (tab: SessionTab) =>
    navigate({ to: '/r', search: (prev) => ({ ...prev, stab: tab }) });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)) return;
      // The session list pane owns j/k while it has focus.
      if (target?.closest('[data-pane="sessions"]')) return;
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (stab !== 'messages') return;
      const step = (dir: 1 | -1) => {
        setSelected((s) => {
          const next = Math.max(0, Math.min(messages.length - 1, s + dir));
          document.getElementById(`message-row-${next}`)?.scrollIntoView({ block: 'nearest' });
          return next;
        });
      };
      if (e.key === 'j' || e.key === 'ArrowDown') {
        e.preventDefault();
        step(1);
      } else if (e.key === 'k' || e.key === 'ArrowUp') {
        e.preventDefault();
        step(-1);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [messages.length, stab]);

  if (q.isLoading) return <LoadingPanel label="Loading session…" />;
  if (q.error) return <ErrorPanel error={q.error} />;
  if (!q.data) {
    return (
      <Glass className="atrain-panel atrain-glass min-h-0 flex-1 p-4">
        <p>Session not found in this archive.</p>
        <button
          type="button"
          onClick={() => navigate({ to: '/r', search: (prev) => ({ ...prev, session: undefined }) })}
          className="mt-2 inline-block text-sm underline"
        >
          ← Back to sessions
        </button>
      </Glass>
    );
  }

  const { session, events } = q.data;
  const message = messages[selected] ?? null;
  const findHits = message ? countOccurrences(messageText(message), find) : 0;

  return (
    <Glass
      data-pane="content"
      className="atrain-panel atrain-glass flex min-h-0 flex-1 flex-col overflow-hidden p-0"
    >
      {/* Session header + tab strip */}
      <div
        className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b px-3 py-2"
        style={{ borderColor: 'var(--atrain-border)' }}
      >
        <div className="min-w-0">
          <h2 className="truncate text-base font-semibold">
            {session.title || (
              <span className="atrain-muted">{formatTimestamp(session.started_at)}</span>
            )}
          </h2>
          <div className="atrain-muted mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px]">
            <span className="rounded-full bg-emerald-500/15 px-1.5 py-0.5 text-emerald-700 dark:text-emerald-300">
              {session.source_kind}
            </span>
            {session.model_id ? (
              <span className="atrain-mono">
                {session.model_provider ? `${session.model_provider} / ` : ''}
                {session.model_id}
              </span>
            ) : null}
            <span className="atrain-mono">{formatTimestamp(session.started_at)}</span>
            <span className="atrain-mono">
              {formatDuration(session.started_at, session.ended_at)}
            </span>
            <span className="atrain-mono">{formatNumber(session.message_count)} msgs</span>
            {session.cost_usd ? (
              <span className="atrain-mono">{formatUsd(Number(session.cost_usd))}</span>
            ) : null}
          </div>
        </div>
        <button
          type="button"
          onClick={() => window.dispatchEvent(new CustomEvent('atrain:open-search', { detail: { sessionId: session.id } }))}
          className="shrink-0 text-xs underline"
        >
          Search in this session
        </button>
      </div>

      <div
        className="flex shrink-0 items-center gap-1 border-b px-2 py-1"
        style={{ borderColor: 'var(--atrain-border)' }}
        role="tablist"
        aria-label="Session views"
      >
        {(Object.keys(TAB_LABEL) as SessionTab[]).map((t) => (
          <button
            key={t}
            type="button"
            role="tab"
            aria-selected={stab === t}
            onClick={() => setTab(t)}
            className={`rounded-full px-3 py-1 text-xs transition ${
              stab === t ? 'bg-emerald-500/20 font-medium' : 'atrain-muted hover:opacity-80'
            }`}
          >
            {TAB_LABEL[t]}
            {t === 'events' ? ` (${events.length})` : ''}
          </button>
        ))}
      </div>

      {/* Tab content */}
      {stab === 'messages' ? (
        <div className="atrain-inner-split min-h-0 p-3">
          <div
            data-pane="messages"
            className="atrain-pane min-h-0 rounded-xl border"
            style={{ borderColor: 'var(--atrain-border)' }}
          >
            <div className="atrain-muted shrink-0 px-2 py-1 text-[10px]">
              {formatNumber(messages.length)} messages · j/k move
            </div>
            <div className="atrain-pane-scroll atrain-scroll flex flex-col gap-1 px-1 pb-1">
              {messages.length === 0 ? (
                <p className="atrain-muted p-2 text-sm">No messages in this session.</p>
              ) : (
                messages.map((m, idx) => (
                  <button
                    key={m.id}
                    type="button"
                    id={`message-row-${idx}`}
                    onClick={() => setSelected(idx)}
                    className="rounded-lg border px-2 py-1.5 text-left transition"
                    style={{
                      borderColor:
                        idx === selected ? 'rgba(16,185,129,0.6)' : 'var(--atrain-border)',
                      background: idx === selected ? 'rgba(16,185,129,0.12)' : undefined,
                    }}
                  >
                    <div className="flex items-center gap-2 text-[11px]">
                      <span
                        className={`rounded-full px-1.5 py-0.5 font-medium uppercase ${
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
                      {m.total_tokens != null ? (
                        <span className="atrain-muted atrain-mono">
                          {formatNumber(m.total_tokens)} tok
                        </span>
                      ) : null}
                    </div>
                    <div className="atrain-muted mt-0.5 line-clamp-2 text-xs">
                      {messagePreview(m)}
                    </div>
                  </button>
                ))
              )}
            </div>
          </div>

          <div
            className="atrain-pane min-h-0 rounded-xl border"
            style={{ borderColor: 'var(--atrain-border)' }}
          >
            <div className="atrain-pane-scroll atrain-scroll flex flex-col gap-2 p-3">
              {!message ? (
                <p className="atrain-muted text-sm">Select a message.</p>
              ) : (
                <>
                  <div className="flex flex-wrap items-center gap-2 text-xs">
                    <span className="font-medium uppercase">{message.role}</span>
                    <span className="atrain-muted atrain-mono">#{message.seq}</span>
                    <span className="atrain-muted atrain-mono">
                      {formatTimestamp(message.timestamp)}
                    </span>
                    {message.model_id ? (
                      <span className="atrain-muted atrain-mono">{message.model_id}</span>
                    ) : null}
                    {message.duration_ms != null ? (
                      <span className="atrain-muted atrain-mono">
                        {formatDuration(0, message.duration_ms)}
                      </span>
                    ) : null}
                    {message.total_tokens != null ? (
                      <span className="atrain-muted atrain-mono">
                        {formatNumber(message.total_tokens)} tok
                      </span>
                    ) : null}
                    {message.cost_usd ? (
                      <span className="atrain-muted atrain-mono">
                        {formatUsd(Number(message.cost_usd))}
                      </span>
                    ) : null}
                    {message.stop_reason ? (
                      <span className="atrain-muted atrain-mono">{message.stop_reason}</span>
                    ) : null}
                    <label className="flex items-center gap-1.5">
                      <svg
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        strokeWidth={2}
                        strokeLinecap="round"
                        strokeLinejoin="round"
                        className="atrain-muted size-3.5 shrink-0"
                        aria-hidden
                      >
                        <circle cx="11" cy="11" r="8" />
                        <path d="m21 21-4.3-4.3" />
                      </svg>
                      <input
                        value={find}
                        onChange={(e) => setFind(e.target.value)}
                        placeholder="Find in message"
                        aria-label="Find in message"
                        className="w-40 rounded-lg border bg-transparent px-2 py-1 text-xs outline-none focus:border-emerald-500/60"
                        style={{ borderColor: 'var(--atrain-border)' }}
                      />
                      {find.trim() ? (
                        <span className="atrain-mono atrain-muted">
                          {findHits} hit{findHits === 1 ? '' : 's'}
                        </span>
                      ) : null}
                    </label>
                    <CopyButton getText={() => messageText(message)} />
                  </div>
                  {message.parts.length === 0 ? (
                    <p className="atrain-muted text-xs">(no parts recorded)</p>
                  ) : (
                    <div className="flex flex-col gap-2">
                      {message.parts.map((p) => (
                        <PartView
                          key={p.id}
                          part={p as PartData}
                          highlight={find}
                          onOpenMedia={setOpenMediaId}
                        />
                      ))}
                    </div>
                  )}
                  {message.metadata_json ? (
                    <details className="text-xs">
                      <summary className="atrain-muted cursor-pointer">message metadata</summary>
                      <pre className="atrain-mono mt-1 overflow-auto whitespace-pre-wrap">
                        {JSON.stringify(safeJsonParse(message.metadata_json), null, 2)}
                      </pre>
                    </details>
                  ) : null}
                </>
              )}
            </div>
          </div>
        </div>
      ) : stab === 'events' ? (
        <div className="atrain-pane-scroll atrain-scroll min-h-0 flex-1 p-3">
          {events.length === 0 ? (
            <p className="atrain-muted text-sm">No session events recorded.</p>
          ) : (
            <ul className="flex flex-col gap-2 text-sm">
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
          )}
        </div>
      ) : (
        <div className="atrain-pane-scroll atrain-scroll min-h-0 flex-1 p-3">
          <dl className="atrain-muted atrain-mono grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-xs">
            <dt>id</dt>
            <dd className="break-all">{session.id}</dd>
            <dt>shard</dt>
            <dd>{session.shard_id.slice(0, 8)}</dd>
            <dt>hash</dt>
            <dd>{shortId(session.session_hash, 12)}</dd>
            <dt>title</dt>
            <dd className="break-all">{session.title ?? '—'}</dd>
            <dt>cwd</dt>
            <dd className="break-all">{session.cwd ?? '—'}</dd>
            <dt>agent</dt>
            <dd>{session.agent ?? '—'}</dd>
            <dt>project</dt>
            <dd>{session.project_id ?? '—'}</dd>
            <dt>source</dt>
            <dd>{session.source_kind}</dd>
            <dt>model</dt>
            <dd>
              {session.model_provider ? `${session.model_provider} / ` : ''}
              {session.model_id ?? '—'}
            </dd>
            <dt>started</dt>
            <dd>{formatTimestamp(session.started_at)}</dd>
            <dt>ended</dt>
            <dd>{session.ended_at ? formatTimestamp(session.ended_at) : '—'}</dd>
            <dt>duration</dt>
            <dd>{formatDuration(session.started_at, session.ended_at)}</dd>
            <dt>messages</dt>
            <dd>{formatNumber(session.message_count)}</dd>
            <dt>records</dt>
            <dd>{formatNumber(session.record_count)}</dd>
            <dt>cost</dt>
            <dd>{session.cost_usd ? formatUsd(Number(session.cost_usd)) : '—'}</dd>
            {session.tokens_json
              ? Object.entries(safeJsonParse(session.tokens_json) as Record<string, unknown>).map(
                  ([k, v]) => (
                    <div key={k} className="contents">
                      <dt>{k}</dt>
                      <dd>{String(v)}</dd>
                    </div>
                  ),
                )
              : null}
          </dl>
        </div>
      )}
      {openMediaId ? (
        <Lightbox mediaId={openMediaId} onClose={() => setOpenMediaId(null)} />
      ) : null}
    </Glass>
  );
}
