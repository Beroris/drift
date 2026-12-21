// The card beside a pinned tab or an essential that shows what's new there: unread mail, the day
// ahead, pull requests, a site's latest posts. An entry opens over the page, as a Glance, or in
// the tab itself, or in a new one.
//
// It only comes up once the pointer has settled on a tab, never for one passing over the list,
// and it stays while the pointer travels across to it. Nothing is asked of a service before then.

import { S, current, keeps, openGlance, navigate, activate, newTab, watch, INTERNAL } from './model.js';
import { $, hold, hush, reportWhileMoving, report } from './view.js';
import { icons } from './icons.js';
import { GLIDE, leave, stay, still, highlight, placeOf } from './motion.js';
import { menu, menuOpen } from './menu.js';
import { SOURCES, choices, choose, isOn, isSetUp, isRefused, isDiary, signIn, standsFor, list, refresh, onNews, ago, until } from './live.js';
import { saw } from './news.js';

/** How long the pointer rests on a tab before its card comes: with none open, and with one. */
const SETTLE = 340;
const NEXT = 110;
/** An offer to turn a source on waits longer: it's never what the pointer came for. */
const OFFER = 800;
/** How long the card waits for the pointer to come back, and for news before it opens without. */
const AWAY = 240;
/** And when it was the card that shrank away from under the pointer, not the pointer that left. */
const SHRANK = 3_000;
const WAIT = 500;
/** How many letters are shown before the rest wait behind a button, when there are events too. */
const LETTERS = 3;
/** News younger than this is shown as it is. */
const FRESH = 45_000;

const sidebar = $('sidebar');
const card = Object.assign(document.createElement('div'), { id: 'card', hidden: true });
card.setAttribute('role', 'dialog');
card.dataset.cover = '';
document.body.append(card);

/** What the card is about: { element, key, source, scope, tab, entry, offer }. */
let shown = null;
/** What the pointer is on, while its card is still to come. */
let aimed = null;
let opening = 0;
let closing = 0;
let ticking = 0;
let shrank = 0;

export const cardOpen = () => !!shown;

const make = (what, text, ...children) => {
  const [tag, ...classes] = what.split('.');
  const made = document.createElement(tag || 'div');
  made.className = classes.join(' ');
  if (text) made.textContent = text;
  made.append(...children.filter(Boolean));
  return made;
};
const glyph = (name) => {
  const made = make('span.glyph');
  made.innerHTML = icons[name] ?? '';
  return made;
};
const button = (icon, title, run) => {
  const made = make('button.icon');
  made.innerHTML = icons[icon] ?? '';
  made.title = title;
  made.addEventListener('click', (event) => {
    event.stopPropagation();
    run(event);
  });
  return made;
};

// ---------- Opening an entry ----------

const WAYS = { glance: 'Open over this page', tab: 'Open in its tab', new: 'Open in a new tab' };

/** Opens an address from the card. `tab` is the pinned tab it's about, if there is one, and `row`
 *  what was clicked, which is where a glance comes out of. */
export function openFrom(url, how, tab, row) {
  const origin = placeOf(row);
  close(true);
  if (!url) return;
  // An essential is in every workspace: the new tab joins the one that's showing.
  if (how === 'new') newTab(url);
  else if (how === 'tab' && tab && S.tabs.has(tab.id)) {
    navigate(tab.id, url);
    activate(tab.id);
  } else openGlance(url, current()?.id ?? tab?.id ?? null, origin);
}

const usual = () => (Object.hasOwn(WAYS, choices().opens ?? '') ? choices().opens : 'glance');

/** Makes a row open its entry: a click the usual way, the middle button in a new tab, and the
 *  other ways on a right click. */
