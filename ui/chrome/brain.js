// The brain view: every tab at once where the page was, each a live page drawn small, in groups that
// lie about a canvas like islands. The canvas can be dragged, and seen from nearer or further off.
//
// Where things are is said in the canvas's own units. The camera, `{ x, y, z }`, says what's seen of
// it: a place is drawn at itself times `z`, and moved by `x` and `y`.
//
// A few of the pages run, each drawn live: a card is a hole in the interface, as a pane is, and the
// host is told to draw the tab's own page under it, laid out at its full size and made smaller to
// fit. So a page isn't laid out again for this, and going to one only makes it larger. The ones that
// run are the ones being looked at, or making a sound. Twenty busy pages at once take several
// processor cores, so the rest show a small picture each, and take turns to wake and be pictured
// afresh. The pictures are stills.js's to keep.
//
// A tab whose page isn't loaded has nothing to draw: it's its last picture without its colours, or a plain card,
// until it's loaded from here or gone to.
//
// The interface and the pages are drawn by programs of their own, and what one draws reaches the screen a
// frame or more before what the other does. So a page can't keep up with a hole that moves. While the
// canvas moves each page stands behind a picture of itself, which is part of its card and so is always
// exactly on it. Once all's still, and the host says the page is in its place, the picture fades from it.
//
// Coming and going, the pages that were in front, or are about to be, are lifted over the interface
// while they travel, so nothing drawn for the cards shows through them.
//
// Which group a tab is in is kinds.js's to say, or the owner's, who can carry a card to another. How
// the groups lie is regions.js's, until the owner moves one by its name: then they're remembered.
//
// A click on a card opens its tab. The button it has under the mouse puts its page in use instead, where
// it is and as large as it is: the page has the mouse and the keyboard until the canvas is clicked. It's
// the host that hands it the mouse: see `using` in view.js.
//
// The tabs an AI tool opened are here too, each tool's in a group of its own, unless the owner would
// rather not. They can be looked at and gone to, but not sorted: they're the tool's, not the owner's.

import * as model from './model.js';
import { S, space, showing, veiled, titleOf, siteOf, keeps, shown, there, changed } from './model.js';
import { ask, on, send } from './host.js';
import { icons } from './icons.js';
import { flat } from './tree.js';
import { eased, still } from './motion.js';
import { menu, menuOpen } from './menu.js';
import { barOpen } from './bar.js';
import { titled } from './keys.js';
import { $, face, overlay, report, toast, stage as drawing } from './view.js';
import { homeOf, stageBox, pageArea, device } from './panes.js';
import { KINDS, kindOf } from './kinds.js';
import { rename } from './tabs.js';
import { describeFolder, findFolder } from './folders.js';
import { hush, unhush, hushAll, hushOver } from './hush.js';
import { stillOf, noteStill, sweepStills, bringStills, wantStills, awaited } from './stills.js';
import { shape, settle, outline } from './regions.js';
import { HUES, tone } from '../shared/looks.js';
import { mac, linux } from '../shared/platform.js';

const TIME = 260;
const ROUND = 9;
/** From near by a card's corners are no rounder than this in the window, or they'd cut into its page. */
const ROUNDEST = 14;
const BAR = 46;
/** How wide a card is on the canvas, and the room its cell has round it: at the sides, over it, and
 *  under it for the tab's name. */
const WIDE = 300;
const SIDE = 18;
const OVER = 18;
const UNDER = 46;
/** The room between groups, and over each for its name. */
const GAP = 150;
const NAME = 34;
/** What's left round everything when all of it is shown, in the window's pixels: enough for the outermost
 *  to be only lightly in the haze. */
const EDGE = 56;
/** The view doesn't open further off than this, where there'd be little to see on a card. */
const READ = 0.34;
/** The words are one size from anywhere, and from nearer than 100% they grow a little, by this power of
 *  the zoom, so they don't look lost beside what they name. Further off than FAINT the tabs' names
 *  begin to go, and at FAR they're gone. They get a little smaller from CLOSE on, where the cards
 *  stand near each other, and the groups' from SMALL on. */
const GROW = 0.3;
const FAINT = 0.48;
const FAR = 0.38;
const CLOSE = 0.6;
const SMALL = 0.3;
/** How far round itself the camera's movement eases, in ms: when it's sent somewhere, and when it's
 *  let go of while moving. */
const EASE = 65;
const COAST = 170;
/** A step of zoom, by button or key, and the most a turn of the wheel counts for. */
const STEP = 1.3;
const TURN = 24;
/** The dots on the canvas are this far apart, or up to twice it, however near it's seen from. */
const DOTS = 22;
/** How far in from the canvas's edges everything on it has come up to its full strength, and how long a
 *  card that's pointed at there takes to, in ms. */
const FADE = 180;
const CLEAR = 140;
/** How long after it was last moved by hand the canvas counts as still, in ms. */
const STILL = 120;
/** How much of the way it holds back: the higher, the nearer the edge most of the fading is. */
const CURVE = 2.5;
/** The most pages that run at once for being looked at or heard. With no more in sight than this,
 *  they all do. */
const LIVE = 6;
/** How many more are woken at a time to be pictured: while some have no picture, and after. */
const FIRST_TURNS = 4;
const TURNS = 1;
/** How long a page takes to draw itself once it's woken, how old a picture gets before it's taken
 *  again, and how often it's seen to. */
const WARM = 300;
const STALE = 8000;
const TICK = 150;
/** A picture is taken this much larger than its card: made smaller by the interface, its words are
 *  smoother than the page draws them that small. */
const SHARP = 2;
/** How long the canvas has to have been still before the pages are shown again, and how long the host is
 *  waited for to say they're in their places, in ms. */
const SETTLED = 120;
const PLACED = 250;
/** How long the pictures may take to reach the screen, at the very most: in ms, and in frames, which come
 *  later when there's much to do. A page that goes before then is seen off its card. */
const COVERED = 200;
const DRAWN = 8;
/** How old the picture that stands in for a page may get while somebody's at the canvas: of one that plays
 *  or is in use, and of the rest. And how often the first are taken again while the canvas moves. */
const FRESH = 1000;
const LASTS = 4000;
const PLAYS = 100;
/** How long after anybody last did anything at the canvas its pages' pictures are kept new, what counts as
 *  one that's changing (three pictures in this time), how new one of those has to be for the canvas to set
 *  off with it, and the longest that's waited for. */
const THERE = 3000;
const BUSY = 4000;
const NEW = 100;
const WAIT = 80;
/** How many pages are loaded at a time, when all of them are asked for, and how long one that never
 *  finishes is waited for: by the others, and before it's shown as it is. */
const AT_ONCE = 3;
const PATIENCE = 5000;
/** A card this narrow in the window has only the icon on its button, not the words. */
const SLIM = 150;

const WAYS = [['topic', 'Topic'], ['site', 'Site'], ['space', 'Workspace']];

const make = (tag, className = '', text = '') => Object.assign(document.createElement(tag), { className, textContent: text });
const svg = (name, about = {}) => {
  const made = document.createElementNS('http://www.w3.org/2000/svg', name);
  for (const [key, value] of Object.entries(about)) made.setAttribute(key, value);
  return made;
};

const root = $('brain');
const app = $('app');

root.innerHTML = `
  <div class="view"><div class="field"><div class="cards" role="listbox" aria-label="Every tab"></div></div><div class="words"><div class="names"></div><div class="tags"></div></div><div class="field hand"></div><svg class="haze" aria-hidden="true"></svg></div>
  <div class="none" hidden>No tabs open</div>
  <div class="top" data-cover>
    <div class="ways" role="tablist" aria-label="Group tabs by">${WAYS.map(([way, label]) => `<button role="tab" data-way="${way}">${label}</button>`).join('')}</div>
    <button class="tools" data-brain="tools" hidden>${icons.agent}AI tabs</button>
    <span class="grow"></span>
    <button class="load" hidden></button>
    <button class="icon" data-brain="close" title="Close (Esc)">${icons.close}</button>
  </div>
  <div class="zoom" data-cover>
    <button class="icon" data-brain="out" title="Zoom out (−)">${icons.minus}</button>
    <button class="much" data-brain="actual" title="Zoom to 100%"></button>
    <button class="icon" data-brain="in" title="Zoom in (+)">${icons.plus}</button>
    <i></i>
    <button class="icon" data-brain="fit" title="Show everything (0)">${icons.expand}</button>
    <button class="icon" data-brain="tidy" title="Put the groups back where they were" hidden>${icons.undo}</button>
  </div>`;
const field = root.querySelector('.field');
// What's held, over the words of the rest.
const hand = root.querySelector('.hand');
// What isn't made larger and smaller with the canvas, but put in its place in the window each time:
// it's as sharp while the canvas moves as when it's still.
const words = root.querySelector('.words');
const tags = root.querySelector('.tags');
const cardsBox = root.querySelector('.cards');
const names = root.querySelector('.names');
const loadAll = root.querySelector('.load');
const much = root.querySelector('.much');
const tidy = root.querySelector('[data-brain=tidy]');
const tools = root.querySelector('.tools');

// The window's colour, with the canvas's dots and the groups' ground, and a hole for each page: as the
// ground in panes.js. Nothing is cut out of the part under the sidebar. The dots are a box of
// their own, and so is what's drawn for the groups: the engine can move and scale a box as it was drawn,
// but would draw a part of an SVG again at every size on the way. No more boxes than that, as without a
// graphics card it's putting them together that takes the time.
const ground = make('div', 'ground');
const dotted = svg('svg', { class: 'dotted', 'aria-hidden': 'true' });
const dots = svg('pattern', { id: 'brain-dots', patternUnits: 'userSpaceOnUse', width: DOTS, height: DOTS });
const dot = svg('circle', { cx: DOTS / 2, cy: DOTS / 2 });
dots.append(dot);
dotted.append(dots, svg('rect', { width: '100%', height: '100%', fill: 'url(#brain-dots)' }));
const drawn = svg('svg', { class: 'drawn', 'aria-hidden': 'true' });
const land = svg('g', { class: 'land' });
const lines = svg('g', { class: 'lines' });
const ghost = svg('path', { class: 'ghost', hidden: '' });
drawn.append(land, lines, ghost);
ground.append(make('div', 'cover'), dotted, drawn);
root.prepend(ground);

// Everything on the canvas goes out towards its edges: the window's colour lies over it all, thicker the
// nearer the edge, and so over the pages too, which are under the interface. It stays where it is while
// the canvas moves, and isn't drawn again. A card that's being pointed at is let through it.
const haze = root.querySelector('.haze');
const EDGES = { left: [1, 0, 0, 0], right: [0, 0, 1, 0], top: [0, 1, 0, 0], bottom: [0, 0, 0, 1] };
const STEPS = 16;
const edges = svg('g');
const gaps = svg('g');
const clearing = svg('mask', { id: 'brain-clear', maskUnits: 'userSpaceOnUse', x: 0, y: 0, width: '100%', height: '100%' });
clearing.append(svg('rect', { width: '100%', height: '100%', fill: '#fff' }), gaps);
haze.append(clearing);
for (const [name, [x1, y1, x2, y2]] of Object.entries(EDGES)) {
  const shade = svg('linearGradient', { id: `brain-${name}`, x1, y1, x2, y2 });
  // It begins so slowly that where it does can't be seen.
  for (let i = 0; i <= STEPS; i++) shade.append(svg('stop', { offset: i / STEPS, 'stop-opacity': ((i / STEPS) ** CURVE).toFixed(4) }));
  edges.append(svg('rect', { fill: `url(#brain-${name})` }));
  haze.append(shade);
}
haze.append(edges);

