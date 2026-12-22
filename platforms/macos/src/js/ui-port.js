// Run in the interface before its own scripts. The interface talks to its host through
// `window.chrome.webview`, which is WebView2's; this gives it the same thing over WebKit's
// message handler, so the interface's files are the same on both.
(() => {
  'use strict';
  if (window.top !== window || location.protocol !== 'drift:') return;
  const handler = window.webkit.messageHandlers.drift;
  const listeners = new Set();
  const port = Object.freeze({
    postMessage: (message) => handler.postMessage(JSON.stringify(message)),
    addEventListener: (type, listener) => type === 'message' && listeners.add(listener),
    removeEventListener: (type, listener) => listeners.delete(listener),
  });
  // The host hands over what it has to say in batches.
  Object.defineProperty(window, '__driftDeliver', {
    value: (list) => {
      for (const data of list) for (const listener of listeners) listener({ data });
    },
  });
  Object.defineProperty(window, 'chrome', { value: Object.freeze({ webview: port }) });
})();
