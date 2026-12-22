// Settings on Linux: what WebKit can't do is left out, and what's named after Windows is named
// after what it is here. It runs before the page reads its own controls. Nothing here runs on
// another system.

import { linux } from '../shared/platform.js';
import { DEFAULTS, ask, el, on, settings, tell } from './page.js';

if (linux && document.body.classList.contains('settings')) {
  const find = (selector) => document.querySelector(selector);
  const row = (key) => find(`[data-key="${key}"]`)?.closest('.row');
  const live = (key) => find(`[data-live="${key}"]`).closest('.row');
  const hint = (key, words) => (row(key).querySelector('.hint').textContent = words);
  const gone = (...rows) => rows.forEach((each) => each?.remove());

  find('[data-key="theme"] [value="system"]').textContent = 'Match your desktop';
  for (const title of document.querySelectorAll('h3')) if (title.textContent === 'Windows') title.textContent = 'Links';
  find('#default').closest('.row').querySelector('.hint').textContent = 'Links from other apps open in the default browser.';
  find('#default').textContent = 'Use Drift';

  // Extensions, and the passwords and forms that go with Chromium.
  const link = find('#nav a[href="extensions.html"]');
  gone(link.previousElementSibling, link, row('smartScreen'), row('secureDns'), row('flags'), row('popOut'), row('mediaKeys'), row('restCovered'), row('sleep'));
  // The search looks in everything in `main`, and the page still asks for this one by its id.
  document.body.append(find('#extensions'));
  const forms = row('savePasswords').closest('.group');
  gone(forms.previousElementSibling, forms);
  for (const box of document.querySelectorAll('input[value="autofill"]')) gone(box.closest('.row'));
  const engine = find('[data-open]').closest('.group');
  gone(engine.previousElementSibling, engine);
  find('#spaces-own + .note').textContent = 'A workspace with its own sign-ins has its own cookies. It uses some more memory while its tabs are open.';
  find('[data-key="clearOnExit"]').closest('.row').querySelector('.hint').textContent = 'You pick what goes. Your tabs, pins and settings always stay.';
  find('#media .lede').textContent = 'Videos that start themselves, and where files go.';

  find('#sync-token-hint').textContent = 'Made on the server for this computer alone. Drift keeps it in your desktop\u2019s keyring, and never shows it again.';

  // News.
  const note = live('notify');
  note.querySelector('.name').textContent = 'A notification from your desktop';
  note.querySelector('.switch').ariaLabel = 'A notification from your desktop';
  const [name, why] = find('#notify-off').querySelectorAll('.name, .hint');
  name.textContent = 'Your desktop has notifications turned off';
  why.textContent = 'It won\u2019t show Drift\u2019s until they\u2019re turned on there, for everything and for Drift.';
  live('every').querySelector('.hint').textContent = 'Live folders only look in the workspace you\u2019re in. Nothing looks while Drift is out of sight, unless your desktop is to tell you.';

  // AI tools. Drift only lets them in through a socket nobody else can get at.
  const shut = el('div.hint', { id: 'ai-shut', hidden: true });
  shut.setAttribute('role', 'status');
  shut.style.color = 'var(--text)';
  row('aiTools').querySelector('.text').append(shut);
  on('ai', (message) => {
    shut.hidden = !message.shut;
    shut.textContent = message.shut ? `No tool can connect: ${message.shut}.` : '';
  });

  // Tracking and ads.
  hint('tracking', 'Keeps sites from following you with cookies from one to the next. Strict also blocks every cookie from other sites, which can break signing in.');
  // Basic and Balanced are one here. A computer it's synced with may have chosen Basic.
  settings().then((all) => all.tracking !== 'basic' && find('[data-key="tracking"] [value="basic"]').remove());
  hint('hideCookies', 'Uses the lists uBlock Origin has for them. Banners are hidden, not answered. If a site misbehaves, turn blocking off for it with the button in the address box.');
  DEFAULTS.blockAds = true;
  DEFAULTS.adSites = [];
  row('tracking').before(
    el('div.row', {}, el('div.text', {}, el('div.name', {}, 'Block ads and trackers'), el('div.hint', {}, 'Uses the EasyList, EasyPrivacy and uBlock Origin lists. The button in the address box turns it off for one site. Ads inside YouTube videos still play.')), el('button.switch', { 'data-key': 'blockAds', role: 'switch', 'aria-label': 'Block ads and trackers' })),
  );
  onePassword(row('tracking').closest('.group'));
}

/** Setting up 1Password: the account's name, and a button that asks the app to let Drift in. */
function onePassword(before) {
  DEFAULTS.onePassword = '';
  const name = el('input.field', { id: 'op-name', type: 'text', spellcheck: false, autocomplete: 'off', placeholder: 'Account name', ariaLabel: 'The name of your 1Password account' });
  const go = el('button.button', { type: 'submit' }, 'Connect');
  const off = el('button.button.quiet', { type: 'button', hidden: true }, 'Turn off');
  const hint = el('div.hint');
  const note = el('div.hint', { id: 'op-note', hidden: true });
  note.setAttribute('role', 'status');
  const whose = el('div.name', {}, 'Account name');
  const form = el('form.row', { id: 'op' }, el('div.text', {}, whose, note), name, go, off);
  before.after(el('h3', {}, 'Passwords'), el('div.group', {}, el('div.row', {}, el('div.text', {}, el('div.name', {}, 'Fill sign-ins from 1Password'), hint)), form));

  let kept = '';
  const say = (words) => {
    note.textContent = words;
    note.hidden = !words;
  };
  const show = () => {
    hint.textContent = kept
      ? 'Click in a sign-in box and press the key beside it, or press Ctrl+Shift+X. Drift asks 1Password each time, and keeps no passwords.'
      : 'You need the 1Password app, installed from 1Password\u2019s own site or its package, not the Snap or Flatpak. In the app, open Settings, Developer, and turn on \u201cIntegrate with other apps\u201d. Then type your account\u2019s name below, as it\u2019s shown at the top of the app\u2019s sidebar.';
    whose.textContent = kept ? `Connected to \u201c${kept}\u201d` : 'Account name';
    name.hidden = go.hidden = !!kept;
    off.hidden = !kept;
  };
  const SAID = {
    unset: 'Type your account\u2019s name first.',
    missing: 'The 1Password app isn\u2019t installed on this computer, or isn\u2019t one Drift can talk to.',
    closed: '1Password didn\u2019t answer. Open the app, and check that Settings, Developer, \u201cIntegrate with other apps\u201d is on.',
    busy: '1Password is already waiting for your answer.',
  };
  form.addEventListener('submit', async (event) => {
    event.preventDefault();
    const account = name.value.trim();
    go.disabled = true;
    say(account ? 'Waiting for 1Password. Approve Drift there if it asks.' : '');
    const came = await ask('pass.connect', { account });
    go.disabled = false;
    if (came?.state !== 'in') return say(SAID[came?.state] ?? `1Password said no.${came?.said ? ` ${came.said}` : ''}`);
    kept = account;
    tell('settings.set', { key: 'onePassword', value: account });
    say('');
    show();
  });
  off.addEventListener('click', () => {
    kept = '';
    tell('settings.set', { key: 'onePassword', value: '' });
    say('');
    show();
  });
  const read = (all) => {
    kept = all.onePassword ?? '';
    show();
  };
  show();
  settings().then(read);
  on('settings', (message) => message.key === 'onePassword' && read(message.settings));
}
