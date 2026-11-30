"use strict";
const assert = require("node:assert");
const { load, fakeFetch } = require("./harness.js");

function make(routes, settle) {
  const fetch = fakeFetch(routes);
  const ctx = load(["twin.js"], {});
  return { t: ctx.window.PCDocxTwin.create({ fetch, settle }), fetch };
}
const plain = (v) => JSON.parse(JSON.stringify(v)); // vm results are cross-realm
const tests = {
  async status_both_kinds() {
    const { t, fetch } = make({
      "GET /api/docs/{id}/twin": () => ({ json: { exists: true, id: "p1", stale: false } }),
      "GET /api/papers/{name}/twin": () => ({ json: { exists: false, id: null, stale: false } }),
    });
    assert.deepStrictEqual(plain(await t.status({ kind: "docx", id: "a b" })), { exists: true, id: "p1", stale: false });
    assert.deepStrictEqual(plain(await t.status({ kind: "paper", id: "my paper" })), { exists: false, id: null, stale: false });
    assert.deepStrictEqual(fetch.calls.map((c) => c.url), ["/api/docs/a%20b/twin", "/api/papers/my%20paper/twin"]);
  },
  async create_then_open() {
    const { t, fetch } = make({
      "GET /api/docs/{id}/twin": () => ({ json: { exists: false, id: null, stale: false } }),
      "POST /api/docs/{id}/twin": () => ({ json: { id: "p9", notation: ["x"] } }),
      "GET /api/papers/{name}/twin": () => ({ json: { exists: true, id: null, stale: false } }),
      "POST /api/papers/{name}/twin": () => ({ json: { id: "d9" } }),
    });
    assert.deepStrictEqual(plain(await t.switchTo({ kind: "docx", id: "a" })), { open: { kind: "paper", id: "p9" }, made: true, notation: ["x"] });
    assert.deepStrictEqual(plain(await t.switchTo({ kind: "paper", id: "q" })), { open: { kind: "docx", id: "d9" }, made: true });
    assert.strictEqual(fetch.calls.filter((c) => c.method === "POST").length, 2);
    const t2 = make({ "GET /api/docs/{id}/twin": () => ({ json: { exists: true, id: "p2", stale: false } }) });
    assert.deepStrictEqual(plain(await t2.t.switchTo({ kind: "docx", id: "a" })), { open: { kind: "paper", id: "p2" }, made: false });
    assert.ok(!t2.fetch.calls.some((c) => c.method === "POST"));
  },
  async stale_asks() {
    const routes = {
      "GET /api/docs/{id}/twin": () => ({ json: { exists: true, id: "p2", stale: true } }),
      "POST /api/docs/{id}/twin": () => ({ json: { id: "p3", notation: [] } }),
    };
    const a = make(routes);
    assert.deepStrictEqual(plain(await a.t.switchTo({ kind: "docx", id: "a" })), { ask: "stale", twin: { id: "p2" } });
    assert.ok(!a.fetch.calls.some((c) => c.method === "POST"));
    const b = make(routes);
    const r = await b.t.switchTo({ kind: "docx", id: "a" }, { recreate: true });
    assert.deepStrictEqual(plain(r.open), { kind: "paper", id: "p3" });
    assert.deepStrictEqual(JSON.parse(b.fetch.calls.find((c) => c.method === "POST").body), { recreate: true });
  },
  // review 2026-12-01: an old conversion not listed yet (id null) that is stale is asked about too
  async stale_unlisted_asks() {
    const a = make({ "GET /api/docs/{id}/twin": () => ({ json: { exists: true, id: null, stale: true } }), "POST /api/docs/{id}/twin": () => ({ status: 409, json: { error: "原檔改過了" } }) });
    assert.deepStrictEqual(plain(await a.t.switchTo({ kind: "docx", id: "a" })), { ask: "stale", twin: { id: null } });
    assert.ok(!a.fetch.calls.some((c) => c.method === "POST"));
  },
  async settles_before_switch() {
    const order = [];
    const { t, fetch } = make({ "GET /api/docs/{id}/twin": () => (order.push("get"), { json: { exists: true, id: "p", stale: false } }) },
      async () => { await new Promise((r) => setTimeout(r, 10)); order.push("settled"); });
    await t.switchTo({ kind: "docx", id: "a" });
    assert.deepStrictEqual(order, ["settled", "get"]);
    assert.strictEqual(fetch.calls.length, 1);
  },
  async failure_stays() {
    const { t } = make({
      "GET /api/docs/{id}/twin": () => ({ json: { exists: false, id: null, stale: false } }),
      "POST /api/docs/{id}/twin": () => ({ status: 500, json: { error: "找不到 pandoc" } }),
    });
    assert.deepStrictEqual(plain(await t.switchTo({ kind: "docx", id: "a" })), { error: "找不到 pandoc" });
  },
};
(async () => {
  let bad = 0;
  for (const [n, f] of Object.entries(tests)) {
    try { await f(); console.log("ok   " + n); } catch (e) { bad++; console.log("FAIL " + n + "\n" + e.stack); }
  }
  process.exit(bad ? 1 : 0);
})();
