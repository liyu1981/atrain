import { describe, expect, it } from 'vitest';
import {
  diffSessions,
  parseAnnotations,
  sessionSignature,
  summarizeSession,
} from '../src/app/webmcp';
import type { SessionDetail } from '../src/db/queries';

function detail(
  messages: Array<{ role: string; tools?: string[]; text?: string }>,
): SessionDetail {
  return {
    session: {
      id: 's0',
      shard_id: 'sh0',
      source_kind: 'pig',
      project_id: null,
      title: 't',
      cwd: null,
      agent: null,
      model_provider: null,
      model_id: null,
      started_at: 0,
      ended_at: null,
      tokens_json: null,
      cost_usd: null,
      record_count: 0,
      message_count: messages.length,
      external_id: null,
      parent_session_id: null,
      root_session_id: null,
      raw_path: null,
      raw_hash: null,
      session_hash: 'h',
      imported_at: 0,
    },
    messages: messages.map((m, i) => ({
      id: `m${i}`,
      session_id: 's0',
      external_id: null,
      seq: i,
      parent_id: null,
      role: m.role,
      timestamp: 0,
      model_provider: null,
      model_id: null,
      stop_reason: null,
      duration_ms: null,
      input_tokens: null,
      output_tokens: null,
      cache_read_tokens: null,
      cache_write_tokens: null,
      reasoning_tokens: null,
      total_tokens: null,
      cost_usd: null,
      response_id: null,
      metadata_json: null,
      parts: (m.tools ?? []).map((tool, j) => ({
        id: `p${i}-${j}`,
        message_id: `m${i}`,
        session_id: 's0',
        seq: j,
        kind: 'tool_call',
        text: m.text ?? null,
        media_id: null,
        tool_call_id: null,
        tool_name: tool,
        tool_args_json: null,
        is_error: null,
        duration_ms: null,
        metadata_json: null,
      })),
    })),
    events: [],
  };
}

describe('webmcp archive tools', () => {
  it('signatures carry role plus called tools', () => {
    const sig = sessionSignature(
      detail([
        { role: 'user' },
        { role: 'assistant', tools: ['bash', 'read'] },
      ]),
    );
    expect(sig).toEqual(['user', 'assistant[bash+read]']);
  });

  it('diffs positionally and by tool multiset', () => {
    const a = sessionSignature(detail([{ role: 'user' }, { role: 'assistant', tools: ['bash'] }]));
    const b = sessionSignature(
      detail([{ role: 'user' }, { role: 'assistant', tools: ['bash', 'write'] }, { role: 'assistant' }]),
    );
    const d = diffSessions(a, b);
    expect(d.positional).toEqual([
      { index: 1, a: 'assistant[bash]', b: 'assistant[bash+write]' },
      { index: 2, a: null, b: 'assistant' },
    ]);
    expect(d.tools_a).toEqual({ bash: 1 });
    expect(d.tools_b).toEqual({ bash: 1, write: 1 });
    expect(d.tool_delta).toEqual({ write: 1 });
  });

  it('parses annotations tolerantly, later lines win', () => {
    const text = [
      JSON.stringify({ id: 'a1', session_id: 's0', kind: 'tag', value: 'x', created_at: 1 }),
      '',
      'not json',
      JSON.stringify({ id: 'a2', session_id: 's1', kind: 'note', value: 'y', created_at: 2 }),
      JSON.stringify({ id: 'a1', session_id: 's0', kind: 'tag', value: 'x2', created_at: 3 }),
    ].join('\n');
    expect(parseAnnotations(text)).toEqual([
      { id: 'a1', session_id: 's0', kind: 'tag', value: 'x2', created_at: 3 },
      { id: 'a2', session_id: 's1', kind: 'note', value: 'y', created_at: 2 },
    ]);
    expect(parseAnnotations(null)).toEqual([]);
  });

  it('summarize truncates long part text and flags caps', () => {
    const long = 'w'.repeat(3000);
    const s = summarizeSession(detail([{ role: 'user', tools: ['noop'], text: long }])) as {
      messages: Array<{ parts: Array<{ text: string | null }> }>;
      truncated: boolean;
    };
    expect(s.messages[0].parts[0].text).toHaveLength(1201);
    expect(s.truncated).toBe(false);
  });
});