import { createFileRoute, useNavigate } from '@tanstack/react-router';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { useAtom } from 'jotai';
import { useEffect, useState } from 'react';
import { homeNoticeAtom, onlineAtom, repoInputAtom, repoRefAtom, customBranchAtom, branchInputAtom } from '~/app/atoms';
import { evictRepo } from '~/app/archive';
import { DEFAULT_HOST, FOLDER_HOST, canonicalRepoParam, isSha, parseRepoInput, resolveSha, validateArchive } from '~/hosts';
import { RepoStore, type RepoMeta } from '~/storage/repoStore';
import {
  findRecordForHandle,
  listFolderRecords,
  mintFolderUid,
  saveFolderRecord,
} from '~/storage/handleStore';
import { isOpfsAvailable } from '~/storage/opfs';
import { Button, Panel, Spinner } from '~/components/Glass';
import { GlassInput } from '@/components/liquid-glass/glass-input';
import { formatBytes, formatTimestamp } from '~/utils/format';
import { Trans, useTranslation } from 'react-i18next';

export const Route = createFileRoute('/')({
  component: Home,
});

function Home() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [input, setInput] = useAtom(repoInputAtom);
  const [repoRef, setRepoRef] = useAtom(repoRefAtom);
  const [customBranch, setCustomBranch] = useAtom(customBranchAtom);
  const [branchInput, setBranchInput] = useAtom(branchInputAtom);
  const [online] = useAtom(onlineAtom);
  const [notice, setNotice] = useAtom(homeNoticeAtom);
  const [error, setError] = useState<string | null>(null);
  const [clientReady, setClientReady] = useState(false);
  const [opfsOk, setOpfsOk] = useState(true);
  const [folderBusy, setFolderBusy] = useState(false);
  useEffect(() => {
    setClientReady(true);
    setOpfsOk(isOpfsAvailable());
  }, []);

  const repos = useQuery({
    queryKey: ['local-repos'],
    enabled: clientReady && opfsOk,
    queryFn: () => RepoStore.list(),
  });

  // Registered local folders (handle registry): outlives cache eviction, so
  // folders whose cache was deleted still offer a Re-open (doc/local-repo-plan.md L2).
  const folderRecords = useQuery({
    queryKey: ['folder-records'],
    enabled: clientReady && opfsOk,
    queryFn: listFolderRecords,
  });

  /**
   * Pick a local atrain archive folder: validate it, register the handle
   * (reusing the uid when the folder is already known), then open /r, which
   * loads it from the folder on demand.
   */
  const openLocalFolder = async () => {
    const picker = (window as unknown as { showDirectoryPicker?: (opts?: unknown) => Promise<FileSystemDirectoryHandle> })
      .showDirectoryPicker;
    if (typeof picker !== 'function') {
      setNotice(t('home.folderUnsupported'));
      return;
    }
    setFolderBusy(true);
    setError(null);
    setNotice(null);
    try {
      const handle = await picker.call(window, { id: 'atrain-local', mode: 'read' });
      await validateArchive(handle);
      const existing = await findRecordForHandle(handle);
      const uid = existing?.uid ?? mintFolderUid();
      await saveFolderRecord({ uid, name: handle.name, handle, addedAt: existing?.addedAt ?? Date.now() });
      queryClient.invalidateQueries({ queryKey: ['folder-records'] });
      queryClient.invalidateQueries({ queryKey: ['local-repos'] });
      navigate({ to: '/r', search: { repo: `folder/${uid}`, ref: 'HEAD' } });
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') {
        // User cancelled the picker: stay quiet.
      } else {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      setFolderBusy(false);
    }
  };

  const evict = useMutation({
    mutationFn: async (meta: RepoMeta) => {
      await evictRepo({
        host: meta.host ?? DEFAULT_HOST,
        owner: meta.owner,
        repo: meta.repo,
        ref: meta.ref,
      });
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ['local-repos'] }),
  });

  // Legacy caches pinned to the deprecated 'HEAD' ref are purged on load: the
  // app always pins a concrete hash now, so a HEAD entry can only be stale.
  useEffect(() => {
    const legacy = (repos.data ?? []).filter((m) => m.ref === 'HEAD' || !m.host);
    if (legacy.length === 0) return;
    let cancelled = false;
    void (async () => {
      for (const m of legacy) {
        // Pre-host caches keep the old slug; anything newer deletes by ref.
        const fail = m.host
          ? RepoStore.delete({ host: m.host, owner: m.owner, repo: m.repo, ref: m.ref })
          : RepoStore.deleteLegacy(m);
        await fail.catch(() => {});
      }
      if (!cancelled) queryClient.invalidateQueries({ queryKey: ['local-repos'] });
    })();
    return () => {
      cancelled = true;
    };
  }, [repos.data, queryClient]);

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    const parsed = parseRepoInput(input);
    if (!parsed) {
      setError(t('home.invalidRepo'));
      return;
    }
    let ref = repoRef ?? parsed.ref;
    let branch: string | undefined;
    if (customBranch) {
      const name = branchInput.trim();
      if (!name) {
        setError(t('home.emptyBranch'));
        return;
      }
      // The custom-branch input wins over the input's own ref / deep link;
      // /r resolves the branch to a pinned sha and remembers the source.
      ref = name;
      branch = name;
    }
    setError(null);
    setNotice(null);
    setRepoRef(null);
    navigate({
      to: '/r',
      search: { repo: canonicalRepoParam(parsed), ref, branch },
    });
  };

  const cached: RepoMeta[] = repos.data ?? [];
  const cachedFolderUids = new Set(
    cached.filter((m) => m.host === FOLDER_HOST).map((m) => m.repo),
  );
  // Registered folders without a cache (evicted, or never synced): Re-open.
  const uncachedFolders = (folderRecords.data ?? []).filter((r) => !cachedFolderUids.has(r.uid));

  return (
    <div className="flex flex-col gap-4">
      <Panel className="p-5">
        <h1 className="text-xl font-semibold">{t('home.title')}</h1>
        <p className="atrain-muted mt-1 text-sm">
          <Trans
            i18nKey="home.intro"
            components={{ code: <code className="atrain-mono" /> }}
          />
        </p>
        <form onSubmit={submit} className="mt-4 flex flex-wrap items-center gap-2">
          <GlassInput
            aria-label={t('home.repoLabel')}
            value={input}
            onValueChange={setInput}
            placeholder={t('home.repoPlaceholder')}
            className="w-72 min-w-0 flex-1"
          />
          <label className="atrain-muted flex shrink-0 items-center gap-2 text-sm">
            <input
              type="checkbox"
              checked={customBranch}
              onChange={(e) => setCustomBranch(e.target.checked)}
            />
            {t('home.customBranch')}
          </label>
          {customBranch ? (
            <GlassInput
              aria-label={t('home.branchLabel')}
              value={branchInput}
              onValueChange={setBranchInput}
              placeholder={t('home.branchPlaceholder')}
              size="sm"
              className="w-44 shrink-0"
            />
          ) : null}
          <Button type="submit" variant="filled">
            {t('home.load')}
          </Button>
        </form>
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <Button size="sm" variant="glass" loading={folderBusy} onClick={openLocalFolder}>
            {t('home.openLocalFolder')}
          </Button>
          <span className="atrain-muted text-xs">
            {t('home.openLocalFolderHint')}
          </span>
        </div>
        {error ? <p className="mt-2 text-sm text-red-500">{error}</p> : null}
        {notice ? <p className="mt-2 text-sm text-amber-600">{notice}</p> : null}
        {!online ? (
          <p className="mt-2 text-sm text-amber-600">
            {t('home.offline')}
          </p>
        ) : null}
        {clientReady && !opfsOk ? (
          <div className="mt-3 rounded-xl border border-amber-400/50 bg-amber-500/10 p-3 text-sm">
            <p className="font-medium">{t('home.opfsTitle')}</p>
            <p className="mt-1 text-xs">
              <Trans
                i18nKey="home.opfsBody"
                components={{ code: <code className="atrain-mono" /> }}
              />
            </p>
          </div>
        ) : null}
        <p className="atrain-muted mt-3 text-xs">
          <Trans
            i18nKey="home.tryExample"
            components={{ code: <code className="atrain-mono" /> }}
          />
        </p>
      </Panel>

      <Panel>
        <h2 className="text-base font-semibold">{t('home.cachedRepos')}</h2>
        {repos.isLoading ? (
          <p className="atrain-muted mt-2 flex items-center gap-2 text-sm">
            <Spinner /> {t('home.readingOpfs')}
          </p>
        ) : cached.length === 0 ? (
          <p className="atrain-muted mt-2 text-sm">
            {t('home.noCached')}
          </p>
        ) : (
          <div className="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
            {cached.map((m) => (
              <CachedRepoCard
                key={`${m.owner}/${m.repo}@${m.ref}`}
                meta={m}
                evicting={evict.isPending}
                onEvict={() => evict.mutate(m)}
              />
            ))}
          </div>
        )}
        {uncachedFolders.length > 0 ? (
          <div className="mt-4">
            <h3 className="text-sm font-semibold">{t('home.localFoldersHeading')}</h3>
            <div className="mt-2 grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
              {uncachedFolders.map((rec) => (
                <div
                  key={rec.uid}
                  className="flex flex-col gap-3 rounded-xl border p-4"
                  style={{ borderColor: 'var(--atrain-border)' }}
                >
                  <div className="min-w-0">
                    <div className="truncate font-medium" title={rec.name}>
                      {rec.name}
                    </div>
                    <div className="atrain-muted mt-1 text-xs">
                      • {t('home.registeredFolder')}
                    </div>
                  </div>
                  <div className="mt-auto">
                    <Button
                      size="sm"
                      variant="filled"
                      onClick={() => navigate({ to: '/r', search: { repo: `folder/${rec.uid}`, ref: 'HEAD' } })}
                    >
                      {t('home.reopen')}
                    </Button>
                  </div>
                </div>
              ))}
            </div>
          </div>
        ) : null}
      </Panel>
    </div>
  );
}

