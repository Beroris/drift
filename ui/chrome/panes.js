// The pages on the screen: where each one's pane is, how panes slide when that changes, the bar at
// the top of a pane in a split, and dropping a tab onto the page.
//
// One layer of the window's own colour covers the stage, with a hole cut in it for each page.
// When the arrangement changes the holes slide, and every frame the host is told where they are.
// The pages themselves are laid out once: one that grows gets its new size as it sets off, and
// one that shrinks keeps its old size, cut to its hole, until everything has stopped.

import * as model from './model.js';
import { S, space, current, showing, splitOf, titleOf, changed, watch } from './model.js';
import { send, on } from './host.js';
import { icons } from './icons.js';
import { GLIDE, eased, still } from './motion.js';
import { MOST, leaves, without, renamed, beside, layoutOf, measure, shape, shut } from './layout.js';
import { report, reportWhileMoving, overlay, toast, face, draw, stage as drawing } from './view.js';
import { menu } from './menu.js';
import { shownKey } from './keys.js';
import { linux } from '../shared/platform.js';

const GAP = 8;
const ROUND = 10;
export const TIME = 210;
/** The place a tab being carried would land in. */
const SLOT = '+';
/** Within this much of the stage's edge, a tab goes along that whole side. */
const BAND = 26;

const root = document.getElementById('panes');
const svg = (name, about = {}) => {
  const made = document.createElementNS('http://www.w3.org/2000/svg', name);
  for (const [key, value] of Object.entries(about)) made.setAttribute(key, value);
  return made;
};

const ground = svg('svg', { id: 'ground', 'aria-hidden': 'true' });
const mask = svg('mask', { id: 'holes', maskUnits: 'userSpaceOnUse', x: 0, y: 0, width: '100%', height: '100%' });
mask.append(svg('rect', { width: '100%', height: '100%', fill: '#fff' }));
ground.append(mask, svg('rect', { class: 'cover', width: '100%', height: '100%', mask: 'url(#holes)' }));
/** The empty stage's words, with the key for a new tab as it is now, if it still has one. */
const nothing = (key) => `<div class="blank">No tab open${key ? `<br>${key.split('+').map((part) => `<kbd>${part}</kbd>`).join(' ')} to open one` : ''}</div>`;
/** What a private window says before it's used: what it does and, as plainly, what it doesn't. */
const PRIVATE = `<div class="about-private">
  <h1>Private window</h1>
  <p>When you close this window, Drift forgets where you went in it, and signs you out of everything.</p>
  <p>Files you download stay. The sites themselves, and whoever runs your network, can still see your visits.${linux ? '' : ' Extensions are off here.'}</p>
  <p class="keys"><kbd>Ctrl</kbd> <kbd>T</kbd> to open a tab</p>
</div>`;
const blank = Object.assign(document.createElement('div'), { className: 'pane empty', innerHTML: nothing('Ctrl+T') });
blank.dataset.kind = 'blank:Ctrl+T';
root.append(ground, blank);

/** The panes drawn now, by tab: `{ el, hole, at, from, to, size, want }`. `at` is where it is,
 *  `size` how large its page is in the screen's own pixels and `want` how large it's to be. */
const panes = new Map();
let lines = [];
let drawn = null;
let arranged = null;
let wasFull = false;
/** The arrangement shown while a tab is carried over the page: `{ key, tree, drop }`. */
let plan = null;
/** The page that has taken the whole screen, as a video does. */
let full = null;
let moving = 0;
let since = 0;

// ---------- Where everything goes ----------

const isFull = () => S.window.fullscreen;

function stage() {
  const left = isFull() || S.side.compact ? 0 : S.side.width;
  return { x: left, y: 0, w: Math.max(0, window.innerWidth - left), h: window.innerHeight };
}

/** What's on the screen when nothing is being carried: an arrangement, or null for no tab. */
function standing() {
  const ids = showing();
  if (!ids.length) return null;
  if (isFull() && full && ids.includes(full)) return full;
  return splitOf(space().active)?.tree ?? ids[0];
}

