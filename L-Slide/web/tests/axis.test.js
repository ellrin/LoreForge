// Exercise the production move handler with an off-grid group.
"use strict";
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const code = fs.readFileSync(require("node:path").join(__dirname, "..", "app.js"), "utf8");
const start = code.indexOf("function onPointerMove(");
assert.ok(start > 0);
const fn = code.slice(start, code.indexOf("\n}", start) + 2);
for (const [x, y, dx, dy] of [[40, 3, 37, 0], [3, 40, 0, 36]]) {
  const starts = [3, 15].map((left, id) => ({ o: { id }, f: { x: left, y: 4, w: 6, h: 8 } }));
  const ctx = {
    S: { zoom: 1, snap: true, grid: true }, EMU: 1, gridStep: 10,
    drag: { kind: "move", p0: [0, 0], starts },
    slide: () => ({ objects: [] }), betweenGap: () => null,
    toEmu: () => [x, y], bbox: frames => frames[0], snapLines: () => ({}),
    snap1: () => null, objEl: () => null, liveConnectors() {}, renderOverlay() {},
  };
  vm.runInNewContext(fn + "\nonPointerMove({shiftKey: true});", ctx);
  for (const { f, o } of starts) {
    assert.equal(o.frame.x - f.x, dx);
    assert.equal(o.frame.y - f.y, dy);
  }
}
