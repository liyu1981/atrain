
import { Chart } from '@tanstack/charts/react';
import { useNavigate } from '@tanstack/react-router';
import { useState, type ReactNode } from 'react';
import { useDbQuery } from '~/app/hooks';
import { useArchiveContext } from '~/app/context';
import {
  getCommitStats,
  getOverview,
  getStats,
  getToolUsage,
  listShards,
} from '~/db/queries';
import { authorLabel, parseAuthors, type AuthorEntry } from '~/app/authors';
import type { CommitterStatRow } from '~/db/queries';
import { formatBytes, formatCompact, formatDate, formatNumber, formatUsd } from '~/utils/format';
import {
  useDailyStats,
  useModelStats,
  useSourceStats,
  useToolStats,
  type ModelMetric,
} from '~/components/StatsCharts';
import { Panel } from '~/components/Glass';
import { SegmentedControl } from 'glisse';
import { StatCard } from '~/components/StatCard';
import { ErrorPanel, LoadingPanel } from '~/components/States';


/** Every chart panel draws at this height so the grid rows line up. */
const CHART_HEIGHT = 300;

/** Registered committers with their sealed session/message counts. */
function CommitterList({
  stats,
  authors,
}: {
  stats: CommitterStatRow[] | undefined;
  authors: AuthorEntry[];
}) {
  if (authors.length === 0) {
    return (
      <p className="atrain-muted mt-2 text-sm">
        No registered committers — run <code className="atrain-mono">atrain setup register</code>.
      </p>
    );
  }
  const byHash = new Map((stats ?? []).map((r) => [r.hash, r]));
  const max = Math.max(1, ...(stats ?? []).map((r) => r.sessions));
  return (
    <ul className="mt-2 flex flex-col gap-1.5">
      {authors.map((a) => {
        const row = byHash.get(a.hash);
        const sessions = row?.sessions ?? 0;
        return (
          <li key={a.hash} className="flex items-center gap-2 text-sm">
            <span className="w-64 shrink-0 truncate" title={authorLabel(a)}>
              {authorLabel(a)}
            </span>
            <span className="atrain-mono w-24 shrink-0 text-right text-xs">
              {formatNumber(sessions)} session(s)
            </span>
            <span className="atrain-mono w-24 shrink-0 text-right text-xs">
              {formatNumber(row?.messages ?? 0)} message(s)
            </span>
            <span className="h-2 flex-1 overflow-hidden rounded-full bg-black/10 dark:bg-white/10">
              <span
                className="block h-full rounded-full bg-emerald-500/70"
                style={{ width: `${(sessions / max) * 100}%` }}
              />
            </span>
          </li>
        );
      })}
    </ul>
  );
}

