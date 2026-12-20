// Drift's own pages on a Mac: what they say about Windows says the Mac, shortcuts read the Mac
// way, and settings that WebKit has no way to honour are hidden rather than left doing nothing.
// On Windows this does nothing.

import { mac, shortcut, keys } from '../shared/platform.js';

/** What a Mac says in place of Windows' words, by the text as the page has it. */
const WORDS = [
  ['Match Windows', 'Match system'],
  ['Opens Windows\u2019 settings, where Drift can be chosen for links.', 'Asks macOS to make Drift the browser that opens links. macOS asks you to confirm.'],
  ["Opens Windows' settings, where Drift can be chosen for links.", 'Asks macOS to make Drift the browser that opens links. macOS asks you to confirm.'],
  ['What sites can learn, and what Drift keeps on this PC.', 'What sites can learn, and what Drift keeps on this Mac.'],
  ['Microsoft Defender SmartScreen', 'Fraudulent website warning'],
  ["Checks sites and downloads against Microsoft's list of harmful ones. Addresses you visit are sent to Microsoft to do it.", 'Warns before a site on Safe Browsing\u2019s list of harmful ones opens, as Safari does. Only a short, scrambled part of each address leaves this Mac.'],
  ['Minimised, or wholly behind other windows, Drift stops drawing its pages. Sound keeps playing.', 'Minimized, or wholly behind other windows, Drift stops drawing its pages. Sound keeps playing.'],
  ['The keyboard\u2019s media keys, videos that start themselves, and where files go.', 'Videos that start themselves, and where files go.'],
  ["The keyboard's media keys, videos that start themselves, and where files go.", 'Videos that start themselves, and where files go.'],
  ['With two fingers on a touchpad, or one on a touch screen.', 'With two fingers on the trackpad.'],
  ['Extensions made for Chrome and Edge work in Drift. Drift checks for new versions once a day and puts them in place the next time it starts.', 'Drift runs extensions made for Chrome through WebKit, which has most of what they use but not all of it. Some, among them 1Password and Bitwarden, don\u2019t run yet; their Mac apps fill passwords in Safari. Drift checks for new versions once a day and puts them in place the next time it starts.'],
  ['Ctrl+Tab goes through tabs', 'Control-Tab goes through tabs'],
  ['By most recent, one press flips back to the tab you were on last. Hold Ctrl and keep pressing Tab to reach older ones.', 'By most recent, one press flips back to the tab you were on last. Hold Control and keep pressing Tab to reach older ones.'],
];

/** Extensions whose Chrome versions WebKit can't run: tried, and their background stops as it
 *  starts (1Password needs chrome.notifications; Bitwarden doesn't know the browser it's in). */
const NOT_ON_MAC = ['1Password', 'Bitwarden'];

/** Settings WebKit can't honour on a Mac, by the setting each row changes. */
const HIDDEN = ['tracking', 'secureDns', 'savePasswords', 'autofill', 'mediaKeys', 'gpu', 'flags'];

/** Rows of the shortcuts list that don't apply on a Mac. */
const NOT_HERE = ['The same, with Alt'];

if (mac) start();

function start() {
  const words = new Map(WORDS);
  const fix = (root) => {
    if (!(root instanceof Element)) return;
    // Wording.
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const node = walker.currentNode;
      const text = node.data.trim();
      if (words.has(text)) node.data = node.data.replace(text, words.get(text));
      else if (text === 'Windows' && node.parentElement?.matches('h3')) node.data = 'macOS';
      else if (text === 'Open settings' && node.parentElement?.closest('section#general')) node.data = 'Make default';
      else if (/Chromium, through Microsoft Edge WebView2/.test(text)) {
        const safari = text.match(/Safari ([\d.]+)/)?.[1];
        node.data = `Drift shows pages with WebKit, the engine in Safari${safari ? ` ${safari}` : ''}.`;
      }
    }
    // Settings with no counterpart in WebKit: their rows go.
    for (const key of HIDDEN) {
      for (const control of root.querySelectorAll(`[data-key="${key}"]`)) control.closest('.row')?.setAttribute('hidden', '');
    }
    for (const box of root.querySelectorAll('#clear input[value="autofill"]')) box.closest('.row')?.setAttribute('hidden', '');
    // The engine's own pages are Chromium's.
    for (const button of root.querySelectorAll('[data-open^="edge://"]')) button.closest('.row')?.setAttribute('hidden', '');
    // Shortcuts.
    for (const kbd of root.querySelectorAll('kbd')) {
      const text = kbd.textContent;
      const mac = shortcut(text);
      if (mac !== text) kbd.textContent = mac;
    }
    for (const row of root.querySelectorAll('.keys-list .row')) {
      const name = row.querySelector('.name')?.textContent ?? '';
      if (NOT_HERE.includes(name)) row.hidden = true;
    }
    // A heading over a group whose every row went goes with it.
    for (const group of document.querySelectorAll('.group')) {
      const rows = group.querySelectorAll(':scope > .row');
      if (!rows.length || ![...rows].every((row) => row.hidden)) continue;
      group.hidden = true;
      if (group.previousElementSibling?.matches('h3')) group.previousElementSibling.hidden = true;
    }
    // Extensions worth adding that can't run here aren't offered.
    const more = document.getElementById('more');
    if (more) {
      for (const row of more.querySelectorAll('.row')) {
        if (NOT_ON_MAC.includes(row.querySelector('.name')?.textContent)) row.hidden = true;
      }
      const head = document.getElementById('more-head');
      if (head && ![...more.querySelectorAll('.row')].some((row) => !row.hidden)) head.hidden = more.hidden = true;
    }
    for (const element of root.querySelectorAll('[title]')) {
      const title = element.getAttribute('title');
      if (keys(title) !== title) element.setAttribute('title', keys(title));
    }
  };
  const run = () => fix(document.body);
  run();
  // The pages draw some of themselves once the host has answered.
  new MutationObserver((changes) => {
    for (const change of changes) {
      if (change.type === 'characterData') fix(change.target.parentElement);
      else for (const node of change.addedNodes) fix(node.nodeType === 3 ? node.parentElement : node);
    }
  }).observe(document.body, { subtree: true, childList: true, characterData: true });
}