/** The pane in a cell: in from the window's edge by the gap, and from its neighbours by half. */
function inset(cell, box) {
  const outer = isFull() ? 0 : GAP;
  const near = (a, b) => Math.abs(a - b) < 0.5;
  const left = near(cell.x, box.x) ? (isFull() || !S.side.compact ? 0 : GAP) : GAP / 2;
  const top = near(cell.y, box.y) ? outer : GAP / 2;
  const right = near(cell.x + cell.w, box.x + box.w) ? outer : GAP / 2;
  const bottom = near(cell.y + cell.h, box.y + box.h) ? outer : GAP / 2;
  return { x: cell.x + left, y: cell.y + top, w: Math.max(0, cell.w - left - right), h: Math.max(0, cell.h - top - bottom) };
}

/** The whole of where pages show, which a glance is centred in and dims. */
export const pageArea = () => inset(stage(), stage());
/** The whole of the stage, and where a tab's page goes in it when the tab is gone to. */
export const stageBox = stage;
export function homeOf(id) {
  const box = stage();
  const cell = measure(splitOf(id, model.spaceOf(id))?.tree ?? id, box).cells.get(id);
  return inset(cell ?? box, box);
}
/** Whether a tab is being carried over the pages now. */
export const carrying = () => !!plan;

drawing.area = (scale) => {
  const { x, y } = pageArea();
  return { x: Math.round(x * scale), y: Math.round(y * scale), ...device(pageArea()) };
};

/** A pane's size in the screen's own pixels, rounded the way the host is told it. */
export function device({ x, y, w, h }) {
  const scale = window.devicePixelRatio;
  return { w: Math.round((x + w) * scale) - Math.round(x * scale), h: Math.round((y + h) * scale) - Math.round(y * scale) };
}

/** What the host is told about a pane whose page isn't the size of its hole just now. */
function paneSize(id) {
  const pane = panes.get(id);
  return pane?.size && (moving || plan) ? { sw: pane.size.w, sh: pane.size.h } : {};
}

// ---------- Drawing ----------

