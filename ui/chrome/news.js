// Word of news: a dot on a pinned tab or an essential when its source has something new, and for
// whoever asks for it, a toast in Drift or a notification from Windows.
//
// New is what has come since Drift last asked, not what's unread: an inbox with ninety unread
// letters has no dot until the ninety-first comes. Looking at the tab's card, or going to the
// tab, takes the dot away. Nothing here is written to disk, so what was there when Drift started
// isn't news either. An event is told of once, shortly before it starts.
//
// The lists are asked for as often as live folders are (Settings, Live), and only while Drift is
// in sight. If Windows is to tell of news, Drift goes on asking while it's out of sight.

import { S, current, keeps, veiled, shut, watch, changed, activate } from './model.js';
import { toast, tells } from './view.js';
import { send, on } from './host.js';
import { SOURCES, choices, isOn, isSetUp, isDiary, standsFor, list, refresh, onNews, until } from './live.js';

const MINUTE = 60_000;
/** How often a list is asked for, in minutes, unless the settings say. */
const EVERY = 15;
/** Starting up has enough to do: the first look waits. */
const FIRST = 20_000;
/** How long before it starts an event is told of. */
const AHEAD = 10 * MINUTE;
/** How many entries a list remembers having had. */
const MEMORY = 500;

const started = Date.now();
const keyOf = (source, scope) => `${source}|${scope}`;

/** What's known of each list: `had` is every entry it has held, `fresh` the ones nobody has
 *  looked at yet. */
const lists = new Map();
const about = (key) => lists.get(key) ?? lists.set(key, { primed: false, had: new Set(), fresh: new Set() }).get(key);

const dots = () => choices().dot !== false;
const toasts = () => choices().toast === true;
const notes = () => choices().notify === true;

/** The lists there's somebody to tell about: a pinned tab's or an essential's, and with toasts or
 *  notifications on, a live folder's. By key: { source, scope, tab, folder }. A locked workspace
 *  keeps its news to itself. */
function watched() {
  const found = new Map();
  if (S.private) return found;
  const add = (source, scope, more) => {
    if (!isOn(source) || !isSetUp(source)) return;
    const key = keyOf(source, scope);
    found.set(key, { source, scope, ...found.get(key), ...more });
  };
  if (toasts() || notes()) {
    for (const folder of S.liveFolders) {
      if (!shut(S.spaces.find((each) => each.id === folder.space))) add(folder.source, folder.scope, { folder });
    }
  }
  if (dots() || toasts() || notes()) {
    for (const id of [...S.spaces.flatMap((each) => each.pinned), ...S.essentials]) {
      const tab = S.tabs.get(id);
      const stands = tab && !veiled(id) && standsFor(tab);
      if (stands) add(stands.source, stands.scope, { tab });
    }
  }
  return found;
}

/** Whether somebody is looking at a list's own page right now. */
function inFront(source, scope) {
  if (document.hidden || !S.window.active) return false;
  const stands = current() && standsFor(current());
  return !!stands && stands.source === source && stands.scope === scope;
}

/** Somebody has looked at a list: what was new in it no longer is. */
export function saw(source, scope) {
  const state = lists.get(keyOf(source, scope));
  if (!state?.fresh.size) return;
  state.fresh.clear();
  send('news.seen', { key: keyOf(source, scope) });
  changed();
}

const brief = (text, most = 90) => (text.length > most ? `${text.slice(0, most - 1).trimEnd()}\u2026` : text);

/** What to call a list, and what to say has come. */
function words(who, news, letters, events) {
  const { source, scope } = who;
  const name = source === 'feeds' || (source === 'github' && scope !== 'me') ? news.title || SOURCES[source].name : SOURCES[source].name;
  const lines = [
    ...events.map((event) => `${event.title} ${until(event.start, event.end ?? event.start).replace(/^[IN]/, (letter) => letter.toLowerCase())}`),
    ...(letters.length === 1 ? [letters[0].from ? `${letters[0].from}: ${letters[0].title}` : letters[0].title] : []),
    ...(letters.length > 1 ? [`${letters.length} new${source === 'gmail' || source === 'outlook' ? ' letters' : ''}`] : []),
  ];
  // One letter says who it's from, which is name enough.
  return { name, lines: lines.map((line) => brief(String(line ?? ''))), named: !events.length && letters.length === 1 && !!letters[0].from };
}