/** The view while it's there: `{ phase, cards, groups, spots, cam, aim, slow, free, cell, front, picked,
 *  hover, keyed, using, queue, loading, veiled, since, placing, landing, places }`. `veiled` is since when
 *  pictures have stood in for the pages, or 0, `since` for how many frames, and it's `placing` while the
 *  host puts those in their `places`; `landing` is since when lifted ones have waited for that to go back under, or 0. `using` is
 *  the tab whose page is in use, `hover` the tab or
 *  the group that's pointed at, and `keyed` the tab the arrow keys have come to.
 *  `phase` is 'arming' before it's drawn, then 'open', then 'leaving'. The
 *  camera is at `cam`, on its way to `aim`, and is `free` once it has been moved by hand. A group's
 *  spot is `{ at, from, to, line, land, name, gap, clear }`. A card is `{ id, el, gap, clear, at,
 *  from, to, size, lifted, held, woken, looked, wanted, taking }`, with `size` its page's own in the
 *  screen's pixels. `clear` is how much either is let through the haze, from 0 to 1, by its `gap`.
 *  `woken` is when its page began to run, or null while it rests. One that's `looked` at is seen
 *  through its card; one that isn't runs behind its picture, to be pictured again. */
let open = null;
let frame = 0;
let since = 0;
let moving = false;
/** When the camera was last moved on, and when by hand. */
let stepped = 0;
let panned = 0;
/** Where the groups lie, as `{ way, shape, places }`, with `places` by group: kept while the window's
 *  open once the camera has been moved, and in the settings once a group has. */
let laid = null;
/** The camera as it was left, as `{ way, cam }`. */
let kept = null;
/** What's being dragged: `{ what, from, last, pointer, going, … }`, with `what` 'card', 'group' or 'canvas'. */
let drag = null;
/** Which of a tab's pages has been drawn whole, so one that's only now loading isn't shown blank. */
const ready = new Map();
/** The pages that were still loading when they were first looked at: `{ made, at }`, by tab. */
const waited = new Map();
let ticking = 0;
/** What the holes were last cut from. */
let cutAs = '';
/** And how near they were drawn for. */
let cutAt = 1e-9;
/** How round the cards' corners are, as they were last told. */
let rounded = 0;
/** When what's on the canvas last moved in the window, but for what's lifted, and when anybody last did
 *  anything to it. */
let shook = 0;
/** The last frame on which the canvas was kept waiting: see `waits`. */
let held = 0;
/** Whether the host can record a page. */
const casts = !mac && !linux;
let stirred = 0;

const quiet = () => still() || document.hidden;
const frames = (done) => requestAnimationFrame(() => requestAnimationFrame(done));

export const brainOpen = () => !!open && open.phase !== 'leaving';
/** What Escape does: leaves the page that's in use, and with none, the view. */
export const stepOut = () => (open.using ? leaveIt() : closeBrain());
/** The tab whose page is in use here, if one is. */
export const inUse = () => open?.using ?? null;
/** Whether a tab's page is being drawn here, and so is in use. */
export const inBrain = (id) => !!open && open.cards.has(id);

/** What app.js lends: a tab's own menu, and its volume as an item for one. */
const lent = { menu() {}, volume: () => null };
export const lendBrain = (more) => Object.assign(lent, more);

// ---------- Which tabs, in which groups ----------

const way = () => (WAYS.some(([each]) => each === S.settings.brainBy) ? S.settings.brainBy : 'topic');

/** The tabs that AI tools opened. They're in no workspace's lists. */
const toolTabs = () => [...S.tabs.values()].filter((tab) => tab.ai);
/** Whether a group is an AI tool's. One tool may be connected several times: it's one group. */
const isTool = (key) => !!key?.startsWith('ai:');
const toolOf = (tab) => S.ai?.clients.find((each) => each.client === tab.ai)?.name || 'AI tool';

/** Every tab but those behind a lock and those an AI tool opened, in the order they're listed. */
function everyTab() {
  const ids = [...S.essentials, ...S.spaces.flatMap((each) => [...each.pinned, ...each.tabs])];
  return [...new Set(ids)].map((id) => S.tabs.get(id)).filter((tab) => tab && !tab.ai && !veiled(tab.id));
}

const hues = [...HUES.keys()];
/** A site's colour: always the same one. */
const hueOf = (site) => hues[[...site].reduce((sum, letter) => (sum * 31 + letter.charCodeAt(0)) >>> 0, 7) % hues.length];
const siteGroup = (site) => ({ name: site, hue: hueOf(site) });

/** What a group's own name is kept under. Those with no kind are together by topic, and those alone by site. */
const namedAs = (key) => (key === 'other' && way() === 'site' ? 'alone' : key);
/** The name the owner gave a group, or the one it has by itself. */
const nameOf = (key, first) => S.settings.brainNames?.[namedAs(key)] || first;

/** The groups, as `{ key, name, first, hue, ids }`, with `first` the name it has by itself, by where the first of each is listed. */
function grouped() {
  const tabs = everyTab();
  const groups = new Map();
  const put = (key, about, tab) => {
    if (!groups.has(key)) groups.set(key, { key, ...about, ids: [] });
    groups.get(key).ids.push(tab.id);
  };
  const many = new Map();
  for (const tab of tabs) many.set(siteOf(tab.url), (many.get(siteOf(tab.url)) ?? 0) + 1);

  if (way() === 'space') {
    const at = new Map();
    for (const each of S.spaces) {
      for (const entry of [...each.tree, ...each.tabTree]) {
        if (entry.items) for (const id of flat(entry.items)) at.set(id, { key: `folder:${entry.id}`, name: S.spaces.length > 1 ? `${each.name} / ${entry.name}` : entry.name, hue: each.hue });
      }
    }
    for (const tab of tabs) {
      const home = model.spaceOf(tab.id);
      const { key, ...about } = model.isEssential(tab.id) ? { key: 'essentials', name: 'Essentials' } : at.get(tab.id) ?? { key: `space:${home.id}`, name: home.name, hue: home.hue };
      put(key, about, tab);
    }
  } else if (way() === 'site') {
    for (const tab of tabs) {
      const site = siteOf(tab.url);
      if (site && many.get(site) > 1) put(`site:${site}`, siteGroup(site), tab);
      else put('other', { name: 'One tab each', hue: '' }, tab);
    }
  } else {
    for (const tab of tabs) {
      const site = siteOf(tab.url);
      const chosen = S.settings.brainKinds?.[site];
      let key = chosen ?? kindOf(tab.url);
      if (!KINDS.has(key) && !String(key).startsWith('site:')) key = 'other';
      // A site that's nothing in particular, but has several tabs open, is a group of its own.
      if (key === 'other' && !chosen && site && many.get(site) > 1) key = `site:${site}`;
      put(key, KINDS.get(key) ?? siteGroup(key.slice(5)), tab);
    }
  }
  const late = (group) => (isTool(group.key) ? 2 : group.key === 'other' ? 1 : 0);
  if (S.settings.brainAi) for (const tab of toolTabs()) put(`ai:${toolOf(tab)}`, { name: toolOf(tab), hue: '' }, tab);
  for (const group of groups.values()) Object.assign(group, { first: group.name, name: nameOf(group.key, group.name) });
  return [...groups.values()].sort((a, b) => late(a) - late(b));
}

// ---------- Where they go ----------

const pinned = () => S.settings.brainPlaces?.[way()];

/** The part of the window the canvas is seen through. */
function sight() {
  const { x, w, h } = stageBox();
  return { x, y: BAR, w, h: h - BAR };
}

/** Works out where everything goes, and says whether anything did. */
function arrange() {
  const groups = grouped();
  const page = pageArea();
  const { w, h } = sight();
  const aspect = page.h / Math.max(1, page.w);
  const cell = (open.cell = { w: WIDE + 2 * SIDE, h: OVER + WIDE * aspect + UNDER, high: WIDE * aspect });
  const wide = Math.max(0.6, w / Math.max(1, h));
  const about = [wide.toFixed(2), aspect.toFixed(3)].join();
  if (laid?.way !== way()) laid = { way: way(), about, places: new Map(Object.entries(pinned() ?? {})) };
  // Until somebody has found their way about, they lie as suits the window best.
  if (laid.about !== about && !pinned() && !open.free) laid.places.clear();
  laid.about = about;

  for (const group of groups) {
    Object.assign(group, shape(group.ids.length));
    const place = laid.places.get(group.key);
    group.box = { key: group.key, w: group.columns * cell.w, h: group.rows * cell.h + NAME, ...(place && { x: place[0], y: place[1] - NAME }) };
  }
  // The one just put down stays where it was put, and the nearest to it make way first. Ones that
  // have no place yet go round the rest, the largest first.
  const fixed = groups.find((group) => group.key === open.fixed)?.box;
  if (fixed) open.fixed = null;
  const middle = (box) => [box.x + box.w / 2, box.y + box.h / 2];
  const [x, y] = fixed ? middle(fixed) : [0, 0];
  const off = (box) => (box === fixed ? -1 : Math.hypot(middle(box)[0] - x, middle(box)[1] - y));
  const boxes = groups.map((group) => group.box);
  const settled = settle([
    ...boxes.filter((box) => box.x !== undefined).sort((a, b) => off(a) - off(b)),
    ...boxes.filter((box) => box.x === undefined).sort((a, b) => b.w * b.h - a.w * a.h),
  ], { gap: GAP, wide });
  for (const box of settled) laid.places.set(box.key, [box.x, box.y + NAME]);

  let changed = false;
  const here = new Set();
  for (const group of groups) {
    const [left, top] = laid.places.get(group.key);
    group.path = outline(group.cells, { w: cell.w, h: cell.h, inset: 0, round: 22 });
    let spot = open.spots.get(group.key);
    if (!spot) open.spots.set(group.key, (spot = newSpot(group.key)));
    if (spot.to?.x !== left || spot.to?.y !== top) changed = true;
    spot.to = { x: left, y: top };
    group.ids.forEach((id, index) => {
      const [column, row] = group.cells[index];
      const to = { x: left + column * cell.w + SIDE, y: top + row * cell.h + OVER, w: WIDE, h: cell.high };
      let card = open.cards.get(id);
      if (!card) open.cards.set(id, (card = newCard(id)));
      here.add(id);
      card.size = device(homeOf(id));
      card.group = group.key;
      if (!card.to || ['x', 'y', 'w', 'h'].some((each) => Math.abs(card.to[each] - to[each]) > 0.1)) changed = true;
      card.to = to;
    });
  }
  for (const card of open.cards.values()) if (!here.has(card.id)) drop(card);
  for (const [key, spot] of open.spots) {
    if (groups.some((group) => group.key === key)) continue;
    for (const each of [spot.line, spot.land, spot.name]) each.remove();
    open.spots.delete(key);
  }
  open.groups = groups;
  return changed;
}

