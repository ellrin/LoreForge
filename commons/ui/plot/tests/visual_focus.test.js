// Unit checks for the Plot editor convergence & visual weight upgrades:
//   1. Assistant replaces the right pane body (never 4 columns), restorable by closing or clicking right tabs
//   2. Single-open accordions (.lp-sec) in left Chart tab and right Panel/Layout/More tabs + canvas click jump
//   3. Terminology ("要畫的數據", "加一組數據", "子圖", "用在這張子圖") and B-A 檢定圖 short label
//   4. Error bar width/cap, zebra bands on horizontal category charts, seed dots vs solid mean marker
//   5. L-Echo LoreFocus clear/room area save & restore (plus defensive fallback without LoreFocus)
// Run: node commons/ui/plot/tests/visual_focus.test.js
"use strict";
const path = require("path");
const fs = require("fs");
const vm = require("vm");
const assert = require("assert");

// ── minimal DOM shim for editor.js + charts.js + focus.js ────────────────
function makeEl(tag, doc) {
  const attrs = new Map();
  const listeners = new Map();
  const classes = new Set();
  const children = [];
  let _text = "";
  let _hidden = false;
  let _value = "";
  let _checked = false;
  let _disabled = false;
  const el = Object.create(doc.NodeProto);
  Object.defineProperties(el, Object.getOwnPropertyDescriptors({
    _listeners: listeners,
    tagName: String(tag).toUpperCase(),
    ownerDocument: doc,
    parentNode: null,
    style: {},
    dataset: {},
    children,
    scrollTop: 0,
    clientWidth: 900,
    clientHeight: 600,
    open: false,
    files: [],
    classList: {
      add: (...cs) => cs.forEach((c) => classes.add(c)),
      remove: (...cs) => cs.forEach((c) => classes.delete(c)),
      toggle: (c, force) => (force === undefined ? (classes.has(c) ? classes.delete(c) : classes.add(c)) : force ? classes.add(c) : classes.delete(c)),
      contains: (c) => classes.has(c),
    },
    get className() { return [...classes].join(" "); },
    set className(v) { classes.clear(); String(v ?? "").split(/\s+/).filter(Boolean).forEach((c) => classes.add(c)); },
    get hidden() { return _hidden; },
    set hidden(v) { _hidden = !!v; if (_hidden) attrs.set("hidden", ""); else attrs.delete("hidden"); },
    get value() { return _value; },
    set value(v) { _value = String(v ?? ""); },
    get checked() { return _checked; },
    set checked(v) { _checked = !!v; },
    get disabled() { return _disabled; },
    set disabled(v) { _disabled = !!v; },
    get isConnected() { let p = el; while (p) { if (p === doc.body || p === doc.head) return true; p = p.parentNode; } return false; },
    get firstChild() { return children[0] ?? null; },
    get firstElementChild() { return children.find((c) => c && typeof c === "object" && c.tagName) ?? null; },
    get lastChild() { return children[children.length - 1] ?? null; },
    get textContent() {
      if (!children.length) return _text;
      return children.map((c) => (typeof c === "string" ? c : c.textContent)).join("");
    },
    set textContent(v) {
      children.forEach((c) => { if (c && typeof c === "object") c.parentNode = null; });
      children.length = 0;
      _text = String(v ?? "");
    },
    set innerHTML(v) { el.textContent = v; },
    get innerHTML() { return el.textContent; },
    setAttribute(k, v) {
      if (k === "class") { el.className = v; return; }
      if (k === "hidden") { el.hidden = v !== false && v !== null; return; }
      if (k.startsWith("data-")) {
        const dk = k.slice(5).replace(/-([a-z])/g, (_, ch) => ch.toUpperCase());
        el.dataset[dk] = String(v);
      }
      attrs.set(k, String(v));
    },
    getAttribute(k) {
      if (k === "class") return el.className;
      return attrs.has(k) ? attrs.get(k) : null;
    },
    hasAttribute(k) { return attrs.has(k); },
    append(...nodes) {
      for (const n of nodes) {
        if (n == null || n === false) continue;
        const item = typeof n === "object" && (n.tagName || n.nodeType === 3) ? n : doc.createTextNode(String(n));
        if (item.parentNode) item.parentNode.removeChild(item);
        item.parentNode = el;
        children.push(item);
      }
    },
    insertBefore(n, ref) {
      if (!ref) { el.append(n); return n; }
      const item = typeof n === "object" && (n.tagName || n.nodeType === 3) ? n : doc.createTextNode(String(n));
      if (item.parentNode) item.parentNode.removeChild(item);
      const idx = children.indexOf(ref);
      item.parentNode = el;
      if (idx >= 0) children.splice(idx, 0, item);
      else children.push(item);
      return item;
    },
    removeChild(n) {
      const i = children.indexOf(n);
      if (i >= 0) { children.splice(i, 1); n.parentNode = null; }
    },
    remove() { el.parentNode?.removeChild(el); },
    addEventListener(t, fn) { (listeners.get(t) ?? listeners.set(t, []).get(t)).push(fn); },
    removeEventListener(t, fn) {
      const a = listeners.get(t);
      if (a) { const i = a.indexOf(fn); if (i >= 0) a.splice(i, 1); }
    },
    dispatchEvent(ev) {
      let cur = el;
      while (cur && cur.tagName) {
        const ls = cur._listeners?.get(ev.type);
        if (ls) for (const fn of [...ls]) fn({ ...ev, currentTarget: cur });
        if (ev._stopped) break;
        cur = cur.parentNode;
      }
    },
    click() {
      const ev = { type: "click", target: el, currentTarget: el, preventDefault() {}, stopPropagation() { ev._stopped = true; } };
      el.onclick?.(ev);
      if (!ev._stopped) el.dispatchEvent(ev);
    },
    focus() {},
    showModal() { el.open = true; },
    close() { el.open = false; },
    scrollIntoView() {},
    getBoundingClientRect() {
      if (el === doc.body) return { left: 0, top: 0, width: 1280, height: 800 };
      if (classes.has("lp-stage")) return { left: 290, top: 48, width: 660, height: 720 };
      if (classes.has("lp-right")) return { left: 950, top: 48, width: 330, height: 752 };
      return { left: 10, top: 60, width: 700, height: 680 };
    },
    matches(sel) { return matchOne(el, sel); },
    closest(sel) { let c = el; while (c && c.tagName) { if (matchOne(c, sel)) return c; c = c.parentNode; } return null; },
    querySelector(sel) { return el.querySelectorAll(sel)[0] ?? null; },
    querySelectorAll(sel) {
      const parts = sel.split(",").map((s) => s.trim());
      const out = [];
      const seen = new Set();
      const add = (n) => { if (!seen.has(n)) { seen.add(n); out.push(n); } };
      for (const part of parts) {
        if (part.startsWith(":scope > ")) {
          const tail = part.slice(9).trim();
          for (const ch of children) if (ch && ch.tagName && matchOne(ch, tail)) add(ch);
          continue;
        }
        const tokens = part.replace(/\s*>\s*/g, " > ").trim().split(/\s+/);
        const matchChain = (node) => {
          let ti = tokens.length - 1;
          if (!matchOne(node, tokens[ti])) return false;
          let cur = node;
          while (ti > 0) {
            ti--;
            if (tokens[ti] === ">") {
              ti--;
              cur = cur.parentNode;
              if (!cur || !cur.tagName || !matchOne(cur, tokens[ti])) return false;
            } else {
              let p = cur.parentNode;
              while (p && p.tagName && !matchOne(p, tokens[ti])) p = p.parentNode;
              if (!p || !p.tagName) return false;
              cur = p;
            }
          }
          return true;
        };
        const walk = (n) => {
          for (const ch of n.children ?? []) {
            if (!ch || !ch.tagName) continue;
            if (matchChain(ch)) add(ch);
            walk(ch);
          }
        };
        walk(el);
      }
      return out;
    },
  }));
  return el;
}

