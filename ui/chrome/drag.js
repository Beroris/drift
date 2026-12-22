// Dragging tabs in the sidebar: to reorder them, to pin one, to make one an essential, or to put
// one in a folder. A folder is dragged the same way, anywhere but among the essentials, and so are
// several tabs selected together.
//
// The tab itself is what moves. It lifts off its list and follows the pointer, the others slide
// aside to open the place it would land in, and on release it settles into that place. Over a
// folder that's shut, or has nothing in it, no place opens: the folder itself lights up, and after
// a moment it opens.

import { S, space, arrange, ordered, titleOf } from './model.js';
import { $, face, hold, draw, relist } from './view.js';
import { GLIDE, slide as glide, settle, arrive, depart, curtain } from './motion.js';
import { flat, locate } from './tree.js';
import { findFolder } from './folders.js';
import { picked } from './select.js';
import { carryOver, carryAway, land as landOnPage, putDown } from './panes.js';

const sidebar = $('sidebar');
const lists = { essentials: $('essentials'), pinned: $('pinned'), tabs: $('tabs') };
/** The headings that stand for the two places a tab can be pinned to, while they're empty. */
const heads = { essentials: $('essentials-head'), pinned: $('pinned-head') };
const SETTLE = { duration: 210, easing: GLIDE, fill: 'forwards' };
/** How far the pointer travels before a press becomes a drag. */
const START = 5;
/** Past the sidebar's edge by this much, the tab is being carried off: letting go puts it back. */
const AWAY = 56;
/** How far a tab is moved sideways to say it belongs further in or out than where it's level with. */
const ASIDE = 24;
/** How long a tab is held over a shut folder before the folder opens. */
const SPRING = 550;
/** The height of a row and the gap under it. */
const PITCH = 38;

/** Everything in the sidebar that shifts when the open place moves. */
const movable = () => [...lists.essentials.children, ...lists.pinned.children, ...lists.tabs.children, ...$('lists').children].filter((each) => !each.hidden && !each.classList.contains('slot') && !each.classList.contains('list'));

/** The rows of both lists. */
const rowsIn = () => [...lists.pinned.children, ...lists.tabs.children];

const treeOf = (list) => (list === 'pinned' ? space().tree : space().tabTree);

/** Slides to its new place whatever `change` moved, instead of letting it jump there. */
const slide = (change) => glide(movable(), change);

/** The tabs of a list other than the one being dragged. */
const others = (container) => [...container.children].filter((each) => each.dataset.id && !each.hidden);

/** Where a tab whose top left corner is at `x`, `y` belongs: { list, index }, or null when it has
 *  been carried off the sidebar. The lists have rows or tiles of one size, so the place is the
 *  nearest one, and it changes when the tab is half way to the next. With `rows`, only the
 *  lists of rows will do, as for a folder. */
function target(pointer, x, y, rows = false) {
  const side = sidebar.getBoundingClientRect();
  if (pointer.x > side.right + AWAY || pointer.x < side.left - AWAY) return null;
  let best = null;
  for (const [name, container] of Object.entries(lists)) {
    if (rows && name === 'essentials') continue;
    const area = container.getBoundingClientRect();
    // A list with nothing in it has no height. Its heading stands for it while that's showing,
    // and the tabs' own list is always there to drop on.
    const head = heads[name] && !heads[name].hidden ? heads[name].getBoundingClientRect() : null;
    if (!area.height && !head && name !== 'tabs') continue;
    const top = head ? head.top : area.top;
    const bottom = area.height || !head ? area.bottom : head.bottom;
    const far = pointer.y < top ? top - pointer.y : pointer.y > bottom ? pointer.y - bottom : 0;
    if (!best || far < best.far) best = { name, container, area, far };
  }
  if (!best) return null;
  const { name, container, area } = best;
  const count = others(container).length;
  const style = getComputedStyle(container);
  let index = 0;
  if (name === 'essentials') {
    const columns = style.gridTemplateColumns.split(' ').map(parseFloat).filter((width) => width > 0);
    if (count && columns.length) {
      const gap = parseFloat(style.columnGap) || 0;
      const row = (parseFloat(style.gridAutoRows) || 46) + (parseFloat(style.rowGap) || 0);
      const column = Math.max(0, Math.min(columns.length - 1, Math.round((x - area.left) / (columns[0] + gap))));
      index = Math.max(0, Math.round((y - area.top) / row)) * columns.length + column;
    }
  } else {
    const pitch = 36 + (parseFloat(style.rowGap) || 0);
    index = Math.round((y - area.top) / pitch);
  }
  return { list: name, index: Math.max(0, Math.min(count, index)) };
}

