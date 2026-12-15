// Dashboard tab of the /r viewer.
import { useNavigate } from '@tanstack/react-router';
import { useDbQuery } from '~/app/hooks';
import { useArchiveContext } from '~/app/context';
import { getOverview, listShards } from '~/db/queries';
import { formatBytes, formatCompact, formatDate, formatNumber, formatUsd } from '~/utils/format';
import { Panel } from '~/components/Glass';
import { StatCard } from '~/components/StatCard';
import { LoadingPanel, ErrorPanel } from '~/components/States';

export function DashboardView() {
  const navigate = useNavigate();
  const { archive } = useArchiveContext();
  const overview = useDbQuery('overview', getOverview);
  const shards = useDbQuery('shards', listShards);

  if (overview.isLoading) return <LoadingPanel label="Reading archive overview…" />;
  if (overview.error) return <ErrorPanel error={overview.error} />;
  const o = overview.data!;

  return (
    <div className="flex flex-col gap-4">
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
        <StatCard label="Sessions" value={formatNumber(o.sessionCount)} />
        <StatCard label="Messages" value={formatNumber(o.messageCount)} />
        <StatCard label="Parts" value={formatNumber(o.partCount)} />
        <StatCard label="Shards" value={formatNumber(o.shardCount)} />
        <StatCard
          label="Date range"
          value={
            <span className="text-sm font-medium">
              {formatDate(o.firstStartedAt)} → {formatDate(o.lastStartedAt)}
            </span>
          }
        />
        <StatCard label="Cost" value={formatUsd(o.costUsd)} hint="sum of reported session costs" />
      </div>

      <Panel>
        <h2 className="text-base font-semibold">Tokens</h2>
        <div className="mt-3 grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5">
          <StatCard label="Input" value={formatCompact(o.inputTokens)} />
          <StatCard label="Output" value={formatCompact(o.outputTokens)} />
          <StatCard label="Cache read" value={formatCompact(o.cacheReadTokens)} />
          <StatCard label="Cache write" value={formatCompact(o.cacheWriteTokens)} />
          <StatCard label="Total" value={formatCompact(o.totalTokens)} />
        </div>
        <p className="atrain-muted mt-2 text-xs">
          Totals come from each session's recorded <code className="atrain-mono">tokens_json</code>{' '}
          rollup; sources that don't report usage show no tokens.
        </p>
      </Panel>

      <Panel>
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-base font-semibold">Shards</h2>
          <button
            type="button"
            onClick={() =>
              navigate({
                to: '/r',
                search: {
                  tab: 'sessions',
                  source: '',
                  project: '',
                  agent: '',
                  provider: '',
                  page: 0,
                  stab: 'messages',
                },
              })
            }
            className="text-sm underline"
          >
            Browse sessions →
          </button>
        </div>
        {shards.isLoading ? (
          <p className="atrain-muted mt-2 text-sm">Loading…</p>
        ) : (
          <div className="atrain-scroll mt-3 overflow-x-auto">
            <table className="w-full min-w-[620px] text-left text-sm">
              <thead className="atrain-muted text-xs uppercase">
                <tr>
                  <th className="py-1 pr-3 font-medium">Shard</th>
                  <th className="py-1 pr-3 font-medium">Sessions</th>
                  <th className="py-1 pr-3 font-medium">Records</th>
                  <th className="py-1 pr-3 font-medium">Size</th>
                  <th className="py-1 pr-3 font-medium">Created</th>
                </tr>
              </thead>
              <tbody>
                {(shards.data ?? []).map((s) => (
                  <tr key={s.shard_id} className="border-t" style={{ borderColor: 'var(--atrain-border)' }}>
                    <td className="py-1.5 pr-3">
                      <span className="atrain-mono text-xs">{s.shard_id.slice(0, 8)}</span>
                      <span className="atrain-muted block truncate text-[11px]">{s.path}</span>
                    </td>
                    <td className="atrain-mono py-1.5 pr-3">{s.session_count}</td>
                    <td className="atrain-mono py-1.5 pr-3">{formatNumber(s.record_count)}</td>
                    <td className="atrain-mono py-1.5 pr-3">{formatBytes(s.bytes)}</td>
                    <td className="atrain-mono py-1.5 pr-3 text-xs">{formatDate(s.created_at)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Panel>
    </div>
  );
}