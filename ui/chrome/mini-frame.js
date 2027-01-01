// Runs in the frame of a mini window, in the interface's own process. It only draws: what the page
// is doing, and what a button does, are the interface's to know (see mini.js).

import { icons } from './icons.js';
import { linux } from '../shared/platform.js';
import { dragged } from './dragged.js';
import { addressLine, fitAddress } from './site.js';

const $ = (id) => document.getElementById(id);
const id = location.hash.slice(1);
const ours = window.opener?.driftMini;
const body = document.body;

$('back').innerHTML = icons.back;
$('win-min').innerHTML = icons.min;
$('win-close').innerHTML = icons.shut;
$('keep').querySelector('.glyph').innerHTML = icons.newtab;

const lead = $('address').querySelector('.lead');
const where = $('address').querySelector('.where');

/** Puts `inside` in `slot`, if what's there isn't `key` already, so it only fades in when it's new. */
function put(slot, key, inside) {
  if (slot.dataset.key === key) return;
  slot.dataset.key = key;
  slot.innerHTML = '';
  slot.append(...inside());
}

const glyph = (svg) => () => [Object.assign(document.createElement('span'), { innerHTML: svg })];
const words = (text, className = '') => Object.assign(document.createElement('span'), { textContent: text, className });

const measure = () => fitAddress(where);

function draw(mini) {
  Object.assign(document.documentElement.dataset, mini.look);
  document.documentElement.toggleAttribute('data-private', mini.private);
  document.title = mini.title || 'Drift';
  body.classList.toggle('inactive', mini.active === false);
  $('back').hidden = !mini.back;
  $('address').classList.toggle('said', !!mini.said);
  if (mini.said) {
    put(lead, 'said', glyph(icons.check));
    put(where, 'said', () => [words(mini.said)]);
  } else {
    if (mini.loading) put(lead, 'spin', () => [words('', 'spinner')]);
    else put(lead, mini.icon, glyph(icons[mini.icon]));
    put(where, `${mini.host} ${mini.rest}`, () => (mini.host ? addressLine(mini.host, mini.rest) : [words(mini.rest, 'rest')]));
  }
  const max = $('win-max');
  max.innerHTML = mini.maximised ? icons.restore : icons.max;
  max.title = mini.maximised ? 'Restore' : 'Maximise';
  max.setAttribute('aria-label', max.title);
  measure();
}

for (const [button, what] of Object.entries({ back: 'back', address: 'copy', keep: 'keep', 'win-min': 'min', 'win-max': 'max', 'win-close': 'close' })) {
  $(button).addEventListener('click', () => ours.act(id, what));
}
new ResizeObserver(measure).observe(where);
document.fonts.ready.then(measure);
if (linux) dragged((target) => target.closest('#bar') && !target.closest('button'), { move: () => ours.act(id, 'drag'), max: () => ours.act(id, 'max'), menu: () => ours.act(id, 'menu') });
window.addEventListener('contextmenu', (event) => event.preventDefault());
ours?.join(id, draw);
