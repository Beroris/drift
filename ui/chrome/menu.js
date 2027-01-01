// Menus: a list of things to do, opened where the mouse is.

import { $, overlay } from './view.js';
import { send } from './host.js';
import { icons } from './icons.js';
import { leave } from './motion.js';
import { S } from './model.js';
import { keys } from '../shared/platform.js';
import { shownKey } from './keys.js';
import { vimBinds } from '../shared/vim.js';
import { siteName } from './site.js';

const layer = $('menus');
let closing = null;
/** The menus open now: the first is the one that was asked for, the rest opened out of it. */
let open = [];

export const menuOpen = () => layer.classList.contains('open');

/** Shuts every menu. `chosen` is the item that was picked, if one was. The menus fade out, and
 *  take no clicks while they do: what's under them can be used at once. */
export function closeMenu(chosen = null) {
  if (!menuOpen()) return;
  layer.classList.remove('open');
  for (const box of open) leave(box, { done: () => box.remove() });
  open = [];
  overlay('menu', false);
  const done = closing;
  closing = null;
  done?.(chosen);
}

const make = (tag, className, text) => Object.assign(document.createElement(tag), { className, ...(text === undefined ? {} : { textContent: text }) });

/** A site's name as a title, however many lines it takes. */
function whole(site) {
  const title = make('div', 'title whole');
  title.append(siteName(site));
  return title;
}

/** Shuts the menus opened out of `box`. */
function fold(box) {
  const at = open.indexOf(box);
  for (const deeper of open.splice(at + 1)) deeper.remove();
}

function light(box, row) {
  for (const other of box.querySelectorAll('.item.on')) if (other !== row) other.classList.remove('on');
  row?.classList.add('on');
}

/** Opens the menu a row leads to, beside it. */
function unfold(box, row) {
  fold(box);
  if (!row?.items) return null;
  const from = row.getBoundingClientRect();
  const inner = build(typeof row.items === 'function' ? row.items() : row.items);
  put(inner, from.right - 2, from.top - 6, from.left + 2);
  return inner;
}

/** Puts a menu on the screen, kept inside the window. `flip` is where its right edge goes if it won't fit. */
function put(box, x, y, flip = null) {
  layer.append(box);
  open.push(box);
  // Its size at rest: it's a little smaller while it opens.
  const { offsetWidth: width, offsetHeight: height } = box;
  const left = flip !== null && x + width > window.innerWidth - 6 ? flip - width : x;
  box.style.left = `${Math.max(6, Math.min(left, window.innerWidth - width - 6))}px`;
  box.style.top = `${Math.max(6, Math.min(y, window.innerHeight - height - 6))}px`;
  grow(box, x, y);
}

/** A menu opens out of the point it was asked for at, wherever it ended up beside it. */
function grow(box, x, y) {
  const { left, top, width, height } = box.getBoundingClientRect();
  box.style.transformOrigin = `${Math.max(0, Math.min(width, x - left))}px ${Math.max(0, Math.min(height, y - top))}px`;
}

/** A button that needs no words. One that `stays` leaves the menu open, and what its `run` gives
 *  back is how it looks from then on. */
function tool(about) {
  const button = make('button', 'icon');
  const draw = (state) => {
    button.innerHTML = icons[state.icon] ?? '';
    button.title = state.label;
    button.classList.toggle('on', !!state.on);
  };
  draw(about);
  button.disabled = !!about.disabled;
  button.addEventListener('click', () => {
    if (about.stays) return draw(about.run?.() ?? about);
    closeMenu(about);
    about.run?.();
  });
  return button;
}

/** A slider with a button before it and a word after: `{ range, name, icon, label, on, text,
 *  press, change }`. `press` and `change` give back how the row looks afterwards. */
