// Where words typed in the address bar go: to the engine in use, to a site by its bang (`!gh`),
// or to one picked with Tab. The idea of bangs answered in the browser is Unduck's
// (https://github.com/t3dotgg/unduck); here there's no page in between at all.

import { S, host } from './model.js';
import { bangTable, findBang, bangForSite, bangTo, engineOf, fill, searchBangs, nearBangs } from '../shared/engines.js';
import { likely, weight } from './used.js';

/** The sites offered as you type. Every other one is a Tab away too, by its trigger or address:
 *  they're looked for in the table once Tab asks. */
const KNOWN = [
  ['YouTube', 'www.youtube.com/results?search_query=%s', 'yt'],
  ['GitHub', 'github.com/search?q=%s', 'gh'],
  ['Wikipedia', 'en.wikipedia.org/w/index.php?search=%s', 'w', 'wiki'],
  ['Reddit', 'www.reddit.com/search?q=%s', 'r'],
  ['Google', 'www.google.com/search?q=%s', 'g'],
  ['DuckDuckGo', 'duckduckgo.com/?q=%s', 'ddg'],
  ['Google Maps', 'www.google.com/maps?q=%s', 'maps'],
  ['Google Images', 'www.google.com/search?tbm=isch&q=%s', 'gi', 'images'],
  ['Amazon', 'www.amazon.com/s?k=%s', 'a'],
  ['eBay', 'www.ebay.com/sch/i.html?_nkw=%s', 'e'],
  ['Stack Overflow', 'stackoverflow.com/search?q=%s', 'so'],
  ['MDN Web Docs', 'developer.mozilla.org/en-US/search?q=%s', 'mdn'],
  ['npm', 'www.npmjs.com/search?q=%s', 'npm'],
  ['crates.io', 'crates.io/search?q=%s', 'crates'],
  ['Docs.rs', 'docs.rs/releases/search?query=%s', 'docs.rs'],
  ['Hacker News', 'hn.algolia.com/?q=%s', 'hn'],
  ['Spotify', 'open.spotify.com/search/%s', 'spotify'],
  ['Twitch', 'www.twitch.tv/search?term=%s', 'twitch'],
  ['IMDb', 'www.imdb.com/find?s=all&q=%s', 'imdb'],
  ['Steam', 'store.steampowered.com/search/?term=%s', 'steam'],
  ['X', 'x.com/search?q=%s', 'x'],
  ['LinkedIn', 'www.linkedin.com/search/results/all/?keywords=%s', 'linkedin'],
  ['Figma Community', 'www.figma.com/community/search?query=%s', 'figma'],
  ['Hugging Face', 'huggingface.co/search/full-text?q=%s', 'hf'],
].map(([name, url, ...keys]) => ({ name, url: `https://${url}`, keys }));

/** The owner's own, in the same form. */
const own = () => (S.settings.bangs ?? []).map(({ key, name, url }) => ({ name, url, keys: [key.toLowerCase()], own: true }));

export const engine = () => engineOf(S.settings);

// ---------- The table ----------

// Held only while the address bar is open, and only once something has needed it.
let table = null;

export const getTable = () => (table ??= bangTable().catch(() => ''));
export const dropTable = () => (table = null);

/** The site a bang's word stands for, or null: the owner's own first. */
export const siteOf = (trigger) => look(trigger);

async function look(trigger) {
  const key = trigger.toLowerCase();
  const mine = own().find((site) => site.keys.includes(key));
  return mine ?? findBang(await getTable(), key) ?? KNOWN.find((site) => site.keys.includes(key)) ?? null;
}

// ---------- What was typed ----------

export const hasBang = (typed) => /(?:^|\s)!\S/.test(typed);

/** Where some words go on a site. */
export const on = (site, words) => bangTo(site, words, S.settings.search);

/** The site a bang in what was typed names, and the words left: { site, words }. Null when no
 *  word is a bang there is, as in `css !important`. */
export async function banged(typed) {
  for (const match of typed.matchAll(/(?:^|\s)!(\S+)/g)) {
    const site = await look(match[1]);
    if (site) return { site, key: match[1].toLowerCase(), words: (typed.slice(0, match.index) + typed.slice(match.index + match[0].length)).trim() };
  }
  return null;
}

/** The first bang in what was typed that isn't one, or ''. */
export const wrongBang = (typed) => /(?:^|\s)!(\S+)/.exec(typed)?.[1] ?? '';

/** A bang written the other way round, `cats gh!`, for a site that's well known or the owner's
 *  own: { site, words }. It's only ever offered, since `help!` is more often just that. */
export function backwards(typed) {
  const match = /(?:^|\s)([^\s!]+)!(?=\s|$)/.exec(typed);
  const key = match?.[1].toLowerCase();
  const site = key && [...own(), ...KNOWN].find((each) => each.keys.includes(key));
  const words = site && (typed.slice(0, match.index) + typed.slice(match.index + match[0].length)).trim();
  return words ? { site, words, key: site.keys[0] } : null;
}

