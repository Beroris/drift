// The interface's glyphs: 16px, one line weight, drawn for this app.

const line = (paths, size = 16) =>
  `<svg width="${size}" height="${size}" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths}</svg>`;
const hair = (paths) =>
  `<svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1" aria-hidden="true">${paths}</svg>`;

export const icons = {
  sidebar: line('<rect x="2" y="3" width="12" height="10" rx="2.5"/><path d="M6.25 3.2v9.6"/>'),
  back: line('<path d="M9.75 3.5 5.25 8l4.5 4.5"/>'),
  forward: line('<path d="M6.25 3.5 10.75 8l-4.5 4.5"/>'),
  reload: line('<path d="M13 8a5 5 0 1 1-1.47-3.54"/><path d="M13.1 2.6v2.9h-2.9"/>'),
  close: line('<path d="m4.25 4.25 7.5 7.5M11.75 4.25l-7.5 7.5"/>'),
  minus: line('<path d="M3.25 8h9.5"/>'),
  // One group's outline, bent round another's.
  brain: line('<rect x="2.5" y="2.75" width="4.75" height="4.25" rx="1.4"/><path d="M11.25 2.75h.75A1.5 1.5 0 0 1 13.5 4.25v7.5a1.5 1.5 0 0 1-1.5 1.5H4a1.5 1.5 0 0 1-1.5-1.5V11A1.25 1.25 0 0 1 3.75 9.75h4.75A1.25 1.25 0 0 0 9.75 8.5V4.25a1.5 1.5 0 0 1 1.5-1.5Z"/>'),
  plus: line('<path d="M8 3.25v9.5M3.25 8h9.5"/>'),
  lock: line('<rect x="3.5" y="7" width="9" height="6.5" rx="1.75"/><path d="M5.5 7V5.25a2.5 2.5 0 0 1 5 0V7"/>'),
  open: line('<rect x="3.5" y="7" width="9" height="6.5" rx="1.75"/><path d="M5.5 7V5.25a2.5 2.5 0 0 1 4.6-1.35"/>'),
  globe: line('<circle cx="8" cy="8" r="5.5"/><path d="M2.5 8h11M8 2.5c1.7 1.6 2.5 3.4 2.5 5.5s-.8 3.9-2.5 5.5c-1.7-1.6-2.5-3.4-2.5-5.5s.8-3.9 2.5-5.5Z"/>'),
  search: line('<circle cx="7" cy="7" r="4.25"/><path d="m10.25 10.25 3.25 3.25"/>'),
  sound: line('<path d="M2.5 6.25v3.5h2.25L8 12.5v-9L4.75 6.25H2.5Z"/><path d="M10.5 6a3 3 0 0 1 0 4"/><path d="M12.25 4.25a5.5 5.5 0 0 1 0 7.5"/>', 14),
  muted: line('<path d="M2.5 6.25v3.5h2.25L8 12.5v-9L4.75 6.25H2.5Z"/><path d="m10.75 6.25 3 3.5M13.75 6.25l-3 3.5"/>', 14),
  more: line('<path d="M3.5 8h.01M8 8h.01M12.5 8h.01" stroke-width="2"/>'),
  shield: line('<path d="M8 2 3 4v3.75c0 3 2 5.25 5 6.25 3-1 5-3.25 5-6.25V4L8 2Z"/>'),
  puzzle: line('<path d="M6.5 3.5a1.5 1.5 0 0 1 3 0V4.5h2a1 1 0 0 1 1 1v2h-1a1.5 1.5 0 0 0 0 3h1v2a1 1 0 0 1-1 1h-2v-1a1.5 1.5 0 0 0-3 0v1h-2a1 1 0 0 1-1-1v-2h1a1.5 1.5 0 0 0 0-3h-1v-2a1 1 0 0 1 1-1h2V3.5Z"/>'),
  // The address box's button: the short list its panel holds.
  rows: line('<path d="M7 5.5h5.75M7 10.5h5.75"/><path d="M3.6 5.5h.01M3.6 10.5h.01" stroke-width="2"/>'),
  download: line('<path d="M8 2.5v8M4.75 7.5 8 10.75l3.25-3.25M3 13.5h10"/>'),
  settings: line('<path d="M2.5 5h5M11.5 5h2M2.5 11h2M8.5 11h5"/><circle cx="9.5" cy="5" r="1.75"/><circle cx="6.5" cy="11" r="1.75"/>'),
  split: line('<rect x="2" y="3" width="12" height="10" rx="2.5"/><path d="M8 3.2v9.6"/>'),
  stacked: line('<rect x="2" y="3" width="12" height="10" rx="2.5"/><path d="M2.2 8h11.6"/>'),
  quarters: line('<rect x="2" y="3" width="12" height="10" rx="2.5"/><path d="M8 3.2v9.6M2.2 8h11.6"/>'),
  expand: line('<path d="M9.5 2.75h3.75V6.5M13 3 9.25 6.75M6.5 13.25H2.75V9.5M3 13l3.75-3.75"/>'),
  history: line('<circle cx="8" cy="8" r="5.5"/><path d="M8 5v3.25l2 1.5"/>'),
  tab: line('<rect x="2.5" y="3.5" width="11" height="9" rx="2.25"/>'),
  pin: line('<path d="M6 2.75h4l-.5 4 2 2.25h-7l2-2.25-.5-4ZM8 9v4.25"/>'),
  // Back to the start: a pinned tab's own address.
  home: line('<path d="M13.25 8h-7M9.25 4.75 6 8l3.25 3.25M2.75 4v8"/>'),
  // A folder. Its front is let down when it's open: see `.folder-front` in the stylesheet.
  folder: line('<path d="M2.5 11.5v-7C2.5 3.7 3.2 3 4 3h2.2l1.6 1.75H12c.8 0 1.5.7 1.5 1.5v1.5"/><path class="folder-front" d="M2.5 7.25 L13.5 7.25 L13.5 11.5 C13.5 12.3 12.8 13 12 13 L4 13 C3.2 13 2.5 12.3 2.5 11.5 Z"/>'),
  unpack: line('<path d="M2.5 9.5v2A1.5 1.5 0 0 0 4 13h8a1.5 1.5 0 0 0 1.5-1.5v-2"/><path d="M8 10V3M5.25 5.5 8 2.75l2.75 2.75"/>'),
  markdown: line('<path d="M2 11.25v-6.5L4.75 8 7.5 4.75v6.5M11.75 4.75v6.25M9.75 9.1l2 2.15 2-2.15"/>'),
  rename: line('<path d="M6.5 3h3M8 3v10M6.5 13h3M5.25 5.5H3.5A1.25 1.25 0 0 0 2.25 6.75v2.5A1.25 1.25 0 0 0 3.5 10.5h1.75M10.75 5.5h1.75a1.25 1.25 0 0 1 1.25 1.25v2.5a1.25 1.25 0 0 1-1.25 1.25h-1.75"/>'),
  smile: line('<circle cx="8" cy="8" r="5.5"/><path d="M5.75 9.5c.5.8 1.3 1.25 2.25 1.25s1.75-.45 2.25-1.25M6.25 6.5h.01M9.75 6.5h.01"/>'),
  check: line('<path d="m3.5 8.5 3 3 6-7"/>'),
  chevron: line('<path d="m6.5 4.5 3.5 3.5-3.5 3.5"/>'),
  copy: line('<rect x="5.5" y="5.5" width="8" height="8" rx="2"/><path d="M10.5 5.5v-1a2 2 0 0 0-2-2h-4a2 2 0 0 0-2 2v4a2 2 0 0 0 2 2h1"/>'),
  // A pointer that clicks: a page to be used where it is.
  use: line('<path d="M6.75 6.75 13.5 9.2l-2.95 1.35L9.2 13.5z"/><path d="M6.25 2.25v1.5M2.25 6.25h1.5M3.4 3.4l1.1 1.1M9.1 3.4 8.4 4.1M3.4 9.1l.7-.7"/>'),
  // A pointer: an AI tool has a tab.
  agent: line('<path d="M4.5 3.25 12 7.1l-3.3 1.05-1.55 3.6z"/>'),
  link: line('<path d="M6.9 9.1a2.6 2.6 0 0 0 3.7 0l2-2a2.6 2.6 0 0 0-3.7-3.7l-.8.8"/><path d="M9.1 6.9a2.6 2.6 0 0 0-3.7 0l-2 2a2.6 2.6 0 0 0 3.7 3.7l.8-.8"/>'),
  image: line('<rect x="2.5" y="3" width="11" height="10" rx="2.25"/><circle cx="6" cy="6.5" r="1"/><path d="m3 11.25 3.25-3 2.5 2.25 1.75-1.5 2.75 2.5"/>'),
  newtab: line('<rect x="2.5" y="3.5" width="11" height="9" rx="2.25"/><path d="M8 6v4M6 8h4"/>'),
  behind: line('<rect x="2.5" y="5.5" width="8.5" height="7.5" rx="2"/><path d="M5.5 5.5V5A2 2 0 0 1 7.5 3h4a2 2 0 0 1 2 2v3.5a2 2 0 0 1-2 2H11"/>'),
  grid: line('<rect x="2.75" y="2.75" width="4.25" height="4.25" rx="1.25"/><rect x="9" y="2.75" width="4.25" height="4.25" rx="1.25"/><rect x="2.75" y="9" width="4.25" height="4.25" rx="1.25"/><rect x="9" y="9" width="4.25" height="4.25" rx="1.25"/>'),
  sleep: line('<path d="M13 9.6A5.5 5.5 0 0 1 6.4 3a5.5 5.5 0 1 0 6.6 6.6Z"/>'),
  sun: line('<circle cx="8" cy="8" r="2.6"/><path d="M8 1.9v1.35M8 12.75v1.35M1.9 8h1.35M12.75 8h1.35M3.69 3.69l.95.95M11.36 11.36l.95.95M3.69 12.31l.95-.95M11.36 4.64l.95-.95"/>'),
  code: line('<path d="m5.25 5-3 3 3 3M10.75 5l3 3-3 3M9.1 3.5 6.9 12.5"/>'),
  inspect: line('<path d="M13 7V4.5A1.5 1.5 0 0 0 11.5 3h-7A1.5 1.5 0 0 0 3 4.5v7A1.5 1.5 0 0 0 4.5 13H7"/><path d="m8.5 8.5 1.9 5 .9-2.1 2.1-.9-4.9-2Z"/>'),
  print: line('<path d="M4.5 6V2.75h7V6"/><rect x="2.5" y="6" width="11" height="5" rx="1.5"/><path d="M4.5 9.5h7v3.75h-7z"/>'),
  paste: line('<rect x="3.5" y="3.5" width="9" height="10" rx="2"/><path d="M6 3.5v-.25a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1v.25"/>'),
  cut: line('<circle cx="4.75" cy="11.25" r="1.75"/><circle cx="11.25" cy="11.25" r="1.75"/><path d="M6 10 12 2.75M10 10 4 2.75"/>'),
  undo: line('<path d="M5.5 3.5 2.75 6.25 5.5 9"/><path d="M3 6.25h6.5a3.25 3.25 0 0 1 0 6.5H7"/>'),
  redo: line('<path d="m10.5 3.5 2.75 2.75L10.5 9"/><path d="M13 6.25H6.5a3.25 3.25 0 0 0 0 6.5H9"/>'),
  text: line('<path d="M3 4.5h10M3 8h10M3 11.5h6"/>'),
  move: line('<path d="M8.5 3h-4A1.5 1.5 0 0 0 3 4.5v7A1.5 1.5 0 0 0 4.5 13h7a1.5 1.5 0 0 0 1.5-1.5V8"/><path d="M9.75 2.75h3.5v3.5M13 3 8 8"/>'),
  trash: line('<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.5 7.75a1.25 1.25 0 0 0 1.25 1.25h3.5a1.25 1.25 0 0 0 1.25-1.25l.5-7.75"/>'),
  // Doing things to the page: two kinds of writing, a part taken out, a swatch, a frame.
  translate: line('<path d="M2.25 4h6.5M5.5 2.5V4M7.4 4c-.5 2.6-2.3 4.6-4.9 5.6M3.7 6c.8 1.6 2 2.7 3.6 3.4"/><path d="m8 13.5 2.9-6.75 2.9 6.75M9 11.25h3.8"/>'),
  zap: line('<rect x="2.5" y="3" width="11" height="10" rx="2.25" stroke-dasharray="2.4 2"/><path d="M5.75 8h4.5"/>'),
  restyle: line('<rect x="2.5" y="3" width="11" height="10" rx="2.25"/><path d="M2.7 9.25h10.6M8 9.25V13"/>'),
  shot: line('<path d="M5.5 2.75h-1a1.75 1.75 0 0 0-1.75 1.75v1M10.5 2.75h1a1.75 1.75 0 0 1 1.75 1.75v1M2.75 10.5v1a1.75 1.75 0 0 0 1.75 1.75h1M13.25 10.5v1a1.75 1.75 0 0 1-1.75 1.75h-1"/><circle cx="8" cy="8" r="2"/>'),
  // A tab drawn in dashes: one that won't be remembered.
  private: line('<rect x="2.5" y="3.5" width="11" height="9" rx="2.25" stroke-dasharray="2.1 2.35"/>'),
  key: line('<circle cx="5.25" cy="10.75" r="2.75"/><path d="m7.25 8.75 5.5-5.5M10.5 5.5l2 2"/>'),
  keys: line('<rect x="2" y="4" width="12" height="8" rx="2"/><path d="M4.75 6.75h.01M7 6.75h.01M9.25 6.75h.01M11.5 6.75h.01M5.5 9.5h5"/>'),
  // Live previews and live folders: mail, pull requests, issues, feeds, calendars.
  mail: line('<rect x="2" y="3.5" width="12" height="9" rx="2"/><path d="m2.75 5.25 4.1 3.1a1.9 1.9 0 0 0 2.3 0l4.1-3.1"/>'),
  pull: line('<circle cx="4.25" cy="3.75" r="1.5"/><circle cx="4.25" cy="12.25" r="1.5"/><circle cx="11.75" cy="12.25" r="1.5"/><path d="M4.25 5.25v5.5M11.75 10.75V6.5a2 2 0 0 0-2-2H8.25M9.75 2.75 8 4.5l1.75 1.75"/>'),
  draft: line('<circle cx="4.25" cy="3.75" r="1.5"/><circle cx="4.25" cy="12.25" r="1.5"/><circle cx="11.75" cy="12.25" r="1.5"/><path d="M4.25 5.25v5.5M11.75 3.75v.01M11.75 7.25v.01"/>'),
  merged: line('<circle cx="4.25" cy="3.75" r="1.5"/><circle cx="4.25" cy="12.25" r="1.5"/><circle cx="11.75" cy="8" r="1.5"/><path d="M4.25 5.25v5.5M4.25 5.25A2.75 2.75 0 0 0 7 8h3.25"/>'),
  issue: line('<circle cx="8" cy="8" r="5.5"/><path d="M8 8h.01" stroke-width="2.6"/>'),
  feed: line('<path d="M3.5 7.5a5 5 0 0 1 5 5M3.5 3.5a9 9 0 0 1 9 9"/><path d="M4 12h.01" stroke-width="2.4"/>'),
  calendar: line('<rect x="2.5" y="3.25" width="11" height="10.25" rx="2.25"/><path d="M2.75 6.5h10.5M5.5 2v2.25M10.5 2v2.25"/>'),
  live: line('<path d="M2.5 5.5v-1a1.5 1.5 0 0 1 1.5-1.5h2.1c.4 0 .8.16 1.06.44L8.25 4.5H12A1.5 1.5 0 0 1 13.5 6v5.5A1.5 1.5 0 0 1 12 13H4a1.5 1.5 0 0 1-1.5-1.5v-1"/><path d="M2.5 8h2l1.25-1.5L7.5 9.75 8.75 8h1.75"/>'),
  up: line('<path d="M8 12.5v-9M4.5 7 8 3.5 11.5 7"/>'),
  down: line('<path d="M8 3.5v9M4.5 9 8 12.5 11.5 9"/>'),
  pause: line('<path d="M6 4.75v6.5M10 4.75v6.5" stroke-width="2.2"/>'),
  play: line('<path d="M5.75 4.25v7.5L11.75 8Z" fill="currentColor"/>'),
  next: line('<path d="M4.25 4.75v6.5L9.5 8Z" fill="currentColor"/><path d="M11.75 4.75v6.5"/>'),
  prev: line('<path d="M11.75 4.75v6.5L6.5 8Z" fill="currentColor"/><path d="M4.25 4.75v6.5"/>'),
  // A video let out into a small window of its own.
  pip: line('<path d="M13.5 6.25V5.5a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v5a2 2 0 0 0 2 2H6"/><rect x="8.5" y="8.75" width="5.25" height="3.75" rx="1.1" fill="currentColor"/>'),
  file: line('<path d="M9 2.5H5.75A1.75 1.75 0 0 0 4 4.25v7.5a1.75 1.75 0 0 0 1.75 1.75h4.5A1.75 1.75 0 0 0 12 11.75V5.5l-3-3Z"/><path d="M9 2.75V5.5h2.75"/>'),
  // What has drifted by, settling one on another.
  library: line('<path d="M6 3.5h4M4.5 6.5h7"/><path d="M2.75 9.5v1a2.5 2.5 0 0 0 2.5 2.5h5.5a2.5 2.5 0 0 0 2.5-2.5v-1"/>'),
  // One of the library's lines, falling. Small in its box: a ring goes round it.
  arriving: line('<path d="M8 3.6v1.9"/><path d="M4.6 7.6 8 11.3l3.4-3.7"/>'),
  min: hair('<path d="M0 5.5h10"/>'),
  max: hair('<rect x=".5" y=".5" width="9" height="9" rx="1.5"/>'),
  restore: hair('<rect x=".5" y="2.5" width="7" height="7" rx="1.5"/><path d="M2.5 2.5V2A1.5 1.5 0 0 1 4 .5h4A1.5 1.5 0 0 1 9.5 2v4A1.5 1.5 0 0 1 8 7.5h-.5"/>'),
  shut: hair('<path d="m.5.5 9 9M9.5.5l-9 9"/>'),
};
