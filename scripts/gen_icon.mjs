// Draws Drift's icon from code: a dark rounded tile with a path curving away across it in the
// app's colour, and a white dot ahead of it, which is where you're going.
// Writes platforms/windows/res/drift.ico, assets/icon.png and assets/icon.svg.
// Run with: node scripts/gen_icon.mjs
//
// Other marks and colours that were tried are kept below. `MARK=link node scripts/gen_icon.mjs`
// writes the icon with another of them, and `SHEET=<file.png>` draws them all side by side.
import { writeFileSync } from "node:fs";
import { crc32, deflateSync } from "node:zlib";

const at = (p) => new URL(`../${p}`, import.meta.url);

// The design, in a 1024 × 1024 box. Each shape gives the distance from a point to its edge,
// negative inside, and writes itself as SVG.
const dot = (cx, cy, r) => ({
  sd: (x, y) => Math.hypot(x - cx, y - cy) - r,
  svg: (fill) => `<circle cx="${cx}" cy="${cy}" r="${r}" fill="${fill}"/>`,
});
// A line with round ends.
const bar = (x1, y1, x2, y2, w) => ({
  sd: (x, y) => {
    const dx = x2 - x1;
    const dy = y2 - y1;
    const t = Math.max(0, Math.min(1, ((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy)));
    return Math.hypot(x - x1 - dx * t, y - y1 - dy * t) - w / 2;
  },
  svg: (fill) => `<path d="M${x1} ${y1}L${x2} ${y2}" stroke="${fill}" stroke-width="${w}" stroke-linecap="round"/>`,
});
// Part of a ring with round ends, between two angles in degrees, clockwise from three o'clock.
const arc = (cx, cy, r, from, to, w) => {
  const [a0, a1] = [from, to].map((degrees) => (degrees * Math.PI) / 180);
  const middle = (a0 + a1) / 2;
  const half = (a1 - a0) / 2;
  const end = (a) => [Math.round(cx + r * Math.cos(a)), Math.round(cy + r * Math.sin(a))];
  const [p0, p1] = [end(a0), end(a1)];
  return {
    sd: (x, y) => {
      const turned = Math.atan2(y - cy, x - cx) - middle;
      const off = Math.abs(Math.atan2(Math.sin(turned), Math.cos(turned)));
      const along = off <= half ? Math.abs(Math.hypot(x - cx, y - cy) - r) : Math.min(Math.hypot(x - p0[0], y - p0[1]), Math.hypot(x - p1[0], y - p1[1]));
      return along - w / 2;
    },
    svg: (fill) => `<path d="M${p0[0]} ${p0[1]}A${r} ${r} 0 ${a1 - a0 > Math.PI ? 1 : 0} 1 ${p1[0]} ${p1[1]}" stroke="${fill}" stroke-width="${w}" stroke-linecap="round"/>`,
  };
};
// A rectangle with rounded corners, from its left, top, right and bottom edges.
const box = (l, t, r, b, rad) => ({
  sd: (x, y) => {
    const qx = Math.abs(x - (l + r) / 2) - ((r - l) / 2 - rad);
    const qy = Math.abs(y - (t + b) / 2) - ((b - t) / 2 - rad);
    return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - rad;
  },
  svg: (fill) => `<rect x="${l}" y="${t}" width="${r - l}" height="${b - t}" rx="${rad}" fill="${fill}"/>`,
});

// The tile is a neutral graphite. The mark is the app's colour, light at the top and deep at the
// bottom, with one part in white.
const TILE = [[0x2f, 0x2f, 0x36], [0x19, 0x19, 0x1d]];
const WHITE = [0xf4, 0xf4, 0xf5];
const COLOURS = {
  lime: [[0xbe, 0xf2, 0x64], [0x84, 0xcc, 0x16]],
  sky: [[0x7d, 0xd3, 0xfc], [0x0e, 0xa5, 0xe9]],
};
// Each mark as a list of parts, and whether a part is the white one. `small` is the same idea
// drawn heavier, for 24 pixels and below.
const MARKS = {
  // A path that curves away, and the place it's heading for.
  trail: {
    mark: [[arc(590, 668, 300, 180, 270, 108), false], [dot(748, 368, 64), true]],
    small: [[arc(600, 690, 300, 180, 270, 150), false], [dot(770, 390, 92), true]],
  },
  // Two pages and the link from one to the other.
  link: {
    mark: [[dot(336, 688, 88), false], [bar(432, 592, 592, 432, 92), false], [dot(688, 336, 88), true]],
    small: [[dot(330, 694, 112), false], [bar(440, 584, 584, 440, 130), false], [dot(694, 330, 112), true]],
  },
  // Tabs down the side with the page beside them, the open one in white.
  tabs: {
    mark: [[bar(300, 380, 396, 380, 84), false], [bar(300, 512, 396, 512, 84), true], [bar(300, 644, 396, 644, 84), false], [box(506, 338, 766, 686, 64), false]],
    small: [[bar(300, 400, 380, 400, 124), true], [bar(300, 624, 380, 624, 124), false], [box(500, 338, 780, 686, 70), false]],
  },
  // A ring that doesn't quite close, and the dot that got out of it.
  loop: {
    mark: [[arc(512, 512, 196, 8, 262, 100), false], [dot(688, 336, 64), true]],
    small: [[arc(506, 518, 196, 14, 256, 140), false], [dot(706, 318, 92), true]],
  },
  // The sidebar, in white, and the page curving away from it.
  side: {
    mark: [[bar(353, 340, 353, 684, 100), true], [arc(499, 512, 172, -90, 90, 100), false]],
    small: [[bar(336, 350, 336, 674, 136), true], [arc(506, 512, 162, -90, 90, 136), false]],
  },
  // Tabs down the side as dots, the open one in white, and the page curving away from them.
  tabdots: {
    mark: [[dot(350, 372, 52), false], [dot(350, 512, 52), true], [dot(350, 652, 52), false], [arc(493, 512, 180, -90, 90, 100), false]],
    small: [[dot(340, 392, 78), true], [dot(340, 632, 78), false], [arc(520, 512, 166, -90, 90, 136), false]],
  },
};
const LOOK = { ...MARKS[process.env.MARK ?? "trail"], colour: COLOURS[process.env.COLOUR ?? "sky"] };

// How the tile sits in the square, and how big the mark is drawn.
const LAYOUTS = {
  normal: { inset: 72, scale: 1.1, hairlines: true, mark: "mark" },
  // 24px and below: the tile fills more of the square and the mark is bolder, with no hairlines.
  small: { inset: 28, scale: 1.22, hairlines: false, mark: "small" },
};

const clamp = (v) => Math.max(0, Math.min(1, v));
const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * clamp(t));
const hex = (c) => `#${c.map((v) => v.toString(16).padStart(2, "0")).join("")}`;

