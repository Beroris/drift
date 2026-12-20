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
  expand: line('<path d="M9.5 2.75h3.75V6.5M13 3 9.25 6.75M6.5 13.25H2.75V9.5M3 13l3.75-3.75"/>'),
  history: line('<circle cx="8" cy="8" r="5.5"/><path d="M8 5v3.25l2 1.5"/>'),
  tab: line('<rect x="2.5" y="3.5" width="11" height="9" rx="2.25"/>'),
  pin: line('<path d="M6 2.75h4l-.5 4 2 2.25h-7l2-2.25-.5-4ZM8 9v4.25"/>'),
  check: line('<path d="m3.5 8.5 3 3 6-7"/>'),
  chevron: line('<path d="m6.5 4.5 3.5 3.5-3.5 3.5"/>'),
  copy: line('<rect x="5.5" y="5.5" width="8" height="8" rx="2"/><path d="M10.5 5.5v-1a2 2 0 0 0-2-2h-4a2 2 0 0 0-2 2v4a2 2 0 0 0 2 2h1"/>'),
  link: line('<path d="M6.9 9.1a2.6 2.6 0 0 0 3.7 0l2-2a2.6 2.6 0 0 0-3.7-3.7l-.8.8"/><path d="M9.1 6.9a2.6 2.6 0 0 0-3.7 0l-2 2a2.6 2.6 0 0 0 3.7 3.7l.8-.8"/>'),
  image: line('<rect x="2.5" y="3" width="11" height="10" rx="2.25"/><circle cx="6" cy="6.5" r="1"/><path d="m3 11.25 3.25-3 2.5 2.25 1.75-1.5 2.75 2.5"/>'),
  newtab: line('<rect x="2.5" y="3.5" width="11" height="9" rx="2.25"/><path d="M8 6v4M6 8h4"/>'),
  behind: line('<rect x="2.5" y="5.5" width="8.5" height="7.5" rx="2"/><path d="M5.5 5.5V5A2 2 0 0 1 7.5 3h4a2 2 0 0 1 2 2v3.5a2 2 0 0 1-2 2H11"/>'),
  grid: line('<rect x="2.75" y="2.75" width="4.25" height="4.25" rx="1.25"/><rect x="9" y="2.75" width="4.25" height="4.25" rx="1.25"/><rect x="2.75" y="9" width="4.25" height="4.25" rx="1.25"/><rect x="9" y="9" width="4.25" height="4.25" rx="1.25"/>'),
  sleep: line('<path d="M13 9.6A5.5 5.5 0 0 1 6.4 3a5.5 5.5 0 1 0 6.6 6.6Z"/>'),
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
  // A tab drawn in dashes: one that won't be remembered.
  private: line('<rect x="2.5" y="3.5" width="11" height="9" rx="2.25" stroke-dasharray="2.1 2.35"/>'),
  keys: line('<rect x="2" y="4" width="12" height="8" rx="2"/><path d="M4.75 6.75h.01M7 6.75h.01M9.25 6.75h.01M11.5 6.75h.01M5.5 9.5h5"/>'),
  min: hair('<path d="M0 5.5h10"/>'),
  max: hair('<rect x=".5" y=".5" width="9" height="9" rx="1.5"/>'),
  restore: hair('<rect x=".5" y="2.5" width="7" height="7" rx="1.5"/><path d="M2.5 2.5V2A1.5 1.5 0 0 1 4 .5h4A1.5 1.5 0 0 1 9.5 2v4A1.5 1.5 0 0 1 8 7.5h-.5"/>'),
  shut: hair('<path d="m.5.5 9 9M9.5.5l-9 9"/>'),
};
