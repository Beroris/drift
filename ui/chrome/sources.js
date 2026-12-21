// How each service's answer is read. Loaded the first time something is asked of one.
//
// A reader is given which list to read and `get`, which asks the service through the host, and
// answers { entries, ... }. It throws a word for what went wrong: 'signin', 'failed' or 'nofeed'.
// An entry is { id, title, url, time, state } and, where there are any, { from, text, repo,
// number, group }. An event has { start, end, allDay, place, join } as well.

import { S } from './model.js';
import { events } from './ics.js';

/** Answers are read as text and never shown as a page: nothing in them runs or is fetched. */
const parse = (text, type) => new DOMParser().parseFromString(text, type);
const tidy = (text) => (text ?? '').replace(/\s+/g, ' ').trim();
const when = (text) => Date.parse(tidy(text)) || 0;
const web = (url, base) => {
  try {
    const full = new URL(url, base);
    return /^https?:$/.test(full.protocol) ? full.href : '';
  } catch {
    return '';
  }
};
const child = (parent, name) => [...parent.children].find((each) => each.localName === name);

// ---------- Gmail: its own feed of unread mail ----------

async function gmail(slot, get) {
  const base = `https://mail.google.com/mail/u/${encodeURIComponent(decodeURIComponent(slot))}`;
  const got = await get(`${base}/feed/atom`);
  if (got.moved || got.status === 401 || got.status === 403) throw 'signin';
  const feed = parse(got.text, 'text/xml').documentElement;
  if (got.status !== 200 || feed.localName !== 'feed') throw 'failed';
  const of = (parent, name) => tidy(child(parent, name)?.textContent);
  const entries = [...feed.children].filter((each) => each.localName === 'entry').map((entry) => {
    const author = child(entry, 'author');
    const id = /[?&]message_id=([\w-]+)/.exec(child(entry, 'link')?.getAttribute('href') ?? '')?.[1] ?? '';
    return {
      id: id || of(entry, 'id'),
      title: of(entry, 'title') || '(no subject)',
      from: (author && (of(author, 'name') || of(author, 'email'))) || 'Unknown sender',
      text: of(entry, 'summary'),
      time: when(of(entry, 'modified') || of(entry, 'issued')),
      url: id ? `${base}/#inbox/${id}` : `${base}/#inbox`,
      state: 'mail',
    };
  });
  entries.sort((a, b) => b.time - a.time);
  const count = Number(of(feed, 'fullcount')) || entries.length;
  return {
    entries,
    title: /\bfor\s+(\S+@\S+)/.exec(of(feed, 'title'))?.[1] ?? '',
    note: count ? `${count} unread` : '',
    home: `${base}/#inbox`,
    compose: { url: `${base}/#inbox?compose=new`, label: 'Write an email' },
  };
}

// ---------- GitHub: the lists its own pages are made from ----------

const OPEN = 'is:open archived:false sort:updated-desc';
const plainName = (login) => (login ?? '').replace(/\[bot\]$/, '');
const search = (where, query) => `https://github.com/${where}?q=${encodeURIComponent(query)}`;