/** Remembers where the groups lie, now that one has been put somewhere. */
function keepPlaces() {
  const places = [...laid.places].slice(-200).map(([key, place]) => [key, place.map(Math.round)]);
  S.settings.brainPlaces = { ...S.settings.brainPlaces, [way()]: Object.fromEntries(places) };
  model.saveSettings();
}

/** Puts a group's corner at a place on the canvas, and has the others make way. */
function moveGroup(key, x, y) {
  laid.places.set(key, [x, y]);
  open.fixed = key;
  arrange();
  keepPlaces();
  dress();
  glide();
}

// ---------- The camera ----------

const screenOf = ({ x, y }) => ({ x: x * open.cam.z + open.cam.x, y: y * open.cam.z + open.cam.y });
const worldOf = (x, y) => ({ x: (x - open.cam.x) / open.cam.z, y: (y - open.cam.y) / open.cam.z });
const toWorld = (box) => ({ ...worldOf(box.x, box.y), w: box.w / open.cam.z, h: box.h / open.cam.z });

/** What some groups cover, with their names. */
function bounds(groups = open.groups) {
  const boxes = groups.map((group) => ({ ...open.spots.get(group.key).to, w: group.columns * open.cell.w, h: group.rows * open.cell.h }));
  if (!boxes.length) return { x: 0, y: 0, w: 1, h: 1 };
  const x = Math.min(...boxes.map((box) => box.x));
  const y = Math.min(...boxes.map((box) => box.y)) - NAME;
  return { x, y, w: Math.max(...boxes.map((box) => box.x + box.w)) - x, h: Math.max(...boxes.map((box) => box.y + box.h)) - y };
}

/** The camera that has a part of the canvas in the middle, as large as it goes but no more than `most`. */
function fitted(part, most = 1) {
  const box = sight();
  const z = Math.max(0.02, Math.min(most, (box.w - 2 * EDGE) / part.w, (box.h - 2 * EDGE) / part.h));
  return { x: box.x + box.w / 2 - (part.x + part.w / 2) * z, y: box.y + box.h / 2 - (part.y + part.h / 2) * z, z };
}

/** How near and how far it can be seen from: until a card fills the window, and a little further than
 *  all of it takes. */
const nearest = () => Math.max(1, (sight().w * 0.9) / WIDE);
const furthest = () => Math.min(0.25, fitted(bounds()).z * 0.7);

/** Keeps a camera where there's something to see: the middle of the window stays on the groups. */
function within(cam) {
  const z = Math.max(furthest(), Math.min(nearest(), cam.z));
  const all = bounds();
  const box = sight();
  const [x, y] = [box.x + box.w / 2, box.y + box.h / 2];
  return {
    x: x - Math.max(all.x, Math.min(all.x + all.w, (x - cam.x) / z)) * z,
    y: y - Math.max(all.y, Math.min(all.y + all.h, (y - cam.y) / z)) * z,
    z,
  };
}

/** The camera to begin with: all of it, or if that would be too small to read, the part with the tab
 *  in front, and no empty ground at an edge that could be filled. */
function overlook() {
  const all = bounds();
  const cam = fitted(all);
  if (cam.z >= READ) return cam;
  const box = sight();
  const z = READ;
  const card = open.cards.get(open.picked) ?? open.cards.values().next().value;
  const along = (from, room, start, size, middle) => {
    if (size * z + 2 * EDGE <= room) return from + room / 2 - (start + size / 2) * z;
    return Math.max(from + room - EDGE - (start + size) * z, Math.min(from + EDGE - start * z, from + room / 2 - middle * z));
  };
  return { x: along(box.x, box.w, all.x, all.w, card.to.x + card.to.w / 2), y: along(box.y, box.h, all.y, all.h, card.to.y + card.to.h / 2), z };
}

/** Sends the camera somewhere. */
function look(cam, slow = EASE) {
  open.aim = cam;
  open.slow = slow;
  shook = performance.now();
  if (quiet()) open.cam = { ...cam };
  run();
}

/** Moves it as a hand does: at once. */
function pan(dx, dy) {
  open.free = true;
  open.keyed = null;
  panned = shook = performance.now();
  open.aim = within({ ...open.cam, x: open.cam.x + dx, y: open.cam.y + dy });
  open.cam = { ...open.aim };
  run();
}

/** Zooms with a place in the window staying where it is: the middle, if none is named. */
function zoomBy(by, place = null, once = false) {
  const box = sight();
  const { x, y } = place ?? { x: box.x + box.w / 2, y: box.y + box.h / 2 };
  const z = Math.max(furthest(), Math.min(nearest(), open.aim.z * by));
  const times = z / open.aim.z;
  open.free = true;
  look(within({ x: x - (x - open.aim.x) * times, y: y - (y - open.aim.y) * times, z }));
  if (once) open.cam = { ...open.aim };
}

const settledCam = () => ['x', 'y', 'z'].every((each) => open.cam[each] === open.aim[each]);

/** Shows all of it. */
function showAll() {
  open.free = true;
  look(fitted(bounds()));
}

// ---------- Drawing ----------

function newCard(id) {
  const el = make('div', 'card');
  el.dataset.id = id;
  el.setAttribute('role', 'option');
  el.innerHTML = `<div class="sheet"><span class="face"></span><span class="why"></span></div><img class="still" alt="" draggable="false" decoding="sync" hidden>`;
  const tag = make('div', 'tag');
  tag.dataset.id = id;
  tag.innerHTML = `<div class="acts"><button class="here" data-brain="use" title="Use this page here, without opening it">${icons.use}<span>Use here</span></button><button class="shut" data-brain="shut">${icons.close}</button></div><div class="caption"><span class="face"></span><span class="label"></span><button class="sound" data-brain="sound" hidden></button><span class="does"><button data-brain="open" title="Open this tab">${icons.expand}</button><button data-brain="shut">${icons.close}</button></span></div>`;
  cardsBox.append(el);
  tags.append(tag);
  const card = { id, el, tag, at: null, from: null, to: null, size: null, gap: svg('rect'), clear: 0, lifted: false, held: false, woken: null, looked: false, wanted: false, taking: false, high: '', tagged: '', cast: null };
  cutAs = '';
  if (stillOf(id)?.src) picture(card, stillOf(id).src);
  return card;
}

function newSpot(key) {
  const spot = { at: null, from: null, to: null, line: svg('path'), land: svg('path'), name: make('div', 'name'), gap: svg('rect'), clear: 0 };
  spot.name.dataset.key = key;
  spot.name.title = 'Click to zoom in, drag to move';
  spot.name.append(make('span', 'what'), make('span', 'count'), Object.assign(make('button', 'pen'), { innerHTML: icons.rename, title: 'Rename' }));
  spot.name.lastChild.dataset.brain = 'name';
  if (isTool(key)) {
    spot.name.prepend(make('span', 'glyph'));
    spot.name.firstChild.innerHTML = icons.agent;
  }
  lines.append(spot.line);
  land.append(spot.land);
  names.append(spot.name);
  return spot;
}

function drop(card) {
  unrecord(card);
  card.el.remove();
  card.tag.remove();
  card.gap.remove();
  parted = '';
  open.cards.delete(card.id);
}

/** Whether a tab has a page worth drawing: one that's still arriving for the first time is blank. */
function alive(id) {
  const tab = S.tabs.get(id);
  if (!tab?.loaded || tab.crashed) return false;
  if (waited.get(id)?.made !== tab.made || !waited.has(id)) {
    waited.set(id, { made: tab.made, at: Date.now() });
    if (tab.loading) setTimeout(redraw, PATIENCE + 50);
  }
  if (!tab.loading || showing().includes(id) || Date.now() - waited.get(id).at > PATIENCE) ready.set(id, tab.made);
  return ready.has(id) && ready.get(id) === tab.made;
}

function inSight(card) {
  if (!card.at) return false;
  const { x, y } = screenOf(card.at);
  const box = sight();
  return x < box.x + box.w && x + card.at.w * open.cam.z > box.x && y < box.y + box.h && y + card.at.h * open.cam.z > box.y;
}

/** How wide a card's picture is wanted, in the window's pixels: from far off, larger than the card, so
 *  that there's something to see on the way nearer. */
const wideOf = (card) => Math.max(WIDE * 0.8, card.at.w * open.cam.z);

/** The cards whose pages are drawn now, the lifted ones last and so in front. */
function drawnNow() {
  const running = [...open.cards.values()].filter((card) => card.at && alive(card.id) && (card.lifted || card.woken !== null));
  return [...running.filter((card) => !card.lifted), ...running.filter((card) => card.lifted)];
}

/** Whether a page is there to be seen: once it has had time to draw. */
const drawable = (card) => card.woken !== null && card.looked && performance.now() - card.woken >= WARM;
/** Whether it's seen through its card, and not a picture of it. */
const through = (card) => card.lifted || (drawable(card) && !open.veiled);

/** Whether the cards are on their way somewhere, or were a moment ago. */
const astir = () => open.phase === 'open' && (moving || !settledCam() || performance.now() - shook < SETTLED);

/** Has pictures stand in for the pages, if there's any that would trail its card. */
function veil() {
  if (open.veiled || !astir() || !drawnNow().some((card) => !card.lifted && drawable(card))) return;
  open.veiled = performance.now();
  open.since = 0;
  open.hold = 0;
  freshen();
}

/** All's still: once the pages are in their places too, they're seen again. */
async function unveil() {
  const mine = open;
  mine.placing = true;
  report();
  await Promise.race([ask('layout.placed'), new Promise((done) => setTimeout(done, PLACED))]);
  mine.placing = false;
  if (open !== mine || open.phase !== 'open') return;
  // Off again meanwhile.
  if (astir()) return run();
  open.veiled = 0;
  cut();
  report();
  if (open.landing) {
    frames(() => open === mine && open.landing && alight());
  }
  run();
}

/** Whether a page is one whose picture is soon old: it's in use, making a sound, or was changing a moment
 *  ago. */
const lively = (card) => card.id === open.using || !!S.tabs.get(card.id)?.audible || (card.cast?.came.length > 2 && performance.now() - card.cast.came[0] < BUSY);
const shotAt = (card) => stillOf(card.id)?.at ?? -Infinity;
/** Whether its picture may be too old to stand in for it: the tab that was in front has been changing
 *  since it was last left, until it's pictured here. */
const behind = (card) => lively(card) || (card.id === open.picked && shotAt(card) < open.began);

/** Keeps the pictures that would stand in for the pages new, while somebody's at the canvas. */
function freshen() {
  const now = performance.now();
  const looking = !document.hidden && (open.veiled || open.hold || now - stirred < THERE);
  const seen = looking && open.phase === 'open' ? drawnNow().filter((card) => drawable(card) && inSight(card)) : [];
  if (casts) return record(new Set(seen), now);
  // One at a time.
  if (seen.some((card) => card.taking)) return;
  const old = (card) => {
    const still = stillOf(card.id);
    const tab = S.tabs.get(card.id);
    if (open.veiled || open.hold) return (open.veiled ? lively(card) : behind(card)) && now - shotAt(card) > PLAYS;
    if (!still?.src) return now - shotAt(card) > FRESH;
    if (still.url !== tab.url || still.w < wideOf(card) * 0.7 || (still.loading && !tab.loading)) return true;
    return still.at < stirred && now - still.at > (lively(card) ? FRESH : LASTS);
  };
  const [next] = seen.filter(old).sort((a, b) => shotAt(a) - shotAt(b));
  if (next) take(next);
}

