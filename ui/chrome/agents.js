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
import { S, watch, changed, aiTab, wake, closeTab, showing, veiled, space, titleOf, there, arrange, isEssential, glanceOf, newTab, navigate, activate, marked, hadMinis, spaceOf, jarOf, under } from './model.js';
import { isMini, miniAt, miniFrom } from './mini.js';
import { $, face, makeRow, updateRow, report, toast } from './view.js';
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
const keyOf = (each) => (each.kind === 'hello' ? `hello:${each.client}` : each.kind === 'from' ? `from:${each.site} ${each.from}` : each.kind === 'blocked' ? `blocked:${each.tab}` : each.kind === 'withheld' ? `withheld:${each.tab} ${each.url} ${each.file}` : `ask:${each.request}`);
/** The tab picked on the card that's out, by request, and where it was then: { id, at }, or null for none. */
const chosen = new Map();
/** Pages that a file was kept back in and are a tool's own, by id: where each was then, and what to open for it. */
const blocked = new Map();
/** Files kept back in the owner's pages that a tool had, by the page's id, oldest first: { url, file }, the page
 *  to open for each and its own address, or '' if it can't be fetched by that. The card is out while the owner is
 *  looking at such a page, and asks about one after another. They're kept wherever the page goes: if it could
 *  end the question by going on, it could have another file in the card just as the owner presses. */
const stopped = new Map();
/** How many files a page can have the card ask about. */
const MOST = 5;
/** When the card came out, or last changed what it asks or where its buttons are. A press meant for whatever was
 *  there just before doesn't count, be it another card or the page under it. */
let drawn = 0;
const SURE = 500;
/** Tabs being woken to be shared, by id: { request, at }, with where each was when it was picked. */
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
  blocked.set(message.id, { at, url: at[0] });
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
  const file = isWeb(url) ? url : '';
  // The one that's asked about stays until it's answered. So does the newest, which the owner may just have pressed.
  const files = stopped.get(id) ?? [];
  if (!files.some((each) => each.file === file)) {
    if (files.length >= MOST) files.splice(1, 1);
    // One that only opened for the file is at no page of its own. There's the page before.
    const at = whereabouts({ id, page });
    files.push({ file, url: [...at, addressOf(S.tabs.get(id)?.from)].find((each) => isWeb(each) && each !== file) ?? at[0] });
  }
  stopped.set(id, files);
  changed();
}

/** Where a tab goes that has to do with a page, and whose sign-ins it has: a glance has those of the page under
 *  it, and a mini window those of the tab that opened it. */
function beside(id) {
  const home = under(isMini(id) ? miniFrom(id) : id);
  const whose = S.tabs.get(id) ?? S.tabs.get(home);
  return whose ? { into: spaceOf(home), jar: jarOf(whose) } : {};
}

/** Whether a tab has nothing in it. An engine can call such a one by its address. */
const empty = (tab) => !tab.title || tab.title === 'about:blank' || (tab.title.includes('/') && tab.url.includes(tab.title));

/** Fetches a file the owner has said is theirs, by its address and as a link of their own would: with that page's
 *  sign-ins, and with nothing of the page itself, which a tool may have changed. */
function fetchFor(id, file) {
  let tab = S.tabs.get(id);
  // One that only opened for the file, and never had a page, has nothing in it to keep.
  if (tab && !glanceOf(id) && (tab.popup || (tab.url === file && empty(tab)))) navigate(id, file);
  else tab = newTab(file, { behind: true, ...beside(id) });
  // The tab is left empty by the file, and goes with it. This is how the file stands, once there's word.
  tab.fetching = '';
  tab.fetchedFor = id;
}

on('download', ({ tab: id, state }) => {
  const tab = S.tabs.get(id);
  if (tab?.fetching === undefined) return;
  tab.fetching = state;
  if (state === 'going' || state === 'paused') return;
  // Closed sooner, it could take the file with it, and an engine may start one that broke off again by itself.
  setTimeout(() => {
    if (S.tabs.get(id) !== tab || tab.fetching !== state) return;
    delete tab.fetching;
    // A page has come as well, and the owner is looking at it.
    if (empty(tab) || !showing().includes(id)) closeTab(id, { forget: true, quiet: true });
  }, state === 'failed' ? 15000 : 0);
});

// What the site sent instead was a page, or nothing at all. The owner sees which, if they're still where they
// asked for it, and otherwise the tab waits in the list.
on('view', (message) => {
  const tab = S.tabs.get(message.id);
  if (!message.done || tab?.fetching === undefined) return;
  setTimeout(() => {
    if (S.tabs.get(message.id) !== tab || tab.fetching !== '') return;
    delete tab.fetching;
    if ((showing().includes(tab.fetchedFor) || S.glance?.id === tab.fetchedFor) && !veiled(tab.id)) activate(tab.id);
  }, 1000);
});

