// How a workspace looks: the glyphs and colours it can be given, and putting them on things.
// Letters of its name and no colour are what one has until it's given others.

const line = (paths) =>
  `<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths}</svg>`;

/** Name, then what it's called to whoever picks it, then the drawing. */
const DRAWN = [
  ['home', 'House', '<path d="M2.75 7.5 8 3l5.25 4.5"/><path d="M4.25 6.5v5.25A1.25 1.25 0 0 0 5.5 13h5a1.25 1.25 0 0 0 1.25-1.25V6.5"/>'],
  ['work', 'Briefcase', '<rect x="2.5" y="5.25" width="11" height="7.75" rx="1.75"/><path d="M6 5.25V4.5A1.5 1.5 0 0 1 7.5 3h1A1.5 1.5 0 0 1 10 4.5v.75M2.5 8.75h11"/>'],
  ['book', 'Book', '<path d="M8 4.5c-1.4-1-3-1.25-5.25-1.25v8.5C5 11.75 6.6 12 8 13c1.4-1 3-1.25 5.25-1.25v-8.5C11 3.25 9.4 3.5 8 4.5ZM8 4.5V13"/>'],
  ['code', 'Code', '<path d="M5.25 4.75 2 8l3.25 3.25M10.75 4.75 14 8l-3.25 3.25"/>'],
  ['pen', 'Pencil', '<path d="m3 13 .6-2.9 7.1-7.1a1.4 1.4 0 0 1 2 0l.3.3a1.4 1.4 0 0 1 0 2l-7.1 7.1L3 13ZM9.5 4.25l2.25 2.25"/>'],
  ['music', 'Music', '<path d="M6 11.75V4l6.5-1.25v7.75"/><circle cx="4.5" cy="11.75" r="1.5"/><circle cx="11" cy="10.5" r="1.5"/>'],
  ['play', 'Play', '<path d="M5 3.6v8.8a.6.6 0 0 0 .92.5l6.7-4.4a.6.6 0 0 0 0-1l-6.7-4.4A.6.6 0 0 0 5 3.6Z"/>'],
  ['game', 'Games', '<path d="M5 4.5h6a3 3 0 0 1 3 2.9l.2 2.7a1.7 1.7 0 0 1-3 1.2l-.9-1.1H5.7l-.9 1.1a1.7 1.7 0 0 1-3-1.2L2 7.4a3 3 0 0 1 3-2.9ZM5.5 6.4v2M4.5 7.4h2M10.75 7.4h.01"/>'],
  ['shop', 'Shopping', '<path d="M3.5 5.5h9l.6 6.35a1.25 1.25 0 0 1-1.25 1.4h-7.7a1.25 1.25 0 0 1-1.25-1.4l.6-6.35Z"/><path d="M5.75 7.5V5a2.25 2.25 0 0 1 4.5 0v2.5"/>'],
  ['money', 'Money', '<rect x="2.25" y="4" width="11.5" height="8.5" rx="1.75"/><path d="M13.75 6.75h-3a1.5 1.5 0 0 0 0 3h3"/>'],
  ['chart', 'Chart', '<path d="M3.5 13V8.5M8 13V3M12.5 13V6"/>'],
  ['chat', 'Messages', '<path d="M4.5 3h7a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2H7.25L4.5 13.25V11a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z"/>'],
  ['travel', 'Travel', '<path d="M13.25 2.75 2.5 6.5l4.25 2.75L9.5 13.5l3.75-10.75ZM6.75 9.25l2.5-2.5"/>'],
  ['leaf', 'Leaf', '<path d="M3 13c.5-2.75 2-5 5-6.25"/><path d="M4.25 10.25C2.75 5.5 6.5 2.75 13.25 3c.25 6.5-3.25 10-9 7.25Z"/>'],
  ['cup', 'Cup', '<path d="M3 6h8v4a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V6ZM11 7h1a1.5 1.5 0 0 1 0 3h-1M5.5 2.5v1.25M8.5 2.5v1.25"/>'],
  ['heart', 'Heart', '<path d="M8 13C4.5 10.5 2.5 8.6 2.5 6.25A2.9 2.9 0 0 1 8 5a2.9 2.9 0 0 1 5.5 1.25C13.5 8.6 11.5 10.5 8 13Z"/>'],
  ['star', 'Star', '<path d="m8 2.6 1.65 3.45 3.75.5-2.75 2.6.7 3.75L8 11.05 4.65 12.9l.7-3.75-2.75-2.6 3.75-.5L8 2.6Z"/>'],
];

export const GLYPHS = new Map(DRAWN.map(([name, label, paths]) => [name, { label, svg: line(paths) }]));

/** The colours, as places on the wheel. How light and how strong they are is the theme's. */
export const HUES = new Map([
  ['red', { label: 'Red', at: 22 }],
  ['orange', { label: 'Orange', at: 55 }],
  ['yellow', { label: 'Yellow', at: 90 }],
  ['green', { label: 'Green', at: 150 }],
  ['teal', { label: 'Teal', at: 195 }],
  ['blue', { label: 'Blue', at: 250 }],
  ['violet', { label: 'Violet', at: 295 }],
  ['pink', { label: 'Pink', at: 350 }],
]);

/** The letters that stand for a workspace with no glyph. */
export const letters = (space) => [...(space.name ?? '').trim()].slice(0, 2).join('') || '·';

/** Puts a workspace's colour on an element and what's in it, as `--tone`. */
export function tone(element, hue) {
  const at = HUES.get(hue)?.at;
  element.classList.toggle('toned', at !== undefined);
  // Only when it's another: all that's in the element is worked out again for it.
  const now = at === undefined ? '' : String(at);
  if (element.style.getPropertyValue('--hue') !== now) element.style.setProperty('--hue', now);
}

/** Puts a workspace's glyph or letters in a slot, and its colour on it. */
export function dress(slot, space) {
  const glyph = GLYPHS.get(space.icon);
  const key = glyph ? `glyph:${space.icon}` : `text:${letters(space)}`;
  if (slot.dataset.look !== key) {
    slot.dataset.look = key;
    if (glyph) slot.innerHTML = glyph.svg;
    else slot.textContent = letters(space);
  }
  tone(slot, space.hue);
}
