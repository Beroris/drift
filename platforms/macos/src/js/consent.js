// Run in the page's own world, before its scripts, on Google's cookie choice page only.
//
// That page, as Google serves it to Safari, gives up on saving the choice when one of its
// requests to play.google.com/log fails, and asks again: "There seems to be a problem. Please
// make your choice again." Content blockers, uBlock Origin Lite among them, block those
// requests, so with one installed there's no way past the page, and so no way into the Chrome
// Web Store. The request stays blocked; the page is only told it went through, with an empty
// answer, as uBlock Origin does with its own stand-ins for blocked scripts.
(() => {
  'use strict';
  if (!/^consent\.(?:google|youtube)\.[a-z.]+$/.test(location.hostname)) return;
  const fetch = window.fetch;
  const logging = /^https:\/\/play\.google\.com\/log(?:[/?#]|$)/;
  window.fetch = function (resource, options) {
    const address = String(resource instanceof Request ? resource.url : resource);
    return fetch.call(this, resource, options).catch((error) => {
      if (logging.test(address)) return new Response(null, { status: 204 });
      throw error;
    });
  };
})();
