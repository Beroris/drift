// How things move. Nothing in the interface jumps to a new place or blinks out: what shifts
// slides there, what arrives fades in, and what leaves fades away. All of it is short and eases
// out, so it never holds anything up.

/** The curve everything travels on: quick off the mark, a long soft stop. */
export const GLIDE = 'cubic-bezier(0.2, 0, 0, 1)';
export const SLIDE = { duration: 190, easing: GLIDE };

// The same curve worked out for a moment in time, for what's moved a frame at a time.
const [X1, Y1, X2, Y2] = GLIDE.match(/[\d.]+/g).map(Number);
const curve = (a, b, t) => 3 * a * t * (1 - t) ** 2 + 3 * b * t * t * (1 - t) + t ** 3;
export function eased(time) {
  let low = 0;
  let high = 1;
  for (let turn = 0; turn < 18; turn++) {
    const middle = (low + high) / 2;
    if (curve(X1, X2, middle) < time) low = middle;
    else high = middle;
  }
  return curve(Y1, Y2, (low + high) / 2);
}

const calm = matchMedia('(prefers-reduced-motion: reduce)');
/** True when Windows is set to show no animations. */
export const still = () => calm.matches;

const sliding = new Map();

/** Stops the slides under way, leaving everything where it belongs. */
export function settle() {
  for (const running of sliding.values()) running.cancel();
  sliding.clear();
}

/** Runs `change`, then slides each of `elements` from where it was to where it is now. One
 *  that's mid-slide carries on from where it had got to. */
export function slide(elements, change) {
  const before = new Map(elements.map((each) => [each, each.getBoundingClientRect()]));
  settle();
  change();
  for (const [each, was] of before) from(each, was);
}

/** Slides `element` to where it is now from where `was` says it stood. */
export function from(element, was) {
  // What wasn't there to be seen has nowhere to slide from.
  if (still() || !element.isConnected || (!was.width && !was.height)) return;
  const now = element.getBoundingClientRect();
  const dx = was.left - now.left;
  const dy = was.top - now.top;
  if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) return;
  const running = element.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'none' }], SLIDE);
  sliding.set(element, running);
  running.finished.then(() => sliding.get(element) === running && sliding.delete(element), () => {});
}

/** Where `element` is in the window, for a glance to come out of, or null if it isn't showing. */
export function placeOf(element) {
  const { left, top, width, height } = element?.getBoundingClientRect() ?? {};
  return width && height ? { x: left, y: top, w: width, h: height } : null;
}

/** Something new: it fades in, a touch small at first. */
export function arrive(element) {
  if (!still()) element.animate([{ opacity: 0, transform: 'scale(0.96)' }, { opacity: 1, transform: 'none' }], SLIDE);
}

/** Something taken away: a copy of it fades out where it was, over whatever closes in. `was` is
 *  where it stood, and `into` is what the copy is put in. */
export function depart(element, was, into) {
  if (still() || !was.width || !was.height) return;
  const ghost = element.cloneNode(true);
  delete ghost.dataset.id;
  ghost.removeAttribute('id');
  ghost.classList.add('ghost');
  Object.assign(ghost.style, { left: `${was.left}px`, top: `${was.top}px`, width: `${was.width}px`, height: `${was.height}px` });
  into.append(ghost);
  ghost.animate([{ opacity: 1, transform: 'none' }, { opacity: 0, transform: 'scale(0.96)' }], { duration: 130, easing: 'ease-out', fill: 'forwards' }).finished.then(() => ghost.remove(), () => ghost.remove());
}

/** Uncovers what's in a folder as it opens, or covers it as it shuts, along the edge of the rows
 *  under it as they slide. `rows` are { element, box }, standing one under another, and `view` is
 *  the part of the window they may show in. What's seen is a copy, put in `into`. */
export function curtain(rows, view, into, opening) {
  if (still() || !rows.length) return;
  const top = rows[0].box.top;
  const sheet = Object.assign(document.createElement('div'), { className: 'curtain' });
  Object.assign(sheet.style, { left: `${view.left}px`, top: `${view.top}px`, width: `${view.width}px`, height: `${view.height}px` });
  const inner = document.createElement('div');
  Object.assign(inner.style, { top: `${top - view.top}px`, height: `${rows.at(-1).box.bottom - top}px` });
  sheet.append(inner);
  for (const { element, box } of rows) {
    const copy = element.cloneNode(true);
    delete copy.dataset.id;
    Object.assign(copy.style, { left: `${box.left - view.left}px`, top: `${box.top - top}px`, width: `${box.width}px` });
    inner.append(copy);
    if (opening) element.animate([{ opacity: 0 }, { opacity: 0 }], SLIDE.duration);
  }
  into.append(sheet);
  const ends = [{ clipPath: 'inset(0 0 100% 0)', opacity: 0.3 }, { clipPath: 'inset(0 0 0% 0)', opacity: 1 }];
  const done = () => sheet.remove();
  inner.animate(opening ? ends : ends.reverse(), { ...SLIDE, fill: 'forwards' }).finished.then(done, done);
}

const leaving = new WeakMap();

/** Puts a panel away: it fades out, then `done` runs (by default, it's hidden). It takes no
 *  clicks on the way out. `inner` is the part that shrinks a little as it goes. */
export function leave(panel, { inner = panel, done = () => (panel.hidden = true) } = {}) {
  if (leaving.has(panel)) return;
  if (still() || panel.hidden) return done();
  panel.classList.add('leaving');
  const timing = { duration: 110, easing: 'ease-out', fill: 'forwards' };
  const running = [panel.animate([{ opacity: 1 }, { opacity: 0 }], timing)];
  if (inner) running.push(inner.animate([{ transform: 'none' }, { transform: 'scale(0.98)' }], timing));
  leaving.set(panel, running);
  running[0].finished.then(() => {
    if (leaving.get(panel) !== running) return;
    done();
    stay(panel);
  }, () => {});
}

/** Wanted again before it had gone: it stays, as it was. */
export function stay(panel) {
  const running = leaving.get(panel);
  if (!running) return;
  leaving.delete(panel);
  for (const each of running) each.cancel();
  panel.classList.remove('leaving');
}

/** Moves a list's highlight to `row`, gliding there from the row it was on. The highlight is the
 *  list's own (see `.lit` in the stylesheet); with no row, it's put away. */
export function highlight(list, row) {
  if (!row) return list.classList.remove('lit', 'gliding');
  list.style.setProperty('--lit-y', `${row.offsetTop}px`);
  list.style.setProperty('--lit-h', `${row.offsetHeight}px`);
  if (list.classList.contains('lit')) return;
  // It appears on the row; only after that does it glide.
  list.classList.remove('gliding');
  list.classList.add('lit');
  list.getBoundingClientRect();
  list.classList.add('gliding');
}
