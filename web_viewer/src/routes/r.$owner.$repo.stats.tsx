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

      <Panel>
        <h2 className="text-base font-semibold">By source</h2>
        <p className="atrain-muted mt-0.5 text-xs">Sessions per source kind.</p>
        {source ? (
          <div className="atrain-chart mt-3">
            <Chart
              definition={source.definition}
              height={Math.max(160, source.rows.length * 34 + 40)}
              ariaLabel="Sessions by source"
              idPrefix="stats-source"
            />
          </div>
        ) : (
          <p className="atrain-muted mt-2 text-sm">No sessions.</p>
        )}
      </Panel>

      <Panel>
        <h2 className="text-base font-semibold">By model</h2>
        <p className="atrain-muted mt-0.5 text-xs">
          Sessions per model{model && s.byModel.length > model.rows.length
            ? ` (top ${model.rows.length} of ${s.byModel.length})`
            : ''}
          .
        </p>
        {model ? (
          <div className="atrain-chart mt-3">
            <Chart
              definition={model.definition}
              height={Math.max(160, model.rows.length * 30 + 40)}
              ariaLabel="Sessions by model"
              idPrefix="stats-model"
            />
          </div>
        ) : (
          <p className="atrain-muted mt-2 text-sm">No model metadata recorded.</p>
        )}
      </Panel>

      <Panel>
        <h2 className="text-base font-semibold">Sessions per day</h2>
        <p className="atrain-muted mt-0.5 text-xs">
          Daily session counts from first message to last ({formatNumber(s.byDay.length)} days).
        </p>
        {daily ? (
          <div className="atrain-chart mt-3">
            <Chart
              definition={daily.definition}
              height={320}
              ariaLabel="Sessions per day"
              idPrefix="stats-day"
            />
          </div>
        ) : (
          <p className="atrain-muted mt-2 text-sm">No sessions.</p>
        )}
      </Panel>
    </div>
  );
}
