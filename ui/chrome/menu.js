// Menus: a list of things to do, opened where the mouse is.

import { $, overlay } from './view.js';

const layer = $('menus');
let closing = null;

export const menuOpen = () => layer.classList.contains('open');

export function closeMenu() {
  if (!menuOpen()) return;
  layer.classList.remove('open');
  layer.replaceChildren();
  overlay('menu', false);
  closing?.();
  closing = null;
}

/**
 * Opens a menu at a place in the window. An item is `{ label, keys, run, danger, disabled }`,
 * `{ heading }`, `{ input, value, done }` for a line to type in, or null for a rule.
 */
export function menu(x, y, items, { onClose } = {}) {
  closeMenu();
  closing = onClose ?? null;
  const box = document.createElement('div');
  box.className = 'menu';
  let field = null;
  let rule = false;
  for (const item of items.filter((item) => item !== false && item !== undefined)) {
    if (item === null) {
      rule = box.childElementCount > 0;
      continue;
    }
    if (rule) box.append(Object.assign(document.createElement('div'), { className: 'sep' }));
    rule = false;
    if (item.heading) {
      box.append(Object.assign(document.createElement('div'), { className: 'heading', textContent: item.heading }));
    } else if (item.input !== undefined) {
      field = Object.assign(document.createElement('input'), { className: 'rename', value: item.value ?? '', placeholder: item.input, spellcheck: false });
      field.addEventListener('keydown', (event) => {
        if (event.key === 'Enter') {
          const text = field.value.trim();
          closeMenu();
          if (text) item.done(text);
        }
        event.stopPropagation();
        if (event.key === 'Escape') closeMenu();
      });
      box.append(field);
    } else {
      const row = document.createElement('button');
      row.className = 'item' + (item.danger ? ' danger' : '');
      row.disabled = !!item.disabled;
      row.append(Object.assign(document.createElement('span'), { textContent: item.label }));
      if (item.keys) row.append(Object.assign(document.createElement('span'), { className: 'keys', textContent: item.keys }));
      row.addEventListener('click', () => {
        closeMenu();
        item.run?.();
      });
      box.append(row);
    }
  }
  layer.append(box);
  layer.classList.add('open');
  overlay('menu', true);
  const { width, height } = box.getBoundingClientRect();
  box.style.left = `${Math.max(6, Math.min(x, window.innerWidth - width - 6))}px`;
  box.style.top = `${Math.max(6, Math.min(y, window.innerHeight - height - 6))}px`;
  if (field) {
    field.focus();
    field.select();
  }
}

layer.addEventListener('pointerdown', (event) => {
  if (event.target === layer) closeMenu();
});
layer.addEventListener('contextmenu', (event) => {
  event.preventDefault();
  if (event.target === layer) closeMenu();
});
window.addEventListener('blur', closeMenu);
