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
  // The initial assignment gives each fork its own lane. Once the full map is
  // known, pack lanes whose visible row ranges do not overlap onto the same
  // column. This preserves branch geometry while avoiding a permanently wider
  // graph just because an earlier branch has ended.
  const rangesByLane = new Map<number, Array<[number, number]>>();
  const reserve = (lane: number, start: number, end: number) => {
    const ranges = rangesByLane.get(lane) ?? [];
    ranges.push([Math.min(start, end), Math.max(start, end)]);
    rangesByLane.set(lane, ranges);
  };
  commits.forEach((c, i) => {
    const lane = laneOf.get(c.hash) ?? 0;
    reserve(lane, i, i);
    for (const p of c.parents ?? []) {
      const pi = indexOf.get(p);
      if (pi === undefined) continue;
      const parentLane = laneOf.get(p) ?? 0;
      reserve(lane, i, pi);
      reserve(parentLane, i, pi);
    }
  });
  const overlaps = (a: Array<[number, number]>, b: Array<[number, number]>) =>
    a.some(([a0, a1]) => b.some(([b0, b1]) => a0 <= b1 && b0 <= a1));
  const compactLane = new Map<number, number>();
  const rangesByCompactLane: Array<Array<[number, number]>> = [];
  const oldLanes = [...rangesByLane.keys()].sort((a, b) => {
    const firstA = Math.min(...(rangesByLane.get(a) ?? []).map(([start]) => start));
    const firstB = Math.min(...(rangesByLane.get(b) ?? []).map(([start]) => start));
    return firstA - firstB || a - b;
  });
  for (const lane of oldLanes) {
    const ranges = rangesByLane.get(lane) ?? [];
    let target = 0;
    while (target < rangesByCompactLane.length && overlaps(ranges, rangesByCompactLane[target])) target++;
    compactLane.set(lane, target);
    const packed = rangesByCompactLane[target] ?? [];
    packed.push(...ranges);
    rangesByCompactLane[target] = packed;
  }
  const laneX = (lane: number) => grid.offsetX + lane * grid.x + grid.x / 2;
  const laneColor = (lane: number) => GRAPH_COLORS[(compactLane.get(lane) ?? 0) % GRAPH_COLORS.length];
  const branchColors: Record<string, string> = {};
  for (const lane of laneOf.values()) {
    const packedLane = compactLane.get(lane) ?? 0;
    branchColors[`lane-${packedLane}`] = laneColor(lane);
  }

  const nodes: GraphNode[] = [];
  const edges: GraphEdge[] = [];
  commits.forEach((c, i) => {
    const y = grid.offsetY + i * grid.y;
    const lane = compactLane.get(laneOf.get(c.hash) ?? 0) ?? 0;
    const x = laneX(lane);
    nodes.push({
      id: i,
      hash: c.hash,
      x,
      y,
      color: laneColor(laneOf.get(c.hash) ?? 0),
      isCurrent: false,
      isStash: false,
      isCommitted: true,
    });
    for (const p of c.parents ?? []) {
      if (!known.has(p)) continue;
      const pi = indexOf.get(p);
      if (pi === undefined) continue;
      const py = grid.offsetY + pi * grid.y;
      const parentLane = compactLane.get(laneOf.get(p) ?? 0) ?? 0;
      const px = laneX(parentLane);
      // The bend shape is decided by the horizontal direction of the link:
      // left→right arcs away from the child (curve right first, then drop),
      // right→left keeps the lane and hooks into the parent (curve upwards).
      const direction = Math.sign(py - y) || 1;
      const horizontal = Math.sign(px - x);
      if (horizontal === 0) {
        edges.push({
          path: `M ${x} ${y} L ${px} ${py}`,
          color: laneColor(laneOf.get(c.hash) ?? 0),
          isCommitted: true,
        });
        continue;
      }
      const bend = Math.min(12, Math.abs(py - y) * 0.4, Math.abs(px - x) * 0.45);
      let path: string;
      if (horizontal > 0) {
        // Left→right: leave the child heading right into the side lane, then
        // run vertically to the parent — the curve bends downwards.
        const bendY = y + direction * bend;
        const controlX = x + bend * 0.6;
        const controlY = y + direction * bend * 0.45;
        path = `M ${x} ${y} C ${controlX} ${y}, ${px} ${controlY}, ${px} ${bendY} L ${px} ${py}`;
      } else {
        // Right→left: keep the child's lane until next to the parent, then
        // hook into it — the curve bends upwards.
        const bendY = py - direction * bend;
        const controlY = bendY + direction * bend * 0.55;
        const controlX = px - horizontal * bend;
        path = `M ${x} ${y} L ${x} ${bendY} C ${x} ${controlY}, ${controlX} ${py}, ${px} ${py}`;
      }
      edges.push({
        path,
        color: laneColor(laneOf.get(c.hash) ?? 0),
        isCommitted: true,
      });
    }
  });

  const width = grid.offsetX * 2 + Math.max(rangesByCompactLane.length, 1) * grid.x;
  const height = grid.offsetY * 2 + Math.max(commits.length, 1) * grid.y;
  return { nodes, edges, branchColors, width, height };
}
