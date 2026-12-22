"use strict";
const assert = require("node:assert/strict");
global.window = {};
require("../editor.js");
const { timelineRows, moveTimelinePoint } = window.LoreFlow._timeline;
const original = {
  points: [{time: "A"}],
  rows_after_v1: [{ points: [{time: "B"}, {time: "C", color: "444444"}], colors: ["112233","445566"] }],
};
const row = timelineRows(original)[1];
moveTimelinePoint(row, 1, 0);
assert.deepEqual(row.colors, ["445566","112233"]);
assert.equal(row.points[0].color, "444444");
moveTimelinePoint(row, 1, null);
assert.deepEqual(row.colors, ["445566"]);
assert.deepEqual(original.points, [{time: "A"}]);
const short = { points: [{}, {}, {}], colors: ["112233", "445566"] };
moveTimelinePoint(short, 1, 0);
assert.deepEqual(short.colors, ["112233","445566"]);
assert.deepEqual(timelineRows(short), [short]);
