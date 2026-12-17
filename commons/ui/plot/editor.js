// LorePlot.edit(): the figure editor, a full-screen dialog over the host page.
//
//   const r = await LorePlot.edit({
//     spec,            // a spec to re-open (null: start from data)
//     title,           // shown in the bar ("新圖", the file name)
//     target,          // "paper" | "slide" | null (standalone): the default style and the 完成 label
//     macros,          // KaTeX macros (the document's notation registry)
//     api,             // "/plot/api" (null: demo, no server — CSV/TSV/JSON in the page, SVG export only)
//     styles,          // style list (default: GET <api>/styles, or styles/*.json next to this file)
//     kind,            // "equation": start from the equation catalogue (docs/plot.md §10) instead of data
//     latex,           // with kind "equation": a paper's LaTeX to start 「從論文的式子」 with
//     notation,        // the document's notation entries (lore-notation): variables' colour roles come from them
//     pageWidth,       // mm: the document's width (a paper's \linewidth); a new figure starts at it, chip 「本文」
//     save,            // async ({ spec, svg, w, h, frames }) → true | message; 完成 calls it (null: no 完成);
//                      //   frames(n) → the SVGs of an equation figure's animation (LorePlot.eq.frameSvgs)
//   });                // → { spec, svg } when saved, null when closed
//
// Editor chrome uses the app theme (theme.css tokens, base.css widgets); the figure never does.
// Needs plot.js loaded first; uses LoreShell (shell.js) for toast/menus when the page has it.
(() => {
  "use strict";
  const LP = window.LorePlot;
  if (!LP) throw new Error("plot.js must load before editor.js");
  const $ = (s, r = document) => r.querySelector(s);
  const clone = (o) => (o == null ? o : JSON.parse(JSON.stringify(o)));
  const isNum = (v) => typeof v === "number" && Number.isFinite(v);
  function h(tag, attrs, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs ?? {})) {
      if (v == null || v === false) continue;
      if (k === "class") e.className = v;
      else if (k.startsWith("on")) e[k] = v;
      else if (k === "text") e.textContent = v;
      else e.setAttribute(k, v === true ? "" : v);
    }
    for (const c of kids.flat()) if (c != null && c !== false) e.append(c instanceof Node ? c : document.createTextNode(String(c)));
    return e;
  }
  const ic = (name) => (typeof window.icon === "function" ? window.icon(name) : document.createTextNode(""));
  const toast = (m, o) => (window.LoreShell?.toast ? window.LoreShell.toast(m, o) : console.log(m));
  function iconBtn(name, label, fn, cls = "ico") {
    const b = h("button", { type: "button", class: cls, "aria-label": label, title: label });
    b.append(ic(name));
    b.onclick = fn;
    return b;
  }
  function menu(anchor, items) {
    if (window.LoreShell?.menu) return window.LoreShell.menu(anchor, items);
    const m = h("div", { class: "menu" });
    for (const it of items) {
      if (!it || it.sep) { m.append(h("div", { class: "menu-sep" })); continue; }
      const b = h("button", { type: "button" }, it.label);
      b.onclick = () => { m.remove(); it.run?.(); };
      m.append(b);
    }
    const r = anchor.getBoundingClientRect();
    Object.assign(m.style, { left: `${r.left}px`, top: `${r.bottom + 4}px` });
    (anchor.closest("dialog") ?? document.body).append(m);
    setTimeout(() => document.addEventListener("click", () => m.remove(), { once: true }));
  }

  // ── table text → { columns, rows } (pasted cells, CSV, TSV, JSON) ─────
  function parseDelimited(text) {
    const lines = text.replace(/\r\n?/g, "\n").split("\n").filter((l) => l.trim() !== "");
    if (!lines.length) return null;
    const sep = lines[0].includes("\t") ? "\t" : lines[0].includes(";") && !lines[0].includes(",") ? ";" : ",";
    const split = (l) => {
      const out = [];
      let cur = "", q = false;
      for (let i = 0; i < l.length; i++) {
        const c = l[i];
        if (q) { if (c === '"' && l[i + 1] === '"') { cur += '"'; i++; } else if (c === '"') q = false; else cur += c; }
        else if (c === '"') q = true;
        else if (c === sep) { out.push(cur); cur = ""; }
        else cur += c;
      }
      out.push(cur);
      return out.map((s) => s.trim());
    };
    const rows = lines.map(split);
    const columns = rows[0].map((c, i) => c || `col${i + 1}`);
    return { columns, rows: rows.slice(1).map((r) => columns.map((_, i) => cell(r[i]))) };
  }
  function cell(s) {
    if (s == null) return null;
    const t = String(s).trim();
    if (t === "") return null;
    const n = Number(t.replace(/[−–]/g, "-"));
    return Number.isFinite(n) && /^[\s+\-−–]?[\d.]/.test(t) ? n : t;
  }
  /** "0.81 ± 0.02" columns → value + value_sd columns. */
  function splitPm(t) {
    const pm = t.columns.map((_, i) => t.rows.some((r) => /±|\\pm/.test(String(r[i] ?? ""))));
    if (!pm.some(Boolean)) return t;
    const columns = [], rows = t.rows.map(() => []);
    t.columns.forEach((c, i) => {
      columns.push(c);
      if (pm[i]) columns.push(`${c}_sd`);
      t.rows.forEach((r, k) => {
        if (!pm[i]) { rows[k].push(r[i]); return; }
        const m = String(r[i] ?? "").split(/±|\\pm/);
        rows[k].push(cell(m[0]?.replace(/[$\\{}]|textbf|mathbf/g, "")), cell(m[1]?.replace(/[$\\{}]|textbf|mathbf/g, "")));
      });
    });
    return { columns, rows, name: t.name };
  }
  function parseText(text, name = "") {
    const s = text.trim();
    if (s.startsWith("[") || s.startsWith("{")) {
      try {
        const j = JSON.parse(s);
        if (Array.isArray(j) && j.length && typeof j[0] === "object" && !Array.isArray(j[0])) {
          const columns = [...new Set(j.flatMap((o) => Object.keys(o)))];
          return { name, columns, rows: j.map((o) => columns.map((c) => cell(o[c]))) };
        }
        if (j.columns && j.rows) return { name, columns: j.columns, rows: j.rows };
      } catch {}
    }
    const t = parseDelimited(s);
    return t ? splitPm({ ...t, name }) : null;
  }
  LP.parseText = parseText;

  // ── the editor ──────────────────────────────────────────────────────
  LP.edit = function (opts = {}) {
    return new Promise((resolve) => openEditor(opts, resolve));
  };

  async function loadStyles(api) {
    if (api) {
      try {
        const r = await fetch(`${api}/styles`);
        if (r.ok) return await r.json();
      } catch {}
    }
    const base = LP.base + "styles/";
    const ids = await (await fetch(base + "index.json")).json();
    return { styles: await Promise.all(ids.map(async (i) => (await fetch(`${base}${i}.json`)).json())), default: "clean" };
  }

  const PART_BLOCK = { series: "series", group: "series", "bar-cat": "series", slice: "series", xaxis: "axes", yaxis: "axes", legend: "legend", title: "panel", panellabel: "layout", note: "notes", colorbar: "opts", cells: "opts", inset: "inset", grid: "style", axes: "axes", figure: "layout" };
  const BLOCK_TAB = { panel: "panel", series: "panel", axes: "panel", layout: "layout", legend: "layout", style: "layout", caption: "layout", opts: "more", notes: "more", inset: "more" };
  const MARKERS = [["o", "●"], ["s", "■"], ["^", "▲"], ["v", "▼"], ["D", "◆"], ["x", "✕"], ["+", "+"], ["none", "無"]];
  const DASHES = [["solid", "實線"], ["dash", "虛線"], ["dot", "點線"], ["dashdot", "點虛線"]];
  const LEG_POS = [["best", "自動"], ["upper right", "右上"], ["upper left", "左上"], ["lower right", "右下"], ["lower left", "左下"], ["upper center", "上中"], ["lower center", "下中"], ["center right", "右中"], ["outside right", "圖外右側"], ["below", "圖下方"], ["above", "圖上方"], ["direct", "線尾直接標"]];
  const TYPE_ICON = { heatmap: "grid", contour: "layers", surface: "layers", scatter3d: "layers", pie: "target", radar: "target" };
  const CAT_PALETTES = [
    { name: "學術經典", colors: ["#332288", "#44AA99", "#0072B2", "#E69F00", "#CC6677", "#88CCEE", "#117733"] },
    { name: "冷藍＋警示紅", colors: ["#1E40AF", "#0F766E", "#0284C7", "#64748B", "#DC2626"] },
    { name: "Okabe-Ito", colors: ["#0072B2", "#E69F00", "#009E73", "#D55E00", "#CC79A7", "#56B4E9", "#F0E442"] },
    { name: "高對比暖冷", colors: ["#DC2626", "#2563EB", "#D97706", "#0F766E", "#64748B"] },
  ];
  function normHex(c, fallback = "#0072b2") {
    if (typeof c !== "string") return fallback;
    const t = c.trim();
    if (/^#[0-9a-f]{6}$/i.test(t)) return t;
    if (/^#[0-9a-f]{3}$/i.test(t)) return `#${t[1]}${t[1]}${t[2]}${t[2]}${t[3]}${t[3]}`;
    return fallback;
  }
  /** Replace the spec's contents with `next` (so change() records one undo step). */
  const replaceAll = (sp, next) => { for (const k of Object.keys(sp)) delete sp[k]; Object.assign(sp, next); };

  async function openEditor(opts, resolve) {
    const api = opts.api === undefined ? (location.protocol.startsWith("http") && !/\/commons\/ui\//.test(location.pathname) ? "/plot/api" : null) : opts.api;
    const isEq = () => S.spec?.panels?.[S.pi]?.type === "equation";
    const eqMode = () => (!S.spec ? opts.kind === "equation" || opts.spec?.kind === "equation" : isEq());
    const S = { view: opts.view ?? "live", dim: "2d", spec: null, pi: 0, hist: [], fut: [], zoom: "fit", styleList: [], defStyle: "clean", last: null, open: { data: true, type: true }, acc: { chart: "type", panel: "panel", layout: "layout" }, assistOpen: false, noteOpen: new Map(), leftTab: "data", rightTab: "panel" };
    const openNoteSet = (pi = S.pi) => { let s = S.noteOpen.get(pi); if (!s) { s = new Set(); S.noteOpen.set(pi, s); } return s; };
    const dlg = h("dialog", { class: "lp-editor", "aria-label": "繪圖" });
    document.body.append(dlg);

    // top bar
    const name = h("span", { class: "lp-name" }, opts.title || "新圖");
    const undoB = iconBtn("undo", "復原 ⌘Z", () => undo());
    const redoB = iconBtn("redo", "重做 ⇧⌘Z", () => redo());
    const styleSel = h("select", { class: "set-input lp-style", "aria-label": "樣式" });
    const aiB = h("button", { type: "button", class: "ghost", "aria-label": "助手", "aria-pressed": "false" }, ic("spark"), h("span", { class: "lp-lbl" }, "助手"));
    const PLOT_TASKS = ["plot-assist", "plot-assist-vision", "plot-propose"];
    const modelChip = typeof window.LoreShell?.modelMenu === "function"
      ? window.LoreShell.modelMenu({
          task: "plot-assist",
          label: "繪圖模型",
          value: () => {
            const ov = window.LoreShell.engines?.data?.overrides?.["plot-assist"] ?? "";
            return ov && ov.includes(":") ? ov : "";
          },
          google: () => true,
          kinds: () => ["claude", "agy", "local"],
          onChange: async (ref) => {
            const next = ref || "auto";
            const overrides = {};
            for (const t of PLOT_TASKS) overrides[t] = next;
            await window.LoreShell.engines.put({ overrides });
          },
        })
      : null;
    if (modelChip) window.LoreShell.engines?.get?.(true);
    const expB = iconBtn("download", "匯出", (e) => exportMenu(e.currentTarget));
    const cancelB = h("button", { type: "button", class: "ghost" }, "取消");
    const doneB = h("button", { type: "button", class: "primary small" }, opts.target === "slide" ? "插入投影片" : opts.target === "paper" ? "存入論文" : "完成");
    const top = h("header", { class: "top lp-top" }, h("span", { class: "lp-brand" }, ic("chart"), "繪圖"), name, h("span", { class: "lp-sep" }), undoB, redoB, styleSel, aiB, modelChip, h("span", { class: "lp-grow" }), expB, cancelB, opts.save ? doneB : null);
    const left = h("aside", { class: "lp-left", "aria-label": "資料與種類" });
    const stage = h("main", { class: "lp-stage" });
    const sheet = h("div", { class: "lp-sheet" });
    stage.append(sheet);
    const right = h("aside", { class: "lp-right", "aria-label": "屬性" });
    const zoomSel = h("select", { class: "lp-zoom", "aria-label": "縮放" }, ...[["fit", "符合視窗"], ["1", "實際大小"], ["1.5", "150%"], ["2", "200%"], ["3", "300%"]].map(([v, t]) => h("option", { value: v }, t)));
    const info = h("span", { class: "lp-info" });
    const warn = h("span", { class: "lp-warn" });
    // equation figures: 互動 = the interactive view in the app theme (eqlive.js); 輸出 = the figure file as exported
    const viewSeg = h("div", { class: "seg lp-viewseg", hidden: true });
    const dimSeg = h("div", { class: "seg lp-viewseg", hidden: true });
    const marbleB = h("button", { type: "button", class: "ghost lp-marbles", hidden: true }, ic("play"), "滾珠");
    const status = h("footer", { class: "statusbar lp-status" }, info, warn, h("span", { class: "grow" }), dimSeg, marbleB, viewSeg, zoomSel);
    const assist = h("div", { class: "lp-assist", "aria-label": "助手", hidden: true });
    right.append(assist);
    const body = h("div", { class: "lp-body" }, left, h("div", { class: "lp-mid" }, stage, status), right);
    dlg.append(top, body);
    dlg.showModal();
    if (typeof window.paintIcons === "function") window.paintIcons(dlg);

    // L-Echo foreground area reporting: canvas = clear, right sidebar = room
    const focusNow = () => {
      try {
        if (window.LoreShell?.focus?.now) window.LoreShell.focus.now();
        else window.LoreFocus?.now?.();
      } catch {}
    };
    const prevFocus = (() => {
      try {
        if (typeof window.LoreFocus?.get === "function" && typeof window.LoreFocus?.set === "function") {
          const prev = window.LoreFocus.get();
          window.LoreFocus.set({ ...prev, area: () => ({ clear: stage, room: right }) });
          focusNow();
          return prev;
        }
      } catch {}
      return null;
    })();

    let closed = false;
    const close = (val) => {
      if (closed) return;
      closed = true;
      dlg.close();
      dlg.remove();
      document.removeEventListener("keydown", onKey, true);
      if (prevFocus !== null) {
        try {
          window.LoreFocus?.set?.(prevFocus);
          focusNow();
        } catch {}
      }
      resolve(val);
    };
    cancelB.onclick = async () => {
      if (S.hist.length && !(await confirmLose())) return;
      close(null);
    };
    dlg.addEventListener("cancel", (e) => { if (e.target !== dlg) return; e.preventDefault(); cancelB.click(); });
    async function confirmLose() {
      if (window.LoreShell?.ask) return (await window.LoreShell.ask(cancelB, ["放棄這次的修改？"], [{ label: "放棄", value: true }, { label: "繼續編輯", value: null, primary: true }])) === true;
      return confirm("放棄這次的修改？");
    }
    const onKey = (e) => {
      if (!dlg.open) return;
      if (window.LoreShell?.composing?.(e) || e.isComposing || e.keyCode === 229) return;
      const inField = e.target.matches?.("input, textarea, select, [contenteditable]");
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "z" && !inField) { e.preventDefault(); e.shiftKey ? redo() : undo(); }
      if ((e.metaKey || e.ctrlKey) && e.key === "Enter" && opts.save) { e.preventDefault(); doneB.click(); }
    };
    document.addEventListener("keydown", onKey, true);

    // styles
    try {
      const st = opts.styles ? { styles: opts.styles, default: opts.defaultStyle } : await loadStyles(api);
      S.styleList = st.styles ?? [];
      const want = opts.target === "slide" ? st.slide ?? "slide" : st.default ?? "clean";
      S.defStyle = S.styleList.some((s) => s.id === want) ? want : st.default ?? "clean";
    } catch (e) {
      toast("讀不到樣式：" + e.message, { err: true });
    }
    for (const s of S.styleList) styleSel.append(h("option", { value: s.id }, s.label ?? s.id));
    styleSel.onchange = () => change((sp) => { sp.style = styleSel.value; sp.size = null; }, "樣式");

    await LP.data();
    S.spec = opts.spec ? clone(opts.spec) : null;
    if (S.spec?.panels?.some((p) => p.type === "equation")) await LP.eqEditor?.assignRoles?.(api, S.spec, opts.notation);
    if (S.spec && !S.spec.panels?.length) S.spec = null;

    // ── history ──
    let typing = null;
    function change(fn, label, coalesce) {
      const before = JSON.stringify(S.spec);
      fn(S.spec);
      if (JSON.stringify(S.spec) === before) return;
      if (!(coalesce && typing === coalesce)) { S.hist.push(before); if (S.hist.length > 200) S.hist.shift(); }
      typing = coalesce ?? null;
      S.fut = [];
      refresh(label === "structure");
    }
    function undo() {
      if (!S.hist.length) return;
      S.fut.push(JSON.stringify(S.spec));
      S.spec = JSON.parse(S.hist.pop());
      typing = null;
      refresh(true);
    }
    function redo() {
      if (!S.fut.length) return;
      S.hist.push(JSON.stringify(S.spec));
      S.spec = JSON.parse(S.fut.pop());
      typing = null;
      refresh(true);
    }

    // ── render ──
    const hasPageW = isNum(opts.pageWidth) && opts.pageWidth > 0;
    let tok = 0, timer = null;
    function refresh(rebuild = true) {
      // a new figure for a document: the document's own width (opts.pageWidth, mm) until the author picks another
      if (S.spec && !S.spec.size && hasPageW && !opts.spec && !isEq()) S.spec.size = pageSize();
      undoB.disabled = !S.hist.length;
      redoB.disabled = !S.fut.length;
      if (S.spec) styleSel.value = S.spec.style ?? S.defStyle;
      if (rebuild) { buildLeft(); buildRight(); }
      clearTimeout(timer);
      timer = setTimeout(draw, 60);
    }
    const style = () => LP.styleFor(S.spec?.style ?? S.defStyle, S.styleList, S.spec?.set);
    /** The widest a figure gets: the document's width when the host gives it, else the style's widest. */
    const fullW = (st) => (hasPageW ? opts.pageWidth : undefined) ?? st.size.widths?.at(-1) ?? 175;
    function pageSize() {
      const st = style();
      const pw = hasPageW ? opts.pageWidth : st.size.w;
      return { w: pw, h: Math.min(st.size.max_h ?? 170, Math.round((st.size.h * pw) / (st.size.w || 1))) };
    }
    let live = null;
    function liveOff() {
      if (!live) return;
      live.destroy();
      live = null;
      sheet.classList.remove("lp-sheet-live");
    }
    function viewBar() {
      const eq = isEq();
      const sim = eq && !!S.spec.panels[S.pi].eq.sim;
      viewSeg.hidden = !eq;
      dimSeg.hidden = !eq || sim || S.view !== "live";
      marbleB.hidden = dimSeg.hidden || S.dim !== "3d";
      zoomSel.hidden = eq && S.view === "live";
      const segOf = (el, opts, cur, set) => {
        el.textContent = "";
        for (const [v, t] of opts) el.append(h("button", { type: "button", "aria-pressed": String(cur === v), onclick: () => { set(v); viewBar(); clearTimeout(timer); timer = setTimeout(draw, 10); } }, t));
      };
      segOf(viewSeg, [["live", "互動"], ["file", "輸出"]], S.view, (v) => { S.view = v; buildRight(); });
      segOf(dimSeg, [["2d", "2D"], ["3d", "3D"]], S.dim, (v) => { S.dim = v; live?.mode(v); });
    }
    marbleB.onclick = () => live?.marbles();
    async function draw() {
      viewBar();
      const simP = S.spec && isEq() ? S.spec.panels[S.pi].eq.sim : null;
      if (simP && S.view === "live" && LP.eqSim) {
        // a simulation: the live run; what the author changes there (weights, terms, target) is kept in the spec
        const key = JSON.stringify(simP);
        if (!live || !live.sim) {
          liveOff();
          sheet.innerHTML = "";
          sheet.style.cssText = "";
          sheet.classList.add("lp-sheet-live");
          live = LP.eqSim.mount(sheet, null, {
            role: "full",
            // a finished edit (a weight let go, a switch, a term, a dragged target, ↺): one undo step, the run goes on
            onEdit() {
              if (!live) return;
              live.key = JSON.stringify(live.sim());
              change((sp) => { sp.panels[S.pi].eq.sim = JSON.parse(live.key); }, "模擬");
            },
          });
          live.key = null;
        }
        if (live.key !== key) { live.key = key; live.update(S.spec); live.key = key; }
        info.textContent = "";
        warn.textContent = "";
        return;
      }
      if (live?.sim) liveOff();
      if (S.spec && isEq() && S.view === "live" && LP.eqLive) {
        if (!live) {
          sheet.innerHTML = "";
          sheet.style.cssText = "";
          sheet.classList.add("lp-sheet-live");
          live = LP.eqLive.mount(sheet, {});
          live.mode(S.dim);
        }
        live.update(S.spec);
        info.textContent = S.dim === "3d" ? "拖曳旋轉" : "";
        warn.textContent = "";
        return;
      }
      liveOff();
      if (!S.spec) { sheet.innerHTML = ""; sheet.append(h("div", { class: "lp-empty" }, eqMode() ? "左邊選一個式子" : "左邊匯入或貼上資料")); sheet.style.cssText = ""; return; }
      const my = ++tok;
      let r;
      try {
        r = await LP.render(S.spec, { target: opts.target, styles: S.styleList, macros: opts.macros });
      } catch (e) {
        warn.textContent = e.message;
        return;
      }
      if (my !== tok) return;
      S.last = r;
      sheet.innerHTML = r.svg;
      const svg = sheet.firstElementChild;
      const pxmm = 96 / 25.4;
      let z = S.zoom === "fit" ? Math.min((stage.clientWidth - 48) / (r.w * pxmm), (stage.clientHeight - 48) / (r.h * pxmm), 4) : +S.zoom;
      if (!(z > 0)) z = 1;
      svg.style.width = `${r.w * pxmm * z}px`;
      svg.style.height = `${r.h * pxmm * z}px`;
      info.textContent = `${round(r.w)} × ${round(r.h)} mm · ${Math.round(z * 100)}%`;
      warn.textContent = r.warnings.join("　");
      mark();
    }
    const round = (v) => Math.round(v * 10) / 10;
    zoomSel.onchange = () => { S.zoom = zoomSel.value; draw(); };
    new ResizeObserver(() => { if (S.zoom === "fit") { clearTimeout(timer); timer = setTimeout(draw, 80); } }).observe(stage);

    // click on the figure → its block
    sheet.addEventListener("click", (e) => {
      const partEl = e.target.closest?.("[data-part]");
      const panelEl = e.target.closest?.('[data-part^="panel:"]');
      if (panelEl) {
        const pi = +panelEl.dataset.part.split(":")[1];
        if (pi !== S.pi) { S.pi = pi; buildLeft(); buildRight(); mark(); }
      }
      if (!partEl) return;
      const [kind, a, b] = partEl.dataset.part.split(":");
      const key = PART_BLOCK[kind];
      if (!key) return;
      const wantTab = BLOCK_TAB[key];
      if (kind === "note" && b != null) openNoteSet(S.pi).add(+b);
      if (S.assistOpen) toggleAssist(false);
      if (wantTab && !eqMode()) {
        S.acc[wantTab] = key;
        if (S.rightTab !== wantTab) {
          S.rightTab = wantTab;
          buildRight();
        }
      }
      let target = right.querySelector(`[data-block="${key}"]`);
      if (kind === "bar-cat" || kind === "slice") {
        const catIdx = partEl.dataset.catIdx ?? a;
        const catName = partEl.dataset.cat;
        const rows = [...right.querySelectorAll(".lp-catcol-row")];
        const match = (catName != null ? rows.find((el) => el.dataset.cat === catName) : null)
          ?? (catIdx != null ? right.querySelector(`.lp-catcol-row[data-cat-idx="${catIdx}"]`) : null);
        if (match) target = match;
      } else if ((kind === "series" || kind === "group") && right.querySelector(`[data-series="${kind === "group" ? b ?? a : b ?? a}"]`)) target = right.querySelector(`[data-series="${b ?? a}"]`) ?? target;
      if (kind === "note") target = right.querySelector(`[data-note="${b}"]`) ?? target;
      const blk = target?.closest(".block");
      blk?.setOpen?.(true);
      target?.setNoteOpen?.(true);
      target?.scrollIntoView({ block: "nearest", behavior: "smooth" });
      target?.classList.add("lp-flash");
      setTimeout(() => target?.classList.remove("lp-flash"), 900);
    });
    function mark() {
      for (const g of sheet.querySelectorAll('[data-part^="panel:"]')) g.classList.toggle("lp-cur", (S.spec?.panels?.length ?? 0) > 1 && +g.dataset.part.split(":")[1] === S.pi);
    }

    // ── left: tabbed Data / Chart Type ──
    function makeTabs(tabs, cur, set) {
      return h("div", { class: "lp-tabs", role: "tablist" },
        ...tabs.map(([id, label, count]) => h("button", {
          type: "button",
          role: "tab",
          "aria-selected": String(cur === id),
          onclick: () => { if (cur !== id) set(id); },
        }, label, count ? h("span", { class: "lp-tcnt" }, count) : null)),
      );
    }

    function buildLeft() {
      const prevBody = left.querySelector(".lp-pbody");
      const keep = prevBody ? prevBody.scrollTop : left.scrollTop;
      left.textContent = "";
      if (eqMode() && LP.eqEditor) {
        left.classList.remove("lp-tabbed");
        left.append(...LP.eqEditor.left(K));
        if (typeof window.paintIcons === "function") window.paintIcons(left);
        return;
      }
      left.classList.add("lp-tabbed");
      const tables = Object.entries(S.spec?.data ?? {});
      if (!S.spec && S.leftTab === "chart") S.leftTab = "data";
      const tabs = S.spec
        ? [["data", "資料", tables.length ? String(tables.length) : ""], ["chart", "圖表"]]
        : [["data", "資料"]];
      const pbody = h("div", { class: "lp-pbody" });
      left.append(makeTabs(tabs, S.leftTab, (id) => { S.leftTab = id; buildLeft(); }), pbody);

      const p = panel();
      if (S.leftTab === "data") {
        const fileIn = h("input", { type: "file", hidden: true, accept: ".csv,.tsv,.txt,.json,.xlsx,.tex,text/csv,application/json" });
        fileIn.onchange = () => { if (fileIn.files[0]) importFile(fileIn.files[0]); fileIn.value = ""; };
        const actRow = h("div", { class: "lp-row lp-actrow" },
          h("button", { type: "button", class: "ghost", onclick: () => fileIn.click() }, ic("upload"), "匯入檔案"),
          h("button", { type: "button", class: "ghost", onclick: pasteDialog }, ic("copy"), "貼上表格"),
          fileIn);
        pbody.append(actRow);
        for (const [id, t] of tables) {
          const inUse = p && p.data === id;
          const head = h("div", { class: "lp-thead" },
            h("span", { class: "lp-tname", title: t.name || id }, t.name || id),
            h("span", { class: "lp-dim" }, `${t.rows?.length ?? 0}×${t.columns?.length ?? 0}`),
            h("span", { class: "lp-grow" }),
            inUse ? h("span", { class: "lp-inuse" }, "使用中") : (p ? h("button", { type: "button", class: "ghost lp-use", onclick: () => change((sp) => { sp.panels[S.pi].data = id; }, "structure") }, "用在這張子圖") : null),
            iconBtn("fit", "展開表格", () => expandTableDialog(id, t), "ico tiny"),
            iconBtn("trash", "刪除這份資料", () => {
              if (S.spec.panels.some((q) => q.data === id)) return toast("還有子圖在用這份資料");
              change((sp) => { delete sp.data[id]; }, "structure");
            }, "ico tiny"));
          pbody.append(h("section", { class: "lp-tcard" }, head, dataGrid(id, t)));
        }
      } else if (S.spec) {
        const bType = block(null, "種類", "type");
        const grid = h("div", { class: "lp-types" });
        for (const t of LP.TYPES.filter((x) => x.group !== "equation")) {
          const b = h("button", { type: "button", "aria-pressed": String(p?.type === t.id), "data-type": t.id, title: t.label }, h("span", { class: "lp-tico" }, ic(TYPE_ICON[t.id] ?? "chart")), h("span", { class: "lp-tlbl" }, t.short ?? t.label));
          b.onclick = () => setType(t.id);
          grid.append(b);
        }
        bType.body.append(grid);
        pbody.append(bType);
        const bFmt = block(null, "格式", "format");
        const ranked = LP.suggestFormats(S.spec, S.pi);
        const order = new Map(ranked.map((r, k) => [r.code, k]));
        const fl = LP.formatsFor(p.type).slice().sort((a, b) => (order.get(a.code) ?? 99) - (order.get(b.code) ?? 99));
        const fg = h("div", { class: "lp-fmts" });
        fl.forEach((f, k) => {
          const why = ranked.find((r) => r.code === f.code)?.why ?? [];
          const b = h("button", { type: "button", "data-code": f.code, "aria-pressed": String(p.format === f.code || (f.code.startsWith("C") && S.spec.format === f.code)), title: [f.note, why.join("、")].filter(Boolean).join("　") },
            h("span", {}, f.label), k === 0 && !f.code.startsWith("C") ? h("i", {}, "建議") : null);
          b.onclick = () => change((sp) => replaceAll(sp, LP.applyFormat(sp, S.pi, f.code, style())), "structure");
          fg.append(b);
        });
        bFmt.body.append(fg);
        pbody.append(bFmt);
        accordionize(pbody, "chart");
      }
      if (typeof window.paintIcons === "function") window.paintIcons(left);
      pbody.scrollTop = keep;
    }
    function dataGrid(id, t, o = {}) {
      const box = h("div", { class: "lp-gridbox" });
      const wrap = h("div", { class: "lp-grid" });
      const tbl = h("table", {});
      const max = o.full ? t.rows.length : 200;
      const canDel = t.rows.length > 1;
      const tr0 = h("tr", {});
      t.columns.forEach((c) => {
        const th = h("th", { contenteditable: "plaintext-only", spellcheck: "false", title: c }, c);
        th.onblur = () => {
          const v = th.textContent.trim();
          if (!v || v === c) return;
          th.title = v;
          o.onEdit?.();
          change((sp) => renameColumn(sp, id, c, v), "structure");
          o.onStruct?.();
        };
        tr0.append(th);
      });
      if (canDel) tr0.append(h("th", { class: "lp-delcol", "aria-label": "操作" }));
      tbl.append(h("thead", {}, tr0));
      const tb = h("tbody", {});
      t.rows.slice(0, max).forEach((r, ri) => {
        const tr = h("tr", {});
        t.columns.forEach((_, ci) => {
          const val = r[ci] == null ? "" : String(r[ci]);
          const td = h("td", { contenteditable: "plaintext-only", spellcheck: "false", title: val || undefined }, val);
          td.onblur = () => {
            const v = cell(td.textContent);
            if (v === r[ci]) return;
            td.title = v == null ? "" : String(v);
            o.onEdit?.();
            change((sp) => { sp.data[id].rows[ri][ci] = v; }, "data");
          };
          td.onkeydown = (e) => {
            if (window.LoreShell?.composing?.(e) || e.isComposing || e.keyCode === 229) return;
            if (e.key === "Enter") { e.preventDefault(); td.blur(); }
          };
          tr.append(td);
        });
        if (canDel) {
          const delB = h("button", {
            type: "button",
            class: "lp-rowdel",
            "aria-label": "刪除這一列",
            title: "刪除這一列",
            onclick: () => {
              o.onEdit?.();
              change((sp) => {
                if ((sp.data[id]?.rows?.length ?? 0) <= 1) return;
                sp.data[id].rows.splice(ri, 1);
              }, "structure");
              o.onStruct?.();
            },
          }, "×");
          tr.append(h("td", { class: "lp-delcol" }, delB));
        }
        tb.append(tr);
      });
      tbl.append(tb);
      wrap.append(tbl);
      if (t.rows.length > max) wrap.append(h("div", { class: "lp-dim" }, `只顯示前 ${max} 列`));
      const addRowB = h("button", {
        type: "button",
        class: "ghost lp-addrow",
        onclick: () => {
          o.onEdit?.();
          change((sp) => {
            const dt = sp.data[id];
            if (!dt) return;
            const n = dt.rows.length + 1;
            const next = dt.columns.map((_, ci) => {
              const vals = dt.rows.map((row) => row[ci]).filter((v) => v != null && v !== "");
              const allNum = vals.length > 0 && vals.every((v) => isNum(v));
              if (allNum) return 0;
              return ci === 0 ? `項目 ${n}` : "";
            });
            dt.rows.push(next);
          }, "structure");
          o.onStruct?.();
        },
      }, "+ 新增一列");
      box.append(wrap, addRowB);
      return box;
    }
    function expandTableDialog(id, t) {
      let edited = false;
      const p = panel();
      const inUse = p && p.data === id;
      const closeTbl = () => { d.remove(); if (edited) buildLeft(); };
      const d = h("dialog", { class: "lp-tabledlg", "aria-label": t.name || id });
      const dim = h("span", { class: "lp-dim" }, `${t.rows?.length ?? 0} × ${t.columns?.length ?? 0}`);
      const head = h("div", { class: "lp-tabledlg-head" },
        h("h2", { title: t.name || id }, t.name || id),
        dim,
        inUse ? h("span", { class: "lp-inuse" }, "使用中") : null,
        h("span", { class: "lp-grow" }),
        iconBtn("x", "關閉", closeTbl, "ico"));
      const box = h("div", { class: "lp-tabledlg-box" }, head);
      let gridEl = null;
      const mountGrid = () => {
        const cur = S.spec?.data?.[id] ?? t;
        dim.textContent = `${cur.rows?.length ?? 0} × ${cur.columns?.length ?? 0}`;
        const next = dataGrid(id, cur, { full: true, onEdit: () => { edited = true; }, onStruct: mountGrid });
        if (gridEl) gridEl.replaceWith(next);
        else box.append(next);
        gridEl = next;
      };
      mountGrid();
      d.append(box);
      d.addEventListener("cancel", (e) => { e.preventDefault(); closeTbl(); });
      d.addEventListener("click", (e) => { if (e.target === d) closeTbl(); });
      dlg.append(d);
      d.showModal();
      if (typeof window.paintIcons === "function") window.paintIcons(d);
    }
    function renameColumn(sp, id, from, to) {
      const t = sp.data[id];
      t.columns = t.columns.map((c) => (c === from ? to : c));
      for (const p of sp.panels.filter((q) => (q.data ?? Object.keys(sp.data)[0]) === id)) {
        for (const k of ["x", "y", "group", "size", "event"]) if (p[k] === from) p[k] = to;
        for (const s of p.series ?? []) for (const k of ["y", "err", "err_low", "err_high", "x", "y2", "score", "truth"]) if (s[k] === from) s[k] = to;
      }
    }
    async function importFile(f) {
      try {
        let tables = null;
        const lower = f.name.toLowerCase();
        if (api) {
          const r = await fetch(`${api}/import?name=${encodeURIComponent(f.name)}`, { method: "POST", body: f });
          const j = await r.json().catch(() => ({}));
          if (!r.ok) throw new Error(j.error ?? r.statusText);
          tables = j.tables;
        } else if (/\.(xlsx|tex)$/.test(lower)) throw new Error("示範頁不能讀 XLSX／LaTeX（需要伺服器）");
        else tables = [parseText(await f.text(), f.name)].filter(Boolean);
        if (!tables?.length) throw new Error("檔案裡沒有表格");
        addTables(tables);
      } catch (e) {
        toast(e.message, { err: true, ms: 6000 });
      }
    }
    function pasteDialog() {
      const ta = h("textarea", { class: "set-input lp-paste", placeholder: "從 Excel、Google 試算表、CSV、LaTeX tabular 或 JSON 貼上；第一列是欄名", spellcheck: "false" });
      const ok = h("button", { type: "button", class: "primary small" }, "加入");
      const no = h("button", { type: "button", class: "ghost" }, "取消");
      const d = h("dialog", { class: "dialog small lp-pastedlg" }, h("div", { class: "dlg-head" }, h("h2", {}, "貼上表格")), h("div", { class: "dlg-body" }, ta), h("div", { class: "dlg-foot" }, h("span", { class: "grow" }), no, ok));
      dlg.append(d);
      d.showModal();
      ta.focus();
      no.onclick = () => d.remove();
      ok.onclick = async () => {
        const text = ta.value;
        let tables = null;
        if (/\\begin\{tabular|&.*\\\\/.test(text) && api) {
          const r = await fetch(`${api}/import?name=pasted.tex`, { method: "POST", body: text });
          tables = (await r.json().catch(() => ({}))).tables;
        } else tables = [parseText(text, "貼上")].filter(Boolean);
        if (!tables?.length) return toast("看不出表格（第一列要是欄名）", { err: true });
        d.remove();
        addTables(tables);
      };
    }
    function addTables(tables) {
      if (!S.spec) {
        const t = tables[0];
        const type = guessType(t);
        S.spec = LP.starter(type, clean(t), S.defStyle);
        tables.slice(1).forEach((tt, k) => (S.spec.data[`t${k + 2}`] = clean(tt)));
        S.hist.push("null");
        S.pi = 0;
        refresh(true);
        return;
      }
      change((sp) => {
        for (const t of tables) {
          let k = 1;
          while (sp.data[`t${k}`]) k++;
          sp.data[`t${k}`] = clean(t);
          if (sp.panels[S.pi] && tables.length === 1) sp.panels[S.pi].data = `t${k}`;
        }
      }, "structure");
    }
    const clean = (t) => ({ name: t.name ?? "", columns: [...t.columns], rows: t.rows.map((r) => t.columns.map((_, i) => (r[i] === undefined ? null : r[i]))) });
    function guessType(t) {
      const firstNumeric = t.rows.every((r) => r[0] == null || isNum(r[0]));
      return firstNumeric ? "line" : "bar";
    }
    function setType(type) {
      change((sp) => replaceAll(sp, LP.changeType(sp, S.pi, type)), "structure");
    }
    /** Another figure (.plot.json) pulled in: its tables (renamed when taken) and panels appended. */
    function mergeFigure(other) {
      change((sp) => {
        const rename = {};
        for (const [id, t] of Object.entries(other.data ?? {})) {
          let k = 1;
          while (sp.data[`t${k}`]) k++;
          sp.data[`t${k}`] = t;
          rename[id] = `t${k}`;
        }
        const first = Object.keys(other.data ?? {})[0];
        for (const q of other.panels ?? []) sp.panels.push({ ...q, data: rename[q.data ?? first] ?? q.data });
        const n = sp.panels.length;
        const cols = Math.min(n, Math.max(sp.grid?.cols ?? 1, n <= 3 ? n : 2));
        sp.grid = { ...(sp.grid ?? {}), cols, rows: Math.ceil(n / cols), labels: sp.grid?.labels && sp.grid.labels !== "none" ? sp.grid.labels : "a" };
        const st = style();
        sp.size = { w: fullW(st), h: Math.min(st.size.max_h ?? 170, (fullW(st) / cols) * 0.75 * Math.ceil(n / cols)) };
      }, "structure");
    }
    async function pickFigure(anchor) {
      const lib = opts.library ? await opts.library().catch(() => []) : [];
      const fromFile = () => {
        const fi = h("input", { type: "file", accept: ".json,application/json", hidden: true });
        fi.onchange = async () => { try { mergeFigure(JSON.parse(await fi.files[0].text())); } catch (e) { toast("不是圖的規格：" + e.message, { err: true }); } };
        dlg.append(fi);
        fi.click();
      };
      if (!lib.length) return fromFile();
      menu(anchor, [...lib.map((f) => ({ label: f.name, run: () => mergeFigure(f.spec) })), { sep: true }, { label: "從檔案…", run: fromFile }]);
    }

    // ── right: properties ──
    const panel = () => S.spec?.panels?.[S.pi];
    function block(_n, title, key, count) {
      const b = window.LoreShell?.block ? window.LoreShell.block({ n: null, title, count, open: S.open[key] ?? true }) : fallbackBlock(null, title);
      b.classList.add("lp-sec");
      b.dataset.block = key;
      return b;
    }
    function fallbackBlock(n, title) {
      const toggle = h("button", { type: "button", class: "toggle", "aria-label": "收起", "aria-expanded": "true" }, "−");
      const b = h("section", { class: "block", "data-open": "true" }, h("div", { class: "block-head" }, n ? h("span", { class: "n" }, n) : null, h("h3", {}, title), toggle));
      b.body = h("div", { class: "block-body" });
      b.append(b.body);
      b.setOpen = (on) => {
        const want = !!on;
        b.dataset.open = String(want);
        toggle.textContent = want ? "−" : "+";
        toggle.setAttribute("aria-expanded", String(want));
        toggle.setAttribute("aria-label", want ? "收起" : "展開");
      };
      toggle.onclick = () => b.setOpen(b.dataset.open !== "true");
      b.querySelector("h3").onclick = () => b.setOpen(b.dataset.open !== "true");
      return b;
    }
    function accordionize(container, tabKey) {
      const secs = [...container.querySelectorAll(":scope > .lp-sec")];
      if (!secs.length) return;
      let cur = S.acc[tabKey];
      if (cur === undefined || (cur !== "" && !secs.some((b) => b.dataset.block === cur))) {
        cur = secs[0].dataset.block;
        S.acc[tabKey] = cur;
      }
      for (const b of secs) {
        const orig = b.setOpen;
        b._origSetOpen = orig;
        b.setOpen = (on) => {
          const want = !!on;
          if (want) {
            S.acc[tabKey] = b.dataset.block;
            for (const other of secs) {
              if (other !== b && other.dataset.open === "true") other._origSetOpen(false);
            }
          } else if (S.acc[tabKey] === b.dataset.block) {
            S.acc[tabKey] = "";
          }
          orig(want);
        };
        orig(b.dataset.block === cur);
      }
    }
    const row = (label, ...ctl) => h("label", { class: "lp-f" }, h("span", { class: "k" }, label), ...ctl);
    function text(get, set, ph, co) {
      const i = h("input", { class: "set-input", value: get() ?? "", placeholder: ph ?? "", spellcheck: "false" });
      i.oninput = () => change(() => set(i.value), "edit", co ?? i);
      return i;
    }
    function number(get, set, o = {}) {
      const v0 = get();
      const i = h("input", { class: "set-input lp-num", type: "number", step: o.step ?? "any", value: isNum(v0) ? String(Math.round(v0 * 1000) / 1000) : v0 ?? "", placeholder: o.ph ?? "自動" });
      if (o.min != null) i.min = o.min;
      i.oninput = () => change(() => set(i.value === "" ? null : +i.value), "edit", i);
      return i;
    }
    function select(get, set, options, o = {}) {
      const s = h("select", { class: "set-input" }, ...options.map(([v, t]) => h("option", { value: v ?? "" }, t)));
      s.value = get() ?? "";
      s.onchange = () => change(() => set(s.value === "" ? null : s.value), o.structure ? "structure" : "edit");
      return s;
    }
    function check(get, set, label) {
      const c = h("input", { type: "checkbox" });
      c.checked = !!get();
      c.onchange = () => change(() => set(c.checked), "structure");
      return h("label", { class: "lp-check" }, c, label);
    }
    function seg(get, set, options) {
      const g = h("div", { class: "seg" });
      for (const [v, t] of options) {
        const b = h("button", { type: "button", "aria-pressed": String((get() ?? options[0][0]) === v) }, t);
        b.onclick = () => change(() => set(v), "structure");
        g.append(b);
      }
      return g;
    }
    function color(get, set, auto) {
      const c = h("input", { type: "color", class: "lp-color", value: get() || auto || "#000000" });
      c.oninput = () => change(() => set(c.value), "edit", c);
      const wrap = h("span", { class: "lp-colorw" }, c);
      if (get()) wrap.append(iconBtn("x", "用樣式的顏色", () => change(() => set(null), "structure"), "ico tiny"));
      return wrap;
    }
    const columnsOf = (p) => (S.spec.data[p?.data] ?? Object.values(S.spec.data)[0])?.columns ?? [];
    const colSel = (p, get, set, none = "—") => select(get, set, [[null, none], ...columnsOf(p).map((c) => [c, c])], { structure: true });

    function buildRight() {
      const prevBody = right.querySelector(".lp-pbody");
      const keepScroll = prevBody ? prevBody.scrollTop : right.scrollTop;
      for (const b of right.querySelectorAll(".block")) S.open[b.dataset.block] = b.dataset.open === "true";
      for (const ch of [...right.children]) if (ch !== assist) ch.remove();
      if (assist.parentNode !== right) right.append(assist);
      const put = (el) => right.insertBefore(el, assist);
      if (!S.spec) {
        right.classList.remove("lp-tabbed");
        const msg = h("p", { class: "lp-dim lp-pad" }, "先放資料");
        msg.hidden = S.assistOpen;
        assist.hidden = !S.assistOpen;
        put(msg);
        return;
      }
      const sp = S.spec, p = panel();
      const st = style();
      const isEqPanel = p.type === "equation";
      if (isEqPanel) {
        right.classList.remove("lp-tabbed");
      } else {
        right.classList.add("lp-tabbed");
      }

      const mount = isEqPanel ? right : h("div", { class: "lp-pbody" });
      const addMount = (...els) => { for (const el of els) if (el) isEqPanel ? put(el) : mount.append(el); };
      if (!isEqPanel) {
        const pCount = sp.panels.length > 1 ? `${S.pi + 1}/${sp.panels.length}` : "";
        const tabs = [["panel", "子圖", pCount], ["layout", "版面"], ["more", "進階"]];
        if (!tabs.some(([id]) => id === S.rightTab)) S.rightTab = "panel";
        const tabsEl = makeTabs(tabs, S.assistOpen ? null : S.rightTab, (id) => {
          S.rightTab = id;
          if (S.assistOpen) toggleAssist(false);
          else buildRight();
        });
        mount.hidden = S.assistOpen;
        assist.hidden = !S.assistOpen;
        put(tabsEl);
        put(mount);
      }

      const show = (tab) => isEqPanel || S.rightTab === tab;

      // 版面: page size targets, grid, shared legend / axes / colours, other figures
      if (show("layout") && !(p.type === "equation" && S.view === "live")) {
        const bL = block(null, "版面", "layout");
        const widths = st.size.widths ?? [];
        const maxH = isNum(st.size.max_h) ? st.size.max_h : 170;
        const rawTargets = [
          ...(hasPageW ? [["本文", opts.pageWidth, null]] : []),
          ["單欄", widths[0], null],
          widths.length >= 3 ? ["1.5 欄", widths[1], null] : null,
          ["雙欄", widths.at(-1), null],
          ["整頁", fullW(st), maxH],
        ].filter((t) => t && isNum(t[1]));
        const targets = [];
        for (const t of rawTargets) {
          const dup = targets.some((u) => Math.abs(u[1] - t[1]) < 0.1 && (u[2] == null) === (t[2] == null) && (u[2] == null || Math.abs(u[2] - t[2]) < 0.1));
          if (!dup) targets.push(t);
        }
        const curW = sp.size?.w ?? st.size.w;
        const curH = sp.size?.h ?? st.size.h;
        const sizeRow = h("div", { class: "lp-row" }, ...targets.map(([name, w, hh]) => {
          const on = Math.abs(curW - w) < 0.05 && (hh == null
            ? !targets.some((u) => u[2] != null && Math.abs(u[1] - w) < 0.05 && Math.abs(curH - u[2]) < 0.05)
            : Math.abs(curH - hh) < 0.05);
          const lbl = hh != null ? `${name} ${round(w)}×${round(hh)}` : `${name} ${round(w)}`;
          const b = h("button", { type: "button", class: "ghost lp-chipbtn", "aria-pressed": String(on) }, lbl);
          b.onclick = () => change((s2) => { s2.size = { w, h: hh ?? s2.size?.h ?? st.size.h }; }, "structure");
          return b;
        }));
        bL.body.append(sizeRow,
          row("寬 × 高", number(() => sp.size?.w ?? st.size.w, (v) => { sp.size = { w: v ?? st.size.w, h: sp.size?.h ?? st.size.h }; }, { step: 1 }), h("span", { class: "lp-x" }, "×"), number(() => sp.size?.h ?? st.size.h, (v) => { sp.size = { w: sp.size?.w ?? st.size.w, h: v ?? st.size.h }; }, { step: 1 }), h("span", { class: "lp-x" }, "mm")),
          row("子圖", number(() => sp.grid?.cols ?? 1, (v) => { sp.grid = { ...(sp.grid ?? {}), cols: Math.max(1, Math.round(v ?? 1)) }; }, { step: 1, min: 1 }), h("span", { class: "lp-x" }, "欄 ×"),
            number(() => sp.grid?.rows ?? 1, (v) => { sp.grid = { ...(sp.grid ?? {}), rows: Math.max(1, Math.round(v ?? 1)) }; }, { step: 1, min: 1 }), h("span", { class: "lp-x" }, "列")),
          row("間距 mm", number(() => sp.grid?.gap ?? 5, (v) => { sp.grid = { ...(sp.grid ?? {}), gap: v ?? 5 }; }, { step: 0.5 })),
          row("子圖標", seg(() => sp.grid?.labels ?? (sp.panels.length > 1 ? "a" : "none"), (v) => { sp.grid = { ...(sp.grid ?? {}), labels: v }; }, [["none", "無"], ["a", "a"], ["A", "A"], ["(a)", "(a)"]])));
        if (sp.panels.length > 1) {
          bL.body.append(
            row("共用圖例", seg(() => sp.grid?.legend ?? "none", (v) => { sp.grid = { ...(sp.grid ?? {}), legend: v === "none" ? undefined : v }; }, [["none", "各自"], ["top", "上"], ["right", "右"], ["bottom", "下"]])),
            h("div", { class: "lp-row" },
              check(() => sp.grid?.sharey, (v) => { sp.grid = { ...(sp.grid ?? {}), sharey: v || undefined }; }, "共用 y 軸"),
              check(() => sp.grid?.sharex, (v) => { sp.grid = { ...(sp.grid ?? {}), sharex: v || undefined }; }, "共用 x 軸"),
              check(() => sp.grid?.share_color, (v) => { sp.grid = { ...(sp.grid ?? {}), share_color: v || undefined }; }, "共用色條")));
        }
        const mergeB = h("button", { type: "button", class: "ghost" }, ic("plus"), "併入其他圖…");
        mergeB.onclick = () => pickFigure(mergeB);
        bL.body.append(mergeB);
        addMount(bL);
      }

      if (isEqPanel && LP.eqEditor) addMount(...LP.eqEditor.right(K));
      else if (show("panel")) {
        // 子圖
        const bP = block(null, "子圖", "panel", sp.panels.length > 1 ? `${S.pi + 1}/${sp.panels.length}` : "");
        let dragFrom = null;
        const tabs = h("div", { class: "lp-row lp-ptabs" }, ...sp.panels.map((q, k) => {
          const b = h("button", { type: "button", class: "ghost lp-chipbtn", draggable: "true", "aria-pressed": String(k === S.pi), title: `${LP.CHARTS[q.type]?.label ?? q.type}（拖曳排順序）` }, `${String.fromCharCode(97 + k)} ${LP.CHARTS[q.type]?.label ?? q.type}`);
          b.onclick = () => { S.pi = k; buildLeft(); buildRight(); mark(); };
          b.ondragstart = (e) => { dragFrom = k; e.dataTransfer.effectAllowed = "move"; };
          b.ondragover = (e) => { e.preventDefault(); b.classList.add("lp-dropto"); };
          b.ondragleave = () => b.classList.remove("lp-dropto");
          b.ondrop = (e) => {
            e.preventDefault();
            if (dragFrom == null || dragFrom === k) return;
            change((s2) => { const [m] = s2.panels.splice(dragFrom, 1); s2.panels.splice(k, 0, m); S.pi = k; }, "structure");
          };
          return b;
        }));
        const growGrid = (s2) => {
          const n = s2.panels.length, cols = s2.grid?.cols ?? 1, rows = s2.grid?.rows ?? 1;
          if (n > cols * rows) s2.grid = { ...(s2.grid ?? {}), cols: cols <= rows ? cols + 1 : cols, rows: cols <= rows ? rows : rows + 1, labels: s2.grid?.labels && s2.grid.labels !== "none" ? s2.grid.labels : "a" };
          if ((s2.size?.w ?? st.size.w) < fullW(st)) s2.size = { w: fullW(st), h: s2.size?.h ?? st.size.h };
        };
        const addB = iconBtn("plus", "加一張子圖", () => menu(addB, [
          { label: "複製這張子圖", run: () => change((s2) => { const cp = clone(s2.panels[S.pi]); cp.title = ""; s2.panels.splice(S.pi + 1, 0, cp); growGrid(s2); S.pi += 1; }, "structure") },
          { sep: true },
          ...LP.TYPES.filter((x) => x.group !== "equation").map((t) => ({ label: t.label, run: () => change((s2) => { const tb = s2.data[s2.panels[S.pi].data] ?? Object.values(s2.data)[0]; const np = LP.starterPanel(t.id, tb); np.data = s2.panels[S.pi].data; s2.panels.splice(S.pi + 1, 0, np); growGrid(s2); S.pi += 1; }, "structure") })),
        ]), "ico small");
        tabs.append(addB);
        if (sp.panels.length > 1) tabs.append(iconBtn("trash", "刪除這張子圖", () => change((s2) => { s2.panels.splice(S.pi, 1); S.pi = Math.max(0, S.pi - 1); }, "structure"), "ico small"));
        bP.body.append(tabs, row("標題", text(() => p.title, (v) => (p.title = v), "可寫 $…$")));
        if ((sp.grid?.cols ?? 1) > 1 || (sp.grid?.rows ?? 1) > 1) bP.body.append(row("佔", number(() => p.span ?? 1, (v) => (p.span = v && v > 1 ? Math.round(v) : undefined), { step: 1, min: 1 }), h("span", { class: "lp-x" }, "欄 ×"), number(() => p.rowspan ?? 1, (v) => (p.rowspan = v && v > 1 ? Math.round(v) : undefined), { step: 1, min: 1 }), h("span", { class: "lp-x" }, "列")));
        bP.body.append(row("資料", select(() => p.data, (v) => (p.data = v), Object.entries(sp.data).map(([id, t]) => [id, t.name || id]), { structure: true })));
        const colsFor = {
          line: [["x", "x 欄"]], bar: [["x", "類別欄"]], radar: [["x", "軸名稱欄"]], heatmap: [["x", "列名欄"]],
          scatter: [["x", "x 欄"], ["y", "y 欄"], ["group", "分組欄"], ["size", "大小欄"]],
          box: [["group", "分組欄（長格式）"], ["hue", "條件欄"], ["y", "數值欄（長格式）"]], violin: [["group", "分組欄（長格式）"], ["hue", "條件欄"], ["y", "數值欄（長格式）"]],
          ridge: [["group", "分組欄（長格式）"], ["y", "數值欄（長格式）"]],
          km: [["x", "時間欄"], ["event", "事件欄（1／0）"], ["group", "分組欄"]],
          pie: [["x", "名稱欄"]], dumbbell: [["x", "類別欄"]], area: [["x", "x 欄"]],
          contour: [["x", "x 欄"], ["y", "y 欄"], ["z", "z 欄"]], surface: [["x", "x 欄"], ["y", "y 欄"], ["z", "z 欄"]], scatter3d: [["x", "x 欄"], ["y", "y 欄"], ["z", "z 欄"], ["group", "分組欄"]],
        }[p.type] ?? [];
        for (const [k, label] of colsFor) bP.body.append(row(label, colSel(p, () => p[k], (v) => { p[k] = v; })));
        addMount(bP);

        // 要畫的數據
        if (!["heatmap", "km", "contour", "surface", "scatter3d"].includes(p.type)) addMount(seriesBlock(p, st));
      }

      // 軸
      const simP = p.type === "equation" && !!p.eq?.sim;
      if (show("panel") && !["radar", "pie", "surface", "scatter3d"].includes(p.type) && !simP) {
        const bA = block(null, "軸", "axes");
        const clipY = p.type === "equation" && !!LP.eqClipped?.(p, st);
        for (const [k, nm] of [["xaxis", "x"], ["yaxis", "y"]]) {
          const ax = (p[k] ??= {});
          const g = h("div", { class: "lp-group" }, h("div", { class: "lp-gh" }, `${nm} 軸`));
          g.append(row("標籤", text(() => ax.label, (v) => (ax.label = v), "可寫 $\\alpha$")),
            row("單位", text(() => ax.unit, (v) => (ax.unit = v || undefined), "mm")),
            row("範圍", number(() => ax.min, (v) => (ax.min = v ?? undefined), { ph: clipY && k === "yaxis" ? "已裁切" : undefined }), h("span", { class: "lp-x" }, "到"), number(() => ax.max, (v) => (ax.max = v ?? undefined), { ph: clipY && k === "yaxis" ? "已裁切" : undefined })),
            row("刻度", text(() => (ax.ticks ?? []).join(", "), (v) => (ax.ticks = v.trim() ? v.split(/[,\s]+/).map(Number).filter(Number.isFinite) : undefined), "自動，或 0, 0.5, 1")),
            row("格式", select(() => ax.fmt, (v) => (ax.fmt = v ?? undefined), [[null, "自動"], [".1f", "0.1"], [".2f", "0.12"], [".3f", "0.123"], ["%", "百分比"], [".1%", "12.3%"], ["d", "整數"], ["e", "10ⁿ"]])),
            row("尺度", select(() => ax.scale ?? (ax.log ? "log" : "linear"), (v) => { ax.scale = v === "linear" ? undefined : v; delete ax.log; if (v === "stretch" && !ax.segments) ax.segments = [[0.8, 1, 3]]; }, [["linear", "線性"], ["log", "對數 log₁₀"], ["symlog", "對稱對數"], ["stretch", "分段拉伸／斷軸"]], { structure: true })));
          if (ax.scale === "symlog") g.append(row("線性區", number(() => ax.linthresh, (v) => (ax.linthresh = v ?? undefined), { ph: "1" })));
          if (ax.scale === "stretch") g.append(row("分段", text(() => (ax.segments ?? []).map((q) => `${q[0]}–${q[1]}×${q[2]}`).join(", "), (v) => (ax.segments = v.split(/[,;]/).map((t) => t.match(/(-?[\d.]+)\s*[-–~]\s*(-?[\d.]+)\s*[x×*]\s*([\d.]+)/)).filter(Boolean).map((m) => [+m[1], +m[2], +m[3]])), "0.8–1×3, 0.2–0.5×0（0 ＝斷開）")));
          g.append(h("div", { class: "lp-row" },
              check(() => ax.minor, (v) => (ax.minor = v || undefined), "次刻度"),
              check(() => ax.reverse, (v) => (ax.reverse = v || undefined), "反向"),
              check(() => ax.grid, (v) => (ax.grid = v), "格線"),
              check(() => ax.hidden, (v) => (ax.hidden = v || undefined), "隱藏")));
          if (k === "xaxis") g.append(row("字旋轉", select(() => String(ax.rotate ?? 0), (v) => (ax.rotate = +v || undefined), [["0", "0°"], ["30", "30°"], ["45", "45°"], ["90", "90°"]])));
          bA.body.append(g);
        }
        addMount(bA);
      }

      // 圖例
      if (show("layout") && !simP) {
        const bG = block(null, "圖例", "legend");
        const lg = (p.legend ??= {});
        bG.body.append(
          h("div", { class: "lp-row" }, check(() => lg.show !== false, (v) => (lg.show = v ? undefined : false), "顯示"), check(() => lg.frame ?? st.legend.frame, (v) => (lg.frame = v), "外框")),
          row("位置", select(() => lg.pos ?? st.legend.pos ?? "best", (v) => (lg.pos = v), LEG_POS)),
          row("欄數", number(() => lg.cols, (v) => (lg.cols = v ? Math.max(1, Math.round(v)) : undefined), { step: 1, min: 1 })),
          row("字級 pt", number(() => lg.size, (v) => (lg.size = v ?? undefined), { step: 0.5 })),
          row("標題", text(() => lg.title, (v) => (lg.title = v || undefined))));
        addMount(bG);
      }

      if (!isEqPanel && show("more")) {
        const ob = optsBlock(p);
        if (ob) addMount(ob);
        addMount(notesBlock(p));
        if (["line", "roc", "pr", "scatter", "km"].includes(p.type)) {
          const bI = block(null, "放大小圖", "inset");
          const on = !!p.inset;
          bI.body.append(h("div", { class: "lp-row" }, check(() => on, (v) => (p.inset = v ? { x: [0, 0.2], y: [0.6, 1], at: [0.45, 0.35, 0.45, 0.45] } : null), "顯示")));
          if (on) {
            const r4 = (arr, k) => number(() => p.inset[arr][k], (v) => { p.inset[arr][k] = v ?? 0; }, { step: 0.01 });
            bI.body.append(row("x 範圍", r4("x", 0), h("span", { class: "lp-x" }, "到"), r4("x", 1)), row("y 範圍", r4("y", 0), h("span", { class: "lp-x" }, "到"), r4("y", 1)),
              row("位置", r4("at", 0), r4("at", 1)), row("大小", r4("at", 2), r4("at", 3)));
          }
          addMount(bI);
        }
      }

      if (show("layout")) {
        addMount(styleBlock(st));
        if (opts.target === "paper") {
          const bC = block(null, "圖說", "caption");
          const ta = h("textarea", { class: "set-input lp-cap", rows: 3, placeholder: "插入論文時的 \\caption" }, sp.caption ?? "");
          ta.oninput = () => change(() => (sp.caption = ta.value), "edit", ta);
          bC.body.append(ta);
          addMount(bC);
        }
      }
      if (!isEqPanel) {
        accordionize(mount, S.rightTab);
      } else {
        for (const ch of right.children) if (ch !== assist) ch.hidden = S.assistOpen;
        assist.hidden = !S.assistOpen;
      }
      if (typeof window.paintIcons === "function") window.paintIcons(right);
      mount.scrollTop = keepScroll;
    }

    function panelCategories(p, t) {
      if (!t) return [];
      const xi = t.columns.indexOf(p.x);
      if (p.type === "pie") {
        const s = (p.series ?? []).find((q) => !q.hidden) ?? p.series?.[0];
        const yi = s ? t.columns.indexOf(s.y) : -1;
        let slices = (t.rows ?? []).map((r) => ({
          label: xi >= 0 ? String(r[xi] ?? "") : "",
          v: yi >= 0 ? LP._.num(r[yi]) : NaN,
        })).filter((q) => isNum(q.v) && q.v > 0);
        if (p.opts?.sort !== false) slices.sort((a, b) => b.v - a.v);
        if (isNum(p.opts?.other) && p.opts.other > 0) {
          const total = slices.reduce((a, q) => a + q.v, 0) || 1;
          const small = slices.filter((q) => q.v / total < p.opts.other);
          if (small.length > 1) {
            slices = [...slices.filter((q) => q.v / total >= p.opts.other), { label: p.opts.other_label ?? "Other", v: small.reduce((a, q) => a + q.v, 0) }];
          }
        }
        return slices.map((q) => q.label);
      }
      if (p.type === "box" || p.type === "violin") {
        if (p.hue) {
          const hi = t.columns.indexOf(p.hue);
          return hi >= 0 ? [...new Set((t.rows ?? []).map((r) => String(r[hi] ?? "")))] : [];
        }
        if (p.group) {
          const gi = t.columns.indexOf(p.group);
          return gi >= 0 ? [...new Set((t.rows ?? []).map((r) => String(r[gi] ?? "")))] : [];
        }
        return (p.series ?? []).filter((s) => !s.hidden).map((s) => s.label || s.y || "");
      }
      let cats = xi >= 0 ? (t.rows ?? []).map((r) => String(r[xi] ?? "")) : [];
      if (p.type === "bar" && (p.opts?.sort === "desc" || p.opts?.sort === "asc")) {
        const ser = (p.series ?? []).filter((s) => !s.hidden);
        const yCols = ser.map((s) => LP._.ncol(t, s.y));
        const key = cats.map((_, k) => yCols.reduce((a, ys) => a + (isNum(ys[k]) ? ys[k] : 0), 0));
        const order = cats.map((_, k) => k).sort((a, b) => (p.opts.sort === "desc" ? key[b] - key[a] : key[a] - key[b]));
        cats = order.map((k) => cats[k]);
      }
      return cats;
    }

    function catColorsSection(p, t, st, s) {
      const cats = panelCategories(p, t);
      const pal = st.colors.palette?.length ? st.colors.palette : LP._.ROOT_STYLE.colors.palette;
      const hasBarColors = !!(p.opts?.bar_colors && Object.keys(p.opts.bar_colors).length);
      const hasColorList = Array.isArray(p.opts?.colors) && p.opts.colors.length > 0;
      const sec = h("div", { class: "lp-catcols" });
      const resetAllBtn = h("button", {
        type: "button",
        class: "ghost lp-catcols-reset",
        hidden: !(hasBarColors || hasColorList),
        onclick: () => change(() => {
          if (p.opts) {
            delete p.opts.bar_colors;
            delete p.opts.colors;
          }
          if (s) delete s.color;
        }, "structure"),
      }, "重設配色");
      sec.append(h("div", { class: "lp-catcols-head" }, h("span", {}, "各項目顏色"), h("span", { class: "lp-grow" }), resetAllBtn));
      const palRow = h("div", { class: "lp-catpals" }, ...CAT_PALETTES.map((preset) => {
        const dots = h("span", { class: "lp-paldots" }, ...preset.colors.slice(0, 5).map((hexCol) => h("span", { class: "lp-paldot", style: `background:${hexCol}` })));
        const chip = h("button", { type: "button", class: "lp-palchip", title: `套用「${preset.name}」色盤` }, dots, h("span", {}, preset.name));
        chip.onclick = () => change(() => {
          p.opts ??= {};
          const map = {};
          cats.forEach((cat, k) => { map[cat] = preset.colors[k % preset.colors.length]; });
          p.opts.bar_colors = map;
          delete p.opts.colors;
          if (p.type === "bar" && (p.series?.length ?? 0) === 1) {
            p.opts.multicolor = true;
            delete p.opts.ramp;
          }
          if (s) delete s.color;
        }, "structure");
        return chip;
      }));
      sec.append(palRow);
      if (!cats.length) {
        sec.append(h("p", { class: "lp-dim" }, "目前沒有可配色的項目"));
        return sec;
      }
      const list = h("div", { class: "lp-catcol-list" });
      cats.forEach((cat, k) => {
        const ov = p.opts?.bar_colors && Object.prototype.hasOwnProperty.call(p.opts.bar_colors, cat) ? p.opts.bar_colors[cat] : null;
        const eff = normHex(ov || p.opts?.colors?.[k] || pal[k % pal.length] || "#0072B2");
        const crow = h("div", { class: "lp-catcol-row", "data-cat-idx": String(k), "data-cat": cat });
        const ci = h("input", { type: "color", class: "lp-color", value: eff, "aria-label": `${cat || `項目 ${k + 1}`} 顏色` });
        const lbl = h("span", { class: "lp-catcol-lbl", title: cat }, cat || `（項目 ${k + 1}）`);
        const rm = iconBtn("x", "恢復預設顏色", () => change(() => {
          if (p.opts?.bar_colors) {
            delete p.opts.bar_colors[cat];
            if (!Object.keys(p.opts.bar_colors).length) delete p.opts.bar_colors;
          }
        }, "structure"), "ico tiny lp-catcol-rm");
        rm.hidden = !ov;
        ci.oninput = () => {
          rm.hidden = false;
          resetAllBtn.hidden = false;
          change(() => {
            p.opts ??= {};
            p.opts.bar_colors = { ...(p.opts.bar_colors ?? {}), [cat]: ci.value };
            if (p.type === "bar" && (p.series?.length ?? 0) === 1) {
              p.opts.multicolor = true;
              delete p.opts.ramp;
            }
            if (s) delete s.color;
          }, "edit", ci);
        };
        crow.append(ci, lbl, rm);
        list.append(crow);
      });
      sec.append(list);
      return sec;
    }

    function seriesBlock(p, st) {
      const b = block("03", p.type === "scatter" ? "群組" : "要畫的數據", "series", p.type === "scatter" ? "" : String(p.series?.length ?? 0));
      const cols = columnsOf(p);
      const t = S.spec.data[p.data] ?? Object.values(S.spec.data)[0];
      if (p.type === "scatter") {
        const names = p.group ? [...new Set((t?.rows ?? []).map((r) => String(r[t.columns.indexOf(p.group)] ?? "")))] : [];
        if (!names.length) { b.body.append(h("p", { class: "lp-dim" }, "選了分組欄後可改每組的名稱與顏色")); return b; }
        p.series ??= [];
        names.forEach((g, i) => {
          let s = p.series.find((q) => q.group === g);
          const ensure = () => { s = p.series.find((q) => q.group === g); if (!s) { s = { group: g }; p.series.push(s); } return s; };
          const auto = (st.colors.palette ?? [])[i % (st.colors.palette?.length || 1)];
          const box = h("div", { class: "lp-ser", "data-series": String(i) },
            h("div", { class: "lp-gh" }, g),
            row("名稱", text(() => s?.label, (v) => (ensure().label = v || undefined), g)),
            row("顏色", color(() => s?.color, (v) => (ensure().color = v || undefined), auto), select(() => s?.marker, (v) => (ensure().marker = v ?? undefined), [[null, "●"], ...MARKERS.slice(1, 7)])));
          b.body.append(box);
        });
        return b;
      }
      const isSingleBar = p.type === "bar" && (p.series?.length ?? 0) === 1;
      const hasBarColors = !!(p.opts?.bar_colors && Object.keys(p.opts.bar_colors).length);
      const hasColorList = Array.isArray(p.opts?.colors) && p.opts.colors.length > 0;
      const barMode = p.opts?.ramp ? "ramp" : (p.opts?.multicolor || hasBarColors || hasColorList) ? "multicolor" : "single";
      let renderedCatCols = false;
      (p.series ?? []).forEach((s, i) => {
        const pal = st.colors.palette?.length ? st.colors.palette : LP._.ROOT_STYLE.colors.palette;
        const baseAuto = ((p.type === "line" || p.type === "roc" || p.type === "pr" || p.type === "radar") && st.colors.lines?.length ? st.colors.lines : pal)[i % pal.length];
        const auto = isSingleBar && !s.ours && st.colors.single ? st.colors.single : baseAuto;
        const showCatCols = (isSingleBar && barMode === "multicolor") || p.type === "pie" || (i === 0 && hasBarColors);
        const swatchStyle = showCatCols
          ? `background:linear-gradient(135deg,${pal[0]} 0 33%,${pal[1] ?? pal[0]} 33% 66%,${pal[2] ?? pal[0]} 66% 100%)`
          : `background:${s.color || auto}`;
        const box = h("div", { class: "lp-ser", "data-series": String(i) });
        const head = h("div", { class: "lp-gh" }, h("span", { class: "lp-swatch", style: swatchStyle }), s.label || s.y || s.score || `數據 ${i + 1}`, h("span", { class: "lp-grow" }),
          i > 0 ? iconBtn("up", "往前", () => change(() => { const a = p.series; [a[i - 1], a[i]] = [a[i], a[i - 1]]; }, "structure"), "ico tiny") : null,
          iconBtn(s.hidden ? "eyeOff" : "eye", s.hidden ? "顯示" : "隱藏", () => change(() => (s.hidden = s.hidden ? undefined : true), "structure"), "ico tiny"),
          iconBtn("trash", "刪除這組數據", () => change(() => p.series.splice(i, 1), "structure"), "ico tiny"));
        box.append(head);
        const fields = {
          roc: [["score", "分數欄"], ["truth", "真值欄（1／0）"], ["x", "或：x 欄"], ["y", "y 欄"]], pr: [["score", "分數欄"], ["truth", "真值欄（1／0）"], ["x", "或：x 欄"], ["y", "y 欄"]],
          bland: [["y", "方法 A"], ["y2", "方法 B"]],
          line: [["y", "y 欄"], ["err", "誤差欄"]], bar: [["y", "數值欄"], ["err", "誤差欄"]],
        }[p.type] ?? [["y", "數值欄"]];
        for (const [k, label] of fields) {
          box.append(row(label, colSel(p, () => s[k], (v) => {
            s[k] = v ?? undefined;
            if (k === "err" && v && p.type === "bar") {
              delete s.err_low;
              delete s.err_high;
            }
          })));
        }
        if (p.type === "bar") {
          const limits = h("details", { class: "lp-interval" }, h("summary", {}, "不對稱區間"));
          limits.open = !!(s.err_low || s.err_high);
          for (const [key, title] of [["err_low", "下界欄"], ["err_high", "上界欄"]]) {
            const control = colSel(p, () => s[key], (v) => {
              s[key] = v ?? undefined;
              if (v) delete s.err;
            });
            control.setAttribute("aria-label", title);
            limits.append(row(title, control));
          }
          box.append(limits);
        }
        box.append(row("名稱", text(() => s.label, (v) => (s.label = v), "可寫 $…$")));
        box.append(h("div", { class: "lp-row" }, check(() => s.ours, (v) => (s.ours = v || undefined), "我們的（強調色）"), p.type === "radar" ? check(() => s.ref, (v) => (s.ref = v || undefined), "參考（灰虛線）") : null));
        if (isSingleBar) {
          box.append(row("配色模式", seg(() => barMode, (v) => {
            p.opts ??= {};
            if (v === "single") {
              delete p.opts.multicolor;
              delete p.opts.ramp;
              delete p.opts.bar_colors;
              delete p.opts.colors;
            } else if (v === "multicolor") {
              p.opts.multicolor = true;
              delete p.opts.ramp;
              delete s.color;
            } else if (v === "ramp") {
              p.opts.ramp = true;
              delete p.opts.multicolor;
              delete p.opts.bar_colors;
              delete p.opts.colors;
              delete s.color;
            }
          }, [["single", "單色"], ["multicolor", "多色"], ["ramp", "漸層"]])));
        }
        if (showCatCols) {
          box.append(catColorsSection(p, t, st, s));
          renderedCatCols = true;
        } else if (!(isSingleBar && barMode === "ramp")) {
          box.append(row("顏色", color(() => s.color, (v) => (s.color = v || undefined), auto)));
        }
        if (["line", "roc", "pr", "radar", "km"].includes(p.type)) {
          box.append(row("線", select(() => s.dash, (v) => (s.dash = v ?? undefined), [[null, "樣式"], ...DASHES]), number(() => s.width, (v) => (s.width = v ?? undefined), { step: 0.1, ph: "粗細" })));
          if (p.type !== "roc" && p.type !== "pr") box.append(row("點", select(() => s.marker, (v) => (s.marker = v ?? undefined), [[null, "樣式"], ...MARKERS]), number(() => s.msize, (v) => (s.msize = v ?? undefined), { step: 0.5, ph: "大小" })));
        }
        b.body.append(box);
      });
      if (!renderedCatCols && (p.type === "pie" || hasBarColors)) {
        b.body.append(h("div", { class: "lp-ser" }, catColorsSection(p, t, st, null)));
      }
      if (!["bland"].includes(p.type) || !(p.series?.length)) {
        const used = new Set((p.series ?? []).map((s) => s.y ?? s.score));
        const free = cols.filter((c, k) => k > 0 && !used.has(c));
        const add = h("button", { type: "button", class: "ghost" }, ic("plus"), "加一組數據");
        add.onclick = () => change(() => {
          p.series ??= [];
          const c = free[0] ?? cols[1] ?? cols[0];
          p.series.push(p.type === "roc" || p.type === "pr" ? { score: c, truth: p.series[0]?.truth, label: c } : { y: c, label: c });
        }, "structure");
        b.body.append(add);
      }
      return b;
    }

    function optsBlock(p) {
      const o = (p.opts ??= {});
      const set = (k) => (v) => (o[k] = v === false || v == null || v === "" ? undefined : v);
      const get = (k) => () => o[k];
      const ck = (k, label) => check(get(k), set(k), label);
      const rowc = (...xs) => h("div", { class: "lp-row" }, ...xs.filter(Boolean));
      const num = (label, k, o2) => row(label, number(() => o[k], set(k), o2));
      const f = [];
      switch (p.type) {
        case "line": case "area":
          f.push(row("誤差", seg(() => o.err_style ?? "band", set("err_style"), [["band", "色帶"], ["bars", "誤差線"]])), row("面積", seg(() => o.area ?? "none", (v) => (o.area = v === "none" ? undefined : v), [["none", "無"], ["fill", "填色"], ["stack", "堆疊"]])),
            num("平滑", "smooth", { step: 0.05, ph: "0–0.99" }), rowc(ck("step", "階梯")));
          break;
        case "bar":
          f.push(row("排法", seg(() => o.mode ?? "grouped", set("mode"), [["grouped", "並排"], ["stacked", "堆疊"], ["percent", "百分比"]])), row("排序", seg(() => o.sort ?? "none", (v) => (o.sort = v === "none" ? undefined : v), [["none", "原順序"], ["desc", "大到小"], ["asc", "小到大"]])),
            rowc(ck("horizontal", "橫向"), ck("values", "標數值"), ck("zoom", "y 不從 0"), ck("break_mark", "斷開記號")));
          if ((p.series?.length ?? 0) === 1) {
            const t = S.spec.data[p.data] ?? Object.values(S.spec.data)[0];
            const cats = (t?.rows ?? []).map((r) => String(r[t.columns.indexOf(p.x)] ?? ""));
            f.push(row("強調類別", select(() => o.emphasis?.[0], (v) => (o.emphasis = v ? [v] : undefined), [[null, "無"], ...cats.map((c) => [c, c])], { structure: true })));
          }
          if (o.values) f.push(row("數值格式", text(() => o.fmt, set("fmt"), ".2f、%")));
          break;
        case "scatter":
          f.push(rowc(ck("ellipse", "95% 橢圓"), ck("hull", "凸包"), ck("centroids", "群組名")), rowc(ck("fit", "迴歸線＋CI"), o.fit ? check(() => o.stats !== false, (v) => (o.stats = v ? undefined : false), "r、p") : null, ck("identity", "y = x"), ck("counts", "上／下數")),
            rowc(ck("square", "正方形"), ck("no_ticks", "無刻度"), check(() => !!o.hexbin, (v) => (o.hexbin = v ? 30 : undefined), "hexbin")), num("透明度", "alpha", { step: 0.05 }));
          break;
        case "box": case "violin":
          f.push(rowc(ck("points", "資料點"), ck("mean", "平均 ▲"), ck("paired", "成對連線")), rowc(ck("horizontal", "橫向"), ck("raincloud", "雨雲"), ck("mono", "單色")), row("排序", seg(() => o.sort ?? "none", (v) => (o.sort = v === "none" ? undefined : v), [["none", "原順序"], ["desc", "中位數大→小"], ["asc", "小→大"]])));
          break;
        case "hist": f.push(num("組數", "bins", { step: 1, min: 2, ph: "FD 自動" }), rowc(ck("density", "密度"), ck("stacked", "堆疊"), ck("kde", "KDE"))); break;
        case "ridge": f.push(num("重疊", "overlap", { step: 0.1, ph: "1.6" })); break;
        case "heatmap":
          f.push(row("色彩", select(() => o.cmap, set("cmap"), [[null, "樣式"], ...LP.CMAPS.map((c) => [c, c])])),
            row("標註", seg(() => o.annot ?? (o.values === false ? "none" : "value"), set("annot"), [["value", "數值"], ["count+row%", "數＋列%"], ["none", "無"]])),
            row("正規化", seg(() => o.normalize ?? "none", (v) => (o.normalize = v === "none" ? undefined : v), [["none", "原值"], ["rows", "每列"]])),
            row("三角", seg(() => o.triangle ?? "none", (v) => (o.triangle = v === "none" ? undefined : v), [["none", "全部"], ["lower", "下"], ["upper", "上"]])),
            row("最好", select(() => o.best, set("best"), [[null, "不標"], ["col-max", "每欄最大"], ["col-min", "每欄最小"], ["row-max", "每列最大"], ["max", "全部最大"], ["min", "全部最小"]])),
            num("中心值", "center", { ph: "雙色時填 0" }), rowc(ck("colorbar", "色條"), ck("top", "欄名在上"), check(() => !!o.sep, (v) => (o.sep = v ? 1 : undefined), "白色分隔"), ck("image", "影像")),
            row("數值格式", text(() => o.fmt, set("fmt"), "d、.2f")));
          break;
        case "roc": case "pr":
          f.push(rowc(check(() => o.auc !== false, (v) => (o.auc = v ? undefined : false), "圖例寫 AUC"), p.type === "roc" ? check(() => o.diagonal !== false, (v) => (o.diagonal = v ? undefined : false), "對角線") : check(() => o.baseline !== false, (v) => (o.baseline = v ? undefined : false), "盛行率線")),
            row("AUC 名稱", text(() => o.auc_label, set("auc_label"), p.type === "roc" ? "AUC、AUROC" : "AP、AUPRC")));
          break;
        case "calib": f.push(num("組數", "bins", { step: 1, min: 3, ph: "10" })); break;
        case "dca": f.push(num("門檻上限", "max", { step: 0.05, ph: "0.6" })); break;
        case "bland": f.push(check(() => o.limits !== false, (v) => (o.limits = v ? undefined : false), "標平均差與 ±1.96 SD")); break;
        case "km": f.push(check(() => o.censor !== false, (v) => (o.censor = v ? undefined : false), "設限記號")); break;
        case "radar": f.push(rowc(check(() => o.fill !== false, (v) => (o.fill = v ? undefined : false), "填色"), ck("normalize", "各軸正規化"))); break;
        case "pie":
          f.push(row("標示", seg(() => o.labels ?? "direct", set("labels"), [["direct", "直接標"], ["legend", "圖例"]])), num("甜甜圈", "donut", { step: 0.05, ph: "0＝圓餅，0.55" }),
            num("併成 Other", "other", { step: 0.01, ph: "比例，如 0.04" }), rowc(check(() => o.total !== false, (v) => (o.total = v ? undefined : false), "中間寫總數"), check(() => o.sort !== false, (v) => (o.sort = v ? undefined : false), "大到小")), row("總數說明", text(() => o.total_label, set("total_label"), "cases")));
          break;
        case "contour": f.push(num("等高線數", "levels", { step: 1, ph: "8" }), rowc(check(() => o.lines !== false, (v) => (o.lines = v ? undefined : false), "等高線")), row("色彩", select(() => o.cmap, set("cmap"), [[null, "樣式"], ...LP.CMAPS.map((c) => [c, c])]))); break;
        case "surface": case "scatter3d":
          f.push(row("視角", number(() => o.azim, set("azim"), { step: 5, ph: "方位 −55" }), number(() => o.elev, set("elev"), { step: 5, ph: "仰角 28" })));
          if (p.type === "scatter3d") f.push(rowc(ck("walls", "投影到底面")));
          break;
      }
      if (!f.length) return null;
      const b = block("06", "選項", "opts");
      b.body.append(...f);
      return b;
    }

    const NOTE_KIND = { text: "文字", arrow: "箭頭", bracket: "顯著性", hline: "水平線", vline: "垂直線", point: "操作點" };
    function noteSummary(n) {
      const kind = NOTE_KIND[n.type] ?? "文字";
      let detail = "";
      if (n.type === "vline") detail = [n.x != null ? `x=${n.x}` : "", n.text].filter(Boolean).join(" ");
      else if (n.type === "hline") detail = [n.y != null ? `y=${n.y}` : "", n.text].filter(Boolean).join(" ");
      else if (n.type === "point" || n.type === "arrow") detail = [`(${n.x ?? 0}, ${n.y ?? 0})`, n.text].filter(Boolean).join(" ");
      else if (n.type === "bracket") detail = [`${n.x ?? 0}–${n.x2 ?? 1}`, n.text].filter(Boolean).join(" ");
      else detail = n.text || `(${n.x ?? 0}, ${n.y ?? 0})`;
      return detail ? `${kind} · ${detail}` : kind;
    }
    function notesBlock(p) {
      const b = block("07", "註記", "notes", p.notes?.length ? String(p.notes.length) : "");
      const add = h("button", { type: "button", class: "ghost lp-notes-add" }, ic("plus"), "加註記");
      add.onclick = () => menu(add, [
        { label: "文字", run: () => addNote({ type: "text", text: "text", x: 0.5, y: 0.9, coords: "axes" }) },
        { label: "箭頭", run: () => addNote({ type: "arrow", text: "", x: 0.5, y: 0.5, x2: 0.7, y2: 0.7, coords: "axes" }) },
        { label: "顯著性括號", run: () => addNote({ type: "bracket", x: 0, x2: 1, text: "*" }) },
        { label: "水平線", run: () => addNote({ type: "hline", y: 0.5, text: "" }) },
        { label: "操作點", run: () => addNote({ type: "point", x: 0.5, y: 0.5, text: "operating point" }) },
        { label: "垂直線", run: () => addNote({ type: "vline", x: 0.5, text: "" }) },
      ]);
      const addNote = (n) => change(() => { p.notes ??= []; p.notes.push(n); S.open.notes = true; S.acc.more = "notes"; openNoteSet(S.pi).add(p.notes.length - 1); }, "structure");
      b.body.append(add);

      const accordion = (p.notes?.length ?? 0) > 4;
      const openSet = openNoteSet(S.pi);
      const deleteNote = (k) => {
        const next = new Set();
        for (const idx of openSet) {
          if (idx < k) next.add(idx);
          else if (idx > k) next.add(idx - 1);
        }
        S.noteOpen.set(S.pi, next);
        change(() => p.notes.splice(k, 1), "structure");
      };

      (p.notes ?? []).forEach((n, k) => {
        const fields = [row("文字", text(() => n.text, (v) => (n.text = v), n.type === "bracket" ? "*、**、n.s.、$p<0.01$" : "可寫 $…$"))];
        const nb = (key, label) => row(label, number(() => n[key], (v) => (n[key] = v ?? undefined), { step: "any" }));
        if (n.type === "hline") fields.push(nb("y", "y"));
        else if (n.type === "vline") fields.push(nb("x", "x"));
        else if (n.type === "bracket") {
          fields.push(row("從", number(() => n.x, (v) => (n.x = v ?? 0), { step: 1, ph: "類別" }), number(() => n.s, (v) => (n.s = v ?? undefined), { step: 1, ph: "第幾組" })),
            row("到", number(() => n.x2, (v) => (n.x2 = v ?? 0), { step: 1, ph: "類別" }), number(() => n.s2, (v) => (n.s2 = v ?? undefined), { step: 1, ph: "第幾組" })), nb("y", "高度"));
        } else {
          fields.push(row("位置", number(() => n.x, (v) => (n.x = v ?? 0)), number(() => n.y, (v) => (n.y = v ?? 0))));
          if (n.type === "arrow") fields.push(row("箭尾", number(() => n.x2, (v) => (n.x2 = v ?? undefined)), number(() => n.y2, (v) => (n.y2 = v ?? undefined))));
          fields.push(row("座標", seg(() => n.coords ?? "data", (v) => (n.coords = v === "data" ? undefined : v), [["data", "資料"], ["axes", "比例 0–1"]])));
        }

        if (!accordion) {
          const box = h("div", { class: "lp-ser", "data-note": String(k) });
          box.append(h("div", { class: "lp-gh" }, NOTE_KIND[n.type] ?? "文字", h("span", { class: "lp-grow" }),
            iconBtn("trash", "刪除註記", () => deleteNote(k), "ico tiny")), ...fields);
          b.body.append(box);
          return;
        }

        let isOpen = openSet.has(k);
        const box = h("div", { class: "lp-ser lp-note-acc", "data-note": String(k), "data-open": String(isOpen) });
        const sum = h("span", { class: "lp-note-sum" }, noteSummary(n));
        const toggle = h("button", { type: "button", class: "lp-note-toggle", "aria-expanded": String(isOpen), title: noteSummary(n) }, ic("chevron"), sum);
        const del = iconBtn("trash", "刪除註記", (e) => { e.stopPropagation(); deleteNote(k); }, "ico tiny");
        const bodyDiv = h("div", { class: "lp-note-body", hidden: !isOpen }, ...fields);
        const setOpen = (v) => {
          isOpen = !!v;
          box.dataset.open = String(isOpen);
          toggle.setAttribute("aria-expanded", String(isOpen));
          bodyDiv.hidden = !isOpen;
          if (isOpen) openSet.add(k);
          else openSet.delete(k);
        };
        toggle.onclick = () => setOpen(!isOpen);
        bodyDiv.addEventListener("input", () => {
          const s = noteSummary(n);
          sum.textContent = s;
          toggle.title = s;
        });
        box.setNoteOpen = setOpen;
        box.append(h("div", { class: "lp-note-head" }, toggle, del), bodyDiv);
        b.body.append(box);
      });
      return b;
    }

    function styleBlock(st) {
      const sp = S.spec;
      const set = (k) => (v) => { sp.set ??= {}; if (v == null || v === "") delete sp.set[k]; else sp.set[k] = v; };
      const get = (k) => () => LP.getPath(st, k);
      const b = block("09", "樣式", "style", Object.keys(sp.set ?? {}).length ? `改了 ${Object.keys(sp.set).length} 項` : "");
      const pals = LP.dataSync()?.palettes ?? {};
      const palNow = typeof sp.set?.["colors.palette"] === "string" ? sp.set["colors.palette"] : "";
      const pal = st.colors.palette ?? [];
      const sw = h("div", { class: "lp-row lp-pal" }, ...pal.map((c, k) => {
        const i = h("input", { type: "color", class: "lp-color", value: c, title: `顏色 ${k + 1}` });
        i.oninput = () => change(() => { const a2 = [...pal]; a2[k] = i.value; set("colors.palette")(a2); }, "edit", i);
        return i;
      }));
      const gridRow = h("div", { class: "lp-group" }, h("div", { class: "lp-gh" }, "格線（永遠在資料後面）"),
        row("方向", seg(() => st.axes.grid, set("axes.grid"), [["none", "無"], ["y", "橫線"], ["x", "直線"], ["both", "全部"]])),
        h("div", { class: "lp-row" }, check(get("axes.grid_minor"), set("axes.grid_minor"), "次格線"), h("span", { class: "lp-x" }, "每格分"), number(get("axes.grid_density"), set("axes.grid_density"), { step: 1, min: 1 })),
        row("線", select(get("axes.grid_dash"), set("axes.grid_dash"), [["solid", "實線"], ["dash", "虛線"], ["dot", "點線"], ["dashdot", "點虛線"]]), number(get("axes.grid_width"), set("axes.grid_width"), { step: 0.1, ph: "粗細" })),
        row("顏色", color(() => sp.set?.["axes.grid_color"], set("axes.grid_color"), st.axes.grid_color), h("span", { class: "lp-x" }, "透明"), number(get("axes.grid_alpha"), set("axes.grid_alpha"), { step: 0.05 })));
      b.body.append(
        h("div", { class: "lp-dim lp-fontname" }, (st.font.family ?? [])[0] ?? ""),
        row("字級 pt", number(get("font.size"), (v) => { for (const k of ["font.size", "font.label", "font.title"]) set(k)(v); }, { step: 0.5 }), h("span", { class: "lp-x" }, "刻度"), number(get("font.tick"), set("font.tick"), { step: 0.5 })),
        row("圖例 pt", number(get("legend.size"), set("legend.size"), { step: 0.5 }), h("span", { class: "lp-x" }, "子圖標"), number(get("font.panel"), set("font.panel"), { step: 0.5 })),
        row("線寬 pt", number(get("lines.width"), set("lines.width"), { step: 0.1 }), h("span", { class: "lp-x" }, "軸"), number(get("axes.line"), set("axes.line"), { step: 0.1 })),
        row("點 pt", number(get("lines.marker"), set("lines.marker"), { step: 0.5 }), h("span", { class: "lp-x" }, "散佈"), number(get("scatter.size"), set("scatter.size"), { step: 0.5 })),
        gridRow,
        row("外框", seg(() => st.axes.spines, set("axes.spines"), [["lb", "左下"], ["box", "四邊"], ["none", "無"]])),
        row("刻度", seg(() => st.axes.tick_dir, set("axes.tick_dir"), [["out", "朝外"], ["in", "朝內"]])),
        row("長條寬", number(get("bars.width"), set("bars.width"), { step: 0.05 }), h("span", { class: "lp-x" }, "間隙"), number(get("bars.gap"), set("bars.gap"), { step: 0.01 })),
        row("圖例底", number(get("legend.backing"), set("legend.backing"), { step: 0.05, ph: "0.85" })),
        row("數學字", seg(() => st.font.math, set("font.math"), [["text", "同內文"], ["katex", "TeX"]])),
        row("背景", seg(() => (st.colors.background === "none" ? "none" : "white"), (v) => set("colors.background")(v === "none" ? "none" : null), [["white", "白"], ["none", "透明"]])),
        h("div", { class: "lp-gh" }, "色盤"),
        row("預設色盤", select(() => palNow, (v) => set("colors.palette")(v || null), [["", "樣式的"], ...Object.entries(pals).map(([id, q]) => [id, q.label + (q.cb_safe ? " ✓" : "")])], { structure: true })),
        sw,
        row("強調色", color(() => sp.set?.["colors.emphasis"], set("colors.emphasis"), pal[0]), h("span", { class: "lp-x" }, "其他淡化"), number(get("colors.mute"), set("colors.mute"), { step: 0.05 })));
      if (Object.keys(sp.set ?? {}).length) b.body.append(h("button", { type: "button", class: "ghost", onclick: () => change(() => (sp.set = {}), "structure") }, ic("refresh"), "回到樣式預設"));
      return b;
    }

    // ── the figure assistant (plot-assist): spec values only, never code ──
    const KEYS = { panels: "子圖", xaxis: "x 軸", yaxis: "y 軸", legend: "圖例", opts: "選項", size: "大小", w: "寬", h: "高", grid: "版面", set: "樣式", series: "要畫的數據", scale: "尺度", segments: "分段", pos: "位置", min: "最小", max: "最大", label: "標籤", title: "標題", inset: "小圖", notes: "註記", format: "格式", type: "種類", style: "樣式預設", cols: "欄", rows: "列", bar_colors: "各項目顏色", multicolor: "多色", ramp: "漸層" };
    const human = (path) => path.split("/").filter(Boolean).map((k, i, a) => (a[i - 1] === "panels" && /^\d+$/.test(k) ? String.fromCharCode(97 + +k) : KEYS[k] ?? k)).join(" · ");
    // a change's value for the list: a series list by its names, an object as its keys, never raw JSON
    const shown = (v) => {
      if (v == null || v === "") return "—";
      if (Array.isArray(v)) return v.every((x) => x && typeof x === "object") ? v.map((x) => x.label || x.y || x.text || "·").join("、") : v.map((x) => (x && typeof x === "object" ? "…" : String(x))).join("–");
      if (typeof v === "object") return Object.entries(v).map(([k, x]) => `${KEYS[k] ?? k} ${x && typeof x === "object" ? "…" : x}`).join("，");
      return String(v);
    };
    function visionUnsupportedReason(d) {
      if (!d) return null;
      const ov = d.overrides?.["plot-assist-vision"] || d.overrides?.["plot-assist"] || "";
      if (ov.startsWith("claude:")) {
        if (d.claude && d.claude.vision === false) return d.claude.via === "subscription" ? "Claude 訂閱模式不支援看圖，已取消附圖" : "目前模型不支援看圖，已取消附圖";
        const m = d.claude?.models?.find((x) => x.id === ov.slice(7));
        return m && m.vision === false ? "目前模型不支援看圖，已取消附圖" : null;
      }
      if (ov.startsWith("local:")) {
        const id = ov.slice(6);
        const m = d.local?.models?.find((x) => x.id === id);
        return (m ? m.vision === false : d.local && d.local.vision === false) ? "目前本機模型不支援看圖，已取消附圖" : null;
      }
      if (ov.startsWith("agy:")) {
        const m = d.google?.models?.find((x) => x.id === ov.slice(4));
        return m && m.vision === false ? "目前模型不支援看圖，已取消附圖" : null;
      }
      if (ov === "cloud") return d.claude && d.claude.vision === false ? (d.claude.via === "subscription" ? "Claude 訂閱模式不支援看圖，已取消附圖" : "目前雲端模型不支援看圖，已取消附圖") : null;
      if (ov === "local") {
        const hasLocalVision = !!d.local?.vision || (d.local?.models ?? []).some((m) => m.vision);
        return d.local && !hasLocalVision ? "目前本機模型不支援看圖，已取消附圖" : null;
      }
      if (d.claude && d.local) {
        const claudeOk = d.claude.state === "ready" && d.claude.vision !== false;
        const localOk = (!!d.local.vision || (d.local.models ?? []).some((m) => m.vision)) && d.local.state !== "missing";
        if (!claudeOk && !localOk) return "目前可用模型均不支援看圖，已取消附圖";
      }
      return null;
    }
    function buildAssist() {
      assist.textContent = "";
      const ta = h("textarea", { class: "set-input lp-ask", rows: 3, placeholder: "例：把 0.8–1.0 拉長、圖例擋到曲線、拉寬一點" });
      const look = h("input", { type: "checkbox" });
      look.checked = true;
      let userToggledLook = false;
      look.onchange = () => { userToggledLook = true; };
      const go = h("button", { type: "button", class: "ghost lp-assist-go" }, "照這句改");
      const alts = h("button", { type: "button", class: "ghost" }, ic("layout"), "幾種畫法");
      const visionHint = h("p", { class: "lp-assist-hint", hidden: true });
      const out = h("div", { class: "lp-assist-out" });
      const QUICK_ASK = ["拉寬避免標籤重疊", "調整圖例位置", "強化主組對比"];
      const quick = h("div", { class: "lp-row lp-assist-chips" }, ...QUICK_ASK.map((q) => {
        const b = h("button", { type: "button", class: "ghost lp-chipbtn" }, q);
        b.onclick = () => { ta.value = q; ta.focus(); };
        return b;
      }));
      const syncQuick = () => { quick.hidden = !api || out.children.length > 0; };
      const syncVision = () => {
        const reason = visionUnsupportedReason(window.LoreShell?.engines?.data);
        if (reason) {
          look.checked = false;
          visionHint.textContent = reason;
          visionHint.hidden = false;
        } else {
          visionHint.hidden = true;
          visionHint.textContent = "";
          if (!userToggledLook) look.checked = true;
        }
      };
      const onEng = () => {
        if (!assist.isConnected) { document.removeEventListener("lore-engines", onEng); return; }
        syncVision();
      };
      document.addEventListener("lore-engines", onEng);

      assist.append(h("div", { class: "lp-gh" }, ic("spark"), "助手", h("span", { class: "lp-grow" }), iconBtn("x", "關閉助手", () => toggleAssist(false), "ico tiny")),
        ta, quick, h("div", { class: "lp-row" }, go, alts, h("label", { class: "lp-check" }, look, "附上目前的圖")), visionHint, out);
      if (!api) { out.append(h("p", { class: "lp-dim" }, "示範頁沒有模型")); go.disabled = alts.disabled = true; }
      syncQuick();
      syncVision();
      const busy = (on, b) => { go.disabled = alts.disabled = on; modelChip?.busy?.(on); b.dataset.label ??= b.lastChild.textContent; b.lastChild.textContent = on ? "想一下…" : b.dataset.label; };
      const call = async (body) => {
        const r = await fetch(`${api}/assist`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
        const j = await r.json().catch(() => ({}));
        if (!r.ok) throw new Error(j.error ?? r.statusText);
        if (j.engine) modelChip?.actual?.(j.engine);
        return j;
      };
      const head = (j) => {
        out.textContent = "";
        if (j.note) out.append(h("p", { class: "lp-note" }, j.note));
        if (j.question) out.append(h("p", { class: "lp-q" }, j.question));
        if (j.engine) out.append(h("p", { class: "lp-dim" }, j.engine));
      };
      go.onclick = async () => {
        if (!S.spec) return toast("先放資料");
        if (!ta.value.trim()) return ta.focus();
        busy(true, go);
        try {
          const j = await call({ mode: "adjust", spec: S.spec, request: ta.value, style: S.spec.style ?? S.defStyle, svg: look.checked ? S.last?.svg : undefined, look: look.checked });
          change((sp) => replaceAll(sp, j.spec), "structure");
          head(j);
          const ul = h("ul", { class: "lp-changes" }, ...j.changes.map((c) => h("li", {}, h("b", {}, human(c.path)), h("span", {}, ` ${shown(c.before)} → ${shown(c.after)}`), c.why ? h("i", {}, c.why) : null)));
          out.append(ul, h("button", { type: "button", class: "ghost", onclick: () => { undo(); out.textContent = ""; syncQuick(); } }, ic("undo"), "復原這次"));
          syncQuick();
        } catch (e) { toast(e.message, { err: true, ms: 7000 }); }
        busy(false, go);
      };
      alts.onclick = async () => {
        const tables = S.spec ? S.spec.data : null;
        if (!tables || !Object.keys(tables).length) return toast("先放資料");
        busy(true, alts);
        try {
          const j = await call({ mode: "alternatives", tables, request: ta.value, style: S.spec?.style ?? S.defStyle });
          head(j);
          const grid = h("div", { class: "lp-alts" });
          out.append(grid);
          for (const a of j.alternatives) {
            const card = h("div", { class: "lp-alt" });
            const pic = h("div", { class: "lp-alt-pic" });
            const use = h("button", { type: "button", class: "ghost lp-chipbtn" }, "套用");
            use.onclick = () => change((sp) => replaceAll(sp, { ...a.spec, caption: sp.caption ?? "" }), "structure");
            card.append(pic, h("p", {}, a.why), use);
            grid.append(card);
            LP.render(a.spec, { target: opts.target, styles: S.styleList, macros: opts.macros }).then((r) => { pic.innerHTML = r.svg; }).catch((e) => { pic.textContent = e.message; });
          }
          syncQuick();
        } catch (e) { toast(e.message, { err: true, ms: 7000 }); }
        busy(false, alts);
      };
      if (typeof window.paintIcons === "function") window.paintIcons(assist);
    }
    function toggleAssist(on = !S.assistOpen) {
      S.assistOpen = !!on;
      aiB.setAttribute("aria-pressed", String(S.assistOpen));
      if (S.assistOpen && !assist.firstChild) buildAssist();
      buildRight();
      if (S.assistOpen) assist.querySelector("textarea")?.focus();
    }
    aiB.onclick = () => toggleAssist();

    // ── export / done ──
    async function finalSvg() {
      const r = await LP.render(S.spec, { target: opts.target, styles: S.styleList, macros: opts.macros });
      return r;
    }
    function exportMenu(anchor) {
      if (!S.spec) return toast("先放資料");
      const go = async (format, dpi) => {
        try {
          const r = await finalSvg();
          let blob;
          if (api) {
            const res = await fetch(`${api}/export`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ svg: r.svg, spec: S.spec, format, dpi, w: r.w, h: r.h }) });
            if (!res.ok) throw new Error((await res.json().catch(() => ({}))).error ?? res.statusText);
            blob = await res.blob();
          } else if (format === "svg") blob = new Blob([r.svg], { type: "image/svg+xml" });
          else throw new Error("示範頁只能匯出 SVG");
          const a = h("a", { href: URL.createObjectURL(blob), download: `${(opts.title || "figure").replace(/\.[a-z]+$/i, "")}.${format}` });
          document.body.append(a);
          a.click();
          a.remove();
        } catch (e) {
          toast(e.message, { err: true, ms: 6000 });
        }
      };
      menu(anchor, [
        { label: "PDF（論文）", icon: "pdf", run: () => go("pdf") },
        { label: "SVG", icon: "image", run: () => go("svg") },
        { label: "PNG 300 dpi", icon: "image", run: () => go("png", 300) },
        { label: "PNG 600 dpi", icon: "image", run: () => go("png", 600) },
        ...(isEq() && api ? [{ label: "GIF（動畫）", icon: "image", run: () => exportGif(anchor) }] : []),
        { sep: true },
        { label: "規格 JSON", icon: "code", run: () => { const a = h("a", { href: URL.createObjectURL(new Blob([JSON.stringify(S.spec, null, 2)], { type: "application/json" })), download: "figure.plot.json" }); document.body.append(a); a.click(); a.remove(); } },
      ]);
    }
    doneB.onclick = async () => {
      if (!S.spec) return toast("先放資料");
      doneB.disabled = true;
      const label = doneB.textContent;
      doneB.textContent = "儲存中…";
      try {
        const r = await finalSvg();
        const frames = isEq() ? (n) => LP.eq.frameSvgs(clone(S.spec), n, { styles: S.styleList, macros: opts.macros }) : undefined;
        // GIF frames paced by change, per-frame delays, dithered heatmaps (sims and sweeps alike)
        const gifFrames = isEq() ? () => LP.eq.gifFrames(clone(S.spec), { styles: S.styleList, macros: opts.macros }) : undefined;
        const ok = await opts.save({ spec: clone(S.spec), svg: r.svg, w: r.w, h: r.h, frames, gifFrames });
        if (ok === true || ok === undefined) return close({ spec: S.spec, svg: r.svg });
        if (typeof ok === "string") toast(ok, { err: true, ms: 6000 });
      } catch (e) {
        toast(e.message, { err: true, ms: 6000 });
      }
      doneB.disabled = false;
      doneB.textContent = label;
    };

    // ── equation figures (equation.js): what its blocks need from here ──
    async function exportGif(btn) {
      if (!S.spec) return;
      const lbl = btn?.lastChild;
      const was = lbl?.textContent;
      if (btn) btn.disabled = true;
      if (lbl && btn?.tagName === "BUTTON") lbl.textContent = "產生中…";
      try {
        const blob = await LP.eq.gif(api, S.spec, { styles: S.styleList, macros: opts.macros });
        const a = h("a", { href: URL.createObjectURL(blob), download: `${(opts.title || "equation").replace(/\.[a-z]+$/i, "")}.gif` });
        document.body.append(a);
        a.click();
        a.remove();
      } catch (e) {
        toast(e.message, { err: true, ms: 7000 });
      }
      if (btn) btn.disabled = false;
      if (lbl && was != null && btn?.tagName === "BUTTON") lbl.textContent = was;
    }
    const K = {
      S, api, h, ic, block, row, number, text, select, check, seg, change, toast, menu, exportGif, sheet, right, left,
      get macros() { return opts.macros; },
      /** A paper's LaTeX handed in (L-Reader's 動起來 when the model could not): the left panel starts with it. */
      latex: opts.latex ?? "",
      panel, refresh: (r) => refresh(r), live: () => live,
      /** Start (or replace) the figure with an equation spec; one undo step. */
      async useSpec(spec) {
        await LP.eqEditor?.assignRoles?.(api, spec, opts.notation);
        if (!S.spec) { S.spec = spec; S.hist.push("null"); S.pi = 0; refresh(true); return; }
        change((sp) => replaceAll(sp, { ...spec, style: sp.style ?? spec.style, size: sp.size ?? spec.size }), "structure");
      },
    };

    S.zoom = "fit";
    refresh(true);
  }
})();
