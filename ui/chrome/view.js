// Draws the sidebar and the stage from the model, and tells the host where the pages go.

import { S, space, current, showing, shut, splitOf, titleOf, host, shown, keeps, isEssential, isAway, inFolder, standing, there, coming, warned, clearable, INTERNAL } from './model.js';
import { flat, rowsOf } from './tree.js';
import { markup } from './marks.js';
import { send, ask } from './host.js';
import { icons } from './icons.js';
import { cut, mend } from './cut.js';
import { titled, shownKey } from './keys.js';
import { GLIDE, slide, arrive, depart, curtain, still } from './motion.js';
import { dress, tone } from '../shared/looks.js';
import { lights } from '../shared/platform.js';
import { addressLine, fitAddress } from './site.js';

export const $ = (id) => document.getElementById(id);
const app = $('app');

// Everything is drawn again for every word from the host, with every tab in the lists. What hasn't
// changed is left alone: the engine works out styles and places again for whatever is written to,
// even with what was there already.

/** Sets something on an element, if that isn't what it is. */
function put(element, name, value) {
  if (element[name] !== value) element[name] = value;
}

/** Puts markup in an element, if it isn't what was last put there. */
const painted = new WeakMap();
function paint(element, html) {
  if (painted.get(element) === html) return;
  painted.set(element, html);
  element.innerHTML = html;
}

/** The parts of a row, a tile or a folder, looked up once. */
const partsOf = new WeakMap();
function parts(element) {
  let found = partsOf.get(element);
  if (!found) {
    const part = (name) => element.querySelector(`.${name}`);
    found = { face: part('face'), glanced: part('glanced'), back: part('back'), label: part('label'), sound: part('sound'), lent: part('lent'), close: part('close') };
    partsOf.set(element, found);
  }
  return found;
}

/** Favicon addresses that failed to load, so they aren't tried again. */
const broken = new Set();

/** Makes `container`'s children match `items`, in order, reusing the elements already there.
 *  Given a `pool` of elements to draw on, it takes from that and leaves the rest in it; the
 *  elements it had to make are added to `fresh`. */
function sync(container, items, make, update, pool = null, fresh = null) {
  const have = pool ?? new Map([...container.children].map((element) => [element.dataset.id, element]));
  let before = null;
  for (const item of items) {
    let element = have.get(item.id);
    if (element) have.delete(item.id);
    else {
      element = make(item);
      element.dataset.id = item.id;
      fresh?.push(element);
    }
    update(element, item);
    const wanted = before ? before.nextSibling : container.firstChild;
    if (element !== wanted) container.insertBefore(element, wanted);
    before = element;
  }
  if (!pool) for (const element of have.values()) element.remove();
}

/** A tab's picture: the one it was given, its favicon, or the first letter of its site, and a
 *  spinner while it loads. `failed` is told if the favicon won't load and gives way to the letter. */
