// Shows a dark site light, for one that has no light side of its own: its colours are turned
// over, and its pictures turned back. Run in Drift's own world, where the page's scripts can't
// see it: before a document's own scripts, and again when its owner changes their mind. Only a
// site that's been asked for it ever gets it.
(() => {
  'use strict';
  if (window.top !== window) return;
  if (!globalThis.driftTurned) {
    const over = 'invert(1) hue-rotate(180deg)';
    // What's a picture rather than a part of the page. One inside another is left alone, since
    // it has been turned back already.
    const pictures = 'img, video, canvas, iframe, embed, object, svg image, [style*="background-image"], [style*="background:url"], [style*="background: url"]';
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(`
      :root { filter: ${over} !important; }
      :is(${pictures}) { filter: ${over} !important; }
      :is(${pictures}) :is(${pictures}) { filter: none !important; }
    `);
    // A page that colours nothing sits on the engine's own dark ground, which isn't the page's
    // to turn over. Such a page is given that ground as its own.
    const under = new CSSStyleSheet();
    under.replaceSync(':where(:root) { background-color: Canvas; }');
    const bare = (element) => {
      const style = element && getComputedStyle(element);
      return !style || (style.backgroundImage === 'none' && /^(transparent|rgba\(0, 0, 0, 0\))$/.test(style.backgroundColor));
    };
    const state = { on: false };
    // A page that sets its own style sheets afresh drops these, so they're looked for again at
    // the moments a page is likeliest to have done that.
    state.put = () => {
      const others = document.adoptedStyleSheets.filter((each) => each !== sheet && each !== under);
      const had = document.adoptedStyleSheets.length - others.length;
      if (!state.on) {
        if (had) document.adoptedStyleSheets = others;
        return;
      }
      // Asked with the ground taken away, since it would answer for the page.
      if (document.adoptedStyleSheets.includes(under)) document.adoptedStyleSheets = [...others, sheet];
      const needs = !!document.body && bare(document.documentElement) && bare(document.body);
      if (needs || !document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = needs ? [...others, sheet, under] : [...others, sheet];
    };
    document.addEventListener('DOMContentLoaded', state.put);
    window.addEventListener('load', state.put);
    window.addEventListener('focus', state.put);
    globalThis.driftTurned = state;
  }
  driftTurned.on = __TURNED__;
  driftTurned.put();
})();
