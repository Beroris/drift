// The islands of the brain view: the shape a group of cells takes, the line round it, and where the
// groups lie on the canvas so that there's room between them. Nothing in here knows about tabs.

/** The cells of a group of this many, in reading order: rather wider than tall, with the last row
 *  short if it has to be. */
export function shape(count) {
  const columns = Math.max(1, Math.round(Math.sqrt(count * 1.5)));
  return {
    columns: Math.min(columns, count),
    rows: Math.ceil(count / columns),
    cells: Array.from({ length: count }, (_, index) => [index % columns, Math.floor(index / columns)]),
  };
}

const meets = (a, b, gap) => a.x < b.x + b.w + gap && b.x < a.x + a.w + gap && a.y < b.y + b.h + gap && b.y < a.y + a.h + gap;

/** Gives each box a place at least `gap` from every other. They're seen to in order: one that has a
 *  place keeps it, or takes the nearest that's free of those before it; one without goes as near the
 *  middle as it can, on ground this many times as `wide` as it's tall. */
export function settle(boxes, { gap, wide }) {
  const set = [];
  for (const box of boxes) {
    const { w, h } = box;
    const placed = box.x !== undefined;
    const at = placed ? box : { x: -w / 2, y: -h / 2 };
    const far = ({ x, y }) => ((x - at.x) / (placed ? 1 : wide)) ** 2 + (y - at.y) ** 2;
    let best = { x: at.x, y: at.y };
    if (set.some((other) => meets({ ...best, w, h }, other, gap))) {
      // The nearest free place touches the ones in its way, so only the lines along their edges matter.
      const xs = [at.x, ...set.flatMap((other) => [other.x - w - gap, other.x + other.w + gap])];
      const ys = [at.y, ...set.flatMap((other) => [other.y - h - gap, other.y + other.h + gap])];
      best = xs.flatMap((x) => ys.map((y) => ({ x, y })))
        .sort((a, b) => far(a) - far(b))
        .find((each) => !set.some((other) => meets({ ...each, w, h }, other, gap - 0.01)));
    }
    set.push({ ...box, ...best });
  }
  return set;
}

/** The line round a group of cells, as an SVG path: `w` and `h` are a cell's size, `inset` how far
 *  in from the cells' edges it runs, and `round` its corners. */
export function outline(cells, { w, h, inset, round }) {
  const has = new Set(cells.map(([x, y]) => `${x},${y}`));
  const inside = (x, y) => has.has(`${x},${y}`);
  // Every edge with nothing beyond it, going round with the group on the right.
  const edges = new Map();
  const add = (x, y, dx, dy) => edges.set(`${x},${y},${dx},${dy}`, { x, y, dx, dy });
  for (const [x, y] of cells) {
    if (!inside(x, y - 1)) add(x, y, 1, 0);
    if (!inside(x + 1, y)) add(x + 1, y, 0, 1);
    if (!inside(x, y + 1)) add(x + 1, y + 1, -1, 0);
    if (!inside(x - 1, y)) add(x, y + 1, 0, -1);
  }
  const path = [];
  while (edges.size) {
    let edge = edges.values().next().value;
    const start = edge;
    const corners = [];
    do {
      edges.delete(`${edge.x},${edge.y},${edge.dx},${edge.dy}`);
      const { x, y, dx, dy } = edge;
      const [nx, ny] = [x + dx, y + dy];
      // Right before straight before left, so cells that only meet at a corner stay apart.
      const next = [[-dy, dx], [dx, dy], [dy, -dx]].map(([a, b]) => edges.get(`${nx},${ny},${a},${b}`) ?? (nx === start.x && ny === start.y && a === start.dx && b === start.dy ? start : null)).find(Boolean);
      if (!next) break;
      if (next.dx !== dx || next.dy !== dy) {
        // Both edges move in, each towards the group, which is to its right.
        corners.push({ x: nx * w + inset * (-dy - next.dy), y: ny * h + inset * (dx + next.dx), from: [dx, dy], to: [next.dx, next.dy] });
      }
      edge = next;
    } while (edge !== start);
    corners.forEach(({ x, y, from: [ax, ay], to: [bx, by] }, index) => {
      const turn = ax * by - ay * bx > 0 ? 1 : 0;
      path.push(`${index ? 'L' : 'M'}${x - ax * round} ${y - ay * round}A${round} ${round} 0 0 ${turn} ${x + bx * round} ${y + by * round}`);
    });
    path.push('Z');
  }
  return path.join('');
}
