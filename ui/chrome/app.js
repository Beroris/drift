// Wires the interface together: what the host reports, what the mouse and keyboard ask for.

import { send, ask, on } from './host.js';
import * as model from './model.js';
import { S, space, current, changed, watch } from './model.js';
import { $, draw, report, reportWhileMoving, overlay, toast, copy, percent } from './view.js';
import { icons } from './icons.js';
import { openBar, closeBar, barOpen, goTo } from './bar.js';
import { pressed, chosen, given, lend, sitesFirst } from './keys.js';
import { lendMore } from './commands.js';
import { menu, closeMenu, menuOpen } from './menu.js';
import { closePopup, extensionShortcut, extensionKey, volumeItem } from './ext.js';
import { cycle, commit, cancel, switching } from './switcher.js';
import { splitItems } from './panes.js';
import { hideCard } from './toolcard.js';
import { openShot } from './shot.js';
import { forgetStills } from './stills.js';
import { hushed } from './hush.js';
import { brainOpen, closeBrain, stepOut, inBrain, lendBrain, toggleBrain } from './brain.js';
import { failed } from './failed.js';
import * as history from './history.js';
import { picked, pick, clearPicked, closeAll, unloadAll } from './select.js';
import { findFolder, openFolder } from './folders.js';
import { copyMany, folderMenu, homeItems, manyMenu, moveItems, newFolder, pinMany, renameTab, tabIcon } from './tabs.js';
import { openLibrary, closeLibrary, libraryOpen, libraryListens } from './library.js';
import { pop, playing } from './media.js';
import * as updates from './update.js';
import { openWelcome, firstRun } from './welcome.js';
import { comboOf } from '../shared/actions.js';
import { VIM, vimBinds } from '../shared/vim.js';
import './glance.js';
import './drag.js';
import './swipe.js';
import './pageswipe.js';
import { inPage, offerKey } from './inpage.js';
import './context.js';
import { cardOpen } from './card.js';
import { newFolderItems } from './livefolders.js';
import { spaceItems, newSpaceItems, routeItem, tellSpaces } from './spaces.js';
import { drawLock, watchIdle, lockNow, focusLock } from './lock.js';
import { redrawMinis } from './mini.js';
import { mac, linux, typed as typedHere } from '../shared/platform.js';
import './linux.js';
import { finds, openFind, closeFind, findStep } from './find.js';
import { fillIn, lendFill } from './pass.js';

const app = $('app');

for (const [id, icon] of Object.entries({ site: 'rows', toggle: 'sidebar', back: 'back', forward: 'forward', reload: 'reload', menu: 'more', 'brain-toggle': 'brain', 'add-space': 'plus', 'win-min': 'min', 'win-max': 'max', 'win-close': 'shut' })) {
  $(id).innerHTML = icons[icon];
}
for (const slot of document.querySelectorAll('[data-icon]')) slot.innerHTML = icons[slot.dataset.icon];

watch(draw);
watch(drawLock);
watch(watchIdle);
watch(tellSpaces);

// ---------- Theme ----------

// The host says whether Windows is dark. The page can't be asked: websites may be set to a side
// of their own, and that setting is the one the page would report.
let themed = null;

function applyTheme() {
  const wanted = S.settings.theme ?? 'system';
  // A private window is always dark, whatever the rest of Drift is, so it's told at a glance.
  const isDark = S.private || (wanted === 'system' ? S.systemDark : wanted === 'dark');
  document.documentElement.dataset.theme = isDark ? 'dark' : 'light';
  if (themed === isDark) return;
  themed = isDark;
  send('theme', { dark: isDark });
  send('tell', { message: { e: 'theme', dark: isDark } });
  redrawMinis();
}

on('system', (message) => {
  S.systemDark = !!message.dark;
  applyTheme();
});

// ---------- What the host reports ----------

on('init', (message) => {
  Object.assign(S.settings, message.settings ?? {});
  // With the ones never saved: writing a default down for the first time isn't a change to sync.
  if (!message.private) send('sync.known', { settings: S.settings });
  S.systemDark = message.systemDark !== false;
  S.dev = message.dev;
  S.private = !!message.private;
  document.documentElement.toggleAttribute('data-private', S.private);
  // For poking at from the developer tools.
  if (S.dev) window.drift = { model, S, openLibrary, openBar, closeBar, shortcut, menu, send, ask, cycle, commit, toast, lockNow, toggleBrain, closeBrain };
  applyTheme();
  if (S.settings.aiTools && !S.private) import('./agents.js');
  model.doubt(message.doubted);
  model.restore(message.session, message.live);
  for (const url of message.open ?? []) model.newTab(model.toAddress(url));
  if (!firstRun(message, setSetting) && !current() && !S.tabs.size) openBar('new');
  if (model.shut(space()) && !current()) focusLock();
});

// The part for AI tools is only loaded once they're on, and tools are let in once it has.
on('ai', (message) => {
  if (message.on) import('./agents.js');
});
// A tab a tool had says why a file was kept back, whether or not they're still on.
on('ai.withheld', (message) => import('./agents.js').then((agents) => agents.withheld(message)));

