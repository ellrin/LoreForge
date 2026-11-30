// node ui/docx/tests/outline.test.js — outline and word count logic against the fake engine.
"use strict";
const assert = require("node:assert/strict");
const { load, sleep } = require("./harness.js");

const doc = () => [{ style: "Heading 1", text: "Intro" }, { text: "Body text here." }, { style: "Heading 2", text: "Aim" }];
const setup = () => {
  const ctx = load(["fake-engine.js", "outline.js"]);
  const eng = ctx.window.PCDocxFake.create({ paragraphs: doc() });
  const renders = [];
  return { ctx, eng, renders, render: (items, cur) => renders.push({ items, cur }), O: ctx.window.PCDocxOutline };
};

(async () => {
  { // outline_debounced
    const { eng, renders, render, O } = setup();
    const b = O.bind(eng, render, { debounceMs: 40 });
    assert.equal(renders.length, 1);
    assert.deepEqual(renders[0].items.map((h) => h.text), ["Intro", "Aim"]);
    eng.type(0, "a"); eng.type(0, "b"); eng.type(2, "c");
    await sleep(15);
    eng.type(0, "d");
    await sleep(25);
    assert.equal(renders.length, 1, "still quiet-waiting");
    await sleep(50);
    assert.equal(renders.length, 2, "one render per burst");
    assert.equal(renders[1].items[0].text, "Introabd");
    b.stop();
    console.log("ok outline_debounced");
  }
  { // click_scrolls_current_follows
    const { eng, renders, render, O } = setup();
    const b = O.bind(eng, render, { debounceMs: 40 });
    b.click("p3");
    assert.equal(JSON.stringify(eng.calls.filter((c) => c[0] === "scrollTo")), '[["scrollTo","p3"]]');
    assert.equal(renders.at(-1).cur, "p3");
    const n = renders.length;
    eng.select(2, 0, 0);                       // current unchanged: no render
    assert.equal(renders.length, n);
    eng.scrollTo("p1"); eng.select(0, 0, 0);   // reader scrolled: follows
    assert.equal(renders.length, n + 1);
    assert.equal(renders.at(-1).cur, "p1");
    b.stop();
    console.log("ok click_scrolls_current_follows");
  }
  { // count_matches_rule
    const { ctx, O } = setup();
    const eng = ctx.window.PCDocxFake.create({ paragraphs: [{ text: "The model was trained." }, { text: "深度學習 model 2024, e-mail" }, { text: "" }] });
    const b = O.bind(eng, () => {});
    assert.equal(b.count(), 11);   // 4 + (4 CJK + model + 2024 + e-mail; a hyphen does not split, as in wordcount.js)
    assert.equal(O.words("日本語のテスト"), 7);
    assert.equal(O.words("한국어 word"), 4);
    assert.equal(O.words(""), 0);
    b.stop();
    console.log("ok count_matches_rule");
  }
  { // stop_detaches
    const { eng, renders, render, O } = setup();
    const b = O.bind(eng, render, { debounceMs: 30 });
    eng.type(0, "x");
    b.stop();
    await sleep(60);
    assert.equal(renders.length, 1, "pending timer cancelled");
    eng.type(0, "y"); eng.scrollTo("p3"); eng.select(2, 0, 0);
    await sleep(60);
    assert.equal(renders.length, 1, "listeners gone");
    console.log("ok stop_detaches");
  }
})().catch((e) => { console.error(e); process.exit(1); });