function slider(item) {
  const row = make('div', 'range');
  const field = Object.assign(make('input', ''), { type: 'range', min: 0, max: 100, step: 1, value: Math.round(item.range * 100), title: item.name });
  field.setAttribute('aria-label', item.name);
  const said = make('span', 'said');
  let state = item;
  const draw = (next) => {
    state = { ...state, ...next };
    said.textContent = state.text ?? '';
    row.classList.toggle('off', !!state.on);
    field.style.setProperty('--at', `${field.value}%`);
  };
  const button = tool({ ...item, stays: true, run: () => {
    const next = item.press?.() ?? {};
    draw(next);
    return { ...state };
  } });
  const set = (settled) => {
    const next = item.change?.(Number(field.value) / 100, settled) ?? {};
    draw(next);
    button.innerHTML = icons[state.icon] ?? '';
    button.title = state.label;
    button.classList.toggle('on', !!state.on);
  };
  field.addEventListener('input', () => set(false));
  field.addEventListener('change', () => set(true));
  // The wheel turns it too, a little at a time.
  row.addEventListener('wheel', (event) => {
    event.preventDefault();
    field.value = Number(field.value) + (event.deltaY < 0 ? 5 : -5);
    set(true);
  }, { passive: false });
  field.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape') event.stopPropagation();
  });
  draw(item);
  row.append(button, field, said);
  return row;
}

function build(items) {
  const box = make('div', 'menu');
  const listed = items.filter((item) => item !== false && item !== undefined);
  // If any row has a picture or a tick, every row leaves room for one, so the words line up.
  const pictured = listed.some((item) => item && (item.icon || item.image || item.checked !== undefined));
  let rule = false;
  for (const item of listed) {
    if (item === null) {
      rule = box.childElementCount > 0 && !box.lastElementChild.matches('.tools, .range');
      continue;
    }
    if (rule) box.append(make('div', 'sep'));
    rule = false;
    if (item.node) {
      box.append(item.node);
    } else if (item.tools) {
      const tools = make('div', 'tools');
      for (const each of item.tools) tools.append(tool(each));
      box.append(tools);
    } else if (item.range !== undefined) {
      box.append(slider(item));
    } else if (item.make) {
      const made = item.make();
      made.addEventListener('pointerenter', () => {
        light(box, null);
        fold(box);
      });
      box.append(made);
    } else if (item.note !== undefined && item.title === undefined) {
      box.append(make('div', 'said-below', item.note));
    } else if (item.heading) {
      box.append(make('div', 'heading', item.heading));
    } else if (item.title !== undefined) {
      const about = make('div', item.long ? 'about long' : 'about');
      const words = make('div', 'words');
      words.append(item.site ? whole(item.title) : make('div', 'title', item.title));
      if (item.note) words.append(make('div', 'note', item.note));
      about.append(words);
      for (const each of [item.tool ?? []].flat()) about.append(tool(each));
      box.append(about);
    } else if (item.input !== undefined) {
      const field = Object.assign(make('input', 'rename'), { value: item.value ?? '', placeholder: item.input, spellcheck: false });
      field.addEventListener('keydown', (event) => {
        if (event.key === 'Enter') {
          const text = field.value.trim();
          closeMenu();
          if (text || item.empty) item.done(text);
        }
        event.stopPropagation();
        if (event.key === 'Escape') closeMenu();
      });
      box.append(field);
    } else {
      const row = make('button', 'item' + (item.danger ? ' danger' : ''));
      row.disabled = !!item.disabled;
      if (pictured) {
        const glyph = make('span', 'glyph');
        glyph.innerHTML = item.checked ? icons.check : icons[item.icon] ?? '';
        if (item.image) {
          // A picture of its own, such as an extension's, with the glyph to fall back on.
          const drawn = glyph.innerHTML;
          const image = Object.assign(document.createElement('img'), { src: item.image, alt: '', draggable: false });
          image.onerror = () => (glyph.innerHTML = drawn);
          glyph.replaceChildren(image);
        }
        row.append(glyph);
      }
      row.append(make('span', 'name', item.label));
      if (item.keys) row.append(make('span', 'keys', keys(shownKey(item.keys))));
      if (item.items) {
        row.items = item.items;
        const more = make('span', 'more');
        more.innerHTML = icons.chevron;
        row.append(more);
      }
      row.addEventListener('pointerenter', () => {
        light(box, row);
        unfold(box, row);
      });
      row.addEventListener('click', () => {
        // One that does something itself does it, and what's beside it opens under the mouse.
        if (item.items && !item.run) return unfold(box, row);
        closeMenu(item);
        item.run?.();
      });
      // A right click on a row that has more to it opens that beside it.
      if (item.more) {
        row.addEventListener('contextmenu', (event) => {
          event.preventDefault();
          event.stopPropagation();
          light(box, row);
          fold(box);
          const from = row.getBoundingClientRect();
          put(build(item.more()), from.right - 2, from.top - 6, from.left + 2);
        });
      }
      box.append(row);
    }
  }
  box.addEventListener('pointerleave', () => {
    // The row a menu was opened out of stays lit while that menu is open.
    if (open.at(-1) === box) light(box, null);
  });
  return box;
}

