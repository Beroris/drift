// The search engines Drift knows. `suggest` is where each one offers what you may be typing, and
// it's only ever asked when it's the engine in use. One without it has nothing to offer.

export const ENGINES = [
  { name: 'Google', url: 'https://www.google.com/search?q=%s', suggest: 'https://suggestqueries.google.com/complete/search?client=firefox&ie=utf-8&oe=utf-8&q=%s' },
  { name: 'DuckDuckGo', url: 'https://duckduckgo.com/?q=%s', suggest: 'https://duckduckgo.com/ac/?type=list&q=%s' },
  { name: 'Bing', url: 'https://www.bing.com/search?q=%s', suggest: 'https://api.bing.com/osjson.aspx?query=%s' },
  { name: 'Brave Search', url: 'https://search.brave.com/search?q=%s', suggest: 'https://search.brave.com/api/suggest?q=%s' },
  { name: 'Startpage', url: 'https://www.startpage.com/sp/search?query=%s' },
  { name: 'Kagi', url: 'https://kagi.com/search?q=%s', suggest: 'https://kagi.com/api/autosuggest?q=%s' },
  { name: 'Ecosia', url: 'https://www.ecosia.org/search?q=%s', suggest: 'https://ac.ecosia.org/autocomplete?type=list&q=%s' },
];

/** The engine in use: one above, one of the owner's own, or an address with no name. */
export function engineOf(settings) {
  const own = (settings.bangs ?? []).find((bang) => bang.url === settings.search);
  return ENGINES.find((engine) => engine.url === settings.search) ?? (own ? { name: own.name, url: own.url } : { name: 'the web', url: settings.search });
}

/** An engine's address with the words put in. A slash is left to be read, since some sites' own
 *  addresses are what's looked for (`t3dotgg/unduck` on GitHub). */
export const fill = (url, words) => url.split('%s').join(encodeURIComponent(words).replace(/%2F/g, '/'));

// ---------- The bangs ----------

// The table is a few thousand sites in one string, made by scripts/sync-bangs.mjs. A line is
//     \x01trigger\x01trigger\x01 \t name \t address \t where the bang alone goes
// with the last left out when it's the front of the address's site. An address has no https://
// when it would, and starts with ? when it's a search made with the engine in use. It's kept as
// one string, and found in with a plain string search, since thousands of objects would cost
// many times the memory.

/** Fetches the table. Whoever asks lets it go again when they're done. */
export async function bangTable() {
  const packed = await fetch('/shared/bangs.gz');
  return new Response(packed.body.pipeThrough(new DecompressionStream('gzip'))).text();
}

function read(line) {
  const [keys, name, url, home] = line.split('\t');
  const full = url.startsWith('?') || /^https?:/.test(url) ? url : `https://${url}`;
  return { keys: keys.split('\x01').filter(Boolean), name, url: full, home };
}

const lineAt = (table, at) => read(table.slice(table.lastIndexOf('\n', at) + 1, (table.indexOf('\n', at) + 1 || table.length + 1) - 1));

/** The bang a trigger stands for, or null. */
export function findBang(table, trigger) {
  const at = table.indexOf(`\x01${trigger.toLowerCase()}\x01`);
  return at < 0 ? null : lineAt(table, at);
}

/** The bang that searches a site, by its host: the best known one, since the table is in that order. */
export function bangForSite(table, host) {
  const at = table.indexOf(`\t${host.replace(/^www\./, '')}/`);
  const www = table.indexOf(`\twww.${host.replace(/^www\./, '')}/`);
  const first = at < 0 ? www : www < 0 ? at : Math.min(at, www);
  return first < 0 ? null : lineAt(table, first);
}

/** Bangs whose trigger or name has what was typed: the trigger itself first, then in order of use. */
export function searchBangs(table, typed, most = 8) {
  const needle = typed.toLowerCase().replace(/^!/, '');
  if (!needle) return [];
  const exact = findBang(table, needle);
  const found = exact ? [exact] : [];
  // Triggers and names come before the address, so a match is checked to be in one of those.
  const seek = new RegExp(needle.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'gi');
  while (found.length < most) {
    const match = seek.exec(table);
    if (!match) break;
    const bang = lineAt(table, match.index);
    seek.lastIndex = (table.indexOf('\n', match.index) + 1 || table.length + 1) - 1;
    if (exact && bang.url === exact.url) continue;
    if (bang.name.toLowerCase().includes(needle) || bang.keys.some((key) => key.startsWith(needle))) found.push(bang);
  }
  return found;
}

/** Where a bang goes with some words, or with none. */
export function bangTo(bang, words, search) {
  const site = /^https?:\/\/[^/?#]+/.exec(bang.url)?.[0];
  if (!words) return bang.home ?? (site ? `${site}/` : fill(search, bang.name));
  return bang.url.startsWith('?') ? fill(search, bang.url.slice(1).replace('%s', () => words)) : fill(bang.url, words);
}
