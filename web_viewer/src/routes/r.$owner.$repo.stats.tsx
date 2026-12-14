import { createFileRoute } from '@tanstack/react-router';
import { useDbQuery } from '~/app/hooks';
import { getStats } from '~/db/queries';
import { formatCompact, formatNumber, formatUsd } from '~/utils/format';
import { Panel } from '~/components/Glass';
import { BarRow } from '~/components/StatCard';
import { ErrorPanel, LoadingPanel } from '~/components/States';

export const Route = createFileRoute('/r/$owner/$repo/stats')({
  validateSearch: (search: Record<string, unknown>): { ref: string } => ({
    ref: typeof search.ref === 'string' && search.ref ? search.ref : 'HEAD',
  }),
  component: Stats,
});

function Stats() {
  const stats = useDbQuery('stats', getStats);
  if (stats.isLoading) return <LoadingPanel label="Computing stats…" />;
  if (stats.error) return <ErrorPanel error={stats.error} />;
  const s = stats.data!;
  const maxModel = Math.max(1, ...s.byModel.map((m) => m.sessions));
  const maxDay = Math.max(1, ...s.byDay.map((d) => d.sessions));
  const maxSource = Math.max(1, ...s.bySource.map((d) => d.sessions));

  return (
    <div className="flex flex-col gap-3">
      <Panel>
        <h2 className="text-base font-semibold">By source</h2>
        {s.bySource.length === 0 ? (
          <p className="atrain-muted mt-2 text-sm">No sessions.</p>
        ) : (
          <div className="mt-3 flex flex-col gap-2">
            {s.bySource.map((row) => (
              <BarRow
                key={row.source_kind}
                label={<span className="font-medium">{row.source_kind}</span>}
                value={row.sessions}
                max={maxSource}
                right={`${formatNumber(row.sessions)} sessions · ${formatNumber(row.messages)} msgs · ${formatUsd(row.cost)}`}
              />
            ))}
          </div>
        )}
      </Panel>

      <Panel>
        <h2 className="text-base font-semibold">By model</h2>
        {s.byModel.length === 0 ? (
          <p className="atrain-muted mt-2 text-sm">No model metadata recorded.</p>
        ) : (
          <div className="mt-3 flex flex-col gap-2">
            {s.byModel.map((row, i) => (
              <BarRow
                key={`${row.provider ?? ''}-${row.model_id ?? i}`}
                label={
                  <span>
                    {row.model_id ?? <span className="atrain-muted">(unknown model)</span>}
                    {row.provider ? <span className="atrain-muted"> · {row.provider}</span> : null}
                  </span>
                }
                value={row.sessions}
                max={maxModel}
                right={`${formatNumber(row.sessions)} sessions · ${formatCompact(row.total_tokens)} tok · ${formatUsd(row.cost)}`}
              />
            ))}
          </div>
        )}
      </Panel>

      <Panel>
        <h2 className="text-base font-semibold">Sessions per day</h2>
        {s.byDay.length === 0 ? (
          <p className="atrain-muted mt-2 text-sm">No sessions.</p>
        ) : (
          <div className="mt-3 flex flex-col gap-2">
            {s.byDay.map((row) => (
              <BarRow
                key={row.day}
                label={<span className="atrain-mono text-xs">{row.day}</span>}
                value={row.sessions}
                max={maxDay}
                right={`${formatNumber(row.sessions)} sessions · ${formatUsd(row.cost)}`}
              />
            ))}
          </div>
        )}
      </Panel>
    </div>
  );
}
