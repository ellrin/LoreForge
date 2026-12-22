"use strict";
const test = require("node:test");
const assert = require("node:assert");

const PCInspector = require("../inspector.js");
const PCAutocomplete = require("../autocomplete.js");
const PCPreflight = require("../preflight.js");

// ── #1 Figure / Table / Equation Parsing & Patching ──

test("#1 detectBlockKind identifies figure, table, equation, and plain prose", () => {
  assert.strictEqual(PCInspector.detectBlockKind("\\begin{figure}[t]\n\\end{figure}"), "figure");
  assert.strictEqual(PCInspector.detectBlockKind("\\begin{figure*}[htbp]\n\\end{figure*}"), "figure");
  assert.strictEqual(PCInspector.detectBlockKind("\\begin{table}[htbp]\n\\end{table}"), "table");
  assert.strictEqual(PCInspector.detectBlockKind("\\begin{equation}\nE = mc^2\n\\end{equation}"), "equation");
  assert.strictEqual(PCInspector.detectBlockKind("\\begin{align*}\na &= b\n\\end{align*}"), "equation");
  assert.strictEqual(PCInspector.detectBlockKind("Plain paragraph prose with $x=1$."), null);
});

test("#1 parseFigure and patchFigure handle width, placement, nested caption, and label", () => {
  const fig = [
    "\\begin{figure}[t]",
    "  \\centering",
    "  \\includegraphics[width=0.75\\linewidth]{figs/arch.pdf}",
    "  \\caption{Overview of \\textbf{LoreForge} ($n=5$).}",
    "  \\label{fig:arch}",
    "\\end{figure}",
  ].join("\n");

  const parsed = PCInspector.parseFigure(fig);
  assert.strictEqual(parsed.width, "0.75");
  assert.strictEqual(parsed.widthUnit, "\\linewidth");
  assert.strictEqual(parsed.placement, "t");
  assert.strictEqual(parsed.caption, "Overview of \\textbf{LoreForge} ($n=5$).");
  assert.strictEqual(parsed.label, "fig:arch");
  assert.strictEqual(parsed.file, "figs/arch.pdf");

  const patched = PCInspector.patchFigure(fig, {
    width: "0.9",
    widthUnit: "\\textwidth",
    placement: "htbp",
    caption: "Updated \\emph{architecture} diagram.",
    label: "fig:arch-v2",
  });
  const reparsed = PCInspector.parseFigure(patched);
  assert.strictEqual(reparsed.width, "0.9");
  assert.strictEqual(reparsed.widthUnit, "\\textwidth");
  assert.strictEqual(reparsed.placement, "htbp");
  assert.strictEqual(reparsed.caption, "Updated \\emph{architecture} diagram.");
  assert.strictEqual(reparsed.label, "fig:arch-v2");
});

test("#1 parseTableMeta and patchTableMeta detect booktabs and update metadata", () => {
  const tbl = [
    "\\begin{table}[t]",
    "  \\centering",
    "  \\caption{Main results}",
    "  \\label{tab:main}",
    "  \\begin{tabular}{lr}",
    "    \\toprule",
    "    Method & Score \\\\",
    "    \\midrule",
    "    Ours & 95.1 \\\\",
    "    \\bottomrule",
    "  \\end{tabular}",
    "\\end{table}",
  ].join("\n");

  const info = PCInspector.parseTableMeta(tbl);
  assert.strictEqual(info.placement, "t");
  assert.strictEqual(info.caption, "Main results");
  assert.strictEqual(info.label, "tab:main");
  assert.strictEqual(info.booktabs, true);

  const patched = PCInspector.patchTableMeta(tbl, {
    placement: "htbp",
    caption: "Ablation study",
    label: "tab:ablation",
  });
  const after = PCInspector.parseTableMeta(patched);
  assert.strictEqual(after.placement, "htbp");
  assert.strictEqual(after.caption, "Ablation study");
  assert.strictEqual(after.label, "tab:ablation");
  assert.strictEqual(after.booktabs, true);
});

test("#1 parseEquation and patchEquation handle existing and newly added labels", () => {
  const eqNoLabel = "\\begin{equation}\n  y = Wx + b\n\\end{equation}";
  assert.strictEqual(PCInspector.parseEquation(eqNoLabel).label, "");
  const added = PCInspector.patchEquation(eqNoLabel, { label: "eq:linear" });
  assert.strictEqual(PCInspector.parseEquation(added).label, "eq:linear");
  const updated = PCInspector.patchEquation(added, { label: "eq:affine" });
  assert.strictEqual(PCInspector.parseEquation(updated).label, "eq:affine");
});