/** Looks at what a list holds now, and tells of what it didn't hold before. */
function take(who) {
  const { source, scope } = who;
  const news = list(source, scope);
  if (news.loading || news.error || !news.at) return;
  const state = about(keyOf(source, scope));
  const diary = isDiary(source, scope);
  const now = Date.now();
  const soon = [...(news.events ?? []), ...(diary ? news.entries ?? [] : [])].filter((event) => !event.allDay && event.start - now <= AHEAD && (event.end ?? event.start) > now);
  const held = diary ? [] : news.entries ?? [];
  // What was there the first time isn't news. An event about to start is, whenever it's found.
  const letters = state.primed ? held.filter((entry) => !state.had.has(entry.id)) : [];
  const events = soon.filter((event) => !state.had.has(`event ${event.id}`));
  state.primed = true;
  for (const id of [...held.map((entry) => entry.id), ...events.map((event) => `event ${event.id}`)]) state.had.add(id);
  if (state.had.size > MEMORY * 2) state.had = new Set([...state.had].slice(-MEMORY));
  // An event that's over, or a letter that's gone, isn't waiting to be looked at.
  const there = new Set([...held.map((entry) => entry.id), ...soon.map((event) => `event ${event.id}`)]);
  const before = state.fresh.size;
  for (const id of state.fresh) if (!there.has(id)) state.fresh.delete(id);
  const arrived = [...letters.map((entry) => entry.id), ...events.map((event) => `event ${event.id}`)];
  if (arrived.length && !inFront(source, scope)) {
    for (const id of arrived) state.fresh.add(id);
    tell(who, words(who, news, letters, events));
  }
  if (state.fresh.size !== before) changed();
}

/** Says that something has come: in Drift if it's in front, and through Windows if it isn't. */
function tell(who, { name, lines, named }) {
  if (!lines.length) return;
  const seen = !document.hidden && S.window.active;
  if (seen && toasts()) toast(brief(`${named ? '' : `${name}: `}${lines[0]}${lines.length > 1 ? `, and ${lines.length - 1} more` : ''}`), 5200, SOURCES[who.source].icon);
  else if (!seen && notes()) send('news.notify', { key: keyOf(who.source, who.scope), title: name, body: lines.slice(0, 3).join('\n') });
}

// ---------- Looking ----------

let timer = 0;

/** Asks for what's due, tells of what has come, and sets the timer for what's due next: a list
 *  to ask for again, or an event coming close. */
function look() {
  clearTimeout(timer);
  if (!S.ready) return;
  if (document.hidden && !notes()) return;
  const now = Date.now();
  if (now - started < FIRST) return void (timer = setTimeout(look, FIRST - (now - started)));
  const every = (Number(choices().every) || EVERY) * MINUTE;
  let next = Infinity;
  for (const who of watched().values()) {
    const news = list(who.source, who.scope);
    if (!news.loading && now - news.tried >= every) refresh(who.source, who.scope, 0, 'timer');
    else take(who);
    next = Math.min(next, news.tried + every);
    for (const event of [...(news.events ?? []), ...(isDiary(who.source, who.scope) ? news.entries ?? [] : [])]) {
      if (event.start - AHEAD > now) next = Math.min(next, event.start - AHEAD + 1_000);
    }
  }
  if (next < Infinity) timer = setTimeout(look, Math.max(1_000, next - Date.now()));
}
document.addEventListener('visibilitychange', look);

onNews((source, scope) => {
  if (source === null) {
    for (const key of [...lists.keys()]) if (!isOn(key.split('|')[0])) lists.delete(key);
    return look();
  }
  const who = watched().get(keyOf(source, scope));
  if (who) take(who);
});

// Which lists are watched changes with the tabs that are pinned and the settings. And a tab
// that's gone to has been looked at.
let was = '';
watch(() => {
  const now = S.ready ? `${[...watched().keys()].join(' ')} ${dots()} ${toasts()} ${notes()} ${choices().every}` : '';
  if (now !== was) {
    was = now;
    look();
  }
  const stands = current() && keeps(current().id) && standsFor(current());
  if (stands && inFront(stands.source, stands.scope)) saw(stands.source, stands.scope);
});

/** Whether a tab has the dot. */
tells.news = (tab) => {
  if (!dots() || !keeps(tab.id)) return false;
  const stands = standsFor(tab);
  return !!stands && isOn(stands.source) && !!lists.get(keyOf(stands.source, stands.scope))?.fresh.size;
};

// A notification from Windows was clicked: its tab comes to the front.
on('news.open', ({ key }) => {
  const who = watched().get(key);
  if (who?.tab) activate(who.tab.id);
  if (who) saw(who.source, who.scope);
});