// The distance from (x, y) to the edge of a rounded box, negative inside.
function boxSd(x, y, left, top, right, bottom, radius) {
  const qx = Math.abs(x - (left + right) / 2) - ((right - left) / 2 - radius);
  const qy = Math.abs(y - (top + bottom) / 2) - ((bottom - top) / 2 - radius);
  return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - radius;
}

// One point of the app icon, at (x, y) in its 1024 box, where one pixel is `unit` of the box:
// its colour and coverage, or null outside the tile.
function tilePixel(x, y, unit, l, look) {
  const side = 1024 - l.inset * 2;
  const radius = Math.round(side * 0.25);
  const edge = boxSd(x, y, l.inset, l.inset, 1024 - l.inset, 1024 - l.inset, radius);
  const inside = clamp(0.5 - edge * unit);
  if (inside === 0) return null;
  let c = mix(TILE[0], TILE[1], (y - l.inset) / side);
  if (l.hairlines) {
    // A thin band just inside the edge: faint all round, brighter at the top, gone by half way down.
    const band = inside - clamp(0.5 - (edge + 4) * unit);
    const lit = 0.16 * (1 - clamp((y - l.inset - 2) / ((side - 4) / 2)));
    c = mix(mix(c, [255, 255, 255], band * 0.07), [255, 255, 255], band * lit);
  }
  // The mark is drawn larger than its numbers, about the middle of the square.
  const mx = (x - 512) / l.scale + 512;
  const my = (y - 512) / l.scale + 512;
  const colour = mix(look.colour[0], look.colour[1], (my - 230) / 570);
  for (const [shape, white] of look[l.mark]) c = mix(c, white ? WHITE : colour, 0.5 - shape.sd(mx, my) * l.scale * unit);
  return [c, inside];
}

