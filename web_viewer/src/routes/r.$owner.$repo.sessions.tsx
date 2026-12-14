// Session viewer: session list on the left, session content on the right.
import { createFileRoute, Outlet } from '@tanstack/react-router';
import { parseSessionSearch } from '~/app/sessionSearch';
import { SessionListPane } from '~/components/SessionList';

export const Route = createFileRoute('/r/$owner/$repo/sessions')({
  validateSearch: parseSessionSearch,
  component: SessionViewer,
});

function SessionViewer() {
  return (
    <div className="atrain-split">
      <SessionListPane />
      <div className="atrain-pane min-h-0">
        <Outlet />
      </div>
    </div>
  );
}