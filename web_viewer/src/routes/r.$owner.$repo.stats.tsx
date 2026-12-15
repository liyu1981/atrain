import { createFileRoute } from '@tanstack/react-router';
import { Chart } from '@tanstack/charts/react';
import { useDbQuery } from '~/app/hooks';
import { getStats } from '~/db/queries';
import { formatCompact, formatNumber, formatUsd } from '~/utils/format';
import { useDailyStats, useModelStats, useSourceStats } from '~/components/StatsCharts';
import { Panel } from '~/components/Glass';
import { StatCard } from '~/components/StatCard';
import { ErrorPanel, LoadingPanel } from '~/components/States';

export const Route = createFileRoute('/r/$owner/$repo/stats')({
  validateSearch: (search: Record<string, unknown>): { ref: string } => ({
    ref: typeof search.ref === 'string' && search.ref ? search.ref : 'HEAD',
  }),
  component: Stats,
});

/** Every chart panel draws at this height so the grid rows line up. */
const CHART_HEIGHT = 300;

function Stats() {
  const stats = useDbQuery('stats', getStats);
  const source = useSourceStats(stats.data);
  const model = useModelStats(stats.data);
  const daily = useDailyStats(stats.data);

  if (stats.isLoading) return <LoadingPanel label="Computing stats…" />;
  if (stats.error) return <ErrorPanel error={stats.error} />;
  const s = stats.data!;

  const totalSessions = s.bySource.reduce((n, r) => n + r.sessions, 0);
  const totalCost = s.bySource.reduce((n, r) => n + r.cost, 0);
  const totalTokens = s.byModel.reduce((n, r) => n + r.total_tokens, 0);

  return (
    <div className="flex flex-col gap-3">
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
        <StatCard label="Sessions" value={formatNumber(totalSessions)} />
        <StatCard label="Tokens" value={formatCompact(totalTokens)} />
        <StatCard label="Cost" value={formatUsd(totalCost)} />
        <StatCard label="Sources" value={formatNumber(s.bySource.length)} />
        <StatCard label="Models" value={formatNumber(s.byModel.length)} />
        <StatCard label="Active days" value={formatNumber(s.byDay.length)} />
      </div>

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
              ? `Sessions per model (top ${model.rows.length} of ${s.byModel.length}).`
              : 'Sessions per model.'
          }
          height={CHART_HEIGHT}
          ariaLabel="Sessions by model"
          idPrefix="stats-model"
          definition={model?.definition}
          legend={model?.rows.map((r) => ({ label: r.label, color: r.swatch }))}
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
      </div>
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
  empty: string;
}) {
  return (
    <Panel className="flex min-w-0 flex-col">
      <h2 className="text-base font-semibold">{title}</h2>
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