// The app icon at `size` pixels, as RGBA with straight alpha.
function render(size, look = LOOK) {
  const l = size <= 24 ? LAYOUTS.small : LAYOUTS.normal;
  const unit = size / 1024;
  const out = new Uint8Array(size * size * 4);
  for (let row = 0; row < size; row++) {
    for (let col = 0; col < size; col++) {
      const p = tilePixel((col + 0.5) / unit, (row + 0.5) / unit, unit, l, look);
      if (p) out.set([...p[0].map(Math.round), Math.round(p[1] * 255)], (row * size + col) * 4);
    }
  }
  return out;
}

function png(size, draw = render, height = size) {
  const rgba = draw(size);
  const n = 4; // bytes per pixel
  const stride = size * n + 1;
  const rows = Buffer.alloc(height * stride);
  for (let row = 0; row < height; row++) {
    for (let col = 0; col < size; col++) {
      for (let k = 0; k < n; k++) rows[row * stride + 1 + col * n + k] = rgba[(row * size + col) * 4 + k];
    }
  }
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
    const whole = Buffer.alloc(body.length + 8);
    whole.writeUInt32BE(data.length, 0);
    body.copy(whole, 4);
    whole.writeUInt32BE(crc32(body), body.length + 4);
    return whole;
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(size, 0);
  head.writeUInt32BE(height, 4);
  head[8] = 8; // bits per channel
  head[9] = 6; // RGBA
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", head), chunk("IDAT", deflateSync(rows, { level: 9 })), chunk("IEND", Buffer.alloc(0))]);
}

// One .ico image as a 32-bit bitmap: header, pixels bottom-up as BGRA, then a 1-bit transparency mask.
function bitmap(size, draw) {
  const rgba = draw(size);
  const maskRow = Math.ceil(size / 32) * 4;
  const head = Buffer.alloc(40);
  head.writeUInt32LE(40, 0);
  head.writeInt32LE(size, 4);
  head.writeInt32LE(size * 2, 8);
  head.writeUInt16LE(1, 12);
  head.writeUInt16LE(32, 14);
  head.writeUInt32LE(size * size * 4 + maskRow * size, 20);
  const colour = Buffer.alloc(size * size * 4);
  const mask = Buffer.alloc(maskRow * size);
  for (let y = 0; y < size; y++) {
    const row = size - 1 - y;
    for (let x = 0; x < size; x++) {
      const s = (y * size + x) * 4;
      const d = (row * size + x) * 4;
      colour[d] = rgba[s + 2];
      colour[d + 1] = rgba[s + 1];
      colour[d + 2] = rgba[s];
      colour[d + 3] = rgba[s + 3];
      if (rgba[s + 3] === 0) mask[row * maskRow + (x >> 3)] |= 0x80 >> (x & 7);
    }
  }
  return Buffer.concat([head, colour, mask]);
}

// 256px is stored as PNG and the rest as bitmaps, which is what Windows tools expect.
function ico(sizes, draw = render) {
  const images = sizes.map((size) => (size >= 256 ? png(size, draw) : bitmap(size, draw)));
  const head = Buffer.alloc(6 + 16 * sizes.length);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(sizes.length, 4);
  let offset = head.length;
  sizes.forEach((size, i) => {
    const e = 6 + 16 * i;
    head[e] = size >= 256 ? 0 : size;
    head[e + 1] = size >= 256 ? 0 : size;
    head.writeUInt16LE(1, e + 4);
    head.writeUInt16LE(32, e + 6);
    head.writeUInt32LE(images[i].length, e + 8);
    head.writeUInt32LE(offset, e + 12);
    offset += images[i].length;
  });
  return Buffer.concat([head, ...images]);
}

