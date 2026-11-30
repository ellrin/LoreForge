// node ui/docx/tests/find.test.js — find and replace logic against the fake editor.
"use strict";
const assert = require("node:assert/strict");
const { load, sleep } = require("./harness.js");

const paras = [{ text: "The model learns." }, { text: "A model and another model." }, { text: "No match here." }];
const setup = (caps, delayMs = 20) => {
  const ctx = load(["fake-engine.js", "find.js"]);
  const eng = ctx.window.PCDocxFake.create({ paragraphs: paras, caps });
  const renders = [];
  const f = ctx.window.PCDocxFind.bind(eng, (r) => renders.push(r), { delayMs });
  return { eng, f, renders };
};

(async () => {
  // find_next_prev
  {
    const { eng, f, renders } = setup();
    assert.equal(f.enabled, true);
    f.search("mod"); f.search("model"); f.search("Model");   // only the last query runs
    await sleep(60);
    assert.equal(eng.calls.filter((c) => c[0] === "find").length, 1);
    assert.equal(JSON.stringify(renders.at(-1)), JSON.stringify({ hits: 3, index: 0, q: "Model" }));
    assert.equal(eng.calls.filter((c) => c[0] === "gotoHit").at(-1)[1], "0:4");
    f.next(); assert.equal(renders.at(-1).index, 1);
    f.next(); f.next(); assert.equal(renders.at(-1).index, 0);   // wraps
    f.prev(); assert.equal(renders.at(-1).index, 2);             // wraps back
    f.search("MODEL", { matchCase: true }); await sleep(60);
    assert.equal(renders.at(-1).hits, 0);
    assert.equal(renders.at(-1).index, -1);
    assert.equal(f.next(), null);
    console.log("ok find_next_prev");
  }
  // replace_one_and_all_one_undo
  {
    const { eng, f, renders } = setup();
    f.search("model"); await sleep(60);
    f.next(); f.next();   // index 2, the last
    // the fake's replaceHit is a stub, so replace it by a real single edit for this test
    const real = eng.replaceHit;
    eng.replaceHit = (id, t) => { real(id, t); eng.type(1, ""); return true; };
    assert.equal(f.replace("net"), true);
    assert.equal(eng.calls.filter((c) => c[0] === "replaceHit").at(-1)[1], "1:20");
    assert.equal(renders.at(-1).index, 2);   // searched again, same index
    eng.replaceHit = real;
    const before = eng.paragraphs().map((p) => p.text);
    const undoable = eng.canUndo();
    const n = f.replaceAll("net");
    assert.equal(n, 3);
    assert.equal(JSON.stringify(renders.at(-1)), JSON.stringify({ hits: 0, index: -1, q: "model" }));
    assert.equal(eng.paragraphs()[1].text, "A net and another net.");
    eng.undo();   // one undo step restores all
    assert.deepEqual(eng.paragraphs().map((p) => p.text), before);
    assert.ok(undoable);
    console.log("ok replace_one_and_all_one_undo");
  }
  // disabled_without_caps
  {
    const { eng, f, renders } = setup({ find: false });
    assert.equal(f.enabled, false);
    for (const r of [f.search("model"), f.next(), f.prev(), f.replace("x"), f.replaceAll("x"), f.stop()]) assert.equal(r, null);
    await sleep(40);
    assert.equal(eng.calls.length, 0);
    assert.equal(renders.length, 0);
    console.log("ok disabled_without_caps");
  }
})().catch((e) => { console.error(e); process.exit(1); });
