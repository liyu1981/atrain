/** Search params shared by the session viewer routes (list pane + detail pane). */
export type SessionTab = 'messages' | 'events' | 'meta';

export interface SessionSearch {
  ref: string;
  source: string;
  project: string;
  agent: string;
  provider: string;
  page: number;
  tab: SessionTab;
}

export const SESSION_PAGE_SIZE = 50;

export const EMPTY_SESSION_SEARCH: SessionSearch = {
  ref: 'HEAD',
  source: '',
  project: '',
  agent: '',
  provider: '',
  page: 0,
  tab: 'messages',
};

const TABS: SessionTab[] = ['messages', 'events', 'meta'];

export function parseSessionSearch(search: Record<string, unknown>): SessionSearch {
  const str = (v: unknown, fallback = '') => (typeof v === 'string' ? v : fallback);
  const page = Number(search.page);
  const tab = str(search.tab) as SessionTab;
  return {
    ref: str(search.ref) || 'HEAD',
    source: str(search.source),
    project: str(search.project),
    agent: str(search.agent),
    provider: str(search.provider),
    page: Number.isFinite(page) && page > 0 ? page : 0,
    tab: TABS.includes(tab) ? tab : 'messages',
  };
}

/** Query key fragment for the session list (filters + page). */
export function sessionListKey(s: SessionSearch): string {
  return `sessions:${s.source}|${s.project}|${s.agent}|${s.provider}:${s.page}`;
}