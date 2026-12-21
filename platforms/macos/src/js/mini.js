// Run in the bar of a mini window (ui/chrome/mini.html) before its own scripts. On a Mac the
// window has its own three buttons, at the left, and a press on the empty part of the bar asks the
// host to move the window, since WebKit has no `app-region: drag`.
(() => {
  'use strict';
  if (location.protocol !== 'drift:' || location.pathname !== '/chrome/mini.html') return;
  const handler = window.webkit.messageHandlers.drift;
  addEventListener('DOMContentLoaded', () => {
    const style = new CSSStyleSheet();
    style.replaceSync('#controls { display: none !important; } #bar { padding-left: 80px !important; }');
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, style];
    const names = { 'Alt+Left': '⌘[', 'Ctrl+Shift+C': '⇧⌘C', 'Ctrl+O': '⌘O' };
    for (const element of document.querySelectorAll('[title]')) element.title = element.title.replace(/\(([^)]+)\)/, (all, name) => (names[name] ? `(${names[name]})` : all));
    document.getElementById('bar').addEventListener('mousedown', (event) => {
      if (event.button !== 0 || event.target.closest('button')) return;
      handler.postMessage(JSON.stringify({ c: event.detail === 2 ? 'mini.zoom' : 'mini.drag' }));
    });
  });
})();