function opens(row, url, tab) {
  if (!url) return;
  row.classList.add('opens');
  row.addEventListener('click', (event) => openFrom(url, event.ctrlKey ? 'new' : event.altKey ? 'glance' : usual(), tab, row));
  row.addEventListener('auxclick', (event) => event.button === 1 && openFrom(url, 'new', tab));
  row.addEventListener('contextmenu', (event) => {
    event.preventDefault();
    const ways = Object.keys(WAYS).filter((how) => how !== 'tab' || tab);
    const pictures = { glance: 'expand', tab: 'tab', new: 'newtab' };
    menu(event.clientX, event.clientY, ways.map((how) => ({ label: WAYS[how], icon: pictures[how], run: () => openFrom(url, how, tab, row) })), { onClose: () => linger() });
  });
  // The two ways that aren't the usual one, where the age was.
  const others = Object.keys(WAYS).filter((how) => how !== usual() && (how !== 'tab' || tab));
  const ways = make('span.ways', '', ...others.map((how) => button({ glance: 'expand', tab: 'tab', new: 'newtab' }[how], WAYS[how], () => openFrom(url, how, tab, row))));
  row.append(ways);
}

// ---------- What's in it ----------

const clockTime = (time) => new Date(time).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });

/** One entry of a mail or a feed: who, when, what, and the first of what it says. */
function letter(entry, tab, whole) {
  const row = make('div.entry', '');
  const who = entry.from || (entry.state === 'feed' ? '' : entry.repo);
  if (who) row.append(make('div.top', '', make('span.who', who), make('span.age', ago(entry.time))));
  row.append(make('div.what', '', make('span.title', entry.title), !who && make('span.age', ago(entry.time))));
  if (entry.text) row.append(make('div.said', entry.text));
  row.classList.toggle('whole', !!whole);
  opens(row, entry.url, tab);
  return row;
}

/** One pull request or issue. */
function work(entry, tab, whole, known = '') {
  const row = make('div.entry.work');
  const mark = glyph(entry.state === 'draft' ? 'draft' : entry.state === 'issue' || entry.state === 'closed' ? 'issue' : entry.state === 'merged' ? 'merged' : 'pull');
  mark.dataset.state = entry.state;
  mark.title = { draft: 'Draft', issue: 'Open issue', closed: 'Closed', merged: 'Merged', pull: 'Open pull request' }[entry.state] ?? '';
  const where = entry.repo === known ? `#${entry.number}` : `${entry.repo} #${entry.number}`;
  row.append(mark, make('div.words', '', make('div.what', '', make('span.title', entry.title), make('span.age', ago(entry.time))), make('div.said', [where, entry.from].filter(Boolean).join(' by '))));
  row.classList.toggle('whole', !!whole);
  opens(row, entry.url, tab);
  return row;
}

/** One thing in the day: when, and what. */
function event(entry, tab) {
  const row = make('div.entry.event');
  const now = entry.start <= Date.now() && !entry.allDay;
  row.append(make('span.hour', entry.allDay ? 'All day' : clockTime(entry.start)), make('div.words', '', make('div.what', '', make('span.title', entry.title), now && make('span.age', 'Now')), entry.place && !/^https?:/.test(entry.place) && make('div.said', entry.place)));
  opens(row, entry.url, tab);
  return row;
}

const dayName = (time) => {
  const days = Math.round((new Date(time).setHours(0, 0, 0, 0) - new Date().setHours(0, 0, 0, 0)) / 86_400_000);
  return days <= 0 ? 'Today' : days === 1 ? 'Tomorrow' : new Date(time).toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long' });
};

/** The next thing in the calendar, with how long there is until it, and a way in. */
function upNext(entry, tab) {
  const box = make('div.next');
  const count = make('div.count', until(entry.start, entry.end));
  count.tick = () => (count.textContent = until(entry.start, entry.end));
  const words = make('div.words', '', count, make('div.title', entry.title), make('div.said', [`${clockTime(entry.start)} \u2013 ${clockTime(entry.end)}`, !/^https?:/.test(entry.place) && entry.place].filter(Boolean).join(', ')));
  box.append(words);
  if (entry.join) {
    const join = make('button.primary', 'Join');
    join.addEventListener('click', (event) => {
      event.stopPropagation();
      openFrom(entry.join, 'new', tab);
    });
    box.append(join);
  }
  if (entry.url) {
    box.classList.add('opens');
    box.addEventListener('click', () => openFrom(entry.url, usual(), tab, box));
  }
  return box;
}

