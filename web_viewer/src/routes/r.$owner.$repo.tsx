import {
  createFileRoute,
  Link,
  Outlet,
  useNavigate,
  useParams,
  useRouterState,
  useSearch,
} from '@tanstack/react-router';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useAtomValue, useSetAtom } from 'jotai';
import { useEffect, useMemo, useState } from 'react';
import { ArchiveContext } from '~/app/context';
import { archiveKey, openLocal, runSync, type ActiveArchive } from '~/app/archive';
import { onlineAtom, syncErrorAtom, syncProgressAtom } from '~/app/atoms';
import { ErrorPanel, LoadingPanel } from '~/components/States';
import { Button, Panel, Progress, Spinner } from '~/components/Glass';
import { formatBytes, shortId } from '~/utils/format';
import type { DownloadRow } from '~/sync/sync';
import { SegmentedControl } from 'glisse';

export const Route = createFileRoute('/r/$owner/$repo')({
  validateSearch: (search: Record<string, unknown>): { ref: string } => ({
    ref: typeof search.ref === 'string' && search.ref ? search.ref : 'HEAD',
  }),
  component: ArchiveLayout,
});

function ArchiveLayout() {
  const { owner, repo } = useParams({ from: '/r/$owner/$repo' });
  const { ref } = useSearch({ from: '/r/$owner/$repo' });
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const online = useAtomValue(onlineAtom);
  const syncError = useAtomValue(syncErrorAtom);
  const setProgress = useSetAtom(syncProgressAtom);
  const setSyncError = useSetAtom(syncErrorAtom);
  const [evictError, setEvictError] = useState<string | null>(null);
  const [evicting, setEvicting] = useState(false);
  const [epoch, setEpoch] = useState(0);
  const repoRef = useMemo(() => ({ owner, repo, ref }), [owner, repo, ref]);
  const key = archiveKey(owner, repo, ref);
  const pathname = useRouterState({ select: (s) => s.location.pathname });

  // Local (OPFS) archive opens fast with no network.
  const localQuery = useQuery({
    queryKey: ['archive-local', key],
    queryFn: () => openLocal(repoRef),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
  });

  const syncMutation = useMutation({
    mutationFn: () => runSync(repoRef, { onProgress: (p) => setProgress(p) }),
    onSuccess: () => {
      setProgress(null);
      setSyncError(null);
      setEpoch((n) => n + 1);
      queryClient.invalidateQueries({ queryKey: ['db', key] });
      queryClient.invalidateQueries({ queryKey: ['local-repos'] });
    },
    onError: (err) => {
      setProgress(null);
      setSyncError(err instanceof Error ? err.message : String(err));
    },
  });

  const syncStarted = useMemo(() => ({ done: false }), [key]);
  useEffect(() => {
    if (syncStarted.done) return;
    if (localQuery.isLoading) return;
    if (!online) return;
    syncStarted.done = true;
    syncMutation.mutate();
  }, [localQuery.isLoading, online, syncMutation, syncStarted]);

  const localArchive: ActiveArchive | null = useMemo(() => {
    const local = localQuery.data;
    if (!local?.db) return null;
    return {
      owner,
      repo,
      ref,
      key,
      store: local.store,
      db: local.db,
      catalogs: local.catalogs,
      offline: true,
      lastSyncAt: local.store.meta.lastSyncAt,
    };
  }, [localQuery.data, owner, repo, ref, key]);

  const syncedArchive = syncMutation.data ?? null;
  const archive = syncedArchive ?? localArchive;
  const syncing = syncMutation.isPending;

  useEffect(() => {
    // Close the local DB handle once a synced DB replaces it.
    const local = localQuery.data;
    if (syncedArchive && local?.db && local.db !== syncedArchive.db) {
      void local.db.close().catch(() => {});
    }
  }, [syncedArchive, localQuery.data]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)) return;
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === '1')
        navigate({ to: '/r/$owner/$repo', params: { owner, repo }, search: { ref } });
      if (e.key === '2')
        navigate({
          to: '/r/$owner/$repo/sessions',
          params: { owner, repo },
          search: { ref, source: '', project: '', agent: '', provider: '', page: 0, tab: 'messages' },
        });
      if (e.key === '3')
        navigate({
          to: '/r/$owner/$repo/search',
          params: { owner, repo },
          search: { ref, q: '', source: '', role: '', kind: '', page: 0 },
        });
      if (e.key === '4')
        navigate({ to: '/r/$owner/$repo/stats', params: { owner, repo }, search: { ref } });
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [navigate, owner, repo, ref]);

  const value = useMemo(
    () =>
      archive
        ? {
            archive,
            epoch,
            syncing,
            resync: () => {
              setSyncError(null);
              syncMutation.mutate();
            },
          }
        : null,
    [archive, epoch, syncing, syncMutation, setSyncError],
  );

  const error = localQuery.error ?? (archive ? null : syncMutation.error);

  if (!archive && (localQuery.isLoading || syncMutation.isPending)) {
    return (
      <Panel>
        <h2 className="font-semibold">
          Opening {owner}/{repo}@{ref}
        </h2>
        <SyncBanner owner={owner} repo={repo} />
      </Panel>
    );
  }
  if (!archive || !value) {
    return (
      <ErrorPanel
        title={`Cannot open ${owner}/${repo}@${ref}`}
        error={
          error ??
          (online
            ? 'No archive data available — check the repository contains an atrain/ folder.'
            : 'You are offline and this archive is not cached in OPFS yet.')
        }
      >
        <Link to="/" className="text-sm underline">
          Back to repo picker
        </Link>
      </ErrorPanel>
    );
  }

  const tabValue = pathname.includes('/sessions')
    ? 'sessions'
    : pathname.includes('/search')
      ? 'search'
      : pathname.includes('/stats')
        ? 'stats'
        : 'dashboard';
  const goTab = (tab: string) => {
    if (tab === 'dashboard')
      navigate({ to: '/r/$owner/$repo', params: { owner, repo }, search: { ref } });
    if (tab === 'sessions')
      navigate({
        to: '/r/$owner/$repo/sessions',
        params: { owner, repo },
        search: { ref, source: '', project: '', agent: '', provider: '', page: 0, tab: 'messages' },
      });
    if (tab === 'search')
      navigate({
        to: '/r/$owner/$repo/search',
        params: { owner, repo },
        search: { ref, q: '', source: '', role: '', kind: '', page: 0 },
      });
    if (tab === 'stats')
      navigate({ to: '/r/$owner/$repo/stats', params: { owner, repo }, search: { ref } });
  };

  return (
    <ArchiveContext.Provider value={value}>
      <div className="flex flex-col gap-3">
        <Panel className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="min-w-0">
              <h1 className="truncate text-lg font-semibold">
                {owner}/{repo}
                <span className="atrain-muted ml-2 text-sm font-normal">@{ref}</span>
              </h1>
              <p className="atrain-muted text-xs">
                {syncedArchive ? 'synced from GitHub' : 'cached in OPFS (offline)'}
                {archive.lastSyncAt
                  ? ` · last sync ${new Date(archive.lastSyncAt).toLocaleString()}`
                  : ''}
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                variant="glass"
                onClick={() => value.resync()}
                loading={syncing}
                disabled={!online}
                title={online ? 'Check GitHub for new shards' : 'Offline — cannot sync'}
              >
                Check for updates
              </Button>
              <Button
                size="sm"
                variant="glass"
                loading={evicting}
                onClick={async () => {
                  setEvicting(true);
                  setEvictError(null);
                  try {
                    const { RepoStore } = await import('~/storage/repoStore');
                    await archive.db.close().catch(() => {});
                    await RepoStore.delete(owner, repo, ref);
                    queryClient.removeQueries({ queryKey: ['archive-local', key] });
                    queryClient.removeQueries({ queryKey: ['db', key] });
                    queryClient.invalidateQueries({ queryKey: ['local-repos'] });
                    navigate({ to: '/' });
                  } catch (err) {
                    setEvictError(err instanceof Error ? err.message : String(err));
                  } finally {
                    setEvicting(false);
                  }
                }}
              >
                Evict cache
              </Button>
            </div>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <SegmentedControl
              aria-label="Archive views"
              value={tabValue}
              onValueChange={goTab}
              // Wide enough for the longest label ("Dashboard") without clipping.
              style={{ '--lg-tab-width': '96px' } as React.CSSProperties}
              items={[
                { value: 'dashboard', label: 'Dashboard' },
                { value: 'sessions', label: 'Sessions' },
                { value: 'search', label: 'Search' },
                { value: 'stats', label: 'Stats' },
              ]}
            />
            {syncing ? (
              <span className="atrain-muted flex items-center gap-2 text-xs">
                <Spinner /> syncing…
              </span>
            ) : null}
          </div>
          {syncing ? <SyncBanner owner={owner} repo={repo} /> : null}
          {syncError && archive ? (
            <p className="text-xs text-amber-600" role="status">
              Last sync failed: {syncError}. Showing the locally cached archive.
            </p>
          ) : null}
          {evictError ? <p className="text-sm text-red-500">Evict failed: {evictError}</p> : null}
        </Panel>
        <Outlet />
      </div>
    </ArchiveContext.Provider>
  );
}

