// Changing how a site looks, for good: parts of it hidden, a colour laid over it, or made dark
// or light.
//
// A site nobody has changed gets nothing at all. The colour is drawn by the interface, over the
// hole the page shows through, so the page has no part in it; the dark is the engine's own, and
// the light is the site's own where it has one; only hiding something, or turning over the
// colours of a site with no light side, puts a style in the page (see page.rs, zap.js, turn.js).

import { ask, send, on } from './host.js';
import { S, current, changed, host, watch } from './model.js';
import { $, toast } from './view.js';
import { icons } from './icons.js';
import { hideCard, showCard } from './toolcard.js';
import { inPage, isDark, pick, unpick } from './inpage.js';

/** What's been changed, by site: `{ zaps: [selectors], dark, light, tint: { h, s, over } }`.
 *  `light` is 'own' where the site has a light side to show and 'turned' where it hasn't. */
let boosts = {};
on('init', () => ask('store.get', { key: 'boosts' }).then((kept) => {
  boosts = kept ?? {};
  changed();
}));

const siteOf = (tab) => (tab && /^https?:/.test(tab.url) ? host(tab.url) : '');

/** Changes what's kept about a site. With nothing left to keep, the site is forgotten. */
function set(site, change) {
  const next = { ...boosts[site], ...change };
  if (!next.zaps?.length) delete next.zaps;
  if (!next.dark) delete next.dark;
  if (!next.light) delete next.light;
  if (!next.tint) delete next.tint;
  boosts = { ...boosts };
  if (Object.keys(next).length) boosts[site] = next;
  else delete boosts[site];
  send('boosts.set', { value: boosts });
  changed();
}

// ---------- The colour ----------

const HUES = [['Red', 25], ['Orange', 55], ['Yellow', 92], ['Green', 148], ['Teal', 190], ['Blue', 245], ['Purple', 295], ['Pink', 350]];

/** A colour for over a page: pale over a light one and deep over a dark one, so that its words
 *  stay easy to read. */
function wash(boost) {
  if (!boost?.tint) return '';
  const { h, s, over } = boost.tint;
  const dark = !boost.light && (boost.dark || over === 'dark');
  return dark ? `oklch(0.42 0.14 ${h} / ${(s * 0.42).toFixed(3)})` : `oklch(0.74 0.17 ${h} / ${(s * 0.42).toFixed(3)})`;
}

let trying = null;

function tint() {
  for (const pane of document.querySelectorAll('#panes .pane[data-view]')) {
    const site = siteOf(S.tabs.get(pane.dataset.view));
    const colour = S.window.fullscreen ? '' : wash(trying?.site === site ? trying.boost : boosts[site]);
    if ((pane.dataset.wash ?? '') === colour) continue;
    pane.dataset.wash = colour;
    pane.style.backgroundColor = colour;
  }
}
watch(tint);

// ---------- Hiding parts ----------

/** Lets parts of a page be clicked away, one after another, until it's called off. */
async function zap(tab) {
  const site = siteOf(tab);
  if (!site) return;
  let on = true;
  let hidden = 0;
  const done = () => {
    on = false;
    inPage(tab.id, unpick);
  };
  const say = () => showCard('zap', {
    icon: 'zap',
    text: hidden ? `${hidden} hidden` : 'Click something to hide it',
    note: hidden ? `They stay hidden on ${site}` : '',
    actions: [...(hidden ? [{ label: 'Undo', run: () => {
      hidden -= 1;
      set(site, { zaps: (boosts[site]?.zaps ?? []).slice(0, -1) });
      say();
    } }] : []), { label: 'Done', primary: true, run: () => hideCard('zap') }],
    close: done,
  });
  say();
  while (on) {
    const found = await inPage(tab.id, pick, 'zap');
    if (!on) break;
    if (!found) {
      // The page was left. What it goes to can be picked from too, once it's there.
      hideCard('zap');
      break;
    }
    set(site, { zaps: [...(boosts[site]?.zaps ?? []).filter((each) => each !== found), found] });
    hidden += 1;
    say();
  }
}

// ---------- The panel's row ----------

const make = (tag, className, text) => Object.assign(document.createElement(tag), { className, ...(text === undefined ? {} : { textContent: text }) });

/** A row with a switch at its end. `say` gives it another name and glyph. */
function toggle(label, icon, on, change) {
  const row = make('button', 'item toggle');
  row.setAttribute('role', 'switch');
  const glyph = make('span', 'glyph');
  const name = make('span', 'name');
  row.append(glyph, name, make('span', 'switch'));
  row.say = (text, picture) => {
    name.textContent = text;
    glyph.innerHTML = icons[picture];
  };
  const draw = () => row.setAttribute('aria-checked', String(on));
  row.addEventListener('click', () => {
    on = !on;
    draw();
    change(on);
  });
  row.say(label, icon);
  draw();
  return row;
}