// The same drawing as an SVG, for the README and anywhere else that wants a vector.
function svg() {
  const l = LAYOUTS.normal;
  const side = 1024 - l.inset * 2;
  const radius = Math.round(side * 0.25);
  const hairline = `x="${l.inset + 2}" y="${l.inset + 2}" width="${side - 4}" height="${side - 4}" rx="${radius - 2}"`;
  return `<svg width="1024" height="1024" viewBox="0 0 1024 1024" fill="none" xmlns="http://www.w3.org/2000/svg">
  <defs>
    <linearGradient id="drift-bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${hex(TILE[0])}"/><stop offset="1" stop-color="${hex(TILE[1])}"/></linearGradient>
    <linearGradient id="drift-hi" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".16"/><stop offset=".5" stop-color="#fff" stop-opacity="0"/></linearGradient>
    <linearGradient id="drift-mk" gradientUnits="userSpaceOnUse" x1="0" y1="230" x2="0" y2="800"><stop offset="0" stop-color="${hex(LOOK.colour[0])}"/><stop offset="1" stop-color="${hex(LOOK.colour[1])}"/></linearGradient>
  </defs>
  <rect x="${l.inset}" y="${l.inset}" width="${side}" height="${side}" rx="${radius}" fill="url(#drift-bg)"/>
  <rect ${hairline} stroke="#fff" stroke-opacity=".07" stroke-width="4"/>
  <rect ${hairline} stroke="url(#drift-hi)" stroke-width="4"/>
  <g transform="translate(512 512) scale(${l.scale}) translate(-512 -512)">
    ${LOOK[l.mark].map(([shape, white]) => shape.svg(white ? hex(WHITE) : "url(#drift-mk)")).join("\n    ")}
  </g>
</svg>
`;
}

const SIZES = [16, 20, 24, 32, 40, 48, 64, 256];
writeFileSync(at("platforms/windows/res/drift.ico"), ico(SIZES));
writeFileSync(at("assets/icon.png"), png(256));
writeFileSync(at("assets/icon.svg"), svg());
console.log("wrote platforms/windows/res/drift.ico, assets/icon.png, assets/icon.svg");

// SHEET=<file.png> also draws every mark, in each colour, at the sizes Windows shows them, on a
// dark and a light ground: for choosing between them.
if (process.env.SHEET) {
  // SHEET_MARKS and SHEET_COLOURS narrow it down: `SHEET_MARKS=trail,loop SHEET_COLOURS=sky`.
  const wanted = (all, names) => (names ? names.split(",").map((name) => all[name]).filter(Boolean) : Object.values(all));
  const looks = wanted(MARKS, process.env.SHEET_MARKS).flatMap((mark) => wanted(COLOURS, process.env.SHEET_COLOURS).map((colour) => ({ ...mark, colour })));
  const sizes = [192, 64, 32, 24, 16];
  const cell = 420;
  const [width, height] = [cell * looks.length, 600];
  const sheet = new Uint8Array(width * height * 4);
  for (let row = 0; row < height; row++) {
    for (let col = 0; col < width; col++) sheet.set(row < 300 ? [0x1b, 0x1b, 0x1b, 255] : [0xf3, 0xf3, 0xf3, 255], (row * width + col) * 4);
  }
  looks.forEach((look, index) => {
    for (const ground of [0, 300]) {
      let x = index * cell + 24;
      for (const size of sizes) {
        const image = render(size, look);
        const y = ground + 150 - Math.round(size / 2);
        for (let row = 0; row < size; row++) {
          for (let col = 0; col < size; col++) {
            const s = (row * size + col) * 4;
            const d = ((y + row) * width + x + col) * 4;
            const alpha = image[s + 3] / 255;
            for (let k = 0; k < 3; k++) sheet[d + k] = Math.round(image[s + k] * alpha + sheet[d + k] * (1 - alpha));
          }
        }
        x += size + 14;
      }
    }
  });
  writeFileSync(process.env.SHEET, png(width, () => sheet, height));
  console.log(`wrote ${process.env.SHEET}`);
}