/** What a list says when there's nothing to list. */
const NOTHING = { gmail: 'No unread mail', outlook: 'No unread mail', github: 'Nothing open', calendar: 'Nothing in the next week', feeds: 'No posts' };

/** What's ahead in a calendar: the next thing, then each day's, for up to `most` days. */
function agenda(ahead, tab, most) {
  const parts = [];
  const soon = ahead.find((entry) => !entry.allDay && entry.start - Date.now() < 12 * 3_600_000);
  if (soon) parts.push(upNext(soon, tab));
  const days = new Map();
  for (const entry of ahead) {
    if (entry === soon) continue;
    const day = dayName(Math.max(entry.start, Date.now()));
    days.set(day, [...(days.get(day) ?? []), entry]);
  }
  for (const [day, entries] of [...days].slice(0, most)) parts.push(make('div.group', day), ...entries.slice(0, 12).map((entry) => event(entry, tab)));
  return parts;
}

function body(about, news) {
  const { source, scope, tab } = about;
  const name = SOURCES[source].name;
  const say = (text, label, run) => {
    const box = make('div.say', '', make('span', text));
    if (label) {
      const act = make('button.button', label);
      act.addEventListener('click', run);
      box.append(act);
    }
    return [box];
  };
  if (news.error === 'signin') return say(`You\u2019re signed out of ${name}.`, 'Sign in', () => openFrom(signIn(source, scope), tab ? 'tab' : 'new', tab));
  if (news.error === 'odd' && !news.entries.length) return say(`${name} answered in a way Drift can\u2019t read.`, 'Try again', () => refresh(source, scope));
  if (news.error && !news.entries.length) return say(source === 'feeds' ? 'The feed didn\u2019t answer.' : `${name} didn\u2019t answer.`, 'Try again', () => refresh(source, scope));
  if (!news.at) return say(source === 'calendar' ? 'Reading your calendar\u2026' : `Asking ${source === 'feeds' ? 'the site' : name}\u2026`);

  if (isDiary(source, scope)) {
    const ahead = news.entries.filter((entry) => entry.end > Date.now());
    return ahead.length ? agenda(ahead, tab, 3) : say(NOTHING.calendar);
  }
  // A mailbox that comes with a calendar: what's left of today and tomorrow goes under the mail.
  const tomorrow = new Date().setHours(48, 0, 0, 0);
  const ahead = (news.events ?? []).filter((entry) => entry.end > Date.now() && entry.start < tomorrow);
  const after = ahead.length ? agenda(ahead, tab, 2) : news.noEvents ? [make('div.group', 'The calendar didn\u2019t answer')] : [];
  if (!news.entries.length) return [...say(NOTHING[source]), ...after];
  const parts = [];
  const few = ahead.length > 0 && !about.all && news.entries.length > LETTERS + 1;
  let group = '';
  for (const entry of few ? news.entries.slice(0, LETTERS) : news.entries) {
    if (entry.group && entry.group !== group) parts.push(make('div.group', (group = entry.group)));
    parts.push(source === 'github' ? work(entry, tab, false, scope.startsWith('repo') ? entry.repo : '') : letter(entry, tab));
  }
  if (few) {
    const more = make('button.more', `Show ${news.entries.length - LETTERS} more`);
    more.addEventListener('click', () => {
      about.all = true;
      fill(true);
    });
    parts.push(more);
  }
  return [...parts, ...after];
}

/** The card for one entry of a live folder: all of its title, and what it says. */
function single({ entry, folder }) {
  const part = entry.state === 'mail' || entry.state === 'feed' ? letter(entry, null, true) : work(entry, null, true);
  // Opened from here as from its row: the folder knows which tab is its own.
  const copy = part.cloneNode(true);
  copy.querySelector('.ways')?.remove();
  copy.classList.remove('opens');
  const ways = make('div.foot', '', ...[['Open', () => folder.open(entry)], ['Open over this page', (act) => openFrom(entry.url, 'glance', null, act)]].map(([label, run]) => {
    const act = make('button.button', label);
    act.addEventListener('click', () => {
      close(true);
      run(act);
    });
    return act;
  }));
  return [copy, ways];
}

