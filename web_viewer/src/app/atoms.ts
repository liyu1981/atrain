import { atom } from 'jotai';
import type { SyncProgress } from '~/sync/sync';
import type { ArchiveCatalogs } from '~/github/github';

/** Browser online state (updated by root effect on online/offline events). */
export const onlineAtom = atom<boolean>(true);

/** Sync progress for the active repo archive (null when idle). */
export const syncProgressAtom = atom<SyncProgress | null>(null);

/** Error string from the last archive load/sync, if any. */
export const syncErrorAtom = atom<string | null>(null);

/** Repo picker text input. */
export const repoInputAtom = atom('');

/** Active archive catalogs snapshot (sessions catalog, index, toml). */
export const catalogsAtom = atom<ArchiveCatalogs | null>(null);

/** Whether the active archive came from cache only (offline / sync failed). */
export const offlineArchiveAtom = atom(false);
