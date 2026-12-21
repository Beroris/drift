// Drift's own pages on a Mac: what they say about Windows says the Mac, shortcuts read the Mac
// way, and settings that WebKit has no way to honour are hidden rather than left doing nothing.
// On Windows this does nothing.

import { mac, keys } from '../shared/platform.js';
import { say, sayAll } from '../shared/macwords.js';

/** Extensions whose Chrome versions WebKit can't run: tried, and their background stops as it
 *  starts (1Password needs chrome.notifications; Bitwarden doesn't know the browser it's in). */
const NOT_ON_MAC = ['1Password', 'Bitwarden'];

/** Settings WebKit can't honour on a Mac, by the setting each row changes. */
const HIDDEN = ['tracking', 'secureDns', 'savePasswords', 'autofill', 'mediaKeys', 'gpu', 'flags'];

/** Rows of the shortcuts list that don't apply on a Mac. */
const NOT_HERE = ['The same, with Alt'];

if (mac) start();

function start() {
  const fix = (root) => {
    if (!(root instanceof Element)) return;
    sayAll(root, '.theirs');
    // What a screen reader says of a switch, too.
    for (const each of root.querySelectorAll('[aria-label]')) {
      const label = each.getAttribute('aria-label');
      if (say(label) !== label) each.setAttribute('aria-label', say(label));
    }
    // Settings with no counterpart in WebKit: their rows go.
    for (const key of HIDDEN) {
      for (const control of root.querySelectorAll(`[data-key="${key}"]`)) control.closest('.row')?.setAttribute('hidden', '');
    }
    for (const box of root.querySelectorAll('#clear input[value="autofill"]')) box.closest('.row')?.setAttribute('hidden', '');
    // Outlook can't be read on a Mac yet: see SOURCES.outlook in chrome/mac.js.
    for (const control of root.querySelectorAll('[data-live="outlook"]')) control.closest('.row')?.setAttribute('hidden', '');
    // The engine's own pages are Chromium's.
    for (const button of root.querySelectorAll('[data-open^="edge://"]')) button.closest('.row')?.setAttribute('hidden', '');
    // Shortcuts, wherever the list of them names one.
    for (const each of [root, ...root.querySelectorAll('kbd, button.key, #keys .hint, #keys .asking *')]) {
      if (each.childElementCount || (each === root && !each.matches('kbd, button.key'))) continue;
      const text = each.textContent;
      const mac = keys(text);
      if (mac !== text) each.textContent = mac;
    }
    // Two of Windows' keys can be one here.
    for (const list of document.querySelectorAll('#keys .keys')) {
      const shown = new Set();
      for (const key of list.querySelectorAll('button.key')) {
        if (key.classList.contains('clashing')) continue;
        key.hidden = shown.has(key.textContent);
        shown.add(key.textContent);
      }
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
