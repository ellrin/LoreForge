"use strict";
const test = require("node:test");
const assert = require("node:assert");

const PCDiffView = require("../diffview.js");
const PCPdfPreview = require("../pdfpreview.js");
const PCAssetSync = require("../assetsync.js");

// ── #9 Visual Diff Engine ──

test("#9 diffText handles identical, added, deleted, and mixed LaTeX/CJK text", () => {
  assert.deepStrictEqual(PCDiffView.diffText("", ""), []);
  assert.deepStrictEqual(PCDiffView.diffText("same", "same"), [{ kind: "same", text: "same" }]);
  assert.deepStrictEqual(PCDiffView.diffText("", "new"), [{ kind: "add", text: "new" }]);
  assert.deepStrictEqual(PCDiffView.diffText("old", ""), [{ kind: "del", text: "old" }]);

  const chunks = PCDiffView.diffText("We propose a fast model.", "We propose an accurate fast model.");
  const rebuiltOld = chunks.filter((c) => c.kind !== "add").map((c) => c.text).join("");
  const rebuiltNew = chunks.filter((c) => c.kind !== "del").map((c) => c.text).join("");
  assert.strictEqual(rebuiltOld, "We propose a fast model.");
  assert.strictEqual(rebuiltNew, "We propose an accurate fast model.");
  assert.ok(chunks.some((c) => c.kind === "add" && c.text.includes("accurate")));

  const cjk = PCDiffView.diffText("這是初稿段落。", "這是修訂後段落。");
  assert.strictEqual(cjk.filter((c) => c.kind !== "add").map((c) => c.text).join(""), "這是初稿段落。");
  assert.strictEqual(cjk.filter((c) => c.kind !== "del").map((c) => c.text).join(""), "這是修訂後段落。");
  assert.ok(cjk.some((c) => c.kind === "del" && c.text.includes("初稿")));
  assert.ok(cjk.some((c) => c.kind === "add" && c.text.includes("修訂後")));
});

test("#9 computeSectionDiffs aligns sections by file and reports changed paragraphs", () => {
  const oldSecs = [
    { file: "01-intro.tex", title: "Introduction", paragraphs: ["Alpha paragraph.", "Beta paragraph."] },
    { file: "02-method.tex", title: "Method", paragraphs: ["Old method."] },
  ];
  const curSecs = [
    { file: "01-intro.tex", title: "Introduction", paragraphs: ["Alpha paragraph.", "Beta revised."] },
    { file: "02-method.tex", title: "Method", paragraphs: ["Old method.", "Added paragraph."] },
  ];
  const diff = PCDiffView.computeSectionDiffs(oldSecs, curSecs);
  assert.strictEqual(diff.totalChanged, 2);
  assert.strictEqual(diff.sections[0].changedCount, 1);
  assert.strictEqual(diff.sections[0].paragraphs[0].changed, false);
  assert.strictEqual(diff.sections[0].paragraphs[1].changed, true);
  assert.strictEqual(diff.sections[1].changedCount, 1);
  assert.strictEqual(diff.sections[1].paragraphs[1].oldText, null);
  assert.strictEqual(diff.sections[1].paragraphs[1].newText, "Added paragraph.");
});

// ── #4 Inline PDF Preview State, URL, Section Sync & Errors ──

test("#4 buildPdfUrl and estimateSectionPage produce valid preview URLs and page estimates", () => {
  const url = PCPdfPreview.buildPdfUrl("my paper", { page: 3, zoom: 115, version: 2 });
  assert.strictEqual(url, "/api/papers/my%20paper/export/file?kind=pdf&v=2#page=3&zoom=115");

  const destUrl = PCPdfPreview.buildPdfUrl("demo", { nameddest: "section.2", zoom: 100 });
  assert.strictEqual(destUrl, "/api/papers/demo/export/file?kind=pdf#nameddest=section.2&zoom=100");

  const secs = [
    { title: "Intro", paragraphs: ["a".repeat(2000)] },
    { title: "Method", paragraphs: ["b".repeat(2000)] },
    { title: "Results", paragraphs: ["c".repeat(2000)] },
  ];
  assert.strictEqual(PCPdfPreview.estimateSectionPage(secs, 0, 6), 1);
  assert.strictEqual(PCPdfPreview.estimateSectionPage(secs, 1, 6), 3);
  assert.strictEqual(PCPdfPreview.estimateSectionPage(secs, 2, 6), 5);
});

test("#4 createPreviewController manages zoom bounds, compile states, and errors", () => {
  const ctrl = PCPdfPreview.createPreviewController();
  assert.strictEqual(ctrl.getState().open, false);
  assert.strictEqual(ctrl.toggle().open, true);

  assert.strictEqual(ctrl.zoomIn(), 115);
  assert.strictEqual(ctrl.zoomReset(), 100);
  for (let i = 0; i < 10; i++) ctrl.zoomOut();
  assert.strictEqual(ctrl.getState().zoom, 50);
  for (let i = 0; i < 20; i++) ctrl.zoomIn();
  assert.strictEqual(ctrl.getState().zoom, 200);

  ctrl.setCompiling();
  assert.strictEqual(ctrl.getState().status, "compiling");

  ctrl.setReady(8);
  assert.strictEqual(ctrl.getState().status, "ready");
  assert.strictEqual(ctrl.getState().totalPages, 8);
  assert.strictEqual(ctrl.getState().version, 1);

  ctrl.setNotCompiled();
  assert.strictEqual(ctrl.getState().status, "not_compiled");

  ctrl.setError(new Error("Failed to fetch"));
  assert.strictEqual(ctrl.getState().status, "error");
  assert.strictEqual(ctrl.getState().error.title, "無法連線至伺服器");

  const texErr = PCPdfPreview.formatCompileError({
    ok: false,
    errors: [{ file: "sections/02-method.tex", line: 14, message: "Undefined control sequence", hint: "指令拼錯" }],
  });
  assert.strictEqual(texErr.title, "編譯發現 1 項錯誤");
  assert.ok(texErr.details[0].includes("sections/02-method.tex:L14"));
  assert.ok(texErr.details[0].includes("指令拼錯"));
});

