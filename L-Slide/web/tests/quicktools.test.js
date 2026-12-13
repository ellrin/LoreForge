// node L-Slide/web/tests/quicktools.test.js — unit tests for timeline presets (#5),
// smart spacing guides (#8), and format painter (#9) in quicktools.js.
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
  structuredClone,
});
vm.runInContext(
  fs.readFileSync(path.join(web, "quicktools.js"), "utf8") +
    "\n;globalThis.buildTimelinePreset = buildTimelinePreset;" +
    "\n;globalThis.computeSpacingGuides = computeSpacingGuides;" +
    "\n;globalThis.extractStyle = extractStyle;" +
    "\n;globalThis.buildApplyStyleOps = buildApplyStyleOps;",
  ctx
);

const { buildTimelinePreset, computeSpacingGuides, extractStyle, buildApplyStyleOps } = ctx;

const mockStyle = {
  palette: {
    colors: { ink: "1F2937", accent: "2563EB", surface: "F8FAFC" },
    tints: { neutral: { hex: "F1F5F9", meaning: "card" } },
  },
  tags: {
    body: { font: "Noto Sans TC", size: 16, bold: false, color: "1F2937" },
    title: { font: "Noto Sans TC", size: 24, bold: true, color: "111827" },
  },
  emphasis: {
    strong: { bold: true, color: "2563EB" },
  },
  arrows: {
    default: { color: "1F2937", width_pt: 1.5, dash: "solid", tail: "triangle" },
  },
};

const tagLook = (tag, em) => {
  const t = mockStyle.tags[tag];
  if (!t) return null;
  const l = { font: t.font, ea_font: t.font, size: t.size, bold: !!t.bold, color: t.color };
  if (em && mockStyle.emphasis[em]) {
    l.color = mockStyle.emphasis[em].color;
    l.bold = l.bold || !!mockStyle.emphasis[em].bold;
  }
  return l;
};

const presetEnv = {
  size: { w: 12192000, h: 6858000 },
  style: mockStyle,
  startId: 100,
  defaultTag: "body",
  tagLook,
  defaultFill: { kind: "solid", color: "F1F5F9" },
  defaultLine: { color: "1F2937", width_pt: 1, dash: "solid", head: "none", tail: "none" },
  inkColor: "1F2937",
  palette: [{ hex: "1F2937" }, { hex: "2563EB" }, { hex: "F1F5F9" }],
};

// 1. Timeline preset schema validity for all 3 kinds
for (const kind of ["steps", "cards", "ring"]) {
  const objs = buildTimelinePreset(kind, 4, presetEnv);
  assert.ok(objs.length >= 7, `${kind}: has shapes and connectors`);
  const ids = new Set(objs.map((o) => o.id));
  assert.equal(ids.size, objs.length, `${kind}: unique ids`);
  for (const o of objs) {
    assert.ok(Number.isInteger(o.id) && o.id > 100, `${kind}: id > startId`);
    assert.ok(typeof o.name === "string" && o.name.length > 0, `${kind}: name`);
    assert.ok(o.frame && Number.isFinite(o.frame.x) && Number.isFinite(o.frame.y), `${kind}: frame coords`);
    assert.ok(o.frame.w >= 0 && o.frame.h >= 0 && o.frame.rot === 0, `${kind}: frame dims`);
    if (o.type === "shape") {
      assert.ok(o.geom && typeof o.geom.prst === "string", `${kind}: shape geom.prst`);
      assert.ok(o.fill && o.fill.kind === "solid", `${kind}: shape solid fill`);
      assert.ok(o.line && typeof o.line.color === "string", `${kind}: shape line`);
      assert.ok(o.text && Array.isArray(o.text.paras) && o.text.paras.length >= 1, `${kind}: shape text`);
      for (const p of o.text.paras) {
        assert.ok(p.end && p.end.font === "Noto Sans TC", `${kind}: para end look`);
        for (const r of p.runs) {
          assert.equal(r.kind, "text");
          assert.equal(r.tag, "body");
          assert.equal(r.look.size, 16);
        }
      }
    } else if (o.type === "connector") {
      assert.equal(o.geom, "straightConnector1");
      assert.ok(o.line && o.line.color === "1F2937", `${kind}: connector line color`);
      if (o.start) assert.ok(ids.has(o.start.id) && Number.isInteger(o.start.site), `${kind}: glued start valid`);
      if (o.end) assert.ok(ids.has(o.end.id) && Number.isInteger(o.end.site), `${kind}: glued end valid`);
    } else {
      assert.fail(`unexpected type ${o.type}`);
    }
  }
}

// Specific structural checks
const stepsObjs = buildTimelinePreset("steps", 4, presetEnv);
assert.equal(stepsObjs.filter((o) => o.type === "shape").length, 4);
assert.equal(stepsObjs.filter((o) => o.type === "connector").length, 3);
assert.ok(stepsObjs.filter((o) => o.type === "connector").every((c) => c.line.tail === "triangle" && c.start && c.end));

const cardsObjs = buildTimelinePreset("cards", 4, presetEnv);
assert.equal(cardsObjs.filter((o) => o.type === "shape").length, 8); // 4 dots + 4 cards
assert.equal(cardsObjs.filter((o) => o.type === "connector").length, 5); // 1 axis + 4 stems