/** One list of pull requests or issues. GitHub gives it as data when asked, or else as a page. */
async function githubList(get, url, group) {
  const got = await get(url, { accept: 'application/json, text/html;q=0.9' });
  const signed = (got.cookies ?? []).includes('user_session');
  if (got.moved) throw 'signin';
  // To someone who isn't signed in, their own lists aren't there.
  if (got.status === 401 || got.status === 403 || got.status === 404) throw signed ? 'failed' : 'signin';
  if (got.status !== 200) throw 'failed';
  let data = null;
  try {
    data = JSON.parse(got.text);
  } catch {}
  if (data) {
    const found = Object.values(data.payload ?? {}).find((route) => Array.isArray(route?.results))?.results;
    if (!found) throw 'failed';
    return found.map((each) => {
      const item = each.issue ?? each.pullRequest ?? each;
      const state = `${item.displayState ?? ''} ${item.state ?? ''}`;
      const pull = /\/pull\//.test(item.permalink ?? '');
      return {
        id: `${item.repoNameWithOwner}#${item.number}`,
        title: tidy(item.title),
        from: plainName(item.author?.displayLogin ?? item.author?.login),
        repo: item.repoNameWithOwner,
        number: item.number,
        time: when(item.updatedAt),
        url: web(item.permalink, 'https://github.com/'),
        state: /MERGED/.test(state) ? 'merged' : /CLOSED/.test(state) ? 'closed' : item.isDraft ? 'draft' : pull ? 'pull' : 'issue',
        group,
      };
    }).filter((entry) => entry.url && entry.number);
  }
  const page = parse(got.text, 'text/html');
  const links = page.querySelectorAll('a[data-testid="issue-listitem-title-link"], a[data-testid="listitem-title-link"], a[id^="issue_"][href]');
  // A list with nothing in it, or a page that isn't a list at all?
  if (!links.length && !page.querySelector('[data-testid*="list"], .blankslate, [class*="blankslate" i]')) throw 'failed';
  return [...links].map((link) => {
    const address = web(link.getAttribute('href'), 'https://github.com/');
    const [, repo, kind, number] = /github\.com\/([^/]+\/[^/]+)\/(issues|pull)\/(\d+)/.exec(address) ?? [];
    const row = link.closest('li, div[id^="issue_"]');
    return repo && {
      id: `${repo}#${number}`,
      title: tidy(link.textContent),
      from: plainName(tidy(row?.querySelector('[data-testid="author-filter-link"], .opened-by a')?.textContent)),
      repo,
      number: Number(number),
      time: when(row?.querySelector('relative-time')?.getAttribute('datetime')),
      url: address,
      state: kind === 'pull' ? 'pull' : 'issue',
      group,
    };
  }).filter(Boolean);
}

async function github(scope, get) {
  const mine = {
    reviews: (group) => githubList(get, search('pulls', `is:pr ${OPEN} review-requested:@me`), group),
    pulls: (group) => githubList(get, search('pulls', `is:pr ${OPEN} author:@me`), group),
    issues: (group) => githubList(get, search('issues', `is:issue ${OPEN} assignee:@me`), group),
  };
  if (Object.hasOwn(mine, scope)) return { entries: await mine[scope](), home: `https://github.com/${scope === 'issues' ? 'issues' : 'pulls'}` };
  if (scope === 'me') {
    const [reviews, pulls, issues] = await Promise.all([mine.reviews('Waiting for your review'), mine.pulls('Yours'), mine.issues('Assigned to you')]);
    const seen = new Set();
    const entries = [...reviews, ...pulls, ...issues].filter((entry) => !seen.has(entry.id) && seen.add(entry.id));
    return { entries, home: 'https://github.com/pulls', note: reviews.length ? `${reviews.length} to review` : '' };
  }
  const [kind, repo] = [scope.slice(0, scope.indexOf(':')), scope.slice(scope.indexOf(':') + 1)];
  const at = repo.split('/').map(encodeURIComponent).join('/');
  const pulls = (group) => githubList(get, search(`${at}/pulls`, 'is:pr is:open sort:updated-desc'), group);
  const issues = (group) => githubList(get, search(`${at}/issues`, 'is:issue is:open sort:updated-desc'), group);
  if (kind === 'repo-pulls') return { entries: await pulls(), home: `https://github.com/${at}/pulls` };
  if (kind === 'repo-issues') return { entries: await issues(), home: `https://github.com/${at}/issues` };
  const [some, others] = await Promise.all([pulls('Pull requests'), issues('Issues')]);
  return { entries: [...some.slice(0, 8), ...others.slice(0, 8)], title: repo, home: `https://github.com/${at}` };
}

// ---------- Feeds: RSS and Atom ----------

