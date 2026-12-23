// Laying groups of cells out on one grid so that each group's cells touch, and drawing a line round
// each. A group needn't be a rectangle: one of three can be a cell at the end of a row and two under
// it, which is what lets groups of any size sit close together. Nothing in here knows about tabs.

/** The shapes `count` cells can take: full rows, with the first or the last one short at either
 *  end. Each is `{ w, h, cells: [[column, row]] }`, in reading order. */
function shapes(count, columns) {
  const made = [];
  for (let w = 1; w <= Math.min(columns, count); w++) {
    const h = Math.ceil(count / w);
    const over = w * h - count;
    const rest = w - over;
    // Which cells of the box are left out.
    const cuts = over ? [[h - 1, rest, w], [h - 1, 0, over], [0, 0, over], [0, rest, w]] : [[-1, 0, 0]];
    for (const [row, from, to] of cuts) {
      const cells = [];
      for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) if (y !== row || x < from || x >= to) cells.push([x, y]);
      made.push({ w, h, cells });
    }
  }
  return made;
}

/** Places groups of these sizes, in order, on a grid this many columns wide. Gives back the cells of
 *  each, and how many rows and columns came to be used. */
export function pack(counts, columns) {
  const taken = new Set();
  let rows = 0;
  let wide = 0;
  const groups = counts.map((count) => {
    let best = null;
    for (const shape of shapes(count, columns)) {
      for (let y = 0; y <= rows; y++) {
        for (let x = 0; x + shape.w <= columns; x++) {
          if (shape.cells.some(([a, b]) => taken.has((y + b) * columns + x + a))) continue;
          const bottom = Math.max(rows, y + shape.h);
          // First, few rows. Then a compact shape, and near the top left so that nothing's left
          // empty above it.
          const cost = bottom * 100 + Math.abs(shape.w - shape.h * 1.2) * 6 + y * 14 + x + (shape.w * shape.h - count) * 3;
          if (!best || cost < best.cost) best = { cost, cells: shape.cells.map(([a, b]) => [x + a, y + b]) };
        }
      }
    }
    for (const [x, y] of best.cells) {
      taken.add(y * columns + x);
      rows = Math.max(rows, y + 1);
      wide = Math.max(wide, x + 1);
    }
    return best.cells;
  });
  return { groups, rows, columns: wide };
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