/**
 * Where in one of the lists of rows, 'pinned' or 'tabs', a row whose top is at `y` belongs. Between two rows there may be
 * more than one place: under the last tab of a folder is both the end of the folder and the place
 * after it. The tab goes further in while it's nearer the row above and further out once it's past
 * that, or wherever it's been moved to sideways (`aside`, in pixels). `slot` is the open place, and
 * `now` is where the last call put it, which it has to be clearly moved away from. `ids` are
 * what's being dragged, and `sprung` the folders that have opened to let it in. Gives { list, index, folder, before, depth }, or with `onto` when it's over a folder.
 */
function among(list, y, slot, now, ids, aside, sprung) {
  const rows = others(lists[list]);
  const tree = treeOf(list);
  const p = (y - lists[list].getBoundingClientRect().top) / PITCH;
  // Which place the open one is, if it's in this list: the rows under it stand one further down.
  const open = lists[list].contains(slot) && !slot.classList.contains('flat') ? rows.filter((row) => slot.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_PRECEDING).length : -1;

  let index = Math.max(0, Math.min(rows.length, Math.round(p)));
  for (let at = 0; at < rows.length; at++) {
    const folder = rows[at].classList.contains('folder') ? locate(tree, rows[at].dataset.id)?.entry : null;
    const ready = folder && folder.open && flat(folder.items).some((id) => !ids.includes(id));
    if (!folder || (ready && !sprung.has(folder))) continue;
    const by = p - (open >= 0 && at >= open ? at + 1 : at);
    // Coming at it, it's over the folder from half way. Most of the way past, it's beyond it.
    const [above, below] = open < 0 ? [-0.55, 0.55] : at >= open ? [-0.55, 0.3] : [-0.3, 0.55];
    if (by <= above || by >= below) continue;
    if (!ready) return { list, index: now?.index ?? at, onto: folder.id, folder: folder.id, before: null, depth: 0 };
    // It has just opened under the tab, which is let in at the top.
    index = at + 1;
  }

  const above = rows[index - 1];
  const below = rows[index];
  const depth = (row) => Number(row?.dataset.depth ?? 0);
  // The places there are here, furthest in first: from the row above, out through the folders it
  // ends, to the one the row below is in.
  const places = [];
  let at = above && locate(tree, above.dataset.id);
  if (at?.entry.open && at.entry.items) {
    const first = at.entry.items.find((entry) => !ids.includes(entry.id ?? entry));
    places.push({ folder: at.entry.id, before: first ? first.id ?? first : null, depth: depth(above) + 1 });
  }
  let level = depth(above);
  while (at && level >= depth(below)) {
    const next = at.items.slice(at.index + 1).find((entry) => !ids.includes(entry.id ?? entry));
    places.push({ folder: at.folder?.id ?? null, before: next ? next.id ?? next : null, depth: level });
    at = at.folder && locate(tree, at.folder.id);
    level--;
  }
  const under = below && locate(tree, below.dataset.id);
  if (!places.length || (under && !places.some((place) => place.before === below.dataset.id))) {
    places.push({ folder: under?.folder?.id ?? null, before: below?.dataset.id ?? null, depth: depth(below) });
  }
  let pick = Math.max(0, Math.min(places.length - 1, Math.floor((p - index + 0.5) * places.length)));
  if (Math.abs(aside) > ASIDE) pick = aside > 0 ? 0 : places.length - 1;
  else if (now && !now.onto && now.list === list && now.index === index) {
    const was = places.findIndex((place) => place.folder === now.folder);
    if (was >= 0 && Math.abs((p - index + 0.5) * places.length - was - 0.5) < 0.5 + places.length * 0.27) pick = was;
  }
  return { list, index, ...places[pick] };
}

const same = (a, b) => a.list === b.list && a.index === b.index && (a.folder ?? null) === (b.folder ?? null) && a.onto === b.onto;

