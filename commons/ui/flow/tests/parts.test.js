"use strict";
const assert = require("node:assert/strict");
global.window = {};
require("../editor.js");
const { dslSetNodeParam: set, dslGetNodeParams: read } = window.LoreFlow._dsl;
const base = 'a: sample style=x\nb: sample style=x';
const key = 'part.6162.78.t0';
for (const value of ["", "Text", "007", "true", "first #1", 'ABC "XYZ"', "測試"]) {
  const changed = set(base, "a", key, value);
  assert.equal(read(changed, "a")[key], value);
  assert.equal(read(changed, "b")[key], undefined);
  assert.equal(set(changed, "a", key, null), base);
}