on('view', (message) => {
  const tab = S.tabs.get(message.id);
  if (!tab) return;
  // One that's held silent is neither muted nor playing, as far as anyone's told: see hush.js.
  const held = hushed(tab.id);
  // Its page is there, so an earlier try that failed no longer counts: see `unmade`.
  delete tab.tried;
  for (const key of ['title', 'loading', 'back', 'forward', 'audible', 'muted', 'crashed', 'downloading', 'rest']) {
    if (key in message && !(held && (key === 'audible' || key === 'muted'))) tab[key] = message[key];
  }
  // A sound or a download that starts or stops is use, whenever the timer below next looks.
  if ('audible' in message || 'downloading' in message) tab.seen = Date.now();
  if ('zoom' in message) {
    const was = tab.zoom ?? 1;
    tab.zoom = message.zoom;
    // Said of a page that's showing, since the address box may be out of sight.
    if (Math.abs(was - tab.zoom) > 0.001 && model.showing().includes(tab.id)) toast(`Zoom ${percent(tab.zoom)}`, 1500, '');
  }
  if (tab.popup && 'url' in message && message.url && message.url !== 'about:blank') {
    tab.popup = false;
    // The page asked for a website and an ad blocker put its own page there instead: the tab was
    // an ad, and nobody wants to be told so in a tab of its own.
    if (message.url.startsWith('chrome-extension://')) return model.closeTab(tab.id, { forget: true });
    setTimeout(() => release(tab), SETTLE);
  }
  // It was here before the interface was, so an empty page isn't one that Drift has only just made.
  if (message.there) {
    tab.came = true;
    if (tab.before === message.url) tab.failed = tab.before;
  } else if (message.loading) delete tab.failed;
  if (message.loading && tab.left) tab.left.off = true;
  if ('url' in message) model.arrived(tab, message.url);
  if (message.loading === false) model.stayed(tab);
  if ('icon' in message) tab.icon = message.icon;
  // An empty page is nothing to remember, nor is what was written in it.
  if (tab.blank) tab.icon = '';
  else if (message.done && message.ok && !model.glanceOf(message.id) && !tab.ai) history.visited(tab.url, tab.title, tab.icon, !model.isEssential(tab.id) && (S.spaces.length > 1 || model.lockable()) ? model.spaceOf(tab.id).id : '');
  else if ('title' in message || 'icon' in message) history.described(tab.url, tab.title, tab.icon);
  // A new page has no icon until it says so.
  if (message.pending && model.host(message.pending) !== model.host(tab.url)) tab.icon = '';
  if (message.done && !message.ok) failed(tab, message, () => (model.glanceOf(tab.id) ? model.closeGlance({ glance: model.glanceOf(tab.id) }) : model.closeTab(tab.id)), changed);
  changed();
});

// Sites opened although nobody vouches for their certificate: see `standing` in model.js.
on('doubted', (message) => {
  model.doubt(message.names);
  changed();
  redrawMinis();
});

// A tab that a web page opens may be an ad. It's kept out of sight until its page has arrived
// and been left alone for a moment, or until HOLD is up, which gives an ad blocker the time to
// stop it or close it without anything flashing past.
const HOLD = 300;
const SETTLE = 80;

function release(tab) {
  if (!tab.held || !S.tabs.has(tab.id)) return;
  tab.held = false;
  // One opened behind a lock waits there.
  if (model.veiled(tab.id)) return changed();
  model.activate(tab.id);
}

on('opened', (message) => {
  // A page in an AI tool's tab opened another: that one is the tool's too.
  if (message.ai) return void model.aiTab(message.id, message.url, S.tabs.get(message.opener)?.ai ?? 0, { made: true });
  // Known already, if it came while the interface was starting again: see `takeUp` in model.js.
  if (S.tabs.has(message.id)) return;
  const opener = model.under(message.opener);
  const fromWeb = /^https?:/.test(S.tabs.get(opener)?.url ?? '') && /^https?:/.test(message.url);
  // A link to a site with a workspace of its own. A pop-up stays with the page that asked for it.
  const home = model.spaceOf(opener);
  const route = message.sized ? null : model.routeFor(message.url, opener);
  if (route && route !== home) {
    const behind = message.behind || model.veiled(opener);
    // The host's page has the opener's sign-ins, so the link is opened afresh with its own.
    send('view.close', { id: message.id });
    // What a tool may still be behind stays so, though the tab is another.
    const sent = model.newTab(message.url, { into: route, behind, had: message.had });
    if (behind) toast(`Opened in ${route.name}`, 2200, 'globe');
    else sent.from = opener;
    return;
  }
  const jar = model.jarOf(S.tabs.get(opener) ?? { jar: '' });
  const tab = model.newTab(message.url, { id: message.id, opener, loaded: true, behind: message.behind || fromWeb, into: home, jar, had: message.had, blank: true });
  tab.popup = fromWeb;
  if (message.behind) tab.from = null;
  if (fromWeb && !message.behind) {
    tab.held = true;
    setTimeout(() => release(tab), HOLD);
  }
});

on('closed', (message) => {
  const tab = S.tabs.get(message.id);
  if (tab) {
    tab.loaded = false;
    // One that closes itself before it was ever shown isn't worth reopening.
    model.closeTab(message.id, { forget: !!tab.held });
  }
});