/** One cached-repo card: open it, update it to the latest commit, or evict. */
function CachedRepoCard({
  meta,
  evicting,
  onEvict,
}: {
  meta: RepoMeta;
  evicting: boolean;
  onEvict: () => void;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [online] = useAtom(onlineAtom);
  const [updating, setUpdating] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [cacheBytes, setCacheBytes] = useState<number | null>(null);
  const isFolder = meta.host === FOLDER_HOST;
  // Branch this cache was loaded from (if any): Update follows its head
  // instead of the default branch (doc/web-viewer-branch-plan).
  const sourceBranch = meta.source?.includes('@')
    ? meta.source.slice(meta.source.lastIndexOf('@') + 1)
    : undefined;
  const followBranch = sourceBranch && !isSha(sourceBranch) ? sourceBranch : undefined;

  useEffect(() => {
    let cancelled = false;
    RepoStore.open(
      { host: meta.host ?? DEFAULT_HOST, owner: meta.owner, repo: meta.repo, ref: meta.ref },
      { create: false },
    )
      .then((store) => store.sizeBytes())
      .then((bytes) => {
        if (!cancelled) setCacheBytes(bytes);
      })
      .catch(() => {
        if (!cancelled) setCacheBytes(null);
      });
    return () => {
      cancelled = true;
    };
  }, [meta.owner, meta.repo, meta.ref]);

  const open = () =>
    navigate({
      to: '/r',
      search: isFolder
        ? { repo: `folder/${meta.repo}`, ref: meta.ref }
        : { repo: `${meta.owner}/${meta.repo}`, ref: meta.ref },
    });

  const update = async () => {
    setUpdating(true);
    setMsg(null);
    try {
      const sha = await resolveSha({
        host: meta.host ?? DEFAULT_HOST,
        owner: meta.owner,
        repo: meta.repo,
        ref: followBranch,
      });
      if (sha === meta.ref) {
        setMsg(t('home.card.upToDate'));
        setUpdating(false);
        return;
      }
      // Reuse the normal load/sync flow for the latest commit; `replace` makes
      // /r evict this (now stale) cache once the sync succeeds. The branch is
      // carried along so the new cache remembers its source.
      navigate({
        to: '/r',
        search: { repo: `${meta.owner}/${meta.repo}`, ref: sha, replace: meta.ref, branch: followBranch },
      });
    } catch (err) {
      setMsg(err instanceof Error ? err.message : String(err));
      setUpdating(false);
    }
  };

  return (
    <div
      className="flex flex-col gap-3 rounded-xl border p-4"
      style={{ borderColor: 'var(--atrain-border)' }}
    >
      <div className="min-w-0">
        <button
          type="button"
          onClick={open}
          className="block max-w-full truncate text-left font-medium underline-offset-2 hover:underline"
        >
          {isFolder ? (meta.folderName ?? meta.repo) : `${meta.owner}/${meta.repo}`}
        </button>
        <div className="atrain-muted mt-1 space-y-1 text-xs">
          {isFolder ? (
            <div className="truncate" title={meta.folderName}>
              •{' '}
              {t('home.card.folderLine', {
                branch: meta.folderBranch ? ` @ ${meta.folderBranch}` : '',
              })}
            </div>
          ) : (
            <>
              <div className="truncate">
                •{' '}
                <a
                  href={`https://github.com/${meta.owner}/${meta.repo}`}
                  target="_blank"
                  rel="noreferrer"
                  className="underline-offset-2 hover:underline"
                >
                  https://github.com/{meta.owner}/{meta.repo}
                </a>
              </div>
              <div className="truncate" title={meta.ref}>
                • {t('home.card.ref')} {meta.ref}
              </div>
            </>
          )}
          {meta.source ? (
            <div className="atrain-mono truncate" title={meta.source}>
              • {t('home.card.source')} {meta.source}
            </div>
          ) : null}
          <div className="truncate">
            • {t('home.card.lastSynced')} {formatTimestamp(meta.lastSyncAt)}
          </div>
          <div className="truncate">
            • {t('home.card.cache')} {cacheBytes === null ? '…' : formatBytes(cacheBytes)}
          </div>
        </div>
        {msg ? <div className="mt-1 text-xs text-amber-600">{msg}</div> : null}
      </div>
      <div className="mt-auto flex items-center gap-2">
        <Button size="sm" variant="filled" onClick={open}>
          {t('home.card.open')}
        </Button>
        {isFolder ? null : (
          <Button
            size="sm"
            variant="glass"
            loading={updating}
            disabled={!online}
            title={
              online
                ? followBranch
                  ? t('home.card.updateTitleBranch', { branch: followBranch })
                  : t('home.card.updateTitle')
                : t('home.card.updateTitleOffline')
            }
            onClick={() => void update()}
          >
            {t('home.card.update')}
          </Button>
        )}
        <Button size="sm" variant="glass" destructive loading={evicting} onClick={onEvict}>
          {t('home.card.delete')}
        </Button>
      </div>
    </div>
  );
}