/** The card that asks, once, whether to turn a source on. */
function offer({ source }) {
  const { offer: title, about, icon } = SOURCES[source];
  const yes = make('button.primary', source === 'calendar' ? 'Set up' : 'Turn on');
  yes.addEventListener('click', () => {
    if (source === 'calendar') {
      close(true);
      return newTab(`${INTERNAL}settings.html#live`);
    }
    // The card stays, and fills in where the question was.
    shown = { ...shown, offer: false };
    choose({ [source]: true });
    refresh(source, shown.scope);
    fill(true);
  });
  const no = make('button.button', 'Not now');
  no.title = 'You can turn it on later in Settings, Live';
  no.addEventListener('click', () => {
    close();
    choose({ [source]: false });
  });
  return [make('div.offer', '', make('div.title', '', glyph(icon), make('span', title)), make('div.said', about), make('div.foot', '', yes, no))];
}

function head({ source, scope, tab }, news) {
  const title = isDiary(source, scope) ? 'Calendar' : source === 'gmail' || source === 'outlook' ? 'Inbox' : news.title || (source === 'github' ? 'GitHub' : 'Latest');
  const row = make('div.card-head', '', make('span.name', title), make('span.note', news.entries.length || news.note ? news.note || '' : ''), make('span.grow'));
  row.querySelector('.name').title = source === 'gmail' ? news.title ?? '' : '';
  const write = news.compose ?? (source === 'calendar' && /^https:\/\/calendar\.google\.com/.test(tab?.home ?? tab?.url ?? '') ? { url: 'https://calendar.google.com/calendar/u/0/r/eventedit', label: 'New event' } : null);
  const again = button('reload', 'Check again', () => refresh(source, scope));
  again.classList.add('again');
  again.classList.toggle('busy', !!news.loading);
  row.append(again, button('settings', 'Settings', () => {
    close(true);
    newTab(`${INTERNAL}settings.html#live`);
  }));
  if (write) row.append(button('plus', write.label, () => openFrom(write.url, usual() === 'tab' ? 'tab' : 'glance', tab, row)));
  return row;
}

// ---------- Drawing ----------

/** Fills the card for what it's about. With `move`, it eases to its new height. */
function fill(move = false) {
  const was = card.offsetHeight;
  const held = card.querySelector('.scroll')?.scrollTop ?? 0;
  const news = shown.entry || shown.offer ? null : list(shown.source, shown.scope);
  const parts = shown.entry ? single(shown) : shown.offer ? offer(shown) : body(shown, news);
  const scroll = make('div.scroll', '', ...parts);
  card.replaceChildren(...[news && head(shown, news), scroll].filter(Boolean));
  card.setAttribute('aria-label', shown.entry ? shown.entry.title : SOURCES[shown.source].name);
  card.classList.toggle('small', !!shown.offer || !!shown.entry);
  scroll.scrollTop = held;
  scroll.addEventListener('scroll', () => edges(scroll), { passive: true });
  scroll.addEventListener('pointermove', (event) => {
    const row = event.target.closest('.opens.entry');
    highlight(scroll, row);
  });
  scroll.addEventListener('pointerleave', () => highlight(scroll, null));
  edges(scroll);
  put();
  if (card.offsetHeight < was) shrank = performance.now();
  if (move && !still() && was && was !== card.offsetHeight) {
    card.animate([{ height: `${was}px` }, { height: `${card.offsetHeight}px` }], { duration: 190, easing: GLIDE });
    if (!shown.offer) scroll.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160, easing: 'ease-out' });
  }
  reportWhileMoving(240);
}

/** The end a long list runs off fades out, as the sidebar's does. */
function edges(scroll) {
  scroll.classList.toggle('above', scroll.scrollTop > 1);
  scroll.classList.toggle('below', scroll.scrollTop + scroll.clientHeight < scroll.scrollHeight - 1);
}

