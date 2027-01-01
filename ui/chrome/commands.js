// Commands: what's typed in the address bar after a `/`. The list of them is shared/actions.js.
// Here is what each does with what follows it, and the rows the address bar shows.

import * as model from './model.js';
import { S, current, space, titleOf, host, isPinned, isEssential } from './model.js';
import { send, ask } from './host.js';
import { toast, copy } from './view.js';
import * as history from './history.js';
import { forgetStills } from './stills.js';
import { press, lend } from './keys.js';
import { ACTIONS, commandsOf, keysOf, lettersOf, sayKey, badCommand } from '../shared/actions.js';
import { ENGINES, engineOf, bangAddress } from '../shared/engines.js';
import { slip } from '../shared/slip.js';
import { note, weight, likely } from './used.js';
import { siteOf } from './search.js';
import { picked } from './select.js';
import { unloadRest } from './spaces.js';
import { jobOf, start as translate, stop as stopTranslating } from './translate.js';
import { zapCurrent } from './boost.js';
import { openShot } from './shot.js';
import { fillIn } from './pass.js';
import { linux, system } from '../shared/platform.js';

const MOST = 20;

const quoted = (text) => `“${text.length > 34 ? `${text.slice(0, 33).trimEnd()}…` : text}”`;
const times = (count) => (count > 1 ? ` ${count} times` : '');
/** Tabs as a sentence has them: “Docs”, “Docs” and “Mail”, or 3 tabs. */
const these = (ids) => (ids.length < 3 ? ids.map((id) => quoted(titleOf(S.tabs.get(id)))).join(' and ') : `${ids.length} tabs`);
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
const THEMES = { dark: 'dark', light: 'light', ...(linux ? {} : { windows: 'system' }), system: 'system' };
const engines = () => [...ENGINES, ...(S.settings.bangs ?? []).filter((bang) => bang.url.includes('%s'))];
const engineNamed = (words) => engines().find((engine) => engine.name.toLowerCase().startsWith(words.toLowerCase()));
/** A number within bounds, or null: "40", "40%". */
const within = (words, least, most) => {
  const value = /^(\d+)%?$/.exec(words)?.[1];
  return value !== undefined && Number(value) >= least && Number(value) <= most ? Number(value) : null;
};

// ---------- What each does ----------

/** What a site's search calls the words looked for, in its address. */
const ASKED = ['q', 'query', 'search_query', 'search', 'keywords', 'keyword', 'k', '_nkw', 'term', 'searchterm', 'text', 'find', 'wd', 's', 'p'];
/** Parts of a search's address that are about that one search, and no use to the next. */
const PASSING = /^(utm_.*|page|start|offset|ei|ved|sca_.*|sxsrf|gs_.*|sclient|oq|aqs|sei|rlz|iflsig|biw|bih|source|sourceid|ref|crid|sprefix|qid|_ga)$/i;

/** The address a site's search has, worked out from a page of its results, or '' if this isn't one. */
function searchOf(url) {
  const at = URL.parse(url);
  if (!at || !/^https?:$/.test(at.protocol)) return '';
  const keys = [...at.searchParams.keys()];
  const key = ASKED.map((name) => keys.find((each) => each.toLowerCase() === name)).find((each) => each && at.searchParams.get(each));
  if (key) {
    const parts = [...at.searchParams].filter(([each]) => each === key || !PASSING.test(each)).map(([each, value]) => `${encodeURIComponent(each)}=${each === key ? '%s' : encodeURIComponent(value)}`);
    return `${at.origin}${at.pathname.replaceAll('%s', '')}?${parts.join('&')}`;
  }
  const path = /^(.*\/search\/)([^/]+)(.*)$/.exec(at.pathname);
  return path ? `${at.origin}${path[1]}%s${path[3]}` : '';
}