/** Shows a dark site light. Its own light side is asked for first; a site that stays dark all the
 *  same has its colours turned over instead. */
async function lighten(tab, site, on) {
  if (!on) return set(site, { light: false });
  set(site, { light: 'own', dark: false });
  if (!(await inPage(tab.id, isDark, 'light'))) return;
  // Still dark. A site that fades from one side to the other gets a moment to finish.
  await new Promise((resolve) => setTimeout(resolve, 220));
  if ((await inPage(tab.id, isDark)) && boosts[site]?.light === 'own') set(site, { light: 'turned' });
}

/** The one switch for dark and light. It offers what the site isn't: there's nothing to gain from
 *  making a dark site dark. `ground` says which the site is of its own, once that's known. */
function shade(tab, site, ground) {
  const kept = () => (boosts[site]?.light ? 'light' : boosts[site]?.dark ? 'dark' : '');
  let to = kept() || (ground.dark ? 'light' : 'dark');
  const words = () => (to === 'light' ? ['Make it light', 'sun'] : ['Make it dark', 'sleep']);
  const row = toggle(...words(), !!kept(), (on) => (to === 'light' ? lighten(tab, site, on) : set(site, { dark: on, light: false })));
  // Asked a moment ago, and the row may be showing before the page has answered.
  let touched = false;
  row.addEventListener('click', () => (touched = true));
  ground.known.then(() => {
    if (touched || kept() || !row.isConnected) return;
    to = ground.dark ? 'light' : 'dark';
    row.say(...words());
  });
  return row;
}

/** The colours to choose from, and how strong the one chosen is. */
function colours(site, over) {
  const box = make('div', 'colours');
  const row = make('div', 'swatches');
  const strength = Object.assign(make('input', ''), { type: 'range', min: 10, max: 100, step: 1, title: 'Strength' });
  strength.setAttribute('aria-label', 'Strength');
  const slider = make('div', 'range');
  slider.append(strength);
  let now = boosts[site]?.tint ?? null;
  const draw = () => {
    for (const each of row.children) each.setAttribute('aria-checked', String(each.dataset.h === String(now?.h ?? '')));
    strength.value = Math.round((now?.s ?? 0.45) * 100);
    strength.style.setProperty('--at', `${((strength.value - 10) / 90) * 100}%`);
    strength.disabled = !now;
    slider.classList.toggle('off', !now);
  };
  const choose = (h) => {
    now = h === null ? null : { h, s: now?.s ?? 0.45, over };
    set(site, { tint: now });
    draw();
  };
  for (const [name, h] of [['No colour', null], ...HUES]) {
    const swatch = make('button', h === null ? 'swatch none' : 'swatch');
    swatch.title = name;
    swatch.setAttribute('role', 'radio');
    swatch.dataset.h = h ?? '';
    if (h !== null) swatch.style.setProperty('--colour', `oklch(0.72 0.15 ${h})`);
    swatch.addEventListener('click', () => choose(h));
    row.append(swatch);
  }
  strength.addEventListener('input', () => {
    now = { ...now, s: strength.value / 100 };
    trying = { site, boost: { ...boosts[site], tint: now } };
    draw();
    tint();
  });
  strength.addEventListener('change', () => {
    trying = null;
    set(site, { tint: now });
  });
  strength.addEventListener('keydown', (event) => event.key !== 'Escape' && event.stopPropagation());
  draw();
  box.append(row, slider);
  return box;
}

/** The Restyle row in the address box's panel. */
export function boostRow(tab) {
  const site = siteOf(tab);
  if (!site) return null;
  let over = boosts[site]?.tint?.over ?? 'light';
  // What the site is of its own. One that's been made dark or light already isn't asked: the row
  // says what was done to it.
  const ground = { dark: false, known: null };
  ground.known = inPage(tab.id, isDark).then((dark) => {
    ground.dark = !!dark;
    if (!boosts[site]?.tint) over = dark ? 'dark' : 'light';
  });
  return {
    label: 'Restyle site',
    icon: 'restyle',
    items: () => {
      const { zaps = [] } = boosts[site] ?? {};
      const count = zaps.length;
      return [
        { heading: site },
        { label: 'Hide parts of the page', icon: 'zap', run: () => zap(tab) },
        count > 0 && { label: count === 1 ? 'Show the hidden part' : `Show the ${count} hidden parts`, icon: 'undo', run: () => {
          set(site, { zaps: [] });
          toast(count === 1 ? 'The part is back' : `All ${count} parts are back`, 2200, 'undo');
        } },
        { make: () => shade(tab, site, ground) },
        null,
        { heading: 'Colour' },
        { make: () => colours(site, over) },
        boosts[site] && null,
        boosts[site] && { label: 'Undo everything here', icon: 'trash', run: () => {
          set(site, { zaps: [], dark: false, light: false, tint: null });
          toast(`${site} is as it was`, 2200, 'undo');
        } },
      ];
    },
  };
}

export const zapCurrent = () => current() && zap(current());
