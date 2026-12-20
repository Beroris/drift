// Dragging tabs in the sidebar: to reorder them, to pin one, or to make one an essential.
//
// The tab itself is what moves. It lifts off its list and follows the pointer, the others slide
// aside to open the place it would land in, and on release it settles into that place.

import { S, space, place, titleOf } from './model.js';
import { $, face, hold, draw } from './view.js';
import { GLIDE, slide as glide, settle, depart } from './motion.js';
import { carryOver, carryAway, land, putDown } from './panes.js';

const sidebar = $('sidebar');
const lists = { essentials: $('essentials'), pinned: $('pinned'), tabs: $('tabs') };
/** The headings that stand for the two places a tab can be pinned to, while they're empty. */
const heads = { essentials: $('essentials-head'), pinned: $('pinned-head') };
const SETTLE = { duration: 210, easing: GLIDE, fill: 'forwards' };
/** How far the pointer travels before a press becomes a drag. */
const START = 5;
/** Past the sidebar's edge by this much, the tab is being carried off: letting go puts it back. */
const AWAY = 56;

/** Everything in the sidebar that shifts when the open place moves. */
const movable = () => [...lists.essentials.children, ...lists.pinned.children, ...lists.tabs.children, ...$('lists').children].filter((each) => !each.hidden && !each.classList.contains('slot') && !each.classList.contains('list'));

/** Slides to its new place whatever `change` moved, instead of letting it jump there. */
const slide = (change) => glide(movable(), change);

/** The tabs of a list other than the one being dragged. */
const others = (container) => [...container.children].filter((each) => each.dataset.id && !each.hidden);

/** Where a tab whose top left corner is at `x`, `y` belongs: { list, index }, or null when it has
 *  been carried off the sidebar. The lists have rows or tiles of one size, so the place is the
 *  nearest one, and it changes when the tab is half way to the next. */
function target(pointer, x, y) {
  const side = sidebar.getBoundingClientRect();
  if (pointer.x > side.right + AWAY || pointer.x < side.left - AWAY) return null;
  let best = null;
  for (const [name, container] of Object.entries(lists)) {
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

sidebar.addEventListener('pointerdown', (event) => {
  const item = event.target.closest('.tab[data-id], .tile[data-id]');
  if (!item || event.button !== 0 || event.target.closest('[data-do]') || hold.on) return;
  const id = item.dataset.id;
  const tab = S.tabs.get(id);
  if (!tab) return;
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

  /** Sizes the tab in flight to the place it's over: a row in a list, a tile among essentials. */
  const shape = () => {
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
      const show = dragging && !ended && !others(container).length && (pinning || (container.contains(item) && !container.contains(slot)));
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
    if (drop && to.list === drop.list && to.index === drop.index) return;
    drop = to;
    slide(() => {
      slot.className = `slot ${to.list === 'essentials' ? 'tile' : 'row'}`;
      const container = lists[to.list];
      container.insertBefore(slot, others(container)[to.index] ?? null);
      label();
    });
    shape();
  };

  /** Carried up towards the top, the empty places a tab can be pinned to are named: the lists
   *  slide down to make room for their headings, away from the pointer. */
  const reveal = () => {
    if (document.body.classList.contains('pinning')) return;
    const rows = [lists.pinned, lists.tabs].map((container) => container.getBoundingClientRect());
    const first = rows.find((area) => area.height) ?? rows[1];
    // Half a row above the first place there is: it can only be headed for somewhere new.
    if (pointer.y - grip.y * size().height > first.top - 18) return;
    slide(() => {
      document.body.classList.add('pinning');
      label();
    });
  };

  const aim = () => {
    const { width, height } = size();
    return target(pointer, pointer.x - grip.x * width, pointer.y - grip.y * height);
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
    const paned = !to && carryOver(pointer, id);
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
    home = { list, index: others(lists[list]).indexOf(item) };
    drop = { ...home };

    slot = document.createElement('div');
    slot.className = `slot ${list === 'essentials' ? 'tile' : 'row'}`;
    item.before(slot);
    item.hidden = true;

    flight = document.createElement('div');
    flight.id = 'drag';
    lifted = document.createElement('div');
    lifted.className = 'tab lifted down';
    lifted.classList.toggle('active', item.classList.contains('active'));
    lifted.innerHTML = '<span class="face"></span><span class="label"></span>';
    face(lifted.querySelector('.face'), tab);
    lifted.querySelector('.label').textContent = titleOf(tab);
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
    if (sidebar.hasPointerCapture(event.pointerId)) sidebar.releasePointerCapture(event.pointerId);
    // The click that ends a drag isn't a click on the tab.
    if (swallow) window.addEventListener('click', (click) => click.stopPropagation(), { capture: true, once: true });
    if (!keep) open(home);
    // Let go over the page, it becomes a pane there, and its place in the list stays its own.
    const spot = keep ? land() : null;
    if (!spot) carryAway();
    lifted.classList.remove('away');
    lifted.classList.add('down');
    // The headings have done their work: they go, the place the tab is headed for opens if it
    // was one of theirs, and everything slides to where it will stay while the tab comes down.
    slide(() => {
      document.body.classList.remove('pinning');
      label();
    });
    const to = slot.getBoundingClientRect();
    if (spot) await putDown(flight, lifted, spot, grip);
    const landing = spot ? null : flight.animate([{ transform: flight.style.transform }, { transform: `translate(${to.left + grip.x * to.width}px, ${to.top + grip.y * to.height}px)` }], SETTLE);
    await landing?.finished.catch(() => {});
    const landed = { ...drop };
    const changed = keep && (landed.list !== home.list || landed.index !== home.index);
    settle();
    slot.remove();
    item.hidden = false;
    hold.on = false;
    document.body.classList.remove('dragging', 'pinning');
    if (changed) place(id, landed.list, landed.index, landed.list === 'essentials' ? null : space());
    // The tab has already been seen to its place: the list is redrawn with nothing moving.
    draw(true);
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
