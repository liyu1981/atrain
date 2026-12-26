// The one and only archive URL: /r?repo=<owner/repo or GitHub URL>&ref=<hash>
// Everything else (tab, open session, filters, paging) rides along as query
// params, so any view is a single shareable link.
import { createFileRoute, Link, useNavigate } from '@tanstack/react-router';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useAtom, useAtomValue, useSetAtom } from 'jotai';
import { useEffect, useMemo, useRef, useState } from 'react';
import { ArchiveContext } from '~/app/context';
import { registerAtrainWebMcp } from '~/app/webmcp';
import { archiveKey, openLocal, runSync, type ActiveArchive } from '~/app/archive';
import {
  branchInputAtom,
  customBranchAtom,
  homeNoticeAtom,
  onlineAtom,
  repoInputAtom,
  repoRefAtom,
  syncErrorAtom,
  syncProgressAtom,
} from '~/app/atoms';
import { parseRSearch, type ArchiveTab } from '~/app/rSearch';
import {
  DEFAULT_HOST,
  NotFoundError,
  canonicalRepoParam,
  isFolderRef,
  isSha,
  parseRepoInput,
  resolveSha,
} from '~/hosts';
import { RepoStore } from '~/storage/repoStore';
import { ensureFolderPermission, getFolderRecord } from '~/storage/handleStore';
import { toast } from '@/components/liquid-glass/glass-toast';
import { ErrorPanel, LoadingPanel } from '~/components/States';
import { Button, Panel, Progress, Spinner } from '~/components/Glass';
import { GlassCard, GlassTabs } from '@/components/liquid-glass';
import { GlassDialog, GlassDialogClose, GlassDialogContent, GlassDialogTitle } from '@/components/liquid-glass/glass-dialog';
import { formatBytes, shortId } from '~/utils/format';
import type { DownloadRow } from '~/sync/sync';
import { SessionViewer } from '~/app/views/SessionViewer';
import { SearchView } from '~/app/views/SearchView';
import { CommitsView } from '~/app/views/CommitsView';
import { StatsView } from '~/app/views/StatsView';
import ReAgentView from '~/app/views/ReAgentView';

import TimelineView from '~/app/views/TimelineView';

// Note: TimelineView is imported eagerly (not lazy()). A lazy chunk would
// break with "Failed to fetch dynamically imported module" after a redeploy:
// stale clients keep referencing content-hashed chunk filenames that the new
// deploy no longer serves. The bundle cost is acceptable.

export const Route = createFileRoute('/r')({
  validateSearch: (search: Record<string, unknown>) => parseRSearch(search),
  component: ArchiveRoute,
});

