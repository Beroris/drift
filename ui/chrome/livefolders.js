// Live folders: a heading in the sidebar with rows under it that come from a service, such as
// the pull requests waiting for you or a site's latest posts. They're asked for on a slow timer,
// and only for the workspace that's showing in a window that can be seen.
//
// A row isn't a tab until it's opened. Then it's an ordinary tab, listed with the workspace's
// others, that happens to be shown in the folder: the tab carries `live: { folder, entry }`, and
// stays there until it's closed, even once the service has stopped listing it.

import { ask, on } from './host.js';
import { S, space, shut, changed, watch, newTab, activate, closeTab, openGlance, current, titleOf, saveFolders, INTERNAL } from './model.js';
import { $, face, hold, toast, copy, sayGlance } from './view.js';
import { icons } from './icons.js';
import { slide, arrive, depart, still, placeOf } from './motion.js';
import { menu } from './menu.js';
import { SOURCES, choices, choose, isOn, signIn, list, refresh, rename, onNews, ago } from './live.js';

const box = Object.assign(document.createElement('div'), { id: 'live' });
$('pinned').after(box);

const fresh = () => Math.random().toString(36).slice(2, 10);
const MINUTE = 60_000;
/** How often a folder looks, in minutes, unless the settings say. */
const EVERY = 15;
/** How many seen entries a folder remembers. */
const MEMORY = 300;

// A locked workspace keeps its live folders to itself, as it does its tabs.
const foldersHere = () => (shut(space()) ? [] : S.liveFolders.filter((folder) => folder.space === S.space));
const tabsOf = (folder) => [...S.tabs.values()].filter((tab) => tab.live?.folder === folder.id);
const tabFor = (folder, entry) => tabsOf(folder).find((tab) => tab.live.entry === entry.id);

const keep = () => {
  saveFolders();
  draw();
};

// ---------- What's in a folder ----------

/** Whether an entry has come since the folder was last looked at. */
const isNew = (folder, entry) => !!folder.primed && !folder.seen.includes(entry.id);

function see(folder, ids) {
  folder.seen = [...new Set([...folder.seen, ...ids])].slice(-MEMORY);
}

/** The rows a folder shows: the newest entries, with any that are open as tabs. Shut, it still
 *  shows the ones that are new and the one being looked at. */
function rowsOf(folder) {
  const news = list(folder.source, folder.scope);
  const entries = news.entries.filter((entry) => !folder.gone.includes(entry.id)).slice(0, folder.limit ?? 8);
  const tabs = tabsOf(folder);
  const listed = new Set(entries.map((entry) => entry.id));
  const left = tabs.filter((tab) => !listed.has(tab.live.entry)).map((tab) => ({ tab, entry: news.entries.find((entry) => entry.id === tab.live.entry) ?? { id: tab.live.entry, title: titleOf(tab), url: tab.url, time: 0, state: SOURCES[folder.source]?.icon } }));
  const rows = [...entries.map((entry) => ({ entry, tab: tabs.find((tab) => tab.live.entry === entry.id) })), ...left];
  return folder.open ? rows : rows.filter(({ entry, tab }) => isNew(folder, entry) || (tab && tab.id === space()?.active));
}

/** Opens an entry as a tab of its own, shown where its row is. */
function open(folder, entry, behind = false) {
  see(folder, [entry.id]);
  const already = tabFor(folder, entry);
  if (already) {
    if (!behind) activate(already.id);
    return keep();
  }
  const into = S.spaces.find((each) => each.id === folder.space) ?? space();
  const tab = newTab(entry.url, { behind, into });
  tab.title = entry.title;
  tab.live = { folder: folder.id, entry: entry.id };
  // With the others of its kind at the end, the tabs that are listed keep their places.
  into.tabs = [...into.tabs.filter((id) => id !== tab.id), tab.id];
  keep();
}

/** Takes a row out of the folder: its tab is closed, or the entry isn't shown again. */
function dismiss(folder, entry, tab) {
  if (tab) return closeTab(tab.id);
  folder.gone = [...folder.gone, entry.id].slice(-MEMORY);
  keep();
}

// ---------- Making, changing and removing them ----------

