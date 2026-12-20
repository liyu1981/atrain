// Expose the read-only archive surface to on-page AI agents through WebMCP
// (`document.modelContext`), which ReAgent auto-detects and refreshes on
// `toolchange` (see https://liyu1981.github.io/reagent/docs/webmcp). The
// tools answer from the locally cached SQLite projection — no network, keys
// and conversations never leave the browser.
//
// Tool names mirror the CLI's read-only subcommands: ls, search, show, stats,
// diff, annotations. Mutating CLI features (seal, repair, commit, …) are
// deliberately not exposed.
import { installWebMCP } from '@w3c/webmcp-polyfill';
import {
  getOverview,
  getStats,
  getSession,
  listSessions,
  searchParts,
  type SessionDetail,
} from '~/db/queries';
import type { MemoryDatabase } from '~/db/sqlite';
import type { RepoStore } from '~/storage/repoStore';

/** Minimal structural types for the WebMCP draft API (not in TS DOM lib). */
export interface McpTool {
  name: string;
  title?: string;
  description?: string;
  inputSchema?: Record<string, unknown>;
  execute: (input: Record<string, unknown>) => unknown;
}
interface McpContext {
  registerTool(tool: McpTool, opts?: { signal?: AbortSignal }): Promise<unknown>;
}
type DocumentWithMcp = Document & { modelContext?: McpContext };

/** The open archive the tools read from. */
export interface ArchiveHandle {
  db: MemoryDatabase;
  store: RepoStore;
  /** `host/owner/repo@ref` label echoed back in results. */
  label: string;
  /** `host/owner/repo` — the viewer URL `repo` param for deep links. */
  repo: string;
  /** Pinned archive sha — the viewer URL `ref` param for deep links. */
  ref: string;
}

/**
 * Make sure a `document.modelContext` exists (native WebMCP where the browser
 * ships it, else the W3C polyfill). Returns false outside a secure context —
 * WebMCP is only available there.
 */
export function ensureWebMcp(): boolean {
  if (typeof window === 'undefined' || !window.isSecureContext) return false;
  const doc = document as DocumentWithMcp;
  if (!doc.modelContext) installWebMCP();
  return Boolean((document as DocumentWithMcp).modelContext);
}

const str = (v: unknown): string | undefined =>
  typeof v === 'string' && v.trim() ? v.trim() : undefined;
const num = (v: unknown): number | undefined =>
  typeof v === 'number' && Number.isFinite(v) ? v : undefined;

const SNIPPET_CHARS = 1200;
const SHOW_MESSAGES_CAP = 200;

/** Trim a session timeline down to something an agent can actually read. */
export function summarizeSession(detail: SessionDetail): Record<string, unknown> {
  return {
    session: detail.session,
    message_count: detail.messages.length,
    event_count: detail.events.length,
    messages: detail.messages.slice(0, SHOW_MESSAGES_CAP).map((m) => ({
      seq: m.seq,
      role: m.role,
      timestamp: m.timestamp,
      model_id: m.model_id,
      parts: m.parts.map((p) => ({
        seq: p.seq,
        kind: p.kind,
        tool_name: p.tool_name,
        tool_call_id: p.tool_call_id,
        is_error: p.is_error,
        text: p.text && p.text.length > SNIPPET_CHARS
          ? `${p.text.slice(0, SNIPPET_CHARS)}…`
          : p.text,
      })),
    })),
    truncated: detail.messages.length > SHOW_MESSAGES_CAP,
  };
}

/** One structural signature per message: role plus the tools it called. */
export function sessionSignature(detail: SessionDetail): string[] {
  return detail.messages.map((m) => {
    const tools = m.parts
      .map((p) => p.tool_name)
      .filter((t): t is string => Boolean(t));
    return tools.length ? `${m.role}[${tools.join('+')}]` : m.role;
  });
}

/**
 * Structural diff of two session signatures (the CLI's `diff` compares
 * turn/tool structure): positional mismatches plus a tool-call multiset diff.
 */
