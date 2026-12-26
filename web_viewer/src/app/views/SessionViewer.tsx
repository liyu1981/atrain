// Sessions tab: session list on the left, session content on the right.
// The open session comes from the `session` search param (absent = "pick one").
import { useNavigate, useSearch } from '@tanstack/react-router';
import { useEffect, useMemo, useState } from 'react';
import { useDbQuery } from '~/app/hooks';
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
import { GlassButton, GlassCard, GlassTabs } from '@/components/liquid-glass';
import { GlassInput } from '@/components/liquid-glass/glass-input';
import { countOccurrences } from '~/components/Highlight';
import { LoadingPanel, ErrorPanel } from '~/components/States';
import { SessionListPane } from '~/components/SessionList';
import { PartView, type PartData } from '~/components/PartView';
import { Lightbox } from '~/components/Lightbox';
import { Trans, useTranslation } from 'react-i18next';
import type { TFunction } from 'i18next';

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
  const { t } = useTranslation();
  const search = useSearch({ from: '/r' });
  const overview = useDbQuery('overview', getOverview);

  return (
    <GlassCard surface="clear" className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2 p-6 text-center">
      <h2 className="text-lg font-semibold">{t('session.pickTitle')}</h2>
      <p className="atrain-muted max-w-md text-sm">
        <Trans
          i18nKey="session.pickHint"
          components={{ kbd: <span className="atrain-mono" /> }}
        />
      </p>
      {overview.data ? (
        <p className="atrain-muted atrain-mono mt-2 text-xs">
          {t('session.sessionsStat', { count: overview.data.sessionCount })} ·{' '}
          {t('session.messagesStat', { count: overview.data.messageCount })} ·{' '}
          {formatUsd(overview.data.costUsd)} · {t('session.refLabel', { ref: search.ref })}
        </p>
      ) : null}
      {overview.data?.lastStartedAt ? (
        <p className="atrain-muted text-xs">
          {t('session.lastActivity', { date: formatTimestamp(overview.data.lastStartedAt) })}
        </p>
      ) : null}
    </GlassCard>
  );
}

/** Selected message index per session, so switching tabs and back restores
 *  the exact view (the open session itself lives in the URL). */
const messageSelBySession = new Map<string, number>();

/** Tab labels per session tab (translated at the call site). */
const TAB_KEYS: Record<SessionTab, string> = {
  messages: 'session.tabMessages',
  events: 'session.tabEvents',
  meta: 'session.tabMeta',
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
  const { t } = useTranslation();
  const [copied, setCopied] = useState(false);
  return (
    <GlassButton
      size="sm"
      material="clear"
      title={copied ? t('session.copied') : t('session.copyText')}
      aria-label={copied ? t('session.copied') : t('session.copyText')}
      className="atrain-muted shrink-0"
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
    </GlassButton>
  );
}

/** One-line preview of a message for the message list. */
function messagePreview(
  m: MessageRow & { parts: PartRecordRow[] },
  t: TFunction,
): string {
  for (const p of m.parts) {
    if (p.kind === 'tool_call' && p.tool_name) return `→ ${p.tool_name}`;
    if (p.text) {
      const flat = p.text.replace(/\s+/g, ' ').trim();
      if (flat) return flat.length > 120 ? `${flat.slice(0, 120)}…` : flat;
    }
  }
  return m.parts.length
    ? t('session.parts', { count: m.parts.length })
    : t('session.noParts');
}