function SyncBanner({ owner, repo }: { owner: string; repo: string }) {
  const progress = useAtomValue(syncProgressAtom);
  const downloads = progress?.downloads ?? [];
  const pct =
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.done / progress.total) * 100))
      : undefined;
  return (
    <div
      className="atrain-glass rounded-xl border p-3 text-sm"
      style={{ borderColor: 'var(--atrain-border)' }}
    >
      <div className="flex items-center justify-between gap-2">
        <span>
          {owner}/{repo}: {progress?.message ?? 'preparing…'}
          {progress?.shardId ? (
            <span className="atrain-muted atrain-mono ml-2 text-xs">{progress.shardId.slice(0, 8)}</span>
          ) : null}
        </span>
        <span className="atrain-muted atrain-mono text-xs">
          {progress
            ? progress.total > 1000 // byte-based phases: show MB instead of counts
              ? `${formatBytes(progress.done)} / ${formatBytes(progress.total)}`
              : `${progress.done}/${progress.total}`
            : ''}
        </span>
      </div>
      <Progress className="mt-2" value={pct} max={100} />
      {downloads.length > 0 ? (
        <div className="atrain-mono mt-3 flex flex-col gap-1.5 text-xs">
          {downloads.map((d) => (
            <DownloadLine key={d.shardId} row={d} />
          ))}
        </div>
      ) : null}
    </div>
  );
}

/** One docker-pull style line: status, shard id, path, bar, byte counts. */
function DownloadLine({ row }: { row: DownloadRow }) {
  const pct =
    row.totalBytes && row.totalBytes > 0
      ? Math.min(100, (row.bytes / row.totalBytes) * 100)
      : undefined;
  return (
    <div className="flex items-center gap-2">
      <span
        className={row.status === 'verifying' ? 'atrain-muted w-16 shrink-0' : 'w-16 shrink-0'}
        style={row.status === 'downloading' ? { color: 'var(--atrain-accent, #2563eb)' } : undefined}
      >
        {row.status === 'verifying' ? 'Verifying' : '↓ Downloading'}
      </span>
      <span className="atrain-muted w-20 shrink-0" title={row.shardId}>
        {shortId(row.shardId)}
      </span>
      <span className="w-40 shrink-0 truncate" title={row.path}>
        {row.path}
      </span>
      <Progress className="min-w-0 flex-1" value={pct} max={100} />
      <span className="atrain-muted w-28 shrink-0 text-right">
        {formatBytes(row.bytes)}
        {row.totalBytes ? ` / ${formatBytes(row.totalBytes)}` : ''}
      </span>
    </div>
  );
}
