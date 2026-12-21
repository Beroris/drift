// Runs in a hidden view of Drift's. The browser engine gives every view a window of its own, so
// an extension that asks for "the active tab" would be told about whichever view has the
// keyboard, which may be its own popup. Drift says here which page is really in front, and the
// shim Drift adds to each extension asks this page instead. It passes on the tabs extensions want
// opened, too.

const port = chrome.webview;
/** What Drift calls the pages: its name for the one in front, and for those to keep out of sight. */
let front = null;
let hidden = [];
/** The same, as the tab ids extensions know. */
let active = null;
let unlisted = [];

async function resolve() {
  let targets = [];
  try {
    targets = await chrome.debugger.getTargets();
  } catch {}
  const tabOf = (target) => targets.find((each) => each.id === target && each.tabId !== undefined)?.tabId;
  const own = (await chrome.tabs.getCurrent())?.id;
  unlisted = [own, ...hidden.map(tabOf)].filter((id) => id !== undefined);
  const id = front ? tabOf(front) : undefined;
  if (id === undefined) {
    active = null;
    return;
  }
  try {
    const tab = await chrome.tabs.get(id);
    active = { tabId: tab.id, windowId: tab.windowId };
  } catch {
    active = null;
  }
}

let settled = Promise.resolve();

port.addEventListener('message', (event) => {
  const message = event.data;
  // The engine's own language detector, which only extensions can reach. It works on this PC.
  if (message?.drift === 'language') {
    const tell = (language) => port.postMessage({ drift: 'language', n: message.n, language });
    chrome.i18n.detectLanguage(message.text).then((found) => tell(found.languages[0]?.language ?? null), () => tell(null));
    return;
  }
  if (message?.drift === 'clear') clear(message.keep ?? []);
  if (message?.drift === 'opened') {
    opening.get(message.n)?.(message);
    opening.delete(message.n);
    return;
  }
  // A setting of Drift's that an extension follows has changed.
  if (message?.drift === 'settings') {
    chrome.runtime.sendMessage(message.to, { drift: 'settings' }, () => void chrome.runtime.lastError);
    return;
  }
  if (message?.drift !== 'front') return;
  front = message.front ?? null;
  hidden = message.hidden ?? [];
  settled = resolve();
});

/** Wipes what every site has stored, but for the ones to keep: Drift does this as it closes, when
 *  it's been asked to. Only an extension can leave sites out. */
async function clear(keep) {
  const kinds = { cookies: true, localStorage: true, indexedDB: true, cacheStorage: true, serviceWorkers: true, fileSystems: true };
  let ok = true;
  try {
    await chrome.browsingData.remove({ excludeOrigins: keep }, kinds);
  } catch {
    ok = false;
  }
  port.postMessage({ drift: 'cleared', ok });
}

/** The tabs Drift has been asked for and hasn't answered about, by number. */
const opening = new Map();
let asked = 0;

/** Has Drift open a tab, and says which one it became, as extensions know tabs. */
async function open({ url, behind, again }) {
  const n = ++asked;
  const answer = await new Promise((resolve) => {
    opening.set(n, resolve);
    port.postMessage({ drift: 'open', n, url, behind: !!behind, again: !!again });
    // Drift opened it, but its page isn't being made: it's behind a lock, say.
    setTimeout(() => opening.delete(n) && resolve({ opened: true }), 5000);
  });
  if (!answer.opened || !answer.target) return { opened: !!answer.opened };
  try {
    const found = (await chrome.debugger.getTargets()).find((each) => each.id === answer.target);
    return { opened: true, tab: await chrome.tabs.get(found.tabId) };
  } catch {
    return { opened: true };
  }
}

chrome.runtime.onMessageExternal.addListener((message, sender, respond) => {
  if (message?.drift === 'open') {
    open(message).then(respond);
    return true;
  }
  if (message?.drift !== 'active') return false;
  settled.then(() => respond({ active, unlisted }));
  return true;
});

port.postMessage({ drift: 'bridge' });
