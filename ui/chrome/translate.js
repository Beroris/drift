// Translating the page in front, on this PC: Mozilla's translator, in a worker that's only there
// while it has something to do. A language is fetched the first time it's needed. What's on a
// page is never sent anywhere.

import { ask, send, on } from './host.js';
import { S, changed, host, saveSettings } from './model.js';
import { toast } from './view.js';
import { hideCard, showCard } from './toolcard.js';
import { inPage, sample, translate, translating, wanted, give, untranslate } from './inpage.js';
import { engine, nameOf, own, route, sources, targets, tidy } from '../shared/languages.js';

const isWeb = (tab) => !!tab && /^(https?|file):/.test(tab.url);

/** What the settings say: the language to translate to, the languages always translated, and the
 *  sites that never are. */
export const rules = () => ({ to: '', always: [], never: [], ...(S.settings.translate ?? {}) });
export const target = () => rules().to || own();

function setRules(change) {
  S.settings.translate = { ...rules(), ...change };
  saveSettings();
  send('tell', { message: { e: 'settings', settings: S.settings } });
}

const flip = (list, item) => (list.includes(item) ? list.filter((each) => each !== item) : [...list, item]);

// ---------- The translator ----------

let worker = null;
let asked = 0;
let resting = 0;
const replies = new Map();

function say(message) {
  clearTimeout(resting);
  if (!worker) {
    worker = new Worker('translate-worker.js');
    const over = (error) => {
      for (const { reject } of replies.values()) reject(new Error(error));
      replies.clear();
      worker?.terminate();
      worker = null;
    };
    worker.onerror = (event) => over(event.message);
    worker.onmessage = ({ data }) => {
      const reply = replies.get(data.n);
      replies.delete(data.n);
      if (data.error) {
        reply?.reject(new Error(data.error));
        over(data.error);
        return;
      }
      reply?.resolve(data.texts);
      // Its memory is given back once it's had nothing to do for a while.
      if (!replies.size) resting = setTimeout(() => over('resting'), 20_000);
    };
  }
  const n = ++asked;
  return new Promise((resolve, reject) => {
    replies.set(n, { resolve, reject });
    worker.postMessage({ n, ...message });
  });
}

let listed = null;
/** Mozilla's list of languages. Asked for once, unless it couldn't be had. */
export async function languages() {
  listed ??= ask('language.list');
  const list = await listed;
  if (!list) listed = null;
  return list;
}

const arriving = new Map();
on('language', (message) => arriving.get(message.hash)?.(message.got));

/** Fetches what isn't here yet. `told` hears how far it's got, from 0 to 1, and how much there is
 *  in all. True once everything is here. */
async function have(files, told) {
  const here = new Set(await ask('language.files'));
  const missing = files.filter((file) => !here.has(file.hash));
  if (!missing.length) return true;
  const size = missing.reduce((sum, file) => sum + file.packed, 0);
  const got = new Map();
  const tell = () => told(Math.min(1, [...got.values()].reduce((sum, each) => sum + each, 0) / size), size);
  tell();
  const done = await Promise.all(missing.map(async (file) => {
    arriving.set(file.hash, (bytes) => {
      got.set(file.hash, bytes);
      tell();
    });
    const ok = await ask('language.fetch', { place: file.place, packedHash: file.packedHash, hash: file.hash, size: file.size });
    arriving.delete(file.hash);
    return ok;
  }));
  return done.every(Boolean);
}

// ---------- A page ----------

/** The pages being shown translated, by tab: `{ from, to, host, on }`. */
const jobs = new Map();
export const jobOf = (tab) => (tab && jobs.get(tab.id)?.on ? jobs.get(tab.id) : null);

/** What language a tab's page is in, or ''. */
export async function languageOf(tab) {
  const about = await inPage(tab.id, sample);
  if (!about) return '';
  const heard = about.text.length > 20 ? await ask('language.of', { text: about.text }) : null;
  return tidy(heard && heard !== 'und' ? heard : about.says, about.text);
}

const megabytes = (size) => `${Math.max(1, Math.round(size / 1e6))} MB`;

/** Translates a tab's page. `from` is worked out when it isn't given; `quiet` is for one that
 *  wasn't asked for by hand, which says nothing when there's nothing to do. */
