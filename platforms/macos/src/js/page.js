// Run in every frame of every page in a tab, in a script world of Drift's own that the page
// can't see into. It tells Drift what only the page knows: a link clicked with Option held (a
// glance), the page's icon, the link under the mouse, a frame that plays sound.
(() => {
  'use strict';
  const handler = window.webkit?.messageHandlers?.drift;
  if (!handler) return;
  const post = (message) => {
    try {
      handler.postMessage(JSON.stringify(message));
    } catch {}
  };
  const top = window.top === window;

  // A link clicked with Option held is opened over the page, to glance at.
  if (top) {
    addEventListener('click', (event) => {
      if (!event.isTrusted || !event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.button !== 0) return;
      const link = event.target instanceof Element ? event.target.closest('a[href]') : null;
      if (!link || !/^https?:/.test(link.href)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      post({ k: 'glance', url: link.href });
    }, true);
  }

  // The page's icon: the one it names, or the site's /favicon.ico.
  if (top && /^https?:$/.test(location.protocol)) {
    let said = null;
    const icon = () => {
      const links = [...document.querySelectorAll('link[rel~="icon" i], link[rel="shortcut icon" i], link[rel="apple-touch-icon" i]')];
      const dark = matchMedia('(prefers-color-scheme: dark)').matches;
      const fits = (link) => !link.media || matchMedia(link.media).matches;
      const score = (link) => {
        const rel = link.rel.toLowerCase();
        const sizes = (link.sizes?.value ?? '').split(/\s+/).map((size) => parseInt(size, 10)).filter(Boolean);
        const size = sizes.length ? Math.max(...sizes) : link.type === 'image/svg+xml' ? 64 : 16;
        return (rel.includes('apple') ? 0 : 1000) + (fits(link) ? 500 : 0) + (size >= 32 ? 100 - Math.abs(size - 32) / 8 : size);
      };
      const best = links.filter((link) => link.href).sort((a, b) => score(b) - score(a))[0];
      const url = best?.href ?? new URL('/favicon.ico', location.href).href;
      if (url !== said) {
        said = url;
        post({ k: 'icon', url, dark });
      }
    };
    const watch = () => {
      icon();
      if (document.head) new MutationObserver(icon).observe(document.head, { childList: true, subtree: true, attributes: true, attributeFilter: ['href', 'rel', 'media'] });
    };
    if (document.readyState === 'loading') addEventListener('DOMContentLoaded', watch, { once: true });
    else watch();
  }

  // The link under the mouse, for the line at the foot of the window that says where it goes.
  let over = '';
  const hover = (url) => {
    if (url === over) return;
    over = url;
    post({ k: 'hover', url });
  };
  addEventListener('mouseover', (event) => {
    const link = event.target instanceof Element ? event.target.closest('a[href]') : null;
    hover(link && /^(https?|file|mailto):/.test(link.href) ? link.href : '');
  }, { capture: true, passive: true });
  addEventListener('mouseout', (event) => {
    if (!event.relatedTarget) hover('');
  }, { capture: true, passive: true });

  // What a right click is on, for Drift's items in the menu it opens: the link, the image.
  addEventListener('contextmenu', (event) => {
    if (!event.isTrusted || !(event.target instanceof Element)) return;
    const link = event.target.closest('a[href]');
    const image = event.target.closest('img');
    post({ k: 'ctx', link: link?.href ?? '', image: image?.currentSrc || image?.src || '' });
  }, { capture: true, passive: true });

  // A frame that plays sound is one Drift has to tell when the tab's volume changes.
  let playing = false;
  const media = (event) => {
    if (playing || !(event.target instanceof HTMLMediaElement)) return;
    playing = true;
    post({ k: 'media' });
  };
  for (const name of ['loadstart', 'play']) addEventListener(name, media, { capture: true, passive: true });

  // On one of Drift's own pages, messages to and from Drift go through here: see
  // drift-page-port.js, which runs in the page's own world.
  if (top && location.protocol === 'drift:' && location.host === 'app') {
    addEventListener('drift:up', (event) => {
      if (typeof event.detail === 'string') post({ k: 'up', m: event.detail });
    });
    Object.defineProperty(window, '__driftDown', { value: (text) => dispatchEvent(new CustomEvent('drift:down', { detail: text })) });
  }
})();
