// Extensions: their buttons in the sidebar, their pop-ups, and the offer to add one that shows on
// a store's page.

import { send, ask, on } from './host.js';
import { S, current, changed, newTab, watch, saveSettings, INTERNAL } from './model.js';
import { $, toast } from './view.js';
import { icons } from './icons.js';
import { leave, stay } from './motion.js';
import { menu } from './menu.js';

/** What a pop-up may be, as in other browsers. */
const LARGEST = { w: 800, h: 600 };

const enabled = () => S.extensions.filter((extension) => extension.enabled);

/** The extension list has come from the host at least once. */
let listed = false;

function refresh(list) {
  listed = true;
  S.extensions = Array.isArray(list) ? list : [];
  // The keys that open a pop-up have to reach Drift even while a page has the keyboard.
  send('keys', { list: enabled().map((extension) => comboOf(extension.keys)).filter(Boolean) });
  changed();
}

on('init', () => ask('ext.list').then(refresh));
on('extensions', (message) => refresh(message.list));

/** "Ctrl+Shift+X" as Drift names shortcuts: "ctrl+shift+x". */
function comboOf(keys) {
  if (!keys) return '';
  const parts = keys.toLowerCase().split('+').map((part) => part.trim());
  const key = parts.at(-1);
  if (!/^[a-z0-9]$/.test(key)) return '';
  return `${parts.includes('ctrl') ? 'ctrl+' : ''}${parts.includes('alt') ? 'alt+' : ''}${parts.includes('shift') ? 'shift+' : ''}${key}`;
}

/** Opens the pop-up of the extension a shortcut belongs to. True if there was one. */
export function extensionShortcut(combo) {
  const extension = enabled().find((each) => comboOf(each.keys) === combo);
  if (!extension) return false;
  togglePopup(extension.id);
  return true;
}

// ---------- Buttons ----------

/** How many buttons the address box has room for beside the address. */
const MOST = 3;

function drawButtons() {
  const row = $('extensions');
  const all = enabled();
  // With more than fit, the last place goes to a button that lists the rest.
  const list = all.length > MOST ? all.slice(0, MOST - 1) : all;
  const rest = all.slice(list.length);
  const key = all.map((extension) => `${extension.id}:${extension.version}`).join(',') + `|${S.popup?.ext ?? ''}`;
  if (row.dataset.key === key) return;
  row.dataset.key = key;
  row.replaceChildren(
    ...list.map((extension) => {
      const button = document.createElement('button');
      button.className = 'icon ext';
      button.dataset.ext = extension.id;
      button.title = extension.title || extension.name;
      button.classList.toggle('on', S.popup?.ext === extension.id);
      if (extension.icon) {
        const image = document.createElement('img');
        image.src = extension.icon;
        image.alt = '';
        image.draggable = false;
        button.append(image);
      } else {
        button.innerHTML = icons.puzzle;
      }
      return button;
    }),
  );
  if (rest.length) {
    const more = document.createElement('button');
    more.className = 'icon ext';
    more.id = 'ext-more';
    more.title = 'More extensions';
    more.innerHTML = icons.puzzle;
    more.classList.toggle('on', rest.some((extension) => extension.id === S.popup?.ext));
    row.append(more);
  }
}

$('extensions').addEventListener('click', (event) => {
  const id = event.target.closest('[data-ext]')?.dataset.ext;
  if (id) return togglePopup(id);
  const more = event.target.closest('#ext-more')?.getBoundingClientRect();
  if (!more) return;
  menu(more.left, more.bottom + 6, [
    ...enabled().slice(MOST - 1).map((extension) => ({ label: extension.title || extension.name, icon: 'puzzle', run: () => togglePopup(extension.id) })),
    null,
    { label: 'Manage extensions', keys: 'Ctrl+Shift+A', run: () => newTab(`${INTERNAL}extensions.html`) },
  ]);
});

$('extensions').addEventListener('contextmenu', (event) => {
  const extension = S.extensions.find((each) => each.id === event.target.closest('[data-ext]')?.dataset.ext);
  if (!extension) return;
  event.preventDefault();
  event.stopPropagation();
  menu(event.clientX, event.clientY, [
    { heading: extension.name },
    { label: 'Options', disabled: !extension.options, run: () => newTab(extension.options) },
    { label: 'Manage extensions', keys: 'Ctrl+Shift+A', run: () => newTab(`${INTERNAL}extensions.html`) },
    null,
    { label: 'Turn off', run: () => ask('ext.enable', { id: extension.id, on: false }) },
    { label: 'Remove from Drift', danger: true, run: () => ask('ext.remove', { id: extension.id }).then((gone) => gone && toast(`Removed ${extension.name}`)) },
  ]);
});

// ---------- Pop-ups ----------

export function closePopup() {
  if (!S.popup) return;
  S.popup = null;
  send('ext.popup.close');
  const tab = current();
  if (tab) send('view.focus', { id: tab.id });
  changed();
}

async function togglePopup(id) {
  const open = S.popup?.ext === id;
  closePopup();
  if (open) return;
  const extension = S.extensions.find((each) => each.id === id);
  if (!extension) return;
  if (!extension.popup) {
    if (extension.options) newTab(extension.options);
    return;
  }
  const from = (document.querySelector(`[data-ext="${id}"]`) ?? $('ext-more'))?.getBoundingClientRect();
  // With the sidebar tucked away there's no button to hang it from.
  const anchor = from && from.right > 0 ? { x: from.left, y: from.bottom + 6 } : { x: 12, y: 46 };
  const view = await ask('ext.popup', { id });
  if (!view) return;
  S.popup = { ext: id, view, anchor, w: 0, h: 0 };
  // One that never says how large it is still shows.
  setTimeout(() => {
    if (S.popup?.view === view && !S.popup.w) size(view, 360, 480);
  }, 700);
  changed();
}

