// Pictures of the page in front: what's showing, the whole page, or a part picked with the mouse.
// The host takes them and holds on to the last one until it's copied, saved or let go.

import { ask, send } from './host.js';
import { S, current, titleOf } from './model.js';
import { $, toast } from './view.js';
import { cardOf, hideCard, showCard } from './toolcard.js';
import { inPage, leaveOff, pick, scrollBack, unpick, unroll } from './inpage.js';

/** The tallest picture taken, in the page's own units. Some pages never end. */
const TALLEST = 30_000;

/** Counts up with each picture, so what's left over from an earlier one knows to stop. */
let turn = 0;

const target = () => (S.glance ? S.tabs.get(S.glance.id) : current());

/** Opens the tool: drag or click on the page, or pick one of the two buttons. */
export async function openShot() {
  const tab = target();
  if (!tab?.loaded || tab.crashed) return;
  // The same keys put it away again.
  if (cardOf() === 'shot') return hideCard('shot');
  const mine = ++turn;
  showCard('shot', {
    icon: 'shot',
    text: 'Take a screenshot',
    note: 'Drag over the page, or click a part of it',
    actions: [{ label: 'Visible part', run: () => visible(tab) }, { label: 'Whole page', run: () => whole(tab) }],
    close: () => cancel(tab),
  });
  const part = await inPage(tab.id, pick, 'shot');
  if (mine !== turn || !part) return;
  const now = begin(tab);
  await inPage(tab.id, unpick);
  finish(tab, now, await ask('shot.take', { id: tab.id, clip: part, scale: window.devicePixelRatio }));
}

/** Calls off whatever is under way. */
function cancel(tab) {
  turn += 1;
  inPage(tab.id, unpick);
  send('shot.drop');
  // Uncovered once the page is back where it was.
  inPage(tab.id, leaveOff).then(() => setTimeout(() => cardOf() === 'shot' || uncover(), 80));
}

const begin = (tab) => {
  turn += 1;
  showCard('shot', { icon: 'shot', text: 'Taking the picture', progress: null, close: () => cancel(tab) });
  return turn;
};

async function visible(tab) {
  const mine = begin(tab);
  await inPage(tab.id, unpick);
  finish(tab, mine, await ask('shot.take', { id: tab.id }));
}

async function whole(tab) {
  const mine = begin(tab);
  await inPage(tab.id, unpick);
  // The page is scrolled to its end and back, so that all of it loads. It stays covered by how
  // it looked meanwhile, and nothing is seen to jump.
  const look = await ask('shot.take', { id: tab.id });
  if (mine !== turn) return;
  if (look) await cover(tab, look);
  const page = await inPage(tab.id, unroll, TALLEST);
  if (mine !== turn || !page) {
    if (page) inPage(tab.id, scrollBack, page.was.x, page.was.y);
    uncover();
    return mine === turn ? finish(tab, mine, null) : undefined;
  }
  const picture = await ask('shot.take', { id: tab.id, clip: { x: 0, y: 0, w: page.w, h: page.h }, scale: page.ratio });
  await inPage(tab.id, scrollBack, page.was.x, page.was.y);
  uncover();
  finish(tab, mine, picture, page.tall > page.h ? 'The page goes on: this is the top of it' : '');
}

const addressOf = (picture) => `drift://app/shot/${picture.n}.png`;

async function cover(tab, picture) {
  const hole = [...document.querySelectorAll('[data-view]')].find((each) => each.dataset.view === tab.id);
  if (!hole) return;
  const at = hole.getBoundingClientRect();
  const image = Object.assign(new Image(), { id: 'still', src: addressOf(picture), alt: '' });
  Object.assign(image.style, { left: `${at.left}px`, top: `${at.top}px`, width: `${at.width}px`, height: `${at.height}px`, borderRadius: getComputedStyle(hole).borderRadius });
  await image.decode().catch(() => {});
  uncover();
  document.body.append(image);
  await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
}

const uncover = () => $('still')?.remove();

function finish(tab, mine, picture, note = '') {
  if (mine !== turn) return;
  if (!picture) {
    hideCard('shot');
    toast('That picture couldn’t be taken', 3500, 'close');
    return;
  }
  const image = Object.assign(new Image(), { src: addressOf(picture), alt: 'The picture', draggable: false });
  const frame = Object.assign(document.createElement('div'), { className: 'picture' });
  // Wide ones are shown whole; a tall one shows its top and fades off.
  frame.classList.toggle('long', picture.h / picture.w > 1.15);
  frame.append(image);
  const show = () => {
    if (mine !== turn) return;
    showCard('shot', {
      icon: 'shot',
      text: `${picture.w} × ${picture.h}`,
      note,
      body: frame,
      actions: [{ label: 'Save', keys: 'Ctrl+S', run: () => save(tab) }, { label: 'Copy', keys: 'Enter or Ctrl+C', primary: true, run: copyIt }],
      close: () => {
        turn += 1;
        send('shot.drop');
      },
    });
    // So that Enter, Ctrl+C and Ctrl+S reach the card.
    send('ui.focus');
  };
  image.decode().then(show, show);
}

async function copyIt() {
  const done = await ask('shot.copy');
  if (done) hideCard('shot');
  toast(done ? 'Picture copied' : 'Could not copy', done ? 2200 : 3000, done ? 'copy' : 'close');
}

async function save(tab) {
  const now = new Date();
  const two = (number) => String(number).padStart(2, '0');
  const when = `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())} ${two(now.getHours())}.${two(now.getMinutes())}`;
  const name = await ask('shot.save', { name: `${titleOf(tab).slice(0, 80)} ${when}` });
  if (name) hideCard('shot');
  toast(name ? 'Saved to your downloads folder' : 'Could not save', name ? 2600 : 3000, name ? 'download' : 'close');
}

// With a picture on the card, the keys that copy and save act on it.
window.addEventListener('keydown', (event) => {
  if (cardOf() !== 'shot' || !$('toolcard').querySelector('.picture') || event.target instanceof HTMLInputElement) return;
  const key = event.key.toLowerCase();
  const buttons = $('toolcard').querySelectorAll('.actions button');
  if ((key === 'enter' && !event.ctrlKey && event.target.tagName !== 'BUTTON') || (key === 'c' && event.ctrlKey && !event.shiftKey)) buttons[1].click();
  else if (key === 's' && event.ctrlKey && !event.shiftKey) buttons[0].click();
  else return;
  event.preventDefault();
  event.stopPropagation();
}, true);

/** The Screenshot row in the address box's panel. */
export const shotRow = (tab) => tab?.url && { label: 'Take a screenshot', icon: 'shot', keys: 'Ctrl+Shift+S', run: openShot };
