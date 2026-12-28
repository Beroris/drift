// AI tools in Drift: their own tabs in the sidebar, and the cards that ask the owner. The host
// decides what a tool may do and keeps it to that: see agents.rs. This side only shows how things
// stand and says what the owner chose.
//
// A tool's tabs are listed under its name, below the workspace's tabs, for as long as it has any,
// and are kept with no workspace and no session. A tab of the owner's that a tool has been given
// carries a quiet mark, and pressing the mark takes it back.
//
// It's loaded only once AI tools are on: see app.js.

import { send, on } from './host.js';
import { S, watch, changed, aiTab, wake, closeTab, showing, veiled, space, titleOf, arrange, isEssential, glanceOf, newTab, navigate, activate, marked, hadMinis, spaceOf, jarOf } from './model.js';
import { isMini, miniAt } from './mini.js';
import { $, face, makeRow, updateRow, report } from './view.js';
import { icons } from './icons.js';
import { leave, stay } from './motion.js';

/** How things stand, as the host last said: { on, clients: [{ client, name, program, allowed,
 *  tabs, shared }], asks: [{ request, client, name, program, reason, site, words }] }. */
S.ai = { on: false, clients: [], asks: [] };

/** What's waiting for the owner, oldest first: { kind: 'hello', client, name, program } for a tool
 *  that wants to connect, { kind: 'ask', request, client, name, reason, site, words } for one that
 *  wants a tab, { kind: 'from', site, from } for a site whose files come from another address. One card shows at a time. */
let waiting = [];
/** What the owner has just answered, by its card's key, until the host says it's settled. */
const answered = new Set();
const keyOf = (each) => (each.kind === 'hello' ? `hello:${each.client}` : each.kind === 'from' ? `from:${each.site} ${each.from}` : each.kind === 'blocked' ? `blocked:${each.tab}` : each.kind === 'withheld' ? `withheld:${each.tab} ${each.file}` : `ask:${each.request}`);
/** The tab picked on the card that's out, by request. */
const chosen = new Map();
/** Pages that a file was kept back in, which are a tool's or were one, by id: where each was then, the page to
 *  open for the file, and the file's own address if it can be fetched by that. The card is out while the owner
 *  is looking at one. */
const stopped = new Map();
/** Tabs made only to fetch a file the owner asked for on the card, by id: how the file stands, once there's word. */
const fetching = new Map();
/** When what the card is about last changed. A page can start another file just as the owner presses, and a
 *  press meant for the one before doesn't count. */
let drawn = 0;
const SURE = 500;
/** Tabs being woken to be shared: id to request number. */
const waking = new Map();

on('ai', (message) => {
  S.ai = { on: !!message.on, clients: message.clients ?? [], asks: message.asks ?? [] };
  const open = [
    ...S.ai.clients.filter((client) => client.allowed === 'asking').map((client) => ({ kind: 'hello', client: client.client, name: client.name, program: client.program })),
    ...S.ai.asks.map((ask) => ({ kind: 'ask', ...ask })),
    ...(message.downloads?.asking ? [{ kind: 'from', ...message.downloads.asking }] : []),
  ];
  const keys = new Set(open.map(keyOf));
  for (const key of answered) if (!keys.has(key)) answered.delete(key);
  // The ones asked before keep their places, so the card that's out stays.
  const old = waiting.map(keyOf);
  const place = (each) => (old.indexOf(keyOf(each)) + 1 || Infinity);
  waiting = open.filter((each) => !answered.has(keyOf(each))).sort((a, b) => (place(a) === place(b) ? 0 : place(a) - place(b)));
  changed();
});

on('ai.open', (message) => aiTab(message.id, message.url, message.client));

on('ai.wake', (message) => wake(message.id));

on('ai.blocked', (message) => {
  if (!showing().includes(message.id)) return;
  const at = whereabouts(message);
  stopped.set(message.id, { at, url: at[0] });
  changed();
});

