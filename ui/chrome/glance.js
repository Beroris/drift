// How a glance comes and goes. It grows out of the link it was opened from and goes back into it,
// on the curve the panes slide on.
//
// What grows is a plain sheet of the window's own colour, since the page isn't there yet. The page
// is laid out once, at its full size, and the host draws a smaller picture of it to fit the sheet.
// It stays out of sight until it has something to show, and then fades in over the sheet: a page
// that's still loading is plain white, which would flash. Nothing here runs once it's in place.

import { S, showing, glancing } from './model.js';
import { send, on } from './host.js';
import { icons } from './icons.js';
import { GLIDE, eased, still } from './motion.js';
import { $, report, stage as drawing } from './view.js';
import { veil } from './panes.js';
import { inPage } from './inpage.js';

const ROUND = 12;
/** Out of a link, or up from a touch smaller when there's nothing to come out of. */
const GROW = 240;
const RISE = 190;
/** Back into the link, or away where it stands. Going is quicker than coming. */
const BACK = 190;
const FADE = 130;
/** How far through its way out a glance is before its page starts to show. The host moves the page
 *  a little sooner than the interface's own frame is seen, so while the sheet is still going fast
 *  the page would run ahead of its edges. */
const NEARLY = 0.6;
/** How long the sheet takes to turn solid as it sets off, and the page to show on it. */
const SOLID = 45;
const REVEAL = 130;

const root = $('glance');
/** The glance that's open: `{ id, parent, hole, origin, layout, at, from, to, since, time, solid,
 *  dim, painted, page, sunk, done }`. `at` is where it is, `solid` how much of it can be seen,
 *  `dim` how far what's behind is dimmed and `page` how much of the page shows on the sheet. */
let open = null;
/** Those on their way out, and those another glance is opening over. */
const going = new Set();
/** Those the model has let go of, whose pages are closed here once they're out of sight. */
const held = new Set();
let frame = 0;

const quiet = () => still() || document.hidden;
const layout = () => [S.side.compact, S.side.width, innerWidth, innerHeight].join();
const boxOf = (element) => {
  const { left, top, width, height } = element.getBoundingClientRect();
  return { x: left, y: top, w: width, h: height };
};
const inside = ({ x, y, w, h }, by) => ({ x: x + (w * (1 - by)) / 2, y: y + (h * (1 - by)) / 2, w: w * by, h: h * by });

/** Puts the sheet where it is now. */
function put(scene) {
  const { hole, at } = scene;
  const round = Math.min(ROUND, at.w / 2, at.h / 2);
  Object.assign(hole.style, { inset: 'auto', left: `${at.x}px`, top: `${at.y}px`, width: `${at.w}px`, height: `${at.h}px`, borderRadius: `${round}px` });
  hole.dataset.round = round;
  tint(scene);
}

function tint({ hole, solid, dim, page }) {
  hole.style.setProperty('--solid', solid);
  hole.style.setProperty('--sheet', page < 1 ? solid : 0);
  hole.style.setProperty('--dim', dim);
}

/** What the host is told about a glance besides its place. */
function size(id) {
  const scene = open?.id === id ? open : [...going].find((each) => each.id === id);
  if (!scene) return {};
  const { full } = scene;
  const fade = scene.solid * scene.page;
  return { ...(scene.at ? { sw: full.w, sh: full.h, fit: true } : {}), ...(fade < 1 ? { fade: Math.round(fade * 1000) / 1000 } : {}), ...(scene.under ? { under: true } : {}) };
}

function run() {
  if (!frame) frame = requestAnimationFrame(step);
}

function step() {
  frame = 0;
  const now = performance.now();
  for (const scene of [...going, open]) if (scene) move(scene, now);
  report();
  if (open?.at || (open?.painted && open.page < 1) || [...going].some((each) => each.at)) run();
}

function move(scene, now) {
  if (scene.painted && scene.page < 1 && !scene.leaving) {
    const ready = Math.max(scene.painted, scene.since + scene.time * NEARLY);
    scene.page = Math.min(1, Math.max(0, now - ready) / REVEAL);
  }
  if (!scene.at) return tint(scene);
  const time = (now - scene.since) / scene.time;
  if (time >= 1) return scene.leaving ? gone(scene) : settle(scene);
  const by = eased(Math.max(0, time));
  for (const key of ['x', 'y', 'w', 'h']) scene.at[key] = scene.from[key] + (scene.to[key] - scene.from[key]) * by;
  if (scene.leaving) {
    // It's nearly there by the time it starts to thin out.
    scene.solid = scene.was.solid * (1 - Math.max(0, (time - scene.hold) / (1 - scene.hold)));
    scene.dim = scene.was.dim * (1 - by);
  } else {
    scene.solid = Math.min(1, Math.max(0, now - scene.since) / SOLID);
    // Over another glance it's that one's dimming which holds, and it's dimmed itself.
    if (scene.sunk) scene.sunk.hole.style.setProperty('--sunk', by);
    else scene.dim = by;
  }
  put(scene);
}

/** It's in its place: from here on the style sheet keeps it there, whatever the window's size. */
function settle(scene) {
  scene.at = null;
  scene.solid = scene.dim = 1;
  for (const name of ['inset', 'left', 'top', 'width', 'height', 'borderRadius']) scene.hole.style[name] = '';
  scene.hole.dataset.round = ROUND;
  tint(scene);
  if (scene.sunk) gone(scene.sunk);
  scene.sunk = null;
}

/** It's out of sight: its page can be closed. */
function gone(scene) {
  going.delete(scene);
  scene.at = null;
  if (scene.shell !== root) scene.shell.remove();
  if (held.delete(scene.id)) send('view.close', { id: scene.id });
}

