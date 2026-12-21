// Where you've been: kept here, written to a file by the host, and searched as you type in the
// address bar.

import { send, ask, on } from './host.js';
import { S, INTERNAL } from './model.js';
import { engineOf, fill } from '../shared/engines.js';
import { forgetBangs } from './used.js';

/** Visits: { u: address, t: title, i: icon, n: times, at: when last, in ms, s: the workspace it was
 *  last in, when there's more than one }. Newest last. One that played something has `p`:
 *  { t: what, a: who by, at: when last }. */
let visits = [];
let loaded = false;
let saving = 0;
const MOST = 4000;

on('init', async () => {
  const kept = await ask('store.get', { key: 'history' });
  visits = Array.isArray(kept?.visits) ? kept.visits : [];
  loaded = true;
});

function save() {
  clearTimeout(saving);
  saving = setTimeout(() => {
    if (loaded) send('store.set', { key: 'history', value: { v: 1, visits } });
  }, 1500);
}

/** Writes down what hasn't been yet, as Drift closes: what it's to wipe is worked out from it. */
export function flush() {
  clearTimeout(saving);
  if (loaded) send('store.set', { key: 'history', value: { v: 1, visits } });
}

const kept = (url) => /^https?:/.test(url) && !url.startsWith(INTERNAL);

/** Notes that a page was opened. */
export function visited(url, title, icon, where = '') {
  if (!loaded || !kept(url)) return;
  const at = visits.findIndex((visit) => visit.u === url);
  const visit = at >= 0 ? visits.splice(at, 1)[0] : { u: url, t: '', i: '', n: 0, at: 0 };
  visit.n += 1;
  visit.at = Date.now();
  if (title) visit.t = title;
  if (icon) visit.i = icon;
  if (where) visit.s = where;
  else delete visit.s;
  visits.push(visit);
  if (visits.length > MOST) visits.splice(0, visits.length - MOST);
  save();
}

/** A page said what it's called, or what its icon is, after it was noted. */
export function described(url, title, icon) {
  const visit = visits.findLast((each) => each.u === url);
  if (!visit) return;
  if (title) visit.t = title;
  if (icon) visit.i = icon;
  save();
}

export const all = () => visits;

/** A page that was visited is playing something. */
export function played(url, title, artist) {
  const visit = visits.findLast((each) => each.u === url);
  if (!visit || (visit.p?.t === title && Date.now() - visit.p.at < 60_000)) return;
  visit.p = { t: title, a: artist, at: Date.now() };
  save();
}

/** Forgets that a visit played something, or that any did since `from`. The visits stay. */
export function unplay(visit, from = 0) {
  for (const each of visit ? [visit] : visits) if (each.p && each.p.at >= from) delete each.p;
  save();
}

/** Takes in another browser's visits, keeping the newest of them all. */
export function bring(theirs) {
  const all = new Map(visits.map((visit) => [visit.u, visit]));
  for (const { u, t, n, at } of theirs) {
    if (!kept(u)) continue;
    const ours = all.get(u);
    if (!ours) all.set(u, { u, t, i: '', n, at });
    else Object.assign(ours, { t: ours.t || t, n: Math.max(ours.n, n), at: Math.max(ours.at, at) });
  }
  visits = [...all.values()].sort((a, b) => a.at - b.at).slice(-MOST);
  clearTimeout(saving);
  send('store.set', { key: 'history', value: { v: 1, visits } });
  tellPages();
}

/** The picture of a site that's been visited, by its host, or ''. */
export function iconOf(host) {
  const at = [`https://${host}/`, `https://www.${host}/`];
  return visits.findLast((visit) => visit.i && at.some((front) => visit.u.startsWith(front)))?.i ?? '';
}

/** Whether anywhere on a site has been visited. */
export const known = (host) => visits.some((visit) => visit.u.startsWith(`https://${host}/`) || visit.u.startsWith(`http://${host}/`));

/** Visits matching every word typed, the most used and most recent first. */
export function find(typed, limit = 5) {
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [];
  const now = Date.now();
  const hidden = new Set(S.locked ? S.spaces.filter((each) => each.lock).map((each) => each.id) : []);
  return visits
    .filter((visit) => {
      if (hidden.has(visit.s)) return false;
      const text = `${visit.u} ${visit.t}`.toLowerCase();
      return words.every((word) => text.includes(word));
    })
    .map((visit) => {
      const days = (now - visit.at) / 86_400_000;
      // An address that starts with what was typed is most likely what's wanted.
      const starts = visit.u.replace(/^https?:\/\/(www\.)?/, '').startsWith(words[0]) ? 3 : 1;
      return { visit, score: (starts * Math.min(visit.n, 20)) / (1 + days / 7) };
    })
    .sort((a, b) => b.score - a.score)
    .slice(0, limit)
    .map(({ visit }) => ({ url: visit.u, title: visit.t, icon: visit.i }));
}

function tellPages() {
  send('tell', { message: { e: 'history' } });
}

/** Forgets where a workspace has been, for one that was locked when it was deleted. */
export function forgetSpace(id) {
  visits = visits.filter((visit) => visit.s !== id);
  save();
  tellPages();
}

export function forget(url) {
  visits = visits.filter((visit) => visit.u !== url);
  clearTimeout(saving);
  send('store.set', { key: 'history', value: { v: 1, visits } });
  tellPages();
}

/** Forgets everything, or with `since`, only the visits of that many seconds back. */
export function clear(since = 0) {
  forgetBangs(since);
  visits = since ? visits.filter((visit) => visit.at < Date.now() - since * 1000) : [];
  clearTimeout(saving);
  send('store.set', { key: 'history', value: { v: 1, visits } });
  tellPages();
}

/** What people often search for that starts with what's typed, from the engine in use and no other. */
export function suggestions(typed) {
  const from = engineOf(S.settings).suggest;
  return !from || S.settings.suggest === false || S.private || typed.length > 60 ? Promise.resolve([]) : ask('suggest', { url: fill(from, typed) });
}