// A page couldn't be made. The tab isn't lost for it; what a page or a tool opened goes.
on('unmade', (message) => {
  const tab = S.tabs.get(message.id);
  if (!tab) return;
  const glance = model.glanceOf(message.id);
  if (!glance && !tab.ai) return void (model.unmade(message.id) && toast('This page couldn\u2019t be opened. Select its tab to try again', 5000, 'close'));
  tab.loaded = false;
  if (glance) model.closeGlance({ glance });
  else model.closeTab(message.id, { forget: true });
});

on('window', (message) => {
  Object.assign(S.window, { maximised: message.maximised, active: message.active, fullscreen: message.fullscreen });
  changed();
});

on('open', (message) => {
  // An extension's pop-up opening a page has done its work.
  if (message.popup) closePopup();
  for (const url of message.urls ?? []) model.newTab(model.toAddress(url));
});

/** Where the host says a link is on the page, for a glance to grow out of and go back to. */
const onPage = (at) => (at ? { x: at[0] / devicePixelRatio, y: at[1] / devicePixelRatio, w: at[2] / devicePixelRatio, h: at[3] / devicePixelRatio, page: true } : null);

on('glance', (message) => model.openGlance(message.url, message.id, onPage(message.at), model.marked(message.id)));

function setSetting(key, value) {
  S.settings[key] = value;
  settingsChanged(key);
}

/** Keeps, applies and tells the pages of a change to the settings: `key` is the one changed, if one was. */
function settingsChanged(key = null, synced = []) {
  model.saveSettings();
  send('settings.apply', { settings: S.settings });
  applyTheme();
  send('tell', { message: { e: 'settings', settings: S.settings, key, synced } });
  changed();
}

/** The same value, whatever order a table's keys are in. */
function same(a, b) {
  const plain = (value) => (Array.isArray(value) ? value.map(plain) : value && typeof value === 'object' ? Object.fromEntries(Object.keys(value).sort().map((name) => [name, plain(value[name])])) : value);
  return JSON.stringify(plain(a ?? null)) === JSON.stringify(plain(b ?? null));
}

// Settings changed on another device, from the sync server. One changed here since the host
// looked (`from` is what it was then) is newer, and stays; the host sends it on.
on('sync.apply', (message) => {
  const synced = [];
  for (const { key, from, to } of message.values ?? []) {
    if (typeof key !== 'string' || (from !== null && !same(S.settings[key], from))) continue;
    S.settings[key] = to;
    synced.push(key);
  }
  if (synced.length) settingsChanged(null, synced);
});

// One of Drift's own pages, in a tab, asking for something only the interface can do.
on('page', (message) => {
  switch (message.what) {
    case 'settings.set':
      // What opens the lock isn't changed from outside it.
      if (S.locked && String(message.key).startsWith('lock')) break;
      setSetting(message.key, message.value);
      break;
    case 'welcome': openWelcome(message.part ?? ''); break;
    case 'update.run': updates.run(); break;
    case 'update.changed': updates.refresh(); break;
    case 'history.forget': history.forget(message.url); break;
    case 'history.clear':
      history.clear(Number(message.since) || 0);
      forgetStills();
      break;
    case 'restart': send('restart'); break;
    case 'open': model.newTab(model.toAddress(String(message.url ?? '')), { opener: message.from }); break;
  }
});

// A tab left alone for long enough is unloaded, and loads again when it's opened. One that's
// showing, playing, loading or fetching a file counts as in use.
setInterval(() => {
  const now = Date.now();
  const showing = new Set(model.showing());
  const wait = Number(S.settings.unload ?? 60) * 60_000;
  const sleep = Number(S.settings.sleep ?? 0) * 60_000;
  for (const tab of S.tabs.values()) {
    if (!tab.loaded) continue;
    const busy = showing.has(tab.id) || tab.id === S.glance?.id || tab.audible || tab.loading || tab.downloading;
    // `seen` is when it was last in use, so the wait starts when it's left, not when it's opened.
    if (busy || !tab.seen) tab.seen = now;
    // The host has the last word: it knows of a download or a sound the moment it starts. When
    // it says yes, the page has already gone; if the tab has been given another since, the
    // answer isn't about that one.
    // It also watches the page for a while first, so the answer can take minutes, and a page in
    // the middle of something is left as it is.
    else if (model.keptAwake(tab) || inBrain(tab.id)) continue;
    else if (wait && now - tab.seen > wait) {
      const made = tab.made;
      Promise.resolve(model.aboutToUnload(tab.id)).then(() => ask('view.unload', { id: tab.id, look: true })).then((done) => done && S.tabs.get(tab.id)?.made === made && model.unload(tab.id, { closed: true }));
    }
    // Asked every minute, and the host passes over one that's asleep or was busy just now.
    else if (sleep && now - tab.seen > sleep && /^https?:/.test(tab.url)) send('view.sleep', { id: tab.id });
  }
}, 60_000);

on('quit', () => {
  model.save();
  history.flush();
  send('quit');
});

/** Offers a key to the page it was pressed in, as a press of its own. True if the page took it.
 *  A page too busy to answer in a quarter of a second isn't waited for. On a Mac the host says
 *  which keys were pressed, `press`, as a site there listens for Command, not Ctrl. */
