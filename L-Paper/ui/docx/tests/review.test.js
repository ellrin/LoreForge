"use strict";
const assert = require("node:assert");
const { load, sleep } = require("./harness.js");

const CH = [
  { id: "a", kind: "insert", author: "daidai", date: "2026-01-01T00:00:00Z", text: "old" },
  { id: "b", kind: "delete", author: "ellrin", date: "2026-03-01T00:00:00Z", text: "new" },
];
const CM = [
  { id: "c1", author: "ellrin", date: "2026-01-05T00:00:00Z", text: "first", quote: "x" },
  { id: "c2", author: "daidai", date: "2026-02-05T00:00:00Z", text: "second", quote: "y" },
];
function setup(caps, marks) {
  const ctx = load(["fake-engine.js", "review.js"]);
  const eng = ctx.window.PCDocxFake.create({ paragraphs: [{ text: "Hello world" }], caps, changes: CH, comments: CM });
  const renders = [];
  const r = ctx.window.PCDocxReview.bind(eng, { marks, render: (s) => renders.push(s) });
  return { eng, r, renders };
}
const tests = {
  async tracking_toggle() {
    const { eng, r, renders } = setup({ review: true });
    assert.strictEqual(r.tracking(), false);
    r.setTracking(true);
    assert.strictEqual(r.tracking(), true);
    assert.strictEqual(JSON.stringify(eng.calls.filter((c) => c[0] === "setTracking")), JSON.stringify([["setTracking", true]]));
    assert.strictEqual(renders.at(-1).tracking, true);
    r.setTracking(false);
    assert.strictEqual(renders.at(-1).tracking, false);
    r.stop();
  },
  async review_list_accept_reject() {
    const { eng, r, renders } = setup({ review: true });
    const l = r.list();
    assert.deepStrictEqual(l.changes.map((c) => c.id), ["b", "a"]);
    assert.deepStrictEqual(l.comments.map((c) => c.id), ["c2", "c1"]);
    r.accept("a");
    assert.deepStrictEqual(renders.at(-1).changes.map((c) => c.id), ["b"]);
    r.reject("b");
    assert.strictEqual(renders.at(-1).changes.length, 0);
    // comments: empty text is ignored; otherwise goes to the engine
    eng.select(0, 0, 5);
    assert.strictEqual(r.comment("  "), false);
    assert.strictEqual(eng.calls.filter((c) => c[0] === "addComment").length, 0);
    r.comment("note");
    assert.ok(renders.at(-1).comments.some((c) => c.text === "note"));
    // engine "change" events re-render, debounced
    const n = renders.length;
    eng.type(0, "a"); eng.type(0, "b"); eng.type(0, "c");
    assert.strictEqual(renders.length, n);
    await sleep(400);
    assert.strictEqual(renders.length, n + 1);
    r.stop();
    eng.type(0, "d");
    await sleep(400);
    assert.strictEqual(renders.length, n + 1);
  },
  async review_readonly_note_without_caps() {
    const { eng, r, renders } = setup({ review: false }, { revisions: 3, comments: 2 });
    assert.strictEqual(r.enabled, false);
    assert.strictEqual(r.note(), "這份檔案有 3 個修訂、2 個註解（存檔時保留）");
    r.setTracking(true); r.accept("a"); r.reject("a"); r.comment("x"); r.refresh(); r.list(); r.tracking();
    eng.type(0, "z");
    await sleep(400);
    assert.strictEqual(eng.calls.length, 0);
    assert.strictEqual(renders.length, 0);
    assert.strictEqual(setup({ review: false }).r.note(), "");
    assert.strictEqual(setup({ review: false }, { revisions: 0, comments: 0 }).r.note(), "");
  },
};
(async () => {
  let bad = 0;
  for (const [n, f] of Object.entries(tests)) {
    try { await f(); console.log("ok   " + n); } catch (e) { bad++; console.log("FAIL " + n + "\n" + e.stack); }
  }
  process.exit(bad ? 1 : 0);
})();