/** On Windows the pages that are seen are recorded: the host hands over a picture whenever one of them
 *  changes, and the next only when it's asked for. So one that's still costs nothing, and one that plays
 *  goes on playing in its picture while the canvas moves, where the pictures are asked for at once. */
function record(seen, now) {
  let begun = false;
  for (const card of open.cards.values()) {
    const { cast } = card;
    const { url } = S.tabs.get(card.id) ?? {};
    if (cast && (!seen.has(card) || cast.url !== url || (!open.veiled && cast.w < wideOf(card) * 0.7))) unrecord(card);
    if (!seen.has(card)) continue;
    // One begins at a time, so that several don't all draw at once, unless it's needed now.
    if (!card.cast && (!begun || (open.hold && behind(card)))) {
      begun = true;
      const w = wideOf(card);
      card.cast = { url, w, came: [], owed: 0 };
      send('view.cast', { id: card.id, w: Math.round(Math.min(card.size.w, w * SHARP * (window.devicePixelRatio || 1))) });
    } else if (card.cast?.owed && (open.veiled || (open.hold && behind(card)) || now - card.cast.came.at(-1) > FRESH)) more(card);
  }
}

function more(card) {
  for (; card.cast.owed; card.cast.owed--) send('view.cast.more', { id: card.id });
}

function unrecord(card) {
  if (card.cast) send('view.cast.stop', { id: card.id });
  card.cast = null;
}

on('cast', ({ id, src }) => {
  const card = open?.cards.get(id);
  const { cast } = card ?? {};
  if (!cast || S.tabs.get(id)?.url !== cast.url) return;
  cast.came = [...cast.came, performance.now()].slice(-4);
  cast.owed++;
  picture(card, src);
  noteStill(id, { url: cast.url, w: cast.w, src });
  if (open.veiled) more(card);
});

/** Whether the canvas has to wait a moment before it sets off, for a new picture of a page that's always
 *  changing: with an old one, a film would jump back. */
function waits(now) {
  if (open.veiled || !astir()) return (open.hold = 0);
  const those = drawnNow().filter((card) => !card.lifted && drawable(card) && behind(card) && inSight(card));
  if (!open.hold) {
    if (those.every((card) => now - shotAt(card) < NEW)) return false;
    open.hold = now;
    freshen();
  }
  if (now - open.hold < WAIT && those.some((card) => shotAt(card) < open.hold)) return true;
  open.hold = 0;
  return false;
}

function picture(card, src) {
  const img = card.el.querySelector('.still');
  img.src = src;
  img.hidden = false;
  card.el.classList.add('pictured');
  return img.decode().catch(() => {});
}

const rest = (card) => {
  unrecord(card);
  Object.assign(card, { woken: null, looked: false });
};

/** Takes a page's picture, puts it on its card, and lets the page rest unless it has come to be
 *  looked at meanwhile. */
async function take(card) {
  const mine = open;
  const tab = S.tabs.get(card.id);
  const w = wideOf(card);
  const about = { url: tab.url, w, loading: tab.loading };
  card.taking = true;
  // No larger than the page is itself.
  const wide = Math.min(card.size.w, w * SHARP * (window.devicePixelRatio || 1));
  const src = (await ask('still', { id: card.id, w: Math.round(wide), h: Math.round((wide * filled(card)) / card.at.w) })) || '';
  if (src && open === mine && open.cards.get(card.id) === card) await picture(card, src);
  card.taking = false;
  if (open !== mine || open.cards.get(card.id) !== card) return;
  noteStill(card.id, { ...about, src: src || stillOf(card.id)?.src || '' });
  if (open.phase !== 'open' || card.wanted) return;
  rest(card);
  staff();
}

/** Decides which pages run. */
function staff() {
  if (open?.phase !== 'open') return;
  if (moving || open.hold || document.hidden) return freshen();
  const now = performance.now();
  const seen = [...open.cards.values()].filter((card) => alive(card.id) && inSight(card));
  const here = showing();
  const wants = (card) => (card.id === open.using ? 5 : card.id === open.hover || drag?.card === card ? 4 : S.tabs.get(card.id).audible ? 3 : here.includes(card.id) ? 2 : card.id === open.picked ? 1 : 0);
  const chosen = new Set(seen.length <= LIVE ? seen : seen.filter((card) => card.lifted || wants(card)).sort((a, b) => wants(b) - wants(a)).slice(0, LIVE));
  for (const card of open.cards.values()) {
    card.wanted = chosen.has(card);
    if (card.wanted) {
      card.looked = true;
      card.woken ??= now;
      // One that was carried off before its page was drawn.
      if (card.held && drag?.card === card && through(card)) card.lifted = true;
    } else if (card.woken !== null) {
      // One nobody can see isn't kept drawing for its picture.
      if (!alive(card.id) || !inSight(card)) rest(card);
      else if (!card.taking && now - card.woken >= WARM) take(card);
    }
  }
  // The rest take turns: first the ones with no picture, or one of another page, then the oldest.
  const age = (card) => {
    const still = stillOf(card.id);
    return !still ? Infinity : still.url !== S.tabs.get(card.id).url || still.w < wideOf(card) * 0.7 ? 1e9 + now - still.at : now - still.at;
  };
  const resting = settledCam() && !drag?.going ? seen.filter((card) => card.woken === null && age(card) > STALE).sort((a, b) => age(b) - age(a)) : [];
  const room = (resting.some((card) => age(card) === Infinity) ? FIRST_TURNS : TURNS) - [...open.cards.values()].filter((card) => card.woken !== null && !card.looked).length;
  for (const card of resting.slice(0, Math.max(0, room))) {
    card.woken = now;
  }
  cut();
  report();
  freshen();
}

function tick() {
  clearTimeout(ticking);
  if (open?.phase !== 'open') return;
  staff();
  ticking = setTimeout(tick, TICK);
}

