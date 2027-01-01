// What a Mac says in place of Windows' words, by the text as it's written in the interface and in
// Drift's own pages. Whole texts only, so a tab or a page called the same is left as it is.

import { keys } from './platform.js';

const WORDS = new Map([
  // Settings.
  ['Match Windows', 'Match macOS'],
  ['Windows', 'macOS'],
  ['Open settings', 'Make default'],
  ["Opens Windows' settings, where Drift can be chosen for links.", 'Asks macOS to make Drift the browser that opens links. macOS asks you to confirm.'],
  ['Minimised, or wholly behind other windows, Drift stops drawing its pages. Sound keeps playing.', 'Minimized, or wholly behind other windows, Drift stops drawing its pages. Sound keeps playing.'],
  ['Ctrl+Tab goes through tabs', 'Control+Tab goes through tabs'],
  ['By most recent, one press flips back to the tab you were on last. Hold Ctrl and keep pressing Tab to reach older ones.', 'By most recent, one press flips back to the tab you were on last. Hold Control and keep pressing Tab to reach older ones.'],
  ['Alt and click', 'Option and click'],
  ['Ctrl and click', 'Command and click'],
  ['Ctrl, Alt and click', 'Command, Option and click'],
  ['Locked, a workspace hides its tabs, its pages and where they\u2019ve been. It keeps others at this PC out of them. It doesn\u2019t encrypt the files Drift keeps.', 'Locked, a workspace hides its tabs, its pages and where they\u2019ve been. It keeps others at this Mac out of them. It doesn\u2019t encrypt the files Drift keeps.'],
  ['Paste its private iCal address. In Google Calendar it\u2019s in Settings, under the calendar\u2019s name, as \u201cSecret address in iCal format\u201d. Anyone with the address can read the calendar, so Drift keeps it on this PC.', 'Paste its private iCal address. In Google Calendar it\u2019s in Settings, under the calendar\u2019s name, as \u201cSecret address in iCal format\u201d. Anyone with the address can read the calendar, so Drift keeps it on this Mac.'],
  ['What sites can learn, and what Drift keeps on this PC.', 'What sites can learn, and what Drift keeps on this Mac.'],
  ['Microsoft Defender SmartScreen', 'Fraudulent website warning'],
  ["Warns you about scam sites and harmful downloads. Off, Drift sends nothing to check them. On, Microsoft is sent the addresses of sites you visit and details of files you download.", 'Warns you about scam sites, as Safari does. Off, nothing is sent for it. On, macOS may send a short code worked out from an address, not the address itself, to Google, or to Tencent if your Mac is set to China or Hong Kong.'],
  ["Pages are translated on this PC, by Mozilla's translator. What's on them is never sent anywhere. Only the languages themselves are downloaded, from Mozilla.", "Pages are translated on this Mac, by Mozilla's translator. What's on them is never sent anywhere. Only the languages themselves are downloaded, from Mozilla."],
  ['Languages on this PC', 'Languages on this Mac'],
  ["The keyboard's media keys, videos that start themselves, and where files go.", 'Videos that start themselves, and where files go.'],
  ['With two fingers on a touchpad, or one on a touch screen.', 'With two fingers on the trackpad.'],
  ['This copy wasn\u2019t installed, so it doesn\u2019t update itself.', 'This copy can\u2019t update itself. Drag Drift to your Applications folder and open it there, and it will.'],
  ['Drift looks once a day, fetches a new version quietly, and puts it in when you close it.', 'Drift looks once a day, fetches a new version quietly, and puts it in when you quit Drift.'],
  ['Put in when Drift closes', 'Put in when Drift quits'],
  ['Hold Ctrl or Alt with it, or use a function key.', 'Hold Command with it, or Control and Option, or use a function key.'],
  ['Press any digit from 1 to 9 with Ctrl or Alt: it stands for them all.', 'Press any digit from 1 to 9 with Command or Control: it stands for them all.'],
  // Sync.
  ['Off. Settings stay on this PC.', 'Off. Settings stay on this Mac.'],
  ['Made on the server for this PC alone. Drift keeps it encrypted for your Windows account, and never shows it again.', 'Made on the server for this Mac alone. Drift keeps it in your keychain, and never shows it again.'],
  ['Forgets the token. Your settings stay as they are on this PC.', 'Forgets the token. Your settings stay as they are on this Mac.'],
  ['Synced: how Drift looks, tabs, Split view and Glance, search, privacy, media and shortcuts. Kept on this PC: the download folder, graphics, extra switches, updates, the workspace lock, Live sources and which sites open in which workspace. Joining, a device takes what the server already has.', 'Synced: how Drift looks, tabs, Split view and Glance, search, privacy, media and shortcuts. Kept on this Mac: the download folder, updates, the workspace lock, Live sources and which sites open in which workspace. Joining, a device takes what the server already has.'],
  ['The server refused this device\u2019s token. Make a new one for this PC on the server, and enter it below.', 'The server refused this device\u2019s token. Make a new one for this Mac on the server, and enter it below.'],
  ['The token couldn\u2019t be saved on this PC.', 'The token couldn\u2019t be saved in your keychain.'],
  // AI tools.
  ['Lets AI tools on this PC, such as coding assistants, open tabs of their own in Drift, read pages, take pictures of them and try out styles. A tool asks you before it can use one of your tabs.', 'Lets AI tools on this Mac, such as coding assistants, open tabs of their own in Drift, read pages, take pictures of them and try out styles. A tool asks you before it can use one of your tabs.'],
  ['Run this once in a terminal.', 'Run this once in Terminal.'],
  // A page that couldn't be opened.
  ['Its certificate has run out, or isn\u2019t in force yet. If this PC\u2019s clock is wrong, that would do it too.', 'Its certificate has run out, or isn\u2019t in force yet. If this Mac\u2019s clock is wrong, that would do it too.'],
  ['Windows is set to reach the internet through a proxy, and it can\u2019t be reached.', 'macOS is set to reach the internet through a proxy, and it can\u2019t be reached.'],
  // Locked workspaces.
  ['Windows Hello', 'Touch ID or password'],
  ['Your face, your fingerprint or your Windows PIN', 'Your fingerprint, or your Mac\u2019s password'],
  ['Windows Hello didn\u2019t confirm it was you', 'macOS didn\u2019t confirm it was you'],
  ['Windows Hello isn\u2019t set up on this PC', 'This Mac has no password to ask for'],
  ['Windows Hello unlocks them now', 'Touch ID or your password unlocks them now'],
  ['It keeps others at this PC out of your tabs. It doesn\u2019t encrypt the files Drift keeps.', 'It keeps others at this Mac out of your tabs. It doesn\u2019t encrypt the files Drift keeps.'],
  ['After this long without the mouse or keyboard. It also locks when Windows does, when the PC sleeps and when Drift closes.', 'After this long without the mouse or keyboard. It also locks when the screen does, when the Mac sleeps and when Drift closes.'],
  // Translating.
  ['Translated on this PC', 'Translated on this Mac'],
  ['Pages are translated on this PC and never sent anywhere. Each language is fetched once, from Mozilla.', 'Pages are translated on this Mac and never sent anywhere. Each language is fetched once, from Mozilla.'],
  // The welcome.
  ['Ctrl+Tab goes', 'Control+Tab goes'],
  ['It\u2019s this PC\u2019s default browser.', 'It\u2019s this Mac\u2019s default browser.'],
  ['Windows asks you to choose this yourself. In its settings, press Set default at the top of Drift\u2019s page, then come back.', 'macOS asks you to confirm it.'],
  ['Open Windows settings', 'Make default'],
  ['No other browser that Drift can read was found on this PC.', 'No other browser that Drift can read was found on this Mac.'],
  // News.
  ['A Windows notification', 'A Mac notification'],
  ['Notifications are off in Windows', 'Notifications are off in macOS'],
  ['Windows won\u2019t show Drift\u2019s until they\u2019re turned on there, for Windows and for Drift.', 'macOS won\u2019t show Drift\u2019s until they\u2019re turned on for Drift in System Settings, under Notifications.'],
  ['Live folders only look in the workspace you\u2019re in. Nothing looks while Drift is out of sight, unless Windows is to tell you.', 'Live folders only look in the workspace you\u2019re in. Nothing looks while Drift is out of sight, unless macOS is to tell you.'],
]);

