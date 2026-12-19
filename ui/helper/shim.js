// Added by Drift to each extension it installs. The browser engine under Drift gives every view
// a window of its own, so "the active tab of the current window" would be the extension's own
// popup. This asks Drift which page is really in front.
(() => {
  if (globalThis.__driftShim || typeof chrome === 'undefined' || !chrome.tabs?.query) return;
  globalThis.__driftShim = true;
  const HELPER = 'megkdkdokhhlocmaohoecaodnjhomkdk';
  const tabs = chrome.tabs;
  const windows = chrome.windows;
  const query = tabs.query.bind(tabs);
  const CURRENT = windows?.WINDOW_ID_CURRENT ?? -2;

  const ask = () =>
    new Promise((resolve) => {
      const wait = setTimeout(() => resolve(null), 400);
      try {
        chrome.runtime.sendMessage(HELPER, { drift: 'active' }, (answer) => {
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
})();
