// How a glance comes and goes. It grows out of the link it was opened from and goes back into it,
// on the curve the panes slide on.
//
// What grows is a plain sheet of the window's own colour, since the page isn't there yet. The page
// is laid out once, at its full size, and the host draws a smaller picture of it to fit the sheet.
// It stays out of sight until it has something to show, and then fades in over the sheet: a page
// that's still loading is plain white, which would flash. Nothing here runs once it's in place.
//
// It lies over the pages and no further. Each tab has a glance of its own, and only the one over
// the tab in front is drawn: the others keep their pages, out of sight, until their tab is back.

import { S, showing, glanceOf, glancing } from './model.js';
import { send, on } from './host.js';
import { icons } from './icons.js';
import { GLIDE, eased, still } from './motion.js';
import { $, report, stage as drawing } from './view.js';
import { veil, pageArea, carrying, device, TIME } from './panes.js';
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
const pages = $('panes');
/** The glance that's drawn: `{ id, parent, hole, shell, area, origin, layout, at, from, to, since,
 *  time, solid, dim, painted, page, sunk, under }`. `area` is where the pages are, and so how far
 *  the dimming goes. `at` is where it is, `solid` how much of it can be seen,
 *  `dim` how far what's behind is dimmed and `page` how much of the page shows on the sheet. */
let open = null;
/** Those on their way out, and those another glance is opening over. */
const going = new Set();
/** Those the model has let go of, whose pages are closed here once they're out of sight. */
const held = new Set();
let frame = 0;
/** Where the pages are is changing, as the sidebar comes or goes: `{ from, to, since, size }`. */
let shift = null;
let tucked = null;

const quiet = () => still() || document.hidden;
const layout = () => [S.side.compact, S.side.width, innerWidth, innerHeight].join();
const boxOf = (element) => {
  const { left, top, width, height } = element.getBoundingClientRect();
  return { x: left, y: top, w: width, h: height };
};
const inside = ({ x, y, w, h }, by) => ({ x: x + (w * (1 - by)) / 2, y: y + (h * (1 - by)) / 2, w: w * by, h: h * by });

const same = (a, b) => ['x', 'y', 'w', 'h'].every((key) => Math.abs(a[key] - b[key]) < 0.01);

/** Lays what a glance is drawn in over the pages. */
function lay(scene, area) {
  scene.area = area;
  Object.assign(scene.shell.style, { left: `${area.x}px`, top: `${area.y}px`, width: `${area.w}px`, height: `${area.h}px`, borderRadius: S.window.fullscreen ? 0 : '' });
}

/** Cuts the glance out of everything drawn for the pages it's over: the lines round them and
 *  between them, and the bars at their tops. */
function cut(scene) {
  if (!scene) return void (pages.style.clipPath = '');
  const { x, y, w, h } = boxOf(scene.hole);
  const r = ROUND;
  pages.style.clipPath = `path(evenodd, "M0 0H${innerWidth}V${innerHeight}H0ZM${x + r} ${y}h${w - 2 * r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 ${-r} ${r}h${2 * r - w}a${r} ${r} 0 0 1 ${-r} ${-r}v${2 * r - h}a${r} ${r} 0 0 1 ${r} ${-r}Z")`;
}

/** Puts the sheet where it is now. */
function put(scene) {
  const { hole, at, area } = scene;
  const round = Math.min(ROUND, at.w / 2, at.h / 2);
  Object.assign(hole.style, { inset: 'auto', left: `${at.x - area.x}px`, top: `${at.y - area.y}px`, width: `${at.w}px`, height: `${at.h}px`, borderRadius: `${round}px` });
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
  const large = scene.at ? { sw: full.w, sh: full.h, fit: true } : shift && scene === open ? { sw: shift.size.w, sh: shift.size.h } : {};
  return { ...large, ...(fade < 1 ? { fade: Math.round(fade * 1000) / 1000 } : {}), ...(scene.under ? { under: true } : {}) };
}