sidebar.addEventListener('pointerdown', (event) => {
  const item = event.target.closest('.tab[data-id], .tile[data-id]');
  // An AI tool's tabs stay in their own group.
  if (!item || event.button !== 0 || event.target.closest('[data-do]:not(.back), input, #ai') || hold.on) return;
  const id = item.dataset.id;
  const tab = S.tabs.get(id);
  const folder = tab ? null : findFolder(id)?.folder;
  if (!tab && !folder) return;
  /** Everything that's being moved: the tab, or the folder, or every tab selected with it. */
  const ids = tab && picked().includes(id) ? picked() : [id];
  /** The rows out of the list while the drag is on, and the folders it has opened. */
  let away = [];
  const sprung = new Set();
  let springing = 0;
  const from = { x: event.clientX, y: event.clientY };
  let dragging = false;
  let ended = false;
  /** The open place, the tab in flight, and how far into it the pointer took hold. */
  let slot, flight, lifted, grip;
  /** Where it started, and where it would land now. */
  let home, drop;
  let pointer = from;
  let scrolling = 0;

  /** How big the open place is. Under a heading it's kept shut until the tab is let go, and is
   *  as tall as it will open to. */
  const size = () => ({ width: slot.offsetWidth, height: slot.classList.contains('flat') ? (slot.classList.contains('tile') ? 46 : 36) : slot.offsetHeight });

  /** Sizes the tab in flight to the place it's over: a row in a list, a tile among essentials.
   *  Over a folder it's down to its picture, beside the pointer, so the folder can be read. */
  const shape = () => {
    if (lifted.classList.contains('over')) return;
    const { width, height } = size();
    lifted.classList.toggle('tile', slot.classList.contains('tile'));
    lifted.style.width = `${width}px`;
    lifted.style.height = `${height}px`;
    lifted.style.translate = `${-grip.x * width}px ${-grip.y * height}px`;
  };

  /** An empty place a tab can be pinned to shows as its heading and a line: once the tab is
   *  carried up towards them, or when the drag itself has emptied one and the tab has left it.
   *  It stays a line while the tab is over it, with its heading standing out, and only opens
   *  when the tab is let go there. */
  const label = () => {
    const pinning = document.body.classList.contains('pinning');
    // Where each stands now, before any of them going moves the others.
    const stood = new Map(Object.values(heads).map((head) => [head, head.getBoundingClientRect()]));
    let flat = false;
    for (const [name, head] of Object.entries(heads)) {
      const container = lists[name];
      const show = dragging && !ended && !(folder && name === 'essentials') && !others(container).length && (pinning || (container.contains(item) && !container.contains(slot)));
      const aimed = show && container.contains(slot);
      head.classList.toggle('aimed', aimed);
      flat ||= aimed;
      if (head.hidden === !show) continue;
      if (!show) depart(head, stood.get(head), $('app'));
      head.hidden = !show;
    }
    slot.classList.toggle('flat', flat);
  };

  /** Puts the open place at `to`, and slides the rest out of its way. */
  const open = (to) => {
    if (drop && same(to, drop)) return;
    if (to.onto) {
      onto(to);
      drop = { ...to, index: drop.index };
      return;
    }
    onto(null);
    drop = to;
    slide(() => {
      slot.className = `slot ${to.list === 'essentials' ? 'tile' : 'row'}`;
      slot.style.setProperty('--depth', Math.min(to.depth ?? 0, 5));
      const container = lists[to.list];
      container.insertBefore(slot, others(container)[to.index] ?? null);
      label();
    });
    shape();
  };

  /** Over a folder nothing makes way: the folder stands out, and what's open stays as it is but
   *  out of sight. Held there, the folder opens and the tab can be put among what's in it. */
  const onto = (to) => {
    const over = to?.onto ?? null;
    if ((drop?.onto ?? null) === over) return;
    clearTimeout(springing);
    for (const row of rowsIn()) row.classList.toggle('aimed', row.dataset.id === over);
    slot.classList.toggle('shut', !!over);
    lifted.classList.toggle('over', !!over);
    shape();
    const into = over && findFolder(over)?.folder;
    if (into && flat(into.items).length && !into.open) {
      springing = setTimeout(() => {
        into.open = true;
        sprung.add(into);
        unfold();
        onto(null);
        drop = { ...drop, onto: null, index: -1 };
        follow();
      }, SPRING);
    }
  };

  /** Draws the lists again with a folder open that wasn't, and the open place kept where it was. */
  const unfold = () => {
    const container = slot.parentElement;
    const next = slot.nextElementSibling;
    const had = new Set(rowsIn());
    slide(() => {
      relist();
      container.insertBefore(slot, next?.parentElement === container ? next : null);
    });
    const fresh = rowsIn().filter((row) => !had.has(row) && row !== slot && !row.hidden);
    curtain(fresh.map((element) => ({ element, box: element.getBoundingClientRect() })), $('lists').getBoundingClientRect(), $('app'), true);
  };

  /** Carried up towards the top, the empty places a tab can be pinned to are named: the lists
   *  slide down to make room for their headings, away from the pointer. */
  const reveal = () => {
    if (document.body.classList.contains('pinning')) return;
    const areas = [lists.pinned, lists.tabs].map((container) => container.getBoundingClientRect());
    const first = areas.find((area) => area.height) ?? areas[1];
    // Half a row above the first place there is: it can only be headed for somewhere new.
    if (pointer.y - grip.y * size().height > first.top - 18) return;
    slide(() => {
      document.body.classList.add('pinning');
      label();
    });
  };

  const aim = () => {
    const { width, height } = size();
    const y = pointer.y - grip.y * height;
    const to = target(pointer, pointer.x - grip.x * width, y, !!folder);
    return to && to.list !== 'essentials' ? among(to.list, y, slot, drop, ids, pointer.x - from.x, sprung) : to;
  };

  const follow = () => {
    flight.style.transform = `translate(${pointer.x}px, ${pointer.y}px)`;
    reveal();
    let to = aim();
    // Carried back down among the tabs, or off the sidebar, those places close again and the
    // tabs slide back up. Where it's headed is worked out afresh, since everything has moved.
    const closing = document.body.classList.contains('pinning') && (!to || to.list === 'tabs');
    if (closing) {
      slide(() => {
        document.body.classList.remove('pinning');
        label();
      });
      to = aim();
    }
    // Over the page, the panes open a place for it there instead.
    const paned = !to && tab && carryOver(pointer, id);
    if (to) carryAway();
    lifted.classList.toggle('away', !to && !paned);
    open(to ?? home);
    // The open place leaving the top moves the tabs once more, so the aim is taken once more.
    if (closing && to) open(aim() ?? home);
  };

  /** Near the top or bottom of a long list, the list moves under the tab. */
  const scroll = () => {
    scrolling = 0;
    if (ended || !dragging) return;
    const box = $('lists');
    const area = box.getBoundingClientRect();
    const reach = 36;
    const by = pointer.y < area.top + reach ? -(area.top + reach - pointer.y) : pointer.y > area.bottom - reach ? pointer.y - (area.bottom - reach) : 0;
    if (by && pointer.x < area.right + AWAY) {
      const was = box.scrollTop;
      box.scrollTop += Math.max(-12, Math.min(12, by / 3));
      if (box.scrollTop !== was) follow();
    }
    scrolling = requestAnimationFrame(scroll);
  };

  const begin = () => {
    dragging = true;
    hold.on = true;
    sidebar.setPointerCapture(event.pointerId);
    const box = item.getBoundingClientRect();
    document.body.classList.add('dragging');
    grip = { x: (from.x - box.left) / box.width, y: (from.y - box.top) / box.height };
    const list = Object.keys(lists).find((name) => lists[name].contains(item));

    slot = document.createElement('div');
    slot.className = `slot ${list === 'essentials' ? 'tile' : 'row'}`;
    slot.style.setProperty('--depth', item.dataset.depth ?? 0);
    item.before(slot);
    // A folder is carried shut, and tabs selected together as one: the rest of what's being
    // moved leaves its place, and the list closes up.
    const gone = new Set([...ids, ...(folder ? flat(folder.items) : [])]);
    away = [...lists.essentials.children, ...rowsIn()].filter((row) => row.dataset.id !== id && (gone.has(row.dataset.id) || (folder && locate(folder.items, row.dataset.id))));
    const stood = away.map((row) => [row, row.getBoundingClientRect()]);
    item.hidden = true;
    slide(() => {
      for (const row of away) row.hidden = true;
    });
    for (const [row, was] of stood) {
      row.hidden = false;
      depart(row, was, $('app'));
      row.hidden = true;
    }
    home = { list, index: [...others(lists[list]), slot].sort((a, b) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1)).indexOf(slot) };
    if (list !== 'essentials') {
      const at = locate(treeOf(list), id);
      const next = at.items.slice(at.index + 1).find((entry) => !ids.includes(entry.id ?? entry));
      Object.assign(home, { folder: at.folder?.id ?? null, before: next ? next.id ?? next : null, depth: Number(item.dataset.depth) });
    }
    drop = { ...home };

    flight = document.createElement('div');
    flight.id = 'drag';
    lifted = document.createElement('div');
    lifted.className = 'tab lifted down';
    lifted.classList.toggle('active', item.classList.contains('active'));
    lifted.innerHTML = '<span class="face"></span><span class="label"></span>';
    if (folder) {
      lifted.classList.add('folder');
      lifted.querySelector('.face').innerHTML = item.querySelector('.face').innerHTML;
    } else face(lifted.querySelector('.face'), tab);
    lifted.querySelector('.label').textContent = folder ? folder.name : titleOf(tab);
    if (ids.length > 1) {
      lifted.classList.add('several');
      lifted.append(Object.assign(document.createElement('span'), { className: 'count', textContent: `${ids.length} tabs` }));
    }
    flight.append(lifted);
    // Inside the app, where the sizes and colours it's drawn with are set.
    $('app').append(flight);
    shape();
    flight.style.transform = `translate(${pointer.x}px, ${pointer.y}px)`;
    // It starts exactly where the tab was, then lifts.
    lifted.getBoundingClientRect();
    lifted.classList.remove('down');
    scrolling = requestAnimationFrame(scroll);
  };

  const move = (moved) => {
    if (ended) return;
    pointer = { x: moved.clientX, y: moved.clientY };
    if (!dragging) {
      if (Math.hypot(pointer.x - from.x, pointer.y - from.y) < START) return;
      begin();
    }
    follow();
  };

  /** Lets go. The tab glides into the open place, and only then does the list change. `swallow`
   *  is for a release that would otherwise count as a click on whatever is under the pointer. */
  const finish = async (keep, swallow = keep) => {
    if (ended) return;
    ended = true;
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', up);
    window.removeEventListener('pointercancel', cancel);
    window.removeEventListener('keydown', key, true);
    if (!dragging) return;
    cancelAnimationFrame(scrolling);
    clearTimeout(springing);
    if (sidebar.hasPointerCapture(event.pointerId)) sidebar.releasePointerCapture(event.pointerId);
    // The click that ends a drag isn't a click on the tab.
    if (swallow) window.addEventListener('click', (click) => click.stopPropagation(), { capture: true, once: true });
    if (!keep) open(home);
    // Let go over the page, it becomes a pane there, and its place in the list stays its own.
    const spot = keep ? landOnPage() : null;
    if (!spot) carryAway();
    lifted.classList.remove('away');
    lifted.classList.add('down');
    // The headings have done their work: they go, the place the tab is headed for opens if it
    // was one of theirs, and everything slides to where it will stay while the tab comes down.
    const landed = { ...drop };
    const onFolder = landed.onto && rowsIn().find((row) => row.dataset.id === landed.onto);
    slide(() => {
      document.body.classList.remove('pinning');
      label();
      if (onFolder) slot.hidden = true;
    });
    // Dropped on a folder it goes into it: it shrinks away over the folder's own picture.
    const to = (onFolder || slot).getBoundingClientRect();
    if (onFolder) lifted.classList.add('in');
    if (spot) await putDown(flight, lifted, spot, grip);
    const landing = spot ? null : flight.animate([{ transform: flight.style.transform }, { transform: onFolder ? `translate(${to.left + 18}px, ${to.top + to.height / 2}px)` : `translate(${to.left + grip.x * to.width}px, ${to.top + grip.y * to.height}px)` }], SETTLE);
    await landing?.finished.catch(() => {});
    const changed = keep && !same(landed, home);
    hold.on = false;
    document.body.classList.remove('dragging', 'pinning');
    onFolder?.classList.remove('aimed');
    // Folders that only opened to let the tab look in are shut again.
    const shut = [...sprung].filter((each) => !landed.folder || (each.id !== landed.folder && !locate(each.items, landed.folder)));
    for (const each of shut) each.open = false;
    const was = new Set([...lists.essentials.children, ...rowsIn()].filter((row) => !row.hidden));
    settle();
    const land = () => {
      slot.remove();
      item.hidden = false;
      for (const row of away) row.hidden = false;
      // In a list of rows the place is named by what's around it, not by a number.
      if (changed) arrange(ids, landed.list === 'essentials' ? landed : { ...landed, index: Infinity }, landed.list === 'essentials' ? null : space());
      // The tab has already been seen to its place: the list is redrawn with nothing moving.
      draw(true);
    };
    // Anything else that comes back or moves as it lands is seen to do so.
    if (away.length || onFolder || shut.length) {
      slide(land);
      for (const row of [...lists.essentials.children, ...rowsIn()]) if (!was.has(row) && row !== item) arrive(row);
    } else land();
    flight.remove();
  };
  const up = () => finish(true);
  const cancel = () => finish(false);
  const key = (pressed) => {
    if (pressed.key !== 'Escape' || !dragging) return;
    pressed.preventDefault();
    pressed.stopPropagation();
    finish(false, true);
  };

  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', cancel);
  window.addEventListener('keydown', key, true);
});
