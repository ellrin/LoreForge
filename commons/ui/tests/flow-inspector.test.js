// Selection changes must never require a new preview or change the saved diagram.
"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const source = require("node:fs").readFileSync(require("node:path").join(__dirname, "../flow/editor.js"), "utf8");
const { styleTarget, followSelection } = require("node:vm").runInNewContext(
  source.slice(source.indexOf("function styleTarget("), source.indexOf("function buildRight(")) +
  "\n({ styleTarget, followSelection })"
);

const initial = () => ({
  spec: Object.freeze({ dsl: "fig example" }), styleTarget: "", styleOpen: "colour",
  info: { nodes: [{ id: "a", label: "First" }], geom: {
    groups: [{ id: "a", title: "Set" }], edges: [{ key: "a>b", from: "a", to: "b" }]
  } }
});

test("the same selection survives refresh and clearing restores the previous figure section", () => {
  for (const open of [null, "layout", "legend", "lines", "colour"]) {
    const s = initial();
    s.styleOpen = open;
    s.selectedNode = "a";
    assert.equal(followSelection(s, styleTarget(s).key), true);
    assert.equal(s.styleOpen, "selection");
    s.styleOpen = null;
    assert.equal(followSelection(s, styleTarget(s).key), false);
    assert.equal(s.styleOpen, null);
    s.selectedNode = null;
    s.picked = "a>b";
    assert.equal(followSelection(s, styleTarget(s).key), true);
    assert.equal(s.styleOpen, "selection");
    s.picked = null;
    assert.equal(followSelection(s, ""), true);
    assert.equal(s.styleOpen, open);
  }
});
test("groups, edges and nodes have separate identities, even if IDs overlap", () => {
  const s = initial();
  assert.equal(styleTarget(s), null);
  assert.equal(styleTarget({ ...s, selectedGroup: "a" }).key, "group:a");
  assert.equal(styleTarget({ ...s, selectedNode: "a" }).key, "node:a");
  assert.equal(styleTarget({ ...s, picked: "a>b" }).name, "a → b");
});
test("stale selections never show controls on an invalid preview or timeline", () => {
  const s = initial();
  assert.equal(styleTarget({ ...s, selectedNode: "missing" }), null);
  s.selectedNode = "a";
  assert.equal(styleTarget({ ...s, info: null }), null);
  assert.equal(styleTarget({ ...s, spec: { timeline: {} } }), null);
  s.info.error = "invalid";
  assert.equal(styleTarget(s), null);
});