async function took(tab, combo, press = combo) {
  const held = press.split('+');
  const letter = held.pop().toUpperCase();
  const f = /^F(\d+)$/.exec(letter)?.[1];
  const shift = held.includes('shift');
  const asked = inPage(tab.id, offerKey, shift || f ? letter : letter.toLowerCase(), f ? letter : `Key${letter}`, f ? 111 + Number(f) : letter.charCodeAt(0), held.includes('ctrl'), held.includes('alt'), shift, held.includes('meta'));
  return (await Promise.race([asked, new Promise((resolve) => setTimeout(resolve, 250, false))])) === true;
}

// A key pressed in a page. A site with a use of its own for it gets it first, so one key waits
// for the page's answer before the next is looked at, and they stay in the order they were pressed.
let keys = Promise.resolve();
on('key', (message) => {
  keys = keys.then(async () => {
    if (given(message.key) || typedHere(message.key, message.id)) return;
    if (message.menu && chosen(message.key)) return;
    const tab = S.tabs.get(message.id);
    if (!switching() && !message.menu && !extensionKey(message.key) && sitesFirst(message.key, tab) && (await took(tab, message.key, message.press ?? message.key))) return;
    shortcut(message.key);
  }).catch(() => {});
});
on('vim', (message) => vim(String(message.do ?? ''), message.id));

// ---------- Keyboard ----------

function step(by) {
  const ids = model.inSight();
  if (!ids.length) return;
  const at = ids.indexOf(space().active);
  model.activate(ids[(at + by + ids.length) % ids.length]);
}

function toggleCompact() {
  S.side.compact = !S.side.compact;
  // Drawn at once, while it can still be told whether the sidebar was out.
  draw();
  app.classList.remove('peek');
  changed();
  reportWhileMoving();
}

/** Copies the address of the page in front, or of all the tabs selected. */
function copyAddress(asMarkdown = false) {
  const tab = current();
  const ids = picked();
  if (ids.length || tab) copyMany(ids.length ? ids : [tab.id], asMarkdown);
}

/** Opens one of Drift's own pages, or goes to the tab it's already open in. `part` is a section of it. */
function openPage(name, part = '') {
  const url = `${model.INTERNAL}${name}.html`;
  const to = part ? `${url}#${part}` : url;
  if (model.elsewhere(to)) return;
  const open = [...S.tabs.values()].find((tab) => tab.url.startsWith(url) && model.ordered().includes(tab.id));
  if (!open) return model.newTab(to);
  model.activate(open.id);
  if (part) model.navigate(open.id, to);
}

/** Opens a private window, or brings the one that's open to the front. */
function openPrivate() {
  if (S.private) openBar('new');
  else send('private.open');
}

// ---------- Vim keys ----------