export async function start(tab, { from = '', to = target(), quiet = false } = {}) {
  if (!isWeb(tab)) return;
  await stop(tab);
  const job = { from, to, host: host(tab.url), on: true, showing: false };
  jobs.set(tab.id, job);
  const mine = () => jobs.get(tab.id) === job && job.on;
  const inFront = () => S.tabs.has(tab.id) && mine();
  const fail = (text) => {
    job.on = false;
    hideCard('translate');
    if (!quiet) toast(text, 4500, 'translate');
    changed();
  };

  const list = await languages();
  if (!mine()) return;
  if (!list) return fail('Languages couldn’t be fetched. Check your connection.');
  job.from ||= await languageOf(tab);
  if (!mine()) return;
  if (!job.from) return fail('Drift can’t tell what language this is. Pick one under Translate page.');
  if (job.from === to) return fail(`This page is already in ${nameOf(to)}`);
  const legs = route(list, job.from, to);
  const runner = engine(list);
  if (!legs || !runner) return fail(`${nameOf(job.from)} to ${nameOf(to)} can’t be translated yet`);

  const files = [runner, ...legs.flatMap((leg) => leg.files)];
  const called = () => stop(tab);
  const ready = await have(files, (done, size) => {
    if (inFront()) showCard('translate', { icon: 'translate', text: `Getting ${nameOf(job.from === 'en' ? to : job.from)}`, note: `${megabytes(size)} from Mozilla, this once`, progress: done, close: called });
  });
  if (!mine()) return;
  if (!ready) return fail('The language couldn’t be fetched. Check your connection.');

  let batch = (await inPage(tab.id, translate)) ? await inPage(tab.id, wanted) : undefined;
  changed();
  while (mine() && batch) {
    let texts;
    try {
      texts = await say({ engine: runner.hash, legs, texts: batch.map((each) => each.html) });
    } catch (error) {
      if (mine()) {
        await inPage(tab.id, untranslate);
        fail('The translator stopped. Try again.');
      }
      send('log', { text: `translate: ${error.message}` });
      return;
    }
    if (!mine()) return;
    if (!job.showing) {
      job.showing = true;
      showCard('translate', { icon: 'translate', text: `${nameOf(job.from)} to ${nameOf(to)}`, note: 'Translated on this PC', actions: [{ label: 'Show original', run: () => stop(tab) }], time: 6000 });
      changed();
    }
    const list = batch.map((each, index) => ({ id: each.id, html: texts[index] }));
    batch = await inPage(tab.id, give, list);
  }
  // The page was left, or it's been put back.
  if (jobs.get(tab.id) === job) job.on = false;
  changed();
}

/** Shows a tab's page as it was. */
export async function stop(tab) {
  const job = jobs.get(tab.id);
  jobs.delete(tab.id);
  hideCard('translate');
  if (job?.on) {
    job.on = false;
    await inPage(tab.id, untranslate);
  }
  changed();
}

// A page that has just arrived is translated without being asked when its language is one that
// always is, or when it was reached from a translated page of the same site. With neither, the
// page isn't looked at.
on('view', async (message) => {
  if (!message.done || !message.ok) return;
  const tab = S.tabs.get(message.id);
  if (!isWeb(tab)) return;
  const { always, never } = rules();
  const site = host(tab.url);
  const last = jobs.get(tab.id);
  const follows = last && last.showing && last.host === site ? last : null;
  if (!follows && (!always.length || never.includes(site))) return;
  if (await inPage(tab.id, translating) !== false) return;
  const from = await languageOf(tab);
  if (!from || from === target() || host(tab.url) !== site) return;
  if (follows ? from === follows.from : always.includes(from)) start(tab, { from, to: follows?.to ?? target(), quiet: true });
});

// ---------- The panel's row ----------

/** The Translate row in the address box's panel: a click translates, and what's beside it says
 *  which languages and when. */
export function translateRow(tab) {
  if (!isWeb(tab)) return null;
  const job = jobOf(tab);
  let found = job?.from ?? '';
  let list = null;
  // Looked at now, so the menu beside it knows. It's one short look at the page.
  if (!found) languageOf(tab).then((from) => (found = from));
  const site = host(tab.url);
  const choose = (codes, chosen, run) => () => (list ? codes(list).map((code) => ({ label: nameOf(code), checked: code === chosen, run: () => run(code) })) : [{ note: 'The languages couldn’t be listed. Check your connection.' }]);
  return {
    label: job ? 'Show original' : 'Translate page',
    icon: 'translate',
    run: () => (job ? stop(tab) : start(tab)),
    items: () => {
      // Mozilla's list is asked for only once this is opened.
      languages().then((all) => (list = all));
      const { always, never } = rules();
      const to = job?.to ?? target();
      return [
        { heading: found ? `${nameOf(found)} to ${nameOf(to)}` : `To ${nameOf(to)}` },
        found && found !== to && { label: `Always translate ${nameOf(found)}`, checked: always.includes(found), run: () => {
          const on = !always.includes(found);
          setRules({ always: flip(always, found) });
          if (on && !jobOf(tab) && !never.includes(site)) start(tab, { from: found });
        } },
        site && { label: `Never translate ${site}`, checked: never.includes(site), run: () => {
          setRules({ never: flip(never, site) });
          if (!never.includes(site) && jobOf(tab)) stop(tab);
        } },
        null,
        { label: 'The page is in', items: choose(sources, found, (from) => start(tab, { from })) },
        { label: 'Translate to', items: choose(targets, to, (next) => {
          setRules({ to: next === own() ? '' : next });
          start(tab, { from: found, to: next });
        }) },
        { note: 'Pages are translated on this PC and never sent anywhere. Each language is fetched once, from Mozilla.' },
      ];
    },
  };
}