function size(view, w, h) {
  if (S.popup?.view !== view) return;
  const first = !S.popup.w;
  S.popup.w = Math.max(25, Math.min(LARGEST.w, w));
  S.popup.h = Math.max(25, Math.min(LARGEST.h, h));
  if (first) send('view.focus', { id: view });
  changed();
}

on('popup', (message) => {
  if (message.closed) {
    if (S.popup?.view === message.id) closePopup();
  } else {
    size(message.id, message.w, message.h);
  }
});

function drawPopup() {
  const layer = $('popup');
  const popup = S.popup;
  if (!popup?.w) {
    if (!layer.hidden) {
      layer.hidden = true;
      layer.replaceChildren();
    }
    return;
  }
  let hole = layer.firstElementChild;
  if (hole?.dataset.view !== popup.view) {
    hole = document.createElement('div');
    hole.className = 'hole';
    hole.dataset.view = popup.view;
    hole.dataset.round = '10';
    layer.replaceChildren(hole);
  }
  const edge = 8;
  const w = Math.min(popup.w, window.innerWidth - edge * 2);
  const left = Math.max(edge, Math.min(popup.anchor.x, window.innerWidth - w - edge));
  const top = Math.max(edge, Math.min(popup.anchor.y, window.innerHeight - 120));
  const h = Math.min(popup.h, window.innerHeight - top - edge);
  Object.assign(hole.style, { left: `${left}px`, top: `${top}px`, width: `${w}px`, height: `${h}px` });
  layer.hidden = false;
}

// A click anywhere else puts the pop-up away.
$('popup').addEventListener('pointerdown', (event) => {
  if (event.target === $('popup')) closePopup();
});

// ---------- Adding one from a store's page ----------

/** The extension a store page is about: { id, store, name }, or null on any other page. */
function offered(tab) {
  if (!tab?.url) return null;
  const chrome = /^https:\/\/(?:chromewebstore\.google\.com|chrome\.google\.com\/webstore)\/detail\/(?:[^/]+\/)?([a-p]{32})(?:[/?#]|$)/.exec(tab.url);
  const edge = /^https:\/\/microsoftedge\.microsoft\.com\/addons\/detail\/(?:[^/]+\/)?([a-p]{32})(?:[/?#]|$)/.exec(tab.url);
  const found = chrome ?? edge;
  if (!found) return null;
  const name = (tab.title ?? '').replace(/\s[-–|]\s(Chrome Web Store|Microsoft Edge Add-?ons)\s*$/i, '').trim();
  return { id: found[1], store: chrome ? 'chrome' : 'edge', name: name || 'this extension' };
}

const BLOCKER = 'ddkjiahejlhfcafbddmgiahcphecmpfh';

/** Asked once, the first time Drift runs: whether to block ads. */
function blockerOffer() {
  if (!listed || !S.ready || S.settings.offeredBlocker || S.extensions.some((extension) => extension.id === BLOCKER)) return null;
  return { id: BLOCKER, store: 'chrome', name: 'uBlock Origin Lite', text: 'Block ads and trackers with uBlock Origin Lite?', once: true };
}

const offerNow = () => {
  const offer = offered(current());
  return offer && !S.extensions.some((extension) => extension.id === offer.id) && !dismissed.has(offer.id) ? offer : blockerOffer();
};

/** Offers the user turned down, and the one being fetched. */
const dismissed = new Set();
let adding = null;

function drawOffer() {
  const card = $('offer');
  const offer = offerNow();
  if (!offer || S.popup || S.glance) {
    leave(card);
    return;
  }
  const busy = adding === offer.id;
  const key = `${offer.id}|${offer.name}|${busy}`;
  if (card.dataset.key !== key) {
    card.dataset.key = key;
    card.innerHTML = `<span class="glyph">${icons.puzzle}</span><span class="text"></span><button class="primary" data-offer="add"></button><button class="icon" data-offer="no" title="Not now">${icons.close}</button>`;
    card.querySelector('.text').textContent = offer.text ?? `Add ${offer.name} to Drift?`;
    const add = card.querySelector('.primary');
    add.textContent = busy ? 'Adding…' : 'Add';
    add.disabled = busy;
  }
  stay(card);
  card.hidden = false;
}

$('offer').addEventListener('click', async (event) => {
  const action = event.target.closest('[data-offer]')?.dataset.offer;
  const offer = offerNow();
  if (!action || !offer) return;
  if (offer.once) {
    S.settings.offeredBlocker = true;
    saveSettings();
  }
  if (action === 'no') {
    dismissed.add(offer.id);
    return changed();
  }
  adding = offer.id;
  changed();
  const added = await ask('ext.install', { id: offer.id, store: offer.store });
  adding = null;
  toast(added?.error ?? `Added ${added?.name ?? offer.name}`, added?.error ? 5000 : 2200);
  changed();
});

// ---------- Keeping the host told ----------

let front;

watch(() => {
  drawButtons();
  drawPopup();
  drawOffer();
  // Extensions ask which page is in front; only the interface knows.
  const now = S.glance?.id ?? current()?.id ?? null;
  if (now !== front) {
    front = now;
    send('front', { id: now });
  }
});