/** Does what a Vim key in a page asked for. `from` is the page it was pressed in. */
function vim(what, from) {
  if (!S.settings.vimKeys) return;
  const ids = model.inSight();
  switch (what) {
    case 'next': step(1); break;
    case 'prev': step(-1); break;
    case 'first': if (ids.length) model.activate(ids[0]); break;
    case 'last': if (ids.length) model.activate(ids.at(-1)); break;
    case 'close': if (S.tabs.has(from)) model.closeTab(from); break;
    case 'reopen': model.reopen(); break;
    case 'new': openBar('new'); break;
    case 'edit': openBar('edit'); break;
    case 'copy': copyAddress(); break;
    case 'back': case 'forward': case 'reload': if (from) send(`view.${what}`, { id: from }); break;
    case 'help': openPage('settings', 'shortcuts/vim'); break;
    default: {
      // A link picked by its hint, to open behind this tab.
      if (!what.startsWith('open.')) return;
      let url = '';
      try {
        url = decodeURIComponent(what.slice(5));
      } catch {}
      if (/^https?:\/\//.test(url)) model.newTab(url, { opener: model.under(from), behind: true, had: model.marked(from) });
    }
  }
}

/** What the page does itself: the interface only passes these on. */
const IN_PAGE = new Set(VIM.filter((each) => each.page).map((each) => each.id));
let typed = '';
let typedAt = 0;

/** A Vim key pressed while the interface has the keyboard, with nothing open to type in. The ones
 *  that scroll or pick out links are the page's, so the page is handed them, and the keyboard.
 *  True if the key was one of them. */
function vimKey(event) {
  if (!S.settings.vimKeys || event.key.length !== 1 || event.metaKey || barOpen() || menuOpen() || switching() || S.popup || brainOpen()) return false;
  if (event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement) return false;
  if (performance.now() - typedAt > 1000) typed = '';
  const keys = typed + event.key;
  typed = '';
  const page = S.glance?.id ?? current()?.id;
  const binds = vimBinds(S.settings);
  const what = binds.get(keys);
  if (IN_PAGE.has(what)) {
    if (!page) return keys.length > 1;
    send('view.focus', { id: page });
    send('view.key', { id: page, key: what });
    return true;
  }
  if (what) {
    if (!event.repeat || what === 'next' || what === 'prev') vim(what, page);
    return true;
  }
  if ([...binds.keys()].some((each) => each.length > keys.length && each.startsWith(keys))) {
    typed = keys;
    typedAt = performance.now();
    return true;
  }
  // The second key wasn't one that goes with the first: it's taken on its own.
  return keys.length > 1 && (vimKey(event) || true);
}

lend({ fixed: (combo) => shortcut(combo, true) });
lendFill({ settings: () => openPage('settings', 'privacy') });
lendMore({ openBar, openPage, goTo, applyTheme });

/** Does what a shortcut stands for. True if it was one of ours. A key may have been changed, so
 *  keys.js says first what it stands for now; `asItBegan` skips that. The list of everything a
 *  key can be given to is shared/actions.js. */
function shortcut(combo, asItBegan = false) {
  if (!asItBegan) {
    const done = pressed(combo);
    if (done !== undefined) return done ?? extensionShortcut(combo);
  }
  const tab = current();
  const many = picked();
  // With Ctrl still held from Ctrl+Tab, J and K step through the tabs as Tab does.
  if (switching() && (combo === 'ctrl+j' || combo === 'ctrl+k')) {
    cycle(combo === 'ctrl+j' ? 1 : -1);
    return true;
  }
  const place = /^alt\+([1-9])$/.exec(combo);
  if (place) {
    const to = S.spaces[Number(place[1]) - 1];
    if (to) model.switchSpace(to.id);
    return true;
  }
  const digit = /^ctrl\+([1-9])$/.exec(combo);
  if (digit) {
    const ids = model.inSight();
    const id = digit[1] === '9' ? ids.at(-1) : ids[Number(digit[1]) - 1];
    if (id) model.activate(id);
    return true;
  }
  switch (combo) {
    case 'escape':
      if (switching()) cancel();
      else if (menuOpen()) closeMenu();
      else if (barOpen()) closeBar();
      else if (libraryListens()) closeLibrary();
      else if (S.popup) closePopup();
      else if (hideCard()) return true;
      else if (brainOpen()) stepOut();
      else if (closeFind()) return true;
      else if (S.glance) model.closeGlance();
      else if (clearPicked()) return true;
      else if (S.side.compact && app.classList.contains('peek')) peek(false);
      else return false;
      return true;
    case 'ctrl+t': case 'ctrl+n': openBar('new'); return true;
    case 'ctrl+shift+p': case 'ctrl+shift+n': openPrivate(); return true;
    case 'ctrl+l': case 'alt+d': case 'f6': case 'ctrl+k': case 'ctrl+e': openBar('edit'); return true;
    case 'ctrl+w': case 'ctrl+f4': if (S.glance) model.closeGlance(); else if (many.length) closeAll(many); else if (tab) model.closeTab(tab.id); return true;
    case 'ctrl+shift+t': model.reopen(); return true;
    // By the tab used last, or down the list: whichever the settings say.
    case 'ctrl+tab': if (S.settings.tabCycle === 'order') step(1); else cycle(1); return true;
    case 'ctrl+shift+tab': if (S.settings.tabCycle === 'order') step(-1); else cycle(-1); return true;
    case 'ctrl-up': commit(); return true;
    case 'ctrl+pagedown': step(1); return true;
    case 'ctrl+pageup': step(-1); return true;
    case 'ctrl+shift+pagedown': if (tab) model.shift(tab.id, 1); return true;
    case 'ctrl+shift+pageup': if (tab) model.shift(tab.id, -1); return true;
    case 'ctrl+b': case 'ctrl+alt+c': toggleCompact(); return true;
    case 'ctrl+shift+b': toggleBrain(); return true;
    case 'ctrl+shift+c': copyAddress(); return true;
    case 'ctrl+shift+s': closeBar(); openShot(); return true;
    case 'ctrl+alt+shift+c': copyAddress(true); return true;
    case 'ctrl+d': if (many.length) pinMany(many); else if (tab) model.isPinned(tab.id) ? model.unpin(tab.id) : model.pin(tab.id); return true;
    case 'ctrl+shift+d': if (tab) model.isEssential(tab.id) ? model.unpin(tab.id) : model.makeEssential(tab.id); return true;
    case 'ctrl+m': case 'ctrl+shift+m':
      if (tab) {
        model.toggleMute(tab.id);
        toast(tab.muted ? 'Tab muted' : 'Tab unmuted', 2000, tab.muted ? 'muted' : 'sound');
      }
      return true;
    case 'ctrl+alt+right': case 'ctrl+alt+e': model.stepSpace(1); return true;
    case 'ctrl+alt+left': case 'ctrl+alt+q': model.stepSpace(-1); return true;
    case 'ctrl+alt+l': lockNow(); return true;
    case 'ctrl+alt+v': splitKey('row', 'right'); return true;
    case 'ctrl+alt+h': splitKey('col', 'bottom'); return true;
    case 'ctrl+alt+g': splitKey('grid', 'right'); return true;
    case 'ctrl+alt+u': model.unsplit(); return true;
    case 'ctrl+alt+k': glanceAtLink(); return true;
    case 'ctrl+alt+o': model.keepGlance(); return true;
    case 'ctrl+h': case 'alt+shift+l': openLibrary(); return true;
    case 'ctrl+j': openLibrary('file'); return true;
    case 'alt+p': if (tab && !linux) pop(tab.id); return true;
    // Elsewhere it's an extension's to have: 1Password's own uses it.
    case 'ctrl+shift+x': if (!linux) break; fillIn(); return true;
    case 'ctrl+shift+a': if (!linux) openPage('extensions'); return true;
    case 'ctrl+,': openPage('settings'); return true;
    case 'ctrl+shift+delete': openPage('settings', 'privacy'); return true;
    // Elsewhere the host sees to these itself.
    // An extension that asked for one of these has it.
    case 'ctrl+f': if (!finds || extensionKey(combo)) break; openFind(); return true;
    case 'f3': case 'ctrl+g': if (!finds || extensionKey(combo)) break; findStep(); return true;
    case 'shift+f3': case 'ctrl+shift+g': if (!finds || extensionKey(combo)) break; findStep(false); return true;
    case 'f11': send('win.fullscreen', { on: !S.window.fullscreen }); return true;
    // Only ever seen here, when the interface has the keyboard: pages handle these themselves.
    case 'ctrl+r': case 'f5': if (tab) send('view.reload', { id: tab.id }); return true;
    case 'alt+left': if (tab) send('view.back', { id: tab.id }); return true;
    case 'alt+right': if (tab) send('view.forward', { id: tab.id }); return true;
    case 'f12': if (S.dev) send('ui.devtools'); return true;
  }
  return extensionShortcut(combo);
}

const FULL = ['Four panes is the most a split holds', 3000, 'split'];

/** A split key: for the page being glanced at, or else for the tab in front. */
function splitKey(layout, side) {
  if (!S.glance) return model.toggleSplit(layout);
  if (!model.keepGlance(true, side)) toast(...FULL);
}

/** Glances at the link under the pointer, or the one the keyboard is on. */
async function glanceAtLink() {
  const found = await ask('link.under', { id: S.glance?.id ?? current()?.id ?? '' });
  if (found?.url) model.openGlance(found.url, found.id, onPage(found.at), model.marked(found.id));
  else toast('No link under the pointer', 2200, 'link');
}

window.addEventListener('keydown', (event) => {
  const combo = comboOf(event);
  if (!combo) return;
  const key = combo.split('+').at(-1);
  // On a Mac the host takes Command's shortcuts before any page sees them. Control and Option
  // belong to text fields there (Control+K, Option+Left), all but Control+Tab.
  if (mac && event.isTrusted && ((event.ctrlKey && key !== 'tab') || event.altKey || event.metaKey)) return;
  const plain = !event.ctrlKey && !event.altKey && !/^f\d+$/.test(key) && key !== 'escape';
  if (plain) {
    if (vimKey(event)) event.preventDefault();
    return;
  }
  if (shortcut(combo)) event.preventDefault();
});

// ---------- The sidebar ----------

const sidebar = $('sidebar');

sidebar.addEventListener('click', (event) => {
  const item = event.target.closest('[data-id]');
  const action = event.target.closest('[data-do]')?.dataset.do;
  if (item && item.closest('#spaces')) return model.switchSpace(item.dataset.id);
  if (item) {
    if (action === 'close') return model.closeTab(item.dataset.id);
    // A shut folder's mark is for a tab that's out of sight in it.
    if (action === 'glance') return model.activate(event.target.closest('[data-do]').dataset.on);
    if (action === 'mute') return model.toggleMute(item.dataset.id);
    if (action === 'unshare') return send('ai.unshare', { id: item.dataset.id });
    if (action === 'stop') return send('ai.stop', { client: Number(item.dataset.client) });
    if (action === 'home') {
      // With Ctrl, the page it had got to is kept, in a tab behind.
      if (event.ctrlKey) model.newTab(S.tabs.get(item.dataset.id).url, { behind: true, had: model.marked(item.dataset.id) });
      return model.goHome(item.dataset.id);
    }
    if (findFolder(item.dataset.id)) return openFolder(item.dataset.id);
    // With Alt held, it opens beside the tab in front.
    if (event.altKey && space().active && space().active !== item.dataset.id) {
      if (!model.split(space().active, item.dataset.id)) toast(...FULL);
      return;
    }
    if (event.ctrlKey || event.shiftKey) return pick(item.dataset.id, { run: event.shiftKey, add: event.ctrlKey });
    clearPicked();
    return model.activate(item.dataset.id);
  }
  if (!event.target.closest('button, .address')) clearPicked();
});

sidebar.addEventListener('auxclick', (event) => {
  const item = event.target.closest('.tab[data-id], .tile[data-id]');
  if (event.button === 1 && item) {
    event.preventDefault();
    model.closeTab(item.dataset.id);
  }
});
// A middle click mustn't start the browser's own scrolling.
sidebar.addEventListener('mousedown', (event) => {
  if (event.button === 1) event.preventDefault();
});

/** How a tab left alone rests, or what kept it from resting, for its menu. */
const RESTS = {
  asleep: 'Asleep', sending: 'Awake: sending something', receiving: 'Awake: receiving something', busy: 'Awake: busy working', file: 'Awake: you gave it a file',
  typed: 'Kept: you left something in it', notify: 'Awake: may have news for you', engine: 'Awake: in use by the page',
};

/** `more` goes at the top. */
function tabMenu(id, x, y, more = []) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  const here = space();
  const pinned = model.isPinned(id);
  const essential = model.isEssential(id);
  const listed = here.tabs.indexOf(id);
  menu(x, y, [
    ...more,
    ...playing(id),
    { label: 'New tab below', icon: 'newtab', run: () => openBar('new', id) },
    null,
    { label: 'Reload', icon: 'reload', keys: 'Ctrl+R', disabled: !tab.loaded, run: () => send('view.reload', { id }) },
    { label: 'Duplicate', icon: 'copy', run: () => model.duplicate(id) },
    { label: tab.muted ? 'Unmute' : 'Mute', icon: tab.muted ? 'sound' : 'muted', keys: 'Ctrl+M', run: () => model.toggleMute(id) },
    { label: 'Copy address', icon: 'link', run: () => copyMany([id]) },
    { label: 'Copy as Markdown', icon: 'markdown', run: () => copyMany([id], true) },
    null,
    { label: 'Rename', icon: 'rename', run: () => renameTab(id, x, y) },
    { label: 'Change icon', icon: 'smile', run: () => tabIcon(id, x, y) },
    null,
    essential ? { label: 'Remove from essentials', icon: 'grid', run: () => model.unpin(id) } : { label: 'Add to essentials', icon: 'grid', keys: 'Ctrl+Shift+D', run: () => model.makeEssential(id) },
    pinned ? { label: 'Unpin', icon: 'pin', keys: 'Ctrl+D', run: () => model.unpin(id) } : !essential && { label: 'Pin', icon: 'pin', keys: 'Ctrl+D', run: () => model.pin(id) },
    model.keeps(id) && { label: 'Pinned address', icon: 'home', items: homeItems(id, x, y) },
    model.splitOf(id)
      ? { label: 'Split view', icon: 'split', items: splitItems(id) }
      : here.active && here.active !== id && { label: 'Split with current tab', icon: 'split', keys: 'Alt+Click', run: () => model.split(here.active, id) || toast(...FULL) },
    !essential && { label: 'Move to', icon: 'move', items: moveItems([id]) },
    routeItem(tab),
    null,
    tab.loaded && RESTS[tab.rest] && { heading: RESTS[tab.rest] },
    { label: 'Unload', icon: 'sleep', disabled: !tab.loaded, run: () => unloadAll([id]) },
    model.siteOf(tab.url) && { label: 'Keep this site awake', checked: model.keptAwake(tab), run: () => model.setAwake(model.siteOf(tab.url), !model.keptAwake(tab)) },
    { label: model.keeps(id) ? 'Close and keep' : 'Close', icon: 'close', keys: 'Ctrl+W', run: () => model.closeTab(id) },
    listed >= 0 && { label: 'Close other tabs', disabled: here.tabs.length < 2, run: () => model.closeOthers(id) },
    listed >= 0 && { label: 'Close tabs below', disabled: listed === here.tabs.length - 1, run: () => model.closeOthers(id, { below: true }) },
  ]);
}

