import { useQuery } from '@tanstack/react-query';
import { useArchiveContext } from './context';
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
  });
}
