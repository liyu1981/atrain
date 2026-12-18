import { describe, expect, it } from 'vitest';
import {
  buildLinksGraph,
  harnessColor,
  linkMessageKey,
  modelColor,
  modelRanks,
  UNKNOWN_COLOR,
} from '../src/app/linksGraph';

const COMMIT_TEXT = [
  JSON.stringify({ sha: 'bbb', subject: 'second', messages: ['m-2', 'm-1', 'missing'] }),
  JSON.stringify({ sha: 'aaa', subject: 'first', messages: ['m-1'] }),
  JSON.stringify({ sha: 'ccc', subject: 'empty', messages: [] }),
].join('\n');

const MESSAGE_TEXT = [
  JSON.stringify({
    message_id: 'm-1',
    session_id: 's-2',
    mentions: [{ token: 'aaa', form: 'short', sha: 'aaa', kind: 'text' }],
  }),
  JSON.stringify({ message_id: 'm-2', session_id: 's-1', mentions: [] }),
].join('\n');

const CATALOG = [
  { session_id: 's-1', title: 'one', source_kind: 'pi', model_id: 'gpt-5' },
  { session_id: 's-2', title: 'two', source_kind: 'codex', model_id: 'gpt-5' },
];

describe('buildLinksGraph', () => {
  it('drops empty commits and keeps file order when undated', () => {
    const g = buildLinksGraph(COMMIT_TEXT, MESSAGE_TEXT, CATALOG);
    expect(g.commits.map((c) => c.sha)).toEqual(['bbb', 'aaa']);
    expect(g.commits[0].date).toBeNull();
    expect(g.commits[0].parents).toEqual([]);
  });

  it('orders dated commits newest-first', () => {
    const dated = [
      JSON.stringify({ sha: 'aaa', subject: 'old', date: '2026-01-01T00:00:00Z', messages: ['m-1'] }),
      JSON.stringify({ sha: 'bbb', subject: 'new', date: '2026-03-01T00:00:00Z', messages: ['m-2'] }),
      JSON.stringify({ sha: 'ccc', subject: 'mid', date: '2026-02-01T00:00:00Z', messages: ['m-1'] }),
    ].join('\n');
    const g = buildLinksGraph(dated, MESSAGE_TEXT, CATALOG);
    expect(g.commits.map((c) => c.sha)).toEqual(['bbb', 'ccc', 'aaa']);
  });

  it('keeps edges only for messages that exist', () => {
    const g = buildLinksGraph(COMMIT_TEXT, MESSAGE_TEXT, CATALOG);
    // Edge order follows the (file-order) commit list, then each commit's
    // message list order.
    expect(g.edges).toEqual([
      { commit: 'bbb', message: linkMessageKey('s-1', 'm-2'), session: 's-1' },
      { commit: 'bbb', message: linkMessageKey('s-2', 'm-1'), session: 's-2' },
      { commit: 'aaa', message: linkMessageKey('s-2', 'm-1'), session: 's-2' },
    ]);
  });

  it('orders messages by session lane then id', () => {
    const g = buildLinksGraph(COMMIT_TEXT, MESSAGE_TEXT, CATALOG);
    expect(g.messages.map((m) => m.id)).toEqual(['m-2', 'm-1']);
    expect(g.sessions.map((s) => s.id)).toEqual(['s-1', 's-2']);
    expect(g.sessions.every((s) => s.count === 1)).toBe(true);
  });

  it('handles missing map files as an empty graph', () => {
    const g = buildLinksGraph(null, null, CATALOG);
    expect(g.commits).toEqual([]);
    expect(g.messages).toEqual([]);
    expect(g.sessions).toEqual([]);
    expect(g.edges).toEqual([]);
  });
});

describe('session colors', () => {
  it('maps harnesses to fixed colors with a slate fallback', () => {
    expect(harnessColor('codex')).not.toBe(harnessColor('pi'));
    expect(harnessColor('deepseek-harness')).toBe('#a855f7');
    expect(harnessColor('some-future-harness')).toBe(UNKNOWN_COLOR);
    expect(harnessColor(null)).toBe(UNKNOWN_COLOR);
  });

  it('assigns a stable palette rank per model', () => {
    const commits = JSON.stringify({ sha: 'x', subject: 's', messages: ['m-8', 'm-9'] });
    const messages = [
      JSON.stringify({ message_id: 'm-8', session_id: 's-1', mentions: [] }),
      JSON.stringify({ message_id: 'm-9', session_id: 's-3', mentions: [] }),
    ].join('\n');
    const g = buildLinksGraph(commits, messages, [
      { session_id: 's-1', title: 'one', source_kind: 'pi', model_id: 'gpt-5' },
      { session_id: 's-3', title: 'three', source_kind: 'pi', model_id: 'deepseek-v4-pro' },
    ]);
    const ranks = modelRanks(g.sessions);
    expect(ranks.get('gpt-5')).toBe(0);
    expect(ranks.get('deepseek-v4-pro')).toBe(1);
    expect(modelColor('gpt-5', ranks)).not.toBe(modelColor('deepseek-v4-pro', ranks));
    expect(modelColor(null, ranks)).toBe(UNKNOWN_COLOR);
  });
});
