// Draws the sidebar and the stage from the model, and tells the host where the pages go.

import { S, space, current, showing, shut, titleOf, host, shown, keeps, isEssential, INTERNAL } from './model.js';
import { send, ask } from './host.js';
import { icons } from './icons.js';
import { GLIDE, slide, arrive, depart, still } from './motion.js';
import { dress, tone } from '../shared/looks.js';

export const $ = (id) => document.getElementById(id);
const app = $('app');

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

/** A tab's picture: its favicon, a spinner while it loads, or the first letter of its site. */
export function face(slot, tab) {
  const letter = (host(tab.url).replace(/^drift:\/\//, '')[0] ?? '').toUpperCase();
  const icon = tab.icon && !broken.has(tab.icon) ? tab.icon : '';
  const key = tab.loading && tab.loaded ? 'spin' : icon ? `img:${icon}` : `letter:${letter}`;
  if (slot.dataset.face === key) return;
  slot.dataset.face = key;
  if (key === 'spin') {
    slot.innerHTML = '<span class="spinner"></span>';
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
    };
    slot.replaceChildren(image);
  } else if (letter) {
    slot.innerHTML = `<span class="favicon letter">${letter}</span>`;
  } else {
    slot.innerHTML = `<span class="glyph">${icons.globe}</span>`;
  }
}

function makeRow() {
  const row = document.createElement('div');
  row.className = 'tab';
  row.setAttribute('role', 'tab');
  row.innerHTML = `<span class="face"></span><span class="label"></span><span class="side"><button class="mini sound" data-do="mute"></button><button class="mini close" data-do="close">${icons.close}</button></span>`;
  return row;
}

function updateRow(row, tab) {
  const here = space();
  const on = showing();
  row.classList.toggle('active', tab.id === here.active);
  row.classList.toggle('shown', on.includes(tab.id) && tab.id !== here.active);
  row.classList.toggle('asleep', !tab.loaded);
  face(row.querySelector('.face'), tab);
  const label = row.querySelector('.label');
  const title = titleOf(tab);
  if (label.textContent !== title) label.textContent = title;
  row.title = `${title}\n${shown(tab.url)}`;
  const sound = row.querySelector('.sound');
  const noisy = tab.muted ? 'muted' : tab.audible ? 'sound' : '';
  if (sound.dataset.state !== noisy) {
    sound.dataset.state = noisy;
    sound.hidden = !noisy;
    sound.innerHTML = noisy ? icons[noisy] : '';
    sound.title = tab.muted ? 'Unmute tab' : 'Mute tab';
  }
  row.querySelector('.close').title = keeps(tab.id) ? 'Unload tab' : 'Close tab (Ctrl+W)';
}

function makeTile() {
  const tile = document.createElement('div');
  tile.className = 'tile';
  tile.setAttribute('role', 'tab');
  tile.innerHTML = '<span class="face"></span>';
  return tile;
}

function updateTile(tile, tab) {
  tile.classList.toggle('active', tab.id === space().active);
  tile.classList.toggle('asleep', !tab.loaded);
  face(tile.querySelector('.face'), tab);
  tile.title = `${titleOf(tab)}\n${shown(tab.url)}`;
}

// A tab being held back isn't listed: see `opened` in app.js.
const tabsOf = (ids) => ids.map((id) => S.tabs.get(id)).filter((tab) => tab && !tab.held);

/** A workspace as the sidebar lists it: a locked one keeps its tabs to itself. */
const listed = (each) => (shut(each) ? { ...each, pinned: [], tabs: [] } : each);

/** A picture of a workspace's lists, for seeing it before it's there: see swipe.js. */
export function pictureOf(each) {
  const box = document.createElement('div');
  const rows = (ids) => {
    const list = Object.assign(document.createElement('div'), { className: 'list' });
    for (const tab of tabsOf(ids)) {
      const row = makeRow();
      updateRow(row, tab);
      row.classList.toggle('active', tab.id === each.active);
      row.classList.remove('shown');
      list.append(row);
    }
    return list;
  };
  const { pinned, tabs } = listed(each);
  const head = $('space-head').cloneNode(true);
  head.querySelector('#space-name').textContent = each.name;
  tone(head, each.hue);
  const lock = $('unlock').cloneNode(true);
  lock.hidden = !shut(each);
  const add = $('new-tab').cloneNode(true);
  add.hidden = shut(each) || add.dataset.at === 'off';
  const last = rows(tabs);
  box.append(...(pinned.length ? [rows(pinned)] : []), head, lock, ...(add.dataset.at === 'bottom' ? [last, add] : [add, last]));
  return box;
}

const scroller = $('lists');

/** Whether the lists have more above or below than fits: the edge they run off fades out. */
function edges() {
  scroller.classList.toggle('above', scroller.scrollTop > 1);
  scroller.classList.toggle('below', scroller.scrollTop + scroller.clientHeight < scroller.scrollHeight - 1);
}
scroller.addEventListener('scroll', edges, { passive: true });
new ResizeObserver(edges).observe(scroller);

/** Which tabs the sidebar lists and in what order, as last drawn: a redraw that changes it has
 *  something to move. */
let arranged = null;

/** Draws the lists. When what's in them has changed, nothing jumps: a new tab fades in, a closed
 *  one fades out, and the rest slide to their new places. `fixed` draws it with nothing moving. */
function drawLists(here, fixed) {
  const at = ['top', 'bottom', 'off'].includes(S.settings.newTabRow) ? S.settings.newTabRow : 'top';
  const seen = listed(here);
  const lists = { essentials: tabsOf(S.essentials), pinned: tabsOf(seen.pinned), tabs: tabsOf(seen.tabs) };
  const shape = [S.space, at, ...Object.values(lists).map((tabs) => tabs.map((tab) => tab.id).join(','))].join('|');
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
    sync($('pinned'), lists.pinned, makeRow, updateRow, pool, fresh);
    sync($('tabs'), lists.tabs, makeRow, updateRow, pool, fresh);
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
  slide([...tiles, ...rows, ...scroller.children].filter((each) => !each.classList.contains('list')), lay);
  for (const element of fresh) arrive(element);
  for (const { element, box } of gone) depart(element, box, app);
}

function drawSidebar(fixed = false) {
  const here = space();
  if (!here) return;
  drawLists(here, fixed);
  edges();
  $('space-name').textContent = S.spaces.length > 1 ? here.name : '';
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
      chip.title = shut(each) ? `${each.name} (locked)` : each.name;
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
  $('back').disabled = !tab?.back;
  $('forward').disabled = !tab?.forward;
  const reload = $('reload');
  const busy = !!tab?.loading && !!tab?.loaded;
  if (reload.dataset.busy !== String(busy)) {
    reload.dataset.busy = String(busy);
    reload.innerHTML = busy ? icons.close : icons.reload;
    reload.title = busy ? 'Stop (Esc)' : 'Reload (Ctrl+R)';
  }
  reload.disabled = !tab;

  const url = tab?.url ?? '';
  const text = $('address-text');
  const lead = $('address-lead');
  const name = host(url);
  if (!name) {
    text.className = 'where empty';
    text.textContent = 'Search or enter an address';
    lead.innerHTML = icons.search;
  } else {
    text.className = 'where';
    let rest = '';
    try {
      const parsed = new URL(url);
      rest = url.startsWith(INTERNAL) ? '' : (parsed.pathname === '/' ? '' : parsed.pathname) + parsed.search;
    } catch {}
    text.replaceChildren(document.createTextNode(name), Object.assign(document.createElement('span'), { className: 'rest', textContent: rest }));
    lead.innerHTML = url.startsWith(INTERNAL) ? icons.settings : url.startsWith('https://') ? icons.lock : url.startsWith('http://') ? icons.open : url.startsWith('chrome-extension://') ? icons.puzzle : icons.globe;
    lead.title = url.startsWith('http://') ? 'This connection is not secure' : '';
  }
}

let staged = null;

function drawStage() {
  const here = space();
  const ids = showing();
  const ratio = here?.split?.ratio ?? 0.5;
  const closed = !ids.length && shut(here);
  const key = closed ? `lock:${here.id}` : ids.join(',');
  const panes = $('panes');
  if (key !== staged) {
    staged = key;
    panes.replaceChildren();
    if (!ids.length) {
      const cell = document.createElement('div');
      cell.className = 'cell';
      // A locked workspace's is filled in by lock.js.
      cell.innerHTML = closed ? '<div class="pane empty"><div id="lock"></div></div>' : '<div class="pane empty"><div class="blank">No tab open<br><kbd>Ctrl</kbd> <kbd>T</kbd> to open one</div></div>';
      panes.append(cell);
    }
    ids.forEach((id, index) => {
      if (index) {
        const divider = document.createElement('div');
        divider.className = 'divider';
        panes.append(divider);
      }
      const cell = document.createElement('div');
      cell.className = 'cell';
      cell.dataset.cell = id;
      cell.innerHTML = `<div class="pane" data-view="${id}"></div>`;
      panes.append(cell);
    });
  }
  const cells = [...panes.querySelectorAll('.cell[data-cell]')];
  cells.forEach((cell, index) => {
    cell.classList.toggle('focused', cell.dataset.cell === here.active);
    cell.style.flex = cells.length === 2 ? `${index ? 1 - ratio : ratio} 1 0` : '';
  });

  const glance = $('glance');
  if (S.glance) {
    if (glance.dataset.id !== S.glance.id) {
      glance.dataset.id = S.glance.id;
      glance.innerHTML = `<div class="hole" data-view="${S.glance.id}" data-round="12"></div>
        <div class="actions">
          <button class="icon" data-glance="close" title="Close (Esc)">${icons.close}</button>
          <button class="icon" data-glance="keep" title="Open as a tab">${icons.expand}</button>
          <button class="icon" data-glance="split" title="Open beside this page">${icons.split}</button>
        </div>`;
    }
    if (glance.hidden) reportWhileMoving(240);
    glance.hidden = false;
  } else if (!glance.hidden) {
    glance.hidden = true;
    glance.dataset.id = '';
    glance.replaceChildren();
  }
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
  const message = {
    panes: [...document.querySelectorAll('[data-view]')].map((element) => ({ id: element.dataset.view, ...box(element), r: Math.round(Number(element.dataset.round ?? 0) * scale) })),
    covers: [...document.querySelectorAll('[data-cover]:not([hidden])')].map(box).filter((rect) => rect.w > 0 && rect.x + rect.w > 0),
    overlay: overlays.size > 0,
    only: (S.popup?.w ? S.popup.view : null) ?? S.glance?.id ?? null,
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

/** While a tab is being dragged the sidebar is the drag's to arrange: see drag.js. */
export const hold = { on: false };

/** Redraws everything. `fixed` is for when what moved has already been seen to its place. */
export function draw(fixed = false) {
  app.style.setProperty('--side', `${S.side.width}px`);
  app.classList.toggle('compact', S.side.compact);
  app.classList.toggle('fullscreen', S.window.fullscreen);
  app.classList.toggle('maximised', S.window.maximised);
  app.classList.toggle('inactive', !S.window.active);
  $('sidebar').toggleAttribute('data-cover', S.side.compact);
  $('toggle').title = S.side.compact ? 'Keep sidebar open (Ctrl+B)' : 'Hide sidebar (Ctrl+B)';
  $('win-max').innerHTML = S.window.maximised ? icons.restore : icons.max;
  $('win-max').setAttribute('aria-label', S.window.maximised ? 'Restore' : 'Maximise');
  $('win-max').title = S.window.maximised ? 'Restore' : 'Maximise';
  if (!hold.on) drawSidebar(fixed === true);
  drawStage();
  report();
}

new ResizeObserver(() => report()).observe($('panes'));
window.addEventListener('resize', report);

/** A short word on what was just done, at the foot of the page. `icon` names one of the icons. */
export function toast(text, time = 2200, icon = 'check') {
  const box = $('toast');
  box.querySelector('.text').textContent = text;
  box.querySelector('.glyph').innerHTML = icons[icon] ?? '';
  // At the top right, under the offer to add an extension when that's showing.
  const offer = $('offer');
  box.style.top = `${offer.hidden ? 18 : Math.round(offer.getBoundingClientRect().bottom) + 8}px`;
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