function run() {
  if (!frame) frame = requestAnimationFrame(step);
}

function step() {
  frame = 0;
  const now = performance.now();
  for (const scene of [...going, open]) if (scene) move(scene, now);
  if (shift) follow(now);
  report();
  if (shift || open?.at || (open?.painted && open.page < 1) || [...going].some((each) => each.at)) run();
}

function move(scene, now) {
  if (scene.painted && scene.page < 1 && !scene.leaving) {
    const ready = Math.max(scene.painted, scene.since + scene.time * NEARLY);
    scene.page = Math.min(1, Math.max(0, now - ready) / REVEAL);
    if (scene.page === 1 && !scene.at) rest(scene);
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
  if (scene.page === 1) rest(scene);
}

/** From here on the page is under the interface, as any page is, so the sidebar, a menu or a card
 *  can lie over it. The interface makes the hole for it first. */
function rest(scene) {
  if (scene.under) return;
  cut(scene);
  requestAnimationFrame(() => requestAnimationFrame(() => {
    if (open !== scene || scene.at || scene.under) return;
    scene.under = true;
    report();
  }));
}

/** The sidebar came or went: the glance goes with the pages, which slide for as long. Its page is
 *  laid out once, at the larger of the two sizes. */
function follow(now = performance.now()) {
  const time = Math.min(1, (now - shift.since) / TIME);
  const by = eased(time);
  const area = {};
  for (const key of ['x', 'y', 'w', 'h']) area[key] = shift.from[key] + (shift.to[key] - shift.from[key]) * by;
  lay(open, area);
  if (time >= 1) shift = null;
  if (open.under) cut(open);
}

/** Keeps the glance over the pages, wherever they are now. */
function place(scene) {
  const area = pageArea();
  const slid = tucked !== S.side.compact;
  tucked = S.side.compact;
  if (same(shift?.to ?? scene.area, area)) return;
  if (scene.at) settle(scene);
  const from = scene.area;
  if (slid && !quiet() && !S.window.fullscreen) {
    const before = device(boxOf(scene.hole));
    lay(scene, area);
    const after = device(boxOf(scene.hole));
    shift = { from, to: area, since: performance.now(), size: { w: Math.max(before.w, after.w), h: Math.max(before.h, after.h) } };
    lay(scene, from);
    return run();
  }
  shift = null;
  lay(scene, area);
  if (scene.under) cut(scene);
}

/** It's out of sight: its page can be closed. */
function gone(scene) {
  going.delete(scene);
  scene.at = null;
  if (scene.shell !== root) scene.shell.remove();
  if (held.delete(scene.id)) send('view.close', { id: scene.id });
}

function begin(glance, over) {
  const { id, parent, origin } = glance;
  root.innerHTML = `<div class="hole" data-view="${id}" data-round="${ROUND}"><span class="spinner"></span></div>
    <div class="actions">
      <button class="icon" data-glance="close" title="Close (Esc)">${icons.close}</button>
      <button class="icon" data-glance="keep" title="Open as a tab">${icons.expand}</button>
      <button class="icon" data-glance="split" title="Open beside this page">${icons.split}</button>
    </div>`;
  root.hidden = false;
  const hole = root.firstElementChild;
  const scene = { id, parent, hole, shell: root, origin, at: null, solid: 1, dim: 1, painted: glance.painted ?? 0, page: 0, since: 0, time: 0, sunk: over };
  lay(scene, pageArea());
  tucked = S.side.compact;
  const to = boxOf(hole);
  Object.assign(scene, { layout: layout(), full: device(to) });
  if (scene.painted) {
    scene.page = 1;
    hole.querySelector('.spinner').remove();
  }
  // Seen before, it's simply there again.
  const again = glance.seen;
  glance.seen = true;
  if (again) {
    root.lastElementChild.style.animation = 'none';
    if (scene.painted) {
      scene.under = true;
      cut(scene);
    }
  }
  if (again || quiet()) return settle(scene), scene;
  const from = origin ?? inside(to, 0.96);
  Object.assign(scene, { from: { ...from }, to, at: { ...from }, since: performance.now(), time: origin ? GROW : RISE, solid: 0, dim: 0 });
  put(scene);
  run();
  return scene;
}

/** Takes a glance out of the way of the next, still drawn, and past being clicked. */
function lift(scene, behind = false) {
  const shell = document.createElement('div');
  shell.className = 'glance-out';
  const actions = root.querySelector('.actions');
  shell.append(scene.hole, actions);
  scene.hole.querySelector('.spinner')?.remove();
  root[behind ? 'before' : 'after'](shell);
  scene.shell = shell;
  lay(scene, scene.area);
  if (!still()) actions.animate([{ opacity: getComputedStyle(actions).opacity }, { opacity: 0 }], { duration: 90, easing: 'ease-out', fill: 'forwards' });
  else actions.remove();
}

function leave(scene) {
  const from = scene.at ? { ...scene.at } : boxOf(scene.hole);
  // Back into the link only if the link is still where it was.
  const back = scene.origin?.page && scene.layout === layout() && showing().includes(scene.parent);
  lift(scene);
  scene.under = false;
  scene.hole.classList.toggle('bare', scene.page === 1);
  Object.assign(scene, { leaving: true, was: { solid: scene.solid, dim: scene.dim }, from, at: { ...from }, to: back ? scene.origin : inside(from, 0.96), since: performance.now(), time: back ? BACK : FADE, hold: back ? 0.3 : 0 });
  going.add(scene);
  put(scene);
  run();
}

/** Another glance opens over this one, which goes under the interface to be dimmed as it does.
 *  The interface is drawn that way first: until then the host has its page above everything. */
function sink(scene) {
  if (scene.at) settle(scene);
  lift(scene, true);
  cut(scene);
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
  veil(scene.id, scene.hole, scene.area, () => shell.remove());
}

/** Its tab isn't in front any more. The page stays as it is, out of sight. */
function park(scene) {
  if (scene.at) settle(scene);
}

/** Draws the glance as the model has it. */
drawing.glance = () => {
  // While a tab is carried over the pages, they're what matters.
  const now = carrying() ? null : S.glance;
  if (open && open.id !== now?.id) {
    const was = open;
    open = null;
    shift = null;
    cut(null);
    if (was.sunk) {
      gone(was.sunk);
      was.sunk = null;
      was.dim = 1;
      tint(was);
    }
    let over = null;
    if (glanceOf(was.id)) park(was);
    else if (S.tabs.has(was.id)) keep(was);
    else if (!held.has(was.id)) gone(was);
    else if (now) sink((over = was));
    else leave(was);
    if (now) open = begin(now, over);
    else {
      root.hidden = true;
      root.replaceChildren();
    }
  } else if (open) place(open);
  else if (now) open = begin(now, null);
};
/** The page that's over the others, and has the mouse to itself. */
drawing.over = () => open?.id ?? null;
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
  if (open) {
    shift = null;
    lay(open, pageArea());
    if (open.under) cut(open);
  }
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
  const glance = glanceOf(id);
  if (!glance || glance.painted) return;
  glance.painted = performance.now();
  if (open?.id !== id) return;
  open.painted = glance.painted;
  open.hole.querySelector('.spinner')?.remove();
  if (!quiet()) return run();
  open.page = 1;
  tint(open);
  rest(open);
  report();
}

on('view', (message) => {
  const glance = glanceOf(message.id);
  if (!glance || glance.painted) return;
  // With nothing more to come there may be nothing to draw, or no page at all.
  if (message.loading === false || message.crashed) paint(message.id);
  else if (message.url && message.url !== 'about:blank') inPage(message.id, drawn).then((there) => there && paint(message.id));
});