/** Right pane of the session viewer: tabbed header (messages / events / meta). */
function SessionDetail({ sessionId }: { sessionId: string }) {
  const { t } = useTranslation();
  const search = useSearch({ from: '/r' });
  const stab = search.stab ?? 'messages';
  const msgAnchor = search.msg;
  const navigate = useNavigate();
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

  if (q.isLoading) return <LoadingPanel label={t('session.loading')} />;
  if (q.error) return <ErrorPanel error={q.error} />;
  if (!q.data) {
    return (
      <GlassCard surface="clear" className="min-h-0 flex-1 p-4">
        <p>{t('session.notFound')}</p>
        <GlassButton
          size="sm"
          material="clear"
          className="mt-2 self-start"
          onClick={() => navigate({ to: '/r', search: (prev) => ({ ...prev, session: undefined }) })}
        >
          {t('session.back')}
        </GlassButton>
      </GlassCard>
    );
  }

  const { session, events } = q.data;
  const message = messages[selected] ?? null;
  const findHits = message ? countOccurrences(messageText(message), find) : 0;

  return (
    <GlassCard
      surface="clear"
      data-pane="content"
      className="flex min-h-0 flex-1 flex-col overflow-hidden p-0"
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
            <span className="atrain-mono">{t('session.msgs', { count: session.message_count })}</span>
            {session.cost_usd ? (
              <span className="atrain-mono">{formatUsd(Number(session.cost_usd))}</span>
            ) : null}
          </div>
        </div>
        <GlassButton
          size="sm"
          material="clear"
          className="shrink-0"
          onClick={() => window.dispatchEvent(new CustomEvent('atrain:open-search', { detail: { sessionId: session.id } }))}
        >
          {t('session.searchInSession')}
        </GlassButton>
      </div>

      <div
        className="shrink-0 border-b px-2 py-1"
        style={{ borderColor: 'var(--atrain-border)' }}
      >
        <GlassTabs
          aria-label={t('session.viewsAria')}
          size="sm"
          value={stab}
          onValueChange={(v) => setTab(v as SessionTab)}
          options={(Object.keys(TAB_KEYS) as SessionTab[]).map((key) => ({
            value: key,
            label:
              key === 'events'
                ? `${t(TAB_KEYS[key])} (${events.length})`
                : t(TAB_KEYS[key]),
          }))}
        />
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
              {t('session.messagesHeader', { count: messages.length })}
            </div>
            <div className="atrain-pane-scroll atrain-scroll flex flex-col gap-1 px-1 pb-1">
              {messages.length === 0 ? (
                <p className="atrain-muted p-2 text-sm">{t('session.noMessages')}</p>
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
                          {formatNumber(m.total_tokens)} {t('session.tok', { count: m.total_tokens })}
                        </span>
                      ) : null}
                    </div>
                    <div className="atrain-muted mt-0.5 line-clamp-2 text-xs">
                      {messagePreview(m, t)}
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
                <p className="atrain-muted text-sm">{t('session.selectMessage')}</p>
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
                        {formatNumber(message.total_tokens)} {t('session.tok', { count: message.total_tokens })}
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
                      <GlassInput
                        size="sm"
                        className="w-40"
                        value={find}
                        onValueChange={(v: string) => setFind(v)}
                        placeholder={t('session.find')}
                        aria-label={t('session.find')}
                        start={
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
                        }
                      />
                      {find.trim() ? (
                        <span className="atrain-mono atrain-muted">
                          {t('session.hits', { count: findHits })}
                        </span>
                      ) : null}
                    </label>
                    <CopyButton getText={() => messageText(message)} />
                  </div>
                  {message.parts.length === 0 ? (
                    <p className="atrain-muted text-xs">{t('session.noPartsRecorded')}</p>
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
                      <summary className="atrain-muted cursor-pointer">{t('session.metadata')}</summary>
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
            <p className="atrain-muted text-sm">{t('session.noEvents')}</p>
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
                    <span className="atrain-muted atrain-mono">{t('session.seq', { n: e.seq })}</span>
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
            <dt>{t('session.meta.shard')}</dt>
            <dd>{session.shard_id.slice(0, 8)}</dd>
            <dt>{t('session.meta.hash')}</dt>
            <dd>{shortId(session.session_hash, 12)}</dd>
            <dt>{t('session.meta.title')}</dt>
            <dd className="break-all">{session.title ?? '—'}</dd>
            <dt>cwd</dt>
            <dd className="break-all">{session.cwd ?? '—'}</dd>
            <dt>agent</dt>
            <dd>{session.agent ?? '—'}</dd>
            <dt>{t('session.meta.project')}</dt>
            <dd>{session.project_id ?? '—'}</dd>
            <dt>{t('session.meta.source')}</dt>
            <dd>{session.source_kind}</dd>
            <dt>{t('session.meta.model')}</dt>
            <dd>
              {session.model_provider ? `${session.model_provider} / ` : ''}
              {session.model_id ?? '—'}
            </dd>
            <dt>{t('session.meta.started')}</dt>
            <dd>{formatTimestamp(session.started_at)}</dd>
            <dt>{t('session.meta.ended')}</dt>
            <dd>{session.ended_at ? formatTimestamp(session.ended_at) : '—'}</dd>
            <dt>{t('session.meta.duration')}</dt>
            <dd>{formatDuration(session.started_at, session.ended_at)}</dd>
            <dt>{t('session.meta.messages')}</dt>
            <dd>{formatNumber(session.message_count)}</dd>
            <dt>{t('session.meta.records')}</dt>
            <dd>{formatNumber(session.record_count)}</dd>
            <dt>{t('session.meta.cost')}</dt>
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
    </GlassCard>
  );
}
