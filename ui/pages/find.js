// Finding a setting: what's typed in the sidebar's box is looked for in every section at once, and
// the rows that have it are shown together, each under its section's title.
//
// Rows are only ever hidden here with a class of their own, so what the page itself has hidden
// (with `hidden`) stays hidden, and is back as it was when the box is emptied.

import { el } from './page.js';

/** Text as it's compared: small letters, no accents, and the plain kind of quotes and dashes. */
const plain = (text) => text.normalize('NFD').replace(/\p{M}/gu, '').replace(/[\u2018\u2019]/g, '\'').replace(/[\u2010-\u2015\u2212]/g, '-').toLowerCase();

/** One or two letters are in nearly everything, so they only count at the start of a word. */
const escaped = (word) => word.replace(/[\\^$.*+?()[\]{}|/-]/g, '\\$&');
const patternOf = (word) => new RegExp(word.length < 3 ? `(?<![\\p{L}\\p{N}])${escaped(word)}` : escaped(word), 'u');

/** Everything a row can be found by: its words, its choices, and what `data-also` adds to them. */
function wordsOf(row) {
  const found = [row.dataset.also ?? ''];
  const walk = (node) => {
    if (node.nodeType === Node.TEXT_NODE) found.push(node.data);
    // Every other row has a Remove or an Edit.
    else if (node.matches?.('.button.quiet, .on-for')) return;
    else if (node.matches?.('.command input')) found.push(`/${node.value}`);
    else {
      if (node !== row) found.push(node.getAttribute('aria-label') ?? '', node.getAttribute('placeholder') ?? '');
      node.childNodes.forEach(walk);
    }
  };
  walk(row);
  return plain(found.join(' '));
}

/**
 * `field` is the box, `nav` the list of sections beside it and `main` what holds them. `load` fills
 * in what's only filled in when its section is opened, `loadOne` does that for a section with
 * something found in it, and `back` shows the section that was open.
 */