/** Puts a card where it is on the canvas. Its words go with it, unless `cut` is about to see to them. */
function put(card, words = true) {
  const { x, y, w, h } = card.at;
  Object.assign(card.el.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
  if (words) putTag(card);
}

function putSpot(spot, words = true) {
  const { at, line, land } = spot;
  for (const each of [line, land]) each.setAttribute('transform', `translate(${at.x} ${at.y})`);
  if (words) putName(spot);
}

/** How large the words are, against their size at 100%. */
const wordy = () => Math.max(1, open.cam.z) ** GROW;

/** How round a card's corners are, on the canvas. */
const roundness = () => Math.min(ROUND, ROUNDEST / open.cam.z);

/** Puts a tab's name, the line round its card and its button where the card is in the window. */
function putTag(card, box = sight()) {
  const { tag, at } = card;
  const { z } = open.cam;
  const { x, y } = screenOf(at);
  const [w, h, size] = [at.w * z, at.h * z, wordy() * Math.min(1, z / CLOSE) ** 0.5];
  tag.hidden = x > box.x + box.w + 9 || x + w < box.x - 9 || y > box.y + box.h + 9 || y + h + 30 * size < box.y;
  if (tag.hidden) return;
  tag.classList.toggle('slim', w < SLIM);
  tag.style.transform = `translate(${x}px, ${y}px)`;
  // Moved without being made larger or smaller, there's nothing in it to lay out.
  const now = `${w} ${h} ${size}`;
  if (now === card.tagged) return;
  card.tagged = now;
  Object.assign(tag.style, { width: `${w}px`, height: `${h}px`, borderRadius: `${roundness() * z}px` });
  Object.assign(tag.lastChild.style, { transform: `scale(${size})`, width: `${(w - 2) / size}px` });
}

/** Puts a group's name over it. */
function putName({ at, name, wide }) {
  const { z } = open.cam;
  const { x, y } = screenOf(at);
  const size = wordy() * Math.min(1, z / SMALL);
  Object.assign(name.style, { transform: `translate(${x}px, ${y - 5 * size}px) scale(${size}) translateY(-100%)`, maxWidth: `${((wide + 100) * z) / size}px` });
}

/** Has a card over the words of the others, or back among them. */
const inHand = (card, on) => (on ? hand : cardsBox).append(card.el);

/** The part of a card its page fills: all of it, but for a page that's wider than the card is. */
const filled = (card) => Math.min(card.at.h, (card.at.w * card.size.h) / Math.max(1, card.size.w));

/** The outline of a page's hole in the window, with its corners rounded, less what's left of `from`. */
function hole({ x, y, w, h }, round, from) {
  const r = Math.min(round, w / 2, h / 2);
  // Only a sliver of it is past there.
  if (x + w - r < from) return '';
  const n = (value) => value.toFixed(2);
  // How far down a corner's curve is where it comes to `from`, if it does.
  const start = Math.max(x, from);
  const drop = start < x + r ? r - Math.sqrt(Math.max(0, r * r - (x + r - start) ** 2)) : 0;
  const bend = Math.max(start, x + r);
  const corner = (to) => `A${n(r)} ${n(r)} 0 0 1 ${to}`;
  return `M${n(bend)} ${n(y)}H${n(x + w - r)}${corner(`${n(x + w)} ${n(y + r)}`)}V${n(y + h - r)}${corner(`${n(x + w - r)} ${n(y + h)}`)}H${n(bend)}${corner(`${n(start)} ${n(y + h - drop)}`)}V${n(y + drop)}${corner(`${n(bend)} ${n(y)}`)}Z`;
}

/** Cuts a hole for each page that's drawn, and fills in the rest. */
function cut() {
  veil();
  const live = new Set(drawnNow().filter(through));
  const area = stageBox();
  const going = !settledCam();
  // Writing the same again would have the whole window drawn again, several times a second.
  const now = JSON.stringify([open.cam, going, area, [...open.cards.values()].map((card) => [card.id, card.lifted, live.has(card) && [card.at, filled(card)]])]);
  if (now === cutAs) return;
  cutAs = now;
  for (const card of open.cards.values()) {
    const on = live.has(card);
    card.el.classList.toggle('live', on);
    // Its picture is as high as its page is, which may leave some of the card bare.
    card.el.classList.toggle('stood', !on && open.veiled && drawable(card));
    const high = drawable(card) ? `${(100 * filled(card)) / card.at.h}%` : '';
    if (high !== card.high) card.el.style.setProperty('--high', (card.high = high));
    card.tag.classList.toggle('lifted', card.lifted);
  }
  const { x, y, z } = open.cam;
  // On its way, what's on the canvas is a picture that's moved and made larger or smaller: see brain.css.
  root.classList.toggle('gliding', going);
  const holes = [...live].map((card) => hole({ ...screenOf(card.at), w: card.at.w * z, h: filled(card) * z }, roundness() * z, area.x)).join('');
  ground.style.clipPath = holes && `path(evenodd, "M0 0H${window.innerWidth}V${window.innerHeight}H0Z${holes}")`;
  for (const each of [field, hand, drawn]) each.style.transform = `translate(${x}px, ${y}px) scale(${z})`;
  // Each change of it has every card drawn again, so half a pixel is let go until the canvas is still.
  const round = roundness();
  if (going ? Math.abs(round - rounded) * z > 0.5 : round !== rounded) {
    rounded = round;
    for (const each of [field, hand]) each.style.setProperty('--round', `${round.toFixed(2)}px`);
  }
  const box = sight();
  for (const card of open.cards.values()) if (card.at) putTag(card, box);
  for (const spot of open.spots.values()) if (spot.at) putName(spot);
  const near = 2 ** (Math.log2(z) - Math.floor(Math.log2(z)));
  const step = DOTS * near;
  dotted.style.transform = `translate(${(x % step) - step}px, ${(y % step) - step}px) scale(${near})`;
  // Two more each way than the window has room for: it can begin that far outside it.
  Object.assign(dotted.style, { width: `${window.innerWidth + 2 * DOTS}px`, height: `${window.innerHeight + 2 * DOTS}px` });
  // Once it's still, all the dots are of one size and the lines of one width, however near.
  if (!going) {
    dot.setAttribute('r', (0.9 / near).toFixed(3));
    drawn.style.setProperty('--thin', 1 / z);
  }
  fade();
  const percent = `${Math.round(z * 100)}%`;
  if (much.textContent !== percent) much.textContent = percent;
  field.classList.toggle('zooming', z !== open.aim.z);
  if (cutAt === z) return;
  cutAt = z;
  const seen = Math.max(0, Math.min(1, (z - FAR) / (FAINT - FAR))).toFixed(3);
  if (words.style.getPropertyValue('--seen') !== seen) words.style.setProperty('--seen', seen);
  root.classList.toggle('far', z <= FAR);
}

/** How far in the edges fade: less in a small window. */
const depth = ({ w, h }) => ({ wide: Math.min(FADE, w * 0.25), high: Math.min(FADE, h * 0.25) });

/** Puts the haze along the edges of the canvas. */
let faded = '';
function fade() {
  const { x, y, w, h } = sight();
  const now = [x, y, w, h].join();
  if (now === faded) return;
  faded = now;
  const { wide, high } = depth({ w, h });
  // A little over the edge, so nothing is left on it where a pixel is shared.
  const boxes = [[x - 1, y, wide + 1, h], [x + w - wide, y, wide + 1, h], [x, y - 1, w, high + 1], [x, y + h - high, w, high + 1]];
  boxes.forEach((box, i) => place(edges.children[i], ...box));
}

const place = (rect, ...box) => ['x', 'y', 'width', 'height'].forEach((name, i) => rect.setAttribute(name, box[i].toFixed(2)));

/** What was last let through it. */
let parted = '';
/** Lets what's to be read through the haze: the card or the name that's pointed at, the card the arrow
 *  keys have come to, the page in use, and what's travelling. Says whether any of it is on its way. */
function part(gone) {
  const box = sight();
  const { wide, high } = depth(box);
  const { z } = open.cam;
  // While the canvas itself is being moved, nothing on it is being pointed at. Cutting the gap afresh
  // for every step of it would be slow in WebKit, too.
  const moved = performance.now() - panned < STILL;
  const at = moved || (drag?.going && drag.what === 'canvas') ? null : open.hover;
  let more = moved && open.hover !== null;
  const now = [];
  const see = (thing, wanted, where) => {
    if (!wanted && !thing.clear) return;
    const [x, y, w, h, round] = where();
    const near = x < box.x + wide || y < box.y + high || x + w > box.x + box.w - wide || y + h > box.y + box.h - high;
    // Nobody sees it happen anywhere else.
    if (!near || quiet()) thing.clear = Number(wanted);
    else thing.clear = Math.max(0, Math.min(1, thing.clear + (wanted ? gone : -gone) / CLEAR));
    if (thing.clear !== Number(wanted)) more = true;
    // A lifted page is over the haze as it is. Its gap is there once it has landed, before it goes under.
    if (near && thing.clear && !(thing.lifted && (moving || thing.held))) now.push([thing.gap, x, y, w, h, round, thing.clear]);
  };
  for (const card of open.cards.values()) {
    if (!card.at) continue;
    see(card, card.id === at || card.id === open.keyed || card.id === open.using || card.lifted || card.el.parentNode === hand, () => {
      const { x, y } = screenOf(card.at);
      // With the line round it, and its name.
      const under = z > FAR ? 26 * wordy() : 0;
      return [x - 6, y - 6, card.at.w * z + 12, card.at.h * z + 12 + under, roundness() * z + 6];
    });
  }
  for (const [key, spot] of open.spots) see(spot, spot.at && (key === at || spot.name.matches('.naming')), () => {
    const { x, y, width, height } = spot.name.getBoundingClientRect();
    // With the button beside it.
    return [x, y, width + height * 1.2, height, 7];
  });
  const text = JSON.stringify(now.map(([, ...about]) => about));
  if (text === parted) return more;
  parted = text;
  gaps.replaceChildren(...now.map(([gap, x, y, w, h, round, clear]) => {
    place(gap, x, y, w, h);
    gap.setAttribute('rx', round.toFixed(2));
    gap.setAttribute('fill-opacity', clear.toFixed(3));
    return gap;
  }));
  // Without one there's nothing to work out: the haze is as it was drawn.
  if (now.length) edges.setAttribute('mask', 'url(#brain-clear)');
  else edges.removeAttribute('mask');
  return more;
}

/** What the host is told is on the screen while this is: see `report` in view.js. */
function panes(scale) {
  const { z } = open.cam;
  return drawnNow().map((card) => {
    // One behind its picture stays where it is until the canvas is still: moved as the picture goes up, it
    // could be seen to go first. The one in use has to be where the mouse finds it, once it's covered.
    const waits = open.veiled && !open.placing && !card.lifted && (card.id !== open.using || open.since < DRAWN || performance.now() - open.veiled < COVERED);
    const was = open.places.get(card.id);
    if (waits && was?.under) return was;
    // One under the interface is a little larger than its hole, never smaller. Its corners are cut by it.
    const [down, up] = card.lifted ? [Math.round, Math.round] : [Math.floor, Math.ceil];
    const at = screenOf(card.at);
    const x = down(at.x * scale);
    const y = down(at.y * scale);
    const place = {
      id: card.id, x, y,
      w: up((at.x + card.at.w * z) * scale) - x,
      h: up((at.y + filled(card) * z) * scale) - y,
      r: card.lifted ? Math.max(1, Math.round(roundness() * z * scale)) : 0, sw: card.size.w, sh: card.size.h, fit: true, ...(card.lifted ? {} : { under: true }),
    };
    open.places.set(card.id, place);
    return place;
  });
}

/** Whether a tab is one to be loaded with the others. When a tool's are is the tool's to say. */
const unloaded = (id) => !S.tabs.get(id).loaded && !S.tabs.get(id).ai;

/** The words, pictures and lines. */
function dress() {
  const here = space();
  for (const card of open.cards.values()) {
    const tab = S.tabs.get(card.id);
    const { el, tag } = card;
    const title = titleOf(tab);
    tag.classList.toggle('front', card.id === here?.active && open.picked !== null);
    tag.classList.toggle('chosen', card.id === open.picked);
    tag.classList.toggle('used', card.id === open.using);
    el.setAttribute('aria-selected', String(card.id === open.picked));
    el.setAttribute('aria-label', title);
    el.classList.toggle('asleep', !tab.loaded || !!tab.crashed);
    face(el.querySelector('.face'), tab);
    face(tag.querySelector('.face'), { ...tab, loading: false });
    const why = tab.crashed ? 'This page stopped' : tab.loaded ? '' : awaited(card.id) ? 'Fetching a preview' : 'Not loaded';
    const bare = !!tab.crashed || !stillOf(card.id)?.src;
    if (bare) el.querySelector('.still').hidden = true;
    el.classList.toggle('pictured', !bare);
    if (el.querySelector('.why').textContent !== why) el.querySelector('.why').textContent = why;
    const label = tag.querySelector('.label');
    if (label.textContent !== title) label.textContent = title;
    label.title = `${title}\n${shown(there(tab))}`.trim();
    const sound = tag.querySelector('.sound');
    // One that's turned down keeps it, and one with something to play has it under the mouse.
    const level = tab.volume ?? 1;
    const noisy = tab.muted || level === 0 ? 'muted' : tab.audible || level < 1 || tab.play ? 'sound' : '';
    if ((sound.dataset.state ?? '') !== noisy) {
      sound.dataset.state = noisy;
      sound.innerHTML = noisy ? icons[noisy] : '';
      sound.hidden = !noisy;
    }
    sound.classList.toggle('idle', noisy === 'sound' && !tab.audible && level === 1);
    sound.title = tab.muted ? 'Muted' : `Volume: ${Math.round(level * 100)}%`;
    for (const shut of tag.querySelectorAll('[data-brain=shut]')) shut.title = keeps(card.id) ? 'Unload tab' : 'Close tab';
  }

  for (const group of open.groups) {
    const spot = open.spots.get(group.key);
    const { line, land, name } = spot;
    for (const each of [line, land]) each.setAttribute('d', group.path);
    name.querySelector('.what').textContent = group.name;
    name.querySelector('.count').textContent = group.ids.length > 1 ? group.ids.length : '';
    spot.wide = group.columns * open.cell.w;
    for (const each of [line, land, name]) {
      tone(each, group.hue);
      each.classList.toggle('aimed', drag?.over === group.key || drag?.key === group.key);
    }
  }
  tidy.hidden = !pinned();
  tools.hidden = !toolTabs().length;
  tools.classList.toggle('on', !!S.settings.brainAi);
  tools.setAttribute('aria-pressed', String(!!S.settings.brainAi));
  tools.title = S.settings.brainAi ? 'Hide the tabs AI tools opened' : 'Show the tabs AI tools opened';

  root.querySelector('.none').hidden = open.cards.size > 0;
  for (const button of root.querySelectorAll('[data-way]')) {
    button.classList.toggle('on', button.dataset.way === way());
    button.setAttribute('aria-selected', String(button.dataset.way === way()));
  }
  const out = [...open.cards.keys()].filter(unloaded).length;
  loadAll.hidden = !out;
  if (out) loadAll.textContent = open.queue.length ? `Loading, ${out} to go` : `Load ${out} more`;
  loadAll.title = open.queue.length ? 'Stop loading' : `${out === 1 ? 'One tab isn’t' : `${out} tabs aren’t`} loaded. Loading shows the page as it is now`;
  // Another may be the one to be read now.
  if (open.phase !== 'arming') run();
}

// ---------- Moving ----------

function run() {
  if (!frame) frame = requestAnimationFrame(step);
}

function step() {
  frame = 0;
  if (!open) return;
  let more = false;
  const now = performance.now();
  const waiting = waits(now);
  const released = held && !waiting;
  // The time it's kept waiting is no part of the way: it would set off with a jump.
  if (held || waiting) since += now - Math.max(since, held || now);
  held = waiting ? now : 0;
  if (waiting) {
    stepped = now;
    return run();
  }
  if (released && drag?.going && drag.what === 'group') carry(true);
  const gone = Math.min(50, stepped ? now - stepped : 8);
  if (drag?.going && drag.what !== 'canvas') more = nudge(gone);
  if (moving || !settledCam()) shook = now;
  if (moving) {
    const time = Math.min(1, (now - since) / TIME);
    const by = eased(time);
    for (const card of open.cards.values()) {
      if (card.held) continue;
      for (const key of ['x', 'y', 'w', 'h']) card.at[key] = card.from[key] + (card.to[key] - card.from[key]) * by;
      put(card, false);
    }
    for (const [key, spot] of open.spots) {
      if (drag?.key === key) continue;
      for (const each of ['x', 'y']) spot.at[each] = spot.from[each] + (spot.to[each] - spot.from[each]) * by;
      putSpot(spot, false);
    }
    // The words of all of them are put in their places by `cut`, once.
    cutAs = null;
    if (time >= 1) arrived();
    else more = true;
  }
  if (!open) return;
  if (!settledCam()) {
    const { cam, aim } = open;
    const by = 1 - Math.exp(-gone / open.slow);
    for (const each of ['x', 'y', 'z']) cam[each] += (aim[each] - cam[each]) * by;
    if (Math.abs(aim.x - cam.x) < 0.3 && Math.abs(aim.y - cam.y) < 0.3 && Math.abs(aim.z / cam.z - 1) < 0.0005) open.cam = { ...aim };
    more = true;
  }
  stepped = now;
  if (open.veiled) open.since++;
  // Moved again before they were back under: from here on pictures stand in for them too.
  if (open.landing && !moving && shook > open.landing) alight();
  cut();
  if (part(gone)) more = true;
  report();
  if (open.veiled && !open.placing && open.phase === 'open') {
    if (astir()) more = true;
    else unveil();
  }
  if (more) run();
  else stepped = 0;
}

/** Sends every card to its place from where it is. */
function glide() {
  for (const card of open.cards.values()) {
    // One that has just come starts where it's going.
    card.at ??= { ...card.to };
    card.from = { ...card.at };
  }
  for (const spot of open.spots.values()) {
    spot.at ??= { ...spot.to };
    spot.from = { ...spot.at };
    putSpot(spot);
  }
  if (quiet()) return jump();
  moving = true;
  since = performance.now();
  run();
}

/** Puts every card in its place, now. */
function jump() {
  shook = performance.now();
  for (const card of open.cards.values()) {
    if (card.held) continue;
    card.at = { ...card.to };
    put(card);
  }
  for (const spot of open.spots.values()) {
    spot.at = { ...spot.to };
    putSpot(spot);
  }
  arrived();
  if (!open) return;
  cut();
  report();
  run();
}

function arrived() {
  moving = false;
  if (open.phase === 'leaving') return over();
  // The holes are cut, so the pages can go back under the interface.
  const mine = open;
  const ended = performance.now();
  frames(() => {
    if (open !== mine || moving || open.phase !== 'open') return;
    if (open.veiled) return (open.landing = performance.now());
    // They're where they'll be, and the host has them there: no picture has to stand in.
    if (settledCam() && shook <= ended) shook = -Infinity;
    alight();
  });
}

/** Puts the pages that travelled back under the interface. */
function alight() {
  if (moving || open.phase !== 'open') return;
  open.landing = 0;
  for (const card of open.cards.values()) if (!card.held) card.lifted = false;
  tick();
  run();
}

// ---------- Coming and going ----------

/** What says whether another tab has been gone to: the one in front, when, and how many there are. */
const stamp = () => {
  const id = showing().length ? space().active : null;
  return { id, space: S.space, glance: S.glance?.id ?? null, used: S.tabs.get(id)?.used, loaded: [...S.tabs.values()].filter((tab) => tab.loaded).length };
};

/** Does something that may bring another tab to the front without that meaning it was gone to. */
function quietly(act) {
  act();
  if (open) open.front = stamp();
}

export function openBrain() {
  if (open?.phase === 'leaving') over();
  if (open) return;
  open = { phase: 'arming', cards: new Map(), groups: [], spots: new Map(), cam: null, aim: null, slow: EASE, free: false, fixed: null, cell: null, front: stamp(), picked: space()?.active ?? null, hover: null, keyed: null, using: null, queue: [], loading: new Map(), veiled: 0, placing: false, landing: 0, hold: 0, began: performance.now(), places: new Map() };
  stirred = performance.now();
  hushAll();
  // It's as it was left, if it was moved about in. If not, all of it's laid out afresh.
  if (kept?.way !== way()) kept = null;
  if (kept) open.free = true;
  else laid = null;
  cutAs = '';
  cutAt = 1e-9;
  sweepStills();
  arrange();
  const front = open.cards.get(open.picked);
  open.cam = kept ? within(kept.cam) : overlook();
  if (kept && front) {
    const { x, y } = screenOf({ x: front.to.x + front.to.w / 2, y: front.to.y + front.to.h / 2 });
    const box = sight();
    if (x < box.x || x > box.x + box.w || y < box.y || y > box.y + box.h) open.cam = within({ ...open.cam, x: open.cam.x + box.x + box.w / 2 - x, y: open.cam.y + box.y + box.h / 2 - y });
  }
  open.aim = { ...open.cam };
  open.way = way();
  mark();
  const mine = open;
  bringStills(open.cards.keys(), (id) => open === mine && open.cards.has(id) && picture(open.cards.get(id), stillOf(id).src));
  // Those with none are fetched, the ones in the middle of the view first.
  const from = { x: sight().x + sight().w / 2, y: sight().y + sight().h / 2 };
  const far = ({ to }) => {
    const { x, y } = screenOf({ x: to.x + to.w / 2, y: to.y + to.h / 2 });
    return Math.hypot(x - from.x, y - from.y);
  };
  wantStills([...open.cards.values()].sort((a, b) => far(a) - far(b)).map((card) => card.id), (id) => {
    if (open !== mine || !brainOpen()) return;
    if (open.cards.has(id) && stillOf(id)?.src) picture(open.cards.get(id), stillOf(id).src);
    dress();
  });
  const coming = new Set(quiet() ? [] : showing());
  for (const card of open.cards.values()) {
    const from = coming.has(card.id) ? homeOf(card.id) : null;
    card.lifted = !!from;
    if (showing().includes(card.id)) Object.assign(card, { woken: 0, looked: true });
    card.at = from ? toWorld(from) : { ...card.to };
    put(card);
  }
  dress();
  overlay('brain', true);
  send('ui.focus');
  $('brain-toggle').classList.add('on');
  // The pages that travel are lifted first, where they stand. Only then is the rest drawn, under
  // them, or it would be over them for a moment.
  const show = () => {
    if (open !== mine || open.phase !== 'arming') return;
    open.phase = 'open';
    root.hidden = false;
    app.classList.add('brained');
    cut();
    if (!quiet()) for (const each of [field, drawn, words, root.querySelector('.top'), root.querySelector('.zoom')]) each.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160, easing: 'ease-out' });
    glide();
  };
  if (quiet()) show();
  else frames(show);
}