/** Beside the sidebar, level with what it's about, and inside the window. */
function put() {
  const from = shown.element.getBoundingClientRect();
  const side = sidebar.getBoundingClientRect();
  const tall = card.offsetHeight;
  const top = Math.max(8, Math.min(from.top - 4, window.innerHeight - tall - 8));
  card.style.left = `${Math.round(Math.min(side.right + 4, window.innerWidth - card.offsetWidth - 8))}px`;
  card.style.top = `${Math.round(top)}px`;
  card.style.transformOrigin = `0 ${Math.round(from.top + from.height / 2 - top)}px`;
}

function show(about) {
  const before = shown && !card.hidden ? card.getBoundingClientRect() : null;
  shown = about;
  if (about.source && !about.offer) saw(about.source, about.scope);
  clearTimeout(closing);
  closing = 0;
  stay(card);
  card.hidden = false;
  // Its own animation is for coming up out of nothing.
  card.classList.toggle('moved', !!before);
  card.querySelector('.scroll')?.scrollTo(0, 0);
  if (before) card.replaceChildren();
  fill();
  if (before && !still()) {
    // From one tab to the next the card glides along and changes as it goes.
    const now = card.getBoundingClientRect();
    card.animate([{ transform: `translateY(${before.top - now.top}px)`, height: `${before.height}px` }, { transform: 'none', height: `${now.height}px` }], { duration: 190, easing: GLIDE });
    card.querySelector('.scroll').animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160, easing: 'ease-out' });
  }
  clearInterval(ticking);
  if (isDiary(about.source, about.scope ?? '') || about.source === 'outlook') ticking = setInterval(tick, 15_000);
}

/** The countdown moves on, and what's over leaves the card. */
function tick() {
  const count = card.querySelector('.count');
  if (!count) return;
  const before = count.textContent;
  count.tick();
  const news = list(shown.source, shown.scope);
  if ([...news.entries, ...(news.events ?? [])].some((entry) => entry.end <= Date.now() && entry.end > Date.now() - 16_000) || (before.startsWith('In') && count.textContent.startsWith('Now'))) fill(true);
}

export function close(now = false) {
  clearTimeout(opening);
  clearTimeout(closing);
  clearInterval(ticking);
  aimed = null;
  closing = 0;
  if (!shown) return;
  shown = null;
  const done = () => {
    card.hidden = true;
    card.replaceChildren();
    report();
  };
  if (now) {
    card.hidden = true;
    done();
  } else leave(card, { done });
  // A tucked-away sidebar was kept out for the card.
  if (!sidebar.matches(':hover')) sidebar.dispatchEvent(new Event('mouseleave'));
}

/** The pointer has left: the card goes in a moment, unless it comes back. */
function linger() {
  clearTimeout(closing);
  closing = setTimeout(() => {
    closing = 0;
    if (card.matches(':hover') || menuOpen()) return;
    close();
  }, performance.now() - shrank < 300 ? SHRANK : AWAY);
}

// ---------- The pointer ----------

/** What a place in the sidebar has a card for, or null. */
function subject(target) {
  const row = target.closest?.('[data-live-entry]');
  if (row?.about) return { element: row, key: `entry:${row.dataset.liveEntry}`, ...row.about() };
  const element = target.closest?.('.tab[data-id], .tile[data-id]');
  const tab = element && S.tabs.get(element.dataset.id);
  return tab ? subjectOf(tab, element) : null;
}

function subjectOf(tab, element) {
  if (choices().cards === false || !keeps(tab.id)) return null;
  const found = standsFor(tab);
  if (!found || isRefused(found.source)) return null;
  const ready = isOn(found.source) && isSetUp(found.source);
  return { element, key: `tab:${tab.id}:${found.source}:${found.scope}`, tab, ...found, offer: !ready };
}

// The tab's own tooltip would come up over its card.
hush.title = (tab) => !!subjectOf(tab, null);

