"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const code = require("node:fs").readFileSync(require("node:path").join(__dirname, "../review.js"), "utf8");

test("改稿 opens the wizard and 討論草稿 at 修訂", () => {
  const src = code.match(/menuAt\(b, (\[\s*\["貼上審稿意見"[\s\S]*?\n {4}\])\)/)[1];
  const calls = [];
  const items = new Function("window", "PCDraft", `return ${src}`)(
    { PCRevisionWizard: { open: () => calls.push("wizard") } },
    { open: (o) => calls.push(o.step) },
  );
  items.forEach(([, run]) => run());
  assert.deepEqual(calls, ["wizard", "revise"]);
});