/** The page a file was kept back in, and what its tab says meanwhile. On a Mac that's the address of the file for
 *  a moment, until WebKit has gone back to the page's, so the host says which page it is. */
const whereabouts = ({ id, page }) => [page || addressOf(id), addressOf(id)];

const addressOf = (id) => S.tabs.get(id)?.url ?? miniAt(id);

/** Whether the owner is looking at a page: a tab's, a glance's or a mini window's. */
const seen = (id) => showing().includes(id) || S.glance?.id === id || !!miniAt(id);

const isWeb = (url) => /^https?:/i.test(url ?? '');

/** A page that a tool had has started a file. Whether that's the owner's doing or still the tool's can't be
 *  told, so it was kept back, and the card asks them. */
export function withheld({ id, url, page }) {
  // They have gone somewhere else in it since.
  if (!marked(id)) return;
  const at = whereabouts({ id, page });
  // One that only opened for the file is at no page of its own. There's the page before.
  const file = isWeb(url) ? url : '';
  stopped.set(id, { at, file, url: [...at, addressOf(S.tabs.get(id)?.from)].find((each) => isWeb(each) && each !== file) ?? at[0] });
  changed();
}

/** Fetches a file the owner has said is theirs, by its address and as a link of their own would: with that page's
 *  sign-ins, and with nothing of the page itself, which a tool may have changed. */
function fetchFor(id, file) {
  const tab = S.tabs.get(id);
  // One that only opened for the file, and never had a page, has nothing in it to keep.
  const bare = tab && !glanceOf(id) && (tab.popup || (tab.url === file && !tab.title));
  if (bare) navigate(id, file);
  const to = bare ? id : newTab(file, { behind: true, ...(tab && !glanceOf(id) && { into: spaceOf(id), jar: jarOf(tab) }) }).id;
  fetching.set(to, '');
}

// The tab a file was fetched in is left empty, so it goes once the file is over. Closed sooner, it could take the
// file with it.
on('download', ({ tab: id, state }) => {
  if (!fetching.has(id)) return;
  fetching.set(id, state);
  if (state === 'going' || state === 'paused') return;
  // An engine may start one that broke off again by itself.
  setTimeout(() => {
    if (fetching.get(id) !== state) return;
    fetching.delete(id);
    closeTab(id, { forget: true });
  }, state === 'failed' ? 5000 : 0);
});

// What the site sent instead was a page, or nothing at all: the owner sees which.
on('view', (message) => {
  if (!message.done || !fetching.has(message.id)) return;
  setTimeout(() => {
    if (fetching.get(message.id) !== '') return;
    fetching.delete(message.id);
    if (S.tabs.has(message.id)) activate(message.id);
  }, 1000);
});

/** An address short enough for the card, with the site whole: it's what the owner has to go by. */
function brief(address) {
  const { host, pathname } = new URL(address);
  const parts = pathname.split('/').filter(Boolean);
  return `${host}/${parts.length > 1 ? '\u2026/' : ''}${parts.at(-1) ?? ''}`;
}

// The tool has gone. A tab of its that the owner is looking at becomes the owner's.
on('ai.close', (message) => {
  const tab = S.tabs.get(message.id);
  if (!tab?.ai) return;
  if (showing().includes(tab.id)) return keep(tab);
  closeTab(tab.id, { forget: true });
});

on('ai.shared', (message) => {
  const tab = S.tabs.get(message.id);
  if (!tab) return;
  tab.lent = message.on ? message.name || 'an AI tool' : '';
  changed();
});

// A tool has done something in a tab that was shared with it, or in one that tab's page can reach. Its files are kept back from now on, until the
// owner has the page afresh, and so are those of what it leads to.
on('ai.had', ({ id }) => {
  const tab = S.tabs.get(id);
  if (tab) tab.had ||= 'lent';
  else if (isMini(id)) hadMinis.add(id);
  changed();
});