// ── #5 Figure Spec Scanning & Asset Sync Evaluation ──

test("#5 scanPaperFigures and evaluateAssetStatus classify plot/flow/static and detect stale specs", () => {
  const secs = [
    {
      title: "Method",
      paragraphs: [
        [
          "\\begin{figure}[t]",
          "  \\includegraphics[width=0.8\\linewidth]{figures/arch}",
          "  \\caption{System architecture}",
          "  \\label{fig:arch}",
          "\\end{figure}",
        ].join("\n"),
        "\\includegraphics{figures/curve.pdf}",
        "% \\includegraphics{figures/commented.pdf}",
      ],
    },
  ];
  const figs = PCAssetSync.scanPaperFigures(secs);
  assert.strictEqual(figs.length, 2);
  assert.strictEqual(figs[0].file, "figures/arch.pdf");
  assert.strictEqual(figs[0].label, "fig:arch");
  assert.strictEqual(figs[0].caption, "System architecture");
  assert.strictEqual(figs[1].file, "figures/curve.pdf");

  const flowAsset = PCAssetSync.evaluateAssetStatus(
    figs[0],
    null,
    { dsl: "fig arch\nA -> B" },
    { specMtime: 2000, imageMtime: 1000 },
  );
  assert.strictEqual(flowAsset.kind, "flow");
  assert.strictEqual(flowAsset.stale, true);
  assert.strictEqual(flowAsset.exportPayload.kind, "lore-flow");
  assert.strictEqual(flowAsset.exportPayload.source_app, "L-Paper");

  const plotAsset = PCAssetSync.evaluateAssetStatus(
    figs[1],
    { panels: [{ type: "line" }], caption: "Loss curve" },
    null,
    { specMtime: 1000, imageMtime: 2000 },
  );
  assert.strictEqual(plotAsset.kind, "plot");
  assert.strictEqual(plotAsset.stale, false);
  assert.strictEqual(plotAsset.exportPayload.kind, "lore-plot");

  const staticAsset = PCAssetSync.evaluateAssetStatus(figs[1], null, null);
  assert.strictEqual(staticAsset.kind, "static");
  assert.strictEqual(staticAsset.exportPayload, null);
});

// ── #10 Word / OMML Bidirectional Structure Readiness ──

test("#10 analyzeWordSyncReadiness counts math, flags unknown OMML macros & broken refs", () => {
  const secs = [
    {
      title: "Method",
      paragraphs: [
        "Inline math $\\alpha + \\vw + \\myCustomOp{x}$ and citation \\cite{smith2024}.",
        "\\begin{equation}\\frac{\\partial L}{\\partial \\theta} = \\unknownMacro(x)\\label{eq:grad}\\end{equation}",
        "See Eq.~\\eqref{eq:grad}, missing \\ref{fig:nope}, hardcoded Fig. 3, and empty \\cite{}.",
      ],
    },
  ];

  // Register \vw as a known lore-notation macro; \myCustomOp and \unknownMacro remain unregistered
  const report = PCAssetSync.analyzeWordSyncReadiness(secs, { "\\vw": "\\boldsymbol{w}" });
  assert.strictEqual(report.stats.inlineMath, 1);
  assert.strictEqual(report.stats.displayMath, 1);
  assert.strictEqual(report.stats.totalMath, 2);
  assert.strictEqual(report.stats.labels, 1);
  assert.strictEqual(report.stats.refs, 2);
  assert.strictEqual(report.stats.cites, 1);
  assert.deepStrictEqual(report.stats.unsupportedMacros.sort(), ["\\myCustomOp", "\\unknownMacro"]);
  assert.strictEqual(report.ready, false);
  assert.strictEqual(report.hasErrors, true);

  const cats = report.findings.map((f) => f.category);
  assert.ok(cats.includes("omml_macro"));
  assert.ok(cats.includes("word_ref"));
  assert.ok(cats.includes("word_hardcoded"));
  assert.ok(cats.includes("word_cite"));
});

test("#10 analyzeWordSyncReadiness reports ready=true for a clean paper", () => {
  const cleanSecs = [
    {
      title: "Results",
      paragraphs: [
        "We compute $\\alpha = \\vw^\\top x$ in \\eqref{eq:main} \\citep{lee2025}.",
        "\\begin{equation}y = \\sum_{i=1}^n \\vw_i x_i\\label{eq:main}\\end{equation}",
      ],
    },
  ];
  const report = PCAssetSync.analyzeWordSyncReadiness(cleanSecs, { "\\vw": "\\boldsymbol{w}" });
  assert.strictEqual(report.ready, true);
  assert.strictEqual(report.hasErrors, false);
  assert.strictEqual(report.findings.length, 0);
  assert.strictEqual(report.stats.totalMath, 2);
});
