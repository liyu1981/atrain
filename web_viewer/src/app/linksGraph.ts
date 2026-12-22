// Pure graph builder for the Links view: commit → message → session columns.
// No DOM, no fetching — parsing and ordering live here so they stay testable.
import { parseJsonl } from '../hosts';
import { normalizeModelFields } from '../utils/model';

export interface LinksMention {
  token: string;
  form: string;
  sha: string | null;
  kind: string;
}

export interface RawCommitLine {
  sha: string;
  subject?: string;
  /** ISO-8601 commit date, stamped by `atrain links`; absent in old maps. */
  date?: string;
  /** Parent shas, stamped by `atrain links`; absent in old maps. */
  parents?: string[];
  messages?: Array<string | LinkMessageRef>;
}

export interface LinkMessageRef {
  session_id: string;
  message_id: string;
}

export interface RawMessageLine {
  message_id: string;
  session_id?: string | null;
  mentions?: LinksMention[];
}

/** Session catalog row fields the graph needs (title/harness/model). */
export interface SessionInfo {
  session_id: string;
  title?: string | null;
  source_kind?: string | null;
  model_provider?: string | null;
  model_id?: string | null;
}

export interface CommitNode {
  sha: string;
  subject: string;
  date: string | null;
  parents: string[];
  messages: string[];
}

export interface MessageNode {
  /** Adapter/canonical message ID, scoped to `session`. */
  id: string;
  /** Composite graph identity, encoded from session and source message ID. */
  key: string;
  session: string | null;
  mentions: LinksMention[];
}

export function linkMessageKey(sessionId: string, messageId: string): string {
  return `${sessionId}\0${messageId}`;
}

export interface SessionNode {
  id: string;
  title: string | null;
  harness: string;
  model: string | null;
  count: number;
}

export interface LinksEdge {
  commit: string;
  message: string;
  session: string | null;
}

export interface LinksGraph {
  commits: CommitNode[];
  /** Ordered by session lane, then message id. */
  messages: MessageNode[];
  /** Ordered by message count desc, then id. */
  sessions: SessionNode[];
  edges: LinksEdge[];
  messageIndex: Map<string, MessageNode>;
  sessionIndex: Map<string, SessionNode>;
}

/** One color per harness; unknown harnesses fall back to slate. */
export const HARNESS_COLORS: Record<string, string> = {
  pi: '#f97316',
  pig: '#ef4444',
  codex: '#ec4899',
  'claude-code': '#f59e0b',
  'deepseek-harness': '#a855f7',
  antigravity: '#6366f1',
  opencode: '#0ea5e9',
};

export const UNKNOWN_COLOR = '#64748b';

export function harnessColor(kind: string | null | undefined): string {
  if (!kind) return UNKNOWN_COLOR;
  return HARNESS_COLORS[kind] ?? UNKNOWN_COLOR;
}

/** Categorical palette for model coloring (stable by sorted model id). */
export const MODEL_PALETTE = [
  '#f97316',
  '#ef4444',
  '#ec4899',
  '#f59e0b',
  '#a855f7',
  '#6366f1',
  '#0ea5e9',
  '#14b8a6',
  '#84cc16',
  '#64748b',
];

/** Stable palette rank per model id (sorted first-appearance order). */
export function modelRanks(sessions: SessionNode[]): Map<string, number> {
  const seen: string[] = [];
  for (const s of sessions) {
    if (s.model && !seen.includes(s.model)) seen.push(s.model);
  }
  const out = new Map<string, number>();
  seen.forEach((m, i) => out.set(m, i));
  return out;
}

export function modelColor(
  model: string | null | undefined,
  ranks: Map<string, number>,
): string {
  if (!model) return UNKNOWN_COLOR;
  const rank = ranks.get(model);
  if (rank === undefined) return UNKNOWN_COLOR;
  return MODEL_PALETTE[rank % MODEL_PALETTE.length];
}

/**
 * Build the 3-column graph. Commits keep only messages that exist in the
 * forward map; sessions merge catalog metadata with ids referenced by
 * messages (catalog-missing sessions get an `unknown` harness).
 */
