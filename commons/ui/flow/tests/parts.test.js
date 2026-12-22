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
const boxes = 'a: box "Source" small w=92\nb: label "Caption" text_pt=9';
const resized = set(boxes, "a", "text_pt", 13.5);
assert.equal(Number(read(resized, "a").text_pt), 13.5);
assert.equal(Number(read(resized, "b").text_pt), 9);
assert.equal(set(resized, "a", "text_pt", null), boxes);
const cleared = window.LoreFlow._dsl.dslClearNodeStyle(resized, "a");
assert.equal(read(cleared, "a").text_pt, undefined);
assert.equal(Number(read(cleared, "a").w), 92);
assert.equal(Number(read(cleared, "b").text_pt), 9);
const titled = set(base, "a", key, "Revised title");
const specific = set(titled, "a", key + ".pt", 16.5);
assert.equal(Number(read(specific, "a")[key + ".pt"]), 16.5);
assert.equal(read(specific, "a")[key], "Revised title");
assert.equal(read(specific, "b")[key + ".pt"], undefined);
assert.equal(set(specific, "a", key + ".pt", null), titled);
