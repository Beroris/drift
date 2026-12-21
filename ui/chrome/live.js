// What's new on a service, for the cards a pinned tab shows (card.js) and the folders that fill
// themselves (livefolders.js). Both ask here, and here the host is asked: see live.rs.
//
// Nothing is asked of a source that isn't turned on, and nothing that comes back is written to
// disk. How each service is read is in sources.js, which is only loaded once one is asked.

import { ask, send } from './host.js';
import { S, host, saveSettings, changed, watch } from './model.js';

/** Parts of github.com's addresses that aren't somebody's name. */
const NOT_OWNERS = /^(?:pulls|issues|notifications|dashboard|settings|orgs|organizations|marketplace|features|topics|explore|trending|collections|sponsors|login|join|search|stars|codespaces|new|about|apps|enterprise|discussions|copilot|projects|users|account)$/i;

/** Outlook's addresses: the one for personal accounts, with the number of the account in it, and
 *  the ones for work and school. */
const OUTLOOK = /^https:\/\/outlook\.(?:(live)\.com|office\.com|office365\.com|cloud\.microsoft)(?:\/(mail|calendar|owa)(?:\/(\d{1,2}))?(?=[/?#]|$)|\/?(?=[?#]|$))/;
/** Whether a list is a calendar's, with what's ahead in it, rather than things that have come in. */
export const isDiary = (source, scope) => source === 'calendar' || (source === 'outlook' && scope.endsWith('/calendar'));

/** The sources. `match` says which of a source's lists a tab's address stands for, or null.
 *  `sign` is where to go to sign in, or works it out from the list. A new source is an entry here, a reader in sources.js and,
 *  if it needs a sign-in, its address in live.rs. */
export const SOURCES = {
  gmail: {
    name: 'Gmail',
    icon: 'mail',
    sign: 'https://mail.google.com/mail/',
    offer: 'See new mail from here?',
    about: 'Point at this tab and Drift asks Gmail for your unread mail, with the sign-in you already have. It goes nowhere else.',
    match: (url) => {
      const found = /^https:\/\/mail\.google\.com\/mail(?:\/u\/([^/?#]+))?(?:[/?#]|$)/.exec(url);
      return found && (found[1] ?? '0');
    },
  },
  outlook: {
    name: 'Outlook',
    icon: 'mail',
    // The first goes straight to signing in, where the plain address shows what Outlook is.
    sign: (scope) => (scope.startsWith('personal') ? 'https://outlook.live.com/owa/?nlp=1' : 'https://outlook.office.com/mail/'),
    offer: 'See mail and events from here?',
    about: 'Point at this tab and Drift asks Outlook for your unread mail and what\u2019s next, with the sign-in you already have. If Outlook isn\u2019t open, Drift opens it out of sight for a few seconds. It goes nowhere else.',
    // An account: `personal/0` or `work`, with `/calendar` after it for its calendar. Somebody who
    // has given a calendar's own address keeps the card made from that.
    match: (url) => {
      const found = OUTLOOK.exec(url);
      if (!found) return null;
      const account = found[1] ? `personal/${found[3] ?? '0'}` : 'work';
      if (found[2] !== 'calendar') return account;
      return isOn('calendar') && isSetUp('calendar') ? null : `${account}/calendar`;
    },
  },
  github: {
    name: 'GitHub',
    icon: 'pull',
    sign: 'https://github.com/login',
    offer: 'See pull requests from here?',
    about: 'Point at this tab and Drift asks GitHub what\u2019s waiting for you, with the sign-in you already have. It goes nowhere else.',
    match: (url) => {
      const found = /^https:\/\/github\.com(?:\/([^/?#]+)(?:\/([^/?#]+))?)?/.exec(url);
      if (!found) return null;
      return found[2] && !NOT_OWNERS.test(found[1]) ? `repo:${found[1]}/${found[2]}` : 'me';
    },
  },
  calendar: {
    name: 'Calendar',
    icon: 'calendar',
    sign: '',
    offer: 'See what\u2019s next from here?',
    about: 'Give Drift your calendar\u2019s private address once, and pointing at this tab shows the day ahead.',
    match: (url) => (/^https:\/\/(?:calendar\.google\.com|calendar\.proton\.me|outlook\.(?:live\.com|office\.com|office365\.com|cloud\.microsoft)\/calendar|www\.icloud\.com\/calendar)(?:[/?#]|$)/.test(url) ? 'all' : null),
  },
  feeds: {
    name: 'Feeds',
    icon: 'feed',
    sign: '',
    // A pinned site whose feed is in a folder has the same list on its card.
    match: (url) => S.liveFolders.find((folder) => folder.source === 'feeds' && folder.site && folder.site === host(url))?.scope ?? null,
  },
};

export const choices = () => S.settings.live ?? {};
export const isOn = (source) => choices()[source] === true;
/** A calendar that's on but has no address to ask at is as good as not set up. */
export const isSetUp = (source) => source !== 'calendar' || (choices().calendars ?? []).length > 0;
/** Where to sign in to what a list is from. */
export const signIn = (source, scope) => (typeof SOURCES[source].sign === 'function' ? SOURCES[source].sign(scope) : SOURCES[source].sign);
/** Asked about, and turned down. */
export const isRefused = (source) => choices()[source] === false;

/** Changes the settings for all this, and lets the host and Drift's pages know. */
export function choose(change) {
  S.settings.live = { ...choices(), ...change };
  saveSettings();
  send('settings.apply', { settings: S.settings });
  send('tell', { message: { e: 'settings', settings: S.settings } });
  changed();
}

/** Which source a tab stands for, and which of its lists: { source, scope }, or null. A pinned
 *  tab that has wandered off still stands for where it's pinned. */
export function standsFor(tab) {
  for (const url of [tab.home, tab.url]) {
    if (!url) continue;
    for (const [source, about] of Object.entries(SOURCES)) {
      const scope = about.match(url);
      if (scope !== null && scope !== undefined) return { source, scope };
    }
  }
  return null;
}

// ---------- What's known ----------

/** What each list last held: { entries, events, note, home, compose, site, title, error, at, tried, loading }.
 *  `error` is 'signin', 'failed', 'odd', 'nofeed', 'setup' or 'off'; the entries from before it stay. */
const known = new Map();
const listeners = new Set();

const keyOf = (source, scope) => `${source}|${scope}`;

/** Listens for a list having changed: `heard(source, scope)`, with no scope for all of them. */
export function onNews(heard) {
  listeners.add(heard);
}

function tell(source, scope) {
  for (const heard of listeners) heard(source, scope);
}

export function list(source, scope) {
  const key = keyOf(source, scope);
  if (!known.has(key)) known.set(key, { entries: [], at: 0, tried: 0, error: null, loading: null });
  return known.get(key);
}

/** Text as the server wrote it, when that wasn't UTF-8. */
function decoded({ bytes, kind }) {
  const raw = Uint8Array.from(atob(bytes), (letter) => letter.charCodeAt(0));
  const start = new TextDecoder('latin1').decode(raw.subarray(0, 200));
  const named = /charset=["']?([\w-]+)/i.exec(kind ?? '')?.[1] ?? /encoding=["']([\w-]+)["']/i.exec(start)?.[1];
  try {
    return new TextDecoder(named ?? 'windows-1252').decode(raw);
  } catch {
    return new TextDecoder('windows-1252').decode(raw);
  }
}

/** Asks for a list again, unless it was asked less than `older` ms ago. Resolves to the list.
 *  `how` is what it's for, as what an answer costs may depend on it: somebody has `asked`, the
 *  pointer is on a tab (`look`), or it's a folder's `timer`. */
export async function refresh(source, scope, older = 0, how = 'asked') {
  const about = list(source, scope);
  if (about.loading) return about.loading;
  if (!isOn(source) || !isSetUp(source)) {
    about.error = isOn(source) ? 'setup' : 'off';
    return about;
  }
  if (about.tried && Date.now() - about.tried < older) return about;
  about.tried = Date.now();
  // Most are asked at an address. One that isn't says what it's after instead.
  const get = async (what, { accept = '', marks = false } = {}) => {
    const wanted = typeof what === 'string' ? { url: what, accept, ...(marks && about.at ? about.marks : {}) } : { ...what, how };
    const got = (await ask('live.ask', { source, ...wanted })) ?? { error: 'failed' };
    if (got.error) throw got.error;
    if (got.status === 304) throw 'same';
    if (marks) about.marks = { etag: got.etag, modified: got.modified };
    if (got.bytes) got.text = decoded(got);
    return got;
  };
  about.loading = (async () => {
    try {
      const { read } = await import('./sources.js');
      Object.assign(about, await read[source](scope, get), { error: null, at: Date.now() });
    } catch (error) {
      if (error === 'same') Object.assign(about, { error: null, at: Date.now() });
      else {
        about.error = typeof error === 'string' ? error : 'failed';
        if (S.dev) console.warn('live', source, scope, error);
        // Whoever signs in next may be someone else.
        if (about.error === 'signin') Object.assign(about, { entries: [], events: [] });
      }
    }
    about.loading = null;
    // Turned off while it was being asked: what came back isn't wanted.
    if (known.get(keyOf(source, scope)) === about) tell(source, scope);
    return about;
  })();
  const { loading } = about;
  tell(source, scope);
  return loading;
}

/** A feed found from its site's address goes by its own from then on. */
export function rename(source, from, to) {
  const about = known.get(keyOf(source, from));
  if (!about) return;
  known.delete(keyOf(source, from));
  known.set(keyOf(source, to), about);
}

// What was fetched for a source goes the moment it's turned off, and a calendar's when its
// addresses change.
let was = '';
watch(() => {
  const now = JSON.stringify([Object.keys(SOURCES).map(isOn), choices().calendars ?? []]);
  if (now === was) return;
  was = now;
  for (const key of [...known.keys()]) {
    const [source] = key.split('|');
    if (!isOn(source) || source === 'calendar') known.delete(key);
  }
  tell(null, null);
});

// ---------- Words ----------

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** How long ago, as short as it goes: "now", "5m", "3h", "2d", then the date. */
export function ago(time) {
  if (!time) return '';
  const since = Date.now() - time;
  if (since < MINUTE) return 'now';
  if (since < HOUR) return `${Math.floor(since / MINUTE)}m`;
  if (since < DAY) return `${Math.floor(since / HOUR)}h`;
  if (since < 7 * DAY) return `${Math.floor(since / DAY)}d`;
  const date = new Date(time);
  return date.toLocaleDateString(undefined, date.getFullYear() === new Date().getFullYear() ? { day: 'numeric', month: 'short' } : { month: 'short', year: 'numeric' });
}

/** How long until something, or how long it has left. */
export function until(start, end) {
  const now = Date.now();
  const words = (time) => {
    const minutes = Math.max(1, Math.ceil(time / MINUTE));
    const hours = Math.floor(minutes / 60);
    return hours ? `${hours} h${minutes % 60 ? ` ${minutes % 60} min` : ''}` : `${minutes} min`;
  };
  return now < start ? `In ${words(start - now)}` : `Now, ${words(end - now)} left`;
}