/** Anything else that's open over the page, or going on, comes first. */
const busy = () => hold.on || !!S.popup || menuOpen() || !$('bar').hidden || !$('switcher').hidden || S.window.fullscreen;

let last = { x: 0, y: 0, at: 0, right: 0, fast: 0 };

sidebar.addEventListener('pointermove', (event) => {
  const now = performance.now();
  const by = { x: event.clientX - last.x, y: event.clientY - last.y };
  if (by.x > 1 && by.x >= Math.abs(by.y) * 0.5) last.right = now;
  if (Math.hypot(by.x, by.y) > Math.max(6, (now - last.at) * 0.35)) last.fast = now;
  Object.assign(last, { x: event.clientX, y: event.clientY, at: now });
  if (event.buttons || busy()) return;
  const found = subject(event.target);
  if (found && shown && found.key === shown.key) {
    clearTimeout(closing);
    clearTimeout(opening);
    closing = 0;
    aimed = null;
    return;
  }
  // On the way across to the card, what's passed over on the way doesn't count.
  if (shown && now - last.right < 260) {
    if (!closing) linger();
    return;
  }
  if (!found) {
    clearTimeout(opening);
    aimed = null;
    if (shown && !closing) linger();
    return;
  }
  if (aimed?.key === found.key) return;
  aimed = found;
  clearTimeout(opening);
  opening = setTimeout(() => arrive(found), found.offer ? OFFER : shown ? NEXT : SETTLE);
}, { passive: true });

/** The pointer has been on a tab for long enough. If it's still travelling, it's only passing. */
async function arrive(about) {
  if (aimed !== about) return;
  if (performance.now() - last.fast < 90) {
    opening = setTimeout(() => arrive(about), 100);
    return;
  }
  if (!about.entry && !about.offer) {
    const asked = refresh(about.source, about.scope, FRESH, 'look');
    // With nothing to show yet, the card waits a little, so it can open with the news in it.
    if (!list(about.source, about.scope).at) await Promise.race([asked, new Promise((done) => setTimeout(done, WAIT))]);
  }
  if (aimed !== about || busy() || !about.element.isConnected) return;
  aimed = null;
  show(about);
}

sidebar.addEventListener('pointerleave', () => {
  clearTimeout(opening);
  aimed = null;
  if (shown) linger();
});
card.addEventListener('pointerenter', () => {
  clearTimeout(closing);
  closing = 0;
});
card.addEventListener('pointerleave', linger);
// Pressing the tab, or turning the wheel over the list, is getting on with something else. The
// tab's card stays away until the pointer has been somewhere else.
let pressed = null;
sidebar.addEventListener('pointerdown', (event) => {
  pressed = subject(event.target)?.key ?? null;
  close();
}, true);
sidebar.addEventListener('wheel', () => close(), { passive: true });
sidebar.addEventListener('pointermove', (event) => {
  if (!pressed) return;
  if (subject(event.target)?.key === pressed) {
    clearTimeout(opening);
    aimed = null;
  } else pressed = null;
}, { passive: true });
card.addEventListener('mousedown', (event) => {
  if (event.button === 1) event.preventDefault();
});
window.addEventListener('keydown', (event) => {
  if (event.key === 'Escape' && shown && !menuOpen()) {
    event.preventDefault();
    event.stopPropagation();
    close();
  }
}, true);
window.addEventListener('resize', () => close(true));

// ---------- Keeping up ----------

onNews((source, scope) => {
  if (!shown || shown.entry || shown.offer) return;
  if (source === null ? !isOn(shown.source) : source !== shown.source || scope !== shown.scope) return source === null && close();
  // While a list that's already showing is asked for again, only the button says so.
  if (list(shown.source, shown.scope).loading && list(shown.source, shown.scope).at) card.querySelector('.again')?.classList.add('busy');
  else fill(true);
});

// Something else has opened, or the tab it's about has gone.
let space = null;
watch(() => {
  const moved = space !== S.space;
  space = S.space;
  if (shown && (moved || busy() || !shown.element.isConnected)) close();
});


