// Git-graph gutter for the Commits tab: lane assignment + curved child→parent
// ribbons.
//
// Earlier revisions ported vscode-git-graph's branch algorithm (MIT). It never
// terminated reliably on our partial commit maps (merge scans that re-enter
// forever, OOMing the tab), so it is replaced by a small lane algorithm that
// cannot loop: lanes are assigned lazily at link time, in any commit order.
//
// Rules (child-first or parent-first, both work):
// - a commit with parents inherits the lane of its first parent; if that
//   parent has no lane yet (first link seen so far), the parent gets a fresh
//   one and the child follows it;
// - extra (merge) parents get fresh lanes, so their ribbons curve into the
//   merge node;
// - parents already laned from another child keep their lane, which is what
//   makes a branch line continue straight through generations.
/// Lane palette (15 hues, cycled): warm-first, theme-neutral.
export const GRAPH_COLORS = [
  '#4f7cff',
  '#eab308',
  '#10b981',
  '#f97316',
  '#8b5cf6',
  '#ef4444',
  '#14b8a6',
  '#ec4899',
  '#84cc16',
  '#0ea5e9',
  '#a855f7',
  '#f59e0b',
  '#22c55e',
  '#e11d48',
  '#6366f1',
];

export interface GitCommit {
  hash: string;
  parents: string[];
  author: string;
  date: number;
  message: string;
  heads: string[];
  tags: string[];
  remotes: string[];
  stash: string | null;
}

export interface GraphNode {
  id: number;
  hash: string;
  x: number;
  y: number;
  color: string;
  isCurrent: boolean;
  isStash: boolean;
  isCommitted: boolean;
}

export interface GraphEdge {
  path: string;
  color: string;
  isCommitted: boolean;
}

export interface GraphLayout {
  nodes: GraphNode[];
  edges: GraphEdge[];
  /** Branch (lane) name → colour, kept for the legend chips. */
  branchColors: Record<string, string>;
  width: number;
  height: number;
}

export interface GridConfig {
  x: number;
  y: number;
  offsetX: number;
  offsetY: number;
}

/**
 * Lane layout for `commits` (any order as long as rows render in the same
 * order; parents merely need to exist in the list to be linked).
 */
export function buildGraphLayout(commits: GitCommit[], grid: GridConfig): GraphLayout {
  const known = new Set(commits.map((c) => c.hash));
  const laneOf = new Map<string, number>();
  let freeLane = 0;
  const freshLane = () => freeLane++;

  for (const c of commits) {
    const parents = (c.parents ?? []).filter((p) => known.has(p));
    if (!laneOf.has(c.hash)) {
      if (parents.length === 0) {
        laneOf.set(c.hash, freshLane());
      } else {
        const first = parents[0];
        if (!laneOf.has(first)) laneOf.set(first, freshLane());
        laneOf.set(c.hash, laneOf.get(first) as number);
      }
    }
    // Unlaned parents take the commit's lane when it is the first-parent line
    // (straight continuation) and a fresh lane otherwise (merge fan-in).
    parents.forEach((p, idx) => {
      if (laneOf.has(p)) return;
      laneOf.set(p, idx === 0 ? (laneOf.get(c.hash) as number) : freshLane());
    });
  }

  const indexOf = new Map(commits.map((c, i) => [c.hash, i] as const));
  const laneX = (lane: number) => grid.offsetX + lane * grid.x + grid.x / 2;
  const laneColor = (lane: number) => GRAPH_COLORS[lane % GRAPH_COLORS.length];
  const branchColors: Record<string, string> = {};
  for (const lane of laneOf.values()) {
    branchColors[`lane-${lane}`] = laneColor(lane);
  }

  const nodes: GraphNode[] = [];
  const edges: GraphEdge[] = [];
  commits.forEach((c, i) => {
    const y = grid.offsetY + i * grid.y;
    const lane = laneOf.get(c.hash) ?? 0;
    const x = laneX(lane);
    nodes.push({
      id: i,
      hash: c.hash,
      x,
      y,
      color: laneColor(lane),
      isCurrent: false,
      isStash: false,
      isCommitted: true,
    });
    for (const p of c.parents ?? []) {
      if (!known.has(p)) continue;
      const pi = indexOf.get(p);
      if (pi === undefined) continue;
      const py = grid.offsetY + pi * grid.y;
      const px = laneX(laneOf.get(p) ?? 0);
      const midY = (y + py) / 2;
      edges.push({
        path: `M ${x} ${y} C ${x} ${midY}, ${px} ${midY}, ${px} ${py}`,
        color: laneColor(lane),
        isCommitted: true,
      });
    }
  });

  const width = grid.offsetX * 2 + Math.max(freeLane, 1) * grid.x;
  const height = grid.offsetY * 2 + Math.max(commits.length, 1) * grid.y;
  return { nodes, edges, branchColors, width, height };
}