// What the interface does itself on Linux, because WebKit leaves it to the program it's in: moving
// the window, looking for words on a page, asking whether a site may use the camera, saying where
// a link goes, and blocking ads. Nothing here runs on another system.

import { send, on } from './host.js';
import { S, current, changed, watch, saveSettings, host } from './model.js';
import { $, report } from './view.js';
import { icons } from './icons.js';
import { dragged } from './dragged.js';
import { linux } from '../shared/platform.js';

const make = (what, text = '', props = {}) => {
  const [tag, ...classes] = what.split('.');
  return Object.assign(document.createElement(tag), { className: classes.join(' '), textContent: text, ...props });
};
const icon = (name, title, run) => {
  const made = make('button.icon', '', { innerHTML: icons[name], title });
  made.addEventListener('click', run);
  return made;
};

/** Where on the window a page shows, or null while it doesn't. */
export function place(id) {
  const box = document.querySelector(`[data-view="${CSS.escape(id)}"]`)?.getBoundingClientRect();
  return box?.width ? box : null;
}
export const inFront = () => S.glance?.id ?? current()?.id ?? null;

if (linux) {
  dragged(
    (target) => target === $('sidebar') || (!!target.closest('#caption') && !target.closest('button')) || (!!target.closest('#welcome .top') && !target.closest('button')),
    { move: () => send('win.drag'), max: () => send('win.max') },
  );
  // The panes are made by a file that may load after this one.
  setTimeout(cutting);
  finding();
  $('site').title = 'Page options';
  asking();
  hovering();
}

// ---------- The holes pages show through ----------

/** WebKit doesn't draw what a mask covers again when only the mask has changed. */
function cutting() {
  const cover = document.querySelector('#ground .cover');
  new MutationObserver(() => cover.setAttribute('mask', 'url(#holes)')).observe($('holes'), { childList: true, attributes: true, subtree: true });
}

// ---------- Finding words on a page ----------

function finding() {
  const box = make('div', '', { id: 'find', hidden: true });
  box.dataset.cover = '';
  const input = make('input', '', { type: 'text', spellcheck: false, autocomplete: 'off', placeholder: 'Find on the page' });
  const count = make('span.count');
  const step = (next) => id && send('view.find', { id, next });
  box.append(input, count, icon('up', 'Previous (Shift+Enter)', () => step(false)), icon('down', 'Next (Enter)', () => step(true)), icon('close', 'Close (Esc)', () => close()));
  document.body.append(box);

  /** The page being looked through. */
  let id = null;

  function put() {
    const page = id && place(id);
    if (!page) return;
    box.style.top = `${page.top + 10}px`;
    box.style.right = `${window.innerWidth - page.right + 14}px`;
  }

  function open(on, words) {
    if (id && id !== on) send('view.find', { id, stop: true });
    id = on;
    if (words) input.value = words;
    box.hidden = false;
    put();
    report();
    input.focus();
    input.select();
    if (input.value) look();
  }

  function close(focus = true) {
    if (!id) return;
    const was = id;
    id = null;
    box.hidden = true;
    send('view.find', { id: was, stop: true });
    if (focus) send('view.focus', { id: was });
    report();
  }

  function look() {
    if (!input.value) count.textContent = '';
    send('view.find', { id, type: true, words: input.value });
  }

  input.addEventListener('input', look);
  input.addEventListener('keydown', (event) => {
    if (event.key === 'Enter') step(!event.shiftKey);
    else if (event.key === 'Escape') close();
    else return;
    event.preventDefault();
    event.stopPropagation();
  });
  on('find', (message) => {
    if (message.open) return open(message.id, message.words);
    if (message.id !== id) return;
    count.textContent = !input.value ? '' : message.count > 1000 ? 'Over 1000' : message.count ? `${message.count} found` : 'None';
    box.classList.toggle('none', !!input.value && !message.count);
  });
  // It belongs to the page it was opened on, and goes when that page does.
  on('view', (message) => message.id === id && message.loading && message.url && close(false));
  watch(() => {
    if (id && inFront() !== id) return close(false);
    const was = box.style.cssText;
    put();
    if (was !== box.style.cssText) report();
  });
  window.addEventListener('resize', put);
}

// ---------- What a site may use ----------

function asking() {
  const box = make('div', '', { id: 'wants', hidden: true });
  box.dataset.cover = '';
  document.body.append(box);
  /** What's been asked and not answered: { id, serial, name, origin }. */
  let waiting = [];
  let shown = 0;

  function answer(ask, allow, keep) {
    waiting = waiting.filter((each) => each !== ask);
    send('ask.answer', { serial: ask.serial, allow, keep });
    draw();
  }

  function draw() {
    const ask = waiting.find((each) => each.id === inFront()) ?? null;
    const changed = (ask?.serial ?? 0) !== shown;
    if (changed) {
      shown = ask?.serial ?? 0;
      box.hidden = !ask;
      if (ask) {
        const say = make('div.text');
        say.append(make('div.name', host(ask.origin) || ask.origin), make('div.hint', `Wants to use: ${ask.name.toLowerCase()}`));
        const button = (kind, words, allow, keep) => {
          const made = make(`button.${kind}`, words);
          made.addEventListener('click', () => answer(ask, allow, keep));
          return made;
        };
        box.replaceChildren(say, button('plain', 'Block', false, true), button('plain', 'Just once', true, false), button('primary', 'Allow', true, true), icon('close', 'Not now', () => answer(ask, false, false)));
      }
    }
    const page = ask && place(ask.id);
    const was = box.style.cssText;
    if (page) {
      box.style.top = `${page.top + 10}px`;
      box.style.left = `${page.left + 14}px`;
    }
    // The host has to know where it is, or a click on it goes to the page.
    if (changed || was !== box.style.cssText) report();
  }

  on('ask', (message) => {
    if (message.gone) waiting = waiting.filter((each) => each.serial !== message.serial);
    else waiting.push(message);
    draw();
  });
  watch(draw);
}

// ---------- Where a link goes ----------

function hovering() {
  const box = make('div', '', { id: 'hover' });
  document.body.append(box);
  let coming = 0;
  on('hover', ({ id, url }) => {
    clearTimeout(coming);
    const page = url && place(id);
    if (!page || S.settings.statusBar === false) return box.classList.remove('on');
    coming = setTimeout(() => {
      try {
        box.textContent = decodeURI(url);
      } catch {
        box.textContent = url;
      }
      box.style.left = `${page.left + 6}px`;
      box.style.bottom = `${window.innerHeight - page.bottom + 6}px`;
      box.style.maxWidth = `${Math.min(640, page.width - 12)}px`;
      box.classList.add('on');
    }, box.classList.contains('on') ? 0 : 120);
  });
  watch(() => !current() && box.classList.remove('on'));
}

// ---------- Ads ----------

/** The switch for the site in front, in the address box's panel. It's for cookie banners too. */
export function adsRow(tab) {
  if (!linux || !tab || !/^https?:/.test(tab.url)) return null;
  const what = [S.settings.blockAds !== false && 'ads', S.settings.hideCookies !== false && 'cookie banners'].filter(Boolean).join(' and ');
  if (!what) return null;
  const site = host(tab.url).replace(/^www\./, '');
  const allowed = S.settings.adSites ?? [];
  const off = allowed.includes(site);
  return {
    label: `${off ? 'Block' : 'Allow'} ${what} on this site`,
    icon: 'shield',
    run: () => {
      S.settings.adSites = off ? allowed.filter((each) => each !== site) : [...allowed, site].sort();
      saveSettings();
      changed();
      send('view.reload', { id: tab.id });
    },
  };
}
