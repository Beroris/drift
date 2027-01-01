// How a website's name is written where somebody goes by it to know whose page they're on: the
// address box, its panel and the bar of a mini window. The end of a name is what says whose it is:
// `accounts.google.com.evil.example` is evil.example's. So that end is always in view, and it's
// drawn stronger than what its owner has put before it.

/** Places where everyone has a name under someone else's. */
const SHARED = new Set(['github.io', 'gitlab.io', 'pages.dev', 'workers.dev', 'vercel.app', 'netlify.app', 'web.app', 'firebaseapp.com', 'blogspot.com', 'fly.dev', 'herokuapp.com', 'onrender.com', 'azurewebsites.net', 'cloudfront.net', 'notion.site', 'github.dev']);
/** What countries put before their own ending, as in `co.uk`. */
const SECOND = new Set(['co', 'com', 'net', 'org', 'gov', 'edu', 'ac', 'or', 'ne', 'go', 'gob', 'mil', 'nom', 'ltd', 'plc', 'me', 'sch', 'nhs', 'police', 'id', 'asn']);

/** A site's name in two: what its owner put before it, and the part that's theirs, port and all.
 *  It's a good guess and not a look in the full list of such endings, so the whole name is always
 *  kept: only how strongly each part is drawn hangs on it. */
export function parts(host) {
  const name = host.replace(/:\d+$/, '').replace(/\.$/, '');
  const labels = name.split('.');
  if (host.includes('/') || host.startsWith('[') || /^[\d.]+$/.test(name) || labels.length < 3) return ['', host];
  const country = labels.at(-1).length === 2 && SECOND.has(labels.at(-2));
  const own = labels.slice(country || SHARED.has(labels.slice(-2).join('.')) ? -3 : -2).join('.');
  const at = name.length - own.length;
  return [host.slice(0, at), host.slice(at)];
}

const make = (className, ...inside) => {
  const made = document.createElement('span');
  made.className = className;
  made.append(...inside);
  return made;
};

/** A site's name, drawn. */
export function siteName(host) {
  const [before, own] = parts(host);
  return make('site-name', ...(before ? [make('before', before)] : []), make('own', own));
}

/** A site's name and the rest of the address, for a line that may be too short for them. */
export const addressLine = (host, rest) => [make('site', siteName(host)), make('rest', rest)];

/** Fades what doesn't fit in such a line: the start of the name, and the end of the rest. */
export function fitAddress(line) {
  const site = line.querySelector('.site');
  const rest = line.querySelector('.rest');
  site?.classList.toggle('faded', site.firstChild.offsetWidth > site.clientWidth + 1);
  rest?.classList.toggle('faded', rest.scrollWidth > rest.clientWidth + 1);
}