/** `@r headphones`: the pages of one site, looked for with the engine in use, by its bang's word:
 *  { site, words, front, to }. Kagi calls these snaps. */
export async function within(typed) {
  const match = /(?:^|\s)@([\w.-]+)(?=\s|$)/.exec(typed);
  const words = match && (typed.slice(0, match.index) + typed.slice(match.index + match[0].length)).trim();
  if (!words) return null;
  const site = await look(match[1]);
  const front = site && host(site.url).replace(/^www\./, '');
  if (!front || site.url.startsWith('?')) return null;
  return { site, words, front, to: (each) => fill(S.settings.search, `site:${front} ${each}`) };
}

// ---------- Bangs to offer ----------

/** The well-known sites as their bangs have them, by the word most people use. */
const wellKnown = () => Promise.all(KNOWN.map(async (known) => {
  const site = await look(known.keys[0]);
  return { ...site, keys: [...new Set([...known.keys.slice(0, 1), ...site.keys])] };
}));

const alike = (a, b) => a.url === b.url || a.name === b.name;
/** The word to write for a site: one that starts with what's been typed, or its first. */
const keyFor = (site, typed) => site.keys.find((key) => key.startsWith(typed)) ?? site.keys[0];

/** Bangs for what's been typed of one after the `!`, the likeliest first: { site, key }. The
 *  owner's own and the well-known ones come before the thousands of others. */
export async function bangsLike(typed, most) {
  const partial = typed.toLowerCase();
  const fits = (site) => site.name.toLowerCase().startsWith(partial) || site.keys.some((key) => key.startsWith(partial));
  const exact = await look(partial);
  const table = await getTable();
  const near = [...own(), ...(await wellKnown())].filter(fits);
  // One people know is what was meant, so the thousands that aren't known stay out of its way.
  const settled = near.some((site) => site.keys.includes(partial));
  const all = [...(exact ? [exact] : []), ...near, ...(settled ? [] : searchBangs(table, partial, most + 4))];
  const found = [];
  for (const site of all) if (!found.some((each) => alike(each.site, site))) found.push({ site, key: site === exact ? partial : keyFor(site, partial) });
  const heavy = new Map(found.map((each) => [each, each.site === exact ? Infinity : weight(`b:${each.key}`)]));
  return found.sort((a, b) => (heavy.get(b) === heavy.get(a) ? 0 : heavy.get(b) - heavy.get(a))).slice(0, most);
}

/** The bangs a wrong one may have been meant as. */
export const bangsNear = async (typed) => nearBangs(await getTable(), typed).map(({ bang, key }) => ({ site: bang, key }));

/** What to show for a `!` alone, in parts: { head, bangs }. */
export async function bangsFirst() {
  const recent = [];
  for (const key of likely('b:', 4)) {
    const site = await look(key);
    if (site) recent.push({ site, key });
  }
  const had = [...recent];
  const rest = (sites) => sites.filter((site) => !had.some((each) => alike(each.site, site))).map((site) => ({ site, key: site.keys[0] }));
  const mine = rest(own());
  had.push(...mine);
  return [{ head: 'Recent', bangs: recent }, { head: 'Yours', bangs: mine }, { head: 'Well known', bangs: rest(await wellKnown()) }].filter(({ bangs }) => bangs.length);
}

/** One of the owner's own keywords at the front: `jira login` as well as `!jira login`. */
export function keyworded(typed) {
  const match = /^(\S+)\s+(.+)$/.exec(typed);
  const site = match && own().find((each) => each.keys.includes(match[1].toLowerCase()));
  return site ? { site, key: site.keys[0], words: match[2] } : null;
}

/** The site Tab would search, as far as can be told without looking far: { site, words }. With
 *  more than one word, the first has to name the site outright. */
export function offeredSite(typed) {
  const [first, ...rest] = typed.trim().toLowerCase().split(/\s+/);
  if (!first || /^[/!]/.test(first)) return null;
  const sites = [...own(), ...KNOWN];
  const named = sites.find((site) => site.keys.includes(first) || site.name.toLowerCase() === first);
  const words = typed.trim().slice(first.length).trim();
  if (named || rest.length) return named ? { site: named, words } : null;
  if (first.length < 2) return null;
  const site = sites.find((each) => each.name.toLowerCase().startsWith(first) || host(each.url).startsWith(first.replace(/^www\./, '')));
  return site ? { site, words: '' } : null;
}

/** The site Tab searches: what's offered, or else the bang or the site of that name in the table.
 *  `near` is the address of a place the list already shows. */
export async function tabbedSite(typed, near) {
  const offered = offeredSite(typed);
  if (offered) return offered;
  const text = typed.trim();
  if (!text || /\s/.test(text) || text.startsWith('/')) return null;
  const found = await look(text.replace(/^!/, ''));
  if (found) return { site: found, words: '' };
  const where = /^[^/\s]+\.[a-z]{2,}$/i.test(text) ? text : near ? host(near) : '';
  const site = where ? bangForSite(await getTable(), where) : null;
  return site ? { site, words: '' } : null;
}
