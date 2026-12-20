// Rebuilds ui/shared/bangs.gz, the table of sites the address bar's bangs go to. Run it with
// `node scripts/sync-bangs.mjs`, then commit the result.
//
// The sites are Kagi's list, which is kept up by its community. Unduck's list is in order of use,
// which Kagi's isn't, so it gives the order, and a few well-known triggers Kagi keeps for itself.
// Both are under the MIT licence: see ui/shared/bangs-LICENSE.txt. The form of a line is
// described in ui/shared/engines.js.

import { writeFile } from 'node:fs/promises';
import { gzipSync } from 'node:zlib';

const get = async (url) => {
  const answer = await fetch(url);
  if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
  return answer.text();
};
const [kagi, unduck] = await Promise.all([
  get('https://raw.githubusercontent.com/kagisearch/bangs/HEAD/data/bangs.json').then(JSON.parse),
  get('https://raw.githubusercontent.com/t3dotgg/unduck/HEAD/public/bangs.txt'),
]);
const rank = new Map(unduck.trim().split('\n').map((line, at) => [line.split('\t')[0], at]));

/** Triggers Kagi answers itself, or has no use for, and people who use bangs expect. */
const EXTRA = [
  ['Google Maps', 'https://www.google.com/maps?q=%s', 'maps', 'm', 'map'],
  ['DuckDuckGo Images', 'https://duckduckgo.com/?q=%s&ia=images&iax=images', 'i', 'images', 'image', 'img'],
  ['DuckDuckGo Videos', 'https://duckduckgo.com/?q=%s&ia=videos&iax=videos', 'v', 'videos', 'video'],
  ['DuckDuckGo News', 'https://duckduckgo.com/?q=%s&iar=news&ia=news', 'n', 'news'],
  ['X', 'https://x.com/search?q=%s', 'tw'],
  ['Pinterest', 'https://www.pinterest.com/search/pins/?q=%s', 'p'],
  ['Quora', 'https://www.quora.com/search?q=%s', 'q'],
  ['Giphy', 'https://giphy.com/search/%s', 'gif'],
  ['Power Thesaurus', 'https://www.powerthesaurus.org/%s', 'pt'],
  ['Stack Exchange', 'https://stackexchange.com/search?q=%s', 'se'],
  ['Amazon.ca', 'https://www.amazon.ca/s?k=%s', 'ca'],
  ['Google Books', 'https://www.google.com/search?tbm=bks&q=%s', 'gb'],
];

const taken = new Set();
const lines = [];

function add(keys, name, url, home) {
  const free = keys.filter((key) => key && !/\s/.test(key) && !taken.has(key));
  if (!free.length) return;
  for (const key of free) taken.add(key);
  const line = [`\x01${free.join('\x01')}\x01`, name.trim().replace(/\s+/g, ' '), url.replace(/^https:\/\//, ''), ...(home ? [home] : [])].join('\t');
  if (/[\n\r]/.test(line)) throw new Error(`Bad line: ${line}`);
  lines.push({ line, rank: Math.min(...free.map((key) => rank.get(key) ?? Infinity)) });
}

for (const [name, url, ...keys] of EXTRA) add(keys, name, url);

let left = 0;
for (const { s: name, t, ts = [], u, x: pattern, ad, fmt } of kagi) {
  // A few take their words apart with a pattern, which Drift doesn't do.
  if (pattern || /\$\d/.test(u)) { left++; continue; }
  let url = u.replaceAll('{{{s}}}', '%s').trim();
  if (url.startsWith('/')) {
    // A search of one site made on Kagi itself: Drift makes it with whichever engine is in use.
    const asked = /^\/search\?q=([^&]+)$/.exec(url)?.[1];
    if (!asked?.includes('%s') || !asked.includes('site')) { left++; continue; }
    url = `?${asked.replaceAll('+', ' ').replace(/%3A/gi, ':').replace(/%2F/gi, '/')}`;
  }
  if (!url.startsWith('?') && !URL.canParse(url.replaceAll('%s', 'x'))) { left++; continue; }
  // Where the bang alone goes, when that isn't the front of the site in its address.
  let home;
  if ((!fmt || fmt.includes('open_snap_domain')) && ad) home = `https://${ad}`;
  else if (fmt && !fmt.includes('open_base_path')) home = url.replaceAll('%s', '');
  if (home?.startsWith('?')) home = undefined;
  add([t, ...ts].map((key) => key.toLowerCase()), name.replace(/ \(Kagi Search\)$/, ''), url, home);
}

lines.sort((a, b) => a.rank - b.rank || 0);
const table = lines.map(({ line }) => line).join('\n');
const packed = gzipSync(table, { level: 9 });
await writeFile(new URL('../ui/shared/bangs.gz', import.meta.url), packed);
console.log(`${lines.length} sites, ${taken.size} bangs, ${left} left out. ${table.length} characters, ${packed.length} bytes packed.`);
