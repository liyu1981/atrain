// Session-viewer state derived from the single /r URL schema.
import type { RSearch } from '~/app/rSearch';

export type SessionTab = 'messages' | 'events' | 'meta';

export interface SessionSearch {
  ref: string;
  source: string;
  project: string;
  agent: string;
  provider: string;
  committer: string;
  page: number;
  tab: SessionTab;
}

export const SESSION_PAGE_SIZE = 50;

/** Project the /r search params onto the session viewer's slice. */
export function sessionSearchFrom(s: RSearch): SessionSearch {
  return {
    ref: s.ref ?? 'HEAD',
    source: s.source ?? '',
    project: s.project ?? '',
    agent: s.agent ?? '',
    provider: s.provider ?? '',
    committer: s.committer ?? '',
    page: s.page ?? 0,
    tab: s.stab ?? 'messages',
  };
}

/** Query key fragment for the session list (filters + page). */
export function sessionListKey(s: SessionSearch): string {
  return `sessions:${s.source}|${s.project}|${s.agent}|${s.provider}|${s.committer}:${s.page}`;
}