export function StatsView() {
  const navigate = useNavigate();
  const { archive } = useArchiveContext();
  const stats = useDbQuery('stats', getStats);
  const tools = useDbQuery('tools', getToolUsage);
  const overview = useDbQuery('overview', getOverview);
  const shards = useDbQuery('shards', listShards);
  const [modelMetric, setModelMetric] = useState<ModelMetric>('sessions');
  const committerStats = useDbQuery('commit-stats', getCommitStats);
  const committerAuthors = parseAuthors(archive.catalogs?.toml);
  const source = useSourceStats(stats.data);
  const model = useModelStats(stats.data, modelMetric);
  const tool = useToolStats(tools.data);
  const daily = useDailyStats(stats.data);

  if (stats.isLoading || overview.isLoading) {
    return <LoadingPanel label="Computing stats…" />;
  }
  if (stats.error) return <ErrorPanel error={stats.error} />;
  if (overview.error) return <ErrorPanel error={overview.error} />;
  const s = stats.data!;
  const o = overview.data!;

  const totalSessions = s.bySource.reduce((n, r) => n + r.sessions, 0);
  const totalCost = s.bySource.reduce((n, r) => n + r.cost, 0);
  const totalTokens = s.byModel.reduce((n, r) => n + r.total_tokens, 0);
  // Archive/storage numbers come from the shard index catalog (like the TUI).
  const index = archive.catalogs?.index ?? [];
  const records = index.reduce((n, e) => n + e.record_count, 0);
  const uncompressed = index.reduce((n, e) => n + e.uncompressed_bytes, 0);
  const compressed = index.reduce((n, e) => n + e.bytes, 0);
  const ratio = uncompressed > 0 ? (compressed / uncompressed) * 100 : 0;

  return (
    <div className="flex flex-col gap-3">
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
        <StatCard label="Sessions" value={formatNumber(totalSessions)} />
        <StatCard label="Records" value={formatCompact(records)} />
        <StatCard label="Tokens" value={formatCompact(totalTokens)} />
        <StatCard label="Cost" value={formatUsd(totalCost)} />
        <StatCard label="Sources" value={formatNumber(s.bySource.length)} />
        <StatCard label="Models" value={formatNumber(s.byModel.length)} />
      </div>
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
        <StatCard
          label="Date range"
          value={
            <span className="text-sm font-medium">
              {formatDate(o.firstStartedAt)} → {formatDate(o.lastStartedAt)}
            </span>
          }
        />
        <StatCard label="Shards" value={formatNumber(index.length)} />
        <StatCard
          label="Uncompressed"
          value={formatBytes(uncompressed)}
          hint={index.length > 0 ? `across ${formatNumber(index.length)} shard(s)` : undefined}
        />
        <StatCard
          label="Compressed"
          value={formatBytes(compressed)}
          hint={`${ratio.toFixed(1)}% of uncompressed`}
        />
        <StatCard label="Active days" value={formatNumber(s.byDay.length)} />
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
        <h2 className="text-base font-semibold">By committer</h2>
        <p className="atrain-muted mt-1 text-xs">
          Registered authors only (<code className="atrain-mono">atrain.toml</code>{' '}
          <code className="atrain-mono">[[authors]]</code>); unregistered shard
          hashes are excluded and <code className="atrain-mono">atrain doctor</code>{' '}
          warns about them.
        </p>
        <CommitterList stats={committerStats.data} authors={committerAuthors} />
      </Panel>

      {/* Tile grid: one column on phones, two on tablets, three on wide screens. */}
      <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
        <ChartPanel
          title="By source"
          hint="Sessions per source kind."
          height={CHART_HEIGHT}
          ariaLabel="Sessions by source"
          idPrefix="stats-source"
          definition={source?.definition}
          empty="No sessions."
        />
        <ChartPanel
          title="By model"
          hint={
            model && s.byModel.length > model.rows.length
              ? `Top ${model.rows.length} of ${s.byModel.length} models.`
              : 'Per-model totals.'
          }
          height={CHART_HEIGHT}
          ariaLabel="Sessions by model"
          idPrefix="stats-model"
          definition={model?.definition}
          legend={model?.rows.map((r) => ({ label: r.label, color: r.swatch }))}
          actions={
            <SegmentedControl
              aria-label="Model metric"
              value={modelMetric}
              onValueChange={(v) => setModelMetric(v as ModelMetric)}
              size="sm"
              items={[
                { value: 'sessions', label: 'Sessions' },
                { value: 'messages', label: 'Messages' },
                { value: 'cost', label: 'Cost' },
              ]}
            />
          }
          empty="No model metadata recorded."
        />
        <ChartPanel
          title="Sessions per day"
          hint={`Daily session counts, tinted by month (${formatNumber(s.byDay.length)} days, ${
            daily?.months.length ?? 0
          } months).`}
          height={CHART_HEIGHT}
          ariaLabel="Sessions per day"
          idPrefix="stats-day"
          definition={daily?.definition}
          empty="No sessions."
        />
        <ChartPanel
          title="Tool usage"
          hint="Tool calls per tool (errors in the tooltip)."
          height={CHART_HEIGHT}
          ariaLabel="Tool calls by tool"
          idPrefix="stats-tools"
          definition={tool?.definition}
          empty={tools.isLoading ? 'Counting tool calls…' : 'No tool calls recorded.'}
        />
      </div>

      <Panel>
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-base font-semibold">Shards</h2>
          <button
            type="button"
            onClick={() =>
              // Functional form: keep repo/ref in the URL.
              navigate({ to: '/r', search: (prev) => ({ ...prev, tab: 'sessions' }) })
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
                {(shards.data ?? []).map((sh) => (
                  <tr key={sh.shard_id} className="border-t" style={{ borderColor: 'var(--atrain-border)' }}>
                    <td className="py-1.5 pr-3">
                      <span className="atrain-mono text-xs">{sh.shard_id.slice(0, 8)}</span>
                      <span className="atrain-muted block truncate text-[11px]">{sh.path}</span>
                    </td>
                    <td className="atrain-mono py-1.5 pr-3">{sh.session_count}</td>
                    <td className="atrain-mono py-1.5 pr-3">{formatNumber(sh.record_count)}</td>
                    <td className="atrain-mono py-1.5 pr-3">{formatBytes(sh.bytes)}</td>
                    <td className="atrain-mono py-1.5 pr-3 text-xs">{formatDate(sh.created_at)}</td>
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

function ChartPanel({
  title,
  hint,
  height,
  ariaLabel,
  idPrefix,
  definition,
  legend,
  actions,
  empty,
}: {
  title: string;
  hint: string;
  height: number;
  ariaLabel: string;
  idPrefix: string;
  /** Chart definition from StatsCharts; typed per-row there, erased here. */
  definition: unknown;
  /** Optional label + color list rendered under the chart. */
  legend?: { label: string; color: string }[];
  /** Optional controls rendered next to the title. */
  actions?: ReactNode;
  empty: string;
}) {
  return (
    <Panel className="flex min-w-0 flex-col">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-base font-semibold">{title}</h2>
        {actions}
      </div>
      <p className="atrain-muted mt-0.5 text-xs">{hint}</p>
      {definition ? (
        <div className="atrain-chart mt-3 min-w-0" style={{ height }}>
          <Chart
            definition={definition as React.ComponentProps<typeof Chart>['definition']}
            height={height}
            ariaLabel={ariaLabel}
            idPrefix={idPrefix}
          />
        </div>
      ) : (
        <p className="atrain-muted mt-2 text-sm">{empty}</p>
      )}
      {legend && legend.length > 0 ? (
        <ul className="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs" aria-label={`${title} legend`}>
          {legend.map((item) => (
            <li key={item.label} className="flex min-w-0 items-center gap-1.5">
              <span
                aria-hidden
                className="h-2.5 w-2.5 shrink-0 rounded-sm"
                style={{ background: item.color }}
              />
              <span className="truncate" title={item.label}>
                {item.label}
              </span>
            </li>
          ))}
        </ul>
      ) : null}
    </Panel>
  );
}