// A tab woken to be shared has its page now, once it has got to its address.
on('view', (message) => {
  const request = waking.get(message.id);
  if (request === undefined || !message.done) return;
  waking.delete(message.id);
  send('ai.answer', { request, tab: message.id });
});

/** Makes a tool's tab the owner's: it joins the workspace's tabs, and the tool no longer has it. */
function keep(tab) {
  delete tab.ai;
  tab.had = true;
  send('ai.gone', { id: tab.id, kept: true });
  arrange([tab.id], { list: 'tabs', index: Infinity }, space());
  changed();
}

// ---------- The sidebar ----------

const box = $('ai');

function drawGroups() {
  // Moved into a workspace's lists some other way, it's the owner's now.
  for (const tab of S.tabs.values()) if (tab.ai && (isEssential(tab.id) || S.spaces.some((each) => each.pinned.includes(tab.id) || each.tabs.includes(tab.id)))) keep(tab);
  // A tool with no tabs of its own has nothing to show here: Settings lists it, and can stop it.
  const own = (client) => (client.tabs ?? []).map((id) => S.tabs.get(id)).filter((tab) => tab?.ai);
  const groups = S.ai.on ? S.ai.clients.filter((client) => client.allowed === 'yes' && own(client).length) : [];
  box.hidden = !groups.length;
  const have = new Map([...box.children].map((group) => [group.dataset.client, group]));
  for (const client of groups) {
    const key = String(client.client);
    let group = have.get(key);
    have.delete(key);
    if (!group) {
      group = document.createElement('div');
      group.className = 'ai-group';
      group.dataset.client = key;
      group.innerHTML = `<div class="head ai-head"><span class="glyph">${icons.agent}</span><span class="name"></span><span class="rule"></span><button class="clear" data-do="stop" data-id="" title="Cut this tool off and close its tabs">Stop</button></div><div class="list"></div>`;
      group.querySelector('[data-do="stop"]').dataset.client = key;
    }
    box.append(group);
    const name = group.querySelector('.name');
    if (name.textContent !== client.name) name.textContent = client.name;
    group.title = client.program ? `${client.name}\n${client.program}` : client.name;
    const list = group.querySelector('.list');
    const rows = new Map([...list.children].map((row) => [row.dataset.id, row]));
    for (const tab of own(client)) {
      let row = rows.get(tab.id);
      rows.delete(tab.id);
      if (!row) {
        row = makeRow();
        row.dataset.id = tab.id;
      }
      list.append(row);
      updateRow(row, tab);
    }
    for (const row of rows.values()) row.remove();
  }
  for (const group of have.values()) group.remove();
}

// ---------- The cards ----------

const card = $('ai-card');

/** The owner's tabs that a tool may be given: ones with a web page or a file, in a workspace
 *  that isn't locked, that no tool has already. The ones showing come first, then the most
 *  recently used. */
function shareable() {
  const on = showing();
  return [...S.tabs.values()]
    .filter((tab) => !tab.ai && !tab.lent && !tab.held && !veiled(tab.id) && !glanceOf(tab.id) && /^(https?|file):/i.test(tab.url ?? ''))
    .sort((a, b) => (on.includes(b.id) - on.includes(a.id)) || (b.used ?? 0) - (a.used ?? 0));
}

/** The tab a request most likely means: one on the site it named, or with its words in the
 *  title, or else the one in front. Only ever said here, to the owner. */
