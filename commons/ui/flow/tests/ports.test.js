"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
global.window = {};
require("../editor.js");

test("side handles leave a selectable center without moving edge anchors", () => {
  for (const pixel of [0.15, 0.7, 1, 2, 5]) {
    for (const [w, h] of [[3, 29], [44, 4], [11, 14], [120, 90]]) {
      const x = 17, y = -8;
      const ports = window.LoreFlow._connectionHandles(x, y, w, h, pixel);
      assert.deepEqual(ports.map(p => [p.px, p.py]), [
        [x + w / 2, y], [x + w, y + h / 2], [x + w / 2, y + h], [x, y + h / 2],
      ]);
      for (const { px, py, cx, cy, r } of ports) {
        const d = Math.hypot(cx - x - w / 2, cy - y - h / 2);
        assert.ok((d - r) / pixel > 2.99);
        if (Math.min(w, h) >= 16 * pixel) assert.deepEqual([cx, cy], [px, py]);
      }
    }
  }
});