/** Texts with something in them that changes. */
const PATTERNS = [
  [/^(Back to .+)\nWith Ctrl, keep (.+)$/, (_, to, what) => `${to}\nWith Command, keep ${what}`],
  [/^(.+), like Windows$/, (_, name) => `${name}, like this Mac`],
  [/^Windows keeps (.+) for itself\.$/, (_, key) => `macOS keeps ${keys(key)} for itself.`],
  [/^(.+) is for editing text\.$/, (_, key) => `${keys(key)} is for editing text.`],
  [/^(.+) locks with (\S+), or when you\u2019re away$/, (_, name, key) => `${name} locks with ${keys(key)}, or when you\u2019re away`],
  [/^(Ctrl\S+) does it from anywhere in Drift\.$/, (_, key) => `${keys(key)} does it from anywhere in Drift.`],
  [/^Enter or (Ctrl\S+)$/, (_, key) => `\u21a9 or ${keys(key)}`],
  [/^Drift shows pages with Chromium, through Microsoft Edge WebView2(?: .*?Safari ([\d.]+).*)?\.$/, (_, safari) => `Drift shows pages with WebKit, the engine in Safari${safari ? ` ${safari}` : ''}.`],
];

/** A text as a Mac says it, or the same text if it has nothing of Windows in it. */
export function say(text) {
  const plain = text.trim();
  if (!plain) return text;
  const whole = WORDS.get(plain);
  if (whole) return text.replace(plain, () => whole);
  for (const [pattern, words] of PATTERNS) {
    const found = pattern.exec(plain);
    if (found) return text.replace(plain, () => words(...found));
  }
  return text;
}

/** Puts right every text under `root`, but for what's inside anything `leave` picks out. */
export function sayAll(root, leave = '') {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode;
    const said = say(node.data);
    if (said !== node.data && !(leave && node.parentElement?.closest(leave))) node.data = said;
  }
}