function likely(tabs, { site, words }) {
  const wanted = String(site ?? '').toLowerCase().replace(/^https?:\/\//, '').replace(/\/.*$/, '');
  const said = String(words ?? '').toLowerCase().split(/\s+/).filter((word) => word.length > 2);
  const score = (tab) => {
    const where = (() => { try { return new URL(tab.url).host.toLowerCase(); } catch { return ''; } })();
    const title = titleOf(tab).toLowerCase();
    return (wanted && (where === wanted || where.endsWith(`.${wanted}`)) ? 4 : 0) + said.filter((word) => title.includes(word) || tab.url.toLowerCase().includes(word)).length;
  };
  const best = tabs.reduce((top, tab) => (score(tab) > score(top) ? tab : top), tabs[0]);
  return best?.id ?? null;
}

/** What the card is about now. Word of a stopped download comes last, and goes with its page. */
function front() {
  if (S.ai.on && waiting[0]) return waiting[0];
  for (const [id, { at, url, file }] of stopped) {
    const tab = S.tabs.get(id);
    // A tab that a page has opened is kept out of sight at first: see app.js.
    if (tab?.held) continue;
    // Gone, or somewhere else, or at the same place afresh.
    if ((!tab && !miniAt(id)) || !at.includes(addressOf(id)) || !marked(id)) stopped.delete(id);
    else if (seen(id)) return tab?.ai ? { kind: 'blocked', tab: id, url, name: S.ai.clients.find((client) => client.tabs.includes(id))?.name ?? 'an AI tool' } : { kind: 'withheld', tab: id, url, file };
  }
  return null;
}

function drawCard() {
  const now = front();
  if (!now) {
    chosen.clear();
    return card.hidden || leave(card, { done: () => { card.hidden = true; report(); } });
  }
  const key = keyOf(now);
  if (card.hidden || card.dataset.key !== key) drawn = performance.now();
  if (card.dataset.key !== key) {
    card.dataset.key = key;
    card.innerHTML = { hello: helloCard, ask: askCard, from: fromCard, blocked: blockedCard, withheld: withheldCard }[now.kind](now);
    if (now.kind !== 'withheld') card.querySelector('.who').textContent = now.kind === 'from' ? now.site : now.name;
    if (now.kind === 'from') card.querySelector('.where').textContent = now.from;
    if (now.kind === 'withheld' && now.file) {
      const file = card.querySelector('.file');
      file.textContent = brief(now.file);
      file.title = now.file;
    }
    if (now.kind === 'ask') {
      const why = card.querySelector('.why');
      why.textContent = now.reason ? `\u201c${now.reason}\u201d` : '';
      why.hidden = !now.reason;
    }
    card.title = now.program ?? '';
  }
  if (now.kind === 'ask') drawPicker(now);
  // Under the card that's out already, if there is one.
  const above = [$('offer'), $('update')].filter((other) => !other.hidden).map((other) => other.getBoundingClientRect().bottom);
  card.style.top = above.length ? `${Math.max(...above) + 8}px` : '';
  stay(card);
  card.hidden = false;
  report();
}

const helloCard = () => `<div class="top"><span class="glyph">${icons.agent}</span><span class="text"><b class="who"></b> wants to use Drift</span></div>`
  + '<p class="note">It gets tabs of its own, signed in as you are, and can ask you for one of yours. It can\u2019t see your other tabs, passwords or history.</p>'
  + '<div class="buttons"><button class="quiet" data-ai="no">Not now</button><button class="primary" data-ai="yes">Allow</button></div>';

const blockedCard = () => `<div class="top"><span class="glyph">${icons.agent}</span><span class="text">This tab belongs to <b class="who"></b></span></div>`
  + '<p class="note">Files don\u2019t download from an AI tool\u2019s tab when you press them. Open the page in a tab of your own to get it.</p>'
  + '<div class="buttons"><button class="quiet" data-ai="no">Dismiss</button><button class="primary" data-ai="yes">Open in my tabs</button></div>';

const withheldCard = ({ file }) => `<div class="top"><span class="glyph">${icons.agent}</span><span class="text"><b class="who">Is this download yours?</b></span></div>`
  + (file ? '<p class="file"></p>' : '')
  + `<p class="note">An AI tool has used this page or one linked to it, so it may have started the file. Drift held it back.${file ? '' : ' If you want it, open the page in a new tab and download it there.'}</p>`
  + `<div class="buttons"><button class="quiet" data-ai="no">Dismiss</button><button class="primary" data-ai="yes">${file ? 'Download' : 'Open in new tab'}</button></div>`;

const fromCard = () => `<div class="top"><span class="glyph">${icons.agent}</span><span class="text"><b class="who"></b> sends its files from <b class="who where"></b></span></div>`
  + '<div class="buttons"><button class="quiet" data-ai="no">Dismiss</button><button class="primary" data-ai="yes">Allow</button></div>';

const askCard = () => `<div class="top"><span class="glyph">${icons.agent}</span><span class="text"><b class="who"></b> asks for one of your tabs</span></div>`
  + '<p class="why"></p><div class="pick" role="listbox" aria-label="Your tabs"></div>'
  + '<p class="note">It can read and use that page until you take it back, or it goes to another site.</p>'
  + '<div class="buttons"><button class="quiet" data-ai="no">Don\u2019t share</button><button class="primary" data-ai="yes">Share</button></div>';

function drawPicker(now) {
  const tabs = shareable();
  if (!chosen.has(now.request) || !tabs.some((tab) => tab.id === chosen.get(now.request))) chosen.set(now.request, likely(tabs, now));
  const pick = card.querySelector('.pick');
  const rows = new Map([...pick.children].map((row) => [row.dataset.tab, row]));
  for (const tab of tabs) {
    let row = rows.get(tab.id);
    rows.delete(tab.id);
    if (!row) {
      row = document.createElement('button');
      row.className = 'choice';
      row.dataset.tab = tab.id;
      row.setAttribute('role', 'option');
      row.innerHTML = '<span class="face"></span><span class="label"></span>';
    }
    pick.append(row);
    face(row.querySelector('.face'), { ...tab, loading: false });
    const label = row.querySelector('.label');
    if (label.textContent !== titleOf(tab)) label.textContent = titleOf(tab);
    row.title = tab.url;
    row.setAttribute('aria-selected', String(chosen.get(now.request) === tab.id));
  }
  for (const row of rows.values()) row.remove();
  if (!tabs.length && !pick.querySelector('.none')) pick.innerHTML = '<p class="none">No tab can be shared: it needs a web page, and locked workspaces are left out.</p>';
  if (tabs.length) pick.querySelector('.none')?.remove();
  card.querySelector('[data-ai="yes"]').disabled = !chosen.get(now.request);
}

card.addEventListener('click', (event) => {
  const now = front();
  if (!now) return;
  const row = event.target.closest('[data-tab]');
  if (row) {
    chosen.set(now.request, row.dataset.tab);
    return changed();
  }
  const what = event.target.closest('[data-ai]')?.dataset.ai;
  if (!what) return;
  if (now.kind === 'blocked' || now.kind === 'withheld') {
    // Only what the card says now, and has said long enough to be read.
    if (what === 'yes' && now.kind === 'withheld' && (card.dataset.key !== keyOf(now) || performance.now() - drawn < SURE)) return;
    stopped.delete(now.tab);
    if (what === 'yes') now.file ? fetchFor(now.tab, now.file) : newTab(now.url);
    return changed();
  }
  waiting.shift();
  answered.add(keyOf(now));
  if (now.kind === 'hello') send('ai.allow', { client: now.client, yes: what === 'yes', remember: what === 'yes' });
  else if (now.kind === 'from') send('ai.from', { site: now.site, from: now.from, yes: what === 'yes' });
  else {
    const id = what === 'yes' ? chosen.get(now.request) : null;
    const tab = id && S.tabs.get(id);
    // A tab whose page was let go is loaded again first, out of sight.
    if (tab && !tab.loaded) {
      waking.set(id, now.request);
      wake(id);
    } else send('ai.answer', { request: now.request, tab: id || null });
  }
  changed();
});

watch(drawGroups);
watch(drawCard);
// The other cards coming and going move this one.
const moved = new MutationObserver(() => !card.hidden && drawCard());
for (const other of ['offer', 'update']) moved.observe($(other), { attributeFilter: ['hidden'] });

// Now that it can be shown, tools are let in.
send('ai.state');
