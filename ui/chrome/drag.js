// Dragging tabs in the sidebar: to reorder them, to pin one, or to make one an essential.

import { space, place, changed } from './model.js';
import { $ } from './view.js';

const sidebar = $('sidebar');
const lists = { essentials: $('essentials'), pinned: $('pinned'), tabs: $('tabs') };
const line = Object.assign(document.createElement('div'), { id: 'drop-line', hidden: true });
document.body.append(line);

/** Where the tab would land: { list, index, box } with `box` where to draw the line. */
function target(x, y, id) {
  for (const [name, container] of Object.entries(lists)) {
    const area = container.getBoundingClientRect();
    if (x < area.left - 8 || x > area.right + 8 || y < area.top - 6 || y > area.bottom + 6 || !area.height) continue;
    const items = [...container.children].filter((item) => item.dataset.id && item.dataset.id !== id);
    const across = name === 'essentials';
    let index = items.length;
    for (const [at, item] of items.entries()) {
      const box = item.getBoundingClientRect();
      const before = across ? y < box.top || (y <= box.bottom && x < box.left + box.width / 2) : y < box.top + box.height / 2;
      if (before) {
        index = at;
        break;
      }
    }
    const beside = items[index]?.getBoundingClientRect();
    const last = items.at(-1)?.getBoundingClientRect();
    let box;
    if (across) {
      const edge = beside ? beside.left - 3 : last ? last.right + 3 : area.left;
      const row = beside ?? last ?? area;
      box = { left: edge - 1, top: row.top + 6, width: 2, height: row.height - 12 };
    } else {
      const edge = beside ? beside.top - 1 : last ? last.bottom + 1 : area.top + area.height / 2;
      box = { left: area.left + 8, top: edge - 1, width: area.width - 16, height: 2 };
    }
    return { list: name, index, box };
  }
  return null;
}

sidebar.addEventListener('pointerdown', (event) => {
  const item = event.target.closest('.tab[data-id], .tile[data-id]');
  if (!item || event.button !== 0 || event.target.closest('[data-do]')) return;
  const id = item.dataset.id;
  const from = { x: event.clientX, y: event.clientY };
  let dragging = false;
  let drop = null;

  const move = (moved) => {
    if (!dragging) {
      if (Math.hypot(moved.clientX - from.x, moved.clientY - from.y) < 6) return;
      dragging = true;
      item.setPointerCapture(event.pointerId);
      item.classList.add('dragged');
      document.body.classList.add('dragging');
    }
    drop = target(moved.clientX, moved.clientY, id);
    line.hidden = !drop;
    if (drop) Object.assign(line.style, { left: `${drop.box.left}px`, top: `${drop.box.top}px`, width: `${drop.box.width}px`, height: `${drop.box.height}px` });
  };
  const done = () => {
    item.removeEventListener('pointermove', move);
    item.removeEventListener('pointerup', done);
    item.removeEventListener('pointercancel', done);
    if (!dragging) return;
    item.classList.remove('dragged');
    document.body.classList.remove('dragging');
    line.hidden = true;
    // The click that ends a drag isn't a click on the tab.
    window.addEventListener('click', (click) => click.stopPropagation(), { capture: true, once: true });
    setTimeout(() => changed(), 0);
    if (drop) place(id, drop.list, drop.index, drop.list === 'essentials' ? null : space());
  };
  item.addEventListener('pointermove', move);
  item.addEventListener('pointerup', done);
  item.addEventListener('pointercancel', done);
});