lendBrain({ menu: tabMenu, volume: volumeItem });

function spaceMenu(id, x, y) {
  const items = spaceItems(id);
  // One asked for at the foot of the sidebar opens upwards, clear of the row it's about.
  const foot = $('spaces').getBoundingClientRect();
  const above = y >= foot.top;
  if (items.length) menu(x, above ? foot.top - 6 : y, items, { keyboard: true, above });
}

sidebar.addEventListener('contextmenu', (event) => {
  event.preventDefault();
  const item = event.target.closest('[data-id]');
  if (item?.closest('#spaces')) return spaceMenu(item.dataset.id, event.clientX, event.clientY);
  if (item && findFolder(item.dataset.id)) return folderMenu(item.dataset.id, event.clientX, event.clientY);
  const many = picked();
  if (item && many.includes(item.dataset.id)) return manyMenu(many, event.clientX, event.clientY);
  clearPicked();
  if (item) return tabMenu(item.dataset.id, event.clientX, event.clientY);
  if (event.target.closest('#space-head, #unlock') && S.spaces.length > 1) return spaceMenu(S.space, event.clientX, event.clientY);
  // The top of the sidebar is the window's title bar, and gives the menu one would.
  if (event.target.closest('#caption') && !event.target.closest('button')) return send('win.menu');
  // A new folder goes in the part of the list that was clicked.
  const pinned = !!event.target.closest('#pinned, #pinned-head');
  menu(event.clientX, event.clientY, [
    { label: 'New tab', icon: 'newtab', keys: 'Ctrl+T', run: () => openBar('new') },
    { label: 'Reopen closed tab', icon: 'undo', keys: 'Ctrl+Shift+T', disabled: !S.closed.length, run: model.reopen },
    null,
    { label: 'New folder', icon: 'folder', run: () => newFolder([], { list: pinned ? 'pinned' : 'tabs' }) },
    { label: 'New live folder', icon: 'live', items: newFolderItems(event.clientX, event.clientY) },
    { label: 'This workspace', icon: 'tab', items: spaceItems(S.space) },
    { label: 'New workspace', icon: 'plus', run: newSpace },
    { label: S.side.compact ? 'Keep sidebar open' : 'Hide sidebar', icon: 'sidebar', keys: 'Ctrl+B', run: toggleCompact },
    null,
    { label: 'Settings', icon: 'settings', keys: 'Ctrl+,', run: () => openPage('settings') },
  ]);
});

