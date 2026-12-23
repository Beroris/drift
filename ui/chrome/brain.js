// The brain view: every tab at once where the page was, in groups, each a live page drawn small.
//
// A few of the pages run, each drawn live: a card is a hole in the interface, as a pane is, and the
// host is told to draw the tab's own page under it, laid out at its full size and made smaller to
// fit. So a page isn't laid out again for this, and going to one only makes it larger. The ones that
// run are the ones being looked at, or making a sound. Twenty busy pages at once take several
// processor cores, so the rest show a small picture each, and take turns to wake and be pictured
// afresh. The pictures are kept in memory only, and stay in this window.
//
// A tab whose page isn't loaded has nothing to draw: it's a plain card, or its last picture faded,
// until it's loaded from here or gone to.
//
// Coming and going, the pages that were in front, or are about to be, are lifted over the interface
// while they travel, so nothing drawn for the cards shows through them.
//
// Which group a tab is in is kinds.js's to say, or the owner's, who can carry a card to another. How
// the groups lie is regions.js's.

import * as model from './model.js';
import { S, space, showing, veiled, titleOf, siteOf, keeps, shown, changed } from './model.js';
import { ask, send } from './host.js';
import { icons } from './icons.js';
import { flat } from './tree.js';
import { eased, still } from './motion.js';
import { menuOpen } from './menu.js';
import { barOpen } from './bar.js';
import { titled } from './keys.js';
import { $, face, overlay, report, toast, stage as drawing } from './view.js';
import { homeOf, stageBox, pageArea, device } from './panes.js';
import { KINDS, kindOf } from './kinds.js';
import { pack, outline } from './regions.js';
import { HUES, tone } from '../shared/looks.js';

const TIME = 260;
const ROUND = 9;
const BAR = 52;
const PAD = 10;
/** The room a cell has round its card: at the sides, over it for the group's name, and under it for
 *  the tab's. The line round a group runs INSET in from the cells' edges. */
const SIDE = 15;
const OVER = 24;
const UNDER = 38;
const INSET = 5;
/** Cards smaller than this say too little: past it the view scrolls. Nor are a few made huge. */
const LEAST = 190;
const LARGEST = 520;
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
/** How many pages are loaded at a time, when all of them are asked for, and how long one that never
 *  finishes is waited for: by the others, and before it's shown as it is. */