/** What's left of an address after its site, short enough for the card. The end stays, which says what kind of
 *  file it is. */
function rest(address) {
  const { pathname, search } = new URL(address);
  const all = pathname + search;
  return all.length > 80 ? `${all.slice(0, 36)}\u2026${all.slice(-40)}` : all;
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

// A tool has done something in a tab that was shared with it, or in one that tab's page can reach. Its files
// are kept back from now on, until the owner has the page afresh, and so are those of what it leads to.
on('ai.had', ({ id }) => {
  const tab = S.tabs.get(id);
  if (tab) tab.had ||= 'lent';
  else if (isMini(id)) hadMinis.add(id);
  changed();
});

// A tab woken to be shared has its page now, once it has got to its address.
on('view', (message) => {
  const { request, at } = waking.get(message.id) ?? {};
  if (request === undefined || !message.done) return;
  waking.delete(message.id);
  if (siteOf(S.tabs.get(message.id)?.url) !== siteOf(at)) toast('That tab went to another site, so it wasn\u2019t shared', 5000, 'close');
  send('ai.answer', { request, tab: message.id, at });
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
    .filter((tab) => !tab.ai && !tab.lent && !tab.held && !veiled(tab.id) && !glanceOf(tab.id) && /^(https?|file):/i.test(there(tab)))
    .sort((a, b) => (on.includes(b.id) - on.includes(a.id)) || (b.used ?? 0) - (a.used ?? 0));
}

/** Its address is put as the engine would put it, for the host to compare. */
const picking = (tab) => (tab ? { id: tab.id, at: siteOf(there(tab)) && new URL(there(tab)).href } : null);

/** What a tab is shared for: it ends when it goes to another. */
function siteOf(url) {
  try {
    const { origin, href } = new URL(url);
    // A file is a site of its own.
    return /^https?:/.test(href) ? origin : href.split(/[?#]/)[0];
  } catch { return ''; }
}

/** The tab a request most likely means: one on the site it named, or with its words in the
 *  title, or else the one in front. Only ever said here, to the owner. */
function likely(tabs, { site, words }) {
  const wanted = String(site ?? '').toLowerCase().replace(/^https?:\/\//, '').replace(/\/.*$/, '');
  const said = String(words ?? '').toLowerCase().split(/\s+/).filter((word) => word.length > 2);
  const score = (tab) => {
    const where = (() => { try { return new URL(there(tab)).host.toLowerCase(); } catch { return ''; } })();
    const title = titleOf(tab).toLowerCase();
    return (wanted && (where === wanted || where.endsWith(`.${wanted}`)) ? 4 : 0) + said.filter((word) => title.includes(word) || there(tab).toLowerCase().includes(word)).length;
  };
  const best = tabs.reduce((top, tab) => (score(tab) > score(top) ? tab : top), tabs[0]);
  return picking(best);
}

/** What the card is about now. Word of a stopped download comes last, and goes with its page. */
function front() {
  if (S.ai.on && waiting[0]) return waiting[0];
  for (const [id, { at, url }] of blocked) {
    const tab = S.tabs.get(id);
    // Gone, the owner's now, or somewhere else.
    if (!tab?.ai || !at.includes(tab.url)) blocked.delete(id);
    else if (seen(id)) return { kind: 'blocked', tab: id, url, name: S.ai.clients.find((client) => client.tabs.includes(id))?.name ?? 'an AI tool' };
  }
  for (const [id, files] of stopped) {
    const tab = S.tabs.get(id);
    // A tab that a page has opened is kept out of sight at first: see app.js.
    if (tab?.held) continue;
    // Gone, or a page of the owner's own by now.
    if ((!tab && !miniAt(id)) || !marked(id)) stopped.delete(id);
    else if (seen(id)) return { kind: 'withheld', tab: id, ...files[0] };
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
    if (now.kind === 'withheld') card.querySelector('.used').textContent = isWeb(now.url) ? `a page on ${new URL(now.url).host}` : 'this page';
    if (now.kind === 'withheld' && now.file) {
      card.querySelector('.site').textContent = new URL(now.file).host;
      card.querySelector('.rest').textContent = rest(now.file);
      card.querySelector('.file').title = now.file;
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
  // In whole pixels, so that it reads back as it was put.
  const top = above.length ? `${Math.round(Math.max(...above) + 8)}px` : '';
  if (card.style.top !== top) {
    card.style.top = top;
    drawn = performance.now();
  }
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

const withheldCard = ({ file, url }) => `<div class="top"><span class="glyph">${icons.agent}</span><span class="text"><b class="who">Is this download yours?</b></span></div>`
  + (file ? '<p class="file"><span class="site"></span><span class="rest"></span></p>' : '')
  + `<p class="note">An AI tool has used <span class="used"></span> or one linked to it, so it may have started the file. Drift held it back.${file ? '' : ' If you want it, open the page in a new tab and download it there.'}</p>`
  + `<div class="buttons"><button class="quiet" data-ai="no">Dismiss</button>${file && url !== file ? '<button class="quiet" data-ai="page">Open page</button>' : ''}<button class="primary" data-ai="yes">${file ? 'Download' : 'Open in new tab'}</button></div>`;

const fromCard = () => `<div class="top"><span class="glyph">${icons.agent}</span><span class="text"><b class="who"></b> sends its files from <b class="who where"></b></span></div>`
  + '<div class="buttons"><button class="quiet" data-ai="no">Dismiss</button><button class="primary" data-ai="yes">Allow</button></div>';

const askCard = () => `<div class="top"><span class="glyph">${icons.agent}</span><span class="text"><b class="who"></b> asks for one of your tabs</span></div>`
  + '<p class="why"></p><div class="pick" role="listbox" aria-label="Your tabs"></div>'
  + '<p class="note">It can read and use that page until you take it back, or it goes to another site.</p>'
  + '<div class="buttons"><button class="quiet" data-ai="no">Don\u2019t share</button><button class="primary" data-ai="yes">Share</button></div>';

function drawPicker(now) {
  const tabs = shareable();
  const pick = card.querySelector('.pick');
  const listed = () => [...pick.children].map((row) => `${row.dataset.tab} ${row.dataset.site}`).join();
  const were = listed();
  const fresh = !chosen.has(now.request);
  if (fresh) chosen.set(now.request, likely(tabs, now));
  // The one that was picked can't be shared any more, or has gone to another site, which isn't the page they
  // meant. They pick again: it's never done for them.
  else {
    const picked = chosen.get(now.request);
    if (picked && !tabs.some((tab) => tab.id === picked.id && siteOf(there(tab)) === siteOf(picked.at))) chosen.set(now.request, null);
  }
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
      // Below the others, which keep their places while the card is out.
      pick.append(row);
    }
    face(row.querySelector('.face'), { ...tab, loading: false });
    const label = row.querySelector('.label');
    if (label.textContent !== titleOf(tab)) label.textContent = titleOf(tab);
    row.title = there(tab);
    row.dataset.site = siteOf(there(tab));
    row.setAttribute('aria-selected', String(chosen.get(now.request)?.id === tab.id));
  }
  for (const row of rows.values()) row.remove();
  if (!tabs.length && !pick.querySelector('.none')) pick.innerHTML = '<p class="none">No tab can be shared: it needs a web page, and locked workspaces are left out.</p>';
  if (tabs.length) pick.querySelector('.none')?.remove();
  card.querySelector('[data-ai="yes"]').disabled = !chosen.get(now.request);
  if (listed() !== were) drawn = performance.now();
  // What's picked for them is there to be seen.
  if (fresh) requestAnimationFrame(() => pick.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' }));
}

card.addEventListener('click', (event) => {
  const now = front();
  // Only what the card says now, and said long enough before the press to be read. When the press was made goes by
  // the engine's word, for one that has had to wait, unless that's by some other clock.
  const by = performance.now();
  const made = event.timeStamp <= by && event.timeStamp > by - 10000 ? event.timeStamp : by;
  if (!now || card.dataset.key !== keyOf(now) || made - drawn < SURE) return;
  const row = event.target.closest('[data-tab]');
  if (row) {
    chosen.set(now.request, picking(S.tabs.get(row.dataset.tab)));
    return changed();
  }
  const what = event.target.closest('[data-ai]')?.dataset.ai;
  if (!what) return;
  if (now.kind === 'blocked') {
    blocked.delete(now.tab);
    if (what === 'yes') newTab(now.url);
    return changed();
  }
  if (now.kind === 'withheld') {
    const files = stopped.get(now.tab);
    files.shift();
    if (!files.length || what === 'page') stopped.delete(now.tab);
    if (what === 'yes' && now.file) fetchFor(now.tab, now.file);
    else if (what !== 'no') newTab(now.url, beside(now.tab));
    return changed();
  }
  waiting.shift();
  answered.add(keyOf(now));
  if (now.kind === 'hello') send('ai.allow', { client: now.client, yes: what === 'yes', remember: what === 'yes' });
  else if (now.kind === 'from') send('ai.from', { site: now.site, from: now.from, yes: what === 'yes' });
  else {
    const { id, at } = (what === 'yes' && chosen.get(now.request)) || {};
    const tab = id && S.tabs.get(id);
    // A tab whose page was let go is loaded again first, out of sight.
    if (tab && !tab.loaded) {
      waking.set(id, { request: now.request, at });
      wake(id);
    } else send('ai.answer', { request: now.request, tab: id || null, at });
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