// ---------- Using a page where it is ----------

/** Puts a tab's page in use on its card. It's the tab in front from here on, so the address bar and the
 *  shortcuts are about it. */
function use(id) {
  const card = open.cards.get(id);
  if (!card || open.phase !== 'open') return;
  open.using = open.picked = id;
  open.keyed = null;
  quietly(() => model.activate(id));
  unhush(id);
  dress();
  staff();
  report();
}

/** Leaves the page that's in use, for the canvas. */
function leaveIt() {
  open.using = null;
  send('ui.focus');
  dress();
  staff();
  report();
}

/** The tab whose page is to have the mouse: the one in use. */
const usingNow = () => (open?.phase === 'open' && open.using && open.cards.get(open.using)?.at && !drag?.going ? open.using : null);

// The page has been given the keyboard, which isn't another tab being gone to.
on('focus', ({ id }) => {
  if (id && id === open?.using) open.front = stamp();
});
// A video in it that's to fill the screen can't from a card.
on('view', (message) => {
  if (message.fullscreen && brainOpen() && message.id === open.using) closeBrain(message.id);
});

/** Closes it, back to the tab in front or on to the tab `to`: its page grows out of its card. */
export function closeBrain(to = null) {
  if (!brainOpen()) return;
  if (drag) letGo(false);
  kept = open.free ? { way: way(), cam: { ...open.aim } } : null;
  open.using = null;
  if (to) quietly(() => model.activate(to));
  else if (S.glance || showing().length) send('view.focus', { id: S.glance?.id ?? space().active });
  if (open.phase === 'arming') return over();
  open.phase = 'leaving';
  freshen();
  open.queue = [];
  open.aim = { ...open.cam };
  $('brain-toggle').classList.remove('on');
  clearTimeout(ticking);
  const going = showing().map((id) => open.cards.get(id)).filter((card) => card?.at);
  if (quiet() || !going.length) return over();
  for (const each of [...open.cards.values(), ...open.spots.values()]) each.to = { ...(each.at ?? each.to) };
  for (const card of going) {
    const home = homeOf(card.id);
    // One that's resting is woken under its picture, which does the travelling for it.
    card.lifted = through(card) && alive(card.id);
    card.woken ??= performance.now();
    // Its page may be drawn before it arrives, but seen through the card it would be under the others.
    card.looked = card.lifted;
    card.tag.classList.toggle('going', !card.lifted);
    if (!card.lifted) inHand(card, true);
    card.size = device(home);
    card.to = toWorld(home);
  }
  glide();
}

export const toggleBrain = () => (brainOpen() ? closeBrain() : openBrain());

/** It's done with. The panes are drawn before the pages that stand over them are put back under. */
function over() {
  const mine = open;
  mine.phase = 'leaving';
  for (const card of mine.cards.values()) unrecord(card);
  wantStills();
  hushOver();
  clearTimeout(ticking);
  cancelAnimationFrame(frame);
  frame = 0;
  moving = false;
  root.hidden = true;
  app.classList.remove('brained');
  $('brain-toggle').classList.remove('on');
  const done = () => {
    if (open !== mine) return;
    open = null;
    lines.replaceChildren();
    names.replaceChildren();
    for (const each of [cardsBox, tags, hand]) each.replaceChildren();
    ground.style.clipPath = '';
    land.replaceChildren();
    overlay('brain', false);
    // What's played or shown goes by the tab in front, which may be another now.
    changed();
  };
  if (quiet()) done();
  else frames(done);
}

let sized = '';
let middle = null;

/** Keeps what was in the middle of the window there, when the window or the sidebar has changed. */
function follow() {
  const box = sight();
  const now = { x: box.x + box.w / 2, y: box.y + box.h / 2 };
  const { cam } = open;
  open.cam = open.free && middle ? within({ ...cam, x: cam.x + now.x - middle.x, y: cam.y + now.y - middle.y }) : overlook();
  open.aim = { ...open.cam };
  mark();
}

/** Notes how large the view is. */
function mark() {
  const box = sight();
  sized = Object.values(box).join();
  middle = { x: box.x + box.w / 2, y: box.y + box.h / 2 };
}