function matchOne(el, sel) {
  if (!el || !el.tagName) return false;
  // simple matcher supporting tag, .class, [attr], [attr="val"], [attr^="val"]
  const mTag = /^([a-z0-9]+)/i.exec(sel);
  if (mTag && el.tagName !== mTag[1].toUpperCase()) return false;
  for (const m of sel.matchAll(/\.([a-z0-9_-]+)/gi)) if (!el.classList.contains(m[1])) return false;
  for (const m of sel.matchAll(/\[([^\]=^]+)(?:(\^?=)"([^"]*)")?\]/g)) {
    const val = el.getAttribute(m[1]);
    if (m[2] === "=") { if (val !== m[3]) return false; }
    else if (m[2] === "^=") { if (val == null || !val.startsWith(m[3])) return false; }
    else { if (val == null) return false; }
  }
  return true;
}

function makeEnv({ withFocus = true } = {}) {
  function Node() {}
  const doc = {
    NodeProto: Node.prototype,
    visibilityState: "visible",
    fonts: { ready: Promise.resolve() },
    listeners: new Map(),
    hasFocus: () => true,
    addEventListener(t, fn) { (doc.listeners.get(t) ?? doc.listeners.set(t, []).get(t)).push(fn); },
    removeEventListener(t, fn) {
      const a = doc.listeners.get(t);
      if (a) { const i = a.indexOf(fn); if (i >= 0) a.splice(i, 1); }
    },
    createElement: (t) => makeEl(t, doc),
    createTextNode: (t) => Object.assign(Object.create(Node.prototype), { nodeType: 3, textContent: String(t), parentNode: null }),
    querySelector: (s) => doc.body.querySelector(s),
    querySelectorAll: (s) => doc.body.querySelectorAll(s),
  };
  doc.head = makeEl("head", doc);
  doc.body = makeEl("body", doc);

  const posts = [];
  const win = {
    document: doc,
    innerWidth: 1280,
    innerHeight: 800,
    outerHeight: 800,
    screenX: 0,
    screenY: 0,
    addEventListener() {},
    removeEventListener() {},
    ResizeObserver: class { observe() {} disconnect() {} },
    Node,
    URL: { createObjectURL: () => "blob:mock" },
  };
  win.window = win;
  const ctx = vm.createContext({
    window: win,
    document: doc,
    Node: win.Node,
    ResizeObserver: win.ResizeObserver,
    URL: win.URL,
    Blob: class {},
    location: { protocol: "file:", pathname: "/commons/ui/plot/demo.html" },
    console,
    setTimeout,
    clearTimeout,
    setInterval: () => 1,
    fetch: async (url, o) => {
      if (url === "/api/lore/focus") { posts.push(JSON.parse(o.body)); return { ok: true }; }
      if (url.endsWith("formats.json")) return { ok: true, json: async () => JSON.parse(fs.readFileSync(path.join(__dirname, "..", "formats.json"), "utf8")) };
      if (url.endsWith("palettes.json")) return { ok: true, json: async () => JSON.parse(fs.readFileSync(path.join(__dirname, "..", "palettes.json"), "utf8")) };
      return { ok: false, json: async () => ({}) };
    },
    JSON, Math, Number, String, Object, Array, Set, Map, Promise, Date, RegExp, Error,
  });

  // Load plot stack
  const load = (rel) => vm.runInContext(fs.readFileSync(path.join(__dirname, rel), "utf8"), ctx, { filename: rel });
  load("../../mathsvg.js");
  load("../plot.js");
  load("../charts.js");
  load("../charts3d.js");
  load("../formats.js");
  if (withFocus) {
    load("../../focus.js");
    win.LoreShell = {
      block: ({ n, title, count, open = true }) => {
        const b = doc.createElement("section");
        b.className = "block";
        b.dataset.open = String(open);
        const h3 = doc.createElement("h3");
        h3.textContent = title;
        const toggle = doc.createElement("button");
        toggle.className = "toggle";
        toggle.textContent = open ? "−" : "+";
        const head = doc.createElement("div");
        head.className = "block-head";
        head.append(h3, toggle);
        const body = doc.createElement("div");
        body.className = "block-body";
        b.body = body;
        b.append(head, body);
        b.setOpen = (on) => {
          b.dataset.open = String(!!on);
          toggle.textContent = on ? "−" : "+";
        };
        toggle.onclick = () => b.setOpen(b.dataset.open !== "true");
        h3.onclick = () => b.setOpen(b.dataset.open !== "true");
        return b;
      },
      focus: Object.assign((o) => win.LoreFocus.set(o), { now: () => win.LoreFocus.now() }),
    };
  }
  load("../editor.js");
  return { win, doc, posts };
}

