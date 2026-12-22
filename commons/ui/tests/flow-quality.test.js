// Run with node --test commons/ui/tests/flow-quality.test.js
"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const source = require("node:fs").readFileSync(require("node:path").join(__dirname, "../flow/editor.js"), "utf8");
const collect = require("node:vm").runInNewContext(
  source.slice(source.indexOf("function ptGrade("), source.indexOf("function renderQualityBar("))
    + "\ncollectQualityItems"
);
const block = (id, panel = "p") => ({ id, panel, module: "box" });
const graph = { nodes: [block("a"), block("b"), block("x"), block("legend", "other")],
  geom: { edges: [{ from: "a", to: "b" }] } };

test("a route can be clean while the printed labels are too small", () => {
  const r = { quality: { clean: true } };
  assert.equal(collect(r, 3.2)[0].kind, "err");
  assert.equal(collect(r, 5.5)[0].kind, "warn");
  assert.equal(collect(r, 7).length, 0);
  assert.equal(collect(r, null).length, 0);
});
test("only isolated blocks in connected panels link to the inspector", () => {
  const items = collect(graph, 7);
  assert.equal(items.length, 1);
  assert.equal(items[0].node, "x");
  assert.equal(collect({ ...graph, timeline: true }, 7).length, 0);
  assert.equal(collect({ ...graph, geom: { edges: [] } }, 7).length, 0);
});
test("brace members and targets have implicit connections", () => {
  const brace = { ...block("brace1"), module: "brace", params: { gathers: ["a", "x"], toward: "y" } };
  assert.equal(collect({ ...graph, nodes: [...graph.nodes, block("y"), brace] }, 7).length, 0);
});

test("bars reject blanks without shifting or rounding measurements", () => {
  const series = (values, id = "a") => ({ id, module: "chart", params: { chart: "bars", values } });
  const check = values => collect({ nodes: [series(values)] }, 7);
  for (const values of [[], [0, "", 1], [null], [-1], [false], [NaN], Array(13).fill(1)]) {
    assert.equal(check(values)[0].kind, "err");
  }
  assert.equal(check([0, 0.000002]).length, 0);
  assert.equal(collect({ nodes: [series([0.80135]), series([0.80136], "b")] }, 7).length, 0);
  const same = collect({ nodes: [series([2, 3, 2]), series([2, 3, 2], "b")] }, 7);
  assert.equal(same[0].node, "b");
  assert.equal(same[0].kind, "warn");
});

test("symbol checks have one entry point and retain their highest severity", () => {
  const list = (...levels) => collect({ notation_findings: levels.map(severity => ({ severity })) }, 8);
  assert.equal(list().length, 0);
  assert.equal(list("info", "info")[0].kind, "info");
  const mixed = list("info", "warning");
  assert.equal(mixed.length, 1);
  assert.equal(mixed[0].notation, true);
  assert.equal(mixed[0].kind, "warn");
  assert.equal(list("warning", "error")[0].kind, "err");
});

test("a stale notation suggestion never replaces another formula or merges with a suffix", () => {
  const bind = require("node:vm").runInNewContext(
    source.slice(source.indexOf("function bindRegistered("), source.indexOf("function collectQualityItems("))
      + "\nbindRegistered"
  );
  assert.equal(bind("$x$ and $y$", "y", "score"), "$x$ and @score");
  assert.equal(bind("$x$ and $z$", "y", "score"), "$x$ and $z$");
  assert.equal(bind("$x$ and $z$", "", "score"), "$x$ and $z$");
  assert.equal(bind("$\\theta$ / $x$", "\\theta", "param"), "@param / $x$");
  for (const label of ["$y$2", "$y$.old", "$y$:val", "$y$-t", "$y$_k", "$$y$$", "\\$y$"]) {
    assert.equal(bind(label, "y", "score"), label);
  }
});

test("a local reader reports suspicions, not certification, and expires on edit", () => {
  const summary = require("node:vm").runInNewContext(
    source.slice(source.indexOf("function reviewSummary("), source.indexOf("function collectQualityItems("))
      + "\nreviewSummary"
  );
  assert.equal(summary(null, false), "");
  assert.match(summary({issues: [], incomplete: true}, false), /不足/);
  assert.match(summary({issues: [{}]}, false), /1 項/);
  assert.match(summary({issues: []}, false), /未提出疑點/);
  assert.match(summary({issues: [{}]}, true), /已修改/);
});

test("narrative flags point to current nodes and replace legacy isolation hints", () => {
  const story = { findings: [{ node: "x", code: "isolated" }, { node: "a", code: "direction" },
    { node: "b", code: "separate" }, { node: "deleted", code: "isolated" }] };
  const r = { ...graph, story, quality: { clean: true } };
  const items = collect(r, 9);
  assert.equal(items.length, 3);
  assert.equal(items.map(it => it.node).join(","), "x,a,b");
  assert.ok(items.every(it => it.tag === "敘事" && it.kind === "warn"));
  assert.equal(collect({ ...r, story: { findings: [] } }, 9).length, 0);
  assert.equal(collect({ ...r, timeline: true }, 9).length, 0);
});

test("a clean route can still put a secondary source first", () => {
  const story = { findings: [{ node: "b", code: "precedence" }] };
  const items = collect({ ...graph, story, quality: { clean: true } }, 9);
  assert.equal(items.length, 1);
  assert.equal(items[0].node, "b");
  assert.match(items[0].text, /主輸入/);
});

test("route crossings and reversed targets have distinct reading hints", () => {
  assert.equal(collect(null,null).length,0);
  const quality = {clean:true, crossings:3, returns:["a","a","deleted"]};
  const r = {...graph, quality, story:{findings:[]}};
  const items=collect(r,9);
  assert.equal(items.length,2);
  assert.match(items[0].text,/3 處交叉/);
  assert.equal(items[1].node,"a");
  assert.equal(collect({...r,timeline:true},9).length,0);
  assert.equal(collect({...r,quality:{crossings:0,returns:[]}},9).length,0);
});
