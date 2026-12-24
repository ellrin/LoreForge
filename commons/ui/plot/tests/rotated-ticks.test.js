"use strict";
// Tilted tick labels stay on the page: a long first name was cut off at the left edge of a printed figure.
const assert = require("node:assert/strict");
global.window = {};
global.document = { createElement: () => ({ style: {} }), fonts: { ready: Promise.resolve() }, head: { append() {} }, querySelector: () => null };
require("../../mathsvg.js");
require("../plot.js");
const fit = window.LorePlot._.fitRotatedTickBounds;
const rad = Math.PI / 6, reach = (t) => t.w * Math.cos(rad) + (t.h / 2) * Math.sin(rad);
const bands = (n, w) => Array.from({ length: n }, (_, i) => ({ at: (i + 0.5) / n, w: i === 0 ? w : 40, h: 9 }));
for (const n of [2, 3, 8]) for (const w of [30, 90, 160]) {
  const ticks = bands(n, w), left = fit(ticks, rad, 2, 30, 370);
  // every label begins inside, the first and the last included
  for (const t of ticks) assert.ok(left + t.at * (370 - left) - reach(t) >= 2 - 1e-6, `${n} bands, ${w} wide`);
  assert.ok(left >= 30);
}
// room enough: nothing moves
assert.equal(fit(bands(8, 20), rad, 2, 60, 370), 60);
// a plot area of fixed width is moved, not squeezed
const sq = bands(4, 120), left = fit(sq, rad, 2, 30, 370, 200);
for (const t of sq) assert.ok(left + t.at * 200 - reach(t) >= 2 - 1e-6);
// square_plot_stays_put_when_labels_fit
assert.equal(fit(bands(4, 20), rad, 2, 60, 370, 200), 60);
console.log("ok");