// ── #2 Word Count & Budget Calculation ──

test("#2 countWords counts English words and CJK characters while stripping LaTeX & math", () => {
  const mixed = "We propose \\textbf{LoreForge}, a fast editor with $x = y + 1$. 這是中文測試。 % comment ignored";
  const r = PCInspector.countWords(mixed);
  // English: We, propose, LoreForge, a, fast, editor, with => 7 words
  // CJK: 這是中文測試 => 6 chars
  assert.strictEqual(r.words, 7);
  assert.strictEqual(r.cjk, 6);
  assert.strictEqual(r.total, 13);
});

test("#2 computeBudget totals sections and flags over-budget", () => {
  const secs = [
    { title: "Intro", paragraphs: ["One two three four five."] },
    { title: "Method", paragraphs: ["中文六個字測試"] },
  ];
  const under = PCInspector.computeBudget(secs, { total: 20 });
  assert.strictEqual(under.total, 12);
  assert.strictEqual(under.pct, 60);
  assert.strictEqual(under.over, false);

  const over = PCInspector.computeBudget(secs, { total: 10 });
  assert.strictEqual(over.over, true);
  assert.strictEqual(over.pct, 120);
});

// ── #3 Autocomplete Trigger, Extraction & Replacement ──

test("#3 detectTrigger detects \\ref, \\eqref, \\cite, multi-key \\citep, and \\macro", () => {
  const tRef = PCAutocomplete.detectTrigger("As shown in Fig.~\\ref{fig:ab", 28);
  assert.deepStrictEqual(tRef, { kind: "ref", cmd: "ref", prefix: "fig:ab", start: 22 });

  const tEq = PCAutocomplete.detectTrigger("See \\eqref{eq:", 14);
  assert.deepStrictEqual(tEq, { kind: "ref", cmd: "eqref", prefix: "eq:", start: 11 });

  const tCite = PCAutocomplete.detectTrigger("Prior work \\citep{smith2020, lee", 32);
  assert.deepStrictEqual(tCite, { kind: "cite", cmd: "citep", prefix: "lee", start: 29 });

  const tMacro = PCAutocomplete.detectTrigger("Let \\alp", 8);
  assert.deepStrictEqual(tMacro, { kind: "macro", cmd: "macro", prefix: "alp", start: 4 });

  // Single letter macro should not trigger
  assert.strictEqual(PCAutocomplete.detectTrigger("Let \\a", 6), null);
});

test("#3 extractLabels collects labels with section titles and type badges", () => {
  const secs = [
    {
      title: "Method",
      paragraphs: [
        "\\begin{figure}[t]\\caption{Flow}\\label{fig:flow}\\end{figure}",
        "\\begin{equation}a=b\\label{eq:one}\\end{equation}",
      ],
    },
    {
      title: "Results",
      tail: "\\label{sec:results}",
      paragraphs: [
        "\\begin{table}[t]\\label{tab:acc}\\end{table}",
      ],
    },
  ];
  const labels = PCAutocomplete.extractLabels(secs);
  assert.strictEqual(labels.length, 4);
  assert.deepStrictEqual(
    labels.map((x) => [x.key, x.badge, x.sub]),
    [
      ["fig:flow", "圖", "Method"],
      ["eq:one", "式", "Method"],
      ["sec:results", "節", "Results"],
      ["tab:acc", "表", "Results"],
    ],
  );
});

test("#3 applyCompletion replaces prefix, closes braces, and positions caret", () => {
  const src1 = "See Fig.~\\ref{fig:f";
  const trig1 = PCAutocomplete.detectTrigger(src1, src1.length);
  const res1 = PCAutocomplete.applyCompletion(src1, src1.length, trig1, "fig:flow");
  assert.strictEqual(res1.text, "See Fig.~\\ref{fig:flow}");
  assert.strictEqual(res1.caret, res1.text.length);

  // Already has closing brace
  const src2 = "See \\ref{fig:f} next";
  const trig2 = PCAutocomplete.detectTrigger(src2, 14);
  const res2 = PCAutocomplete.applyCompletion(src2, 14, trig2, "fig:flow");
  assert.strictEqual(res2.text, "See \\ref{fig:flow} next");
  assert.strictEqual(res2.caret, 18);

  // Macro with {}
  const src3 = "Use \\textb";
  const trig3 = PCAutocomplete.detectTrigger(src3, src3.length);
  const res3 = PCAutocomplete.applyCompletion(src3, src3.length, trig3, "\\textbf{}");
  assert.strictEqual(res3.text, "Use \\textbf{}");
  assert.strictEqual(res3.caret, "Use \\textbf{".length);
});

