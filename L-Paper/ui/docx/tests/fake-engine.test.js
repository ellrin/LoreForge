// node ui/docx/tests/fake-engine.test.js — the test double behaves like the contract says.
"use strict";
const assert = require("node:assert/strict");
const { load } = require("./harness.js");

(async () => {
  const ctx = load(["fake-engine.js"]);
  const eng = ctx.window.PCDocxFake.create({ paragraphs: [{ style: "Heading 1", text: "Intro" }, { style: "Heading 2", text: "Aim" }, { text: "The model was trained." }] });
  await eng.load(new Uint8Array([1]));
  assert.equal(eng.selection(), null);
  eng.select(2, 4, 9);
  const s = eng.selection();
  assert.equal(s.text, "model");
  assert.deepEqual([...s.headings], ["Intro", "Aim"]);
  assert.equal(eng.dirty(), false);
  assert.ok(eng.replaceSelection("network"));
  assert.equal(eng.paragraphs()[2].text, "The network was trained.");
  assert.ok(eng.dirty());
  eng.undo();
  assert.equal(eng.paragraphs()[2].text, "The model was trained.");
  assert.equal(eng.dirty(), false);
  assert.deepEqual(eng.outline().map((h) => h.level), [1, 2]);
  assert.equal(eng.find("the").length, 1);
  assert.throws(() => eng.changes(), /不支援/);
  eng.fail.exportDocx = new Error("boom");
  assert.throws(() => eng.exportDocx(), /boom/);
  console.log("fake-engine: ok");
})().catch((e) => { console.error(e); process.exit(1); });
