// Commands: what's typed in the address bar after a `/`. The list of them is shared/actions.js.
// Here is what each does with what follows it, and the rows the address bar shows.

import * as model from './model.js';
import { S, current, space, titleOf, host, isPinned, isEssential } from './model.js';
import { send, ask } from './host.js';
import { toast, copy } from './view.js';
import * as history from './history.js';
import { press, lend } from './keys.js';
import { ACTIONS, commandsOf, keysOf, lettersOf, sayKey } from '../shared/actions.js';
import { ENGINES, engineOf } from '../shared/engines.js';
import { unloadRest } from './spaces.js';
import { jobOf, start as translate, stop as stopTranslating } from './translate.js';
import { zapCurrent } from './boost.js';
import { openShot } from './shot.js';

const MOST = 20;

const quoted = (text) => `“${text.length > 34 ? `${text.slice(0, 33).trimEnd()}…` : text}”`;
const times = (count) => (count > 1 ? ` ${count} times` : '');
/** Tabs as a sentence has them: “Docs”, or 3 tabs. */
const these = (ids) => (ids.length === 1 ? quoted(titleOf(S.tabs.get(ids[0]))) : `${ids.length} tabs`);
const all = (ids, on) => ids.every(on);
/** The page a page's command is for: the one looked at over the others, if there is one. */
const front = () => S.glance?.id ?? current()?.id;
const no = (text) => ({ no: text });

function settings(change) {
  Object.assign(S.settings, change);
  model.saveSettings();
  send('settings.apply', { settings: S.settings });
  send('tell', { message: { e: 'settings', settings: S.settings } });
  model.changed();
}

// ---------- The ones that take words ----------

const KINDS = { history: 'history', cache: 'cached files', cookies: 'cookies and site data', downloads: 'the download list', forms: 'saved form details and passwords', permissions: 'site permissions' };
const SINCE = { hour: [3600, 'the last hour'], day: [86400, 'the last day'], week: [604800, 'the last week'], month: [2419200, 'the last 4 weeks'], all: [0, 'all time'] };
const starting = (names, word) => names.find((name) => name.startsWith(word.toLowerCase()));

function clearing(words) {
  const kinds = [];
  let since = null;
  for (const word of words.split(/\s+/).filter(Boolean)) {
    const kind = starting(Object.keys(KINDS), word);
    const when = !kind && starting(Object.keys(SINCE), word);
    if (kind) kinds.push(kind);
    else if (when) since = when;
    else return no(`Say what: ${Object.keys(KINDS).join(', ')}. And from when: ${Object.keys(SINCE).join(', ')}`);
  }
  if (!kinds.length) return since ? no('Say what to clear, such as cache or cookies') : null;
  return { kinds: [...new Set(kinds)], since: since ?? 'hour' };
}

const list = (parts) => (parts.length > 1 ? `${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}` : parts[0]);
const SECTIONS = { general: 'General', tabs: 'Tabs', spaces: 'Workspaces', links: 'Split view and Glance', live: 'Live', search: 'Search', privacy: 'Privacy', translation: 'Translation', media: 'Media and downloads', engine: 'Engine', shortcuts: 'Shortcuts' };
const sectionOf = (words) => (words ? Object.entries(SECTIONS).find(([id, name]) => id.startsWith(words.toLowerCase()) || name.toLowerCase().startsWith(words.toLowerCase())) : null);
const SHOTS = { part: 'Take a screenshot of a part of the page', visible: 'Take a screenshot of the visible part', whole: 'Take a screenshot of the whole page' };
const THEMES = { dark: 'dark', light: 'light', windows: 'system', system: 'system' };
const engines = () => [...ENGINES, ...(S.settings.bangs ?? []).filter((bang) => bang.url.includes('%s'))];
const engineNamed = (words) => engines().find((engine) => engine.name.toLowerCase().startsWith(words.toLowerCase()));
/** A number within bounds, or null: "40", "40%". */
const within = (words, least, most) => {
  const value = /^(\d+)%?$/.exec(words)?.[1];
  return value !== undefined && Number(value) >= least && Number(value) <= most ? Number(value) : null;
};

