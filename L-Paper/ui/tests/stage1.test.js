"use strict";
const test = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

function fakeDocument() {
  class FakeNode {
    constructor(type) { this.nodeType = type; this.children = []; this.isConnected = true; }
    get childNodes() { return this.children; }
    get textContent() { return this.children.map((c) => (typeof c === "string" ? c : c.textContent)).join(""); }
  }
  class FakeText {
    constructor(data) { this.nodeType = 3; this.data = String(data); }
    get textContent() { return this.data; }
  }
  class FakeEl extends FakeNode {
    constructor(tag) {
      super(1);
      this.tagName = tag.toUpperCase();
      this.dataset = {};
      this.attrs = {};
      this.className = "";
      this.classList = {
        add: (...cs) => { const s = new Set(this.className.split(/\s+/).filter(Boolean)); cs.forEach((c) => s.add(c)); this.className = [...s].join(" "); },
        remove: (...cs) => { const s = new Set(this.className.split(/\s+/).filter(Boolean)); cs.forEach((c) => s.delete(c)); this.className = [...s].join(" "); },
      };
    }
    setAttribute(k, v) { this.attrs[k] = String(v); }
    querySelector() { return null; }
    querySelectorAll() { return []; }
    append(...kids) {
      for (const k of kids) {
        if (k == null) continue;
        if (k instanceof FakeFrag) this.children.push(...k.children);
        else if (typeof k === "string") this.children.push(new FakeText(k));
        else this.children.push(k);
      }
    }
    get innerHTML() { throw new Error("innerHTML must not be used"); }
    set innerHTML(v) { if (v === "") this.children = []; else throw new Error("innerHTML must not be used"); }
  }
  class FakeFrag extends FakeNode {
    constructor() { super(11); }
    append(...kids) {
      for (const k of kids) {
        if (k == null) continue;
        if (k instanceof FakeFrag) this.children.push(...k.children);
        else if (typeof k === "string") this.children.push(new FakeText(k));
        else this.children.push(k);
      }
    }
  }
  return {
    readyState: "complete",
    head: new FakeEl("head"),
    body: new FakeEl("body"),
    createElement: (t) => new FakeEl(t),
    createTextNode: (t) => new FakeText(t),
    createDocumentFragment: () => new FakeFrag(),
    querySelector: () => null,
    querySelectorAll: () => [],
    addEventListener: () => {},
  };
}

function loadShell() {
  const doc = fakeDocument();
  const ctx = {
    window: {},
    document: doc,
    navigator: { platform: "MacIntel" },
    matchMedia: () => ({ matches: false, addEventListener: () => {} }),
    CustomEvent: class { constructor(t, o) { this.type = t; this.detail = o?.detail; } },
    performance: { now: () => 0 },
    setTimeout, clearTimeout, setInterval, clearInterval,
    localStorage: { getItem: () => null, setItem: () => {} },
    icon: () => doc.createElement("span"),
    paintIcons: () => {},
  };
  ctx.window = ctx;
  vm.createContext(ctx);
  const src = fs.readFileSync(path.resolve(__dirname, "../../../commons/ui/shell.js"), "utf8");
  vm.runInContext(src, ctx);
  return ctx.LoreShell;
}

function loadTex() {
  const doc = fakeDocument();
  const ctx = {
    window: {},
    document: doc,
    el: (tag, cls, text) => {
      const n = doc.createElement(tag);
      if (cls) n.className = cls;
      if (text != null) n.append(text);
      return n;
    },
    queueMicrotask,
  };
  ctx.window = ctx;
  vm.createContext(ctx);
  const src = fs.readFileSync(path.resolve(__dirname, "../tex.js"), "utf8");
  vm.runInContext(src, ctx);
  return ctx.PCTex;
}

