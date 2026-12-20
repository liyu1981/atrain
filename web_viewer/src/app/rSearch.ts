// The single URL schema of the archive viewer: /r?repo=…&ref=…&tab=…
// `repo` is a GitHub URL or `owner/repo`; `ref` should be the specific
// commit hash we have cached, not a relative ref like HEAD.
import type { SessionTab } from '~/app/sessionSearch';

export type ArchiveTab = 'timeline' | 'stats' | 'sessions' | 'commits' | 'assistant';

export interface RSearch {
  /** GitHub repo URL or `owner/repo`. */
  repo?: string;
  /** Archive ref — a specific hash from the cache. */
  ref?: string;
  /**
   * Branch/tag the archive was loaded from (doc/web-viewer-branch-plan).
   * Display-only: `ref` stays the pinned sha, but the branch name is kept
   * so the cache meta can remember its source and Update can follow it.
   */
  branch?: string;
  /**
   * Update flow: a stale ref to evict once the sync of `ref` succeeds (set by
   * the home page's Update button), then dropped from the URL.
   */
  replace?: string;
  tab?: ArchiveTab;
  // sessions tab
  /** Open session id (right pane); absent = "pick a session". */
  session?: string;
  /** Message id to anchor to: the viewer scrolls to and selects it. */
  msg?: string;
  /** Commas-separated commit shas to preselect in the Commits tab
   *  (written by search-result cross-links). */
  sel?: string;
  source?: string;
  project?: string;
  provider?: string;
  /** Registered committer hash (manifest author) filter. */
  committer?: string;
  page?: number;
  /** Right-pane tab of the open session. */
  stab?: SessionTab;
  // search dialog
  q?: string;
  role?: string;
  kind?: string;
}

export const ARCHIVE_TABS: ArchiveTab[] = ['timeline', 'stats', 'sessions', 'commits', 'assistant'];

const SESSION_TABS: SessionTab[] = ['messages', 'events', 'meta'];

/**
 * Normalize raw query params: every view-state field gets its default (so
 * readers can rely on them at runtime), while the type stays all-optional so
 * navigations may pass partial search objects.
 */
export function parseRSearch(search: Record<string, unknown>): RSearch {
  const str = (v: unknown, fallback = '') => (typeof v === 'string' ? v : fallback);
  const page = Number(search.page);
  const tab = str(search.tab) as ArchiveTab;
  const stab = str(search.stab) as SessionTab;
  return {
    repo: str(search.repo) || undefined,
    ref: str(search.ref) || undefined,
    branch: str(search.branch) || undefined,
    replace: str(search.replace) || undefined,
    // Unknown or retired values (e.g. the old `dashboard`/`search`) fall
    // back to the first tab.
    tab: ARCHIVE_TABS.includes(tab) ? tab : ARCHIVE_TABS[0],
    session: str(search.session) || undefined,
    msg: str(search.msg) || undefined,
    source: str(search.source),
    project: str(search.project),
    provider: str(search.provider),
    committer: str(search.committer) || undefined,
    page: Number.isFinite(page) && page > 0 ? page : 0,
    stab: SESSION_TABS.includes(stab) ? stab : 'messages',
    q: str(search.q),
    role: str(search.role),
    kind: str(search.kind),
  };
}