/** What `/bang jira`, `/bang jira example.com/?q=%s` or `/bang hub !gh` asks for. */
function banging(words) {
  const [first, to = '', ...rest] = words.split(/\s+/);
  const key = first.replace(/^!/, '').toLowerCase();
  if (!key || rest.length) return no('One word for the bang, then an address if it isn’t this site');
  if (/^!./.test(to)) return { key, same: to.slice(1) };
  const page = S.tabs.get(front())?.url ?? '';
  if (!to && !/^https?:/.test(page)) return no('Then the address, with %s where your words go');
  const url = to ? bangAddress(to) : searchOf(page) || page;
  return url ? { key, url } : no('That isn’t an address');
}

/** What `/name dp dup` asks for. Either way round will do. */
function naming(words) {
  const parts = words.toLowerCase().split(/\s+/).map((each) => each.replace(/^\//, ''));
  const known = (name) => ACTIONS.find((action) => commandsOf(action, S.settings).includes(name));
  const at = known(parts[0]) ? 0 : known(parts[1]) ? 1 : -1;
  if (at < 0) return no(parts.length > 1 ? 'Neither of those is a command' : `There’s no /${parts[0]}`);
  const action = known(parts[at]);
  const name = parts[1 - at];
  if (!name) return no(`Then a new name for ${quoted(action.name)}`);
  if (parts.length > 2) return no('One name at a time');
  if (known(name)) return no(`/${name} is ${quoted(known(name).name)} already`);
  return badCommand(name) ? no(badCommand(name)) : { action, name };
}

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
 * An action with no entry here is done by its key. `pick` gives what may be typed for its words,
 * to choose from, given what has been so far.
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
        for (let at = 0; at < count; at++) copies.push(model.newTab(tab.url, { opener: model.keeps(id) ? null : id, behind: true, had: model.marked(id) }));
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
    say: ({ ids }) => (!ids.some((id) => model.there(S.tabs.get(id))) ? no('There’s no page here yet') : ids.length > 1 ? `Copy the addresses of ${ids.length} tabs` : `Copy the address of ${these(ids)}`),
    run: ({ ids }) => copy(ids.map((id) => model.there(S.tabs.get(id))).filter(Boolean).join('\r\n'), ids.length > 1 ? `${ids.length} addresses copied` : 'Address copied', 'link'),
  },
  'page.back': { say: () => (S.tabs.get(front())?.back ? '' : no('Nothing to go back to')), run: () => send('view.back', { id: front() }) },
  'page.forward': { say: () => (S.tabs.get(front())?.forward ? '' : no('Nothing to go forward to')), run: () => send('view.forward', { id: front() }) },
  'page.reload': {
    say: ({ ids, named }) => named && `Reload ${these(ids)}`,
    run: ({ ids, named }) => {
      for (const id of named ? ids : [front()]) {
        const tab = S.tabs.get(id);
        if (tab?.loaded) send('view.reload', { id });
        // One that was resting only has to be loaded.
        else if (tab) model.wake(id);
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
  'page.fill': { say: () => (/^https?:/.test(S.tabs.get(front())?.url ?? '') ? '' : no('Nothing here to sign in to')), run: () => fillIn() },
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
    say: ({ words }) => (!words ? '' : sectionOf(words) ? `Settings, ${sectionOf(words)[1]}` : no(`There’s no section called ${quoted(words)}`)),
    pick: (words) => Object.entries(SECTIONS).filter(([id, name]) => id.startsWith(words) || name.toLowerCase().includes(words)).map(([, name]) => name),
    run: ({ words }) => lent.openPage('settings', sectionOf(words)?.[0] ?? ''),
  },
  'drift.clear': {
    pick: (words) => {
      const parts = words.split(/\s+/).filter(Boolean);
      const half = parts.pop() ?? '';
      const before = parts.length ? `${parts.join(' ')} ` : '';
      const kinds = Object.keys(KINDS).filter((kind) => kind.startsWith(half) && !parts.includes(kind)).map((kind) => `${before}${kind}`);
      // Once it's been said what, from when is still to be chosen.
      const asked = clearing(words);
      return asked?.kinds ? [...kinds, ...Object.keys(SINCE).filter((since) => since !== asked.since).map((since) => `${asked.kinds.join(' ')} ${since}`)] : kinds;
    },
    say: ({ words }) => {
      const asked = clearing(words);
      return !asked ? 'Choose what to clear' : asked.no ? asked : `Clear ${list(asked.kinds.map((kind) => KINDS[kind]))} from ${SINCE[asked.since][1]}`;
    },
    run: async ({ words }) => {
      const asked = clearing(words);
      if (!asked) return lent.openPage('settings', 'privacy');
      const since = SINCE[asked.since][0];
      if (asked.kinds.includes('history')) {
        history.clear(since);
        forgetStills();
      }
      const done = await ask('data.clear', { kinds: asked.kinds.map((kind) => (kind === 'forms' ? 'autofill' : kind)), since });
      toast(done ? `Cleared ${SINCE[asked.since][1]}` : 'That couldn’t be cleared', done ? 2200 : 3500, done ? 'trash' : 'close');
    },
  },
  'drift.theme': {
    pick: (words) => ['dark', 'light', 'windows'].filter((each) => each.startsWith(words) && THEMES[each] !== S.settings.theme),
    say: ({ words }) => {
      const to = starting(Object.keys(THEMES), words || 'none');
      return !words ? `Change to ${document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark'}` : to ? (THEMES[to] === 'system' ? `Match ${system}` : `Change to ${to}`) : no(`dark, light or ${linux ? 'system' : 'windows'}`);
    },
    run: ({ words }) => {
      settings({ theme: words ? THEMES[starting(Object.keys(THEMES), words)] : document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark' });
      lent.applyTheme();
    },
  },
  'drift.bang': {
    say: ({ words }) => {
      const asked = banging(words);
      if (asked.no) return asked;
      const had = (S.settings.bangs ?? []).some((bang) => bang.key === asked.key);
      if (asked.same) return had ? `Change !${asked.key} to do what !${asked.same} does` : `Make !${asked.key} the same as !${asked.same}`;
      return `${had ? 'Change' : 'Make'} !${asked.key} ${had ? 'to ' : ''}${asked.url.includes('%s') ? 'search' : 'open'} ${host(asked.url.replaceAll('%s', 'x')).replace(/^www\./, '') || asked.url}`;
    },
    // A page that isn't a search still makes a bang, so it's said how to get one that searches.
    note: ({ words }) => {
      const { url, key } = banging(words);
      return url && !url.includes('%s') ? 'For one that searches, search the site first' : key ? `Then !${key} and what to look for` : '';
    },
    run: async ({ words }) => {
      const asked = banging(words);
      const site = asked.same ? await siteOf(asked.same) : null;
      if (asked.same && !site) return toast(`There’s no !${asked.same}`, 3000, 'search');
      const url = site?.url ?? asked.url;
      const before = await siteOf(asked.key);
      const bangs = S.settings.bangs ?? [];
      const at = bangs.findIndex((bang) => bang.key === asked.key);
      const made = { key: asked.key, name: site?.name ?? (host(url.replaceAll('%s', 'x')).replace(/^www\./, '') || asked.key), url };
      const change = { bangs: at < 0 ? [...bangs, made] : bangs.map((bang, index) => (index === at ? made : bang)) };
      // The engine in use goes on being this one, unless it can't look for anything any more.
      if (at >= 0 && S.settings.search === bangs[at].url) change.search = url.includes('%s') && !url.startsWith('?') ? url : ENGINES[0].url;
      settings(change);
      toast(`!${made.key} ${url.includes('%s') ? 'searches' : 'opens'} ${made.name}${before && before.name !== made.name ? `, not ${before.name}` : ''}`, 3000, 'search');
    },
  },
  'drift.name': {
    say: ({ words }) => {
      const asked = naming(words);
      return asked.no ? asked : `Let /${asked.name} do ${quoted(asked.action.name)} too`;
    },
    run: ({ words }) => {
      const { action, name } = naming(words);
      settings({ commands: { ...S.settings.commands, [action.id]: [...commandsOf(action, S.settings), name] } });
      toast(`/${name} is ${quoted(action.name)}`, 2600, action.icon);
    },
  },
  'drift.engine': {
    pick: (words) => engines().filter((engine) => engine.url !== S.settings.search && engine.name.toLowerCase().includes(words)).map((engine) => engine.name),
    say: ({ words }) => (engineNamed(words) ? (engineNamed(words).url === S.settings.search ? no(`${engineNamed(words).name} is in use already`) : `Search with ${engineNamed(words).name} from now on`) : no(`There’s no engine called ${quoted(words)}`)),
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
  // The same for an Outlook account whose card or folder isn't working. No mail is in it.
  'drift.outlook': { run: async () => copy(await ask('outlook.said'), 'Copied what Outlook said') },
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
  // With several tabs selected in the sidebar, it's all of them, as it is for the keys.
  const chosen = takes.many ? picked() : [];
  const found = asked(chosen.length ? { ids: chosen, named: true } : {});
  let pointed = false;
  const kept = [];
  const left = [];
  let open = '';
  const letters = lettersOf(S.settings);
  // "tab 2" in full is as good as t2.
  const short = takes.t ? text.replace(/(^|\s)tabs?\s+(?=\d)/gi, `$1${letters.t}`) : text;
  for (const word of short.split(/\s+/).filter(Boolean)) {
    const [, letter, value] = /^(\p{L})(\d[\d,-]*)?$/u.exec(word) ?? [];
    const bare = /^\d[\d,-]*$/.test(word) && takes.lone;
    const meant = letter && Object.keys(letters).find((each) => letters[each] === letter.toLowerCase());
    const kind = bare || (takes[meant] ? meant : '');
    const number = bare ? word : value;
    if (!kind) left.push(word);
    else if (!number) open = kind;
    else if (kept.push(word) && kind === 't') {
      const ids = tabsNamed(number);
      if (!ids) return no(`Write tabs as ${letters.t}2, ${letters.t}2-4 or ${letters.t}2,5`);
      if (ids.no) return ids;
      // Named one after another, they all count: "/x 2 5".
      found.ids = pointed ? [...new Set([...found.ids, ...ids])] : ids;
      if (found.ids.length > 1 && !takes.many) return no('One tab at a time');
      found.named = pointed = true;
    } else if (kind === 'c') {
      found.count = Math.min(Number(/^\d+/.exec(number)[0]) || 1, MOST);
      found.capped = Number(/^\d+/.exec(number)[0]) > MOST;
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
  return { ...found, open, rest, kept };
}

/** What a command takes, in full, for when it's the one being typed. */
function spelled(action) {
  const { t, c, w, words } = action.takes ?? {};
  const letters = lettersOf(S.settings);
  return [words, t && `${letters.t}2 for tab 2`, c && `${letters.c}3 for 3 times`, w && `${letters.w}2 for workspace 2`].filter(Boolean).join(', ');
}

/** The form of what a command takes, as it's shown beside it in a list. */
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
const row = (action, called, more) => ({ kind: 'command', glyph: action.icon, word: word(action, called), keys: keysOf(action, S.settings).slice(0, 1).map((key) => sayKey(key, action))[0] ?? '', ...more });

/** The rows for one command, `called` by one of its names, with what's been typed after it. */
function rowsFor(action, called, text) {
  const letters = lettersOf(S.settings);
  const entry = DO[action.id];
  const takes = action.takes;
  const got = read(action, text);
  const said = (args) => entry?.say?.(args) || action.name;
  if (got.no) return [row(action, called, { title: action.name, sub: got.no, stuck: true })];
  /** The whole line, with `last` as the argument still being typed. */
  const line = (last) => `${[word(action, called), ...got.kept, last].join(' ')} `;

  if (got.open === 't') {
    const needle = takes.words ? '' : got.rest.toLowerCase();
    const rows = model.ordered().map((id, at) => [S.tabs.get(id), at + 1])
      .filter(([tab]) => tab && (!needle || titleOf(tab).toLowerCase().includes(needle) || tab.url.toLowerCase().includes(needle)))
      .map(([tab, at]) => ({ kind: 'command', icon: tab.icon, glyph: 'tab', title: titleOf(tab), sub: host(model.there(tab)), keys: action.name, word: `${letters.t}${at}`, fill: line(`${letters.t}${at}`), args: { ...got, ids: [tab.id], named: true } }));
    return rows.length ? rows.map(({ args, ...each }) => done(action, each, args)) : [row(action, called, { title: action.name, sub: `No tab matches ${quoted(got.rest)}`, stuck: true })];
  }
  if (got.open === 'w') {
    return S.spaces.map((each, at) => done(action, { kind: 'command', glyph: 'grid', title: each.name, sub: '', keys: action.name, word: `${letters.w}${at + 1}`, fill: line(`${letters.w}${at + 1}`) }, { ...got, space: each }));
  }
  if (takes?.t && !got.ids.length) return [row(action, called, { title: action.name, sub: 'No tab is open', stuck: true })];
  const what = takes?.needs === 'words' && !got.words ? no(takes.words) : said(got);
  const first = row(action, called, what.no ? { title: action.name, sub: what.no, stuck: true } : { title: what, sub: text ? (got.capped ? `${MOST} is the most` : entry?.note?.(got) ?? '') : spelled(action), run: () => start(action, got) });
  // What may be typed for the words, to pick from. All of it, when what's been typed is none of it.
  const offers = (words) => (entry?.pick?.(words) ?? []).map((each) => [each, entry.say({ ...got, words: each })]).filter(([, says]) => says && !says.no && says !== what)
    .map(([each, says]) => ({ kind: 'command', glyph: action.icon, title: says, sub: '', fill: line(each), run: () => start(action, { ...got, words: each }) }));
  const near = offers(got.words.toLowerCase());
  if (near.length) return got.words && what.no ? near : what.no && !got.words ? near : [first, ...near];
  return [first, ...(got.words && what.no ? offers('') : [])];
}

/** A row picked from a list of tabs or workspaces, ready to run, or saying why it can't. */
function done(action, each, args) {
  const what = DO[action.id]?.say?.(args) ?? '';
  return what.no ? { ...each, sub: what.no, stuck: true } : { ...each, run: () => start(action, args) };
}

function start(action, args) {
  note(`c:${action.id}`);
  if (DO[action.id]) DO[action.id].run(args);
  else press(action.id);
}

/** What a private window has none of: workspaces, extensions, and a second private window. */
const APART = /^(space\.|tab\.move$|drift\.(private|extensions|restart|bang)$)/;

/** Everything that has a name to be typed. */
const having = () => ACTIONS.filter((action) => commandsOf(action, S.settings).length && !(S.private && APART.test(action.id)));
const describing = (action) => `${action.name} ${action.also ?? ''}`.toLowerCase().split(/[\s,]+/);

/** The same, with what it's done to: "mute tab" finds "Mute or unmute". */
const describingAll = (action) => [...describing(action), action.group === 'Tabs' ? 'tab' : action.group === 'Pages' ? 'page' : ''];

/** The command called something. A name the owner gave it comes before one Drift did. */
function commandCalled(name, from) {
  const named = from.filter((action) => commandsOf(action, S.settings).includes(name));
  return named.find((action) => action.command !== name) ?? named[0];
}

/** A command in a list: ready to run, or to have more typed after it. */
function listed(action, called) {
  const fill = `${word(action, called)} `;
  return row(action, called, { title: action.name, sub: form(action), fill, ...(action.takes?.needs ? { put: fill } : { run: () => start(action, read(action, '')), ...stuckNow(action) }) });
}

/** Every command there is, the ones used lately first. */
function everything(from) {
  const recent = likely('c:', 5).map((id) => from.find((action) => action.id === id)).filter(Boolean);
  const rest = from.filter((action) => !recent.includes(action));
  const parts = [['Recent', recent], ...[...new Set(rest.map((action) => action.group))].map((group) => [group, rest.filter((action) => action.group === group)])];
  return parts.flatMap(([head, actions]) => actions.map((action, at) => ({ ...listed(action, ''), head: at ? '' : head })));
}

/** Commands whose name has all of some words, or the start of them. */
const wordy = (words, from) => from.filter((action) => words.every((each) => describingAll(action).some((known) => known.startsWith(each))));

/** The rows for what's been typed, or null when it isn't a command. A row has `run`, or `put`
 *  for what it leaves to be typed after, or is `stuck`. `fill` is what Tab writes. */
export function commandRows(typed) {
  const match = /^\/\s*([^\s/]*)(\s+)?(.*)$/s.exec(typed);
  // With a second slash it's a path.
  if (!match || match[3].startsWith('/') || /^\/\S*\//.test(typed)) return null;
  const [, name, gap, text] = match;
  const called = name.toLowerCase();
  const from = having();
  if (!called) return everything(from);
  const exact = commandCalled(called, from);
  if (gap && exact) return rowsFor(exact, called, text);

  // By its full name, with what it takes after that: `/duplicate tab`, `/close 2`.
  const words = `${called} ${text.toLowerCase()}`.trim().split(/\s+/);
  if (words.length > 1) {
    const some = wordy(words, from);
    if (some.length) return some.map((action) => listed(action, ''));
    for (let at = words.length - 1; at; at--) {
      const [first] = from.filter((action) => action.takes && words.slice(0, at).every((each) => describingAll(action).includes(each)));
      if (first) return rowsFor(first, '', text.trim().split(/\s+/).slice(at - 1).join(' '));
    }
    return lost(called, text, typed, from);
  }

  const rank = (action) => {
    if (action === exact) return 0;
    if (commandsOf(action, S.settings).some((each) => each.startsWith(called))) return 1;
    const said = describing(action);
    return said[0].startsWith(called) ? 2 : said.some((each) => each.startsWith(called)) ? 3 : 9;
  };
  const rows = from.map((action) => [rank(action), weight(`c:${action.id}`), action]).filter(([at]) => at < 9).sort(([a, x], [b, y]) => a - b || y - x)
    .flatMap(([, , action]) => (action !== exact || action.takes?.needs ? [listed(action, called)] : rowsFor(action, called, '').map((each, at) => ({ fill: at ? '' : `${word(action, called)} `, ...each }))));
  return rows.length ? rows : lost(called, text, typed, from);
}

/** For a command there isn't: the ones it may have been meant as, written out for Enter to be
 *  pressed again and not done outright, and then a search for it. */
function lost(called, text, typed, from) {
  const near = called.length < 2 ? [] : from.map((action) => {
    const swapped = (each) => each.length === called.length && [...each].sort().join('') === [...called].sort().join('');
    const name = commandsOf(action, S.settings).find((each) => (called.length > 2 ? slip(each, called) : swapped(each)));
    return name || (called.length > 3 && describing(action).some((each) => each.length > 3 && slip(each, called))) ? [action, name ?? commandsOf(action, S.settings)[0]] : null;
  }).filter(Boolean).slice(0, 4);
  return [
    ...near.map(([action, name]) => ({ ...row(action, name, { title: action.name, sub: `There’s no /${called}. Did you mean /${name}?` }), put: `/${name} ${text}`, fill: `/${name} ${text}` })),
    { kind: 'search', title: typed.trim(), sub: `Search ${engineOf(S.settings).name}${near.length ? '' : `. There’s no command called /${called}`}`, url: model.toAddress(typed) },
  ];
}

/** Up to two commands that words typed without a `/` name outright, such as "mute tab" or
 *  "downloads". Only ones that can be done now. */
export function actionRows(typed) {
  const words = typed.toLowerCase().split(/\s+/);
  const from = having();
  let some = [];
  if (words.length > 1) some = words.length < 6 && words.every((each) => each.length > 1) && words.some((each) => each.length > 3) ? from.filter((action) => words.every((each) => describingAll(action).includes(each))) : [];
  else if (typed.length > 4) some = from.filter((action) => commandsOf(action, S.settings).includes(words[0]) || describing(action)[0] === words[0] || (action.also ?? '').split(' ').includes(words[0]));
  return some.map((action) => listed(action, '')).filter((each) => !each.stuck).slice(0, 2);
}

export const openSettings = (part) => lent.openPage('settings', part);

/** Why a command can't be run as it stands. It's still listed, so it can be found. */
function stuckNow(action) {
  const what = (action.takes?.t && !current() && no('No tab is open')) || DO[action.id]?.say?.(read(action, '')) || '';
  return what.no ? { sub: what.no, stuck: true, run: undefined } : {};
}
