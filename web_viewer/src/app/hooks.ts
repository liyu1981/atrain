import { useQuery } from '@tanstack/react-query';
import { useMemo } from 'react';
import { useArchiveContext } from './context';
import { buildLinksGraph } from './linksGraph';
import { fetchRawText, type RepoRef } from '~/hosts';
import type { MemoryDatabase } from '~/db/sqlite';

/** Run a read-only query against the active archive DB via TanStack Query. */
export function useDbQuery<T>(
  key: string,
  fn: (db: MemoryDatabase) => Promise<T>,
  opts: { enabled?: boolean } = {},
) {
  const { archive, epoch } = useArchiveContext();
  return useQuery({
    queryKey: ['db', archive.key, epoch, key],
    queryFn: () => fn(archive.db),
    enabled: opts.enabled ?? true,
    staleTime: Infinity,
    // Keep results for the whole session: switching tabs (or a full reload,
    // which restores the query from the URL) shows the previous content
    // instead of an empty pane. Epoch changes on sync invalidate.
    gcTime: Infinity,
  });
}


/**
 * The generated links maps (commits.jsonl + messages.jsonl) parsed into the
 * graph the Links tab renders. Shared query key so every consumer (Links
 * tab, search cross-links) hits the same cache entry.
 */
export function useLinksGraph() {
  const { archive } = useArchiveContext();
  const ref = useMemo<RepoRef>(
    () => ({ host: archive.host, owner: archive.owner, repo: archive.repo, ref: archive.ref }),
    [archive.host, archive.owner, archive.repo, archive.ref],
  );
  const q = useQuery({
    queryKey: ['links', archive.key, archive.ref],
    queryFn: async ({ signal }) => {
      // Both maps are small generated JSONL; fetch raw (404 → null).
      const [commits, messages] = await Promise.all([
        fetchRawText(ref, 'atrain/links/commits.jsonl', signal).catch(() => null),
        fetchRawText(ref, 'atrain/links/messages.jsonl', signal).catch(() => null),
      ]);
      return { commits, messages };
    },
    staleTime: Infinity,
    gcTime: Infinity,
  });
  const graph = useMemo(
    () =>
      buildLinksGraph(
        q.data?.commits ?? null,
        q.data?.messages ?? null,
        archive.catalogs?.sessions ?? [],
      ),
    [q.data, archive.catalogs],
  );
  return { graph, q };
}
