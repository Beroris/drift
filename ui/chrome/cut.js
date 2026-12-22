// The gap round the picture of a glanced page, where it lies over its tab's own: the tab's picture
// is cut away along the outline of the one in front, whatever shape that is. The outline comes from
// the picture itself, which the engine draws into a mask, since a page can't read another site's
// picture to find it out.

import { linux } from '../shared/platform.js';

/** How the two pictures lie, in pixels, as in style.css: the width of the tab's own, how much
 *  smaller it's made, the width of the one in front, and how far apart their middles are. */
const ROW = { own: 16, scale: 0.75, front: 16, apart: 8 };
const TILE = { own: 18, scale: 0.75, front: 19, apart: 9.75 };

let made = 0;

/** Cuts the picture of a tab's row or tile along the outline of what's in `mark`. */
export function cut(element, mark) {
  const { own, scale, front, apart } = element.classList.contains('tile') ? TILE : ROW;
  let svg = element.querySelector(':scope > .cut');
  if (!svg) {
    // A mask is measured before the picture is made smaller. Growing the shape and shrinking it
    // again shuts the holes in it, so nothing of the tab's own shows through them. The outline is
    // then grown by blurring it and keeping all but the faintest of the blur, which keeps its
    // corners round.
    const id = `cut-${++made}`;
    const size = front / scale;
    const at = own / 2 + apart / scale - size / 2;
    element.insertAdjacentHTML('beforeend', `<svg class="cut" width="0" height="0" aria-hidden="true">
      <filter id="${id}-grow" filterUnits="userSpaceOnUse" x="-20" y="-20" width="80" height="80" color-interpolation-filters="sRGB">
        <feColorMatrix values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 1 0"/><feMorphology operator="dilate" radius="5"/><feMorphology operator="erode" radius="5"/><feGaussianBlur stdDeviation="1.3"/><feComponentTransfer><feFuncA type="linear" slope="20" intercept="-0.7"/></feComponentTransfer>
      </filter>
      <mask id="${id}" maskUnits="userSpaceOnUse" x="-20" y="-20" width="80" height="80">
        <rect x="-20" y="-20" width="80" height="80" fill="#fff"/>
        <g filter="url(#${id}-grow)"><svg class="shape" x="${at}" y="${at}" width="${size}" height="${size}" viewBox="0 0 16 16"></svg></g>
      </mask></svg>`);
    svg = element.lastElementChild;
  }
  const shape = svg.querySelector('.shape');
  if (shape.dataset.of !== mark.dataset.face) {
    shape.dataset.of = mark.dataset.face;
    const [picture] = mark.children;
    const drawn = picture.querySelector('svg');
    if (picture.matches('img')) {
      shape.innerHTML = '<image width="16" height="16" style="clip-path: inset(0 round 3px)"/>';
      shape.firstChild.setAttribute('href', picture.src);
    } else if (drawn) {
      shape.replaceChildren(drawn.cloneNode(true));
      shape.firstChild.setAttribute('width', 16);
      shape.firstChild.setAttribute('height', 16);
    } else if (picture.matches('.mark')) {
      shape.innerHTML = '<text x="8" y="8" font-size="14" text-anchor="middle" dominant-baseline="central"></text>';
      shape.firstChild.textContent = picture.textContent;
    } else shape.innerHTML = '<rect width="16" height="16" rx="3"/>';
  }
  element.querySelector(':scope > .face').style.mask = linux ? pictured(svg, shape, own) : `url("#${svg.querySelector('mask').id}")`;
}

/** The mask as a picture, for WebKitGTK, which takes no mask from the page for an element like this
 *  one. Nothing can be loaded in it, so a site's own picture is taken for a square there. */
function pictured(svg, shape, own) {
  if (shape.drawn?.of === shape.dataset.of) return shape.drawn.mask;
  const [filter, mask] = [...svg.children].map((each) => each.cloneNode(true));
  if (mask.querySelector('image')) mask.querySelector('.shape').innerHTML = '<rect width="16" height="16" rx="3"/>';
  const drawing = `<svg xmlns="http://www.w3.org/2000/svg" width="${own}" height="${own}">${[filter, mask].map((each) => new XMLSerializer().serializeToString(each)).join('')}<rect width="${own}" height="${own}" mask="url(#${mask.id})"/></svg>`;
  shape.drawn = { of: shape.dataset.of, mask: `url("data:image/svg+xml,${encodeURIComponent(drawing)}")` };
  return shape.drawn.mask;
}

/** Makes the picture whole again. */
export function mend(element) {
  const svg = element.querySelector(':scope > .cut');
  if (!svg) return;
  svg.remove();
  element.querySelector(':scope > .face').style.mask = '';
}
