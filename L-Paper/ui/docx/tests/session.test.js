"use strict";
const assert = require("node:assert");
const { load, fakeFetch, sleep } = require("./harness.js");

const bytes = (s) => new TextEncoder().encode(s);
function setup(routes, opts = {}) {
  const ctx = load(["fake-engine.js", "session.js"]);
  const engine = ctx.window.PCDocxFake.create({ paragraphs: [{ text: "Hello" }] });
  const fetch = fakeFetch({
    "GET /api/docs/a/file": () => ({ body: bytes("orig"), headers: { "X-Stamp": "s1" } }),
    "POST /api/docs/a/baseline": () => ({ json: {} }),
    ...routes,
  });
  const s = ctx.window.PCDocxSession.create({ engine, id: "a", fetch, idleMs: 30, user: { name: "ellrin" }, ...opts });
  return { engine, fetch, s };
}
const ok = (stamp = "s2") => () => ({ json: { stamp, changed: 1, added: 0, removed: 0 } });
const tests = {
  // 2026-12-01: an editor whose lock throws (SuperDoc's setLocked without collaboration) still opens
  async a_failing_lock_still_opens() {
    const { engine, s } = setup({});
    engine.lock = () => { throw new Error("Cannot read properties of undefined (reading 'getMap')"); };
    await s.open();
    assert.equal(s.state, "saved");
  },
  // review 2026-12-01: a change that leaves the text as saved (typed and undone) saves nothing
  async change_back_to_saved_saves_nothing() {
    const { engine, fetch, s } = setup({ "PUT /api/docs/a/file": ok() });
    await s.open();
    engine.type(0, "!");
    assert.equal(s.state, "dirty");
    engine.undo();
    assert.equal(s.state, "saved");
    await sleep(80);
    assert.equal(fetch.calls.filter((c) => c.method === "PUT").length, 0);
  },
  // review 2026-12-01: edits held by a save that waits for a choice still stop a close
  async blocked_save_still_holds_edits() {
    const { engine, s } = setup({ "PUT /api/docs/a/file": () => ({ status: 412, json: { needsChoice: true, reasons: ["改了表格的列、欄或頁面設定"] } }) }, { autosave: false });
    await s.open();
    engine.type(0, "!");
    await s.save();
    assert.equal(s.state, "needsChoice");
    assert.equal(s.beforeClose(), true);
  },
  async open_posts_baseline() {
    const { engine, fetch, s } = setup({});
    await s.open();
    assert.equal(s.state, "saved");
    assert.equal(s.stamp, "s1");
    assert.deepEqual(fetch.calls.map((c) => c.method + " " + c.url), ["GET /api/docs/a/file", "POST /api/docs/a/baseline"]);
    assert.equal(engine.calls.find((c) => c[0] === "load")[2].user.name, "ellrin");
    assert.equal(new TextDecoder().decode(fetch.calls[1].body), JSON.stringify(engine.paragraphs()));
    // editing is locked only while the baseline is taken (2026-12-01: a long file shows first)
    assert.deepEqual(engine.calls.filter((c) => c[0] === "lock").map((c) => c[1]), [true, false]);
  },
  async save_puts_with_stamp() {
    const { engine, fetch, s } = setup({ "PUT /api/docs/a/file": ok() }, { autosave: false });
    const seen = []; s.on("saved", (d) => seen.push(d));
    await s.open(); engine.type(0, "!");
    assert.equal(s.state, "dirty");
    await sleep(60);
    assert.equal(fetch.calls.filter((c) => c.method === "PUT").length, 0);
    await s.save();
    const put = fetch.calls.find((c) => c.method === "PUT");
    assert.equal(put.headers["if-match"], "s1");
    assert.equal(s.state, "saved"); assert.equal(s.stamp, "s2");
    assert.equal(engine.dirty(), false);
    assert.deepEqual(seen, [{ changed: 1, added: 0, removed: 0 }]);
  },
  async autosave_after_idle() {
    const { engine, fetch, s } = setup({ "PUT /api/docs/a/file": ok() });
    await s.open();
    engine.type(0, "a"); await sleep(15); engine.type(0, "b"); await sleep(15);
    assert.equal(fetch.calls.filter((c) => c.method === "PUT").length, 0);   // idle timer was reset
    await sleep(80);
    assert.equal(fetch.calls.filter((c) => c.method === "PUT").length, 1);
    assert.equal(s.state, "saved");
  },
  async saves_do_not_overlap() {
    let active = 0, max = 0, n = 0;
    const { engine, s } = setup({ "PUT /api/docs/a/file": async () => { n++; active++; max = Math.max(max, active); await sleep(40); active--; return { json: { stamp: "s" + n, changed: 1, added: 0, removed: 0 } }; } }, { autosave: false });
    await s.open(); engine.type(0, "x");
    const p1 = s.save(); await sleep(5);
    const p2 = s.save(); const p3 = s.save();
    await Promise.all([p1, p2, p3]);
    assert.equal(max, 1); assert.equal(n, 2);   // the two asked during the first run once, together
  },
  async needs_choice_copy_or_whole() {
    let n = 0;
    const { engine, fetch, s } = setup({
      "PUT /api/docs/a/file": (r) => { n++; return r.url.includes("whole=1") ? ok("s9")() : { status: 412, json: { needsChoice: true, reasons: ["表格改了"] } }; },
      "POST /api/docs/a/copy": () => ({ json: { id: "b", path: "/x/a (L-Paper).docx" } }),
    }, { autosave: false });
    await s.open(); engine.type(0, "x");
    await s.save();
    assert.equal(s.state, "needsChoice"); assert.deepEqual(s.reasons, ["表格改了"]); assert.equal(n, 1);
    assert.deepEqual(await s.choose("copy"), { id: "b", path: "/x/a (L-Paper).docx" });
    await s.choose("whole");
    assert.equal(s.state, "saved"); assert.equal(s.stamp, "s9");
    engine.type(0, "y"); await s.save();
    const puts = fetch.calls.filter((c) => c.method === "PUT");
    assert.ok(puts[1].url.endsWith("?whole=1")); assert.ok(puts[2].url.endsWith("?whole=1"));
  },
  async conflict_not_retried() {
    let puts = 0;
    const { engine, fetch, s } = setup({ "PUT /api/docs/a/file": () => { puts++; return { status: 409, json: { error: "外面改過", stamp: "z" } }; } }, { idleMs: 20 });
    await s.open(); engine.type(0, "x");
    await sleep(80);
    assert.equal(s.state, "conflict"); assert.equal(s.message, "外面改過"); assert.equal(puts, 1);
    engine.type(0, "y"); await sleep(60); await s.save();
    assert.equal(puts, 1);
    await s.choose("reload");
    assert.equal(s.state, "saved");
    assert.equal(fetch.calls.filter((c) => c.method === "GET").length, 2);
  },
  async before_close_reports_dirty() {
    const { engine, s } = setup({ "PUT /api/docs/a/file": async () => { await sleep(30); return ok()(); } }, { autosave: false });
    await s.open(); assert.equal(s.beforeClose(), false);
    engine.type(0, "x"); assert.equal(s.beforeClose(), true);
    const p = s.save(); await sleep(5);
    assert.equal(s.state, "saving"); assert.equal(s.beforeClose(), true);
    await p; assert.equal(s.beforeClose(), false);
  },
};
(async () => {
  let bad = 0;
  for (const [name, fn] of Object.entries(tests)) {
    try { await fn(); console.log("ok   " + name); } catch (e) { bad++; console.log("FAIL " + name + "\n  " + (e.stack || e)); }
  }
  process.exit(bad ? 1 : 0);
})();
