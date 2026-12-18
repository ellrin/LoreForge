// node web/tests/inspector.test.js — contextual side-panel tab switching (`nextSideTab` in panels.js).
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const web = path.join(__dirname, "..");
const ctx = vm.createContext({
  console,
  Math,
  JSON,
  Map,
  Set,
  IntersectionObserver: class { observe() {} unobserve() {} },
  localStorage: { getItem: () => null, setItem: () => {} },
});
vm.runInContext(fs.readFileSync(path.join(web, "panels.js"), "utf8") + "\n;globalThis.nextSideTab = nextSideTab;", ctx);
const next = ctx.nextSideTab;

// 1. Selecting an object from empty canvas auto-switches to "fmt"
assert.equal(next("arr", "arr", "s1||", "s1|42|", true), "fmt");
assert.equal(next("page", "page", "s1||", "s1|42|", true), "fmt");
assert.equal(next("anim", "anim", "s1||", "s1|42|", true), "fmt");

// 2. While selection stays the same, a manual tab choice is respected
assert.equal(next("arr", "arr", "s1|42|", "s1|42|", true), "arr");
assert.equal(next("page", "page", "s1|42|", "s1|42|", true), "page");

// 3. Selecting a different object switches back to "fmt"
assert.equal(next("arr", "arr", "s1|42|", "s1|99|", true), "fmt");

// 4. Clearing selection while on "fmt" returns to the last slide-level tab
assert.equal(next("fmt", "arr", "s1|99|", "s1||", false), "arr");
assert.equal(next("fmt", "page", "s1|99|", "s1||", false), "page");

// 5. Clearing selection while already on a slide-level tab stays on that tab
assert.equal(next("anim", "anim", "s1|99|", "s1||", false), "anim");

console.log("ok");
