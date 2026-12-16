// Run the live pointer handlers. Cancellation must never generate history.
"use strict";
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const code = fs.readFileSync(require("node:path").join(__dirname, "..", "app.js"), "utf8");
const handler = name => {
  const i = code.indexOf("function " + name + "(");
  assert.ok(i > 0);
  return code.slice(i, code.indexOf("\n}", i) + 2);
};
const program = [handler("cancelDrag"), "async " + handler("onPointerUp"), handler("onKey")].join("\n");
for (const kind of ["move", "resize", "rotate", "end", "adj", "crop", "marquee", "draw", "copy"]) {
  for (const type of ["pointercancel", "lostpointercapture", "Escape"]) {
    const o = { frame: { x: 9 } };
    let paints = 0, removed = 0;
    const drag = { pointer: 4, kind, moved: true, o };
    if (kind === "move") drag.starts = [{ o, f: { x: 2 } }];
    if (["crop", "rotate", "resize", "end"].includes(kind)) drag.f0 = { x: 2 };
    if (kind === "copy") Object.assign(drag, { duped: true, kind: "move", cloneEls: [{ remove() { removed++; } }] });
    if (kind === "crop") Object.assign(drag, { oldValue: null, hadValue: true });
    if (kind === "adj" || kind === "crop") o[kind] = { l: 1 };
    if (kind === "marquee") drag.previous = [5];
    const ctx = { drag, S: { sel: [1] }, clearTimeout, document: { body: { classList: { remove() {} } } },
      $$: () => [], $: () => ({ releasePointerCapture() {} }),
      renderSide() {}, renderCanvas() { paints++; }, commit() { assert.fail("unexpected edit"); } };
    vm.runInNewContext(program, ctx);
    ctx.onPointerUp({ type: "pointercancel", pointerId: 9 });
    assert.equal(ctx.drag, drag);
    if (type === "Escape") ctx.onKey({ key: type, preventDefault() {} });
    else ctx.onPointerUp({ type, pointerId: 4 });
    assert.equal(ctx.drag, null);
    assert.equal(paints, 1);
    if (kind === "move" || drag.f0) assert.equal(o.frame.x, 2);
    if (kind === "crop") assert.equal(o.crop, null);
    if (kind === "adj") assert.ok(!("adj" in o));
    if (kind === "copy") assert.equal(removed, 1);
    if (kind === "marquee") assert.deepEqual(ctx.S.sel, [5]);
  }
}
