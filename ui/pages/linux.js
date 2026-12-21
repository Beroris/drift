// Settings on Linux: what WebKit can't do is left out, and what's named after Windows is named
// after what it is here. It runs before the page reads its own controls. Nothing here runs on
// another system.

import { linux } from '../shared/platform.js';
import { DEFAULTS, el } from './page.js';

if (linux && document.body.classList.contains('settings')) {
  const find = (selector) => document.querySelector(selector);
  const row = (key) => find(`[data-key="${key}"]`)?.closest('.row');
  const hint = (key, words) => (row(key).querySelector('.hint').textContent = words);
  const gone = (...rows) => rows.forEach((each) => each?.remove());

  find('[data-key="theme"] [value="system"]').textContent = 'Match your desktop';
  for (const title of document.querySelectorAll('h3')) if (title.textContent === 'Windows') title.textContent = 'Links';
  find('#default').closest('.row').querySelector('.hint').textContent = 'Links from other apps open in the default browser.';
  find('#default').textContent = 'Use Drift';

  // Extensions, and the passwords and forms that go with Chromium.
  const link = find('#nav a[href="extensions.html"]');
  gone(link.previousElementSibling, link, row('smartScreen'), row('secureDns'), row('flags'), row('popOut'), row('mediaKeys'), row('restCovered'));
  const forms = row('savePasswords').closest('.group');
  gone(forms.previousElementSibling, forms);
  for (const box of document.querySelectorAll('input[value="autofill"]')) gone(box.closest('.row'));
  const engine = find('[data-open]').closest('.group');
  gone(engine.previousElementSibling, engine);
  find('#spaces-own + .note').textContent = 'A workspace with its own sign-ins has its own cookies. It uses some more memory while its tabs are open.';
  find('[data-key="clearOnExit"]').closest('.row').querySelector('.hint').textContent = 'You pick what goes. Your tabs, pins and settings always stay.';
  find('#media .lede').textContent = 'Videos that start themselves, and where files go.';

  // Tracking and ads.
  hint('tracking', 'Keeps sites from following you with cookies from one to the next. Strict also blocks every cookie from other sites, which can break signing in.');
  find('[data-key="tracking"] [value="basic"]').remove();
  DEFAULTS.blockAds = true;
  DEFAULTS.adSites = [];
  row('tracking').before(
    el('div.row', {}, el('div.text', {}, el('div.name', {}, 'Block ads and trackers'), el('div.hint', {}, 'Uses the EasyList, EasyPrivacy and uBlock Origin lists. The button in the address box turns it off for one site. Ads inside YouTube videos still play.')), el('button.switch', { 'data-key': 'blockAds', role: 'switch', 'aria-label': 'Block ads and trackers' })),
  );
}
