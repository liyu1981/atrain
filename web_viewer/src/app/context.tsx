import { createContext, useContext } from 'react';
import type { ActiveArchive } from './archive';

export interface ArchiveContextValue {
  archive: ActiveArchive;
  /** Increments after a sync/resync so DB queries can refetch. */
  epoch: number;
  resync: () => void;
  syncing: boolean;
}

export const ArchiveContext = createContext<ArchiveContextValue | null>(null);

export function useArchiveContext(): ArchiveContextValue {
  const ctx = useContext(ArchiveContext);
  if (!ctx) throw new Error('useArchiveContext must be used inside an archive route');
  return ctx;
}
