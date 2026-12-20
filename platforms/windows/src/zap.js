// Hides the parts of a site its owner has asked not to see. Run in Drift's own world, where the
// page's scripts can't see it: before a document's own scripts, and again whenever the list
// changes. Only a site with something hidden ever gets it.
(() => {
  'use strict';
  if (window.top !== window) return;
  const selectors = __SELECTORS__;
  if (!globalThis.driftHidden) {
    const sheet = new CSSStyleSheet();
    const put = () => {
      if (!document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    };
    // A page that sets its own style sheets afresh drops this one. Something hidden then has a
    // size again, which is when it's put back: nothing has to keep looking.
    const sizes = new ResizeObserver((entries) => {
      if (entries.some((entry) => entry.target.isConnected && entry.contentRect.width)) put();
    });
    const look = () => {
      put();
      sizes.disconnect();
      for (const selector of driftHidden.selectors) {
        try {
          for (const element of document.querySelectorAll(selector)) sizes.observe(element);
        } catch {}
      }
    };
    globalThis.driftHidden = { sheet, look, selectors };
    document.addEventListener('DOMContentLoaded', look);
    window.addEventListener('load', look);
  }
  driftHidden.selectors = selectors;
  // Each part has a rule of its own, so one the engine can't read doesn't undo the others.
  driftHidden.sheet.replaceSync(selectors.map((selector) => `${selector} { display: none !important }`).join('\n'));
  driftHidden.look();
})();