/** Something has changed: a tab came, went or moved, or another was gone to. */
function redraw() {
  if (!brainOpen()) return;
  for (const id of waited.keys()) if (!S.tabs.has(id)) ready.delete(id), waited.delete(id);
  const was = open.front;
  const now = stamp();
  open.front = now;
  // A glance opens over a whole page, and so does whatever is opened from one that isn't its own tab.
  if (now.glance && now.glance !== was.glance && now.id === was.id) return closeBrain();
  // A tab opened by the page in use is used in its place.
  const next = open.using && now.id !== was.id && S.tabs.get(now.id)?.from === open.using ? now.id : null;
  // The one that was in front being closed isn't going anywhere, nor is another being closed.
  const left = was.id && S.tabs.get(was.id)?.loaded;
  if (now.id && !next && (now.id !== was.id ? left || !was.id : now.used !== was.used && now.loaded === was.loaded)) return closeBrain();
  if (now.space !== was.space && left) return closeBrain();
  loadNext();
  const same = sized === Object.values(sight()).join();
  const by = way();
  const shifted = arrange();
  if (!open.cards.has(open.picked)) open.picked = null;
  if (open.using && !S.tabs.get(open.using)?.loaded) leaveIt();
  dress();
  if (open.phase === 'arming') return;
  if (!same) follow();
  else if (by !== open.way || (shifted && !open.free)) look(open.free ? within(open.aim) : overlook());
  open.way = by;
  if (!same) jump();
  else if (shifted) glide();
  else {
    cut();
    report();
  }
  if (next && open.cards.has(next)) {
    use(next);
    show(open.cards.get(next));
  }
}

drawing.brain = { on: () => !!open, panes, using: usingNow, draw: redraw };
document.addEventListener('visibilitychange', () => {
  if (document.hidden && open && moving) jump();
  staff();
});
window.addEventListener('resize', () => {
  if (!open) return;
  if (open.phase !== 'open') return over();
  if (drag) letGo(false);
  arrange();
  follow();
  dress();
  jump();
});

// ---------- Loading the ones that aren't ----------

/** Loads the next few of the tabs that were asked for, as the ones before them arrive. */
function loadNext() {
  for (const [id, at] of open.loading) if (!S.tabs.get(id)?.loading || Date.now() - at > PATIENCE) open.loading.delete(id);
  open.queue = open.queue.filter((id) => S.tabs.has(id) && !S.tabs.get(id).loaded);
  while (open.queue.length && open.loading.size < AT_ONCE) {
    const id = open.queue.shift();
    open.loading.set(id, Date.now());
    quietly(() => model.wake(id));
    hush(id, true);
  }
}

loadAll.addEventListener('click', () => {
  open.queue = open.queue.length ? [] : open.groups.flatMap((group) => group.ids).filter(unloaded);
  loadNext();
  changed();
});

// ---------- The mouse ----------

root.addEventListener('click', (event) => {
  if (!brainOpen()) return;
  const chosen = event.target.closest('[data-way]')?.dataset.way;
  if (chosen) return regroup(chosen);
  const id = event.target.closest('.card, .tag')?.dataset.id;
  switch (event.target.closest('[data-brain]')?.dataset.brain) {
    case 'close': return closeBrain();
    case 'out': return zoomBy(1 / STEP);
    case 'in': return zoomBy(STEP);
    case 'actual': return zoomBy(1 / open.aim.z);
    case 'fit': return showAll();
    case 'tidy': return tidyUp();
    case 'tools':
      S.settings.brainAi = !S.settings.brainAi;
      model.saveSettings();
      return changed();
    case 'shut': return quietly(() => model.closeTab(id));
    case 'use': return use(id);
    case 'open': return closeBrain(id);
    case 'sound': return soundMenu(id, event.target.closest('.sound'));
    case 'name': return nameGroup(event.target.closest('.name').dataset.key);
  }
  // One on the page in use was meant for the page, which hadn't been given the mouse yet.
  if (id) return id === open.using && !event.target.closest('.caption') ? undefined : closeBrain(id);
  if (event.target.closest('.top, .zoom, .naming')) return;
  const group = open.groups.find((each) => each.key === event.target.closest('.name')?.dataset.key);
  // Open ground: no card is marked any more.
  if (!group) open.picked = open.keyed = null;
  if (open.using) leaveIt();
  else dress();
  if (!group) return;
  open.free = true;
  look(fitted(bounds([group]), 1.6));
});
root.addEventListener('dblclick', (event) => brainOpen() && !event.target.closest('.card, .tag, .name, .top, .zoom') && showAll());
/** Notes which card the mouse is over, by itself or by its name, or which group's name. */
function hover(id) {
  for (const each of [open.hover, id]) {
    const card = open.cards.get(each);
    if (card) for (const part of [card.el, card.tag]) part.classList.toggle('over', each === id);
  }
  open.hover = id;
  run();
}

// Somebody's there, or at the page in use, which has the mouse and the keyboard to itself.
for (const each of ['pointermove', 'wheel', 'keydown']) window.addEventListener(each, () => (stirred = performance.now()), { capture: true, passive: true });
on('stir', () => (stirred = performance.now()));

root.addEventListener('mousemove', (event) => {
  const id = event.target.closest('.card, .tag')?.dataset.id ?? event.target.closest('.name')?.dataset.key ?? null;
  if (!open || open.hover === id || drag?.going) return;
  hover(id);
  staff();
});
root.addEventListener('mouseleave', () => open && hover(null));
root.addEventListener('auxclick', (event) => {
  const id = event.target.closest('.card, .tag')?.dataset.id;
  if (event.button === 1 && id && brainOpen()) quietly(() => model.closeTab(id));
});
root.addEventListener('mousedown', (event) => event.button === 1 && event.preventDefault());
root.addEventListener('contextmenu', (event) => {
  event.preventDefault();
  const key = event.target.closest('.name:not(.naming)')?.dataset.key;
  if (key) return groupMenu(key, event.clientX, event.clientY);
  const id = event.target.closest('.card, .tag')?.dataset.id;
  if (id) lent.menu(id, event.clientX, event.clientY, S.tabs.get(id).ai ? [] : [{ label: 'Group under', icon: 'move', items: kindItems(id) }, null]);
});

/** A tab's volume, under the button that shows it. */
function soundMenu(id, button) {
  const box = button.getBoundingClientRect();
  const { press, change, ...item } = lent.volume(id);
  // One kept quiet for the view is let go of: it's being asked for.
  const heard = (act) => (...about) => {
    unhush(id);
    return act(...about);
  };
  const wide = 230;
  menu(Math.min(box.left - 10, window.innerWidth - wide - 10), box.bottom + 6, [{ ...item, press: heard(press), change: heard(change) }], { width: wide, from: { x: box.left + box.width / 2, y: box.bottom }, onClose: () => open?.using && send('view.focus', { id: open.using }) });
}

/** Has a group's name be typed over where it stands. A workspace's or a folder's is its own name, and
 *  so changes everywhere. Another's is kept for this view, and left empty it has its first one back. */
function nameGroup(key) {
  const group = open.groups.find((each) => each.key === key);
  if (!group) return;
  // Too small to type in from far off.
  if (open.aim.z < SMALL) look(fitted(bounds([group])));
  const [what, id] = key.split(':');
  const place = what === 'space' ? S.spaces.find((each) => each.id === id) : what === 'folder' ? findFolder(id)?.folder : null;
  const done = (name) => {
    if (place && !name) return;
    if (what === 'folder') return describeFolder(id, { name });
    if (place) place.name = name;
    else callGroup(key, name === group.first ? '' : name);
    changed();
  };
  const { name } = open.spots.get(key);
  rename(name, place?.name ?? group.name, place ? 'Name' : group.first, done, () => {
    send('ui.focus');
    if (open) run();
  });
  name.querySelector('input').maxLength = 60;
  run();
}

/** Keeps a name for a group, or with none, forgets the one it had. */
function callGroup(key, name) {
  const { [namedAs(key)]: _, ...names } = S.settings.brainNames ?? {};
  S.settings.brainNames = name ? { ...names, [namedAs(key)]: name } : names;
  model.saveSettings();
  changed();
}

function groupMenu(key, x, y) {
  const group = open.groups.find((each) => each.key === key);
  if (!group) return;
  menu(x, y, [
    { label: 'Rename', icon: 'rename', run: () => nameGroup(key) },
    group.name !== group.first && { label: `Name it \u201c${group.first}\u201d again`, icon: 'undo', run: () => callGroup(key, '') },
    { label: 'Zoom to it', icon: 'expand', run: () => {
      open.free = true;
      look(fitted(bounds([group]), 1.6));
    } },
  ]);
}

function regroup(by) {
  if (by === way()) return;
  S.settings.brainBy = by;
  model.saveSettings();
  open.free = false;
  changed();
}

/** Forgets where the groups were put, and lays them out afresh. */
function tidyUp() {
  const { [way()]: _, ...places } = S.settings.brainPlaces;
  S.settings.brainPlaces = places;
  model.saveSettings();
  laid = null;
  open.free = false;
  arrange();
  dress();
  glide();
  look(overlook());
}

// A mouse's wheel zooms, since dragging is what moves the canvas. Two fingers on a touchpad move it, and
// a pinch, which comes as a wheel with Ctrl down, zooms. Which of them it is, is told by how the first
// of a run of turns looks: a mouse's come in whole clicks, straight up or down.
let mouse = false;
let wheeled = 0;
/** Which it is, from a host that can tell. A Mac's mouse sends a click as anything from a tenth of one up. */
let told = null;
/** Whether that host's wheels say how much of a click a turn is. A fine one takes several to a click. */
let parts = false;
on('wheel', (message) => ({ mouse: told, parts = false } = message));
root.addEventListener('wheel', (event) => {
  event.preventDefault();
  if (open?.phase !== 'open') return;
  const line = event.deltaMode === 1 ? 32 : 1;
  const [dx, dy] = [event.deltaX * line, event.deltaY * line];
  if (told !== null) mouse = told;
  else if (event.timeStamp - wheeled > 250) mouse = event.deltaMode === 1 || (!dx && Math.abs(dy) >= 40 && event.wheelDeltaY % 120 === 0);
  wheeled = event.timeStamp;
  const zooms = event.ctrlKey || event.metaKey || (mouse && !event.shiftKey);
  if (!zooms) return mouse ? pan(-(dx || dy), 0) : pan(-dx, -dy);
  const turn = told ? Math.sign(dy) * TURN * (parts ? Math.min(1, Math.abs(event.wheelDeltaY) / 120) : 1) : Math.max(-TURN, Math.min(TURN, dy));
  if (dy) zoomBy(Math.exp(-turn * 0.01), { x: event.clientX, y: event.clientY }, Math.abs(turn) < TURN);
}, { passive: false });

// A pinch as WebKit tells of it.
let pinched = 1;
root.addEventListener('gesturestart', (event) => {
  event.preventDefault();
  pinched = 1;
});
root.addEventListener('gesturechange', (event) => {
  event.preventDefault();
  if (open?.phase !== 'open') return;
  zoomBy(event.scale / pinched, { x: event.clientX, y: event.clientY }, true);
  pinched = event.scale;
});

// ---------- Dragging: the canvas, a group by its name, or a card to another group ----------

/** Puts a tab in a group: by topic it's the tab's whole site that goes, and stays; by workspace,
 *  the tab is moved. */
function regroupTab(id, key) {
  const tab = S.tabs.get(id);
  const group = open?.groups.find((each) => each.key === key);
  if (way() === 'topic') {
    const site = siteOf(tab.url);
    if (!site) return toast('Only a website can be moved to another group', 2600, 'move');
    const kinds = { ...S.settings.brainKinds };
    if (key === kindOf(tab.url) && key !== 'other') delete kinds[site];
    else kinds[site] = key;
    S.settings.brainKinds = kinds;
    model.saveSettings();
    changed();
    return toast(`${site} goes in ${group?.name ?? (KINDS.has(key) ? nameOf(key, KINDS.get(key).name) : 'its own group')}`, 2400, 'move');
  }
  const [what, to] = key.split(':');
  quietly(() => {
    if (what === 'essentials') return model.arrange([id], { list: 'essentials' });
    const home = S.spaces.find((each) => (what === 'space' ? each.id === to : model.find(each, to)));
    if (!home) return;
    model.arrange([id], what === 'space' ? { list: 'tabs', index: 0 } : { list: model.find(home, to).list, folder: to }, home);
  });
}