// ── #6 CSV / TSV → booktabs ──

test("#6 csvToBooktabs converts TSV with numeric right-alignment and LaTeX escaping", () => {
  const tsv = [
    "Method\tAccuracy (%)\tTime_ms\tCost & #",
    "Baseline\t84.2%\t12.5\t100",
    "Ours_v2\t91.8%\t9.4 ± 0.2\t85",
  ].join("\n");

  const latex = PCInspector.csvToBooktabs(tsv, { caption: "Comparison", label: "tab:comp" });
  assert.ok(latex.includes("\\begin{table}[htbp]"));
  assert.ok(latex.includes("\\caption{Comparison}"));
  assert.ok(latex.includes("\\label{tab:comp}"));
  assert.ok(latex.includes("\\begin{tabular}{lrrr}"), `Expected lrrr alignment, got:\n${latex}`);
  assert.ok(latex.includes("\\toprule"));
  assert.ok(latex.includes("\\midrule"));
  assert.ok(latex.includes("\\bottomrule"));
  assert.ok(latex.includes("Accuracy (\\%) & Time\\_ms & Cost \\& \\#"));
  assert.ok(latex.includes("Ours\\_v2 & 91.8\\% & 9.4 ± 0.2 & 85 \\\\"));
});

test("#6 csvToBooktabs handles quoted CSV fields", () => {
  const csv = 'Name,"Note, extra",Value\n"Alpha, 1","A & B",42.5\nBeta,C_2,10.0';
  const latex = PCInspector.csvToBooktabs(csv);
  assert.ok(latex.includes("\\begin{tabular}{llr}"));
  assert.ok(latex.includes("Alpha, 1 & A \\& B & 42.5 \\\\"));
  assert.ok(latex.includes("Beta & C\\_2 & 10.0 \\\\"));
});

// ── #7 Preflight Checklist ──

test("#7 runPreflight detects all 6 issue categories", () => {
  const secs = [
    {
      title: "Introduction",
      paragraphs: [
        "As shown in Table 1 and Fig. 2, our method works. TODO add citations.",
        "We also refer to \\ref{fig:missing} and \\eqref{eq:nope}.",
        "Unbalanced inline math $x + y and unclosed \\begin{itemize}\\item A",
      ],
    },
    {
      title: "Results",
      paragraphs: [
        "\\begin{figure}[t]\\caption{Unused}\\label{fig:orphan}\\end{figure}",
        "待補實驗數據。",
      ],
    },
    {
      title: "Appendix",
      paragraphs: [],
    },
  ];

  const report = PCPreflight.runPreflight(secs);
  const byId = Object.fromEntries(report.groups.map((g) => [g.id, g.items]));

  assert.strictEqual(byId.hardcoded_ref.length, 2); // Table 1, Fig. 2
  assert.strictEqual(byId.undefined_ref.length, 2); // fig:missing, eq:nope
  assert.strictEqual(byId.orphan_float.length, 1);  // fig:orphan
  assert.strictEqual(byId.todo_marker.length, 2);   // TODO, 待補
  assert.strictEqual(byId.empty_section.length, 1); // Appendix
  assert.strictEqual(byId.unbalanced_syntax.length, 2); // unpaired $, unclosed itemize
  assert.strictEqual(report.total, 10);
});

test("#7 runPreflight returns 0 findings for a clean paper", () => {
  const cleanSecs = [
    {
      title: "Introduction",
      paragraphs: [
        "As shown in Fig.~\\ref{fig:main} and \\eqref{eq:loss}, our cost is \\$5.",
        "\\begin{figure}[t]\\caption{Main}\\label{fig:main}\\end{figure}",
        "\\begin{equation}L = x^2\\label{eq:loss}\\end{equation}",
      ],
    },
  ];
  const report = PCPreflight.runPreflight(cleanSecs);
  assert.strictEqual(report.total, 0);
});

test("999 placeholders are review prompts, not decimals or thousands", () => {
  const report = PCPreflight.runPreflight([{title:"Results", paragraphs:[
    "Latency was 999 ms. % 999", "Values 0.999, 1,999, 999.5, 1999, .999 and 999,000.", "n = 999."
  ]}]);
  const group = report.groups.find(g => g.id === "todo_marker");
  assert.equal(group.severity, "warn");
  assert.deepEqual(group.items.map(x => x.pi), [0, 2]);
});
