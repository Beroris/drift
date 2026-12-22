// Run in an extension's pop-up, in Drift's own script world: tells Drift how large the pop-up
// wants to be, which is as large as what's in it, as in any browser.
(() => {
  'use strict';
  const handler = window.webkit?.messageHandlers?.drift;
  if (!handler || window.top !== window) return;
  let last = '';
  const measure = () => {
    const root = document.documentElement;
    if (!root) return;
    // A page that doesn't say how large it is takes the size of what's in it.
    // Looked at each time until the page is laid out: early on the view may not have its size.
    if (!root.dataset.driftSized) {
      root.dataset.driftSized = '1';
      if (!root.style.height) root.style.height = 'max-content';
    }
    if (!root.style.width && getComputedStyle(root).width === `${window.innerWidth}px` && window.innerWidth) root.style.width = 'max-content';
    const box = root.getBoundingClientRect();
    const w = Math.ceil(Math.max(box.width, document.body?.scrollWidth ?? 0));
    const h = Math.ceil(Math.max(box.height, document.body?.scrollHeight ?? 0));
    const text = `${w}x${h}`;
    if (text === last || !w || !h) return;
    last = text;
    try {
      handler.postMessage(JSON.stringify({ k: 'size', w, h }));
    } catch {}
  };
  const watch = () => {
    measure();
    try {
      const observer = new ResizeObserver(measure);
      observer.observe(document.documentElement);
      if (document.body) observer.observe(document.body);
    } catch {}
  };
  document.addEventListener('DOMContentLoaded', watch);
  window.addEventListener('load', measure);
  for (const wait of [50, 150, 400, 1000, 2500]) setTimeout(measure, wait);
})();
