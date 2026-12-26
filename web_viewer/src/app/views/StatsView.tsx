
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
import { parseAuthors } from '~/app/authors';
import { formatBytes, formatCompact, formatDate, formatNumber, formatUsd } from '~/utils/format';
import {
  useCommitterStats,
  useDailyStats,
  useModelStats,
  useSourceStats,
  useToolStats,
  type CommitterMetric,
  type ModelMetric,
} from '~/components/StatsCharts';
import { GlassCard } from '@/components/liquid-glass';
import { GlassTabs } from '@/components/liquid-glass';
import { StatCard } from '~/components/StatCard';
import { ErrorPanel, LoadingPanel } from '~/components/States';
import { Trans, useTranslation } from 'react-i18next';


/** Every chart panel draws at this height so the grid rows line up. */
const CHART_HEIGHT = 300;

export function StatsView() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { archive } = useArchiveContext();
  const stats = useDbQuery('stats', getStats);
  const tools = useDbQuery('tools', getToolUsage);
  const overview = useDbQuery('overview', getOverview);
  const shards = useDbQuery('shards', listShards);
  const [modelMetric, setModelMetric] = useState<ModelMetric>('sessions');
  const [committerMetric, setCommitterMetric] = useState<CommitterMetric>('sessions');
  const committerStats = useDbQuery('commit-stats', getCommitStats);
  const committerAuthors = parseAuthors(archive.catalogs?.toml);
  const committers = useCommitterStats(committerStats.data, committerAuthors, committerMetric);
  const source = useSourceStats(stats.data);
  const model = useModelStats(stats.data, modelMetric);
  const tool = useToolStats(tools.data);
  const daily = useDailyStats(stats.data);

  if (stats.isLoading || overview.isLoading) {
    return <LoadingPanel label={t('stats.computing')} />;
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
        <StatCard label={t('stats.labels.sessions')} value={formatNumber(totalSessions)} />
        <StatCard label={t('stats.labels.records')} value={formatCompact(records)} />
        <StatCard label={t('stats.labels.tokens')} value={formatCompact(totalTokens)} />
        <StatCard label={t('stats.labels.cost')} value={formatUsd(totalCost)} />
        <StatCard label={t('stats.labels.sources')} value={formatNumber(s.bySource.length)} />
        <StatCard label={t('stats.labels.models')} value={formatNumber(s.byModel.length)} />
      </div>
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
        <StatCard
          label={t('stats.labels.dateRange')}
          value={
            <span className="text-sm font-medium">
              {formatDate(o.firstStartedAt)} → {formatDate(o.lastStartedAt)}
            </span>
          }
        />
        <StatCard label={t('stats.labels.shards')} value={formatNumber(index.length)} />
        <StatCard
          label={t('stats.labels.uncompressed')}
          value={formatBytes(uncompressed)}
          hint={index.length > 0 ? t('stats.shardsHint', { count: formatNumber(index.length) }) : undefined}
        />
        <StatCard
          label={t('stats.labels.compressed')}
          value={formatBytes(compressed)}
          hint={t('stats.compressedHint', { ratio: ratio.toFixed(1) })}
        />
        <StatCard label={t('stats.labels.activeDays')} value={formatNumber(s.byDay.length)} />
      </div>

      <GlassCard surface="clear" className="p-4">
        <h2 className="text-base font-semibold">{t('stats.tokensSection')}</h2>
        <div className="mt-3 grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5">
          <StatCard label={t('stats.tokens.input')} value={formatCompact(o.inputTokens)} />
          <StatCard label={t('stats.tokens.output')} value={formatCompact(o.outputTokens)} />
          <StatCard label={t('stats.tokens.cacheRead')} value={formatCompact(o.cacheReadTokens)} />
          <StatCard label={t('stats.tokens.cacheWrite')} value={formatCompact(o.cacheWriteTokens)} />
          <StatCard label={t('stats.tokens.total')} value={formatCompact(o.totalTokens)} />
        </div>
        <p className="atrain-muted mt-2 text-xs">
          <Trans
            i18nKey="stats.tokensNote"
            components={{ mono: <code className="atrain-mono" /> }}
          />
        </p>
      </GlassCard>

      {/* Tile grid: one column on phones, two on tablets, three on wide screens. */}
      <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
        <ChartPanel
          title={t('stats.byCommitter')}
          hint={
            committerMetric === 'sessions'
              ? t('stats.committerHintSessions')
              : t('stats.committerHintMessages')
          }
          height={CHART_HEIGHT}
          ariaLabel={
            committerMetric === 'sessions'
              ? t('stats.committerAriaSessions')
              : t('stats.committerAriaMessages')
          }
          idPrefix="stats-committer"
          definition={committers?.definition}
          actions={
            <GlassTabs
              aria-label={t('stats.metricAriaCommitter')}
              value={committerMetric}
              onValueChange={setCommitterMetric}
              size="sm"
              options={[
                { value: 'sessions', label: t('stats.metricSessions') },
                { value: 'messages', label: t('stats.metricMessages') },
              ]}
            />
          }
          empty={
            committerStats.isLoading
              ? t('stats.countingSM')
              : t('stats.noCommitters')
          }
        />
        <ChartPanel
          title={t('stats.bySource')}
          hint={t('stats.sourceHint')}
          height={CHART_HEIGHT}
          ariaLabel={t('stats.sourceAria')}
          idPrefix="stats-source"
          definition={source?.definition}
          empty={t('stats.noSessions')}
        />
        <ChartPanel
          title={t('stats.byModel')}
          hint={
            model && s.byModel.length > model.rows.length
              ? t('stats.modelHintTop', { top: model.rows.length, total: s.byModel.length })
              : t('stats.modelHintAll')
          }
          height={CHART_HEIGHT}
          ariaLabel={t('stats.modelAria')}
          idPrefix="stats-model"
          definition={model?.definition}
          legend={model?.rows.map((r) => ({ label: r.label, color: r.swatch }))}
          actions={
            <GlassTabs
              aria-label={t('stats.metricAriaModel')}
              value={modelMetric}
              onValueChange={setModelMetric}
              size="sm"
              options={[
                { value: 'sessions', label: t('stats.metricSessions') },
                { value: 'messages', label: t('stats.metricMessages') },
                { value: 'cost', label: t('stats.labels.cost') },
              ]}
            />
          }
          empty={t('stats.noModelMeta')}
        />
        <ChartPanel
          title={t('stats.perDay')}
          hint={t('stats.perDayHint', {
            days: formatNumber(s.byDay.length),
            months: daily?.months.length ?? 0,
          })}
          height={CHART_HEIGHT}
          ariaLabel={t('stats.perDayAria')}
          idPrefix="stats-day"
          definition={daily?.definition}
          empty={t('stats.noSessions')}
        />
        <ChartPanel
          title={t('stats.toolUsage')}
          hint={t('stats.toolHint')}
          height={CHART_HEIGHT}
          ariaLabel={t('stats.toolAria')}
          idPrefix="stats-tools"
          definition={tool?.definition}
          empty={tools.isLoading ? t('stats.countingTools') : t('stats.noToolCalls')}
        />
      </div>

      <GlassCard surface="clear" className="p-4">
        <div className="flex items-center justify-between gap-2">
          <h2 className="text-base font-semibold">{t('stats.shardsSection')}</h2>
          <button
            type="button"
            onClick={() =>
              // Functional form: keep repo/ref in the URL.
              navigate({ to: '/r', search: (prev) => ({ ...prev, tab: 'sessions' }) })
            }
            className="text-sm underline"
          >
            {t('stats.browseSessions')}
          </button>
        </div>
        {shards.isLoading ? (
          <p className="atrain-muted mt-2 text-sm">{t('stats.loading')}</p>
        ) : (
          <div className="atrain-scroll mt-3 overflow-x-auto">
            <table className="w-full min-w-[620px] text-left text-sm">
              <thead className="atrain-muted text-xs uppercase">
                <tr>
                  <th className="py-1 pr-3 font-medium">{t('stats.table.shard')}</th>
                  <th className="py-1 pr-3 font-medium">{t('stats.table.sessions')}</th>
                  <th className="py-1 pr-3 font-medium">{t('stats.table.records')}</th>
                  <th className="py-1 pr-3 font-medium">{t('stats.table.size')}</th>
                  <th className="py-1 pr-3 font-medium">{t('stats.table.created')}</th>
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
      </GlassCard>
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
  const { t } = useTranslation();
  return (
    <GlassCard surface="clear" className="flex min-w-0 flex-col p-4">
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
        <ul className="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs" aria-label={t('stats.legendAria', { title })}>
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
    </GlassCard>
  );
}
