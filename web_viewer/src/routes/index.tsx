import { createFileRoute, useNavigate } from '@tanstack/react-router';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { useAtom } from 'jotai';
import { useEffect, useState } from 'react';
import { homeNoticeAtom, onlineAtom, repoInputAtom, repoRefAtom, customBranchAtom, branchInputAtom } from '~/app/atoms';
import { evictRepo } from '~/app/archive';
import { DEFAULT_HOST, canonicalRepoParam, isSha, parseRepoInput, resolveSha } from '~/hosts';
import { RepoStore, type RepoMeta } from '~/storage/repoStore';
import { isOpfsAvailable } from '~/storage/opfs';
import { Button, Panel, Spinner } from '~/components/Glass';
import { formatBytes, formatTimestamp } from '~/utils/format';

export const Route = createFileRoute('/')({
  component: Home,
});

function Home() {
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
  useEffect(() => {
    setClientReady(true);
    setOpfsOk(isOpfsAvailable());
  }, []);

  const repos = useQuery({
    queryKey: ['local-repos'],
    enabled: clientReady && opfsOk,
    queryFn: () => RepoStore.list(),
  });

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
      setError(
        'Enter a GitHub repo like owner/repo, owner/repo@branch, or https://github.com/owner/repo',
      );
      return;
    }
    let ref = repoRef ?? parsed.ref;
    let branch: string | undefined;
    if (customBranch) {
      const name = branchInput.trim();
      if (!name) {
        setError('Enter a branch name, or uncheck “custom branch”.');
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

  return (
    <div className="flex flex-col gap-4">
      <Panel className="p-5">
        <h1 className="text-xl font-semibold">Browse an atrain archive</h1>
        <p className="atrain-muted mt-1 text-sm">
          Point at any public GitHub repo containing an <code className="atrain-mono">atrain/</code>{' '}
          archive folder. The archive catalogs and shards are downloaded into your browser's
          OPFS, projected into a local SQLite database, and can then be browsed offline.
        </p>
        <form onSubmit={submit} className="mt-4 flex flex-wrap items-center gap-2">
          <input
            aria-label="GitHub repository"
            value={input}
            onChange={(e) => setInput(e.target.value)}
            placeholder="owner/repo, owner/repo@branch or https://github.com/owner/repo"
            className="atrain-glass min-w-0 flex-1 rounded-full border px-4 py-2 text-sm outline-none focus:ring-2 focus:ring-emerald-400/60"
            style={{ background: 'var(--atrain-card)', borderColor: 'var(--atrain-border)' }}
          />
          <label className="atrain-muted flex shrink-0 items-center gap-2 text-sm">
            <input
              type="checkbox"
              checked={customBranch}
              onChange={(e) => setCustomBranch(e.target.checked)}
            />
            custom branch
          </label>
          {customBranch ? (
            <input
              aria-label="Branch or tag name"
              value={branchInput}
              onChange={(e) => setBranchInput(e.target.value)}
              placeholder="branch or tag name"
              className="atrain-glass w-44 shrink-0 rounded-full border px-4 py-2 text-sm outline-none focus:ring-2 focus:ring-emerald-400/60"
              style={{ background: 'var(--atrain-card)', borderColor: 'var(--atrain-border)' }}
            />
          ) : null}
          <Button type="submit" variant="filled">
            Load
          </Button>
        </form>
        {error ? <p className="mt-2 text-sm text-red-500">{error}</p> : null}
        {notice ? <p className="mt-2 text-sm text-amber-600">{notice}</p> : null}
        {!online ? (
          <p className="mt-2 text-sm text-amber-600">
            You are offline. Only repos cached in OPFS can be opened.
          </p>
        ) : null}
        {clientReady && !opfsOk ? (
          <div className="mt-3 rounded-xl border border-amber-400/50 bg-amber-500/10 p-3 text-sm">
            <p className="font-medium">OPFS is unavailable in this browser context.</p>
            <p className="mt-1 text-xs">
              The app stores archives in the Origin Private File System, which browsers only
              expose in a secure context. Open the app via <code className="atrain-mono">https://</code>{' '}
              or <code className="atrain-mono">http://localhost</code> — a LAN IP over plain
              http (e.g. <code className="atrain-mono">http://192.168.x.x:5173</code>) is not
              secure, so <code className="atrain-mono">navigator.storage</code> is undefined
              there.
            </p>
          </div>
        ) : null}
        <p className="atrain-muted mt-3 text-xs">
          Try <code className="atrain-mono">liyu1981/atrain</code> (the atrain repo itself).
        </p>
      </Panel>

      <Panel>
        <h2 className="text-base font-semibold">Cached repos</h2>
        {repos.isLoading ? (
          <p className="atrain-muted mt-2 flex items-center gap-2 text-sm">
            <Spinner /> Reading OPFS…
          </p>
        ) : cached.length === 0 ? (
          <p className="atrain-muted mt-2 text-sm">
            No cached repos yet. Load one above while online — it will stay available offline.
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
  const navigate = useNavigate();
  const [online] = useAtom(onlineAtom);
  const [updating, setUpdating] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [cacheBytes, setCacheBytes] = useState<number | null>(null);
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
    navigate({ to: '/r', search: { repo: `${meta.owner}/${meta.repo}`, ref: meta.ref } });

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
        setMsg('Already up to date.');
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
      className="atrain-glass flex flex-col gap-3 rounded-xl border p-4"
      style={{ borderColor: 'var(--atrain-border)' }}
    >
      <div className="min-w-0">
        <button
          type="button"
          onClick={open}
          className="block max-w-full truncate text-left font-medium underline-offset-2 hover:underline"
        >
          {meta.owner}/{meta.repo}
        </button>
        <div className="atrain-muted mt-1 space-y-1 text-xs">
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
            • ref {meta.ref}
          </div>
          {meta.source ? (
            <div className="atrain-mono truncate" title={meta.source}>
              • source {meta.source}
            </div>
          ) : null}
          <div className="truncate">
            • last synced {formatTimestamp(meta.lastSyncAt)}
          </div>
          <div className="truncate">
            • cache {cacheBytes === null ? '…' : formatBytes(cacheBytes)}
          </div>
        </div>
        {msg ? <div className="mt-1 text-xs text-amber-600">{msg}</div> : null}
      </div>
      <div className="mt-auto flex items-center gap-2">
        <Button size="sm" variant="filled" onClick={open}>
          Open
        </Button>
        <Button
          size="sm"
          variant="glass"
          loading={updating}
          disabled={!online}
          title={
            online
              ? `Sync this repo to its latest commit${followBranch ? ` on ${followBranch}` : ''} (replaces the cached ref)`
              : 'Offline — cannot check GitHub'
          }
          onClick={() => void update()}
        >
          Update
        </Button>
        <Button size="sm" variant="glass" destructive loading={evicting} onClick={onEvict}>
          Delete
        </Button>
      </div>
    </div>
  );
}