function ArchiveRoute() {
  const sp = Route.useSearch();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const online = useAtomValue(onlineAtom);
  const syncError = useAtomValue(syncErrorAtom);
  const setProgress = useSetAtom(syncProgressAtom);
  const setSyncError = useSetAtom(syncErrorAtom);
  const [, setInput] = useAtom(repoInputAtom);
  const [, setRepoRef] = useAtom(repoRefAtom);
  const [, setCustomBranch] = useAtom(customBranchAtom);
  const [, setBranchInput] = useAtom(branchInputAtom);
  const setHomeNotice = useSetAtom(homeNoticeAtom);
  const [evictError, setEvictError] = useState<string | null>(null);
  const [evicting, setEvicting] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [epoch, setEpoch] = useState(0);

  const parsed = useMemo(() => (sp.repo ? parseRepoInput(sp.repo) : null), [sp.repo]);
  // Local-folder repos (doc/local-repo-plan.md): no forge, no sha resolution,
  // no auto-sync — loading needs a user gesture for the folder permission.
  const isFolder = isFolderRef(parsed?.host ?? '');

  // Canonicalize the repo param to the host-qualified form (R3): legacy
  // two-segment links keep working but the address bar pins the new scheme.
  useEffect(() => {
    if (!parsed) return;
    const canonical = canonicalRepoParam(parsed);
    if (sp.repo !== canonical) {
      navigate({ to: '/r', search: (prev) => ({ ...prev, repo: canonical }), replace: true });
    }
  }, [parsed, sp.repo, navigate]);
  const owner = parsed?.owner;
  const repo = parsed?.repo;
  const ref = sp.ref;
  // A ref that is neither a bare sha nor HEAD names a branch/tag (the
  // `branch` URL param records which, so the resolved cache can remember its
  // human-readable source; doc/web-viewer-branch-plan).
  const branchName = sp.branch ?? (ref && ref !== 'HEAD' && !isSha(ref) ? ref : undefined);
  const repoRef = useMemo(
    () =>
      owner && repo && ref && parsed
        ? {
            host: parsed.host,
            owner,
            repo,
            ref,
            source: branchName ? `${parsed.host}/${owner}/${repo}@${branchName}` : undefined,
          }
        : null,
    [parsed, owner, repo, ref, branchName],
  );

  // No usable repo (or no ref at all): back to the home page to pick a cache.
  useEffect(() => {
    if (!repoRef || !ref) navigate({ to: '/', replace: true });
  }, [repoRef, ref, navigate]);

  // The cache list decides whether a deep link opens here or bounces home
  // with the repo prefilled (see the home page's Load button).
  const repos = useQuery({
    queryKey: ['local-repos'],
    queryFn: () => RepoStore.list(),
    enabled: !!repoRef,
    staleTime: Infinity,
  });
  const cached = useMemo(
    () =>
      repoRef && repos.data
        ? repos.data.find(
            (m) =>
            m.host === repoRef.host &&
            m.owner === repoRef.owner &&
            m.repo === repoRef.repo &&
            m.ref === repoRef.ref,
          ) ?? null
        : null,
    [repoRef, repos.data],
  );
  // Folder refs that are not cached yet: the registry record gives the display
  // name and proves the handle is still registered (Re-open flow).
  const folderRecQuery = useQuery({
    queryKey: ['folder-record', repoRef?.repo],
    queryFn: () => getFolderRecord(repoRef!.repo),
    enabled: isFolder && !!repoRef && !cached,
  });
  const deepLinkHandled = useRef<string | null>(null);
  useEffect(() => {
    if (!repoRef || !ref || repos.isLoading || cached) return;
    // Online: stay and let the sync below download this ref (fresh Load from
    // home, Update button, or a deep link — all reuse the same flow).
    // Folder refs never bounce: they load on demand from the device anyway.
    // Offline (forge): bounce home with the repo prefilled so the user can
    // pick a cached archive instead.
    if (online || isFolder) return;
    const key = `${canonicalRepoParam(repoRef)}@${ref}`;
    if (deepLinkHandled.current === key) return;
    deepLinkHandled.current = key;
    setInput(sp.repo ?? canonicalRepoParam(repoRef));
    setRepoRef(ref);
    // Restore the custom-branch form when the unpinned ref names a branch.
    const branchish = ref !== 'HEAD' && !isSha(ref);
    setCustomBranch(branchish);
    setBranchInput(branchish ? ref : '');
    setHomeNotice(
      `Not cached yet: ${key} is prefilled below — press Load to download it.`,
    );
    navigate({ to: '/', replace: true });
  }, [
    repoRef,
    ref,
    repos.isLoading,
    cached,
    online,
    sp.repo,
    navigate,
    setInput,
    setRepoRef,
    setCustomBranch,
    setBranchInput,
    setHomeNotice,
  ]);

  // Neither 'HEAD' nor a bare sha names a branch/tag: resolve it to the
  // concrete commit hash while online and rewrite the URL, so the cache (and
  // any shared link) pins the sha. A 404 means the branch does not exist:
  // show the invalid-branch error page instead of falling back silently.
  const needsResolve = !!parsed && !!ref && !isSha(ref) && !isFolder;
  const [resolvedSha, setResolvedSha] = useState<string | null>(null);
  const [resolveFailed, setResolveFailed] = useState(false);
  const [branchInvalid, setBranchInvalid] = useState(false);
  useEffect(() => {
    setResolvedSha(null);
    setResolveFailed(false);
    setBranchInvalid(false);
    if (!online || !parsed || !needsResolve) return;
    let cancelled = false;
    // Resolve the `ref` URL param (the branch/tag name), not the canonical
    // repo param whose ref is always absent.
    resolveSha({ ...parsed, ref })
      .then((sha) => {
        if (!cancelled) setResolvedSha(sha);
      })
      .catch((err) => {
        if (cancelled) return;
        if (err instanceof NotFoundError) {
          setBranchInvalid(true);
        } else {
          // If the API is unreachable for other reasons, fall back to fetching
          // by ref name rather than bricking the view.
          setResolveFailed(true);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [online, parsed, ref, needsResolve]);

  useEffect(() => {
    if (!resolvedSha || !needsResolve) return;
    // Record a real branch/tag name (never the 'HEAD' sentinel) so the cache
    // remembers its source; an explicit `branch` param already wins.
    const branchLabel = ref !== 'HEAD' ? ref : undefined;
    navigate({
      to: '/r',
      search: (prev) => ({ ...prev, ref: resolvedSha, branch: prev.branch ?? branchLabel }),
      replace: true,
    });
  }, [resolvedSha, needsResolve, ref, navigate]);

  // Hold the sync until the branch ref has been resolved (or failed) so the
  // cache key is always the concrete hash.
  const resolvePending = online && needsResolve && !resolvedSha && !resolveFailed;

  // Duplicate-cache prompt: the exact ref is not cached, but another cache
  // for the same repo exists at a different ref (typically HEAD moved since
  // the last open, or a different branch was loaded). Ask whether to upgrade
  // the existing cache (sync this ref, then evict the old one — the same
  // flow as the Update button) or keep both caches side by side. The prompt
  // is skipped in the Update flow (`replace` set), where the user already
  // chose to move.
  const siblings = useMemo(
    () =>
      repoRef && repos.data
        ? repos.data.filter(
            (m) =>
              m.host === repoRef.host &&
              m.owner === repoRef.owner &&
              m.repo === repoRef.repo &&
              m.ref !== ref,
          )
        : [],
    [repos.data, repoRef, ref],
  );
  const [dupChoice, setDupChoice] = useState<'create' | null>(null);
  const dupPromptPending =
    online &&
    !cached &&
    !sp.replace &&
    !repos.isLoading &&
    siblings.length > 0 &&
    dupChoice === null;

  const key = repoRef ? archiveKey(repoRef) : '';

  // Local (OPFS) archive opens fast with no network.
  const localQuery = useQuery({
    queryKey: ['archive-local', key],
    queryFn: () => openLocal(repoRef!),
    enabled: !!repoRef && !!cached,
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
  });

  const syncMutation = useMutation({
    mutationFn: async () => {
      if (isFolder) {
        // Folder syncs read through the stored handle; make sure the read
        // grant is live (the prompt needs this user gesture) before starting.
        const rec = await getFolderRecord(repoRef!.repo);
        if (!rec) {
          throw new Error(
            'this local folder is no longer registered — re-open it from the home page',
          );
        }
        const ok = await ensureFolderPermission(rec.handle);
        if (!ok) {
          throw new Error(
            'permission to read the folder was denied — re-pick it from the home page',
          );
        }
      }
      return runSync(repoRef!, { onProgress: (p) => setProgress(p) });
    },
    onSuccess: () => {
      setProgress(null);
      setSyncError(null);
      setEpoch((n) => n + 1);
      queryClient.invalidateQueries({ queryKey: ['db', key] });
      queryClient.invalidateQueries({ queryKey: ['local-repos'] });
      // Update flow: the URL carried a stale ref to replace — drop that cache
      // now that the new one is synced, then clean the param out of the URL.
      if (repoRef && sp.replace && sp.replace !== repoRef.ref) {
        const stale = sp.replace;
        void RepoStore.delete({ ...repoRef, ref: stale })
          .catch(() => {})
          .then(() => {
            queryClient.invalidateQueries({ queryKey: ['local-repos'] });
            navigate({
              to: '/r',
              search: (prev) => ({ ...prev, replace: undefined }),
              replace: true,
            });
          });
      }
    },
    onError: (err) => {
      setProgress(null);
      setSyncError(err instanceof Error ? err.message : String(err));
    },
  });

  const syncStarted = useMemo(() => ({ done: false }), [key]);
  useEffect(() => {
    if (syncStarted.done) return;
    // Folder refs sync on demand only (permission gesture); see FolderLoad.
    if (isFolder) return;
    if (localQuery.isLoading) return;
    if (!online || resolvePending || dupPromptPending) return;
    syncStarted.done = true;
    syncMutation.mutate();
  }, [isFolder, localQuery.isLoading, online, resolvePending, dupPromptPending, syncMutation, syncStarted]);

  const localArchive: ActiveArchive | null = useMemo(() => {
    const local = localQuery.data;
    if (!local?.db || !repoRef) return null;
    return {
      host: repoRef.host,
      owner: repoRef.owner,
      repo: repoRef.repo,
      ref: repoRef.ref,
      key,
      store: local.store,
      db: local.db,
      catalogs: local.catalogs,
      offline: true,
      lastSyncAt: local.store.meta.lastSyncAt,
    };
  }, [localQuery.data, repoRef, key]);

  const syncedArchive = syncMutation.data ?? null;
  const archive = syncedArchive ?? localArchive;
  const syncing = syncMutation.isPending;

  // Expose the open archive's read-only surface to the on-page agent (the
  // ReAgent tab) through WebMCP; ReAgent picks the tools up on mount and on
  // `toolchange`. Unregisters when the archive changes or the route leaves.
  useEffect(() => {
    if (!archive) return;
    return registerAtrainWebMcp({
      db: archive.db,
      store: archive.store,
      label: `${archive.host}/${archive.owner}/${archive.repo}@${archive.ref}`,
      repo: `${archive.host}/${archive.owner}/${archive.repo}`,
      ref: archive.ref,
    });
  }, [archive]);

  useEffect(() => {
    // Close the local DB handle once a synced DB replaces it.
    const local = localQuery.data;
    if (syncedArchive && local?.db && local.db !== syncedArchive.db) {
      void local.db.close().catch(() => {});
    }
  }, [syncedArchive, localQuery.data]);

  const tab: ArchiveTab = sp.tab ?? 'timeline';
  // Only the tab changes: view state (search query, filters, paging) rides
  // along in the URL, so switching tabs and back keeps what was on screen.
  const goTab = (next: ArchiveTab) => {
    navigate({ to: '/r', search: (prev) => ({ ...prev, tab: next }) });
  };

  useEffect(() => {
    const openSearch = (event: Event) => {
      const detail = (event as CustomEvent<{ sessionId?: string }>).detail;
      if (detail?.sessionId) {
        navigate({
          to: '/r',
          search: (prev) => ({ ...prev, session: detail.sessionId, q: '', source: '', role: '', kind: '', page: 0 }),
        });
      }
      setSearchOpen(true);
    };
    window.addEventListener('atrain:open-search', openSearch);
    return () => window.removeEventListener('atrain:open-search', openSearch);
  }, [navigate]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName)) return;
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === '1') goTab('stats');
      if (e.key === '2') goTab('sessions');
      if (e.key === '3') setSearchOpen(true);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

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

  // The File System Access API does not expose absolute paths (privacy), so
  // the best location string is the folder name (+ branch) — doc/local-repo-plan.md L6.
  const copyFolderLocation = async () => {
    const name = archive?.store.meta.folderName ?? owner;
    const branch = archive?.store.meta.folderBranch;
    const loc = `folder/${name}${branch ? `@${branch}` : ''}`;
    try {
      await navigator.clipboard.writeText(loc);
      toast({ title: 'Folder location copied', description: loc });
    } catch {
      toast({ title: 'Copy failed — location:', description: loc });
    }
  };

  // Redirecting home, or waiting for the first paint of archive data.
  if (!repoRef || !ref) {
    return (
      <Panel>
        <h2 className="font-semibold">Opening archive…</h2>
        <LoadingPanel label="Checking the local cache…" />
      </Panel>
    );
  }
  if (branchInvalid) {
    return (
      <ErrorPanel
        title={`Branch "${ref}" does not exist in ${owner}/${repo}`}
        error="The requested branch or tag could not be found. Check the name and try again."
      >
        <Link to="/" className="text-sm underline">
          Back to repo picker
        </Link>
      </ErrorPanel>
    );
  }
  if (dupPromptPending && repoRef) {
    // Most recently synced sibling first (RepoStore.list sorts that way).
    const sib = siblings[0];
    return (
      <Panel className="flex flex-col gap-3">
        <h2 className="text-lg font-semibold">
          Another cache of {owner}/{repo} already exists
        </h2>
        <p className="atrain-muted text-sm">
          Found a cached archive at{' '}
          <span className="atrain-mono" title={sib.ref}>
            {shortId(sib.ref)}
          </span>
          {sib.source ? ` (source ${sib.source})` : ''}
          {sib.lastSyncAt
            ? ` · last sync ${new Date(sib.lastSyncAt).toLocaleString()}`
            : ''}
          , but this link asks for{' '}
          <span className="atrain-mono" title={ref}>
            {shortId(ref)}
          </span>
          {siblings.length > 1 ? ` and ${siblings.length - 1} more cache(s) exist` : ''}.
        </p>
        <div className="flex flex-wrap gap-2">
          <Button
            variant="filled"
            onClick={() => {
              // Upgrade flow: sync this ref, then evict the old cache (the
              // same path as the repo card's Update button).
              navigate({
                to: '/r',
                search: (prev) => ({ ...prev, replace: sib.ref }),
                replace: true,
              });
            }}
          >
            Upgrade existing cache
          </Button>
          <Button variant="glass" onClick={() => setDupChoice('create')}>
            Create a new cache
          </Button>
          <Link to="/" className="atrain-muted self-center text-sm underline">
            Back to repo picker
          </Link>
        </div>
      </Panel>
    );
  }
  if (!archive) {
    if (syncError) {
      return (
        <ErrorPanel title={`Cannot open ${owner}/${repo}@${ref}`} error={syncError}>
          <Link to="/" className="text-sm underline">
            Back to repo picker
          </Link>
        </ErrorPanel>
      );
    }
    return (
      <Panel>
        <h2 className="font-semibold">
          Opening {owner}/{repo}@{ref}
        </h2>
        {isFolder && repoRef ? (
          // Local folder, not cached yet: load on demand (the sync mutation
          // re-requests the read permission inside this user gesture).
          syncMutation.isPending ? (
            <SyncBanner owner={folderRecQuery.data?.name ?? owner!} repo={repo!} />
          ) : (
            <Panel className="mt-2 flex flex-col gap-3 border-0 p-0">
              <p className="atrain-muted text-sm">
                {folderRecQuery.data
                  ? `The archive is read from "${folderRecQuery.data.name}" on this device — nothing is downloaded from a forge. Load it into the browser cache to browse it.`
                  : 'This folder is no longer registered in this browser — pick it again from the home page.'}
              </p>
              {folderRecQuery.data ? (
                <div>
                  <Button variant="filled" onClick={() => syncMutation.mutate()}>
                    Load from folder
                  </Button>
                </div>
              ) : null}
              <Link to="/" className="atrain-muted self-start text-sm underline">
                Back to repo picker
              </Link>
            </Panel>
          )
        ) : !cached && !online ? (
          <LoadingPanel label="You are offline and this archive is not cached — returning to the repo picker…" />
        ) : cached ? (
          <LoadingPanel label="Opening archive…" />
        ) : (
          // Not cached yet (online): show the download/verify progress while
          // the sync runs.
          <SyncBanner owner={owner!} repo={repo!} />
        )}
      </Panel>
    );
  }
  if (!value) {
    return (
      <ErrorPanel
        title={`Cannot open ${owner}/${repo}@${ref}`}
        error={error ?? 'No archive data available — check the repository contains an atrain/ folder.'}
      >
        <Link to="/" className="text-sm underline">
          Back to repo picker
        </Link>
      </ErrorPanel>
    );
  }

  return (
    <ArchiveContext.Provider value={value}>
      <div className="flex flex-col gap-3">
        <GlassCard surface="frosted" className="flex flex-col gap-3 p-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="min-w-0">
              <h1 className="truncate text-lg font-semibold">
                {isFolder ? (
                  <span title="Local folder — no forge">
                    {archive.store.meta.folderName ?? owner}
                    <span className="atrain-muted ml-2 text-sm font-normal">
                      @{archive.store.meta.folderBranch ?? 'working tree'}
                    </span>
                  </span>
                ) : (
                  <a
                    href={`https://${parsed?.host ?? DEFAULT_HOST}/${owner}/${repo}`}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="hover:underline"
                    title="Open the repository on GitHub in a new tab"
                  >
                    {owner}/{repo}
                    <span className="atrain-muted ml-2 text-sm font-normal">@{ref}</span>
                  </a>
                )}
              </h1>
              <p className="atrain-muted text-xs">
                {syncedArchive
                  ? isFolder
                    ? 'synced from local folder'
                    : 'synced from GitHub'
                  : 'cached in OPFS (offline)'}
                {archive.lastSyncAt
                  ? ` · last sync ${new Date(archive.lastSyncAt).toLocaleString()}`
                  : ''}
              </p>
              {archive.source ? (
                <p
                  className="atrain-muted atrain-mono truncate text-xs"
                  title={archive.source}
                >
                  source {archive.source}
                </p>
              ) : null}
            </div>
            <div className="flex flex-wrap items-center gap-2">
              {syncing ? (
                <span className="atrain-muted flex items-center gap-2 text-xs">
                  <Spinner /> syncing…
                </span>
              ) : null}
              <Button
                size="sm"
                variant="glass"
                onClick={() => setSearchOpen(true)}
                aria-label="Search archive"
                title="Search archive"
              >
                <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
                  <circle cx="7" cy="7" r="4.5" />
                  <path d="m10.5 10.5 3 3" />
                </svg>
              </Button>
              {isFolder ? (
                <Button
                  size="sm"
                  variant="glass"
                  onClick={() => void copyFolderLocation()}
                  aria-label="Copy folder location"
                  title="Copy the folder location (name + branch)"
                >
                  <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
                    <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
                    <path d="M10.5 5.5v-2a1.5 1.5 0 0 0-1.5-1.5H4a1.5 1.5 0 0 0-1.5 1.5v5A1.5 1.5 0 0 0 4 10h1.5" />
                  </svg>
                </Button>
              ) : null}
              <Button
                size="sm"
                variant="glass"
                onClick={() => value.resync()}
                loading={syncing}
                disabled={isFolder ? false : !online}
                aria-label="Check for updates"
                title={
                  isFolder
                    ? 'Resync from the local folder — pick up new shards and changed shards'
                    : online
                      ? 'Check for updates — check GitHub for new shards'
                      : 'Offline — cannot sync'
                }
              >
                <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
                  <path d="M13.6 8a5.6 5.6 0 1 1-1.7-4" />
                  <path d="M13.8 1.8v3.4h-3.4" />
                </svg>
              </Button>
              <Button
                size="sm"
                variant="glass"
                loading={evicting}
                onClick={async () => {
                  setEvicting(true);
                  setEvictError(null);
                  try {
                    const { RepoStore: Store } = await import('~/storage/repoStore');
                    await archive.db.close().catch(() => {});
                    await Store.delete({
                      host: archive.host,
                      owner: archive.owner,
                      repo: archive.repo,
                      ref: archive.ref,
                    });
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
                aria-label="Delete cache"
                title="Delete cache — remove the locally cached archive (OPFS)"
              >
                <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
                  <path d="M2.5 4.2h11" />
                  <path d="M6.4 4.2V2.6h3.2v1.6" />
                  <path d="M4.4 4.2l.7 9.2h5.8l.7-9.2" />
                </svg>
              </Button>
            </div>
          </div>
          {syncing ? <SyncBanner owner={archive.store.meta.folderName ?? owner!} repo={repo!} /> : null}
          {syncError && archive ? (
            <p className="text-xs text-amber-600" role="status">
              Last sync failed: {syncError}. Showing the locally cached archive.
            </p>
          ) : null}
          {evictError ? <p className="text-sm text-red-500">Delete failed: {evictError}</p> : null}
        </GlassCard>
        {/* Tab triggers live with their content in one card, not the header. */}
        <GlassCard surface="frosted" className="flex flex-col gap-3 p-4">
          <GlassTabs
            aria-label="Archive views"
            value={tab}
            onValueChange={(v) => goTab(v)}
            options={[
              { value: 'timeline', label: 'Timeline' },
              { value: 'stats', label: 'Stats' },
              { value: 'sessions', label: 'Sessions' },
              { value: 'commits', label: 'Commits' },
              { value: 'assistant', label: 'Assistant' },
            ]}
          />
          {tab === 'sessions' ? (
            <SessionViewer />
          ) : tab === 'commits' ? (
            <CommitsView />
          ) : tab === 'timeline' ? (
            <TimelineView />
          ) : tab === 'assistant' ? (
            <ReAgentView repo={repoRef} />
          ) : (
            <StatsView />
          )}
        </GlassCard>
        <GlassDialog open={searchOpen} onOpenChange={setSearchOpen}>
          <GlassDialogContent className="flex max-h-[90dvh] w-[min(1100px,95vw)] flex-col gap-0 overflow-hidden p-5">
            <div className="flex shrink-0 items-center justify-between gap-3 pb-2">
              <GlassDialogTitle>Search</GlassDialogTitle>
              <Button
                size="sm"
                variant="glass"
                onClick={() => setSearchOpen(false)}
                aria-label="Close search dialog"
                title="Close"
              >
                <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
                  <path d="m4 4 8 8M12 4l-8 8" />
                </svg>
              </Button>
            </div>
            {searchOpen ? <SearchView /> : null}
          </GlassDialogContent>
        </GlassDialog>
      </div>
    </ArchiveContext.Provider>
  );
}

function SyncBanner({ owner, repo }: { owner: string; repo: string }) {
  const progress = useAtomValue(syncProgressAtom);
  const phases = progress?.phases ?? [];
  const pct =
    progress && progress.overallTotal > 0
      ? Math.min(100, Math.round((progress.overallDone / progress.overallTotal) * 100))
      : undefined;
  return (
    <div
      className="rounded-xl border p-3 text-sm"
      style={{ borderColor: 'var(--atrain-border)' }}
    >
      <div className="flex items-center justify-between gap-2">
        <span className="min-w-0 truncate">
          <span className="font-medium">
            {owner}/{repo}
          </span>
          {progress?.message ? <span className="atrain-muted">: {progress.message}</span> : null}
        </span>
        <span className="atrain-muted shrink-0 text-xs">
          {progress ? `${progress.overallDone}/${progress.overallTotal}` : ''}
        </span>
      </div>
      <Progress className="mt-2" value={pct} max={100} />
      {phases.length > 0 ? (
        <div className="mt-3 flex flex-col gap-2">
          {phases.map((p) => (
            <div
              key={p.id}
              className="rounded-lg border p-2"
              style={{ borderColor: 'var(--atrain-border)' }}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="flex min-w-0 items-center gap-2">
                  {p.status === 'done' ? (
                    <span className="text-emerald-500">✓</span>
                  ) : (
                    <Spinner />
                  )}
                  <span className="truncate font-medium">{p.label}</span>
                  {p.shardId ? (
                    <span className="atrain-muted atrain-mono text-xs">{shortId(p.shardId)}</span>
                  ) : null}
                </span>
                <span className="atrain-muted shrink-0 text-xs">
                  {p.done}/{p.total}
                </span>
              </div>
              {p.total > 0 ? (
                <Progress className="mt-1.5" value={p.done} max={p.total} />
              ) : null}
              {p.rows && p.rows.length > 0 ? (
                <div className="atrain-mono mt-2 flex flex-col gap-1.5 text-xs">
                  {p.rows.map((row) => (
                    <DownloadLine key={row.shardId} row={row} />
                  ))}
                </div>
              ) : null}
            </div>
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
        className={`w-16 shrink-0 ${
          row.status === 'verifying'
            ? 'atrain-muted'
            : row.status === 'done'
              ? 'text-emerald-500'
              : row.status === 'failed'
                ? 'text-red-500'
                : ''
        }`}
        style={row.status === 'downloading' ? { color: 'var(--atrain-accent, #2563eb)' } : undefined}
      >
        {row.status === 'verifying'
          ? 'Verifying'
          : row.status === 'done'
            ? 'Done'
            : row.status === 'failed'
              ? 'Failed'
              : '↓ Downloading'}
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