/** Closes the tabs under the line: the ones that aren't pinned, and aren't being looked at. */
function clearTabs() {
  const gone = model.clearTabs();
  if (gone) toast(gone === 1 ? 'Closed 1 tab' : `Closed ${gone} tabs`, 2400, 'close');
}

function newSpace() {
  const from = $('add-space').getBoundingClientRect();
  menu(from.left, from.top - 8, newSpaceItems(), { above: true, keyboard: true });
}

$('new-tab').addEventListener('click', () => openBar('new'));
$('clear').addEventListener('click', clearTabs);
$('address').addEventListener('click', (event) => {
  if (!event.target.closest('#site, #zoom')) openBar('edit');
});
$('zoom').addEventListener('click', () => current() && send('view.zoom', { id: current().id, factor: 1 }));
$('back').addEventListener('click', () => current() && send('view.back', { id: current().id }));
$('forward').addEventListener('click', () => current() && send('view.forward', { id: current().id }));
$('reload').addEventListener('click', () => {
  const tab = current();
  if (tab) send(tab.loading ? 'view.stop' : 'view.reload', { id: tab.id });
});
$('toggle').addEventListener('click', toggleCompact);
$('add-space').addEventListener('click', newSpace);
$('brain-toggle').addEventListener('click', toggleBrain);
$('menu').addEventListener('click', () => {
  const from = $('menu').getBoundingClientRect();
  const tab = current();
  const news = updates.menuItem();
  menu(from.left, from.top - 8, [
    news,
    news && null,
    { label: 'New tab', icon: 'newtab', keys: 'Ctrl+T', run: () => openBar('new') },
    !S.private && { label: 'New private window', icon: 'private', keys: 'Ctrl+Shift+P', run: openPrivate },
    { label: 'Reopen closed tab', icon: 'undo', keys: 'Ctrl+Shift+T', disabled: !S.closed.length, run: model.reopen },
    null,
    { label: 'Library', icon: 'library', keys: 'Ctrl+H', run: () => openLibrary() },
    { label: 'Downloads', icon: 'download', keys: 'Ctrl+J', run: () => openLibrary('file') },
    !S.private && !linux && { label: 'Extensions', icon: 'puzzle', keys: 'Ctrl+Shift+A', run: () => openPage('extensions') },
    null,
    { label: 'Print', icon: 'print', keys: 'Ctrl+P', disabled: !tab, run: () => send('view.print', { id: tab.id }) },
    { label: 'Developer tools', icon: 'inspect', keys: 'F12', disabled: !tab, run: () => send('view.devtools', { id: tab.id }) },
    null,
    !S.private && { label: 'Clear browsing data', icon: 'trash', keys: 'Ctrl+Shift+Del', run: () => openPage('settings', 'privacy') },
    { label: 'Keyboard shortcuts', icon: 'keys', run: () => openPage('settings', 'shortcuts') },
    { label: 'Settings', icon: 'settings', keys: 'Ctrl+,', run: () => openPage('settings') },
  ], { above: true });
});

