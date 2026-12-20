// Run in the page's own world in a tab, before its scripts. On one of Drift's own pages
// (settings, history, extensions) it gives the page `window.chrome.webview`, as WebView2 does,
// carried through Drift's isolated script world. On any other page it does nothing.
(() => {
  'use strict';
  if (window.top !== window || location.protocol !== 'drift:' || location.host !== 'app') return;
  const listeners = new Set();
  const port = Object.freeze({
    postMessage: (message) => dispatchEvent(new CustomEvent('drift:up', { detail: JSON.stringify(message) })),
    addEventListener: (type, listener) => type === 'message' && listeners.add(listener),
    removeEventListener: (type, listener) => listeners.delete(listener),
  });
  addEventListener('drift:down', (event) => {
    let data;
    try {
      data = JSON.parse(event.detail);
    } catch {
      return;
    }
    for (const listener of listeners) listener({ data });
  });
  Object.defineProperty(window, 'chrome', { value: Object.freeze({ webview: port }) });
})();