function kindItems(id) {
  const now = open?.cards.get(id)?.group;
  const site = siteOf(S.tabs.get(id)?.url);
  return [...KINDS].map(([key, { name }]) => ({ label: nameOf(key, name), checked: way() === 'topic' && key === now ? true : undefined, disabled: !site, run: () => {
    S.settings.brainBy = 'topic';
    regroupTab(id, key);
  } }));
}

/** The group whose cells a place in the window is in. */
function groupAt(x, y) {
  const at = worldOf(x, y);
  return open.groups.find((group) => {
    const { to } = open.spots.get(group.key);
    const column = Math.floor((at.x - to.x) / open.cell.w);
    const row = Math.floor((at.y - to.y) / open.cell.h);
    return group.cells.some(([a, b]) => a === column && b === row);
  })?.key ?? null;
}

/** What a card let go of on open ground does: its group goes there if there's nothing else in it, or
 *  by topic its site becomes a group of its own. `{ key, moves }`, or null if it goes back. */
function ownGround(card) {
  const group = open.groups.find((each) => each.key === card.group);
  const site = siteOf(S.tabs.get(card.id).url);
  const alone = way() === 'topic' ? group.ids.every((id) => siteOf(S.tabs.get(id).url) === site) : group.ids.length === 1;
  if (alone) return { key: group.key, moves: true };
  return way() === 'topic' && site ? { key: `site:${site}`, moves: false } : null;
}

root.addEventListener('pointerdown', (event) => {
  if (open?.phase !== 'open' || drag || event.target.closest('button, input, .top, .zoom')) return;
  const middle = event.button === 1;
  if (event.button !== 0 && !middle) return;
  const place = { x: event.clientX, y: event.clientY };
  drag = { what: 'canvas', from: place, last: place, pointer: event.pointerId, over: null, going: false, trail: [] };
  if (middle) return;
  const id = event.target.closest('.card, .tag')?.dataset.id;
  const key = event.target.closest('.name')?.dataset.key;
  if (id && way() !== 'site' && !S.tabs.get(id).ai) Object.assign(drag, { what: 'card', card: open.cards.get(id) });
  else if (key) Object.assign(drag, { what: 'group', group: key });
});

/** Takes hold of what's to be dragged, once it's plain that it is. */
function takeHold() {
  const { what, card, from } = drag;
  drag.going = true;
  open.free = true;
  root.setPointerCapture(drag.pointer);
  document.body.classList.add('dragging');
  const at = worldOf(from.x, from.y);
  if (what === 'canvas') root.classList.add('panning');
  else if (what === 'group') {
    const spot = open.spots.get((drag.key = drag.group));
    drag.grip = { x: at.x - spot.at.x, y: at.y - spot.at.y };
    drag.cards = open.groups.find((group) => group.key === drag.key).ids.map((id) => open.cards.get(id));
    for (const each of drag.cards) {
      each.held = true;
      inHand(each, true);
    }
    dress();
  } else {
    card.held = true;
    card.lifted = through(card);
    card.tag.classList.add('held');
    inHand(card, true);
    // A little smaller in the hand, so the groups under it can be seen, and held where it was taken.
    const by = Math.min(1, 220 / (card.at.w * open.cam.z));
    drag.grip = { x: (at.x - card.at.x) * by, y: (at.y - card.at.y) * by };
    card.at = { ...card.at, w: card.at.w * by, h: card.at.h * by };
  }
}

/** Has what's held be where the hand is. */
function carry(now = false) {
  const { what, card, last, grip } = drag;
  const at = worldOf(last.x, last.y);
  if (what === 'group') {
    shook = performance.now();
    // Its pages can't come along yet, so none of it goes: `step` sends it on.
    if (!now && (open.hold || waits(shook))) return run();
    const spot = open.spots.get(drag.key);
    const [dx, dy] = [at.x - grip.x - spot.at.x, at.y - grip.y - spot.at.y];
    for (const each of [spot, ...drag.cards]) {
      each.at.x += dx;
      each.at.y += dy;
    }
    putSpot(spot);
    for (const each of drag.cards) put(each);
    return;
  }
  card.at.x = at.x - grip.x;
  card.at.y = at.y - grip.y;
  put(card);
  const under = groupAt(last.x, last.y);
  // Nothing of the owner's can be put among a tool's tabs: let go of there, it goes back.
  const over = isTool(under) ? null : under;
  // Where it would lie by itself is drawn on open ground.
  const own = under || last.x < sight().x || last.y < BAR ? null : ownGround(card);
  drag.own = own && { ...own, x: at.x - open.cell.w / 2, y: at.y - open.cell.h / 2 };
  ghost.toggleAttribute('hidden', !own);
  if (own) {
    ghost.setAttribute('d', outline([[0, 0]], { w: open.cell.w, h: open.cell.h, inset: 0, round: 22 }));
    ghost.setAttribute('transform', `translate(${drag.own.x} ${drag.own.y})`);
  }
  const aimed = over === card.group ? null : over;
  if (aimed !== drag.over) {
    drag.over = aimed;
    dress();
  }
}

/** Moves the canvas along under something held at the window's edge. Says whether it did. */
function nudge(gone) {
  const box = sight();
  const { x, y } = drag.last;
  const push = (place, from, room) => Math.max(0, 48 - (place - from)) - Math.max(0, 48 - (from + room - place));
  const [dx, dy] = [push(x, box.x, box.w), push(y, box.y, box.h)].map((by) => Math.max(-48, Math.min(48, by)) * gone * 0.018);
  if (!dx && !dy) return false;
  const was = open.cam;
  pan(dx, dy);
  carry();
  return was.x !== open.cam.x || was.y !== open.cam.y;
}

window.addEventListener('pointermove', (event) => {
  if (!drag || event.pointerId !== drag.pointer) return;
  const { from, last } = drag;
  if (!drag.going) {
    if (Math.hypot(event.clientX - from.x, event.clientY - from.y) < 6 || (moving && drag.what !== 'canvas')) return;
    takeHold();
  }
  drag.last = { x: event.clientX, y: event.clientY };
  if (drag.what === 'canvas') {
    pan(event.clientX - last.x, event.clientY - last.y);
    drag.trail = [...drag.trail.filter((each) => event.timeStamp - each.time < 80), { ...drag.last, time: event.timeStamp }];
  } else carry();
  run();
});

function letGo(keep, time = 0) {
  const { what, card, cards, over: to, own, going, trail, key } = drag;
  if (!going) return (drag = null);
  if (what === 'group' && open.hold) carry(true);
  document.body.classList.remove('dragging');
  root.classList.remove('panning');
  ghost.toggleAttribute('hidden', true);
  // The click that ends a drag isn't one.
  for (const each of ['click', 'auxclick']) {
    window.addEventListener(each, swallow, true);
    setTimeout(() => window.removeEventListener(each, swallow, true), 0);
  }
  drag = null;
  if (what === 'canvas') {
    // What it was dragged by is under the mouse again.
    run();
    // It goes on a little way, if it was moving when it was let go of.
    const [first, last] = [trail[0], trail.at(-1)];
    if (!keep || trail.length < 2 || time - last.time > 40 || last.time - first.time < 8) return;
    const by = COAST / (last.time - first.time);
    return look(within({ ...open.cam, x: open.cam.x + (last.x - first.x) * by, y: open.cam.y + (last.y - first.y) * by }), COAST);
  }
  if (what === 'group') {
    for (const each of cards) {
      each.held = false;
      inHand(each, false);
    }
    if (!keep) return dress(), glide();
    const { x, y } = open.spots.get(key).at;
    return moveGroup(key, x, y);
  }
  card.held = false;
  card.tag.classList.remove('held');
  inHand(card, false);
  if (keep && to) regroupTab(card.id, to);
  else if (keep && own?.moves) return moveGroup(own.key, own.x, own.y);
  else if (keep && own) {
    laid.places.set(own.key, [own.x, own.y]);
    open.fixed = own.key;
    regroupTab(card.id, own.key);
    arrange();
    keepPlaces();
  }
  dress();
  // Where it goes now may only be known once the change has been drawn, which sends it on from here.
  glide();
}
const swallow = (event) => {
  event.stopPropagation();
  event.preventDefault();
};
window.addEventListener('pointerup', (event) => drag?.pointer === event.pointerId && letGo(true, event.timeStamp));
window.addEventListener('pointercancel', (event) => drag?.pointer === event.pointerId && letGo(false));

// ---------- The keyboard ----------

/** The card nearest in a direction, from the one that's picked. */
function beside(dx, dy) {
  const cards = [...open.cards.values()];
  const from = open.cards.get(open.picked)?.to;
  if (!from) return open.cards.get(space()?.active) ?? cards[0];
  let best = null;
  for (const card of cards) {
    const [x, y] = [card.to.x - from.x, card.to.y - from.y];
    const along = x * dx + y * dy;
    if (along < 1) continue;
    const cost = along + 3 * Math.abs(x * dy + y * dx);
    if (!best || cost < best.cost) best = { card, cost };
  }
  return best?.card;
}

/** Moves the canvas just enough to have a card in sight. */
function show(card) {
  const box = sight();
  const { x, y, z } = open.aim;
  const by = (from, to, start, room) => (from < start + EDGE ? start + EDGE - from : to > start + room - EDGE ? start + room - EDGE - to : 0);
  const dx = by(card.to.x * z + x, (card.to.x + card.to.w) * z + x, box.x, box.w);
  const dy = by(card.to.y * z + y, (card.to.y + card.to.h + UNDER) * z + y, box.y, box.h);
  if (!dx && !dy) return;
  open.free = true;
  look({ x: x + dx, y: y + dy, z });
}

window.addEventListener('keydown', (event) => {
  if (!brainOpen() || barOpen() || menuOpen() || event.ctrlKey || event.altKey || event.metaKey || event.target instanceof HTMLInputElement) return;
  const way = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
  if (way) {
    const card = beside(...way);
    if (card) {
      open.picked = open.keyed = card.id;
      show(card);
      dress();
    }
  } else if (event.key === 'Enter' && !event.target.closest?.('#brain button')) {
    if (open.picked) closeBrain(open.picked);
  } else if (event.key === 'Delete') {
    const id = open.picked;
    if (id) {
      open.picked = (beside(1, 0) ?? beside(-1, 0) ?? beside(0, 1) ?? beside(0, -1))?.id ?? null;
      open.keyed &&= open.picked;
      quietly(() => model.closeTab(id));
    }
  } else if (event.key === '+' || event.key === '=') zoomBy(STEP);
  else if (event.key === '-') zoomBy(1 / STEP);
  else if (event.key === '0') showAll();
  else if (event.key === 'Escape' && drag?.going) letGo(false);
  else return;
  event.preventDefault();
  event.stopImmediatePropagation();
}, true);
