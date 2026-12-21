// Pictures of the page in front: what's showing, the whole page, or a part picked with the mouse.
// The host takes them and holds on to the last one until it's copied, saved or let go.

import { ask, send } from './host.js';
import { S, current, saveSettings, titleOf } from './model.js';
import { $, toast } from './view.js';
import { menuOpen } from './menu.js';
import { cardOf, hideCard, showCard } from './toolcard.js';
import { inPage, leaveOff, pick, scrollBack, unpick, unroll } from './inpage.js';

/** The tallest picture taken, in the page's own units. Some pages never end. */
const TALLEST = 30_000;

/** Counts up with each picture, so what's left over from an earlier one knows to stop. */
let turn = 0;

const target = () => (S.glance ? S.tabs.get(S.glance.id) : current());

/** What was chosen last, which Enter chooses again: `take` is 'visible' or 'whole', and `then` is
 *  'copy' or 'save'. A part that was dragged isn't kept: a key can't drag, and the page is ready
 *  for the mouse whenever the tool is open. */
const usual = () => {
  const { take, then } = S.settings.shot ?? {};
  return { take: take === 'whole' ? 'whole' : 'visible', then: then === 'save' ? 'save' : 'copy' };
};

function keep(change) {
  const next = { ...usual(), ...change };
  if (JSON.stringify(next) === JSON.stringify(S.settings.shot)) return;
  S.settings.shot = next;
  saveSettings();
  send('tell', { message: { e: 'settings', settings: S.settings } });
}

/** Gives the page the keyboard back, unless something else has been opened to type in. */
function back(tab) {
  if (tab === target() && !menuOpen() && !document.activeElement?.matches('input, textarea')) send('view.focus', { id: tab.id });
}

/** Opens the tool: drag or click on the page, or pick one of the two buttons. With a `kind`,
 *  'visible' or 'whole', that picture is taken at once; 'part' is the tool as it opens. */
export async function openShot(kind = '') {
  const tab = target();
  if (!tab?.loaded || tab.crashed) return;
  if (cardOf() === 'shot') {
    hideCard('shot');
    // The same keys put it away again.
    if (!kind) return;
  }
  if (kind === 'visible') return visible(tab);
  if (kind === 'whole') return whole(tab);
  const mine = ++turn;
  const button = (take, label, run) => ({ label, primary: usual().take === take, keys: usual().take === take ? 'Enter' : '', run: () => run(tab) });
  showCard('shot', {
    icon: 'shot',
    text: 'Take a screenshot',
    note: 'Drag over the page, or click a part of it',
    actions: [button('visible', 'Visible part', visible), button('whole', 'Whole page', whole)],
    close: () => cancel(tab),
  });
  // So that Enter reaches the card, and not whatever is being typed in on the page.
  send('ui.focus');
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
  // `whole` puts the page back where it was, and then uncovers it.
  inPage(tab.id, leaveOff);
  back(tab);
}

/** Enter was pressed while the picture was still being taken: what's usual is done once it's here. */
let eager = false;

const begin = (tab) => {
  turn += 1;
  eager = false;
  showCard('shot', { icon: 'shot', text: 'Taking the picture', progress: null, close: () => cancel(tab) });
  send('ui.focus');
  return turn;
};

async function visible(tab) {
  keep({ take: 'visible' });
  const mine = begin(tab);
  await inPage(tab.id, unpick);
  finish(tab, mine, await ask('shot.take', { id: tab.id }));
}

async function whole(tab) {
  keep({ take: 'whole' });
  const mine = begin(tab);
  await inPage(tab.id, unpick);
  // The page is scrolled to its end and back, so that all of it loads. It stays covered by how
  // it looked meanwhile, and nothing is seen to jump.
  const look = await ask('shot.take', { id: tab.id, quick: true });
  if (mine !== turn) return;
  const still = look && await cover(tab, look);
  if (mine !== turn) return void still?.remove();
  const page = await inPage(tab.id, unroll, TALLEST);
  if (mine !== turn || !page) {
    if (page) await inPage(tab.id, scrollBack, page.was.x, page.was.y);
    still?.remove();
    return mine === turn ? finish(tab, mine, null) : undefined;
  }
  const picture = await ask('shot.take', { id: tab.id, clip: { x: 0, y: 0, w: page.w, h: page.h }, scale: page.ratio });
  await inPage(tab.id, scrollBack, page.was.x, page.was.y);
  still?.remove();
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
  $('still')?.remove();
  document.body.append(image);
  await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  return image;
}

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
    const { then } = usual();
    showCard('shot', {
      icon: 'shot',
      text: `${picture.w} × ${picture.h}`,
      note,
      body: frame,
      actions: [
        { label: 'Save', keys: then === 'save' ? 'Enter or Ctrl+S' : 'Ctrl+S', primary: then === 'save', run: () => save(tab) },
        { label: 'Copy', keys: then === 'copy' ? 'Enter or Ctrl+C' : 'Ctrl+C', primary: then === 'copy', run: copyIt },
      ],
      close: () => {
        turn += 1;
        send('shot.drop');
        back(tab);
      },
    });
    // So that Enter, Ctrl+C and Ctrl+S reach the card.
    send('ui.focus');
    if (eager) $('toolcard').querySelector('.actions .primary').click();
  };
  image.decode().then(show, show);
}

async function copyIt() {
  const done = await ask('shot.copy');
  if (done) {
    keep({ then: 'copy' });
    hideCard('shot');
  }
  toast(done ? 'Picture copied' : 'Could not copy', done ? 2200 : 3000, done ? 'copy' : 'close');
}

async function save(tab) {
  const now = new Date();
  const two = (number) => String(number).padStart(2, '0');
  const when = `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())} ${two(now.getHours())}.${two(now.getMinutes())}`;
  const name = await ask('shot.save', { name: `${titleOf(tab).slice(0, 80)} ${when}` });
  if (name) {
    keep({ then: 'save' });
    hideCard('shot');
  }
  toast(name ? 'Saved to your downloads folder' : 'Could not save', name ? 2600 : 3000, name ? 'download' : 'close');
}

// Enter does what's usual: takes the picture, and then copies or saves it. With a picture on the
// card, the keys that copy and save act on it too.
window.addEventListener('keydown', (event) => {
  if (cardOf() !== 'shot' || menuOpen() || event.target.matches?.('input, textarea')) return;
  const card = $('toolcard');
  const key = event.key.toLowerCase();
  const pictured = !!card.querySelector('.picture');
  const buttons = card.querySelectorAll('.actions button');
  const alone = !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey;
  // A button on the card that was tabbed to is the one Enter presses.
  if (key === 'enter' && alone && !event.target.closest?.('#toolcard button')) {
    // One long press is one press.
    if (event.repeat) ;
    else if (buttons.length) card.querySelector('.actions .primary').click();
    else eager = true;
  } else if (pictured && key === 'c' && event.ctrlKey && !event.shiftKey) buttons[1].click();
  else if (pictured && key === 's' && event.ctrlKey && !event.shiftKey) buttons[0].click();
  else return;
  event.preventDefault();
  event.stopPropagation();
}, true);

/** The Screenshot row in the address box's panel. */
export const shotRow = (tab) => tab?.url && {
  label: 'Take a screenshot',
  icon: 'shot',
  items: [
    { label: 'Part of the page', keys: 'Ctrl+Shift+S', run: () => openShot('part') },
    { label: 'Visible part', run: () => openShot('visible') },
    { label: 'Whole page', run: () => openShot('whole') },
  ],
};
