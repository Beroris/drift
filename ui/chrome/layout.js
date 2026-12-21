// How the panes of a split view are arranged, worked out with no page or screen in sight.
//
// An arrangement is a tree. A leaf is a tab's id; a branch is `{ dir, parts, sizes }`, its parts
// laid side by side ('row') or one above another ('col'), each with its share of the room. A
// branch never sits in one that runs the same way, and never has fewer than two parts.

/** The most panes a split view holds. */
export const MOST = 4;

const isLeaf = (node) => typeof node === 'string';
const across = { left: 'row', right: 'row', top: 'col', bottom: 'col' };
const first = { left: true, top: true, right: false, bottom: false };

/** Every tab in it, left to right and top to bottom. */
export const leaves = (node) => (node === null || node === undefined ? [] : isLeaf(node) ? [node] : node.parts.flatMap(leaves));

/** A branch made good: shares that add up to one, no branch in another of its own direction, and
 *  nothing around a single part. */
function tidy(dir, parts, sizes) {
  const flat = [];
  const shares = [];
  parts.forEach((part, index) => {
    if (part === null) return;
    if (!isLeaf(part) && part.dir === dir) {
      part.parts.forEach((inner, at) => {
        flat.push(inner);
        shares.push(sizes[index] * part.sizes[at]);
      });
    } else {
      flat.push(part);
      shares.push(sizes[index]);
    }
  });
  if (flat.length < 2) return flat[0] ?? null;
  const all = shares.reduce((sum, share) => sum + share, 0) || 1;
  return { dir, parts: flat, sizes: shares.map((share) => share / all) };
}

/** Without a tab: what was beside it takes its room. */
export function without(node, id) {
  if (node === null || isLeaf(node)) return node === id ? null : node;
  return tidy(node.dir, node.parts.map((part) => without(part, id)), node.sizes);
}

/** With tabs changed for others: `names` maps the old to the new. */
export function renamed(node, names) {
  if (node === null) return null;
  if (isLeaf(node)) return names[node] ?? node;
  return { ...node, parts: node.parts.map((part) => renamed(part, names)) };
}

const even = (sizes) => sizes.every((size) => Math.abs(size - sizes[0]) < 0.005);

/** With `id` on one side of `target`, or with no target, along that whole side. Panes that had
 *  equal shares keep equal shares; otherwise the target gives up half of its own. */
export function beside(node, target, side, id) {
  const dir = across[side];
  if (node === null) return id;
  if (target === null || node === target) {
    if (!isLeaf(node) && node.dir === dir) {
      const count = node.parts.length;
      const share = even(node.sizes) ? 1 / (count + 1) : 1 / (count + 1.5);
      const sizes = node.sizes.map((size) => size * (1 - share));
      return tidy(dir, first[side] ? [id, ...node.parts] : [...node.parts, id], first[side] ? [share, ...sizes] : [...sizes, share]);
    }
    return tidy(dir, first[side] ? [id, node] : [node, id], [0.5, 0.5]);
  }
  if (isLeaf(node)) return node;
  const at = node.parts.indexOf(target);
  if (at >= 0 && node.dir === dir) {
    const parts = [...node.parts];
    const alike = even(node.sizes);
    const sizes = [...node.sizes];
    const half = sizes[at] / 2;
    sizes[at] = half;
    parts.splice(first[side] ? at : at + 1, 0, id);
    sizes.splice(at, 0, half);
    return tidy(dir, parts, alike ? parts.map(() => 1 / parts.length) : sizes);
  }
  return tidy(node.dir, node.parts.map((part) => beside(part, target, side, id)), node.sizes);
}

/** Tabs laid out afresh: 'row' side by side, 'col' stacked, 'grid' two by two. Three in a grid
 *  are one tall pane and two beside it. */
export function arranged(ids, layout) {
  const list = ids.slice(0, MOST);
  if (list.length < 2) return list[0] ?? null;
  const line = (dir, parts) => ({ dir, parts, sizes: parts.map(() => 1 / parts.length) });
  if (layout !== 'grid' || list.length === 2) return line(layout === 'col' ? 'col' : 'row', list);
  if (list.length === 3) return line('row', [list[0], line('col', [list[1], list[2]])]);
  return line('col', [line('row', [list[0], list[1]]), line('row', [list[2], list[3]])]);
}

/** Which of the three layouts it's in. Anything with a branch inside a branch is a grid. */
export function layoutOf(node) {
  if (node === null || isLeaf(node)) return null;
  return node.parts.every(isLeaf) ? node.dir : 'grid';
}

/** The same arrangement with every share equal. */
export function evened(node) {
  if (node === null || isLeaf(node)) return node;
  return { dir: node.dir, parts: node.parts.map(evened), sizes: node.parts.map(() => 1 / node.parts.length) };
}

/** Its shape in words, without the shares: two that read alike look alike. */
export const shape = (node) => (node === null ? '' : isLeaf(node) ? node : `${node.dir}(${node.parts.map(shape).join(' ')})`);

/** Where everything goes in `box`: `{ cells: Map(id → box), lines: [{ node, at, dir, box, room }] }`.
 *  A line is the seam between two parts; `room` is the part of the box the branch has. */
export function measure(node, box, out = { cells: new Map(), lines: [] }) {
  if (node === null) return out;
  if (isLeaf(node)) {
    out.cells.set(node, box);
    return out;
  }
  const row = node.dir === 'row';
  let from = row ? box.x : box.y;
  node.parts.forEach((part, index) => {
    const long = (row ? box.w : box.h) * node.sizes[index];
    measure(part, row ? { x: from, y: box.y, w: long, h: box.h } : { x: box.x, y: from, w: box.w, h: long }, out);
    from += long;
    if (index < node.parts.length - 1) out.lines.push({ node, at: index, dir: node.dir, box: row ? { x: from, y: box.y, w: 0, h: box.h } : { x: box.x, y: from, w: box.w, h: 0 }, room: box });
  });
  return out;
}

/** The same arrangement with some of its tabs given no room: where a new pane grows from. */
export function shut(node, ids) {
  if (node === null || isLeaf(node)) return node;
  const gone = (part) => leaves(part).every((id) => ids.has(id));
  const sizes = node.parts.map((part, index) => (gone(part) ? 0 : node.sizes[index]));
  const all = sizes.reduce((sum, size) => sum + size, 0);
  return { dir: node.dir, parts: node.parts.map((part) => shut(part, ids)), sizes: all ? sizes.map((size) => size / all) : node.sizes };
}

/** An arrangement read back from the disk, with only tabs that are still there. Null if what's
 *  left isn't a split. Reads the two side by side that Drift kept before 1.8 too. */
export function restored(saved, known) {
  const read = (node) => {
    if (typeof node === 'string') return known(node) ? node : null;
    if (!node || !Array.isArray(node.parts) || (node.dir !== 'row' && node.dir !== 'col')) return null;
    const sizes = node.parts.map((_, index) => (Number(node.sizes?.[index]) > 0 ? Number(node.sizes[index]) : 0.5));
    return tidy(node.dir, node.parts.map(read), sizes);
  };
  const old = Array.isArray(saved?.ids) && !saved.tree ? { dir: 'row', parts: saved.ids, sizes: [saved.ratio ?? 0.5, 1 - (saved.ratio ?? 0.5)] } : null;
  const node = read(old ?? saved?.tree ?? null);
  const ids = leaves(node);
  return ids.length >= 2 && ids.length <= MOST && new Set(ids).size === ids.length ? node : null;
}