function put(pane) {
  const { x, y, w, h } = pane.at;
  Object.assign(pane.el.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
  if (pane.veil) Object.assign(pane.veil.el.style, { left: `${x - pane.veil.area.x}px`, top: `${y - pane.veil.area.y}px`, width: `${w}px`, height: `${h}px` });
  if (!pane.hole) return;
  for (const [name, value] of Object.entries({ x, y, width: w, height: h, rx: isFull() ? 0 : ROUND })) pane.hole.setAttribute(name, value);
}

function make(id) {
  const el = document.createElement('div');
  el.className = id === SLOT ? 'landing' : 'pane';
  const pane = { id, el, hole: null, at: null, from: null, to: null, size: null, want: null };
  if (id !== SLOT) {
    el.dataset.view = id;
    pane.hole = svg('rect', { fill: '#000' });
    mask.append(pane.hole);
  }
  root.append(el);
  return pane;
}

function drop(pane) {
  pane.el.remove();
  pane.hole?.remove();
  panes.delete(pane.id);
}

function step() {
  const time = Math.min(1, (performance.now() - since) / TIME);
  if (time >= 1) return arrive();
  const by = eased(time);
  for (const pane of panes.values()) {
    for (const key of ['x', 'y', 'w', 'h']) pane.at[key] = pane.from[key] + (pane.to[key] - pane.from[key]) * by;
    put(pane);
  }
  report();
  moving = requestAnimationFrame(step);
}

/** A glance that was kept is a pane now. What it was drawn in, `el`, goes along with the pane and
 *  lets the dimming around it fade. `area` is where the element it's in lies. */
export function veil(id, el, area, done) {
  const pane = panes.get(id);
  if (!pane || !moving) return done();
  el.className = 'veil';
  Object.assign(el.style, { inset: 'auto', borderRadius: `${ROUND}px` });
  pane.veil = { el, area };
  put(pane);
  const over = () => {
    if (pane.veil?.el === el) pane.veil = null;
    done();
  };
  el.animate([{}, { boxShadow: '0 0 0 200vmax rgba(0, 0, 0, 0)' }], { duration: TIME, easing: GLIDE, fill: 'forwards' }).finished.then(over, over);
}

/** Puts every pane where it's going. Unless a tab is still being carried, each page takes on the
 *  size of its pane. */
function arrive() {
  cancelAnimationFrame(moving);
  moving = 0;
  for (const pane of panes.values()) {
    pane.at = { ...pane.to };
    if (!plan) pane.size = pane.want;
    put(pane);
  }
  report();
}

/** Draws the stage as the model has it, or as it would be with the tab that's being carried. */
function drawPanes() {
  const here = space();
  const box = stage();
  const tree = plan ? plan.tree : standing();
  const ids = leaves(tree);
  const look = [shape(tree), S.side.compact, isFull(), splitOf(here?.active)?.turn ?? 0].join('|');
  const changing = look !== arranged;
  arranged = look;

  blank.hidden = ids.length > 0;
  // A locked workspace's part of the stage is filled in by lock.js.
  const kind = !ids.length && model.shut(here) ? `lock:${here.id}` : S.private ? 'private' : `blank:${shownKey('Ctrl+T')}`;
  if (blank.dataset.kind !== kind) {
    blank.dataset.kind = kind;
    blank.innerHTML = kind.startsWith('blank:') ? nothing(kind.slice(6)) : kind === 'private' ? PRIVATE : '<div id="lock"></div>';
  }
  if (!ids.length) {
    const at = inset(box, box);
    Object.assign(blank.style, { left: `${at.x}px`, top: `${at.y}px`, width: `${at.w}px`, height: `${at.h}px` });
  }

  const { cells, lines: seams } = measure(tree, box);
  const fresh = ids.filter((id) => !panes.has(id));
  const gone = [...panes.values()].filter((pane) => !cells.has(pane.id));
  // A page that was being glanced at sets off from where it was, and one that's dropped from the
  // place that had opened for it.
  const glanced = document.querySelector('#glance .hole');
  const glancedAt = glanced && fresh.includes(glanced.dataset.view) ? glanced.getBoundingClientRect() : null;
  const opened = panes.get(SLOT)?.at;
  const related = glancedAt || [...panes.keys()].some((id) => cells.has(id));
  const glide = changing && drawn !== null && related && !still() && !document.hidden && wasFull === isFull();
  wasFull = isFull();

  if (fresh.length) {
    const small = glide ? measure(shut(tree, new Set(fresh)), box).cells : null;
    for (const id of fresh) {
      const pane = make(id);
      panes.set(id, pane);
      if (!glide) continue;
      if (glancedAt && id === glanced.dataset.view) {
        pane.at = { x: glancedAt.x, y: glancedAt.y, w: glancedAt.width, h: glancedAt.height };
        pane.size = device(pane.at);
      } else if (opened && !cells.has(SLOT) && fresh.length === 1) pane.at = { ...opened };
      else pane.at = inset(small.get(id), box);
    }
  }
  for (const pane of gone) drop(pane);

  let off = false;
  for (const pane of panes.values()) {
    const to = inset(cells.get(pane.id), box);
    off ||= !pane.to || ['x', 'y', 'w', 'h'].some((key) => Math.abs(pane.to[key] - to[key]) > 0.01);
    pane.to = to;
    pane.want = device(to);
    if (glide) {
      pane.from = { ...pane.at };
      pane.size = pane.size ? { w: Math.max(pane.size.w, pane.want.w), h: Math.max(pane.size.h, pane.want.h) } : pane.want;
    }
  }
  if (glide) {
    since = performance.now();
    cancelAnimationFrame(moving);
    moving = requestAnimationFrame(step);
    for (const pane of panes.values()) put(pane);
  } else if (off || fresh.length || changing) {
    arrive();
  }
  drawn = tree;

  const several = !plan && ids.length > 1 && !isFull();
  for (const pane of panes.values()) {
    if (pane.id === SLOT) continue;
    pane.el.classList.toggle('focused', several && pane.id === here.active);
    bar(pane, several);
  }
  seam(several ? seams : []);
}

/** With the window out of sight no frames are drawn, so nothing is left half way. */
document.addEventListener('visibilitychange', () => document.hidden && moving && arrive());
window.addEventListener('resize', () => {
  drawPanes();
  report();
});

on('view', (message) => {
  if (!('fullscreen' in message)) return;
  full = message.fullscreen ? message.id : null;
  changed();
});

on('focus', (message) => {
  if (message.id) model.front(message.id);
});

// ---------- The lines between panes ----------

function seam(seams) {
  while (lines.length > seams.length) lines.pop().remove();
  while (lines.length < seams.length) {
    const line = document.createElement('div');
    root.append(line);
    lines.push(line);
  }
  seams.forEach(({ node, at, dir, box, room }, index) => {
    const line = lines[index];
    line.className = `divider ${dir}`;
    line.seam = { node, at, dir, room };
    const [x, y, w, h] = dir === 'row' ? [box.x - GAP / 2, box.y + GAP, GAP, box.h - 2 * GAP] : [box.x + GAP, box.y - GAP / 2, box.w - 2 * GAP, GAP];
    Object.assign(line.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
  });
}

// Dragged, a line shares the room out differently between the two panes it's between.
root.addEventListener('pointerdown', (event) => {
  const line = event.target.closest('.divider');
  if (!line || event.button !== 0) return;
  event.preventDefault();
  const { node, at, dir, room } = line.seam;
  line.setPointerCapture(event.pointerId);
  line.classList.add('held');
  overlay('divide', true);
  const row = dir === 'row';
  const [start, length] = row ? [room.x, room.w] : [room.y, room.h];
  const before = node.sizes.slice(0, at).reduce((sum, size) => sum + size, 0);
  const both = node.sizes[at] + node.sizes[at + 1];
  const least = Math.min(both * 0.4, (row ? 200 : 140) / length);
  const move = (moved) => {
    let share = ((row ? moved.clientX : moved.clientY) - start) / length - before;
    // It settles on the middle when it's brought close to it.
    if (Math.abs(share - both / 2) * length < 6) share = both / 2;
    share = Math.max(least, Math.min(both - least, share));
    node.sizes[at] = share;
    node.sizes[at + 1] = both - share;
    draw();
  };
  const done = () => {
    line.removeEventListener('pointermove', move);
    line.classList.remove('held');
    overlay('divide', false);
    changed();
  };
  line.addEventListener('pointermove', move);
  line.addEventListener('pointerup', done, { once: true });
  line.addEventListener('pointercancel', done, { once: true });
});
root.addEventListener('dblclick', (event) => {
  if (event.target.closest('.divider') && current()) model.evenSplit(current().id);
});

// ---------- The bar at the top of a pane ----------

// A short line at rest, over the page's top edge. Under the pointer it opens into the tab's name
// and what can be done with the pane; dragged, it carries the pane somewhere else.
function bar(pane, wanted) {
  let grip = pane.el.querySelector('.grip');
  if (!wanted) return grip?.remove();
  const tab = S.tabs.get(pane.id);
  if (!tab) return;
  if (!grip) {
    grip = document.createElement('div');
    grip.className = 'grip';
    grip.dataset.cover = '';
    grip.innerHTML = `<div class="strip"><span class="face"></span><span class="label"></span><button class="icon" data-pane="menu" title="Layout">${icons.rows}</button><button class="icon" data-pane="out" title="Take out of the split">${icons.expand}</button><button class="icon" data-pane="close" title="Close tab (Ctrl+W)">${icons.close}</button></div>`;
    for (const name of ['pointerenter', 'pointerleave']) grip.addEventListener(name, () => reportWhileMoving(240));
    pane.el.append(grip);
  }
  face(grip.querySelector('.face'), tab);
  const label = grip.querySelector('.label');
  const title = titleOf(tab);
  if (label.textContent !== title) label.textContent = title;
}

root.addEventListener('click', (event) => {
  const button = event.target.closest('[data-pane]');
  const id = button?.closest('.pane')?.dataset.view;
  if (!id) return;
  if (button.dataset.pane === 'close') return model.closeTab(id);
  if (button.dataset.pane === 'out') return model.leaveSplit(id);
  const grip = button.closest('.grip');
  const from = button.getBoundingClientRect();
  grip.classList.add('open');
  menu(from.left, from.bottom + 6, splitItems(id), {
    onClose: () => {
      grip.classList.remove('open');
      reportWhileMoving(240);
    },
  });
});

/** What can be done with a tab that's in a split, as rows of a menu. */
export function splitItems(id) {
  const split = splitOf(id);
  if (!split) return [];
  const now = layoutOf(split.tree);
  const several = leaves(split.tree).length > 2;
  const lay = (label, icon, layout, keys) => ({ label, icon, keys, checked: now === layout ? true : undefined, run: () => model.layOut(id, layout) });
  return [
    lay('Side by side', 'split', 'row', 'Ctrl+Alt+V'),
    lay('Stacked', 'stacked', 'col', 'Ctrl+Alt+H'),
    several && lay('Grid', 'quarters', 'grid', 'Ctrl+Alt+G'),
    null,
    { label: 'Move pane', icon: 'move', items: [['Left', 'left'], ['Right', 'right'], ['Up', 'top'], ['Down', 'bottom']].map(([label, side]) => ({ label, disabled: !reachable(id, side), run: () => movePane(id, side) })) },
    { label: 'Make panes equal', icon: 'grid', run: () => model.evenSplit(id) },
    null,
    { label: 'Take out of the split', icon: 'expand', run: () => model.leaveSplit(id) },
    { label: 'Leave split view', icon: 'tab', keys: 'Ctrl+Alt+U', run: () => model.unsplit(id) },
  ];
}

/** The pane next to `id` on one side of it, if there is one. */
function neighbour(id, side) {
  const tree = splitOf(id)?.tree;
  if (!tree) return null;
  const { cells } = measure(tree, { x: 0, y: 0, w: 1, h: 1 });
  const mine = cells.get(id);
  const over = (a, b, c, d) => Math.min(b, d) - Math.max(a, c);
  let best = null;
  for (const [other, cell] of cells) {
    if (other === id) continue;
    const meets = { left: cell.x + cell.w - mine.x, right: mine.x + mine.w - cell.x, top: cell.y + cell.h - mine.y, bottom: mine.y + mine.h - cell.y }[side];
    if (Math.abs(meets) > 0.001) continue;
    const shared = side === 'left' || side === 'right' ? over(mine.y, mine.y + mine.h, cell.y, cell.y + cell.h) : over(mine.x, mine.x + mine.w, cell.x, cell.x + cell.w);
    if (shared > 0.001 && (!best || shared > best.shared)) best = { other, shared };
  }
  return best?.other ?? null;
}

/** Whether a pane isn't along that whole side already. */
function reachable(id, side) {
  const tree = splitOf(id)?.tree;
  return !!tree && (neighbour(id, side) !== null || shape(beside(without(tree, id), null, side, id)) !== shape(tree));
}

/** Moves a pane one place over. With nothing on that side, it goes along the whole of it. */
export function movePane(id, side) {
  const other = neighbour(id, side);
  if (other) model.swapPanes(id, other);
  else model.splitAt(id, null, side);
}

// ---------- Dropping a tab onto the page ----------

let last = null;

/** Where in the stage the tab `id` would go if it were let go at `point`, or null. */
function aim(point, id) {
  const box = stage();
  if (point.x < box.x || point.y < box.y || point.x > box.x + box.w || point.y > box.y + box.h) return null;
  const tree = standing();
  if (tree === null) return { key: 'only', tree: SLOT, drop: () => model.activate(id) };
  if (tree === id) return null;
  const ids = leaves(tree);
  const inside = ids.includes(id);
  const { cells } = measure(tree, box);
  const [target, cell] = [...cells].find(([, each]) => point.x < each.x + each.w && point.y < each.y + each.h) ?? [...cells].at(-1);

  // No room for a fifth: it takes the place of the one it's over.
  if (!inside && ids.length >= MOST) return { key: `for ${target}`, tree: renamed(tree, { [target]: SLOT }), drop: () => model.replacePane(target, id) };
  if (target === id) return { key: 'same', tree: renamed(tree, { [id]: SLOT }), drop: changed };

  const rest = inside ? without(tree, id) : tree;
  const far = { left: point.x - box.x, right: box.x + box.w - point.x, top: point.y - box.y, bottom: box.y + box.h - point.y };
  const edge = ids.length > 1 ? Object.keys(far).find((side) => far[side] < BAND) : null;
  if (edge) return { key: `along ${edge}`, tree: beside(rest, null, edge, SLOT), drop: () => model.splitAt(id, null, edge) };

  const across = (point.x - cell.x) / cell.w;
  const down = (point.y - cell.y) / cell.h;
  // Let go in the middle of another pane, the two change places.
  if (inside && Math.abs(across - 0.5) < 0.18 && Math.abs(down - 0.5) < 0.18) return { key: `swap ${target}`, tree: renamed(tree, { [id]: target, [target]: SLOT }), drop: () => model.swapPanes(id, target) };
  const near = { left: across, right: 1 - across, top: down, bottom: 1 - down };
  // The side it's on already is kept a little past the point where another is nearer.
  if (last?.target === target) near[last.side] -= 0.05;
  const side = Object.keys(near).reduce((best, each) => (near[each] < near[best] ? each : best));
  last = { target, side };
  return { key: `${side} ${target}`, tree: beside(rest, target, side, SLOT), drop: () => model.splitAt(id, target, side) };
}

function show(next) {
  if (plan?.key === next?.key) return;
  plan = next;
  drawPanes();
  drawing.glance();
  report();
}

/** A tab is carried over the page at `point`: the panes slide aside to open the place it would
 *  land in. False if it isn't over anywhere it could go. */
export function carryOver(point, id) {
  // Over the brain view there are no panes to put it beside.
  const next = drawing.brain?.on() ? null : aim(point, id);
  if (!next) last = null;
  show(next);
  return !!next;
}

/** It's carried away again, and the panes close up. */
export function carryAway() {
  last = null;
  show(null);
}

/** Lets the tab go where it is. Gives back the place it lands in, or null if there isn't one. */
export function land() {
  if (!plan) return null;
  const { drop: settle } = plan;
  const spot = panes.get(SLOT)?.to ?? null;
  plan = null;
  last = null;
  settle();
  // Even when nothing came of it, the open place has to close.
  arranged = null;
  changed();
  return spot;
}

/** Carries a pane by its bar. */
root.addEventListener('pointerdown', (event) => {
  const grip = event.target.closest('.grip');
  if (!grip || event.button !== 0 || event.target.closest('button')) return;
  const id = grip.closest('.pane').dataset.view;
  const tab = S.tabs.get(id);
  const from = { x: event.clientX, y: event.clientY };
  let point = from;
  let flight = null;

  const begin = () => {
    root.setPointerCapture(event.pointerId);
    overlay('carry', true);
    document.body.classList.add('dragging');
    flight = document.createElement('div');
    flight.id = 'drag';
    flight.innerHTML = '<div class="tab lifted down carried"><span class="face"></span><span class="label"></span></div>';
    face(flight.querySelector('.face'), tab);
    flight.querySelector('.label').textContent = titleOf(tab);
    document.getElementById('app').append(flight);
    flight.style.transform = `translate(${point.x}px, ${point.y}px)`;
    flight.firstChild.getBoundingClientRect();
    flight.firstChild.classList.remove('down');
  };
  const move = (moved) => {
    point = { x: moved.clientX, y: moved.clientY };
    if (!flight) {
      if (Math.hypot(point.x - from.x, point.y - from.y) < 5) return;
      begin();
    }
    flight.style.transform = `translate(${point.x}px, ${point.y}px)`;
    const over = carryOver(point, id);
    // Back among the tabs, it leaves the split.
    const tree = standing();
    if (!over && point.x < stage().x && tree && !isFull()) show({ key: 'out', tree: without(tree, id), drop: () => model.leaveSplit(id, { stay: true }) });
    flight.firstChild.classList.toggle('away', !over);
  };
  const finish = (keep) => {
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', up);
    window.removeEventListener('pointercancel', cancel);
    window.removeEventListener('keydown', key, true);
    if (!flight) return;
    if (root.hasPointerCapture(event.pointerId)) root.releasePointerCapture(event.pointerId);
    overlay('carry', false);
    document.body.classList.remove('dragging');
    const spot = keep ? land() : null;
    if (!spot) carryAway();
    putDown(flight, flight.firstChild, spot, { x: 0.5, y: 0.5 });
  };
  const up = () => finish(true);
  const cancel = () => finish(false);
  const key = (pressed) => {
    if (pressed.key !== 'Escape' || !flight) return;
    pressed.preventDefault();
    pressed.stopPropagation();
    finish(false);
  };
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', cancel);
  window.addEventListener('keydown', key, true);
});

/** The carried tab goes to the middle of where it landed and fades into the page, or fades where
 *  it is. `hold` is how far into it the pointer had it. */
export async function putDown(flight, lifted, spot, hold) {
  lifted.style.opacity = '0';
  if (spot && !still()) {
    const { offsetWidth: w, offsetHeight: h } = lifted;
    const to = { x: spot.x + spot.w / 2 + (hold.x - 0.5) * w, y: spot.y + spot.h / 2 + (hold.y - 0.5) * h };
    await flight.animate([{ transform: flight.style.transform }, { transform: `translate(${to.x}px, ${to.y}px)` }], { duration: TIME, easing: GLIDE, fill: 'forwards' }).finished.catch(() => {});
  } else {
    await new Promise((done) => setTimeout(done, 160));
  }
  flight.remove();
}

// ---------- The sidebar tucked away and brought back ----------

/** The sidebar slides out of the window or back in while the page takes up the room. */
function dock(away, peeking) {
  const app = document.getElementById('app');
  const side = document.getElementById('sidebar');
  if (drawn === null || still() || document.hidden) return;
  const timing = { duration: TIME, easing: GLIDE };
  if (away) {
    // It leaves as it was, against the window's edge, and only then becomes the one that floats.
    app.classList.add('stowing');
    side.animate([{ transform: 'none' }, { transform: 'translateX(-100%)' }], timing).finished.then(() => app.classList.remove('stowing'), () => app.classList.remove('stowing'));
  } else {
    side.animate([{ transform: peeking ? 'translate(6px, 0)' : 'translateX(-100%)' }, { transform: 'none' }], timing);
  }
  reportWhileMoving(TIME + 40);
}

Object.assign(drawing, { draw: drawPanes, size: paneSize, dock });

// ---------- Links that open over the page or beside it ----------

const CLICKS = { alt: 'Alt+Click', ctrl: 'Ctrl+Click', shift: 'Shift+Click', 'ctrl+alt': 'Ctrl+Alt+Click' };
/** The click that glances at a link or splits with it, in words, if there is one. */
export const clickFor = (what) => CLICKS[S.settings[what === 'split' ? 'splitKey' : 'glanceKey']];

export function openBeside(url, from, side = 'right') {
  if (!model.openBeside(url, from, side)) toast('Four panes is the most a split holds', 3000, 'split');
}

on('split', (message) => openBeside(message.url, message.id));

// The host is told which tabs are pinned, since it decides where their links open.
let kept = '';
watch(() => {
  const ids = [...new Set([...S.essentials, ...S.spaces.flatMap((each) => each.pinned)])];
  const now = ids.join(' ');
  if (now === kept) return;
  kept = now;
  send('tabs.kept', { ids });
});
