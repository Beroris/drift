// Extensions: the panel in the address box that lists them, their pop-ups, and the offer to add
// one that shows on a store's page.

import { send, ask, on } from './host.js';
import { S, activate, current, changed, jarOf, newTab, watch, saveSettings, host, toggleMute, setVolume, INTERNAL } from './model.js';
import { $, toast, copy } from './view.js';
import { icons } from './icons.js';
import { leave, stay } from './motion.js';
import { markdown } from './select.js';
import { menu } from './menu.js';
import { pop } from './media.js';
import { translateRow } from './translate.js';
import { boostRow } from './boost.js';
import { shotRow } from './shot.js';
import { linux } from '../shared/platform.js';
import { adsRow } from './linux.js';
import { fillRow } from './pass.js';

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

/** Whether a key is one an extension has asked for. */
export const extensionKey = (combo) => enabled().some((each) => comboOf(each.keys) === combo);

/** Opens the pop-up of the extension a shortcut belongs to. True if there was one. */
export function extensionShortcut(combo) {
  const extension = enabled().find((each) => comboOf(each.keys) === combo);
  if (!extension) return false;
  togglePopup(extension.id);
  return true;
}

// ---------- The panel ----------

/** What a right click on an extension offers. */
const about = (extension) => [
  { heading: extension.name },
  { label: 'Options', icon: 'settings', disabled: !extension.options, run: () => newTab(extension.options) },
  null,
  { label: 'Turn off', icon: 'sleep', run: () => ask('ext.enable', { id: extension.id, on: false }) },
  { label: 'Remove from Drift', icon: 'trash', danger: true, run: () => ask('ext.remove', { id: extension.id }).then((gone) => gone && toast(`Removed ${extension.name}`)) },
];

/** A word on how far the page in front can be trusted, from its address. */
function standing(url) {
  if (url.startsWith('https://')) return 'Connection is secure';
  if (url.startsWith('http://')) return 'Connection is not secure';
  if (url.startsWith(INTERNAL)) return 'Part of Drift';
  if (url.startsWith('chrome-extension://') || url.startsWith('webkit-extension://')) return 'An extension\u2019s page';
  if (url.startsWith('file:')) return 'A file on this computer';
  return '';
}

/** How a tab's sound stands: the glyph and the words for it. */
function sound(tab) {
  const level = tab.volume ?? 1;
  return {
    icon: tab.muted || level === 0 ? 'muted' : 'sound',
    label: tab.muted ? 'Unmute' : 'Mute',
    on: !!tab.muted,
    text: tab.muted ? 'Muted' : `${Math.round(level * 100)}%`,
  };
}

/** A tab's volume, as an item in a menu: a button to mute it and a slider. */
export function volumeItem(id) {
  const tab = S.tabs.get(id);
  return {
    range: tab.volume ?? 1,
    name: 'Volume',
    ...sound(tab),
    press: () => {
      toggleMute(id);
      return sound(tab);
    },
    // Moving the slider is asking to hear it.
    change: (level, settled) => {
      if (tab.muted) toggleMute(id);
      setVolume(id, level, settled);
      return sound(tab);
    },
  };
}

/** Opens the panel under the address box: the page in front, how loud it plays, and the
 *  extensions, each of which opens its pop-up. */
function openPanel() {
  const box = $('address').getBoundingClientRect();
  const button = $('site').getBoundingClientRect();
  const tab = current();
  const id = tab?.id;
  const all = enabled();
  // Extensions don't run in a private window, so there are none to list.
  const manage = !S.private && !linux && { label: all.length ? 'Manage extensions' : 'Add extensions', icon: 'puzzle', keys: 'Ctrl+Shift+A', run: () => newTab(`${INTERNAL}extensions.html`) };
  // Only a page from the web or from a file has sound to turn down.
  const plays = !!tab && /^(https?|file):/.test(tab.url);
  menu(box.left, box.bottom + 6, [
    tab && { title: host(tab.url) || 'New tab', note: standing(tab.url), tool: tab.url ? [
      { icon: 'markdown', label: 'Copy as Markdown (Ctrl+Alt+Shift+C)', run: () => copy(markdown(tab), 'Copied as Markdown', 'markdown') },
      { icon: 'link', label: 'Copy address (Ctrl+Shift+C)', run: () => copy(tab.url, 'Address copied', 'link') },
    ] : [] },
    plays && volumeItem(id),
    ...[translateRow(tab), boostRow(tab), shotRow(tab)].filter(Boolean),
    null,
    !linux && tab?.play?.video && { label: tab.play.popped ? 'Put video back' : 'Pop video out', icon: 'pip', keys: 'Alt+P', run: () => pop(id) },
    all.length > 0 && { heading: 'Extensions' },
    ...all.map((extension) => ({ label: extension.title || extension.name, icon: 'puzzle', image: extension.icon, run: () => togglePopup(extension.id), more: () => about(extension) })),
    all.length > 0 && null,
    fillRow(tab),
    adsRow(tab),
    manage,
    !S.private && { label: 'Site permissions', icon: 'shield', run: () => newTab(`${INTERNAL}settings.html#privacy`) },
  ], { width: box.width, from: { x: button.left + button.width / 2, y: box.bottom }, onClose: () => $('site').classList.remove('open') });
  $('site').classList.add('open');
}

$('site').addEventListener('click', () => {
  if (S.popup) closePopup();
  else openPanel();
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
  // It hangs under the address box, where the panel it was picked from was. With the sidebar
  // tucked away there's nothing to hang it from.
  const from = $('address').getBoundingClientRect();
  const anchor = from.right > 0 ? { x: from.left, y: from.bottom + 6 } : { x: 12, y: 46 };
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

/** An extension wants a page open: a tab, in front unless it says otherwise, with the sign-ins the
 *  extension has. `again` is for one that's gone back to if it's open already, as its options are. */
on('ext.open', ({ from, n, url, jar, behind, again }) => {
  const bare = (address) => address.split('#')[0];
  const there = again && [...S.tabs.values()].find((tab) => bare(tab.url) === bare(url) && jarOf(tab) === jar);
  // Its pop-up has done its work.
  if (!behind) closePopup();
  if (there) activate(there.id);
  const tab = there || newTab(url, { behind, jar });
  send('ext.opened', { from, n, id: tab.id });
});

// ---------- Adding one from a store's page ----------

/** The extension a store page is about: { id, store, name }, or null on any other page. */
function offered(tab) {
  // WebKit has no way to run them.
  if (!tab?.url || linux) return null;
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
  if (linux || !listed || !S.ready || S.settings.offeredBlocker || S.settings.welcome === 'later' || S.extensions.some((extension) => extension.id === BLOCKER)) return null;
  return { id: BLOCKER, store: 'chrome', name: 'uBlock Origin Lite', text: 'Block ads, trackers and cookie banners with uBlock Origin Lite?', once: true };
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
  if (!offer || S.popup || S.glance || S.private || document.body.classList.contains('welcoming')) {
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
  // Added, but it can't run here: the host says why (macOS, for one WebKit can't start).
  const said = added?.error ?? (added?.problem ? `Added ${added.name}. ${added.problem}` : `Added ${added?.name ?? offer.name}`);
  toast(said, added?.error || added?.problem ? 6000 : 2200);
  changed();
});

// ---------- Keeping the host told ----------

let front;

watch(() => {
  $('site').classList.toggle('on', !!S.popup);
  drawPopup();
  drawOffer();
  // Extensions ask which page is in front; only the interface knows.
  const now = S.glance?.id ?? current()?.id ?? null;
  if (now !== front) {
    front = now;
    send('front', { id: now });
  }
});