const AT_ONCE = 3;
const PATIENCE = 5000;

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
  <div class="field"><svg class="lines" aria-hidden="true"></svg><div class="cards" role="listbox" aria-label="Every tab"></div><div class="names"></div></div>
  <div class="none" hidden>No tabs open</div>
  <div class="top">
    <div class="ways" role="tablist" aria-label="Group tabs by">${WAYS.map(([way, label]) => `<button role="tab" data-way="${way}">${label}</button>`).join('')}</div>
    <span class="grow"></span>
    <button class="load" hidden></button>
    <button class="icon" data-brain="smaller" title="Smaller previews">${icons.minus}</button>
    <button class="icon" data-brain="larger" title="Larger previews">${icons.plus}</button>
    <button class="icon" data-brain="close" title="Close (Esc)">${icons.close}</button>
  </div>
  <div class="thumb" hidden></div>`;
const field = root.querySelector('.field');
const lines = root.querySelector('.lines');
const cardsBox = root.querySelector('.cards');
const names = root.querySelector('.names');
const loadAll = root.querySelector('.load');
const thumb = root.querySelector('.thumb');

// The window's colour, with a hole for each page: as the ground in panes.js.
const ground = svg('svg', { class: 'ground', 'aria-hidden': 'true' });
const mask = svg('mask', { id: 'brain-holes', maskUnits: 'userSpaceOnUse', x: 0, y: 0, width: '100%', height: '100%' });
const holes = svg('g');
mask.append(svg('rect', { width: '100%', height: '100%', fill: '#fff' }), holes);
ground.append(mask, svg('rect', { class: 'cover', width: '100%', height: '100%', mask: 'url(#brain-holes)' }));
root.prepend(ground);

/** The view while it's there: `{ phase, cards, groups, scroll, wanted, tall, front, picked, queue }`.
 *  `phase` is 'arming' before it's drawn, then 'open', then 'leaving'. A card is `{ id, el, hole, at,
 *  from, to, size, lifted, held, woken, looked, wanted, taking }`, with `size` its page's own in the screen's pixels.
 *  `woken` is when its page began to run, or null while it rests. One that's `looked` at is seen
 *  through its card; one that isn't runs behind its picture, to be pictured again. */
let open = null;
let frame = 0;
let since = 0;
let moving = false;
/** Fewer or more columns than would fit best, as the buttons ask for. */
let zoom = 0;
/** Which of a tab's pages has been drawn whole, so one that's only now loading isn't shown blank. */
const ready = new Map();
/** The pages that were still loading when they were first looked at: `{ made, at }`, by tab. */
const waited = new Map();
let drag = null;
let ticking = 0;
/** What the holes were last cut from. */
let cutAs = '';
/** The last picture of each tab's page: `{ src, url, w, at }`. `src` is empty if there wasn't one. */
const stills = new Map();

const quiet = () => still() || document.hidden;
const frames = (done) => requestAnimationFrame(() => requestAnimationFrame(done));

export const brainOpen = () => !!open && open.phase !== 'leaving';
/** Whether a tab's page is being drawn here, and so is in use. */
export const inBrain = (id) => !!open && open.cards.has(id);

/** What app.js lends: a tab's own menu. */
const lent = { menu() {} };
export const lendBrain = (more) => Object.assign(lent, more);

// ---------- Which tabs, in which groups ----------

const way = () => (WAYS.some(([each]) => each === S.settings.brainBy) ? S.settings.brainBy : 'topic');

/** Every tab but those behind a lock and those an AI tool opened, in the order they're listed. */
function everyTab() {
  const ids = [...S.essentials, ...S.spaces.flatMap((each) => [...each.pinned, ...each.tabs])];
  return [...new Set(ids)].map((id) => S.tabs.get(id)).filter((tab) => tab && !tab.ai && !veiled(tab.id));
}

const hues = [...HUES.keys()];
/** A site's colour: always the same one. */
const hueOf = (site) => hues[[...site].reduce((sum, letter) => (sum * 31 + letter.charCodeAt(0)) >>> 0, 7) % hues.length];
const siteGroup = (site) => ({ name: site, hue: hueOf(site) });

/** The groups, as `{ key, name, hue, ids }`, by where the first of each is listed. */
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
  return [...groups.values()].sort((a, b) => (a.key === 'other') - (b.key === 'other'));
}

// ---------- Where they go ----------

/** The grid that gives the largest cards with everything in sight, or failing that the smallest
 *  cards worth having, and a view that scrolls. */
function plan(counts, box, aspect) {
  const all = counts.reduce((sum, count) => sum + count, 0);
  const high = (card) => OVER + card * aspect + UNDER;
  const fits = (columns) => {
    const { rows, columns: used } = pack(counts, columns);
    return { columns, card: Math.min(LARGEST, box.w / used - 2 * SIDE, (box.h / rows - OVER - UNDER) / aspect) };
  };
  const widest = Math.max(1, Math.floor(box.w / (LEAST + 2 * SIDE)));
  let best = null;
  for (let columns = 1; columns <= Math.min(all, widest); columns++) {
    const next = fits(columns);
    if (!best || next.card > best.card + 0.5) best = next;
  }
  const natural = best && best.card >= LEAST ? best.columns : Math.min(all, widest);
  const columns = Math.max(1, Math.min(natural - zoom, Math.floor(box.w / (110 + 2 * SIDE))));
  zoom = natural - columns;
  const packed = pack(counts, columns);
  const across = Math.max(packed.columns, zoom ? columns : 0);
  let card = Math.min(zoom > 0 ? 900 : LARGEST, box.w / across - 2 * SIDE);
  if (!zoom && best?.card >= LEAST) card = Math.min(card, best.card);
  return { ...packed, w: card + 2 * SIDE, h: high(card), card };
}

let planned = { key: '' };

/** Works out where everything goes, and says whether anything did. */
function arrange() {
  const groups = grouped();
  const area = stageBox();
  const page = pageArea();
  const box = { x: area.x + PAD, y: BAR, w: area.w - 2 * PAD, h: area.h - BAR - PAD };
  const aspect = page.h / Math.max(1, page.w);
  const counts = groups.map((group) => group.ids.length);
  const key = [counts, zoom, area.x, area.w, area.h].join('|');
  if (planned.key !== key) {
    const grid = counts.length ? plan(counts, box, aspect) : { groups: [], rows: 0, columns: 0, w: 0, h: 0, card: 0 };
    planned = { key: [counts, zoom, area.x, area.w, area.h].join('|'), grid };
  }
  const { grid } = planned;
  const wide = grid.columns * grid.w;
  const tall = grid.rows * grid.h;
  const x = box.x + Math.max(0, (box.w - wide) / 2);
  const y = box.y + Math.max(0, (box.h - tall) / 2);

  open.over = Math.max(0, tall - box.h);
  open.wanted = Math.max(0, Math.min(open.over, open.wanted));
  open.scroll = Math.max(0, Math.min(open.over, open.scroll));

  let changed = false;
  const kept = new Set();
  groups.forEach((group, index) => {
    group.cells = grid.groups[index];
    group.path = outline(group.cells, { w: grid.w, h: grid.h, inset: INSET, round: 14 });
    group.x = x;
    group.y = y;
    group.ids.forEach((id, place) => {
      const [column, row] = group.cells[place];
      const to = { x: x + column * grid.w + SIDE, y: y + row * grid.h + OVER, w: grid.card, h: grid.card * aspect };
      let card = open.cards.get(id);
      if (!card) open.cards.set(id, (card = newCard(id)));
      kept.add(id);
      card.size = device(homeOf(id));
      card.group = group.key;
      if (!card.to || ['x', 'y', 'w', 'h'].some((each) => Math.abs(card.to[each] - to[each]) > 0.1)) changed = true;
      card.to = to;
    });
  });
  for (const card of open.cards.values()) if (!kept.has(card.id)) drop(card);
  open.groups = groups;
  open.grid = { x, y, ...grid };
  return changed;
}

// ---------- Drawing ----------

function newCard(id) {
  const el = make('div', 'card');
  el.dataset.id = id;
  el.setAttribute('role', 'option');
  el.innerHTML = `<div class="sheet"><span class="face"></span><span class="why"></span></div><img class="still" alt="" draggable="false" hidden><button class="icon shut" data-brain="shut">${icons.close}</button><div class="caption"><span class="face"></span><span class="label"></span><span class="sound"></span></div>`;
  cardsBox.append(el);
  const hole = svg('rect', { fill: '#000', rx: ROUND });
  const card = { id, el, hole, at: null, from: null, to: null, size: null, lifted: false, held: false, woken: null, looked: false, wanted: false, taking: false };
  cutAs = '';
  if (stills.get(id)?.src) picture(card, stills.get(id).src);
  return card;
}

function drop(card) {
  card.el.remove();
  card.hole.remove();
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

const inSight = (card) => !!card.at && card.at.y - open.scroll < stageBox().h && card.at.y + card.at.h - open.scroll > BAR - 8;

/** The cards whose pages are drawn now, the lifted ones last and so in front. */
function drawnNow() {
  const running = [...open.cards.values()].filter((card) => card.at && alive(card.id) && (card.lifted || card.woken !== null));
  return [...running.filter((card) => !card.lifted), ...running.filter((card) => card.lifted)];
}

/** Whether a page is seen through its card, and not a picture of it: once it has had time to draw. */
const through = (card) => card.lifted || (card.woken !== null && card.looked && performance.now() - card.woken >= WARM);

function picture(card, src) {
  const img = card.el.querySelector('.still');
  img.src = src;
  img.hidden = false;
  return img.decode().catch(() => {});
}

const rest = (card) => Object.assign(card, { woken: null, looked: false });

/** Takes a page's picture, puts it on its card, and lets the page rest unless it has come to be
 *  looked at meanwhile. */
async function take(card) {
  const mine = open;
  const tab = S.tabs.get(card.id);
  const about = { url: tab.url, w: card.at.w };
  card.taking = true;
  const by = SHARP * (window.devicePixelRatio || 1);
  const src = (await ask('still', { id: card.id, w: Math.round(card.at.w * by), h: Math.round(filled(card) * by) })) || '';
  if (src && open === mine && open.cards.get(card.id) === card) await picture(card, src);
  card.taking = false;
  if (open !== mine || open.cards.get(card.id) !== card) return;
  stills.set(card.id, { ...about, src: src || stills.get(card.id)?.src || '', at: performance.now() });
  if (open.phase !== 'open' || card.wanted) return;
  rest(card);
  staff();
}

/** Decides which pages run. */
function staff() {
  if (open?.phase !== 'open' || moving || document.hidden) return;
  const now = performance.now();
  const seen = [...open.cards.values()].filter((card) => alive(card.id) && inSight(card));
  const here = showing();
  const wants = (card) => (card.id === open.hover || card.held ? 4 : S.tabs.get(card.id).audible ? 3 : here.includes(card.id) ? 2 : card.id === open.picked ? 1 : 0);
  const chosen = new Set(seen.length <= LIVE ? seen : seen.filter((card) => card.lifted || wants(card)).sort((a, b) => wants(b) - wants(a)).slice(0, LIVE));
  for (const card of open.cards.values()) {
    card.wanted = chosen.has(card);
    if (card.wanted) {
      card.looked = true;
      card.woken ??= now;
      // One that was carried off before its page was drawn.
      if (card.held && through(card)) card.lifted = true;
    } else if (card.woken !== null) {
      // One nobody can see isn't kept drawing for its picture.
      if (!alive(card.id) || !inSight(card)) rest(card);
      else if (!card.taking && now - card.woken >= WARM) take(card);
    }
  }
  // The rest take turns: first the ones with no picture, or one of another page, then the oldest.
  const age = (card) => {
    const still = stills.get(card.id);
    return !still ? Infinity : still.url !== S.tabs.get(card.id).url || still.w < card.at.w * 0.7 ? 1e9 + now - still.at : now - still.at;
  };
  const resting = open.wanted === open.scroll ? seen.filter((card) => card.woken === null && age(card) > STALE).sort((a, b) => age(b) - age(a)) : [];
  const room = (resting.some((card) => age(card) === Infinity) ? FIRST_TURNS : TURNS) - [...open.cards.values()].filter((card) => card.woken !== null && !card.looked).length;
  for (const card of resting.slice(0, Math.max(0, room))) {
    card.woken = now;
  }
  cut();
  report();
}

function tick() {
  clearTimeout(ticking);
  if (open?.phase !== 'open') return;
  staff();
  ticking = setTimeout(tick, TICK);
}

function put(card) {
  const { x, y, w, h } = card.at;
  Object.assign(card.el.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
}

/** The part of a card its page fills: all of it, but for a page that's wider than the card is. */
const filled = (card) => Math.min(card.at.h, (card.at.w * card.size.h) / Math.max(1, card.size.w));

/** Cuts a hole for each page that's drawn, and fills in the rest. */
function cut() {
  const live = new Set(drawnNow().filter(through));
  const area = stageBox();
  // Writing the same again would have the whole window drawn again, several times a second.
  const now = JSON.stringify([open.scroll, open.over, area, [...open.cards.values()].map((card) => [card.id, card.lifted, live.has(card) && [card.at, filled(card)]])]);
  if (now === cutAs) return;
  cutAs = now;
  for (const card of open.cards.values()) {
    const on = live.has(card);
    card.el.classList.toggle('live', on);
    card.el.classList.toggle('lifted', card.lifted);
    if (on !== card.hole.isConnected) on ? holes.append(card.hole) : card.hole.remove();
    if (on) for (const [name, value] of Object.entries({ x: card.at.x, y: card.at.y, width: card.at.w, height: filled(card) })) card.hole.setAttribute(name, value);
  }
  holes.setAttribute('transform', `translate(0 ${-open.scroll})`);
  field.style.transform = `translateY(${-open.scroll}px)`;
  const room = area.h - BAR - PAD;
  thumb.hidden = open.over < 1;
  if (!thumb.hidden) {
    const long = Math.max(36, (room * room) / (room + open.over));
    Object.assign(thumb.style, { height: `${long}px`, transform: `translateY(${BAR + ((room - long) * open.scroll) / open.over}px)` });
  }
}

/** What the host is told is on the screen while this is: see `report` in view.js. */
function panes(scale) {
  return drawnNow().map((card) => {
    const x = Math.round(card.at.x * scale);
    const y = Math.round((card.at.y - open.scroll) * scale);
    return {
      id: card.id, x, y,
      w: Math.round((card.at.x + card.at.w) * scale) - x,
      h: Math.round((card.at.y - open.scroll + filled(card)) * scale) - y,
      // One under the interface has its corners cut by the hole it's seen through.
      r: card.lifted ? Math.max(1, Math.round(ROUND * scale)) : 0, sw: card.size.w, sh: card.size.h, fit: true, ...(card.lifted ? {} : { under: true }),
    };
  });
}

/** The words, pictures and lines. */
function dress() {
  const here = space();
  for (const card of open.cards.values()) {
    const tab = S.tabs.get(card.id);
    const { el } = card;
    const title = titleOf(tab);
    el.classList.toggle('front', card.id === here?.active);
    el.classList.toggle('picked', card.id === open.picked);
    el.setAttribute('aria-selected', String(card.id === open.picked));
    el.setAttribute('aria-label', title);
    el.classList.toggle('asleep', !tab.loaded || !!tab.crashed);
    for (const slot of el.querySelectorAll('.face')) face(slot, slot.parentElement.className === 'sheet' ? tab : { ...tab, loading: false });
    const why = tab.crashed ? 'This page stopped' : tab.loaded ? '' : 'Not loaded';
    if (tab.crashed || !stills.get(card.id)?.src) el.querySelector('.still').hidden = true;
    if (el.querySelector('.why').textContent !== why) el.querySelector('.why').textContent = why;
    const label = el.querySelector('.label');
    if (label.textContent !== title) label.textContent = title;
    label.title = `${title}\n${shown(tab.url)}`;
    const sound = el.querySelector('.sound');
    const noisy = tab.muted ? 'muted' : tab.audible ? 'sound' : '';
    if ((sound.dataset.state ?? '') !== noisy) {
      sound.dataset.state = noisy;
      sound.innerHTML = noisy ? icons[noisy] : '';
    }
    el.querySelector('.shut').title = keeps(card.id) ? 'Unload tab' : 'Close tab';
  }

  // One line and one name for each group, kept from one drawing to the next.
  const lineOf = new Map([...lines.children].map((each) => [each.dataset.key, each]));
  const nameOf = new Map([...names.children].map((each) => [each.dataset.key, each]));
  for (const group of open.groups) {
    let line = lineOf.get(group.key);
    let name = nameOf.get(group.key);
    if (!line) {
      line = svg('path');
      name = make('div', 'name');
      line.dataset.key = name.dataset.key = group.key;
      name.append(make('span'), make('span', 'count'));
      lines.append(line);
      names.append(name);
    }
    lineOf.delete(group.key);
    nameOf.delete(group.key);
    line.setAttribute('d', group.path);
    line.setAttribute('transform', `translate(${group.x} ${group.y})`);
    name.firstChild.textContent = group.name;
    name.lastChild.textContent = group.ids.length > 1 ? group.ids.length : '';
    // On the line, at the start of the group's first row.
    const [column, row] = group.cells[0];
    let across = 1;
    while (group.cells.some(([a, b]) => b === row && a === column + across)) across++;
    Object.assign(name.style, { left: `${group.x + column * open.grid.w + INSET + 12}px`, top: `${group.y + row * open.grid.h + INSET}px`, maxWidth: `${across * open.grid.w - 2 * INSET - 24}px` });
    for (const each of [line, name]) {
      tone(each, group.hue);
      each.classList.toggle('aimed', drag?.over === group.key);
    }
  }
  for (const each of [...lineOf.values(), ...nameOf.values()]) each.remove();

  root.querySelector('.none').hidden = open.cards.size > 0;
  for (const button of root.querySelectorAll('[data-way]')) {
    button.classList.toggle('on', button.dataset.way === way());
    button.setAttribute('aria-selected', String(button.dataset.way === way()));
  }
  const out = [...open.cards.keys()].filter((id) => !S.tabs.get(id).loaded).length;
  loadAll.hidden = !out;
  if (out) loadAll.textContent = open.queue.length ? `Loading, ${out} to go` : `Load ${out} more`;
  loadAll.title = open.queue.length ? 'Stop loading' : `${out === 1 ? 'One tab isn’t' : `${out} tabs aren’t`} loaded, so there’s nothing to preview`;
}

// ---------- Moving ----------

function run() {
  if (!frame) frame = requestAnimationFrame(step);
}

function step() {
  frame = 0;
  if (!open) return;
  let more = false;
  if (moving) {
    const time = Math.min(1, (performance.now() - since) / TIME);
    const by = eased(time);
    for (const card of open.cards.values()) {
      if (card.held) continue;
      for (const key of ['x', 'y', 'w', 'h']) card.at[key] = card.from[key] + (card.to[key] - card.from[key]) * by;
      put(card);
    }
    if (time >= 1) arrived();
    else more = true;
  }
  if (!open) return;
  const left = open.wanted - open.scroll;
  if (Math.abs(left) > 0.5) {
    open.scroll += left * 0.24;
    more = true;
  } else open.scroll = open.wanted;
  cut();
  report();
  if (more) run();
}

/** Sends every card to its place from where it is. */
function glide() {
  for (const card of open.cards.values()) {
    // One that has just come starts where it's going.
    card.at ??= { ...card.to };
    card.from = { ...card.at };
  }
  if (quiet()) return jump();
  moving = true;
  since = performance.now();
  run();
}

/** Puts every card in its place, now. */
function jump() {
  for (const card of open.cards.values()) {
    if (card.held) continue;
    card.at = { ...card.to };
    put(card);
  }
  arrived();
  if (!open) return;
  cut();
  report();
}

function arrived() {
  moving = false;
  if (open.phase === 'leaving') return over();
  // The holes are cut, so the pages can go back under the interface.
  const mine = open;
  frames(() => {
    if (open !== mine || moving || open.phase !== 'open') return;
    for (const card of open.cards.values()) if (!card.held) card.lifted = false;
    tick();
  });
}

// ---------- Coming and going ----------

/** What says whether another tab has been gone to: the one in front, when, and how many there are. */
const stamp = () => {
  const id = showing().length ? space().active : null;
  return { id, space: S.space, used: S.tabs.get(id)?.used, loaded: [...S.tabs.values()].filter((tab) => tab.loaded).length };
};

/** Does something that may bring another tab to the front without that meaning it was gone to. */
function quietly(act) {
  act();
  if (open) open.front = stamp();
}

export function openBrain() {
  if (open?.phase === 'leaving') over();
  if (open) return;
  open = { phase: 'arming', cards: new Map(), groups: [], scroll: 0, wanted: 0, over: 0, front: stamp(), picked: space()?.active ?? null, hover: null, queue: [], loading: new Map() };
  zoom = 0;
  planned = { key: '' };
  // A tab that has gone, or been locked away, leaves no picture behind.
  for (const id of stills.keys()) if (!S.tabs.has(id) || veiled(id)) stills.delete(id);
  arrange();
  const front = open.cards.get(open.picked);
  if (front && open.over) open.scroll = open.wanted = Math.max(0, Math.min(open.over, front.to.y + front.to.h + UNDER - stageBox().h + PAD));
  const coming = new Set(quiet() ? [] : showing());
  for (const card of open.cards.values()) {
    const from = coming.has(card.id) ? homeOf(card.id) : null;
    card.lifted = !!from;
    if (showing().includes(card.id)) Object.assign(card, { woken: 0, looked: true });
    card.at = from ? { ...from, y: from.y + open.scroll } : { ...card.to };
    put(card);
  }
  dress();
  overlay('brain', true);
  send('ui.focus');
  $('brain-toggle').classList.add('on');
  // The pages that travel are lifted first, where they stand. Only then is the rest drawn, under
  // them, or it would be over them for a moment.
  const mine = open;
  const show = () => {
    if (open !== mine || open.phase !== 'arming') return;
    open.phase = 'open';
    root.hidden = false;
    app.classList.add('brained');
    cut();
    if (!quiet()) for (const each of [field, root.querySelector('.top')]) each.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160, easing: 'ease-out' });
    glide();
  };
  if (quiet()) show();
  else frames(show);
}

/** Closes it, back to the tab in front or on to the tab `to`: its page grows out of its card. */
export function closeBrain(to = null) {
  if (!brainOpen()) return;
  if (drag) letGo(false);
  if (to) quietly(() => model.activate(to));
  else if (S.glance || showing().length) send('view.focus', { id: S.glance?.id ?? space().active });
  if (open.phase === 'arming') return over();
  open.phase = 'leaving';
  open.queue = [];
  open.wanted = open.scroll;
  $('brain-toggle').classList.remove('on');
  clearTimeout(ticking);
  const going = showing().map((id) => open.cards.get(id)).filter((card) => card?.at);
  if (quiet() || !going.length) return over();
  for (const card of open.cards.values()) card.to = { ...card.at };
  for (const card of going) {
    const home = homeOf(card.id);
    // One that's resting is woken under its picture, which does the travelling for it.
    card.lifted = through(card) && alive(card.id);
    card.woken ??= performance.now();
    // Its page may be drawn before it arrives, but seen through the card it would be under the others.
    card.looked = card.lifted;
    card.el.classList.toggle('going', !card.lifted);
    card.size = device(home);
    card.to = { ...home, y: home.y + open.scroll };
  }
  glide();
}

export const toggleBrain = () => (brainOpen() ? closeBrain() : openBrain());

/** It's done with. The panes are drawn before the pages that stand over them are put back under. */
function over() {
  const mine = open;
  mine.phase = 'leaving';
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
    cardsBox.replaceChildren();
    holes.replaceChildren();
    overlay('brain', false);
  };
  if (quiet()) done();
  else frames(done);
}

let sized = '';

/** Something has changed: a tab came, went or moved, or another was gone to. */
function redraw() {
  if (!brainOpen()) return;
  for (const id of stills.keys()) if (!S.tabs.has(id) || veiled(id)) stills.delete(id);
  for (const id of waited.keys()) if (!S.tabs.has(id)) ready.delete(id), waited.delete(id);
  const was = open.front;
  const now = stamp();
  open.front = now;
  // The one that was in front being closed isn't going anywhere, nor is another being closed.
  const left = was.id && S.tabs.get(was.id)?.loaded;
  if (now.id && (now.id !== was.id ? left || !was.id : now.used !== was.used && now.loaded === was.loaded)) return closeBrain();
  if (now.space !== was.space && left) return closeBrain();
  if (!open.cards.has(open.picked)) open.picked = null;
  loadNext();
  const area = Object.values(stageBox()).join();
  const same = sized === area;
  sized = area;
  const shifted = arrange();
  dress();
  if (open.phase === 'arming') return;
  if (!same) jump();
  else if (shifted) glide();
  else {
    cut();
    report();
  }
}

drawing.brain = { on: () => !!open, panes, draw: redraw };
document.addEventListener('visibilitychange', () => document.hidden ? open && moving && jump() : staff());
window.addEventListener('resize', () => {
  if (!open) return;
  if (open.phase !== 'open') return over();
  arrange();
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
  }
}

loadAll.addEventListener('click', () => {
  open.queue = open.queue.length ? [] : open.groups.flatMap((group) => group.ids).filter((id) => !S.tabs.get(id).loaded);
  loadNext();
  changed();
});

// ---------- The mouse ----------

root.addEventListener('click', (event) => {
  if (!brainOpen()) return;
  const chosen = event.target.closest('[data-way]')?.dataset.way;
  if (chosen) return regroup(chosen);
  const id = event.target.closest('.card')?.dataset.id;
  switch (event.target.closest('[data-brain]')?.dataset.brain) {
    case 'close': return closeBrain();
    case 'smaller': return resize(-1);
    case 'larger': return resize(1);
    case 'shut': return quietly(() => model.closeTab(id));
  }
  if (id) closeBrain(id);
});
root.addEventListener('mousemove', (event) => {
  const id = event.target.closest('.card')?.dataset.id ?? null;
  if (!open || open.hover === id) return;
  open.hover = id;
  staff();
});
root.addEventListener('mouseleave', () => open && (open.hover = null));
root.addEventListener('auxclick', (event) => {
  const id = event.target.closest('.card')?.dataset.id;
  if (event.button === 1 && id && brainOpen()) quietly(() => model.closeTab(id));
});
root.addEventListener('mousedown', (event) => event.button === 1 && event.preventDefault());
root.addEventListener('contextmenu', (event) => {
  event.preventDefault();
  const id = event.target.closest('.card')?.dataset.id;
  if (id) lent.menu(id, event.clientX, event.clientY, [{ label: 'Group under', icon: 'move', items: kindItems(id) }, null]);
});

function regroup(by) {
  if (by === way()) return;
  S.settings.brainBy = by;
  model.saveSettings();
  changed();
}

function resize(by) {
  const was = zoom;
  zoom += by;
  if (arrange()) {
    dress();
    glide();
  } else zoom = was;
}

let turned = 0;
root.addEventListener('wheel', (event) => {
  event.preventDefault();
  if (open?.phase !== 'open') return;
  const by = event.deltaMode === 1 ? event.deltaY * 32 : event.deltaY;
  if (event.ctrlKey) {
    turned += by;
    if (Math.abs(turned) < 60) return;
    resize(turned < 0 ? 1 : -1);
    turned = 0;
    return;
  }
  scrollTo(open.wanted + by);
}, { passive: false });

function scrollTo(place) {
  open.wanted = Math.max(0, Math.min(open.over, place));
  if (still()) open.scroll = open.wanted;
  run();
}

// ---------- Carrying a card to another group ----------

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
    return toast(`${site} goes in ${KINDS.get(key)?.name ?? group?.name ?? 'its own group'}`, 2400, 'move');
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
  return [...KINDS].map(([key, { name }]) => ({ label: name, checked: way() === 'topic' && key === now ? true : undefined, disabled: !site, run: () => {
    S.settings.brainBy = 'topic';
    regroupTab(id, key);
  } }));
}

/** The group whose cells a place in the window is in. */
function groupAt(x, y) {
  const { x: left, y: top, w, h } = open.grid;
  const column = Math.floor((x - left) / w);
  const row = Math.floor((y + open.scroll - top) / h);
  return open.groups.find((group) => group.cells.some(([a, b]) => a === column && b === row))?.key ?? null;
}

root.addEventListener('pointerdown', (event) => {
  const id = event.target.closest('.card')?.dataset.id;
  if (!id || event.button !== 0 || event.target.closest('button') || way() === 'site' || open?.phase !== 'open') return;
  const card = open.cards.get(id);
  drag = { card, from: { x: event.clientX, y: event.clientY }, pointer: event.pointerId, over: null, going: false };
});
window.addEventListener('pointermove', (event) => {
  if (!drag) return;
  const { card, from } = drag;
  if (!drag.going) {
    if (Math.hypot(event.clientX - from.x, event.clientY - from.y) < 6 || moving) return;
    drag.going = true;
    root.setPointerCapture(drag.pointer);
    card.held = true;
    card.lifted = through(card);
    card.el.classList.add('held');
    document.body.classList.add('dragging');
    // A little smaller in the hand, so the groups under it can be seen, and held where it was taken.
    const by = Math.min(1, 220 / card.at.w);
    drag.grip = { x: (from.x - card.at.x) * by, y: (from.y + open.scroll - card.at.y) * by };
    card.at = { ...card.at, w: card.at.w * by, h: card.at.h * by };
  }
  card.at.x = event.clientX - drag.grip.x;
  card.at.y = event.clientY + open.scroll - drag.grip.y;
  put(card);
  const over = groupAt(event.clientX, event.clientY);
  const aimed = over === card.group ? null : over;
  if (aimed !== drag.over) {
    drag.over = aimed;
    dress();
  }
  run();
});

function letGo(keep) {
  const { card, over: to, going } = drag;
  drag = null;
  if (!going) return;
  document.body.classList.remove('dragging');
  card.held = false;
  card.el.classList.remove('held');
  // The click that ends a drag isn't one.
  window.addEventListener('click', swallow, true);
  setTimeout(() => window.removeEventListener('click', swallow, true), 0);
  if (keep && to) regroupTab(card.id, to);
  dress();
  // Where it goes now may only be known once the change has been drawn, which sends it on from here.
  glide();
}
const swallow = (event) => {
  event.stopPropagation();
  event.preventDefault();
};
window.addEventListener('pointerup', () => drag && letGo(true));
window.addEventListener('pointercancel', () => drag && letGo(false));

// ---------- The keyboard ----------

/** The card nearest in a direction, from the one that's picked. */
function beside(dx, dy) {
  const cards = [...open.cards.values()];
  const from = open.cards.get(open.picked)?.to;
  if (!from) return cards[0];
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

window.addEventListener('keydown', (event) => {
  if (!brainOpen() || barOpen() || menuOpen() || event.ctrlKey || event.altKey || event.metaKey || event.target instanceof HTMLInputElement) return;
  const way = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
  if (way) {
    const card = beside(...way);
    if (card) {
      open.picked = card.id;
      const area = stageBox();
      if (card.to.y - OVER - open.wanted < BAR) scrollTo(card.to.y - OVER - BAR);
      else if (card.to.y + card.to.h + UNDER - open.wanted > area.h - PAD) scrollTo(card.to.y + card.to.h + UNDER - area.h + PAD);
      dress();
    }
  } else if (event.key === 'Enter' && !event.target.closest?.('#brain button')) {
    if (open.picked) closeBrain(open.picked);
  } else if (event.key === 'Delete') {
    const id = open.picked;
    if (id) {
      open.picked = (beside(1, 0) ?? beside(-1, 0) ?? beside(0, 1) ?? beside(0, -1))?.id ?? null;
      quietly(() => model.closeTab(id));
    }
  } else if (event.key === 'Escape' && drag?.going) letGo(false);
  else return;
  event.preventDefault();
  event.stopImmediatePropagation();
}, true);