function begin({ id, parent, origin }, over) {
  root.innerHTML = `<div class="hole" data-view="${id}" data-round="${ROUND}"><span class="spinner"></span></div>
    <div class="actions">
      <button class="icon" data-glance="close" title="Close (Esc)">${icons.close}</button>
      <button class="icon" data-glance="keep" title="Open as a tab">${icons.expand}</button>
      <button class="icon" data-glance="split" title="Open beside this page">${icons.split}</button>
    </div>`;
  root.hidden = false;
  const hole = root.firstElementChild;
  const to = boxOf(hole);
  const scale = devicePixelRatio;
  const full = { w: Math.round((to.x + to.w) * scale) - Math.round(to.x * scale), h: Math.round((to.y + to.h) * scale) - Math.round(to.y * scale) };
  const scene = { id, parent, hole, shell: root, origin, layout: layout(), full, at: null, solid: 1, dim: 1, painted: 0, page: 0, since: 0, time: 0, sunk: over };
  if (quiet()) return settle(scene), scene;
  const from = origin ?? inside(to, 0.96);
  Object.assign(scene, { from: { ...from }, to, at: { ...from }, since: performance.now(), time: origin ? GROW : RISE, solid: 0, dim: 0 });
  put(scene);
  run();
  return scene;
}

/** Takes a glance out of the way of the next, still drawn, and past being clicked. */
function lift(scene) {
  const shell = document.createElement('div');
  shell.className = 'glance-out';
  const actions = root.querySelector('.actions');
  shell.append(scene.hole, actions);
  scene.hole.querySelector('.spinner')?.remove();
  document.body.append(shell);
  scene.shell = shell;
  if (!still()) actions.animate([{ opacity: getComputedStyle(actions).opacity }, { opacity: 0 }], { duration: 90, easing: 'ease-out', fill: 'forwards' });
  else actions.remove();
}

function leave(scene) {
  const from = scene.at ? { ...scene.at } : boxOf(scene.hole);
  // Back into the link only if the link is still where it was.
  const back = scene.origin?.page && scene.layout === layout() && showing().includes(scene.parent);
  lift(scene);
  scene.hole.classList.toggle('bare', scene.page === 1);
  Object.assign(scene, { leaving: true, was: { solid: scene.solid, dim: scene.dim }, from, at: { ...from }, to: back ? scene.origin : inside(from, 0.96), since: performance.now(), time: back ? BACK : FADE, hold: back ? 0.3 : 0 });
  going.add(scene);
  put(scene);
  run();
}

/** Another glance opens over this one, which goes under the interface to be dimmed as it does.
 *  The interface is drawn that way first: until then the host has its page above everything. */
function sink(scene) {
  lift(scene);
  if (scene.at) settle(scene);
  scene.hole.classList.add('sunk');
  scene.hole.style.setProperty('--sheet', 0);
  going.add(scene);
  requestAnimationFrame(() => requestAnimationFrame(() => {
    if (!going.has(scene)) return;
    scene.under = true;
    report();
  }));
}

/** It has become a tab. Its page slides to its pane from here, and the dimming goes with it. */
function keep(scene) {
  lift(scene);
  delete scene.hole.dataset.view;
  const shell = scene.shell;
  veil(scene.id, scene.hole, () => shell.remove());
}

/** Draws the glance as the model has it. */
drawing.glance = () => {
  const now = S.glance;
  if (open && open.id !== now?.id) {
    const was = open;
    open = null;
    if (was.sunk) {
      gone(was.sunk);
      was.sunk = null;
      was.dim = 1;
      tint(was);
    }
    let over = null;
    if (S.tabs.has(was.id)) keep(was);
    else if (!held.has(was.id)) gone(was);
    else if (now) sink((over = was));
    else leave(was);
    if (now) open = begin(now, over);
    else {
      root.hidden = true;
      root.replaceChildren();
    }
  } else if (now && !open) open = begin(now, null);
};
drawing.fit = size;

/** The model has let a glance go. Its page is closed now, or once it's out of sight. */
glancing.close = (id, atOnce) => {
  if (atOnce || quiet() || open?.id !== id) send('view.close', { id });
  else held.add(id);
};
/** Whether the glance is still on its way in, when a click isn't meant for what's around it. */
glancing.arriving = () => !!open?.at;

/** Puts everything where it's going, now. */
function finish() {
  for (const scene of [...going]) if (scene.leaving) gone(scene);
  if (open?.at) settle(open);
  report();
}
document.addEventListener('visibilitychange', () => document.hidden && finish());
window.addEventListener('resize', finish);

// ---------- The page showing on the sheet ----------

/** Runs in the page: answers once something of it has been drawn. */
function drawn() {
  return new Promise((done) => {
    const soon = () => requestAnimationFrame(() => done(true));
    const seen = (list) => list.some((each) => each.name === 'first-contentful-paint') && soon();
    new PerformanceObserver((list) => seen(list.getEntries())).observe({ type: 'paint', buffered: true });
  });
}

function paint(id) {
  if (open?.id !== id || open.painted) return;
  open.painted = performance.now();
  open.hole.querySelector('.spinner')?.remove();
  if (quiet()) {
    open.page = 1;
    tint(open);
    report();
  } else run();
}

on('view', (message) => {
  if (open?.id !== message.id || open.painted) return;
  // With nothing more to come there may be nothing to draw, or no page at all.
  if (message.loading === false || message.crashed) paint(message.id);
  else if (message.url && message.url !== 'about:blank') inPage(message.id, drawn).then((there) => there && paint(message.id));
});