export function buildLinksGraph(
  commitText: string | null,
  messageText: string | null,
  catalog: SessionInfo[],
): LinksGraph {
  return assembleLinksGraph(
    commitText ? parseJsonl<RawCommitLine>(commitText) : [],
    messageText ? parseJsonl<RawMessageLine>(messageText) : [],
    catalog,
  );
}

/** Graph assembly from already-decoded rows (e.g. queried from the archive
 *  SQLite DB instead of freshly parsed JSONL). */
export function assembleLinksGraph(
  rawCommits: RawCommitLine[],
  rawMessages: RawMessageLine[],
  catalog: SessionInfo[],
): LinksGraph {

  const messageIndex = new Map<string, MessageNode>();
  const legacyMessageKeys = new Map<string, string | null>();
  for (const m of rawMessages) {
    if (typeof m.message_id !== 'string') continue;
    const session = m.session_id ?? null;
    const key = linkMessageKey(session ?? '', m.message_id);
    messageIndex.set(key, { id: m.message_id, key, session, mentions: m.mentions ?? [] });
    const prior = legacyMessageKeys.get(m.message_id);
    legacyMessageKeys.set(m.message_id, prior === undefined || prior === key ? key : null);
  }

  const resolveMessageRef = (ref: string | LinkMessageRef): string | null => {
    if (typeof ref === 'string') return legacyMessageKeys.get(ref) ?? null;
    return linkMessageKey(ref.session_id, ref.message_id);
  };
  const commits: CommitNode[] = rawCommits
    .filter((c) => typeof c.sha === 'string' && (c.messages?.length ?? 0) > 0)
    .map((c) => ({
      sha: c.sha,
      subject: c.subject ?? '',
      date: typeof c.date === 'string' ? c.date : null,
      parents: Array.isArray(c.parents)
        ? c.parents.filter((x): x is string => typeof x === 'string')
        : [],
      messages: (c.messages ?? []).map(resolveMessageRef).filter((x): x is string => x !== null),
    }));
  // Newest commit first when the map carries dates (all rows dated); older
  // maps keep their file order, which `atrain links` already wrote newest-
  // first.
  if (commits.length > 0 && commits.every((c) => c.date !== null)) {
    commits.sort(
      (a, b) =>
        (b.date as string).localeCompare(a.date as string) || a.sha.localeCompare(b.sha),
    );
  }

  const catalogIndex = new Map(catalog.map((s) => [s.session_id, s]));

  // Session nodes: catalog rows that carry messages, plus referenced ids
  // without catalog metadata.
  const counts = new Map<string, number>();
  for (const m of messageIndex.values()) {
    if (m.session) counts.set(m.session, (counts.get(m.session) ?? 0) + 1);
  }
  const sessions: SessionNode[] = [];
  const sessionIndex = new Map<string, SessionNode>();
  const pushSession = (id: string) => {
    const info = catalogIndex.get(id);
    const [, modelId] = info
      ? normalizeModelFields(info.model_provider, info.model_id)
      : [null, null];
    const node: SessionNode = {
      id,
      title: info?.title ?? null,
      harness: info?.source_kind ?? 'unknown',
      model: modelId,
      count: counts.get(id) ?? 0,
    };
    sessionIndex.set(id, node);
    sessions.push(node);
  };
  // Only sessions that actually carry linked messages appear as columns.
  for (const id of counts.keys()) pushSession(id);
  sessions.sort((a, b) => b.count - a.count || a.id.localeCompare(b.id));

  // Messages ordered by their session lane, then id.
  const lane = new Map(sessions.map((s, i) => [s.id, i]));
  const messages = [...messageIndex.values()].sort((a, b) => {
    const la = a.session ? (lane.get(a.session) ?? Number.MAX_SAFE_INTEGER) : -1;
    const lb = b.session ? (lane.get(b.session) ?? Number.MAX_SAFE_INTEGER) : -1;
    if (la !== lb) return la - lb;
    return a.id.localeCompare(b.id) || a.key.localeCompare(b.key);
  });

  const edges: LinksEdge[] = [];
  for (const c of commits) {
    for (const mid of c.messages) {
      const m = messageIndex.get(mid);
      if (m) edges.push({ commit: c.sha, message: mid, session: m.session });
    }
  }

  return { commits, messages, sessions, edges, messageIndex, sessionIndex };
}
