// Ctrl+Tab, held: walks the tabs from the one used last, and goes to the one it stops on when
// Ctrl comes up.

import { S, space, ordered, activate, titleOf, host, there } from './model.js';
import { send } from './host.js';
import { $, overlay, face } from './view.js';
import { leave, stay, highlight } from './motion.js';

const panel = $('switcher');
const list = panel.querySelector('.box');
/** A walk under way: the tabs in the order they're stepped through, and how far along. */
let walk = null;

export const switching = () => walk !== null;

function show() {
  if (!walk || walk.shown) return;
  walk.shown = true;
  list.replaceChildren(
    ...walk.ids.map((id) => {
      const tab = S.tabs.get(id);
      const row = document.createElement('div');
      row.className = 'choice';
      row.dataset.id = id;
      row.setAttribute('role', 'option');
      const picture = Object.assign(document.createElement('span'), { className: 'face' });
      face(picture, { ...tab, loading: false });
      row.append(picture, Object.assign(document.createElement('span'), { className: 'title', textContent: titleOf(tab) }), Object.assign(document.createElement('span'), { className: 'sub', textContent: host(there(tab)) }));
      return row;
    }),
  );
  stay(panel);
  panel.hidden = false;
  overlay('switch', true);
  highlight(list, null);
  paint();
}

function paint() {
  [...list.children].forEach((row, index) => row.classList.toggle('on', index === walk.at));
  const row = list.children[walk.at];
  row?.scrollIntoView({ block: 'nearest' });
  highlight(list, row ?? null);
}

function end() {
  if (!walk) return;
  clearTimeout(walk.timer);
  walk = null;
  if (panel.hidden) return;
  // The list stays as it was while it fades: it's cleared when next shown.
  leave(panel, { inner: list });
  overlay('switch', false);
}

/** Steps to the next tab, or the one before. The first step starts the walk. */
export function cycle(by) {
  if (!walk) {
    const used = (id) => S.tabs.get(id)?.used ?? 0;
    const now = space().active;
    const ids = ordered()
      .filter((id) => S.tabs.has(id) && !S.tabs.get(id).held && id !== now)
      .sort((a, b) => used(b) - used(a));
    if (S.tabs.has(now)) ids.unshift(now);
    if (ids.length < 2) return;
    walk = { ids, at: 0, shown: false, timer: 0 };
    // Let go of quickly, Ctrl+Tab flips between two tabs and the list never shows.
    walk.timer = setTimeout(show, 150);
    send('keys.watch');
  } else {
    show();
  }
  walk.at = (walk.at + by + walk.ids.length) % walk.ids.length;
  if (walk.shown) paint();
}

/** Ctrl came up: go to the tab the walk stopped on. */
export function commit() {
  if (!walk) return;
  const id = walk.ids[walk.at];
  end();
  if (S.tabs.has(id)) activate(id);
}

export const cancel = end;

list.addEventListener('click', (event) => {
  const row = event.target.closest('.choice');
  if (!row || !walk) return;
  walk.at = walk.ids.indexOf(row.dataset.id);
  commit();
});
panel.addEventListener('pointerdown', (event) => {
  if (event.target === panel) end();
});