// ---------- What each does ----------

/** What app.js lends: `openBar`, `openPage`, `goTo` (an address for what was typed). */
let lent = {};
export const lendMore = (more) => (lent = { ...lent, ...more });

/**
 * By id: `say` puts what will happen into words, given what was typed, or gives back `no(why)`
 * when it can't be done. `run` does it. Both are passed
 *     ids    the tabs named, or the one in front
 *     count  how many times, 1 if it wasn't said
 *     space  the workspace named, if one was
 *     words  what was left over
 * An action with no entry here is done by its key.
 */
export const DO = {
  'tab.new': {
    say: ({ words }) => words && `Open ${quoted(words)} in a new tab`,
    run: ({ words }) => (words ? lent.goTo(words).then((url) => model.newTab(url)) : lent.openBar('new')),
  },
  'tab.close': {
    say: ({ ids }) => (all(ids, model.keeps) ? `Close ${these(ids)}, keeping ${ids.length > 1 ? 'them' : 'it'} in the sidebar` : `Close ${these(ids)}`),
    run: ({ ids, named }) => (S.glance && !named ? model.closeGlance() : ids.forEach((id) => model.closeTab(id))),
  },
  'tab.reopen': {
    say: ({ count }) => {
      if (!S.closed.length) return no('No closed tabs to reopen');
      return count > 1 ? `Reopen the last ${Math.min(count, S.closed.length)} tabs closed` : `Reopen ${quoted(S.closed.at(-1).title || host(S.closed.at(-1).url) || 'the last tab')}`;
    },
    run: ({ count }) => {
      for (let at = Math.min(count, S.closed.length); at > 0; at--) model.reopen();
    },
  },
  'tab.duplicate': {
    say: ({ ids, count }) => `Duplicate ${these(ids)}${times(count)}`,
    run: ({ ids, count }) => {
      const made = ids.flatMap((id) => {
        const tab = S.tabs.get(id);
        const copies = [];
        for (let at = 0; at < count; at++) copies.push(model.newTab(tab.url, { opener: model.keeps(id) ? null : id, behind: true }));
        return copies;
      });
      if (made.length) model.activate(made[0].id);
    },
  },
  'tab.go': { say: ({ ids }) => `Go to ${these(ids)}`, run: ({ ids }) => model.activate(ids[0]) },
  'tab.down': { say: ({ ids, count }) => `Move ${these(ids)} down${count > 1 ? ` ${count} places` : ''}`, run: ({ ids, count }) => model.shift(ids[0], count) },
  'tab.up': { say: ({ ids, count }) => `Move ${these(ids)} up${count > 1 ? ` ${count} places` : ''}`, run: ({ ids, count }) => model.shift(ids[0], -count) },
  'tab.pin': {
    say: ({ ids }) => `${all(ids, isPinned) ? 'Unpin' : 'Pin'} ${these(ids)}`,
    run: ({ ids }) => {
      const off = all(ids, isPinned);
      for (const id of ids) if (off) model.unpin(id); else if (!isPinned(id)) model.pin(id);
    },
  },
  'tab.essential': {
    say: ({ ids }) => (all(ids, isEssential) ? `Remove ${these(ids)} from essentials` : `Add ${these(ids)} to essentials`),
    run: ({ ids }) => {
      const off = all(ids, isEssential);
      for (const id of ids) if (off) model.unpin(id); else if (!isEssential(id)) model.makeEssential(id);
    },
  },
  'tab.mute': {
    say: ({ ids }) => `${all(ids, (id) => S.tabs.get(id).muted) ? 'Unmute' : 'Mute'} ${these(ids)}`,
    run: ({ ids }) => {
      const off = all(ids, (id) => S.tabs.get(id).muted);
      for (const id of ids) if (!!S.tabs.get(id).muted === off) model.toggleMute(id);
      toast(`${ids.length > 1 ? `${ids.length} tabs` : 'Tab'} ${off ? 'unmuted' : 'muted'}`, 2000, off ? 'sound' : 'muted');
    },
  },
  'tab.volume': {
    say: ({ ids, words }) => (within(words, 0, 100) === null ? no('A number from 0 to 100') : `Set ${these(ids)} to ${within(words, 0, 100)}%`),
    run: ({ ids, words }) => {
      for (const id of ids) {
        if (S.tabs.get(id).muted) model.toggleMute(id);
        model.setVolume(id, within(words, 0, 100) / 100);
      }
      toast(`Volume ${within(words, 0, 100)}%`, 2000, 'sound');
    },
  },
  'tab.unload': {
    say: ({ ids }) => {
      const loaded = ids.filter((id) => S.tabs.get(id).loaded);
      return loaded.length ? `Unload ${these(loaded)}` : no(`${ids.length > 1 ? 'Those are' : 'That tab is'} unloaded already`);
    },
    run: ({ ids }) => unload(ids),
  },
  'tab.unloadothers': {
    say: () => {
      const resting = others();
      return resting.length ? `Unload ${these(resting)} not showing` : no('Nothing else is loaded');
    },
    run: () => unload(others()),
  },
  'tab.closeothers': { say: ({ ids }) => besides(ids[0], false), run: ({ ids }) => model.closeOthers(ids[0]) },
  'tab.clear': {
    say: () => {
      const going = model.clearable();
      return going.length ? (going.length === 1 ? `Close ${these(going)}` : `Close the ${going.length} tabs that aren’t pinned`) : no('Nothing to clear');
    },
    run: () => {
      const gone = model.clearTabs();
      if (gone) toast(gone === 1 ? 'Closed 1 tab' : `Closed ${gone} tabs`, 2400, 'close');
    },
  },
  'tab.closebelow': { say: ({ ids }) => besides(ids[0], true), run: ({ ids }) => model.closeOthers(ids[0], { below: true }) },
  'tab.move': {
    say: ({ ids, space: to }) => (all(ids, isEssential) ? no('Essentials show in every workspace') : to.id === S.space ? no(`Already in ${quoted(to.name)}`) : `Move ${these(ids)} to ${quoted(to.name)}`),
    run: ({ ids, space: to }) => {
      for (const id of ids) if (!isEssential(id)) model.place(id, isPinned(id) ? 'pinned' : 'tabs', 0, to);
      // The one in front may be what moved.
      if (current()) model.activate(current().id);
      toast(`Moved to ${to.name}`, 2200, 'move');
    },
  },

  'page.copy': {
    say: ({ ids }) => (ids.length > 1 ? `Copy the addresses of ${ids.length} tabs` : `Copy the address of ${these(ids)}`),
    run: ({ ids }) => copy(ids.map((id) => S.tabs.get(id).url).join('\r\n'), ids.length > 1 ? `${ids.length} addresses copied` : 'Address copied', 'link'),
  },
  'page.back': { say: () => (S.tabs.get(front())?.back ? '' : no('Nothing to go back to')), run: () => send('view.back', { id: front() }) },
  'page.forward': { say: () => (S.tabs.get(front())?.forward ? '' : no('Nothing to go forward to')), run: () => send('view.forward', { id: front() }) },
  'page.reload': {
    say: ({ ids, named }) => named && `Reload ${these(ids)}`,
    run: ({ ids, named }) => {
      for (const id of named ? ids : [front()]) {
        const tab = S.tabs.get(id);
        if (tab?.loaded) send('view.reload', { id });
        // One that was resting only has to be loaded, which going to its own address does.
        else if (tab) model.navigate(id, tab.url);
      }
      const tab = current();
      if (tab) send('view.focus', { id: front() });
    },
  },
  'page.find': { say: ({ words }) => words && `Find ${quoted(words)} on the page`, run: ({ words }) => send('view.find', { id: front(), words }) },
  'page.zoomin': { run: () => send('view.zoom.step', { id: front(), by: 1 }) },
  'page.zoomout': { run: () => send('view.zoom.step', { id: front(), by: -1 }) },
  'page.zoomreset': { run: () => send('view.zoom', { id: front(), factor: 1 }) },
  'page.zoom': {
    say: ({ words }) => (!words ? 'Zoom back to 100%' : within(words, 25, 500) === null ? no('A number from 25 to 500') : `Zoom to ${within(words, 25, 500)}%`),
    run: ({ words }) => send('view.zoom', { id: front(), factor: (within(words, 25, 500) ?? 100) / 100 }),
  },
  'page.glance': {
    say: ({ words }) => (current() ? `Glance at ${quoted(words)}` : no('Open a tab first')),
    run: ({ words }) => lent.goTo(words).then((url) => url && current() && model.openGlance(url, current().id)),
  },
  'page.translate': {
    say: () => (!/^https?:/.test(current()?.url ?? '') ? no('This page can’t be translated') : jobOf(current()) ? 'Show the page as it was' : 'Translate this page'),
    run: () => (jobOf(current()) ? stopTranslating(current()) : translate(current())),
  },
  'page.zap': { say: () => (/^https?:/.test(current()?.url ?? '') ? '' : no('Nothing here to hide')), run: () => zapCurrent() },
  'page.shot': {
    say: ({ words }) => {
      if (!S.tabs.get(front())?.loaded) return no('No page to take a picture of');
      return words && (SHOTS[starting(Object.keys(SHOTS), words)] ?? no('Say part, visible or whole'));
    },
    run: ({ words }) => openShot(words && starting(Object.keys(SHOTS), words)),
  },
  'page.print': { run: () => send('view.print', { id: front() }) },
  'page.devtools': { run: () => send('view.devtools', { id: front() }) },
  'page.source': {
    say: () => (/^(https?|file):/.test(S.tabs.get(front())?.url ?? '') ? '' : no('This page has none to show')),
    run: () => model.newTab(`view-source:${S.tabs.get(front()).url}`, { opener: current()?.id }),
  },

  'space.go': { say: ({ space: to }) => (to.id === S.space ? no(`Already in ${quoted(to.name)}`) : `Go to ${quoted(to.name)}`), run: ({ space: to }) => model.switchSpace(to.id) },
  'space.new': { say: ({ words }) => words && `New workspace called ${quoted(words)}`, run: ({ words }) => model.addSpace(words) },
  'space.rename': {
    say: ({ words }) => (model.shut(space()) ? no('Unlock it first') : `Rename ${quoted(space().name)} to ${quoted(words)}`),
    run: ({ words }) => {
      space().name = words;
      model.changed();
    },
  },
  'space.remove': {
    say: ({ space: gone }) => {
      const held = gone.pinned.length + gone.tabs.length;
      if (model.shut(gone)) return no('Unlock it first');
      return S.spaces.length < 2 ? no('It’s the only workspace') : `Delete ${quoted(gone.name)}${held ? ` and its ${held} ${held > 1 ? 'tabs' : 'tab'}, for good` : ''}`;
    },
    run: ({ space: gone }) => model.removeSpace(gone.id),
  },
  'layout.split': {
    say: ({ ids, named }) => {
      const here = space();
      if (!here?.active) return no('Open a tab first');
      if (named) return model.showing().includes(ids[0]) ? no('That tab is showing already') : `Split with ${these(ids)}`;
      return S.glance || model.splitOf(here.active, here) || model.ordered().length > 1 ? '' : no('There’s no other tab to split with');
    },
    run: ({ ids, named }) => {
      if (!named) press('layout.split');
      else if (!model.split(space().active, ids[0])) toast('Four panes is the most a split holds', 3000, 'split');
    },
  },
  'layout.unsplit': { say: () => (model.splitOf(space()?.active) ? '' : no('Nothing is split')), run: () => model.unsplit() },
  'space.unloadothers': { say: () => (S.spaces.length < 2 ? no('It’s the only workspace') : ''), run: () => unloadRest() },

  'drift.settings': {
    say: ({ words }) => (!words ? '' : sectionOf(words) ? `Settings, ${sectionOf(words)[1]}` : no(`Settings has ${list(Object.values(SECTIONS))}`)),
    run: ({ words }) => lent.openPage('settings', sectionOf(words)?.[0] ?? ''),
  },
  'drift.clear': {
    say: ({ words }) => {
      const asked = clearing(words);
      return !asked ? 'Choose what to clear' : asked.no ? asked : `Clear ${list(asked.kinds.map((kind) => KINDS[kind]))} from ${SINCE[asked.since][1]}`;
    },
    run: async ({ words }) => {
      const asked = clearing(words);
      if (!asked) return lent.openPage('settings', 'privacy');
      const since = SINCE[asked.since][0];
      if (asked.kinds.includes('history')) history.clear(since);
      const done = await ask('data.clear', { kinds: asked.kinds.map((kind) => (kind === 'forms' ? 'autofill' : kind)), since });
      toast(done ? `Cleared ${SINCE[asked.since][1]}` : 'That couldn’t be cleared', done ? 2200 : 3500, done ? 'trash' : 'close');
    },
  },
  'drift.theme': {
    say: ({ words }) => {
      const to = starting(Object.keys(THEMES), words || 'none');
      return !words ? `Change to ${document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark'}` : to ? (THEMES[to] === 'system' ? 'Match Windows' : `Change to ${to}`) : no('dark, light or windows');
    },
    run: ({ words }) => {
      settings({ theme: words ? THEMES[starting(Object.keys(THEMES), words)] : document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark' });
      lent.applyTheme();
    },
  },
  'drift.engine': {
    say: ({ words }) => (engineNamed(words) ? (engineNamed(words).url === S.settings.search ? no(`${engineNamed(words).name} is in use already`) : `Search with ${engineNamed(words).name} from now on`) : no(list(engines().map((engine) => engine.name)))),
    run: ({ words }) => {
      settings({ search: engineNamed(words).url });
      toast(`Searching with ${engineOf(S.settings).name}`, 2200, 'search');
    },
  },
  'drift.vim': {
    say: () => `Turn Vim keys ${S.settings.vimKeys ? 'off' : 'on'}`,
    run: () => {
      settings({ vimKeys: !S.settings.vimKeys });
      toast(`Vim keys ${S.settings.vimKeys ? 'on' : 'off'}`, 2000, 'keys');
    },
  },
  'drift.keys': { run: () => lent.openPage('settings', 'shortcuts') },
  // For a touchpad that isn't doing what it should: what Windows said of it, to pass on.
  'drift.touchpad': { run: async () => copy(await ask('touchpad.said'), 'Copied what the touchpad said') },
  'drift.restart': { run: () => send('restart') },
  'drift.quit': { run: () => send('win.close') },
};

/** Loaded tabs with nothing showing, playing or being fetched. */
const others = () => {
  const showing = new Set(model.showing());
  return [...S.tabs.values()].filter((tab) => tab.loaded && !showing.has(tab.id) && tab.id !== S.glance?.id && !tab.audible && !tab.downloading).map((tab) => tab.id);
};

/** Frees tabs' pages. When the one in front is among them, the workspace is left with none in
 *  front, or it would only load again. */
function unload(ids) {
  for (const id of ids) {
    for (const each of S.spaces) {
      model.pull(each, id);
      if (each.active === id) each.active = null;
    }
    model.unload(id);
  }
}

function besides(id, below) {
  const tabs = model.spaceOf(id).tabs;
  const at = tabs.indexOf(id);
  const going = at < 0 ? [] : tabs.filter((other, index) => other !== id && (!below || index > at));
  return going.length ? `Close ${these(going)} ${below ? 'below' : 'beside'} ${these([id])}` : no(at < 0 ? 'It isn’t in the list of ordinary tabs' : `Nothing ${below ? 'below' : 'beside'} it to close`);
}

const ACTION = new Map(ACTIONS.map((action) => [action.id, action]));
const asked = (more = {}) => ({ ids: current() ? [current().id] : [], count: 1, space: null, words: '', named: false, ...more });

/** Does an action that has no key of its own to be done by. */
lend({
  run(id) {
    const action = ACTION.get(id);
    const entry = DO[id];
    if (!entry) return false;
    if (action.takes?.needs) lent.openBar('new', null, `/${commandsOf(action, S.settings)[0] ?? action.command} `);
    else {
      const what = entry.say?.(asked()) ?? '';
      if (what.no) toast(what.no, 2600, action.icon);
      else entry.run(asked());
    }
    return true;
  },
});

// ---------- What was typed ----------

/** The tabs `t` names: "2", "2-4", "2,5". Null if it isn't written right, `no` for one that isn't there. */
function tabsNamed(text) {
  const listed = model.ordered();
  const ids = [];
  for (const part of text.split(',')) {
    const [, from, to] = /^(\d+)(?:-(\d+))?$/.exec(part) ?? [];
    if (!from) return null;
    const last = Number(to ?? from);
    for (const at of [Number(from), last]) if (!listed[at - 1]) return no(listed.length ? `There’s no tab ${at}: the last is ${listed.length}` : 'There are no tabs');
    ids.push(...listed.slice(Number(from) - 1, last));
  }
  return ids.length ? [...new Set(ids)] : null;
}

function spaceNamed(text) {
  if (/^\d+$/.test(text)) return S.spaces[Number(text) - 1] ?? no(`There’s no workspace ${text}: the last is ${S.spaces.length}`);
  const needle = text.toLowerCase();
  return S.spaces.find((each) => each.name.toLowerCase() === needle) ?? S.spaces.find((each) => each.name.toLowerCase().startsWith(needle)) ?? no(`There’s no workspace called ${quoted(text)}`);
}

/** Reads what follows a command. `open` is what's still to be picked from a list: 't' or 'w'. */
function read(action, text) {
  const takes = action.takes ?? {};
  const found = asked();
  const left = [];
  let open = '';
  const letters = lettersOf(S.settings);
  for (const word of text.split(/\s+/).filter(Boolean)) {
    const [, letter, value] = /^(\p{L})(\d[\d,-]*)?$/u.exec(word) ?? [];
    const bare = /^\d[\d,-]*$/.test(word) && takes.lone;
    const meant = letter && Object.keys(letters).find((each) => letters[each] === letter.toLowerCase());
    const kind = bare || (takes[meant] ? meant : '');
    const number = bare ? word : value;
    if (!kind) left.push(word);
    else if (!number) open = kind;
    else if (kind === 't') {
      const ids = tabsNamed(number);
      if (!ids) return no(`Write tabs as ${letters.t}2, ${letters.t}2-4 or ${letters.t}2,5`);
      if (ids.no) return ids;
      if (ids.length > 1 && !takes.many) return no('One tab at a time');
      found.ids = ids;
      found.named = true;
    } else if (kind === 'c') {
      found.count = Math.min(Number(/^\d+/.exec(number)[0]) || 1, MOST);
    } else {
      found.space = spaceNamed(number);
      if (found.space.no) return found.space;
    }
  }
  const rest = left.join(' ');
  if (takes.words) found.words = rest;
  else if (rest && takes.w && !found.space) {
    found.space = spaceNamed(rest);
    if (found.space.no) return found.space;
  } else if (rest && takes.t) open = 't';
  else if (rest) return no(`${action.name} takes nothing more`);
  if (!open && takes.needs === 'w' && !found.space) open = 'w';
  if (!open && takes.needs === 't' && !found.named) open = 't';
  return { ...found, open, rest };
}

/** The form of what a command takes, as it's shown beside it. */
function form(action) {
  const { t, c, w, words } = action.takes ?? {};
  const letters = lettersOf(S.settings);
  return [words, t && `${letters.t}2`, c && `${letters.c}3`, w && `${letters.w}2`].filter(Boolean).join(', ');
}

/** The name to show for a command: the one being typed, if it's one of its names. */
const word = (action, called) => {
  const names = commandsOf(action, S.settings);
  return `/${names.find((name) => name === called) ?? names.find((name) => name.startsWith(called)) ?? names[0]}`;
};
const row = (action, called, more) => ({ kind: 'command', glyph: action.icon, word: word(action, called), keys: keysOf(action, S.settings).slice(0, 1).map(sayKey)[0] ?? '', ...more });

/** The rows for one command, `called` by one of its names, with what's been typed after it. */
function rowsFor(action, called, text) {
  const letters = lettersOf(S.settings);
  const entry = DO[action.id];
  const takes = action.takes;
  const got = read(action, text);
  const said = (args) => entry?.say?.(args) || action.name;
  if (got.no) return [row(action, called, { title: action.name, sub: got.no, stuck: true })];
  const typed = `${word(action, called)} ${text}`;

  if (got.open === 't') {
    const needle = takes.words ? '' : got.rest.toLowerCase();
    const rows = model.ordered().map((id, at) => [S.tabs.get(id), at + 1])
      .filter(([tab]) => tab && (!needle || titleOf(tab).toLowerCase().includes(needle) || tab.url.toLowerCase().includes(needle)))
      .map(([tab, at]) => ({ kind: 'command', icon: tab.icon, glyph: 'tab', title: titleOf(tab), sub: host(tab.url), word: `${letters.t}${at}`, args: { ...got, ids: [tab.id], named: true } }));
    return rows.length ? rows.map(({ args, ...each }) => done(action, each, args)) : [row(action, called, { title: action.name, sub: `No tab matches ${quoted(got.rest)}`, stuck: true })];
  }
  if (got.open === 'w') {
    return S.spaces.map((each, at) => done(action, { kind: 'command', glyph: 'grid', title: each.name, sub: '', word: `${letters.w}${at + 1}` }, { ...got, space: each }));
  }
  if (takes?.t && !got.ids.length) return [row(action, called, { title: action.name, sub: 'No tab is open', stuck: true })];
  if (takes?.needs === 'words' && !got.words) return [row(action, called, { title: action.name, sub: takes.words, stuck: true })];
  const what = said(got);
  const first = row(action, called, what.no ? { title: action.name, sub: what.no, stuck: true } : { title: what, sub: text ? '' : form(action), run: () => start(action, got) });
  return [{ ...first, typed }];
}

/** A row picked from a list of tabs or workspaces, ready to run, or saying why it can't. */
function done(action, each, args) {
  const what = DO[action.id]?.say?.(args) ?? '';
  return what.no ? { ...each, sub: what.no, stuck: true } : { ...each, run: () => start(action, args) };
}

function start(action, args) {
  if (DO[action.id]) DO[action.id].run(args);
  else press(action.id);
}

/** What a private window has none of: workspaces, extensions, and a second private window. */
const APART = /^(space\.|tab\.move$|drift\.(private|extensions|restart)$)/;

/** The rows for what's been typed, or null when it isn't a command. A row has `run`, or `put`
 *  for what it leaves to be typed after, or is `stuck`. */
export function commandRows(typed) {
  const match = /^\/(\S*)(\s+)?(.*)$/s.exec(typed);
  if (!match) return null;
  const [, name, gap, text] = match;
  const called = name.toLowerCase();
  const having = ACTIONS.filter((action) => commandsOf(action, S.settings).length && !(S.private && APART.test(action.id)));
  const exact = having.find((action) => commandsOf(action, S.settings).includes(called));
  if (gap) return exact ? rowsFor(exact, called, text) : null;

  const rank = (action) => {
    const names = `${action.name} ${action.also ?? ''}`.toLowerCase().split(/[\s,]+/);
    if (action === exact) return 0;
    if (commandsOf(action, S.settings).some((name) => name.startsWith(called))) return 1;
    return names[0].startsWith(called) ? 2 : names.some((each) => each.startsWith(called)) ? 3 : 9;
  };
  const rows = having.map((action) => [rank(action), action]).filter(([at]) => at < 9).sort(([a], [b]) => a - b).map(([, action]) => {
    const needs = action.takes?.needs;
    if (action === exact && !needs) return rowsFor(action, called, '')[0];
    return row(action, called, { title: action.name, sub: form(action), ...(needs ? { put: `${word(action, called)} ` } : { run: () => start(action, asked()), ...stuckNow(action) }) });
  });
  return rows.length ? rows : null;
}

/** Why a command can't be run as it stands. It's still listed, so it can be found. */
function stuckNow(action) {
  const what = (action.takes?.t && !current() && no('No tab is open')) || DO[action.id]?.say?.(asked()) || '';
  return what.no ? { sub: what.no, stuck: true, run: undefined } : {};
}
