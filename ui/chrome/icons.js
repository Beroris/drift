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
  download: line('<path d="M8 2.5v8M4.75 7.5 8 10.75l3.25-3.25M3 13.5h10"/>'),
  settings: line('<path d="M2.5 5h5M11.5 5h2M2.5 11h2M8.5 11h5"/><circle cx="9.5" cy="5" r="1.75"/><circle cx="6.5" cy="11" r="1.75"/>'),
  split: line('<rect x="2" y="3" width="12" height="10" rx="2.5"/><path d="M8 3.2v9.6"/>'),
  expand: line('<path d="M9.5 2.75h3.75V6.5M13 3 9.25 6.75M6.5 13.25H2.75V9.5M3 13l3.75-3.75"/>'),
  history: line('<circle cx="8" cy="8" r="5.5"/><path d="M8 5v3.25l2 1.5"/>'),
  tab: line('<rect x="2.5" y="3.5" width="11" height="9" rx="2.25"/>'),
  pin: line('<path d="M6 2.75h4l-.5 4 2 2.25h-7l2-2.25-.5-4ZM8 9v4.25"/>'),
  min: hair('<path d="M0 5.5h10"/>'),
  max: hair('<rect x=".5" y=".5" width="9" height="9" rx="1.5"/>'),
  restore: hair('<rect x=".5" y="2.5" width="7" height="7" rx="1.5"/><path d="M2.5 2.5V2A1.5 1.5 0 0 1 4 .5h4A1.5 1.5 0 0 1 9.5 2v4A1.5 1.5 0 0 1 8 7.5h-.5"/>'),
  shut: hair('<path d="m.5.5 9 9M9.5.5l-9 9"/>'),
};