const ringObjs = buildTimelinePreset("ring", 4, presetEnv);
const ringCards = ringObjs.filter((o) => o.type === "shape" && o.geom.prst === "roundRect");
assert.equal(ringCards.length, 4);
assert.ok(ringCards[0].frame.y < ringCards[1].frame.y, "ring alternates above/below axis");
assert.ok(ringCards[2].frame.y < ringCards[3].frame.y, "ring alternates above/below axis");

// 2. Format painter: extractStyle + buildApplyStyleOps
const srcShape = {
  id: 1,
  type: "shape",
  fill: { kind: "solid", color: "2563EB" },
  line: { color: "1F2937", width_pt: 2.25, dash: "dash", head: "none", tail: "none" },
  text: {
    paras: [{ align: "l", runs: [{ kind: "text", text: "標題", tag: "title", em: "strong", look: tagLook("title", "strong") }], end: tagLook("title", null) }],
  },
};
const copied = extractStyle(srcShape);
assert.equal(copied.fill.color, "2563EB");
assert.equal(copied.line.width_pt, 2.25);
assert.equal(copied.tag, "title");
assert.equal(copied.em, "strong");

const dstShape = {
  id: 2,
  type: "shape",
  fill: { kind: "solid", color: "F1F5F9" },
  line: { color: "1F2937", width_pt: 1, dash: "solid", head: "none", tail: "none" },
  text: {
    paras: [{ align: "l", runs: [{ kind: "text", text: "內文", tag: "body", em: null, look: tagLook("body", null) }], end: tagLook("body", null) }],
  },
};
const dstConn = {
  id: 3,
  type: "connector",
  line: { color: "1F2937", width_pt: 1, dash: "solid", head: "none", tail: "triangle" },
};
const ops = buildApplyStyleOps([dstShape, dstConn, { id: 4, type: "locked" }], copied, { slide: "s1", style: mockStyle, tagLook });
assert.equal(ops.length, 4, "3 ops for shape (fill, line, text) + 1 op for connector line; locked skipped");
const textOp = ops.find((op) => op.id === 2 && op.path === "/text");
assert.equal(textOp.value.paras[0].runs[0].tag, "title");
assert.equal(textOp.value.paras[0].runs[0].em, "strong");
assert.equal(textOp.value.paras[0].runs[0].look.size, 24);
assert.equal(textOp.value.paras[0].runs[0].look.color, "2563EB");
const connOp = ops.find((op) => op.id === 3 && op.path === "/line");
assert.equal(connOp.value.width_pt, 2.25);
assert.equal(connOp.value.dash, "dash");
assert.equal(connOp.value.tail, "triangle", "preserves connector arrowhead when copying from shape");

// 3. Smart spacing guides (#8)
const CM = 360000;
const tol = 50000;
// Horizontal extension: A at x=0..1000000, B at x=1360000..2360000 (gap = 1cm = 360000).
// Moving C near x=2720000 (+20000 off) should snap dx=-20000 and emit 2 h-guides with cm=1.
const othersH = [
  { x: 0, y: 1000000, w: 1000000, h: 600000 },
  { x: 1000000 + CM, y: 1000000, w: 1000000, h: 600000 },
];
const movingH = { x: 2000000 + 2 * CM + 20000, y: 1000000, w: 1000000, h: 600000 };
const spH = computeSpacingGuides(movingH, othersH, tol);
assert.equal(spH.dx, -20000, "snaps horizontally to exact equal gap");
assert.equal(spH.guides.length, 2);
assert.ok(spH.guides.every((g) => g.spacing && g.axis === "h" && g.cm === 1));

// Horizontal centered between two objects
const othersMid = [
  { x: 0, y: 1000000, w: 1000000, h: 600000 },
  { x: 2000000 + 2 * CM, y: 1000000, w: 1000000, h: 600000 },
];
const movingMid = { x: 1000000 + CM - 15000, y: 1000000, w: 1000000, h: 600000 };
const spMid = computeSpacingGuides(movingMid, othersMid, tol);
assert.equal(spMid.dx, 15000, "snaps centered between two neighbors");
assert.equal(spMid.guides.length, 2);
assert.equal(spMid.guides[0].cm, 1);

// Vertical extension: gap = 2cm = 720000
const othersV = [
  { x: 500000, y: 0, w: 800000, h: 500000 },
  { x: 500000, y: 500000 + 2 * CM, w: 800000, h: 500000 },
];
const movingV = { x: 500000, y: 1000000 + 4 * CM - 12000, w: 800000, h: 500000 };
const spV = computeSpacingGuides(movingV, othersV, tol);
assert.equal(spV.dy, 12000, "snaps vertically to exact equal gap");
assert.equal(spV.guides.length, 2);
assert.ok(spV.guides.every((g) => g.spacing && g.axis === "v" && g.cm === 2));

// Out of tolerance -> no snap
const farMoving = { x: 2000000 + 2 * CM + 200000, y: 1000000, w: 1000000, h: 600000 };
const spNone = computeSpacingGuides(farMoving, othersH, tol);
assert.equal(spNone.dx, 0);
assert.equal(spNone.guides.length, 0);

console.log("quicktools.test.js ok");
