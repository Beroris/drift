// Where words typed in the address bar go: to the engine in use, to a site by its bang (`!gh`),
// or to one picked with Tab. The idea of bangs answered in the browser is Unduck's
// (https://github.com/t3dotgg/unduck); here there's no page in between at all.

import { S, host } from './model.js';
import { bangTable, findBang, bangForSite, bangTo, engineOf } from '../shared/engines.js';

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

async function look(trigger) {
  const key = trigger.toLowerCase();
  const mine = own().find((site) => site.keys.includes(key));
  return mine ?? findBang(await getTable(), key);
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
    if (site) return { site, words: (typed.slice(0, match.index) + typed.slice(match.index + match[0].length)).trim() };
  }
  return null;
}

/** One of the owner's own keywords at the front: `jira login` as well as `!jira login`. */
export function keyworded(typed) {
  const match = /^(\S+)\s+(.+)$/.exec(typed);
  const site = match && own().find((each) => each.keys.includes(match[1].toLowerCase()));
  return site ? { site, words: match[2] } : null;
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
