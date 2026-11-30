// node L-Paper/ui/docx/tests/print.test.js — the print page flags ready only after the document is loaded.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { load, fakeFetch, sleep } = require("./harness.js");

const fakeDoc = () => ({ documentElement: { dataset: {} }, fonts: { ready: Promise.resolve() } });

(async () => {
  // ready_after_load
  {
    const fetch = fakeFetch({ "GET /api/docs/{id}/file": () => ({ body: new Uint8Array([1, 2, 3]) }) });
    const ctx = load(["fake-engine.js", "print.js"]);
    const eng = ctx.window.PCDocxFake.create({ paragraphs: [{ text: "Hi" }] });
    let release;
    const gate = new Promise((r) => (release = r));
    const realLoad = eng.load;
    eng.load = async (b, o) => { await gate; return realLoad(b, o); };
    const doc = fakeDoc();
    const p = ctx.window.PCDocxPrint.run({ engine: eng, fetch, id: "a1", doc });
    await sleep(120);
    assert.equal(doc.documentElement.dataset.ready, undefined, "not ready before load resolves");
    release();
    await p;
    assert.equal(doc.documentElement.dataset.ready, "1");
    assert.equal(fetch.calls[0].url, "/api/docs/a1/file");
    const l = eng.calls.find((c) => c[0] === "load");
    assert.equal(l[2].readOnly, true);
    assert.deepEqual([...l[1]], [1, 2, 3]);
  }
  // error_marked
  {
    const ctx = load(["fake-engine.js", "print.js"]);
    const eng = ctx.window.PCDocxFake.create();
    const doc = fakeDoc();
    await ctx.window.PCDocxPrint.run({ engine: eng, fetch: fakeFetch({}), id: "x", doc });
    assert.equal(doc.documentElement.dataset.ready, "error");
    assert.match(doc.documentElement.dataset.error, /404/);
    const fetch = fakeFetch({ "GET /api/docs/{id}/file": () => ({ body: new Uint8Array([1]) }) });
    eng.fail.load = new Error("bad docx");
    const doc2 = fakeDoc();
    await ctx.window.PCDocxPrint.run({ engine: eng, fetch, id: "x", doc: doc2 });
    assert.equal(doc2.documentElement.dataset.ready, "error");
    assert.equal(doc2.documentElement.dataset.error, "bad docx");
  }
  // page_shape
  {
    const html = fs.readFileSync(path.join(__dirname, "..", "print.html"), "utf8");
    const refs = [...html.matchAll(/(?:src|href)="([^"]+)"/g)].map((m) => m[1]);
    assert.deepEqual(refs, ["../vendor/docx-engine/style.css", "../vendor/docx-engine/superdoc.min.js", "engine.js", "print.js"]);
    assert.ok(html.includes("default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; connect-src 'self'; img-src 'self' data: blob:; font-src 'self' data:; style-src 'self' 'unsafe-inline'; worker-src 'self' blob:"));
    assert.match(html, /Content-Security-Policy/);
    assert.match(html, /@page\s*{\s*margin:\s*0/);
    assert.match(html, /background:\s*#fff/);
  }
  console.log("print tests ok");
})().catch((e) => { console.error(e); process.exit(1); });