export function diffSessions(
  a: string[],
  b: string[],
  cap = 50,
): { positional: Array<{ index: number; a: string | null; b: string | null }>; tools_a: Record<string, number>; tools_b: Record<string, number>; tool_delta: Record<string, number> } {
  const positional: Array<{ index: number; a: string | null; b: string | null }> = [];
  const n = Math.max(a.length, b.length);
  for (let i = 0; i < n && positional.length < cap; i += 1) {
    if (a[i] !== b[i]) positional.push({ index: i, a: a[i] ?? null, b: b[i] ?? null });
  }
  const counts = (sigs: string[]): Record<string, number> => {
    const out: Record<string, number> = {};
    for (const s of sigs) {
      const inner = s.match(/^\w+\[(.*)\]$/)?.[1];
      if (!inner) continue;
      for (const t of inner.split('+')) out[t] = (out[t] ?? 0) + 1;
    }
    return out;
  };
  const tools_a = counts(a);
  const tools_b = counts(b);
  const tool_delta: Record<string, number> = {};
  for (const [t, n] of Object.entries({ ...tools_a, ...tools_b })) {
    const d = (tools_b[t] ?? 0) - (tools_a[t] ?? 0);
    if (d !== 0) tool_delta[t] = d;
  }
  return { positional, tools_a, tools_b, tool_delta };
}

/** Parse `annotations.jsonl` lines (later lines win on duplicate ids). */
export function parseAnnotations(text: string | null): Array<{
  id?: string;
  session_id?: string;
  kind?: string;
  value?: string;
  created_at?: number;
}> {
  if (!text) return [];
  type Annotation = {
    id?: string;
    session_id?: string;
    kind?: string;
    value?: string;
    created_at?: number;
  };
  const out: Annotation[] = [];
  const indexOfId = new Map<string, number>();
  for (const line of text.split('\n')) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    try {
      const entry = JSON.parse(trimmed) as Record<string, unknown>;
      const id = typeof entry.id === 'string' ? entry.id : undefined;
      const ann: Annotation = {
        id,
        session_id: typeof entry.session_id === 'string' ? entry.session_id : undefined,
        kind: typeof entry.kind === 'string' ? entry.kind : undefined,
        value: typeof entry.value === 'string' ? entry.value : undefined,
        created_at: typeof entry.created_at === 'number' ? entry.created_at : undefined,
      };
      const at = id ? indexOfId.get(id) : undefined;
      if (at !== undefined) out[at] = ann; // later lines win on duplicate ids
      else {
        if (id) indexOfId.set(id, out.length);
        out.push(ann);
      }
    } catch {
      // skip corrupt lines, like the CLI's tolerant reader
    }
  }
  return out;
}

/**
 * Register the atrain archive tools on the page's model context. Returns a
 * cleanup function (aborts every registration); safe to call when WebMCP is
 * unavailable (no-op).
 */