export function face(slot, tab, failed = null) {
  const icon = tab.icon && !broken.has(tab.icon) ? tab.icon : '';
  const mark = tab.mark ? markup(tab.mark) : '';
  // Only worked out where there's nothing better to show.
  const letter = icon || mark ? '' : (host(there(tab)).replace(/^drift:\/\//, '')[0] ?? '').toUpperCase();
  const key = tab.loading && tab.loaded ? 'spin' : mark ? `mark:${tab.mark}` : icon ? `img:${icon}` : `letter:${letter}`;
  if (slot.dataset.face === key) return;
  slot.dataset.face = key;
  if (key === 'spin') {
    slot.innerHTML = '<span class="spinner"></span>';
  } else if (mark) {
    slot.innerHTML = `<span class="favicon mark">${mark}</span>`;
  } else if (icon) {
    const image = document.createElement('img');
    image.className = 'favicon';
    image.draggable = false;
    image.alt = '';
    image.src = icon;
    image.onerror = () => {
      broken.add(icon);
      slot.dataset.face = '';
      face(slot, tab);
      failed?.();
    };
    slot.replaceChildren(image);
  } else if (letter) {
    slot.innerHTML = `<span class="favicon letter">${letter}</span>`;
  } else {
    slot.innerHTML = `<span class="glyph">${icons.globe}</span>`;
  }
}

/** Whether a tab's own tooltip is kept away, because it has a card instead: see card.js. */
export const hush = { title: () => false };
/** Whether a tab has the dot that says its source has something new: see news.js. */
export const tells = { news: () => false };

export function makeRow() {
  const row = document.createElement('div');
  row.className = 'tab';
  row.setAttribute('role', 'tab');
  row.innerHTML = `<span class="face"></span><span class="glanced" data-do="glance" hidden></span><button class="back" data-do="home" hidden>${icons.home}</button><span class="label"></span><span class="side"><button class="mini lent" data-do="unshare" hidden>${icons.agent}</button><button class="mini sound" data-do="mute"></button><button class="mini close" data-do="close">${icons.close}</button></span>`;
  return row;
}

export function updateRow(row, tab) {
  const part = parts(row);
  const here = space();
  const on = showing();
  row.classList.toggle('active', tab.id === here.active);
  row.classList.toggle('shown', on.includes(tab.id) && tab.id !== here.active);
  row.classList.toggle('asleep', !tab.loaded);
  row.classList.toggle('picked', S.picked.size > 1 && S.picked.has(tab.id));
  row.classList.toggle('paired', !!splitOf(tab.id));
  row.classList.toggle('news', tells.news(tab));
  face(part.face, tab);
  const title = titleOf(tab);
  put(part.label, 'textContent', title);
  put(row, 'title', hush.title(tab) ? '' : `${title}\n${shown(there(tab))}`.trim());
  const { sound, lent } = part;
  const noisy = tab.muted ? 'muted' : tab.audible ? 'sound' : '';
  if (sound.dataset.state !== noisy) {
    sound.dataset.state = noisy;
    sound.hidden = !noisy;
    sound.innerHTML = noisy ? icons[noisy] : '';
    sound.title = tab.muted ? 'Unmute tab' : 'Mute tab';
  }
  // Shared with an AI tool: a quiet mark, and pressing it takes the tab back.
  put(lent, 'hidden', !tab.lent);
  if (tab.lent) put(lent, 'title', `Shared with ${tab.lent}. Click to stop sharing`);
  sayGlance(row, [tab.id]);
  put(part.close, 'title', keeps(tab.id) ? 'Unload tab' : titled('Close tab (Ctrl+W)'));
  wayBack(row, tab);
}

/** The mark on a tab with a glance open over it, or on a shut folder for the tabs out of sight in
 *  it: the picture of the page being glanced at, over the corner of the tab's own, as the glance
 *  is over the page. Pressed, it goes to that tab, and so to the glance. */
export function sayGlance(element, ids) {
  const mark = parts(element).glanced;
  const id = ids.find((each) => S.glances.has(each));
  const came = mark.hidden && !!id;
  put(mark, 'hidden', !id);
  element.classList.toggle('glancing', !!id);
  if (!id) return mend(element);
  mark.dataset.on = id;
  // It's too small to turn while its page loads.
  face(mark, { ...S.tabs.get(S.glances.get(id).id), loading: false }, () => !mark.hidden && cut(element, mark));
  cut(element, mark);
  // A tab that has a card instead of a tooltip has none here either.
  mark.title = hush.title(S.tabs.get(id)) ? '' : `Glance: ${titleOf(S.tabs.get(S.glances.get(id).id))}`;
  // Not on a row that's only now being made, as when the workspace changes.
  if (came && element.isConnected && !still()) mark.animate([{ opacity: 0 }, {}], { duration: 160, easing: 'ease-out' });
}

/** The button that takes a pinned tab back to its own address: there once it has left it. In a row
 *  the tab's picture turns into it under the mouse; a tile has it in the corner, since pressing the
 *  middle of a tile is how it's opened. */
function wayBack(element, tab) {
  const button = parts(element).back;
  put(button, 'hidden', !isAway(tab));
  element.classList.toggle('strayed', !button.hidden);
  if (!button.hidden) put(button, 'title', `Back to ${shown(tab.home).replace(/^https?:\/\/(www\.)?/, '')}\nWith Ctrl, keep this page in a tab of its own`);
}

function makeFolder() {
  const row = document.createElement('div');
  row.className = 'tab folder';
  row.setAttribute('role', 'button');
  row.innerHTML = `<span class="face"></span><span class="glanced" data-do="glance" hidden></span><span class="label"></span><span class="turn">${icons.chevron}</span>`;
  return row;
}

function updateFolder(row, folder) {
  row.classList.toggle('open', !!folder.open);
  put(row, 'ariaExpanded', String(!!folder.open));
  const { face: slot, label } = parts(row);
  const mark = folder.icon ? markup(folder.icon) : '';
  const key = mark ? folder.icon : 'folder';
  if (slot.dataset.face !== key) {
    slot.dataset.face = key;
    slot.innerHTML = mark ? `<span class="favicon mark">${mark}</span>` : `<span class="glyph">${icons.folder}</span>`;
  }
  put(label, 'textContent', folder.name);
  put(row, 'title', folder.name);
  const on = showing();
  sayGlance(row, folder.open ? [] : flat(folder.items).filter((id) => !on.includes(id)));
}

const makeListed = (item) => (item.folder ? makeFolder() : makeRow());
function updateListed(row, item) {
  // How far in it stands: by how many folders it's in, up to where it would get too narrow.
  if (row.dataset.depth !== String(item.depth)) {
    row.style.setProperty('--depth', Math.min(item.depth, 5));
    row.dataset.depth = item.depth;
  }
  if (item.folder) updateFolder(row, item.folder);
  else updateRow(row, item.tab);
}

function makeTile() {
  const tile = document.createElement('div');
  tile.className = 'tile';
  tile.setAttribute('role', 'tab');
  tile.innerHTML = `<span class="face"></span><span class="glanced" data-do="glance" hidden></span><button class="back" data-do="home" hidden>${icons.home}</button>`;
  return tile;
}

function updateTile(tile, tab) {
  tile.classList.toggle('active', tab.id === space().active);
  tile.classList.toggle('asleep', !tab.loaded);
  tile.classList.toggle('picked', S.picked.size > 1 && S.picked.has(tab.id));
  tile.classList.toggle('news', tells.news(tab));
  wayBack(tile, tab);
  sayGlance(tile, [tab.id]);
  face(parts(tile).face, tab);
  put(tile, 'title', hush.title(tab) ? '' : `${titleOf(tab)}\n${shown(there(tab))}`.trim());
}

// A tab being held back isn't listed: see `opened` in app.js.
const tabsOf = (ids) => ids.map((id) => S.tabs.get(id)).filter((tab) => tab && !tab.held);

/** The rows of a tree, folders among them: { id, depth } and a `tab` or a `folder`. */
const listed = (tree) => rowsOf(tree, showing()).map((row) => ({ ...row, tab: S.tabs.get(row.id) })).filter((row) => row.folder || (row.tab && !row.tab.held && !inFolder(row.tab)));

/** A picture of a workspace's lists, for seeing it before it's there: see swipe.js. A locked
 *  one keeps its tabs to itself. */
export function pictureOf(each) {
  const box = document.createElement('div');
  const rows = (tree) => {
    const list = Object.assign(document.createElement('div'), { className: 'list' });
    for (const item of shut(each) ? [] : listed(tree ?? [])) {
      const row = makeListed(item);
      updateListed(row, item);
      row.classList.toggle('active', item.id === each.active);
      row.classList.remove('shown');
      list.append(row);
    }
    return list;
  };
  const pinned = rows(each.tree);
  const head = $('space-head').cloneNode(true);
  head.querySelector('#space-name').textContent = each.name;
  head.querySelector('#clear').hidden = !clearable(each).length;
  tone(head, each.hue);
  const lock = $('unlock').cloneNode(true);
  lock.hidden = !shut(each);
  const add = $('new-tab').cloneNode(true);
  add.hidden = shut(each) || add.dataset.at === 'off';
  const last = rows(each.tabTree);
  box.append(...(pinned.children.length ? [pinned] : []), head, lock, ...(add.dataset.at === 'bottom' ? [last, add] : [add, last]));
  return box;
}

const scroller = $('lists');

/** Whether the lists have more above or below than fits: the edge they run off fades out. */
function edges() {
  scroller.classList.toggle('above', scroller.scrollTop > 1);
  scroller.classList.toggle('below', scroller.scrollTop + scroller.clientHeight < scroller.scrollHeight - 1);
}
scroller.addEventListener('scroll', edges, { passive: true });
// Looked at once the lists have been laid out, not in the middle of drawing them, which would have
// them laid out an extra time for it.
const sized = new ResizeObserver(edges);
const size = () => [scroller, ...scroller.children].forEach((each) => sized.observe(each));
size();
// Live folders put theirs among them once there are any.
new MutationObserver(size).observe(scroller, { childList: true });

/** Which tabs the sidebar lists and in what order, as last drawn: a redraw that changes it has
 *  something to move. */
let arranged = null;

/** Draws the lists. When what's in them has changed, nothing jumps: a new tab fades in, a closed
 *  one fades out, and the rest slide to their new places. `fixed` draws it with nothing moving. */
function drawLists(here, fixed) {
  const at = ['top', 'bottom', 'off'].includes(S.settings.newTabRow) ? S.settings.newTabRow : 'top';
  // A locked workspace keeps its tabs to itself.
  const closed = shut(here);
  const lists = { essentials: tabsOf(S.essentials), pinned: closed ? [] : listed(here.tree), tabs: closed ? [] : listed(here.tabTree) };
  const shape = [S.space, at, ...Object.values(lists).map((tabs) => tabs.map((tab) => `${tab.id}${tab.depth ? `:${tab.depth}` : ''}`).join(','))].join('|');
  const was = arranged;
  arranged = shape;
  const tiles = [...$('essentials').children];
  const rows = [...$('pinned').children, ...$('tabs').children];
  const fresh = [];

  const lay = () => {
    sync($('essentials'), lists.essentials, makeTile, updateTile, null, fresh);
    // A row keeps its element when it moves between the pinned tabs and the rest, so it can
    // slide from one to the other.
    const pool = new Map(rows.map((row) => [row.dataset.id, row]));
    sync($('pinned'), lists.pinned, makeListed, updateListed, pool, fresh);
    sync($('tabs'), lists.tabs, makeListed, updateListed, pool, fresh);
    for (const row of pool.values()) row.remove();
    // The row that opens a new tab: above the tabs, below them, or not there.
    const add = $('new-tab');
    $('unlock').hidden = !shut(here);
    add.hidden = at === 'off' || shut(here);
    if (add.dataset.at !== at) {
      add.dataset.at = at;
      if (at === 'bottom') $('tabs').after(add);
      else $('tabs').before(add);
    }
    // The tab that has just come to the front is brought into sight: a new one may be at the end.
    if (drawLists.front !== here.active) {
      drawLists.front = here.active;
      [...scroller.querySelectorAll('.tab[data-id]')].find((row) => row.dataset.id === here.active)?.scrollIntoView({ block: 'nearest' });
    }
  };

  if (shape === was || was === null || fixed || still()) return lay();

  // Another workspace: its tabs come in from the side that workspace is on.
  const [from] = was.split('|');
  if (from !== S.space) {
    lay();
    const side = Math.sign(S.spaces.findIndex((each) => each.id === S.space) - S.spaces.findIndex((each) => each.id === from)) || 1;
    scroller.animate([{ opacity: 0, transform: `translateX(${side * 14}px)` }, { opacity: 1, transform: 'none' }], { duration: 200, easing: GLIDE });
    return;
  }

  const kept = new Set([...lists.pinned, ...lists.tabs].map((tab) => tab.id));
  const tiled = new Set(lists.essentials.map((tab) => tab.id));
  const inSight = scroller.getBoundingClientRect();
  const gone = [...tiles.filter((tile) => !tiled.has(tile.dataset.id)), ...rows.filter((row) => !kept.has(row.dataset.id))]
    .map((element) => ({ element, box: element.getBoundingClientRect() }))
    .filter(({ element, box }) => element.classList.contains('tile') || (box.top >= inSight.top - 1 && box.bottom <= inSight.bottom + 1));
  // A folder that has just been opened or shut: what's in it is uncovered or covered in place.
  const turned = [...lists.pinned, ...lists.tabs].filter(({ id, folder }) => folder && rows.some((row) => row.dataset.id === id && row.classList.contains('folder') && row.classList.contains('open') !== !!folder.open));
  const folded = turned.length === 1 && !(fresh.length && gone.length);
  slide([...tiles, ...rows, ...scroller.children].filter((each) => !each.classList.contains('list')), lay);
  if (folded && fresh.length) curtain(fresh.map((element) => ({ element, box: element.getBoundingClientRect() })), inSight, app, true);
  else for (const element of fresh) arrive(element);
  if (folded && gone.length) curtain(gone, inSight, app, false);
  else for (const { element, box } of gone) depart(element, box, app);
}

/** Lists the tabs again in the middle of a drag, when a folder has opened under it. */
export const relist = () => drawLists(space(), true);

function drawSidebar(fixed = false) {
  const here = space();
  if (!here) return;
  drawLists(here, fixed);
  if (S.private) {
    if (!$('space-name').firstChild) $('space-name').innerHTML = `${icons.private}<span>Private</span>`;
  } else put($('space-name'), 'textContent', S.spaces.length > 1 ? here.name : '');
  put($('clear'), 'hidden', !clearable(here).length);
  tone($('space-head'), here.hue);
  // The ground eases from one workspace's colour to the next, but doesn't as Drift opens.
  if (tone.last !== undefined && tone.last !== (here.hue ?? '')) {
    app.classList.add('toning');
    clearTimeout(tone.timer);
    tone.timer = setTimeout(() => app.classList.remove('toning'), 280);
  }
  tone.last = here.hue ?? '';
  tone(app, here.hue);

  sync(
    $('spaces'),
    S.spaces.length > 1 ? S.spaces : [],
    () => {
      const chip = document.createElement('button');
      chip.className = 'space';
      return chip;
    },
    (chip, each) => {
      chip.classList.toggle('active', each.id === S.space);
      dress(chip, each);
      put(chip, 'title', shut(each) ? `${each.name} (locked)` : each.name);
    },
  );

  // More than the sidebar has room for at their full size: they close up, and the one you're in
  // is always in sight.
  const row = $('spaces');
  row.classList.toggle('crowded', S.spaces.length * 32 > S.side.width - 84);
  if (row.dataset.front !== S.space) {
    row.dataset.front = S.space;
    row.querySelector('.active')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  const tab = current();
  put($('back'), 'disabled', !tab?.back);
  put($('forward'), 'disabled', !tab?.forward);
  const reload = $('reload');
  const busy = !!tab?.loading && !!tab?.loaded;
  if (reload.dataset.busy !== String(busy)) {
    reload.dataset.busy = String(busy);
    reload.innerHTML = busy ? icons.close : icons.reload;
    reload.title = busy ? 'Stop (Esc)' : titled('Reload (Ctrl+R)');
  }
  put(reload, 'disabled', !tab);

  // How large the page is, while that isn't its own size. Pressed, it puts the page back.
  const zoom = $('zoom');
  const zoomed = !!tab?.loaded && Math.abs((tab.zoom ?? 1) - 1) > 0.001;
  put(zoom, 'hidden', !zoomed);
  if (zoomed && zoom.textContent !== percent(tab.zoom)) {
    zoom.textContent = percent(tab.zoom);
    zoom.title = titled('Back to 100% (Ctrl+0)');
  }

  drawAddress(tab);
}

/** The address as the box has it now, and how its page stands. */
let addressed = null;
/** What the glyph before an address is, and what it says when it's pointed at, by how its page stands. */
const LEADS = {
  secure: ['lock', ''],
  open: ['open', 'This connection is not secure'],
  doubted: ['open', 'This connection is not secure: the site\u2019s certificate isn\u2019t trusted'],
  drift: ['settings', ''],
  extension: ['puzzle', ''],
};
new ResizeObserver(() => fitAddress($('address-text'))).observe($('address-text'));
document.fonts.ready.then(() => fitAddress($('address-text')));

/** The address of the page in front, in the box at the top. */
function drawAddress(tab) {
  // The owner has sent it somewhere, and the page they're leaving is still the one that's there.
  const next = tab?.left ? host(coming(tab)) : '';
  const stands = tab ? standing(tab) : '';
  const url = stands === 'blank' ? '' : warned(there(tab)) || there(tab);
  const now = `${stands} ${stands === 'blank' && !!tab.loading} ${next} ${url}`;
  if (now === addressed) return;
  addressed = now;
  const text = $('address-text');
  const lead = $('address-lead');
  const name = host(url);
  const [glyph, says] = LEADS[stands] ?? ['globe', ''];
  text.title = next ? '' : url;
  if (next) {
    text.className = 'where empty';
    text.textContent = `Opening ${next}`;
    lead.innerHTML = icons.globe;
    lead.title = '';
  } else if (stands === 'blank') {
    text.className = 'where empty';
    text.textContent = tab.loading ? 'Opening a page' : 'Blank page';
    lead.innerHTML = icons.globe;
    lead.title = '';
  } else if (!name) {
    text.className = 'where empty';
    text.textContent = 'Search or enter an address';
    lead.innerHTML = icons.search;
    lead.title = '';
  } else {
    text.className = 'where';
    let rest = '';
    try {
      const parsed = new URL(url);
      rest = url.startsWith(INTERNAL) ? '' : (parsed.pathname === '/' ? '' : parsed.pathname) + parsed.search;
    } catch {}
    text.replaceChildren(...addressLine(name, rest));
    fitAddress(text);
    lead.innerHTML = icons[glyph];
    lead.title = says;
  }
}

/** The stage is drawn by panes.js, the glance over it by glance.js and the view of every tab by
 *  brain.js, stills.js keeps a picture of the pages that leave it, and hush.js keeps some silent. They put their own functions
 *  here. */
export const stage = { draw() {}, size: () => ({}), dock() {}, glance() {}, fit: () => ({}), over: () => null, area: () => null, hush() {} };

function drawStage() {
  stage.draw();
  stage.glance();
  stage.brain?.draw();
  stage.hush();
  stage.stills?.();
}

/** Reasons the interface needs every click, such as the address bar or a menu being open. */
const overlays = new Set();

export function overlay(name, on) {
  if (on) overlays.add(name);
  else overlays.delete(name);
  report();
}

let reported = '';

/** Tells the host where each page shows, in pixels, and which parts of the window lie over one. */
export function report() {
  const scale = window.devicePixelRatio;
  const box = (element) => {
    const rect = element.getBoundingClientRect();
    const x = Math.round(rect.left * scale);
    const y = Math.round(rect.top * scale);
    return { x, y, w: Math.round(rect.right * scale) - x, h: Math.round(rect.bottom * scale) - y };
  };
  // The brain view has the pages to itself while it's there: see brain.js.
  const brain = stage.brain?.on();
  const message = {
    // `made` is there for a page that has taken another's place, which has to be given its own.
    panes: brain ? stage.brain.panes(scale) : [...document.querySelectorAll('[data-view]')].map((element) => ({ id: element.dataset.view, made: S.tabs.get(element.dataset.view)?.made, ...box(element), r: Math.round(Number(element.dataset.round ?? 0) * scale), ...stage.size(element.dataset.view), ...stage.fit(element.dataset.view) })),
    // In the brain view a page may lie partly under the sidebar.
    covers: [...document.querySelectorAll(`[data-cover]:not([hidden])${brain ? ', #sidebar' : ''}`)].map(box).filter((rect) => rect.w > 0 && rect.x + rect.w > 0),
    overlay: overlays.size > 0,
    // The page being used on its card gets its own clicks, unless something else is open over it.
    using: brain && overlays.size === 1 ? stage.brain.using() : null,
    only: (S.popup?.w ? S.popup.view : null) ?? (brain ? null : stage.over()),
    // Where a page goes when it has the stage to itself, for one that isn't shown yet.
    area: stage.area(scale),
    // What the numbers were multiplied by, and on a Mac where the window's buttons go.
    scale,
    lights: lights(scale),
  };
  const text = JSON.stringify(message);
  if (text === reported) return;
  reported = text;
  send('layout', message);
}

/** Reports every frame for a while, for when something is sliding into place. */
export function reportWhileMoving(time = 260) {
  const until = performance.now() + time;
  const step = () => {
    report();
    if (performance.now() < until) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}

/** How wide the sidebar is, told only to the two it matters to: as a variable on the whole
 *  interface, every element in it would be worked out again for each step of a drag. */
function sizeSide() {
  const width = `${S.side.width}px`;
  const [side, brain] = [$('sidebar').style, $('brain').style];
  if (side.width === width) return;
  side.width = width;
  brain.setProperty('--side', width);
}

/** While a tab is being dragged the sidebar is the drag's to arrange: see drag.js. */
export const hold = { on: false };

/** Redraws everything. `fixed` is for when what moved has already been seen to its place. */
export function draw(fixed = false) {
  sizeSide();
  const tucked = app.classList.contains('compact');
  const peeking = app.classList.contains('peek');
  app.classList.toggle('compact', S.side.compact);
  app.classList.toggle('fullscreen', S.window.fullscreen);
  app.classList.toggle('maximised', S.window.maximised);
  app.classList.toggle('inactive', !S.window.active);
  $('sidebar').toggleAttribute('data-cover', S.side.compact);
  put($('toggle'), 'title', titled(S.side.compact ? 'Keep sidebar open (Ctrl+B)' : 'Hide sidebar (Ctrl+B)'));
  const max = $('win-max');
  paint(max, S.window.maximised ? icons.restore : icons.max);
  put(max, 'ariaLabel', S.window.maximised ? 'Restore' : 'Maximise');
  put(max, 'title', S.window.maximised ? 'Restore' : 'Maximise');
  if (tucked !== S.side.compact) stage.dock(S.side.compact, peeking);
  if (!hold.on) drawSidebar(fixed === true);
  drawStage();
  report();
}


/** A short word on what was just done, at the foot of the page. `icon` names one of the icons. */
/** How large a page is, as it's said: 1.1 is "110%". */
export const percent = (zoom) => `${Math.round(zoom * 100)}%`;

export function toast(text, time = 2200, icon = 'check') {
  const box = $('toast');
  box.querySelector('.text').textContent = text;
  box.querySelector('.glyph').innerHTML = icons[icon] ?? '';
  // At the top right, under whatever else is showing there: the offer to add an extension, the
  // page tools' card, or word of an update.
  const over = [$('offer'), $('toolcard'), $('update'), $('finder')].filter((each) => each && !each.hidden && !each.classList.contains('leaving'));
  box.style.top = `${Math.max(18, ...over.map((each) => Math.round(each.getBoundingClientRect().bottom) + 8))}px`;
  clearTimeout(toast.timer);
  clearTimeout(toast.gone);
  if (box.hidden) {
    box.classList.add('out');
    box.hidden = false;
    box.getBoundingClientRect();
  }
  box.classList.remove('out');
  toast.timer = setTimeout(() => {
    box.classList.add('out');
    toast.gone = setTimeout(() => (box.hidden = true), 180);
  }, time);
}

/** Puts text on the clipboard and says so. The host does it: the engine refuses the interface
 *  while a page has the keyboard. */
export async function copy(text, said = 'Copied', icon = 'copy') {
  const done = await ask('copy', { text });
  toast(done ? said : 'Could not copy', done ? 2200 : 3000, done ? icon : 'close');
  return !!done;
}

export { isEssential };