/**
 * Opens a menu at a place in the window. An item is `{ label, icon, keys, run, danger, disabled,
 * checked }`, with `items` in place of `run` for one that opens a menu of its own. Or it's
 * `{ tools: [{ icon, label, run, disabled, on }] }` for a row of buttons, `{ heading }`,
 * `{ title, note, tool }` for what the menu is about, with a button beside it if it has a `tool`
 * (or several, for a list of them), `{ node }` for something made elsewhere,
 * `{ range, ... }` for a slider (see `slider`), `{ input, value, done }` for a line to type in (one that may be left `empty` says so),
 * `{ make }` for a row built elsewhere, `{ note }` for small print at the foot, or null for a rule.
 * `items` may be a function, called as that menu opens; with a `run` too, a click runs it. An item
 * may have an `image` to show in place of its icon, and `more`, which gives the items of a menu a
 * right click on it opens.
 *
 * `onClose` is told the item that was picked, or null. `above` opens the menu upwards from `y`.
 * `keyboard` takes the keyboard from the page, for a menu opened over one. `width` is the least
 * it may be across, and `from` the point it's seen to open out of when that isn't `x`, `y`.
 */
export function menu(x, y, items, { onClose, above = false, keyboard = false, width = 0, from = null } = {}) {
  closeMenu();
  // One still fading out makes way at once.
  layer.replaceChildren();
  closing = onClose ?? null;
  const box = build(items);
  if (width) box.style.minWidth = `${width}px`;
  layer.classList.add('open');
  overlay('menu', true);
  put(box, x, y);
  if (above) {
    box.style.top = `${Math.max(6, y - box.offsetHeight)}px`;
    grow(box, x, y);
  }
  if (from) grow(box, from.x, from.y);
  if (keyboard) send('ui.focus');
  const field = box.querySelector('input.rename');
  if (field) {
    field.focus();
    field.select();
  }
}

/** The arrow a key stands for in a menu: J and K with Ctrl or Alt held and, with Vim keys on,
 *  the ones that scroll a page. */
function arrow(event) {
  if (event.ctrlKey || event.altKey) return (!event.shiftKey && { KeyJ: 'ArrowDown', KeyK: 'ArrowUp' }[event.code]) || event.key;
  if (!S.settings.vimKeys) return event.key;
  return { left: 'ArrowLeft', down: 'ArrowDown', up: 'ArrowUp', right: 'ArrowRight' }[vimBinds(S.settings).get(event.key)] ?? event.key;
}

// The arrow keys walk the menu, Enter picks.
window.addEventListener('keydown', (event) => {
  if (!menuOpen() || event.target instanceof HTMLInputElement) return;
  const box = open.at(-1);
  const rows = [...box.querySelectorAll('.item:not(:disabled)')];
  const lit = box.querySelector('.item.on');
  const at = rows.indexOf(lit);
  switch (arrow(event)) {
    case 'ArrowDown': light(box, rows[(at + 1) % rows.length]); break;
    case 'ArrowUp': light(box, rows[(Math.max(at, 0) - 1 + rows.length) % rows.length]); break;
    case 'Home': light(box, rows[0]); break;
    case 'End': light(box, rows.at(-1)); break;
    case 'ArrowRight': {
      const inner = unfold(box, lit);
      if (inner) light(inner, inner.querySelector('.item:not(:disabled)'));
      break;
    }
    case 'ArrowLeft': if (open.length > 1) fold(open.at(-2)); break;
    case 'Enter': case ' ': lit?.click(); break;
    default: return;
  }
  event.preventDefault();
  event.stopPropagation();
}, true);

layer.addEventListener('pointerdown', (event) => {
  if (event.target === layer) closeMenu();
});
layer.addEventListener('contextmenu', (event) => {
  event.preventDefault();
  if (event.target === layer) closeMenu();
});
window.addEventListener('blur', () => closeMenu());
