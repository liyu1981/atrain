import { describe, expect, it } from 'vitest';
import { buildGraphLayout, type GitCommit } from '../src/app/gitGraph';

function commit(hash: string, parents: string[]): GitCommit {
  return {
    hash,
    parents,
    author: 'a',
    date: 0,
    message: hash,
    heads: [],
    tags: [],
    remotes: [],
    stash: null,
  };
}

describe('buildGraphLayout', () => {
  it('places a merge graph on lanes without hanging', () => {
    // Topological order: children before parents (the contract the lane
    // search relies on; violating it previously re-entered forever).
    const commits = [
      commit('c1', ['p1', 'p2']),
      commit('p1', ['g']),
      commit('p2', ['g']),
      commit('g', []),
    ];
    const layout = buildGraphLayout(commits, { x: 16, y: 50, offsetX: 10, offsetY: 25 });
    expect(layout.nodes).toHaveLength(4);
    expect(layout.edges.length).toBeGreaterThan(0);
    expect(layout.height).toBeGreaterThan(0);
    // merge fan-out needs at least two lanes
    expect(new Set(layout.nodes.map((n) => n.x)).size).toBeGreaterThan(1);
  });

  it('handles a linear chain', () => {
    const commits = [commit('a', ['b']), commit('b', [])];
    const layout = buildGraphLayout(commits, { x: 16, y: 50, offsetX: 10, offsetY: 25 });
    expect(layout.nodes).toHaveLength(2);
    expect(layout.edges.length).toBeGreaterThan(0);
  });

  it('returns an empty layout for no commits', () => {
    const layout = buildGraphLayout([], { x: 16, y: 50, offsetX: 10, offsetY: 25 });
    expect(layout.nodes).toHaveLength(0);
    expect(layout.edges).toHaveLength(0);
  });
});