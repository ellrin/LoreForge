// node L-Paper/ui/docx/tests/selection.test.js
"use strict";
const assert = require("node:assert/strict");
const { load } = require("./harness.js");

function setup(paragraphs) {
  const rec = { watched: [], quiet: 0 };
  const fakeSel = {
    watch: (o) => { rec.watched.push(o); },
    quiet: (fn) => { rec.quiet++; return fn(); },
  };
  const ctx = load(["fake-engine.js", "selection.js"], { LoreSelection: fakeSel });
  const engine = ctx.window.PCDocxFake.create({ paragraphs });
  const w = ctx.window.PCDocxSelection.watch({ engine, docId: "doc1" });
  return { engine, w, rec };
}
const P = [{ style: "Heading 1", text: "Intro" }, { style: "Heading 2", text: "Aim" }, { text: "First para." }, { text: "The model is good." }, { text: "Last para." }];

const tests = {
  gather_payload_shape() {
    const { engine, w, rec } = setup(P);
    assert.equal(rec.watched.length, 1);
    assert.equal(rec.watched[0].gather, w.gather);
    engine.select(3, 4, 9);   // "model"
    const p = w.gather();
    assert.equal(p.doc, "doc1");
    assert.equal(p.source, "Intro › Aim");
    assert.equal(p.text, "model");
    assert.ok(p.prefix.endsWith("The "));
    assert.ok(p.suffix.startsWith(" is good."));
    assert.equal(p.context, "First para.\nThe model is good.\nLast para.");
    assert.equal(p.scope, "paragraph");
    assert.ok(Array.isArray(p.keep) && p.keep.length === 0);   // (vm realm: no deepEqual)
  },
  no_selection_no_send() {
    const { engine, w } = setup(P);
    assert.equal(w.gather(), null);
    engine.select(3, 4, 4);
    assert.equal(w.gather(), null);
    engine.select(3, 3, 4);   // a single space
    assert.equal(w.gather(), null);
  },
  apply_one_undo_step() {
    const { engine, w } = setup(P);
    engine.select(3, 4, 9);
    w.gather();
    assert.equal(w.apply("system"), true);
    assert.equal(engine.paragraphs()[3].text, "The system is good.");
    w.undo();
    assert.equal(engine.paragraphs()[3].text, "The model is good.");
    assert.equal(engine.canUndo(), false);
  },
  apply_refuses_when_selection_moved() {
    const { engine, w } = setup(P);
    engine.select(3, 4, 9);
    w.gather();
    engine.select(3, 0, 3);
    assert.equal(w.apply("x"), "選取的文字已經變了，沒有套用");
    assert.equal(engine.paragraphs()[3].text, "The model is good.");
    engine.select(3, 4, 9);
    engine.fail.replaceSelection = new Error("boom");
    const log = console.error; console.error = () => {};
    assert.equal(w.apply("x"), "套用失敗");
    console.error = log;
  },
  undo_is_quiet() {
    const { engine, w, rec } = setup(P);
    engine.select(3, 4, 9);
    w.gather();
    w.apply("system");
    assert.equal(rec.quiet, 0);
    w.undo();
    assert.equal(rec.quiet, 1);
    w.redo();
    assert.equal(rec.quiet, 2);
    assert.equal(engine.paragraphs()[3].text, "The system is good.");
  },
};

let failed = 0;
for (const [name, fn] of Object.entries(tests)) {
  try { fn(); console.log("ok", name); } catch (e) { failed++; console.log("FAIL", name, e.message); }
}
process.exit(failed ? 1 : 0);
