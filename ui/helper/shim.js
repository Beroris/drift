// Added by Drift to each extension it installs. The browser engine under Drift gives every view
// a window of its own, so "the active tab of the current window" would be the extension's own
// popup. This asks Drift which page is really in front. A tab an extension opens would get a bare
// window too, so Drift is asked to open it instead.
(() => {
  if (globalThis.__driftShim || typeof chrome === 'undefined' || !chrome.tabs?.query) return;
  globalThis.__driftShim = true;
  const HELPER = 'megkdkdokhhlocmaohoecaodnjhomkdk';
  const tabs = chrome.tabs;
  const windows = chrome.windows;
  const query = tabs.query.bind(tabs);
  const CURRENT = windows?.WINDOW_ID_CURRENT ?? -2;

  const ask = (message = { drift: 'active' }, patience = 400) =>
    new Promise((resolve) => {
      const wait = setTimeout(() => resolve(null), patience);
      try {
        chrome.runtime.sendMessage(HELPER, message, (answer) => {
          void chrome.runtime.lastError;
          clearTimeout(wait);
          resolve(answer ?? null);
        });
      } catch {
        clearTimeout(wait);
        resolve(null);
      }
    });

  // Gives the answer the way it was asked for: to a callback, or as a promise.
  const give = (work, callback) => {
    if (typeof callback !== 'function') return work;
    work.then(callback, () => callback(undefined));
  };

  tabs.query = (info, callback) =>
    give(
      (async () => {
        const front = info && info.active === true && (info.currentWindow === true || info.lastFocusedWindow === true || info.windowId === CURRENT);
        const drift = await ask();
        if (front && drift?.active) {
          try {
            return [await tabs.get(drift.active.tabId)];
          } catch {}
        }
        const found = await query(info ?? {});
        const unlisted = drift?.unlisted ?? [];
        return found.filter((tab) => !unlisted.includes(tab.id));
      })(),
      callback,
    );

  /** Asks Drift for a tab. Null if it can't be asked or won't open that address. */
  const open = async (url, more) => {
    const answer = await ask({ drift: 'open', url: new URL(url, chrome.runtime.getURL('/')).href, ...more }, 8000);
    return answer?.opened ? (answer.tab ?? { id: chrome.tabs.TAB_ID_NONE, url }) : null;
  };

  const create = tabs.create.bind(tabs);
  tabs.create = (info, callback) => give((async () => (await open(info?.url || 'about:blank', { behind: info?.active === false }).catch(() => null)) ?? create(info ?? {}))(), callback);

  const options = chrome.runtime.openOptionsPage?.bind(chrome.runtime);
  if (options) {
    chrome.runtime.openOptionsPage = (callback) =>
      give(
        (async () => {
          const manifest = chrome.runtime.getManifest();
          const page = manifest.options_ui?.page ?? manifest.options_page;
          if (!page || !(await open(page, { again: true }).catch(() => null))) await options();
        })(),
        callback,
      );
  }

  if (windows?.get) {
    for (const name of ['getCurrent', 'getLastFocused']) {
      const real = windows[name]?.bind(windows);
      if (!real) continue;
      windows[name] = (...given) => {
        const callback = typeof given.at(-1) === 'function' ? given.pop() : undefined;
        return give(
          (async () => {
            const drift = await ask();
            if (drift?.active) {
              try {
                return await windows.get(drift.active.windowId, given[0] ?? {});
              } catch {}
            }
            return real(...given);
          })(),
          callback,
        );
      };
    }
  }

  // ---------- Cookie banners ----------

  // uBlock Origin Lite has a list that hides them, off unless asked for. Drift's own setting turns
  // it on and off. The setting is in a file beside this one, which every workspace's copy of the
  // extension can read. It's only acted on when it has changed since last time, so a list ticked
  // or unticked in the extension's own dashboard stays that way.
  if (chrome.runtime.id !== 'ddkjiahejlhfcafbddmgiahcphecmpfh' || typeof ServiceWorkerGlobalScope === 'undefined') return;
  const LIST = 'annoyances-cookies';
  const KEPT = 'drift.hideCookies';
  const incoming = chrome.runtime.onMessage;
  const listen = incoming.addListener.bind(incoming);
  let heard = null;
  // The extension's own ear for its pages, by which it's asked what its dashboard would ask.
  incoming.addListener = (listener, ...rest) => {
    heard ??= listener;
    return listen(listener, ...rest);
  };
  const say = (message) => new Promise((resolve) => heard(message, { id: chrome.runtime.id }, resolve));

  async function follow() {
    const { hideCookies: wanted } = await (await fetch('/drift.json', { cache: 'no-store' })).json();
    const done = (await chrome.storage.local.get(KEPT))[KEPT];
    if (typeof wanted !== 'boolean' || wanted === done || !heard) return;
    const lists = await say({ what: 'getEnabledRulesets' });
    // Never turned on by Drift, so not Drift's to turn off.
    if (lists.includes(LIST) !== wanted && (wanted || done !== undefined)) {
      await say({ what: 'applyRulesets', enabledRulesets: wanted ? [...lists, LIST] : lists.filter((each) => each !== LIST) });
      if ((await say({ what: 'getEnabledRulesets' })).includes(LIST) !== wanted) return;
    }
    await chrome.storage.local.set({ [KEPT]: wanted });
  }

  let following = Promise.resolve();
  const again = () => (following = following.then(follow).catch(() => {}));
  chrome.runtime.onMessageExternal.addListener((message, sender, respond) => {
    if (sender.id !== HELPER || message?.drift !== 'settings') return false;
    again().then(() => respond(true));
    return true;
  });
  setTimeout(again);
})();
