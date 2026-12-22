// The Translation part of the settings: what to translate to, what's always or never translated,
// and the languages kept on this PC.

import { ask, on, el } from './page.js';
import { system } from '../shared/platform.js';
import { engine, nameOf, own, sources, targets } from '../shared/languages.js';

const $ = (id) => document.getElementById(id);

/** Fills the section in. `kept` is the settings as they are, and `set` changes one. */
export function translation(kept, set) {
  const rules = () => ({ to: '', always: [], never: [], ...(kept.translate ?? {}) });
  const change = (more) => {
    set('translate', { ...rules(), ...more });
    draw();
  };
  let list = null;

  const to = $('translate-to');
  to.addEventListener('change', () => change({ to: to.value }));
  const add = $('translate-add');
  add.addEventListener('change', () => {
    const { always } = rules();
    if (add.value && !always.includes(add.value)) change({ always: [...always, add.value] });
    add.value = '';
  });

  const row = (name, hint, label, act) => {
    const button = el('button.button.quiet', {}, label);
    button.addEventListener('click', () => {
      button.disabled = true;
      act();
    });
    return el('div.row', {}, el('div.text', {}, el('div.name', {}, name), hint && el('div.hint', {}, hint)), button);
  };

  function draw() {
    const { always, never, to: chosen } = rules();
    const options = (codes) => codes.map((code) => new Option(nameOf(code), code));
    const mine = own();
    to.replaceChildren(new Option(`${nameOf(mine)}, like ${system}`, ''), ...options(targets(list).filter((code) => code !== mine)));
    to.value = chosen;
    add.replaceChildren(new Option('Add a language', ''), ...options(sources(list).filter((code) => !always.includes(code) && code !== (chosen || mine))));
    add.disabled = !list;
    $('translate-always').replaceChildren(...always.map((code) => row(nameOf(code), '', 'Remove', () => change({ always: always.filter((each) => each !== code) }))));
    $('translate-never').replaceChildren(...(never.length ? never.map((site) => row(site, '', 'Remove', () => change({ never: never.filter((each) => each !== site) }))) : [el('div.empty', {}, 'No site has been left out yet.')]));
  }

  /** The languages that have been fetched, each with the room it takes up. */
  async function kinds() {
    const here = new Set((await ask('language.files')) ?? []);
    const found = new Map();
    for (const file of list?.models ?? []) {
      if (!here.has(file.hash)) continue;
      const key = `${file.from}-${file.to}`;
      const one = found.get(key) ?? { name: `${nameOf(file.from)} to ${nameOf(file.to)}`, hashes: new Set(), size: 0, whole: false };
      if (!one.hashes.has(file.hash)) one.size += file.size;
      one.hashes.add(file.hash);
      // The two directions of a language share some of their files.
      one.whole ||= file.type === 'model';
      found.set(key, one);
    }
    const all = [...found.values()].filter((one) => one.whole).sort((a, b) => a.name.localeCompare(b.name));
    const shared = (hash, but) => all.some((each) => each !== but && each.hashes.has(hash));
    $('translate-kept').replaceChildren(...(all.length ? all.map((one) => row(one.name, `${Math.round(one.size / 1e6)} MB`, 'Remove', async () => {
      const hashes = [...one.hashes].filter((hash) => !shared(hash, one));
      // The translator itself goes with the last of them.
      if (all.length === 1 && engine(list)) hashes.push(engine(list).hash);
      await ask('language.forget', { hashes });
      kinds();
    })) : [el('div.empty', {}, 'None yet. A language is fetched the first time you translate it.')]));
  }

  async function load() {
    list ??= await ask('language.list');
    draw();
    kinds();
  }

  draw();
  on('settings', () => setTimeout(draw));
  return load;
}
