// Right pane when no session is open yet.
import { createFileRoute, useSearch } from '@tanstack/react-router';
import { useDbQuery } from '~/app/hooks';
import { getOverview } from '~/db/queries';
import { formatNumber, formatTimestamp, formatUsd } from '~/utils/format';
import { Glass } from '~/components/Glass';

export const Route = createFileRoute('/r/$owner/$repo/sessions/')({
  component: SessionViewerEmpty,
});

function SessionViewerEmpty() {
  const search = useSearch({ from: '/r/$owner/$repo/sessions' });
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