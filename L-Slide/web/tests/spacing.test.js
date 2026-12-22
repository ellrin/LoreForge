"use strict";
const assert = require("node:assert/strict");
const vm = require("node:vm");
const code = require("node:fs").readFileSync(require("node:path").join(__dirname, "..", "app.js"), "utf8");
const source = name => {
  const start = code.indexOf("function " + name + "(");
  assert.ok(start > 0);
  return code.slice(start, code.indexOf("\n}", start) + 2);
};
const ctx = {};
vm.runInNewContext(["bbox", "snap1", "snapLines", "betweenGap", "onPointerMove"].map(source).join("\n"), ctx);
const f = (x, w, y = 10, h = 20) => ({ x, y, w, h });
const pair = [f(0, 30), f(100, 12)];
for (const axis of ["h", "v"]) {
  const flip = ({ x, y, w, h }) => axis === "h" ? f(x, w, y, h) : f(y, h, x, w);
  const snap = (x, others) => ctx.betweenGap(flip(f(x, 20)), others.map(flip), axis, 3);
  assert.equal(snap(53, pair).d, 2);
  assert.equal(snap(58, pair).d, -3);
  assert.equal(snap(55, pair).gap, 25);
  assert.equal(snap(59, pair), null);
  assert.equal(snap(53, [...pair, f(38, 5)]), null);
  assert.equal(snap(53, [...pair, f(50, 12)]), null);
  assert.equal(snap(53, [f(0, 30, 0, 16), f(100, 12, 21, 18)]), null);
}
const starts = [f(15, 9), f(28, 7)].map((frame, id) => ({ f: frame, o: { frame, id } }));
let lines;
Object.assign(ctx, {
  S: { zoom: 2, snap: true, grid: true, deck: { size: { w: 500, h: 200 } } },
  drag: { kind: "move", p0: [0, 0], starts }, EMU: 1, gridStep: 10,
  toEmu: () => [38, 1], slide: () => ({ objects: [
    ...starts.map(s => s.o), ...pair.map((frame, i) => ({ id: i + 10, frame })),
    { id: 3, frame: f(42, 5), hidden: true }, { id: 4, type: "connector", frame: f(8, 72) },
  ] }),
  objEl: () => null, liveConnectors() {}, renderOverlay(g) { lines = g; },
});
ctx.onPointerMove({ shiftKey: true });
assert.equal(starts[0].o.frame.x, 55);
assert.equal(starts[1].o.frame.x, 68);
assert.equal(starts[0].o.frame.y, 10);
assert.equal(lines.length, 1);
assert.equal(lines[0].axis, "h");
ctx.onPointerMove({ altKey: true });
assert.equal(starts[0].o.frame.x, 53);
assert.equal(lines.length, 0);
// The selection's right edge and the deck centre are both in tolerance.
ctx.S.deck.size.w = 144;
ctx.toEmu = () => [40, 0];
ctx.onPointerMove({ shiftKey: true });
assert.equal(starts[0].o.frame.x, 55);
assert.equal(lines[0].axis, "h");
ctx.toEmu = () => [37, 0];
ctx.onPointerMove({ shiftKey: true });
assert.equal(starts[0].o.frame.x, 52);
assert.equal(lines[0].v, 72);
