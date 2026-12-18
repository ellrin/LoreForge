const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

function selection(field, range) {
  const source = fs.readFileSync(path.join(__dirname, "../wordcount.js"), "utf8");
  const context = {
    state: { paper: {} },
    document: { activeElement: field, addEventListener() {} },
    addEventListener() {},
    $: () => ({ contains: node => !!node?.inside }),
    window: { getSelection: () => range },
  };
  return vm.runInNewContext(source.replace("return { button, count, summary, close };",
    "return { selectedWordCount };") + "\nPCWords.selectedWordCount()", context);
}

test("count only the highlighted part of a manuscript field", () => {
  const field = { matches: () => true, inside: true, value: "a 中文 test words end",
    selectionStart: 2, selectionEnd: 15 };
  const count = selection(field);
  assert.equal(count.c, 2);
  assert.equal(count.w, 2);
  assert.equal(selection({ ...field, selectionEnd: 2 }), null);
  assert.equal(selection({ ...field, inside: false }), null);
});

test("allow multiple paragraphs within the paper and ignore outside selections", () => {
  const range = { anchorNode: { inside: true }, focusNode: { inside: true },
    toString: () => "first line\nsecond $x$" };
  assert.equal(selection(null, range).w, 3);
  assert.equal(selection(null, { ...range, focusNode: {} }), null);
  assert.equal(selection(null, { ...range, anchorNode: {} }), null);
  assert.equal(selection(null, { ...range, isCollapsed: true }), null);
});
