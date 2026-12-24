// The table editor on a fake DOM: how a column spec shows, and what the font menu writes back.
// Run: node --test ui/tests/table.test.js
"use strict";
const test = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const SOURCE = fs.readFileSync(path.join(__dirname, "..", "table.js"), "utf8");

class Node {
  constructor(tag, cls, text) {
    Object.assign(this, { tag, className: cls ?? "", textContent: text ?? "", children: [], style: {}, dataset: {}, value: "" });
    const has = (c) => this.className.split(" ").includes(c);
    const add = (c) => { if (!has(c)) this.className = `${this.className} ${c}`.trim(); };
    const drop = (c) => { this.className = this.className.split(" ").filter((x) => x !== c).join(" "); };
    this.classList = { add, remove: drop, toggle: (c, on) => (on ? add(c) : drop(c)), contains: has };
  }
  append(...xs) { this.children.push(...xs); }
  prepend(...xs) { this.children.unshift(...xs); }
  set innerHTML(_) { this.children = []; }
  setAttribute() {}
  addEventListener() {}
  remove() {}
  all() { return this.children.flatMap((c) => (c instanceof Node ? [c, ...c.all()] : [])); }
  querySelectorAll(sel) { return this.all().filter((n) => (sel.startsWith(".") ? n.classList.contains(sel.slice(1).split(" ")[0]) : n.tag === sel)); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
}

/** The editor loaded over `table`; `rendered` collects what it sends back to be written. */
function load(table) {
  const rendered = [];
  const drawn = [];
  const paragraphs = ["\\begin{table}"];
  const context = {
    window: { PCTodos: {} },
    document: { getElementById: () => ({}), createElement: (tag) => new Node(tag), addEventListener: () => {}, querySelector: () => null },
    el: (tag, cls, text) => new Node(tag, cls, text),
    icon: () => new Node("i"),
    iconButton: () => new Node("button"),
    Option: function (label, value) { return Object.assign(new Node("option", "", label ?? value), { value: value ?? label }); },
    PCTex: { render: (s) => { drawn.push(s); return String(s); }, stripComments: (s) => s, labels: {} },
    LoreShell: { toast: (m) => { throw new Error(m); } },
    api: async (url, body) => {
      if (url === "/api/textable/parse") return { table };
      if (url === "/api/textable/render") { rendered.push(structuredClone(body)); return { text: "written" }; }
      return {};
    },
    state: { paper: null },
    select: () => {},
    sections: () => [{ paragraphs }],
    saveSection: async () => {},
    refreshGit: () => {},
    addEventListener: () => {},
    setTimeout: () => 0,
    clearTimeout: () => {},
    structuredClone,
  };
  vm.createContext(context);
  vm.runInContext(SOURCE, context);
  return { PCTable: vm.runInContext("PCTable", context), rendered, drawn };
}

const cell = (text, more) => ({ text, colspan: 1, rowspan: 1, covered: false, align: null, ...more });
const grid = (cols, rows, more) => ({ env: "table", caption: null, label: null, cols, vlines: cols.map(() => false).concat(false), rows, rules: rows.map(() => []).concat([[]]), gaps: [], before: [], after: [], trim_left: false, trim_right: false, ...more });

async function mounted(table) {
  const app = load(table);
  const p = new Node("p");
  await app.PCTable.mount(p, 0, 0, "\\begin{table}");
  return { ...app, p, cells: () => p.querySelectorAll("td") };
}

// A preview whose columns drift from LaTeX's makes the author fix widths that were never wrong.
test("preserves_plain_column_geometry", async () => {
  const cols = ["l", "c", "r", "p{60pt}", ">{\\raggedleft\\arraybackslash}p{40pt}", ">{\\centering}p{30pt}"];
  const rows = [cols.map((_, i) => cell(`h${i}`)), [cell("group", { colspan: 6, align: "@{}l" }), ...Array.from({ length: 5 }, () => cell("", { covered: true }))], [cell("a", { align: "c|" }), ...cols.slice(1).map(() => cell("1"))]];
  const { p, cells } = await mounted(grid(cols, rows, { colsep: "3pt", trim_left: true }));
  const align = cells().map((td) => td.style.textAlign);
  assert.deepStrictEqual(align.slice(0, 6), ["left", "center", "right", "left", "right", "center"]);
  assert.strictEqual(align[6], "left", "a group row");
  assert.strictEqual(align[7], "center", "a ruled multicolumn");
  assert.strictEqual(cells()[0].style.paddingLeft, "0px", "@{} at the edge");
  assert.strictEqual(cells()[0].style.paddingRight, "3px");
  const widths = p.querySelectorAll("col").map((c) => parseFloat(c.style.width));
  assert.strictEqual(widths.length, 6);
  assert.ok(Math.abs(widths.reduce((a, b) => a + b, 0) - 100) < 0.1, `${widths}`);
  assert.ok(widths[3] > widths[4] && widths[4] > widths[5], `${widths}`);
});

// A size decorator before the column letter must not turn a column of numbers to the left.
test("decorated_numeric_column_is_right_aligned", async () => {
  const size = ">{\\fontsize{8pt}{9.6pt}\\selectfont}";
  const cols = [`${size}l`, `${size}r`, ">{\\scriptsize}r", ">{\\footnotesize}c", `${size}r|`];
  const rows = [cols.map((_, i) => cell(`h${i}`)), [cell("group", { colspan: 5, align: `@{}${size}l` }), ...Array.from({ length: 4 }, () => cell("", { covered: true }))]];
  const { cells } = await mounted(grid(cols, rows));
  assert.deepStrictEqual(cells().map((td) => td.style.textAlign), ["left", "right", "right", "center", "right", "left"]);
});

// A size picked in the menu that leaves the columns' own size behind changes nothing on the page.
test("explicit_font_menu_roundtrips", async () => {
  const size = (pt) => `fontsize{${pt}pt}{${+(pt * 1.2).toFixed(3)}pt}\\selectfont`;
  const wrap = ">{\\raggedleft\\arraybackslash}p{40pt}";
  const cols = [`>{\\${size(8.03)}}l`, `>{\\footnotesize\\raggedright\\arraybackslash}p{60pt}`, wrap];
  const rows = [cols.map((_, i) => cell(`h${i}`)), [cell("group", { colspan: 3, align: `@{}>{\\${size(8.03)}}l` }), cell("", { covered: true }), cell("", { covered: true })]];
  const { p, rendered } = await mounted(grid(cols, rows, { font: size(8.03) }));
  p.onclick({ stopPropagation() {} });
  const menu = () => p.querySelectorAll("select").find((s) => s.children.some((o) => o.textContent === "footnotesize"));
  const pick = async (value) => {
    const select = menu();
    assert.ok(select.children.some((o) => o.value === value), `${value} is not offered`);
    select.value = value;
    await select.onchange();
    return rendered.at(-1);
  };
  assert.deepStrictEqual(menu().children.map((o) => o.textContent).slice(4), ["8 pt", "9 pt", "10 pt", "8.03 pt"]);
  for (const font of [size(8), size(9)]) {
    const t = await pick(font);
    assert.strictEqual(t.font, font);
    assert.deepStrictEqual(t.cols, [`>{\\${font}}l`, `>{\\${font}\\raggedright\\arraybackslash}p{60pt}`, wrap]);
    assert.strictEqual(t.rows[1][0].align, `@{}>{\\${font}}l`);
  }
  const named = await pick("small");
  assert.deepStrictEqual([named.font, named.cols[0], named.rows[1][0].align], ["small", ">{\\small}l", "@{}>{\\small}l"]);
});

// Shown as text, the lines that only lay a note out read as part of the note.
test("note_layout_lines_are_not_shown", async () => {
  const after = [
    "\\begin{tablenotes}[flushleft]", "\\fontsize{7pt}{8.4pt}\\selectfont", "\\setlength{\\labelsep}{0pt}", "\\item For all.", "\\par",
    "\\setlength{\\labelwidth}{5.6pt}", "\\setlength{\\leftskip}{5.6pt}", "\\item[a] One.", "\\end{tablenotes}",
  ];
  const app = await mounted(grid(["l"], [[cell("A")]], { after }));
  // the one cell is drawn first, then the lines under the table
  assert.deepStrictEqual(app.drawn.filter((line) => line !== "A"), ["For all.", "a One."]);
});