(async () => {
  // ── 1 & 2 & 3 & 5: Editor UI, accordions, terminology, focus ─────────
  {
    const { win, doc, posts } = makeEnv({ withFocus: true });
    const LP = win.LorePlot;

    // 3. Bland-Altman short label
    const bland = LP.TYPES.find((t) => t.id === "bland");
    assert.strictEqual(bland.short, "B-A 檢定圖");
    assert.strictEqual(bland.label, "Bland–Altman");

    // Host page setup (like L-Paper)
    const hostClear = doc.createElement("div");
    hostClear.id = "pageArea";
    const hostRoom = doc.createElement("aside");
    hostRoom.className = "right";
    doc.body.append(hostClear, hostRoom);
    win.LoreFocus.set({
      doc: () => ({ doc: "paper:demo", title: "Demo Paper", state: null }),
      area: () => ({ clear: hostClear, room: hostRoom }),
      acts: { polish: () => {} },
    });
    win.LoreFocus.start("lp");
    assert.strictEqual(posts.length, 1);

    const tbl = { columns: ["Method", "Ours", "Baseline"], rows: [["A", 0.9, 0.8], ["B", 0.85, 0.78]] };
    const spec = LP.starter("bar", tbl, "clean");
    const styles = [JSON.parse(fs.readFileSync(path.join(__dirname, "..", "styles", "clean.json"), "utf8"))];

    let editDone;
    const editPromise = LP.edit({ spec, styles, api: null, title: "測試圖", target: "paper" }).then((r) => { editDone = r; });
    await new Promise((r) => setTimeout(r, 40));

    const dlg = doc.querySelector("dialog.lp-editor");
    assert.ok(dlg && dlg.open, "editor dialog opened");

    // 5. L-Echo clear/room switched to editor stage & right sidebar while preserving host doc/acts
    assert.ok(posts.length >= 2, "reported updated area on open");
    const openFocus = posts[posts.length - 1];
    assert.strictEqual(openFocus.doc, "paper:demo");
    assert.deepStrictEqual(openFocus.clear, { x: 290, y: 48, w: 660, h: 720 });
    assert.deepStrictEqual(openFocus.room, { x: 950, y: 48, w: 330, h: 752 });

    // 1. Only 3 columns in .lp-body, assist inside .lp-right
    const lpBody = dlg.querySelector(".lp-body");
    assert.strictEqual(lpBody.children.length, 3, "strictly 3 columns: left, mid, right");
    const right = dlg.querySelector(".lp-right");
    const assist = right.querySelector(".lp-assist");
    assert.ok(assist && assist.hidden, "assist starts hidden inside right");

    const aiBtn = dlg.querySelector('button[aria-label="助手"]');
    aiBtn.click();
    assert.strictEqual(lpBody.children.length, 3, "still 3 columns when assist is open");
    assert.strictEqual(assist.hidden, false, "assist is visible");
    const pbody = right.querySelector(".lp-pbody");
    assert.strictEqual(pbody.hidden, true, "right pbody hidden while assist is open");
    const rTabs = [...right.querySelectorAll('.lp-tabs button[role="tab"]')];
    assert.strictEqual(rTabs.map((b) => b.textContent).join("|"), "子圖|版面|進階");
    assert.ok(rTabs.every((b) => b.getAttribute("aria-selected") === "false"), "no right tab selected while assist open");

    // Clicking a right tab restores right view and hides assist
    rTabs[0].click();
    assert.strictEqual(assist.hidden, true, "assist hidden after clicking right tab");
    assert.strictEqual(dlg.querySelector(".lp-right .lp-pbody").hidden, false, "right pbody restored");

    // Re-open assist and close via close button
    aiBtn.click();
    assert.strictEqual(dlg.querySelector(".lp-right .lp-assist").hidden, false);
    dlg.querySelector('button[aria-label="關閉助手"]').click();
    assert.strictEqual(dlg.querySelector(".lp-right .lp-assist").hidden, true);
    assert.strictEqual(dlg.querySelector(".lp-right .lp-pbody").hidden, false);

    // 2. Left Chart tab accordion (種類 open, 格式 closed -> mutually exclusive)
    const leftTabs = [...dlg.querySelectorAll('.lp-left .lp-tabs button[role="tab"]')];
    leftTabs[1].click(); // switch to 圖表
    const lSecs = [...dlg.querySelectorAll(".lp-left .lp-pbody > .lp-sec")];
    assert.deepStrictEqual(lSecs.map((b) => [b.dataset.block, b.dataset.open]), [["type", "true"], ["format", "false"]]);
    lSecs[1].querySelector("h3").click(); // open 格式
    assert.deepStrictEqual(lSecs.map((b) => [b.dataset.block, b.dataset.open]), [["type", "false"], ["format", "true"]]);
    lSecs[0].querySelector("h3").click(); // open 種類
    assert.deepStrictEqual(lSecs.map((b) => [b.dataset.block, b.dataset.open]), [["type", "true"], ["format", "false"]]);

    // 2. Right Panel tab accordion
    const pSecs = [...dlg.querySelectorAll(".lp-right .lp-pbody > .lp-sec")];
    assert.deepStrictEqual(pSecs.map((b) => [b.dataset.block, b.dataset.open]), [["panel", "true"], ["series", "false"], ["axes", "false"]]);
    pSecs[1].querySelector("h3").click();
    assert.deepStrictEqual(pSecs.map((b) => [b.dataset.block, b.dataset.open]), [["panel", "false"], ["series", "true"], ["axes", "false"]]);

    // 3. Terminology checks
    const panelTitle = pSecs[0].querySelector("h3").textContent;
    const seriesTitle = pSecs[1].querySelector("h3").textContent;
    assert.strictEqual(panelTitle, "子圖");
    assert.strictEqual(seriesTitle, "要畫的數據");
    assert.ok(pSecs[1].textContent.includes("加一組數據"), "add button says 加一組數據");
    assert.ok(!pSecs[1].textContent.includes("系列"), "no 系列 in series block UI");

    // 2. Right Layout tab accordion
    dlg.querySelectorAll('.lp-right .lp-tabs button[role="tab"]')[1].click(); // 版面
    const laySecs = [...dlg.querySelectorAll(".lp-right .lp-pbody > .lp-sec")];
    assert.deepStrictEqual(laySecs.map((b) => [b.dataset.block, b.dataset.open]), [["layout", "true"], ["legend", "false"], ["style", "false"], ["caption", "false"]]);

    // 2. Right More tab accordion
    dlg.querySelectorAll('.lp-right .lp-tabs button[role="tab"]')[2].click(); // 進階
    const moreSecs = [...dlg.querySelectorAll(".lp-right .lp-pbody > .lp-sec")];
    assert.deepStrictEqual(moreSecs.map((b) => [b.dataset.block, b.dataset.open]), [["opts", "true"], ["notes", "false"]]);

    // 2. Clicking a canvas part jumps to target tab, opens target block, collapses siblings (and closes assist if open)
    aiBtn.click();
    const sheet = dlg.querySelector(".lp-sheet");
    const fakeLegend = doc.createElement("g");
    fakeLegend.setAttribute("data-part", "legend");
    sheet.append(fakeLegend);
    fakeLegend.click();
    assert.strictEqual(dlg.querySelector(".lp-right .lp-assist").hidden, true, "canvas click closes assist");
    const jumpedSecs = [...dlg.querySelectorAll(".lp-right .lp-pbody > .lp-sec")];
    assert.deepStrictEqual(jumpedSecs.map((b) => [b.dataset.block, b.dataset.open]), [["layout", "false"], ["legend", "true"], ["style", "false"], ["caption", "false"]]);

    // 5. Closing editor restores host focus area
    const cancelBtn = [...dlg.querySelectorAll("header.lp-top button.ghost")].find((b) => b.textContent === "取消");
    assert.ok(cancelBtn, "cancel button found");
    cancelBtn.click(); // no hist yet -> closes immediately
    await editPromise;
    assert.strictEqual(editDone, null);
    const closedFocus = posts[posts.length - 1];
    assert.strictEqual(closedFocus.doc, "paper:demo");
    assert.deepStrictEqual(closedFocus.clear, { x: 10, y: 60, w: 700, h: 680 });
  }

  // A partly populated row must not acquire zero-valued error bars.
  {
    const { win, doc } = makeEnv({ withFocus: false });
    const LP = win.LorePlot;
    const tbl = { columns: ["ID", "Value", "Lower", "Upper"], rows: [["A", 2, 1, 3], ["B", 1, 0, 2]] };
    const spec = LP.starter("bar", tbl, "clean");
    spec.panels[0].series = [{ y: "Value", err_low: "Lower", err_high: "Upper" }];
    const styles = [JSON.parse(fs.readFileSync(path.join(__dirname, "..", "styles", "clean.json"), "utf8"))];
    const result = LP.edit({ spec, styles, api: null, target: "paper", save: async () => true });
    await new Promise((r) => setTimeout(r, 40));
    const dlg = doc.querySelector("dialog.lp-editor");
    dlg.querySelector("button.lp-addrow").click();
    const row = dlg.querySelectorAll(".lp-grid tbody tr")[2];
    const cells = row.querySelectorAll("td");
    for (const [i, value] of ["C", "0"].entries()) {
      cells[i].textContent = value;
      cells[i].onblur();
    }
    const render = LP.render;
    LP.render = async () => ({ svg: "<svg/>", w: 120, h: 80, warnings: [] });
    await dlg.querySelector("header.lp-top button.primary").onclick();
    LP.render = render;
    assert.strictEqual(dlg.open, false);
    assert.deepStrictEqual(Array.from((await result).spec.data.t1.rows[2]), ["C", 0, null, null]);
  }

  // ── 5b. Defensive fallback without LoreFocus / LoreShell ───────────────
  {
    const { win, doc } = makeEnv({ withFocus: false });
    const LP = win.LorePlot;
    const p = LP.edit({ spec: null, styles: [], api: null, title: "無 Focus" });
    await new Promise((r) => setTimeout(r, 20));
    const dlg = doc.querySelector("dialog.lp-editor");
    assert.ok(dlg && dlg.open);
    const cancelBtn = [...dlg.querySelectorAll("header.lp-top button.ghost")].find((b) => b.textContent === "取消");
    cancelBtn.click();
    assert.strictEqual(await p, null);
  }

  // ── 4. Visual weight: error bars, zebra bands, seed dots vs main mean ──
  {
    const { win } = makeEnv({ withFocus: true });
    const LP = win.LorePlot;
    const st = LP._.ROOT_STYLE;
    const sx = LP._.linScale(0, 1, 10, 210);
    const sy = LP._.bandScale(3, 10, 130);
    const T = (s) => ({ w: String(s).length * 4, h: 8, asc: 6, desc: 2, place: () => `<text/>` });
    const mkCtx = () => ({ sx, sy, out: [], T, font: () => ({ size: 7 }), inset: false, shapes: { points: [], lines: [], rects: [] } });

    // Horizontal bar with error bars -> zebra band + thicker error bar (>= 1.15pt)
    const barTbl = { columns: ["m", "v", "e"], rows: [["A", 0.5, 0.05], ["B", 0.7, 0.04], ["C", 0.6, 0.06]] };
    const barPlan = LP.CHARTS.bar.prepare({ type: "bar", x: "m", series: [{ y: "v", err: "e" }], opts: { horizontal: true } }, barTbl, st);
    const bc = mkCtx();
    barPlan.draw(bc);
    const barSvg = bc.out.join("");
    assert.ok(barSvg.includes('data-part="zebra"'), "horizontal bar emits zebra bands");
    assert.ok(barSvg.includes('stroke-width="1.15"'), "error bar width boosted to 1.15pt");
    assert.ok(barSvg.includes('stroke-linecap="round"'), "error bar has round cap");

    // Value labels must distinguish close observations even on coarse axes.
    const labels = (opts, values = [0.321, 0.322, 0.33]) => {
      const plan = LP.CHARTS.bar.prepare({ type: "bar", x: "m", series: [{ y: "v" }], opts: { ...opts, values: true } },
        { columns: ["m", "v"], rows: values.map((y, k) => [String(k), y]) }, st);
      const seen = [];
      const c = { ...mkCtx(), valStep: 0.1, T: (s) => { seen.push(s); return T(s); } };
      if (!opts.horizontal) [c.sx, c.sy] = [c.sy, c.sx];
      plan.draw(c);
      return seen.join("/");
    };
    assert.equal(labels({}), "0.321/0.322/0.330");
    assert.equal(labels({ horizontal: true, sort: "desc" }), "0.330/0.322/0.321");
    assert.equal(labels({ fmt: ".2f" }), "0.32/0.32/0.33");
    assert.equal(labels({ fmt: ".1%" }), "32.1%/32.2%/33.0%");
    assert.equal(labels({}, [-0.001, null, 0.002]), "−0.001/0.002");

    // A missing interval is not a missing observation. Its value still
    // determines the axis, but no band may interpolate over the gap.
    const line = (rows) => {
      const plan = LP.CHARTS.line.prepare({ type: "line", x: "x", series: [{ y: "y", err: "e" }] },
        { columns: ["x", "y", "e"], rows }, st);
      const c = { ...mkCtx(), sx: x => x, sy: y => y };
      plan.draw(c);
      return { axis: plan.y.values, svg: c.out.join("") };
    };
    const gap = line([[0, 5, 1], [1, 6, 1], [2, 50, null], [3, 4, 2], [4, 3, 2]]);
    assert.ok(gap.axis.includes(50) && gap.axis.every(Number.isFinite));
    assert.equal((gap.svg.match(/fill-opacity="0.2"/g) || []).length, 2);
    assert.ok(!gap.svg.includes("NaN") && gap.svg.includes("L2 50"));
    const single = line([[0, 5, null], [1, 6, 1], [2, 9, null]]);
    assert.ok(single.svg.includes("M1 5L1 7"), "draw an isolated interval as a whisker");
    assert.ok(!single.svg.includes('fill-opacity="0.2"'));
    const none = line([[0, 3, null], [1, 4, "—"]]);
    assert.equal(none.axis.join(","), "3,4");
    assert.ok(!none.svg.includes('fill-opacity="0.2"'));

    // Dumbbell -> zebra band + thicker link
    const dbTbl = { columns: ["m", "a", "b"], rows: [["A", 0.5, 0.7], ["B", 0.6, 0.8]] };
    const dbPlan = LP.CHARTS.dumbbell.prepare({ type: "dumbbell", x: "m", series: [{ y: "a" }, { y: "b" }] }, dbTbl, st);
    const dc = mkCtx();
    dbPlan.draw(dc);
    assert.ok(dc.out.join("").includes('data-part="zebra"'), "dumbbell emits zebra bands");

    // Horizontal box with points + mean -> zebra band, soft white-edged seed dots BEFORE solid mean marker
    const boxTbl = { columns: ["g", "y"], rows: [["A", 0.4], ["A", 0.5], ["A", 0.6], ["B", 0.55], ["B", 0.65], ["B", 0.75]] };
    const boxPlan = LP.CHARTS.box.prepare({ type: "box", group: "g", y: "y", series: [], opts: { horizontal: true, points: true, mean: true } }, boxTbl, st);
    const xc = mkCtx();
    boxPlan.draw(xc);
    const boxSvg = xc.out.join("");
    assert.ok(boxSvg.includes('data-part="zebra"'), "horizontal box emits zebra bands");
    assert.ok(boxSvg.includes('fill-opacity="0.78" stroke="#ffffff" stroke-width="0.45"'), "seed dots use soft fill + white border");
    assert.ok(boxSvg.lastIndexOf('fill-opacity="0.78"') < boxSvg.lastIndexOf('stroke-width="0.65"'), "seed dots drawn before mean triangle");
  }

  console.log("visual_focus.test.js: ok");
})().catch((e) => { console.error(e); process.exit(1); });
