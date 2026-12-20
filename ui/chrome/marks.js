// Icons a user can give a tab or a folder: a set drawn for Drift, in the one line weight of its
// other glyphs, or any emoji. One is kept as a short word: `star` for a drawn one, or the emoji.

const line = (paths) =>
  `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths}</svg>`;

const drawn = {
  star: line('<path d="m8 2.5 1.65 3.5 3.85.5-2.8 2.65.7 3.85L8 11.15 4.6 13l.7-3.85L2.5 6.5 6.35 6 8 2.5Z"/>'),
  heart: line('<path d="M8 13.25C4.75 11 2.5 9 2.5 6.4A2.85 2.85 0 0 1 8 5.2a2.85 2.85 0 0 1 5.5 1.2c0 2.6-2.25 4.6-5.5 6.85Z"/>'),
  home: line('<path d="M2.75 7.5 8 3l5.25 4.5"/><path d="M4.25 6.5v5.25c0 .7.55 1.25 1.25 1.25h5c.7 0 1.25-.55 1.25-1.25V6.5"/>'),
  ribbon: line('<path d="M4.5 4A1.25 1.25 0 0 1 5.75 2.75h4.5A1.25 1.25 0 0 1 11.5 4v9.25L8 10.5l-3.5 2.75V4Z"/>'),
  flag: line('<path d="M4 13.5v-11M4 3.25h7.75L10.25 6l1.5 2.75H4"/>'),
  bolt: line('<path d="M9 2.25 4 9h3.5L7 13.75 12 7H8.5L9 2.25Z"/>'),
  mail: line('<rect x="2.25" y="3.5" width="11.5" height="9" rx="2"/><path d="m2.75 5 5.25 4 5.25-4"/>'),
  chat: line('<path d="M4.5 3h7a2 2 0 0 1 2 2v4a2 2 0 0 1-2 2H7.75L5 13.5V11h-.5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z"/>'),
  day: line('<rect x="2.75" y="3.5" width="10.5" height="9.75" rx="2"/><path d="M2.75 6.75h10.5M5.5 2.25v2M10.5 2.25v2"/>'),
  clock: line('<circle cx="8" cy="8" r="5.5"/><path d="M8 5v3.25l2 1.5"/>'),
  check: line('<circle cx="8" cy="8" r="5.5"/><path d="m5.75 8.25 1.6 1.6 3-3.5"/>'),
  note: line('<path d="M4.75 2.5h4.5l3.25 3.25v6a1.75 1.75 0 0 1-1.75 1.75h-6A1.75 1.75 0 0 1 3 11.75v-7.5A1.75 1.75 0 0 1 4.75 2.5Z"/><path d="M5.75 7.75h4M5.75 10.25h2.5"/>'),
  book: line('<path d="M8 4.5C6.75 3.4 5 3 2.5 3v9c2.5 0 4.25.4 5.5 1.5 1.25-1.1 3-1.5 5.5-1.5V3C11 3 9.25 3.4 8 4.5ZM8 4.5v9"/>'),
  pen: line('<path d="m3 13 .6-2.9 6.9-6.9a1.4 1.4 0 0 1 2 0l.3.3a1.4 1.4 0 0 1 0 2L5.9 12.4 3 13ZM9.25 4.5 11.5 6.75"/>'),
  code: line('<path d="m5.25 5-3 3 3 3M10.75 5l3 3-3 3M9.1 3.5 6.9 12.5"/>'),
  prompt: line('<rect x="2.25" y="3" width="11.5" height="10" rx="2"/><path d="m5 6.25 2 1.75-2 1.75M8.75 10h2.25"/>'),
  flask: line('<path d="M6.25 2.5h3.5M6.75 2.5v4L3.6 11.6a1.25 1.25 0 0 0 1.1 1.9h6.6a1.25 1.25 0 0 0 1.1-1.9L9.25 6.5v-4M5 9.75h6"/>'),
  chart: line('<path d="M3.25 13V9.5M8 13V3.25M12.75 13V6.5"/>'),
  case: line('<rect x="2.25" y="5" width="11.5" height="8" rx="2"/><path d="M5.75 5V4A1.25 1.25 0 0 1 7 2.75h2A1.25 1.25 0 0 1 10.25 4v1M2.5 8.5h11"/>'),
  cart: line('<path d="M2 3h1.5l1.4 6.6c.1.5.5.9 1.05.9h5c.5 0 .9-.35 1.05-.8L13.25 5H4"/><path d="M6.25 13.1h.01M10.75 13.1h.01" stroke-width="2"/>'),
  coin: line('<circle cx="8" cy="8" r="5.5"/><path d="M9.75 6.25C9.4 5.6 8.8 5.4 8 5.4c-1 0-1.75.45-1.75 1.25 0 1.75 3.6.9 3.6 2.7 0 .8-.8 1.25-1.85 1.25-.9 0-1.55-.3-1.9-.95M8 4.5v7"/>'),
  music: line('<path d="M6 11.75V4l7-1.25v7.5"/><circle cx="4.25" cy="11.75" r="1.75"/><circle cx="11.25" cy="10.25" r="1.75"/>'),
  play: line('<path d="M5 3.75v8.5c0 .5.5.75.9.5l6.6-4.25a.6.6 0 0 0 0-1L5.9 3.25c-.4-.25-.9 0-.9.5Z"/>'),
  film: line('<rect x="2.25" y="3.25" width="11.5" height="9.5" rx="2"/><path d="M5.25 3.5v9M10.75 3.5v9M2.5 8h11"/>'),
  camera: line('<path d="M5.5 4.5 6.5 3h3l1 1.5h1.25a1.75 1.75 0 0 1 1.75 1.75v5A1.75 1.75 0 0 1 11.75 13h-7.5a1.75 1.75 0 0 1-1.75-1.75v-5A1.75 1.75 0 0 1 4.25 4.5H5.5Z"/><circle cx="8" cy="8.6" r="2.1"/>'),
  game: line('<path d="M5 4.5h6a3 3 0 0 1 2.95 2.5l.4 2.6a1.9 1.9 0 0 1-3.35 1.5L10 10H6l-1 1.1a1.9 1.9 0 0 1-3.35-1.5L2.05 7A3 3 0 0 1 5 4.5Z"/><path d="M5.25 6.5v1.75M4.4 7.4h1.75M10.75 7.4h.01" />'),
  cup: line('<path d="M3 5.5h8V10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3V5.5ZM11 6.5h.75a1.75 1.75 0 0 1 0 3.5H11M5.5 2.5v1M8.5 2.5v1"/>'),
  plane: line('<path d="M13.5 2.5 2.5 6.75l4.25 2.5 2.5 4.25L13.5 2.5ZM6.75 9.25 13.5 2.5"/>'),
  map: line('<path d="M8 13.75C5.25 11 3.75 8.9 3.75 6.75a4.25 4.25 0 0 1 8.5 0C12.25 8.9 10.75 11 8 13.75Z"/><circle cx="8" cy="6.75" r="1.5"/>'),
  leaf: line('<path d="M3 13c.5-2.5 2-4.5 5-6M4 11C2.5 6.5 6 3 13 3c.25 7-3.5 10.25-9 8Z"/>'),
  sun: line('<circle cx="8" cy="8" r="2.75"/><path d="M8 1.75v1M8 13.25v1M1.75 8h1M13.25 8h1M3.6 3.6l.7.7M11.7 11.7l.7.7M12.4 3.6l-.7.7M4.3 11.7l-.7.7"/>'),
  person: line('<circle cx="8" cy="5.25" r="2.5"/><path d="M3.25 13.25c.35-2.5 2.2-3.75 4.75-3.75s4.4 1.25 4.75 3.75"/>'),
  key: line('<circle cx="5.25" cy="10.75" r="2.75"/><path d="m7.25 8.75 5.5-5.5M10.5 5.5l1.75 1.75"/>'),
  cloud: line('<path d="M4.75 12.5a2.75 2.75 0 0 1-.3-5.5 3.75 3.75 0 0 1 7.2.6 2.5 2.5 0 0 1-.4 4.9h-6.5Z"/>'),
  tool: line('<path d="M13 5.1 10.9 7.2 8.8 5.1 10.9 3A3.5 3.5 0 0 0 6.6 7.6L2.9 11.3a1.3 1.3 0 0 0 1.8 1.8l3.7-3.7A3.5 3.5 0 0 0 13 5.1Z"/>'),
};

export const MARKS = Object.keys(drawn);

/** The markup of an icon, or nothing for a word that isn't one. */
export function markup(mark) {
  if (Object.hasOwn(drawn, mark)) return drawn[mark];
  return isEmoji(mark) ? mark : '';
}

/** Whether `text` is an emoji, which is all that's taken besides the drawn ones. */
export const isEmoji = (text) => /^[\p{Extended_Pictographic}\p{Regional_Indicator}\p{Emoji_Component}\u200d\ufe0f]{1,14}$/u.test(text) && /[\p{Extended_Pictographic}\p{Regional_Indicator}\u20e3]/u.test(text);

/** The last emoji in what was typed or pasted, or nothing. */
export function emojiIn(text) {
  const parts = [...new Intl.Segmenter(undefined, { granularity: 'grapheme' }).segment(text)].map((each) => each.segment);
  return parts.findLast(isEmoji) ?? '';
}