test("P1-2: LoreShell maps internal app shortcodes to official app names", () => {
  const shell = loadShell();
  assert.strictEqual(shell.appLabel("pc"), "L-Paper");
  assert.strictEqual(shell.appLabel("sc"), "L-Slide");
  assert.strictEqual(shell.appLabel("lr"), "L-Reader");
  assert.strictEqual(shell.appLabel("kb"), "L-Brain");
  assert.strictEqual(shell.appLabel("le"), "L-Echo");
  assert.strictEqual(shell.appLabel("ls"), "L-Shelf");
  assert.strictEqual(shell.appLabel("lc"), "L-Council");
  assert.strictEqual(shell.appLabel("ch"), "L-Chron");
  assert.strictEqual(shell.appLabel("unknown_app"), "其他 Lore App");
  assert.strictEqual(shell.formatLocalStatus("已載入 · ls 正在用"), "已載入 · L-Shelf 正在用");
  assert.strictEqual(shell.formatLocalStatus("已載入 · ls、pc 正在用"), "已載入 · L-Shelf、L-Paper 正在用");
  assert.strictEqual(shell.formatLocalStatus("等待 lc 用完模型"), "等待 L-Council 用完模型");
  assert.strictEqual(shell.formatLocalStatus("ls 正在用"), "L-Shelf 正在用");
});

test("P1-4: PCTex cleans MathML/JATS XML and HTML entities safely without innerHTML", () => {
  const tex = loadTex();
  const sample = 'Phase-sensitive <mml:math xmlns:mml="http://www.w3.org/1998/Math/MathML"><mml:msup><mml:mi>R</mml:mi><mml:mn>2</mml:mn></mml:msup></mml:math> &amp; <jats:italic>in vivo</jats:italic> <mml:math><mml:msub><mml:mi>T</mml:mi><mml:mn>1</mml:mn></mml:msub></mml:math> &#x2013; study';
  assert.strictEqual(tex.cleanBibMarkup(sample), "Phase-sensitive R² & in vivo T₁ – study");
  assert.strictEqual(tex.cleanBibMarkup("Broken 2</mml:msup></mml:math> label &lt; 0.05"), "Broken 2 label < 0.05");

  const frag = tex.bibFragment(sample);
  assert.strictEqual(frag.textContent, "Phase-sensitive R2 & in vivo T1 – study");
  const tags = frag.children.filter((c) => c.nodeType === 1).map((c) => [c.tagName, c.textContent]);
  assert.deepStrictEqual(tags, [["SUP", "2"], ["SUB", "1"]]);
});

test("P1-1: PCHome recent list prioritizes project short name for placeholder titles", async () => {
  const doc = fakeDocument();
  const homeEl = doc.createElement("section");
  homeEl.id = "home";
  const appEl = doc.createElement("div");
  appEl.className = "app";
  const fileMenu = doc.createElement("div");
  const fakeFind = (s) => (s === "#home" ? homeEl : s === "#fileMenu" ? fileMenu : s === ".app" ? appEl : null);
  doc.querySelector = fakeFind;
  const fakePapers = [
    { name: "paper-20261203", title: "Article Title", modified: 3 },
    { name: "paper-20261204", title: "Untitled", modified: 2 },
    { name: "paper-real", title: "Neural Flow Layouts", modified: 1 },
  ];
  const ctx = {
    window: {},
    document: doc,
    $: fakeFind,
    el: (tag, cls, text) => {
      const n = doc.createElement(tag);
      if (cls) n.className = cls;
      if (text != null) n.append(text);
      return n;
    },
    icon: () => doc.createElement("span"),
    iconButton: () => doc.createElement("button"),
    api: async () => fakePapers,
    PCFrame: { home: () => {} },
    LoreShell: { toast: () => {} },
    PCOpen: { desktop: () => false },
    state: { paper: null },
  };
  ctx.window = ctx;
  vm.createContext(ctx);
  vm.runInContext(fs.readFileSync(path.resolve(__dirname, "../home.js"), "utf8"), ctx);
  ctx.PCHome.show(1);
  await new Promise((r) => setTimeout(r, 20));
  const collectByClass = (root, cls, out = []) => {
    if (root.nodeType === 1 && String(root.className || "").split(/\s+/).includes(cls)) out.push(root);
    for (const c of root.children || []) collectByClass(c, cls, out);
    return out;
  };
  const items = collectByClass(homeEl, "open-item");
  assert.strictEqual(items.length, 3);
  const pairs = items.map((it) => [
    collectByClass(it, "open-name")[0]?.textContent ?? "",
    collectByClass(it, "open-sub")[0]?.textContent ?? "",
  ]);
  assert.deepStrictEqual(pairs, [
    ["paper-20261203", "Article Title"],
    ["paper-20261204", "Untitled"],
    ["Neural Flow Layouts", "paper-real"],
  ]);
});

