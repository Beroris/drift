// Settings, Search: the engine in use, looking up the bangs built in, and the owner's own.

import { el } from './page.js';
import { ENGINES, engineOf, bangTable, findBang, searchBangs, bangAddress } from '../shared/engines.js';

export function searching({ kept, set }) {
  const $ = (id) => document.getElementById(id);
  const own = () => kept.bangs ?? [];
  const searches = (url) => url.includes('%s');

  // ---------- The engine ----------

  const select = $('search-engine');

  function drawEngine() {
    const mine = own().filter((bang) => searches(bang.url));
    select.replaceChildren(...ENGINES.map((engine) => new Option(engine.name, engine.url)));
    if (mine.length) {
      const group = Object.assign(document.createElement('optgroup'), { label: 'Your own' });
      group.append(...mine.map((bang) => new Option(bang.name, bang.url)));
      select.append(group);
    }
    if (![...ENGINES, ...mine].some((engine) => engine.url === kept.search)) select.append(new Option('Custom', kept.search));
    select.value = kept.search;
    const { name, suggest } = engineOf(kept);
    $('suggest-hint').textContent = suggest ? `What you type in the address bar is sent to ${name} to get them.` : `${name === 'the web' ? 'This engine' : name} has none to offer, so nothing is sent.`;
  }
  select.addEventListener('change', () => {
    set('search', select.value);
    drawEngine();
  });

  // ---------- Looking up a bang ----------

  // The table is fetched when the box is first typed in, and let go of once it's empty again.
  let table = null;
  let turn = 0;

  $('bang-find').addEventListener('input', async () => {
    const typed = $('bang-find').value.trim().toLowerCase().replace(/^!/, '');
    const mine = ++turn;
    if (!typed) {
      table = null;
      return $('bang-found').replaceChildren();
    }
    table ??= bangTable();
    const found = searchBangs(await table, typed, 6);
    if (mine !== turn) return;
    const rows = found.map((bang) => {
      // The ones that start with what was typed, then whichever come first.
      const keys = [...bang.keys].sort((a, b) => b.startsWith(typed) - a.startsWith(typed)).slice(0, 3);
      return el('div.row', {}, el('div.text', {}, el('div.name', {}, bang.name)), el('div.combo', {}, ...keys.map((key) => el('kbd', {}, `!${key}`))));
    });
    if (!rows.length) rows.push(el('div.row', {}, el('div.text', {}, el('div.hint', {}, 'No site by that name. You can add it below.'))));
    $('bang-found').replaceChildren(...rows);
  });

  // ---------- The owner's own ----------

  /** The one being changed, by its place, or how many there are for a new one. */
  let editing = null;

  function drawOwn() {
    const list = own();
    const rows = list.map((bang, at) => (editing === at ? form(bang, at) : row(bang, at)));
    if (editing === list.length) rows.push(form({ key: '', name: '', url: '' }, list.length));
    if (!rows.length) rows.push(el('div.row', {}, el('div.text', {}, el('div.hint', {}, 'A site of your own, or a shorter word for one that\u2019s built in.'))));
    $('own').replaceChildren(...rows);
    $('own-add').hidden = editing !== null;
    drawEngine();
  }

  function row(bang, at) {
    const edit = el('button.button.quiet', {}, 'Edit');
    edit.addEventListener('click', () => open(at));
    const remove = el('button.button.quiet', {}, 'Remove');
    remove.addEventListener('click', () => {
      // The engine in use can't be left as something that's no longer listed.
      if (kept.search === bang.url) set('search', ENGINES[0].url);
      set('bangs', own().filter((_, index) => index !== at));
      editing = null;
      drawOwn();
    });
    return el('div.row.own', {}, el('div.text', {}, el('div.name', {}, bang.name), el('div.hint.clip', { title: bang.url }, bang.url)), el('div.buttons', {}, edit, remove), el('div.combo', {}, el('kbd', {}, `!${bang.key}`)));
  }

  function open(at) {
    editing = at;
    drawOwn();
    $('own').querySelector('input')?.focus();
  }

  function form(bang, at) {
    const field = (label, value, placeholder) => {
      const input = el('input.field', { value, placeholder, spellcheck: false, autocomplete: 'off' });
      return [el('label', {}, el('span', {}, label), input), input];
    };
    const [keyLabel, key] = field('Word', bang.key, 'jira');
    const [nameLabel, name] = field('Name', bang.name, 'Jira');
    const [urlLabel, url] = field('Address, with %s where your words go', bang.url, 'https://example.com/search?q=%s');
    const wrong = el('div.hint.clash', {});
    const cancel = el('button.button.quiet', { type: 'button' }, 'Cancel');
    const made = el('form.row.stack.own-form', {}, el('div.pair', {}, keyLabel, nameLabel), urlLabel, el('div.foot', {}, wrong, cancel, el('button.button.primary', { type: 'submit' }, bang.key ? 'Save' : 'Add')));
    const say = (text, input) => {
      wrong.textContent = text;
      input.focus();
    };
    cancel.addEventListener('click', () => {
      editing = null;
      drawOwn();
    });
    made.addEventListener('keydown', (event) => event.key === 'Escape' && cancel.click());
    made.addEventListener('submit', async (event) => {
      event.preventDefault();
      const word = key.value.trim().replace(/^!/, '').toLowerCase();
      if (!word || /\s/.test(word)) return say('The word can\u2019t be empty or have a space in it.', key);
      if (own().some((each, index) => index !== at && each.key === word)) return say(`!${word} is one of yours already.`, key);
      const written = url.value.trim();
      // A bang there is already, given a word of the owner's: `!gh`.
      const built = /^!\S+$/.test(written) ? findBang(await bangTable(), written.slice(1)) : null;
      const to = built?.url ?? bangAddress(written);
      if (!to) return say('That isn\u2019t an address.', url);
      const tried = to.replaceAll('%s', 'x');
      const next = { key: word, name: name.value.trim() || built?.name || new URL(tried).host.replace(/^www\./, '') || word, url: to };
      const list = [...own()];
      if (bang.url && kept.search === bang.url) set('search', searches(to) && !to.startsWith('?') ? to : ENGINES[0].url);
      list[at] = next;
      editing = null;
      set('bangs', list);
      drawOwn();
    });
    return made;
  }

  $('own-add').addEventListener('click', () => open(own().length));
  drawOwn();
  /** Shows them as they are now, but for one that's being typed. */
  return () => (editing === null ? drawOwn() : drawEngine());
}