function create(source, scope, name) {
  if (!isOn(source)) choose({ [source]: true });
  const already = foldersHere().find((folder) => folder.source === source && folder.scope === scope);
  if (already) return toast('That folder is already here', 2200, SOURCES[source].icon);
  const folder = { id: fresh(), space: S.space, source, scope, name, open: true, limit: 8, seen: [], gone: [] };
  S.liveFolders.push(folder);
  // A card may have asked for the same list already.
  take(folder);
  keep();
  look();
}

function remove(folder) {
  for (const tab of tabsOf(folder)) delete tab.live;
  S.liveFolders = S.liveFolders.filter((each) => each !== folder);
  keep();
  changed();
}

/** `owner/name`, from that or from an address. */
const repository = (text) => /^(?:https?:\/\/)?(?:www\.)?(?:github\.com\/)?([\w.-]+\/[\w.-]+?)(?:\.git)?(?:[/?#].*)?$/.exec(text.trim())?.[1] ?? null;

/** What a new folder can be filled from, as a menu. `x`, `y` is where one that needs something
 *  typed opens the place to type it. */
export function newFolderItems(x, y) {
  const type = (heading, hint, done) => setTimeout(() => menu(x, y, [{ heading }, { input: hint, value: '', done }], { width: 260 }));
  const repo = (kind, what) => ({
    label: `A repository\u2019s ${what}\u2026`,
    icon: kind === 'repo-pulls' ? 'pull' : 'issue',
    run: () => type(`Repository to follow`, 'owner/name', (text) => {
      const found = repository(text);
      if (!found) return toast('That isn\u2019t a GitHub repository', 3000, 'close');
      create('github', `${kind}:${found}`, found.split('/')[1]);
    }),
  });
  // A second Google account is /u/1/, and shows up as a tab of its own.
  const accounts = [...new Set(['0', ...[...S.tabs.values()].map((tab) => SOURCES.gmail.match(tab.home ?? tab.url ?? '')).filter(Boolean)])].sort();
  // Outlook's accounts are the ones that have a tab. With none, either kind may be wanted.
  const boxes = [...new Set([...S.tabs.values()].map((tab) => SOURCES.outlook.match(tab.home ?? tab.url ?? '')).filter(Boolean).map((scope) => scope.replace(/\/calendar$/, '')))].sort();
  if (!boxes.length) boxes.push('personal/0', 'work');
  const outlook = (scope) => {
    if (boxes.length === 1) return 'Unread in Outlook';
    const slot = Number(scope.split('/')[1]);
    return scope === 'work' ? 'Unread in Outlook for work or school' : slot ? `Unread in Outlook.com, account ${slot + 1}` : 'Unread in Outlook.com';
  };
  return [
    { heading: 'GitHub' },
    { label: 'Pull requests to review', icon: 'pull', run: () => create('github', 'reviews', 'To review') },
    { label: 'Your pull requests', icon: 'pull', run: () => create('github', 'pulls', 'Your pull requests') },
    { label: 'Issues assigned to you', icon: 'issue', run: () => create('github', 'issues', 'Your issues') },
    repo('repo-pulls', 'pull requests'),
    repo('repo-issues', 'issues'),
    { heading: 'Mail' },
    ...accounts.map((slot) => ({ label: accounts.length > 1 ? `Unread in Gmail, account ${/^\d+$/.test(slot) ? Number(slot) + 1 : decodeURIComponent(slot)}` : 'Unread in Gmail', icon: 'mail', run: () => create('gmail', slot, 'Unread') })),
    ...boxes.map((scope) => ({ label: outlook(scope), icon: 'mail', run: () => create('outlook', scope, 'Outlook') })),
    { heading: 'News' },
    {
      label: 'A site\u2019s feed\u2026',
      icon: 'feed',
      run: () => type('Site or feed address', 'example.com', (text) => {
        const url = /^https?:\/\//i.test(text) ? text : `https://${text}`;
        if (!URL.canParse(url) || /\s/.test(text.trim())) return toast('That isn\u2019t an address', 3000, 'close');
        create('feeds', new URL(url).href, new URL(url).host.replace(/^www\./, ''));
      }),
    },
  ];
}

function folderMenu(folder, x, y) {
  const here = foldersHere();
  const at = here.indexOf(folder);
  const swap = (by) => {
    const [a, b] = [S.liveFolders.indexOf(folder), S.liveFolders.indexOf(here[at + by])];
    [S.liveFolders[a], S.liveFolders[b]] = [S.liveFolders[b], S.liveFolders[a]];
    keep();
  };
  const news = list(folder.source, folder.scope);
  menu(x, y, [
    { input: 'Name', value: folder.name, done: (name) => { folder.name = name; folder.named = true; keep(); } },
    null,
    { label: 'Check now', icon: 'reload', run: () => refresh(folder.source, folder.scope) },
    { label: 'Mark all as seen', icon: 'check', disabled: !news.entries.some((entry) => isNew(folder, entry)), run: () => { see(folder, news.entries.map((entry) => entry.id)); keep(); } },
    { label: 'Show up to', icon: 'text', items: [5, 8, 15, 30].map((limit) => ({ label: `${limit}`, checked: (folder.limit ?? 8) === limit, run: () => { folder.limit = limit; keep(); } })) },
    folder.gone.length > 0 && { label: 'Bring back hidden ones', icon: 'undo', run: () => { folder.gone = []; keep(); } },
    news.home && { label: `Open ${folder.source === 'feeds' ? 'the site' : SOURCES[folder.source].name}`, icon: 'newtab', run: () => newTab(news.home) },
    null,
    { label: 'Move up', icon: 'up', disabled: at <= 0, run: () => swap(-1) },
    { label: 'Move down', icon: 'down', disabled: at >= here.length - 1, run: () => swap(1) },
    null,
    { label: 'Delete folder', icon: 'trash', danger: true, run: () => remove(folder) },
  ]);
}

function rowMenu(folder, entry, tab, x, y, row) {
  menu(x, y, [
    { label: 'Open', icon: 'tab', run: () => open(folder, entry) },
    { label: 'Open in background', icon: 'behind', disabled: !!tab, run: () => open(folder, entry, true) },
    { label: 'Open over this page', icon: 'expand', run: () => { see(folder, [entry.id]); keep(); openGlance(entry.url, current()?.id ?? null, placeOf(row)); } },
    { label: 'Copy address', icon: 'link', run: () => copy(tab?.url ?? entry.url, 'Address copied', 'link') },
    null,
    tab && { label: 'Move out to your tabs', icon: 'move', run: () => { delete tab.live; keep(); changed(); } },
    tab ? { label: 'Close', icon: 'close', run: () => closeTab(tab.id) } : { label: 'Hide', icon: 'close', run: () => dismiss(folder, entry) },
  ]);
}

// ---------- Drawing ----------

const GLYPHS = { mail: 'mail', feed: 'feed', pull: 'pull', draft: 'draft', merged: 'merged', issue: 'issue', closed: 'issue' };

function makeHead() {
  const row = document.createElement('div');
  row.className = 'live-head';
  row.innerHTML = `<span class="turn">${icons.chevron}</span><span class="name"></span><span class="count"></span>`;
  row.addEventListener('click', () => {
    const { folder } = row;
    folder.open = !folder.open;
    // Shutting it is saying you've looked.
    if (!folder.open) see(folder, list(folder.source, folder.scope).entries.map((entry) => entry.id));
    keep();
  });
  row.addEventListener('contextmenu', (event) => {
    event.preventDefault();
    event.stopPropagation();
    folderMenu(row.folder, event.clientX, event.clientY);
  });
  return row;
}

function updateHead(row, { folder }) {
  row.folder = folder;
  row.classList.toggle('open', folder.open);
  const news = list(folder.source, folder.scope);
  const entries = news.entries.filter((entry) => !folder.gone.includes(entry.id));
  const arrived = entries.filter((entry) => isNew(folder, entry)).length;
  row.querySelector('.name').textContent = folder.name;
  const count = row.querySelector('.count');
  count.textContent = arrived ? `${arrived} new` : !folder.open && entries.length ? `${entries.length}` : '';
  count.classList.toggle('fresh', arrived > 0);
  row.title = news.at ? `${SOURCES[folder.source].name}, checked at ${new Date(news.at).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })}` : SOURCES[folder.source].name;
}

function makeRow() {
  const row = document.createElement('div');
  row.className = 'tab live';
  row.innerHTML = `<span class="face"></span><span class="label"></span><span class="side"><span class="age"></span><button class="mini close">${icons.close}</button><span class="glanced" data-do="glance" hidden>${icons.glanced}</span></span>`;
  row.addEventListener('click', (event) => {
    const { folder, entry, tab } = row.item;
    if (event.target.closest('.close')) return dismiss(folder, entry, tab);
    if (event.altKey) {
      see(folder, [entry.id]);
      keep();
      return openGlance(entry.url, current()?.id ?? null, placeOf(row));
    }
    open(folder, entry, event.ctrlKey);
  });
  row.addEventListener('auxclick', (event) => {
    const { folder, entry, tab } = row.item;
    if (event.button !== 1) return;
    event.preventDefault();
    if (tab) closeTab(tab.id);
    else open(folder, entry, true);
  });
  row.addEventListener('contextmenu', (event) => {
    event.preventDefault();
    event.stopPropagation();
    const { folder, entry, tab } = row.item;
    rowMenu(folder, entry, tab, event.clientX, event.clientY, row);
  });
  // What its card shows: see card.js. A tab that's open is already there to be looked at.
  row.about = () => ({ source: row.item.folder.source, entry: row.item.entry, folder: { open: (entry) => open(row.item.folder, entry) } });
  return row;
}

function updateRow(row, item) {
  const { folder, entry, tab } = item;
  row.item = item;
  row.dataset.liveEntry = item.id;
  row.classList.toggle('active', !!tab && tab.id === space()?.active);
  row.classList.toggle('opened', !!tab);
  row.classList.toggle('asleep', !!tab && !tab.loaded);
  row.classList.toggle('fresh', isNew(folder, entry));
  const slot = row.querySelector('.face');
  if (tab && (tab.loaded || tab.icon)) face(slot, tab);
  else if (slot.dataset.face !== `live:${entry.state}`) {
    slot.dataset.face = `live:${entry.state}`;
    slot.innerHTML = `<span class="glyph" data-state="${GLYPHS[entry.state] ? entry.state : ''}">${icons[GLYPHS[entry.state] ?? 'tab']}</span>`;
  }
  const title = tab?.loaded ? titleOf(tab) : entry.title;
  const label = row.querySelector('.label');
  const from = entry.state === 'mail' && !tab?.loaded ? entry.from : '';
  if (label.dataset.said !== `${from}|${title}`) {
    label.dataset.said = `${from}|${title}`;
    label.replaceChildren(...(from ? [Object.assign(document.createElement('span'), { className: 'from', textContent: from }), ' '] : []), title);
  }
  row.querySelector('.age').textContent = ago(entry.time);
  sayGlance(row, tab ? [tab.id] : []);
  row.querySelector('.close').title = tab ? 'Close tab (Ctrl+W)' : 'Hide from this folder';
}

/** A line that says how things stand, when there are no rows to show: what it says, and what a
 *  click on it does. */
function noteFor(folder, rows) {
  const news = list(folder.source, folder.scope);
  const { name } = SOURCES[folder.source];
  if (!isOn(folder.source)) return folder.open && { text: 'Turned off in Settings', run: () => newTab(`${INTERNAL}settings.html#live`) };
  if (news.error === 'signin') return { text: `Sign in to ${name}`, run: () => newTab(signIn(folder.source, folder.scope)) };
  if (news.error === 'nofeed') return { text: 'No feed at that address', run: (x, y) => folderMenu(folder, x, y) };
  if (rows || !folder.open) return null;
  if (news.error === 'odd' && !news.loading) return { text: 'Couldn\u2019t read the answer. Try again', run: () => refresh(folder.source, folder.scope) };
  if (news.error) return { text: news.loading ? 'Trying again\u2026' : 'No answer. Try again', run: () => refresh(folder.source, folder.scope) };
  if (!news.at) return { text: 'Looking\u2026' };
  return { text: { gmail: 'No unread mail', outlook: 'No unread mail', feeds: 'No posts' }[folder.source] ?? 'Nothing open' };
}

function makeNote() {
  const row = document.createElement('div');
  row.className = 'live-note';
  row.addEventListener('click', (event) => row.run?.(event.clientX, event.clientY));
  return row;
}

let drawn = '';

/** Draws the folders. As with the tabs, what changes slides, and what comes and goes fades. */
export function draw() {
  if (!S.ready || hold.on) return;
  const items = [];
  for (const folder of foldersHere()) {
    const rows = rowsOf(folder);
    items.push({ id: `h:${folder.id}`, kind: 'head', folder });
    for (const row of rows) items.push({ id: `r:${folder.id}:${row.entry.id}`, kind: 'row', folder, ...row });
    const note = noteFor(folder, rows.length);
    if (note) items.push({ id: `n:${folder.id}`, kind: 'note', folder, note });
  }
  const shape = `${S.space}|${items.map((item) => item.id).join('|')}`;
  const was = drawn;
  drawn = shape;
  const have = new Map([...box.children].map((element) => [element.dataset.key, element]));
  const made = [];
  const lay = () => {
    let before = null;
    for (const item of items) {
      let element = have.get(item.id);
      if (element) have.delete(item.id);
      else {
        element = { head: makeHead, row: makeRow, note: makeNote }[item.kind]();
        element.dataset.key = item.id;
        made.push(element);
      }
      if (item.kind === 'head') updateHead(element, item);
      else if (item.kind === 'row') updateRow(element, item);
      else {
        element.textContent = item.note.text;
        element.run = item.note.run;
        element.classList.toggle('acts', !!item.note.run);
      }
      const wanted = before ? before.nextSibling : box.firstChild;
      if (element !== wanted) box.insertBefore(element, wanted);
      before = element;
    }
    for (const element of have.values()) element.remove();
  };
  if (shape === was) return lay();
  if (still() || was.split('|')[0] !== S.space) return lay();
  const left = [...box.children].filter((element) => !items.some((item) => item.id === element.dataset.key)).map((element) => ({ element, at: element.getBoundingClientRect() }));
  const sight = $('lists').getBoundingClientRect();
  const around = [...$('essentials').children, ...$('pinned').children, ...$('tabs').children, ...[...$('lists').children].filter((each) => each !== box && !each.classList.contains('list'))];
  slide([...box.children, ...around].filter((each) => !each.hidden), lay);
  for (const element of made) arrive(element);
  for (const { element, at } of left) if (at.top >= sight.top - 1 && at.bottom <= sight.bottom + 1) depart(element, at, $('app'));
}

// ---------- Looking ----------

let timer = 0;

/** Asks for what's due, and sets the timer for what's due next. With no folders there's no timer;
 *  and with the window out of sight nothing is asked until it's back. */
function look() {
  clearTimeout(timer);
  if (!S.ready || document.hidden) return;
  const every = (Number(choices().every) || EVERY) * MINUTE;
  let next = Infinity;
  for (const folder of foldersHere()) {
    if (!isOn(folder.source)) continue;
    const news = list(folder.source, folder.scope);
    if (!news.loading && Date.now() - news.tried >= every) refresh(folder.source, folder.scope, 0, news.tried ? 'timer' : 'look');
    next = Math.min(next, news.tried + every);
  }
  if (next < Infinity) timer = setTimeout(look, Math.max(1_000, next - Date.now()));
}
document.addEventListener('visibilitychange', look);

/** What a folder learns from its list: what it has seen, what a feed is called and where it is. */
function take(folder) {
  const news = list(folder.source, folder.scope);
  if (news.loading || news.error || !news.at) return;
  // What was there when the folder was made isn't news.
  if (!folder.primed) {
    folder.primed = true;
    see(folder, news.entries.map((entry) => entry.id));
  }
  if (news.site) folder.site = news.site;
  if (folder.source === 'feeds' && news.title && !folder.named) {
    folder.name = news.title;
    folder.named = true;
  }
  if (news.scope && news.scope !== folder.scope) {
    rename(folder.source, folder.scope, news.scope);
    folder.scope = news.scope;
  }
  saveFolders();
}

onNews((source, scope) => {
  if (source === null) return look();
  for (const folder of S.liveFolders) if (folder.source === source && folder.scope === scope) take(folder);
  draw();
});

let showing = null;
let every = null;
watch(() => {
  if (!S.ready) return;
  // A workspace that's been deleted takes its folders with it.
  const left = S.liveFolders.filter((folder) => S.spaces.some((each) => each.id === folder.space));
  if (left.length !== S.liveFolders.length) {
    S.liveFolders = left;
    saveFolders();
  }
  draw();
  // Back in a workspace, its folders catch up.
  if (showing !== S.space || every !== choices().every) {
    const first = showing === null;
    showing = S.space;
    every = choices().every;
    if (first) timer = setTimeout(look, 1_500);
    else look();
  }
});

on('init', async () => {
  const kept = await ask('store.get', { key: 'live' });
  if (kept?.v === 1 && Array.isArray(kept.folders)) S.liveFolders = [...kept.folders.map((folder) => ({ seen: [], gone: [], ...folder })), ...S.liveFolders];
  changed();
});