// The sidebar's width, dragged by its edge.
$('resizer').addEventListener('pointerdown', (event) => {
  event.preventDefault();
  const handle = event.currentTarget;
  handle.setPointerCapture(event.pointerId);
  overlay('resize', true);
  const move = (moved) => {
    S.side.width = Math.round(Math.max(180, Math.min(420, moved.clientX - (S.side.compact ? 6 : 0))));
    draw();
  };
  const done = () => {
    handle.removeEventListener('pointermove', move);
    overlay('resize', false);
    changed();
  };
  handle.addEventListener('pointermove', move);
  handle.addEventListener('pointerup', done, { once: true });
  handle.addEventListener('pointercancel', done, { once: true });
});

// ---------- The hidden sidebar: shown while the mouse is at the edge or over it ----------

let hiding = 0;

function peek(show) {
  clearTimeout(hiding);
  if (!S.side.compact || app.classList.contains('peek') === show) return;
  app.classList.toggle('peek', show);
  reportWhileMoving();
}

const edge = Object.assign(document.createElement('div'), { id: 'edge' });
app.append(edge);
edge.addEventListener('mouseenter', () => peek(true));
sidebar.addEventListener('mouseenter', () => clearTimeout(hiding));
sidebar.addEventListener('mouseleave', () => {
  clearTimeout(hiding);
  hiding = setTimeout(() => {
    if (!menuOpen() && !barOpen() && !libraryOpen() && !S.popup && !cardOpen() && !sidebar.querySelector('input.naming') && !document.body.classList.contains('dragging')) peek(false);
  }, 220);
});

// ---------- The stage ----------

$('win-min').addEventListener('click', () => send('win.min'));
$('win-max').addEventListener('click', () => send('win.max'));
$('win-close').addEventListener('click', () => send('win.close'));

$('glance').addEventListener('click', (event) => {
  const action = event.target.closest('[data-glance]')?.dataset.glance;
  if (action === 'close') model.closeGlance();
  else if (action === 'keep') model.keepGlance(false);
  else if (action === 'split') model.keepGlance(true) || toast(...FULL);
  // The second press of a double click on a link isn't meant for what's around the glance.
  else if (!event.target.closest('.hole') && !model.glancing.arriving()) model.closeGlance();
});

window.addEventListener('contextmenu', (event) => {
  if (!S.dev) event.preventDefault();
});

send('ready');