export function registerAtrainWebMcp(archive: ArchiveHandle): () => void {
  if (!ensureWebMcp()) return () => {};
  const ctx = (document as DocumentWithMcp).modelContext;
  if (!ctx) return () => {};
  const ac = new AbortController();
  const signal = { signal: ac.signal };
  const { db, store, label } = archive;

  const tools: McpTool[] = [
    {
      name: 'atrain_ls',
      title: 'List archive sessions',
      description:
        'List sessions in the open atrain archive, newest first, with optional filters (source_kind, project_id, model_provider, model_id).',
      inputSchema: {
        type: 'object',
        properties: {
          limit: { type: 'number', description: 'Max sessions to return (<=500).' },
          offset: { type: 'number' },
          source_kind: { type: 'string' },
          project_id: { type: 'string' },
          model_provider: { type: 'string' },
          model_id: { type: 'string' },
        },
      },
      execute: async (input) => {
        const { rows, total } = await listSessions(db, {
          limit: num(input.limit),
          offset: num(input.offset),
          filter: {
            source_kind: str(input.source_kind),
            project_id: str(input.project_id),
            model_provider: str(input.model_provider),
            model_id: str(input.model_id),
          },
        });
        return { archive: label, total, returned: rows.length, sessions: rows };
      },
    },
    {
      name: 'atrain_search',
      title: 'Full-text search the archive',
      description:
        'Full-text search over indexed part text and tool names (FTS5). Returns ranked snippets with session ids.',
      inputSchema: {
        type: 'object',
        properties: {
          query: { type: 'string', description: 'Words to search for (literal).' },
          limit: { type: 'number' },
          session_id: { type: 'string', description: 'Restrict to one session.' },
          role: { type: 'string' },
          kind: { type: 'string', description: 'Part kind, e.g. tool_call.' },
        },
        required: ['query'],
      },
      execute: async (input) => {
        const query = str(input.query);
        if (!query) return { error: 'query is required' };
        const hits = await searchParts(db, {
          query,
          limit: num(input.limit),
          session_id: str(input.session_id),
          role: str(input.role),
          kind: str(input.kind),
        });
        return { archive: label, query, hits };
      },
    },
    {
      name: 'atrain_show',
      title: 'Show one session',
      description:
        "Show one session's metadata and timeline (messages with their parts; long texts are truncated).",
      inputSchema: {
        type: 'object',
        properties: { session_id: { type: 'string' } },
        required: ['session_id'],
      },
      execute: async (input) => {
        const sessionId = str(input.session_id);
        if (!sessionId) return { error: 'session_id is required' };
        const detail = await getSession(db, sessionId);
        if (!detail) return { error: `unknown session: ${sessionId}`, archive: label };
        return { archive: label, ...summarizeSession(detail) };
      },
    },
    {
      name: 'atrain_stats',
      title: 'Archive statistics',
      description:
        'Archive statistics: shard/session/message/part/event totals, tokens, cost, and per-source/model/day rollups.',
      inputSchema: { type: 'object', properties: {} },
      execute: async () => ({
        archive: label,
        overview: await getOverview(db),
        stats: await getStats(db),
      }),
    },
    {
      name: 'atrain_diff',
      title: 'Diff two sessions',
      description:
        'Compare two sessions by turn/tool structure: positional role/tool signature differences plus a tool-call count delta.',
      inputSchema: {
        type: 'object',
        properties: {
          session_a: { type: 'string' },
          session_b: { type: 'string' },
        },
        required: ['session_a', 'session_b'],
      },
      execute: async (input) => {
        const a = str(input.session_a);
        const b = str(input.session_b);
        if (!a || !b) return { error: 'session_a and session_b are required' };
        const [da, dbb] = await Promise.all([getSession(db, a), getSession(db, b)]);
        if (!da) return { error: `unknown session: ${a}`, archive: label };
        if (!dbb) return { error: `unknown session: ${b}`, archive: label };
        return {
          archive: label,
          a: { id: da.session.id, title: da.session.title, messages: da.messages.length },
          b: { id: dbb.session.id, title: dbb.session.title, messages: dbb.messages.length },
          ...diffSessions(sessionSignature(da), sessionSignature(dbb)),
        };
      },
    },
    {
      name: 'atrain_annotations',
      title: 'List annotations',
      description:
        'List tags/notes recorded for sessions (annotations.jsonl), optionally filtered by session_id.',
      inputSchema: {
        type: 'object',
        properties: { session_id: { type: 'string' } },
      },
      execute: async (input) => {
        const sessionId = str(input.session_id);
        const all = parseAnnotations(await store.readCatalog('annotations'));
        const entries = sessionId
          ? all.filter((e) => e.session_id === sessionId)
          : all;
        return { archive: label, total: entries.length, annotations: entries };
      },
    },
    {
      name: 'atrain_link',
      title: 'Build an in-app link to a session or message',
      description:
        'Validate a session id (and optionally a message id) and return the markdown link to embed in replies; atrain:// links open inside the viewer instead of a new tab.',
      inputSchema: {
        type: 'object',
        properties: {
          session_id: { type: 'string' },
          message_id: { type: 'string', description: 'Optional message within the session.' },
        },
        required: ['session_id'],
      },
      execute: async (input) => {
        const sid = str(input.session_id);
        if (!sid) return { error: 'session_id is required' };
        const detail = await getSession(db, sid);
        if (!detail) return { error: `unknown session: ${sid}`, archive: label };
        const mid = str(input.message_id);
        if (mid && !detail.messages.some((m) => m.id === mid)) {
          return { error: `unknown message: ${mid} in session ${sid}`, archive: label };
        }
        // A plain http(s) deep link into the viewer; the assistant renderer
        // turns same-origin /r links into in-app navigations on click.
        const qs = new URLSearchParams({
          repo: archive.repo,
          ref: archive.ref,
          tab: 'sessions',
          session: sid,
        });
        if (mid) qs.set('msg', mid);
        const base = import.meta.env.BASE_URL.endsWith('/')
          ? import.meta.env.BASE_URL
          : `${import.meta.env.BASE_URL}/`;
        const origin = typeof window !== 'undefined' ? window.location.origin : '';
        const link = `${origin}${base}r?${qs.toString()}`;
        return {
          archive: label,
          session_id: sid,
          message_id: mid || undefined,
          markdown: mid ? `[message ${mid}](${link})` : `[session ${sid}](${link})`,
        };
      },
    },
  ];

  for (const tool of tools) {
    void ctx.registerTool(tool, signal).catch(() => {
      // A rejected registration (e.g. invalid schema in a future draft) must
      // not take the viewer down.
    });
  }
  return () => ac.abort();
}