// Hides the parts of a site its owner has asked not to see. Run in Drift's own world, where the
// page can't see it: before a document's own scripts, and again whenever the list changes. Only a
// site with something hidden ever gets it.
(() => {
  'use strict';
  if (window.top !== window) return;
  const css = __CSS__;
  if (!globalThis.driftHidden) {
    const sheet = new CSSStyleSheet();
    // A page that sets its own style sheets afresh drops this one, so it's put back as the page
    // finishes loading.
    const put = () => {
      if (!document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    };
    globalThis.driftHidden = { sheet, put };
    document.addEventListener('DOMContentLoaded', put);
    window.addEventListener('load', put);
  }
  globalThis.driftHidden.sheet.replaceSync(css);
  globalThis.driftHidden.put();
})();