/** What a scrap of HTML says, without its tags. */
const plain = (html) => tidy(/[<&]/.test(html ?? '') ? parse(html, 'text/html').body.textContent : html);

async function feeds(address, get, found = false) {
  const got = await get(address, { accept: 'application/atom+xml, application/rss+xml, application/xml;q=0.9, text/html;q=0.8', marks: true });
  if (got.moved || got.status !== 200) throw 'failed';
  const text = got.text.trimStart();
  const root = parse(text, 'text/xml').documentElement;
  if (!['rss', 'feed', 'RDF'].includes(root.localName)) {
    // A site's own page says where its feed is.
    const link = !found && parse(text, 'text/html').querySelector('link[rel~="alternate"][type="application/rss+xml"], link[rel~="alternate"][type="application/atom+xml"]');
    const there = link && web(link.getAttribute('href'), got.url);
    if (!there) throw 'nofeed';
    return feeds(there, get, true);
  }
  const atom = root.localName === 'feed';
  const channel = atom ? root : child(root, 'channel') ?? root;
  const first = (parent, ...names) => {
    for (const wanted of names) {
      const one = [...parent.children].find((each) => each.localName === wanted && tidy(each.textContent));
      if (one) return one.textContent;
    }
    return '';
  };
  const linked = (parent) => {
    const links = [...parent.children].filter((each) => each.localName === 'link');
    const best = links.find((each) => tidy(each.textContent)) ?? links.find((each) => ['alternate', null].includes(each.getAttribute('rel'))) ?? links[0];
    return best ? web(tidy(best.textContent) || best.getAttribute('href'), got.url) : '';
  };
  const items = [...root.getElementsByTagName('*')].filter((each) => each.localName === (atom ? 'entry' : 'item')).slice(0, 60);
  const entries = items.map((item) => {
    const url = linked(item) || web(tidy(first(item, 'guid')), got.url);
    const author = child(item, 'author');
    const words = plain(first(item, 'description', 'summary', 'content', 'encoded'));
    return {
      id: tidy(first(item, 'guid', 'id')) || url,
      title: plain(first(item, 'title')) || words.slice(0, 80) || 'Untitled',
      from: plain((author && first(author, 'name')) || first(item, 'creator')),
      text: words.slice(0, 280),
      time: when(first(item, 'published', 'pubDate', 'updated', 'date')),
      url,
      state: 'feed',
    };
  }).filter((entry) => entry.url);
  if (entries.every((entry) => entry.time)) entries.sort((a, b) => b.time - a.time);
  const home = linked(channel) || new URL('/', got.url).href;
  return { entries: entries.slice(0, 30), title: plain(first(channel, 'title')), home, site: new URL(home).host.replace(/^www\./, ''), scope: address };
}

// ---------- Calendars: the private iCal address each one has ----------

async function calendar(_, get) {
  const from = new Date().setHours(0, 0, 0, 0);
  const to = new Date(from);
  to.setDate(to.getDate() + 7);
  const read = await Promise.allSettled((S.settings.live?.calendars ?? []).map(async (address) => {
    const got = await get(address);
    if (got.status !== 200 || !/^\s*BEGIN:VCALENDAR/.test(got.text)) throw 'failed';
    return events(got.text, from, to.getTime(), address);
  }));
  const good = read.filter((each) => each.status === 'fulfilled');
  if (!good.length) throw 'failed';
  // The same event in two calendars is one event.
  const seen = new Set();
  const entries = good.flatMap((each) => each.value).filter((event) => !seen.has(event.id) && seen.add(event.id));
  entries.sort((a, b) => a.start - b.start || Number(b.allDay) - Number(a.allDay) || a.end - b.end);
  const missing = read.length - good.length;
  return { entries, note: missing ? `${missing} of ${read.length} calendars didn\u2019t answer` : '' };
}

export const read = { gmail, github, feeds, calendar };