export function finding({ field, clear, nav, main, nothing, load, loadOne, back }) {
  const sections = [...main.querySelectorAll(':scope > section')];
  const links = new Map([...nav.querySelectorAll('a')].map((link) => [link.dataset.section ?? link.hash.slice(1), link]));

  let looking = false;
  let typed = '';
  /** The page as it's searched, or null when it has changed since it was read. */
  let read = null;
  /** What's shown for the words as they are. A setting changed from here can change what its row
   *  says, and the row isn't to go from under the mouse for it. */
  let shown = new Set();

  // ---------- Reading the page ----------

  function readPage() {
    return sections.map((section) => {
      const title = section.querySelector('h2');
      const groups = [];
      const headings = [];
      let heading = null;
      // The shortcuts are in a box of their own inside their section.
      for (const part of [...section.children].flatMap((each) => (each.id === 'keys' ? [...each.children] : [each]))) {
        if (part.matches('h3')) headings.push((heading = part));
        if (!part.matches('.group')) continue;
        const own = part.matches('.put-back') ? null : heading;
        const above = plain(`${title.textContent} ${own?.textContent ?? ''}`);
        const rows = [...part.querySelectorAll('.row, .empty')]
          .filter((row) => !row.closest('[data-with-above]'))
          // "None yet" is only worth showing to someone who asked for that very list.
          .map((row) => ({ row, words: `${above} ${row.matches('.empty') ? '' : wordsOf(row)}` }));
        groups.push({ group: part, heading: own, rows });
      }
      return { section, title, headings, groups };
    });
  }

  // ---------- Showing what's found ----------

  /** The row that opens a closed fold: the furthest out, when one is inside another. */
  function opener(row) {
    let closed = null;
    for (let fold = row.closest('.fold'); fold; fold = fold.parentElement.closest('.fold')) if (!fold.classList.contains('open')) closed = fold;
    return closed && document.querySelector(closed.dataset.opener).closest('.row');
  }

  const nameOf = (row) => row.querySelector('.name')?.textContent;
  const listed = (names) => (names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names.at(-1)}` : names[0]);

  function look() {
    const patterns = plain(typed).split(/\s+/).filter(Boolean).map(patternOf);
    read ??= readPage();
    for (const line of main.querySelectorAll('.on-for')) line.remove();
    const now = new Set();
    let any = false;
    for (const { section, title, headings, groups } of read) {
      let count = 0;
      const under = new Set();
      for (const { group, heading, rows } of groups) {
        const there = group.hidden ? [] : rows.filter(({ row }) => !row.hidden);
        const hits = new Set(there.filter(({ words }) => patterns.every((pattern) => pattern.test(words))).map(({ row }) => row));
        count += [...hits].filter((row) => row.matches('.row')).length;
        for (const { row } of there) if (shown.has(row) || row.contains(document.activeElement)) hits.add(row);
        // Ticks and the button they're for only make sense together.
        const show = new Set(hits.size && 'whole' in group.dataset ? there.map(({ row }) => row) : hits);
        // What a switch keeps folded away can't be used yet: the switch is shown, and says so.
        const waiting = new Map();
        for (const row of [...show]) {
          const first = opener(row);
          if (!first) continue;
          show.delete(row);
          show.add(first);
          if (hits.has(row) && nameOf(row)) waiting.set(first, [...(waiting.get(first) ?? []), `\u201c${nameOf(row)}\u201d`]);
        }
        for (const [row, names] of waiting) row.querySelector('.text').append(el('div.hint.on-for', {}, `Turn this on for ${listed(names)}.`));
        let first = true;
        for (const { row } of rows) {
          const on = show.has(row);
          row.classList.toggle('unfound', !on);
          row.classList.toggle('first-found', on && first);
          if (row.nextElementSibling?.matches('[data-with-above]')) row.nextElementSibling.classList.toggle('unfound', !on);
          if (on) {
            first = false;
            now.add(row);
          }
        }
        group.classList.toggle('unfound', !show.size);
        if (show.size) under.add(heading);
      }
      for (const heading of headings) heading.classList.toggle('unfound', !under.has(heading));
      title.classList.toggle('first-found', !any && under.size > 0);
      section.hidden = !under.size;
      any ||= under.size > 0;
      const link = links.get(section.id);
      link.classList.toggle('none', !under.size);
      if (count) link.dataset.count = count;
      else delete link.dataset.count;
      if (under.size) loadOne(section.id);
    }
    shown = now;
    nothing.hidden = any;
    if (!any) nothing.firstElementChild.textContent = `No setting matches \u201c${typed}\u201d.`;
    mark(patterns);
    // Everything just done to the page was done here.
    watcher.takeRecords();
  }

  /** Marks the words where they are, without touching the page: the engine paints them. */
  function mark(patterns) {
    if (!globalThis.CSS?.highlights) return;
    CSS.highlights.delete('found');
    if (!patterns?.length) return;
    const ranges = [];
    for (const row of shown) {
      for (const part of row.querySelectorAll('.name, .hint:not(.on-for)')) {
        const walker = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
        while (walker.nextNode()) {
          const { data } = walker.currentNode;
          const text = plain(data);
          // An accent taken off moves everything after it, so such a line goes unmarked.
          if (text.length !== data.length) continue;
          for (const pattern of patterns) {
            for (const { index, 0: { length } } of text.matchAll(new RegExp(pattern.source, 'gu'))) {
              const range = new Range();
              range.setStart(walker.currentNode, index);
              range.setEnd(walker.currentNode, index + length);
              ranges.push(range);
            }
          }
        }
      }
    }
    if (ranges.length) CSS.highlights.set('found', new Highlight(...ranges));
  }

  // Some rows are drawn again when a setting changes, and some only come once they've been asked for.
  const watcher = new MutationObserver(() => {
    read = null;
    look();
  });

  // ---------- Starting and stopping ----------

  function start() {
    looking = true;
    document.body.classList.add('finding');
    document.title = 'Settings';
    load();
    watcher.observe(main, { subtree: true, childList: true, characterData: true, attributeFilter: ['hidden', 'inert'] });
  }

  /** Puts the page back as it was, apart from which section is open. */
  function stop() {
    field.value = typed = '';
    clear.hidden = true;
    if (!looking) return;
    looking = false;
    watcher.disconnect();
    document.body.classList.remove('finding');
    for (const line of main.querySelectorAll('.on-for')) line.remove();
    for (const each of main.querySelectorAll('.unfound, .first-found')) each.classList.remove('unfound', 'first-found');
    for (const link of links.values()) {
      link.classList.remove('none');
      delete link.dataset.count;
    }
    nothing.hidden = true;
    mark();
    shown = new Set();
    read = null;
  }

  function leave() {
    if (!looking) return stop();
    stop();
    back();
  }

  field.addEventListener('input', () => {
    clear.hidden = !field.value;
    const words = field.value.trim().replace(/\s+/g, ' ');
    if (words === typed) return;
    if (!words) {
      const { value } = field;
      leave();
      field.value = value;
      return;
    }
    if (!looking) start();
    typed = words;
    shown = new Set();
    look();
    window.scrollTo(0, 0);
  });

  clear.addEventListener('click', () => {
    leave();
    field.focus();
  });

  field.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      if (field.value) leave();
      else field.blur();
    }
    if ((event.key === 'Enter' || event.key === 'ArrowDown') && looking) {
      event.preventDefault();
      const controls = [...main.querySelectorAll('.row:not(.unfound) :is(button, select, input, a)')];
      controls.find((each) => !each.disabled && each.checkVisibility() && !each.closest('[inert]'))?.focus();
    }
  });

  window.addEventListener('keydown', (event) => {
    // A shortcut being given its keys has first call on them.
    if (event.defaultPrevented) return;
    if (event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey && event.key.toLowerCase() === 'f') {
      event.preventDefault();
      field.focus();
      field.select();
    }
    // In a box or a list, Esc is that one's.
    if (event.key === 'Escape' && looking && !event.target.closest('input, select')) {
      event.preventDefault();
      leave();
      field.focus({ preventScroll: true });
    }
  });

  // The section that was open is a way out too, and going there again doesn't change the address.
  nav.addEventListener('click', (event) => {
    const link = event.target.closest('a');
    if (link?.hash && link.hash === (location.hash || links.values().next().value.hash)) leave();
  });

  return { stop };
}
