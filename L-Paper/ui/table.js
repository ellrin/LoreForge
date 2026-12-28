// Table editor. A table paragraph is shown as a real table; click to select
// cells, double-click a cell to type, and use the toolbar to add or remove
// rows and columns, merge, draw rules and change the font size. The grid
// comes from the server's LaTeX parser and is written back as LaTeX after
// every change. Tables the parser cannot read are shown as code.

const PCTable = (() => {
  const TABLE_RE = /^\s*\\begin\{(table\*?|sidewaystable\*?|tabular)\}/;
  const cache = new Map(); // paragraph text → { table } | { error }
  const BOOKTABS = new Set(["toprule", "midrule", "bottomrule", "botrule", "cmidrule"]);
  const FULL = new Set(["hline", "toprule", "midrule", "bottomrule", "botrule"]);
  const SIZES = [["", "正常"], ["small", "small"], ["footnotesize", "footnotesize"], ["scriptsize", "scriptsize"]];
  let active = null; // { si, pi, t, sel, history, box }
  let styles = null; // built-in table styles
  let focusNext = null; // { si, pi }: activate this table once mounted
  const fits = new Map(); // table JSON → measurement result
  const tableBoxMap = new WeakMap(); // <table> element → box

  const isTable = (text) => TABLE_RE.test(text);

  // A generated table sets its size again in every column (some classes reset it inside `tabular`), so a
  // size picked in the menu has to rewrite those too, or the table stays as it was.
  const SIZE_CMD = /\\(?:fontsize\{[^{}]*\}\{[^{}]*\}\\selectfont|(?:tiny|scriptsize|footnotesize|small|normalsize|large)(?![a-zA-Z]))/g;
  const DECORATOR = />\{((?:[^{}]|\{[^{}]*\})*)\}/g;
  const ptOf = (font) => String(font ?? "").match(/^fontsize\{([0-9.]+)pt\}/)?.[1];
  // Sizes in points, offered beside the named ones: a class may set a named size larger than it sounds.
  // None under 8, the smallest a table body may be.
  const EXPLICIT = [8, 9, 10];
  const sizeOf = (pt) => `fontsize{${pt}pt}{${+(pt * 1.2).toFixed(3)}pt}\\selectfont`;
  function setFont(t, font) {
    const swap = (spec) => String(spec).replace(DECORATOR, (all, dec) => {
      const next = dec.replace(SIZE_CMD, () => (font ? `\\${font}` : ""));
      return next === dec ? all : next ? `>{${next}}` : "";
    });
    t.font = font || null;
    t.cols = t.cols.map(swap);
    t.rows.forEach((row) => row.forEach((c) => { if (c.align) c.align = swap(c.align); }));
  }
  const RESIZED_RE = /\\resizebox\*?\s*\{\s*\\(textwidth|linewidth|columnwidth|hsize)|\\begin\{adjustbox\}\s*\{[^}]*\bwidth\s*=/;

  async function parsed(text) {
    if (!cache.has(text)) {
      try { cache.set(text, await api("/api/textable/parse", { text })); }
      catch (e) { cache.set(text, { error: e.message }); }
    }
    return cache.get(text);
  }

  const clone = (t) => JSON.parse(JSON.stringify(t));
  const blank = () => ({ text: "", colspan: 1, rowspan: 1, covered: false, align: null });
  const booktabs = (t) => t.rules.flat().some((r) => BOOKTABS.has(r.kind));

  // ── mounting ──
  async function mount(p, si, pi, text) {
    p.classList.add("tbl");
    p.innerHTML = "";
    const r = await parsed(text);
    if (r.error) {
      p.classList.add("as-code");
      const pre = el("pre", "tex-code", text);
      const tag = el("span", "code-tag", "程式碼");
      tag.title = r.error;
      p.append(tag, pre);
      return;
    }
    let keep = active && active.si === si && active.pi === pi ? active : null;
    const wantFocus = focusNext && focusNext.si === si && focusNext.pi === pi;
    const box = { p, si, pi, t: keep ? keep.t : clone(r.table), sel: keep ? keep.sel : null, history: keep ? keep.history : [] };
    draw(box);
    p.onclick = (e) => { e.stopPropagation(); activate(box); };
    if (keep) { active = null; activate(box); }
    if (wantFocus) { focusNext = null; activate(box); p.scrollIntoView({ block: "center", behavior: "smooth" }); }
  }

  // ── styles ──
  async function loadStyles() {
    if (!styles) { try { styles = await api("/api/textable/styles"); } catch { styles = []; } }
    return styles;
  }

  /** A tiny table drawn with the style's lines, for the gallery. */
  function thumb(st) {
    const L = st.look;
    const box = el("div", `thumb rules-${L.rules}` + (L.env !== "table" ? ` env-${L.env.replace("*", "s")}` : ""));
    const cap = el("i", "cap");
    if (!L.caption_below) box.append(cap);
    const t = el("table");
    const cols = L.env === "table" ? 3 : 5;
    const sample = { results: ["", "b", "u"], ablation: ["✓", "✓", "×"], meanstd: ["±", "±", ""], decimal: [".", ".", "."] }[st.id];
    for (let r = 0; r < 4; r++) {
      const tr = el("tr");
      for (let c = 0; c < cols; c++) {
        const td = el("td");
        if (r === 0 && st.id === "multiheader" && c === 1) { td.colSpan = 2; c++; }
        const mark = r > 0 && c > 0 ? sample?.[(r + c) % 3] : "";
        if (mark === "b") td.className = "best"; else if (mark === "u") td.className = "second"; else if (mark) td.textContent = mark;
        tr.append(td);
      }
      if (st.id === "groups" && (r === 1)) tr.className = "grp";
      t.append(tr);
    }
    box.append(t);
    if (L.caption_below) box.append(cap);
    if (L.notes) box.append(el("i", "note"));
    return box;
  }

  /** Pick a style: a grouped gallery anchored to `anchor`. */
  async function gallery(anchor, current, onPick) {
    const list = await loadStyles();
    document.querySelector("#styleGallery")?.remove();
    const pop = el("div", "pop gallery");
    pop.id = "styleGallery";
    pop.onclick = (e) => e.stopPropagation();
    const groups = [...new Set(list.map((s) => s.group))];
    groups.forEach((g) => {
      pop.append(el("div", "g-title", g));
      const grid = el("div", "g-grid");
      list.filter((s) => s.group === g).forEach((st) => {
        const b = el("button", "tile");
        b.setAttribute("aria-current", String(st.id === current));
        b.title = st.from;
        b.append(thumb(st), el("span", "", st.name));
        b.onclick = () => { pop.remove(); onPick(st); };
        grid.append(b);
      });
      pop.append(grid);
    });
    document.body.append(pop);
    const r = anchor.getBoundingClientRect();
    const h = pop.offsetHeight, w = pop.offsetWidth;
    pop.style.left = `${Math.max(8, Math.min(r.left, innerWidth - w - 8))}px`;
    pop.style.top = `${r.top - h - 8 > 8 ? r.top - h - 8 : Math.min(r.bottom + 8, innerHeight - h - 8)}px`;
    const close = (e) => { if (!pop.contains(e.target)) { pop.remove(); document.removeEventListener("mousedown", close); } };
    setTimeout(() => document.addEventListener("mousedown", close));
  }

  async function needPackages(pkgs) {
    if (!pkgs?.length || !state.paper) return;
    try {
      const r = await api(`/api/papers/${encodeURIComponent(state.paper.name)}/packages`, { packages: pkgs });
      if (r.added.length) LoreShell.toast(`main.tex 已加入 ${r.added.map((p) => `\\usepackage{${p}}`).join(" ")}`, { ms: 5000 });
    } catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); }
  }

  async function restyle(box, st) {
    let r;
    try { r = await api("/api/textable/apply", { table: box.t, style: st.id }); }
    catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); return; }
    await change(box, (t) => { Object.keys(t).forEach((k) => delete t[k]); Object.assign(t, r.table); });
    needPackages(r.packages);
  }

  /** Insert a new table after the current paragraph, chosen from the gallery.
   *  `place(r)` (context.js) puts { text, table } in and saves it itself,
   *  returning { si, pi, text, table, after? } or null to stop. */
  async function insertNew(anchor, place) {
    const sec = curSection();
    if (!sec) return LoreShell.toast("先開啟一篇論文");
    gallery(anchor, store.get("pc.tableStyle", "booktabs"), async (st) => {
      store.set("pc.tableStyle", st.id);
      let r;
      try { r = await api("/api/textable/new", { style: st.id }); } catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); return; }
      if (place) {
        const done = await place(r);
        if (!done) return;
        cache.set(done.text, { table: done.table });
        await needPackages(r.packages);
        focusNext = { si: done.si, pi: done.pi };
        state.cur = { s: done.si, p: done.pi };
        refreshSection(done.si);
        refreshGit();
        done.after?.();
        return;
      }
      const si = state.cur.s;
      const at = sec.paragraphs.length ? state.cur.p + 1 : 0;
      sec.paragraphs.splice(at, 0, r.text);
      cache.set(r.text, { table: r.table });
      try { await saveSection(si); } catch (e) { LoreShell.toast(`儲存失敗：${e.message}`, { err: true }); return; }
      await needPackages(r.packages);
      focusNext = { si, pi: at };
      state.cur = { s: si, p: at };
      refreshSection(si);
      refreshGit();
    });
  }

  // Prevent WKWebView/Chrome from breaking a line right after `(`/`[` or before `)`/`]` around
  // inline KaTeX spans, and keep short parenthetical modifiers like `(post hoc)` or `(first 200/802)`
  // intact so they wrap cleanly before `(` instead of splitting mid-parenthesis.
  function glueMathDelims(root) {
    if (!root?.querySelectorAll) return root;
    root.querySelectorAll(".katex").forEach((k) => {
      const parent = k.parentNode;
      if (!parent) return;
      const prev = k.previousSibling;
      const next = k.nextSibling;
      const prevMatch = prev && prev.nodeType === 3 ? prev.textContent.match(/([(\[]+)$/) : null;
      const nextMatch = next && next.nodeType === 3 ? next.textContent.match(/^([)\],.;:]+)/) : null;
      if (!prevMatch && !nextMatch) return;
      const wrap = document.createElement("span");
      wrap.style.whiteSpace = "nowrap";
      parent.insertBefore(wrap, k);
      if (prevMatch) {
        const delim = prevMatch[1];
        prev.textContent = prev.textContent.slice(0, -delim.length);
        wrap.append(document.createTextNode(delim));
      }
      wrap.append(k);
      if (nextMatch) {
        const delim = nextMatch[1];
        next.textContent = next.textContent.slice(delim.length);
        wrap.append(document.createTextNode(delim));
      }
    });
    // Wrap short plain-text parentheticals (<= 16 chars, e.g. `(post hoc)`, `(first 200/802)`) in nowrap.
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const textNodes = [];
    let cur;
    while ((cur = walker.nextNode())) {
      if (!cur.parentElement?.closest(".katex")) textNodes.push(cur);
    }
    textNodes.forEach((tn) => {
      const txt = tn.textContent;
      if (!/\([^()]{2,16}\)/.test(txt)) return;
      const frag = document.createDocumentFragment();
      let last = 0;
      txt.replace(/\([^()]{2,16}\)/g, (m, off) => {
        if (off > last) frag.append(document.createTextNode(txt.slice(last, off)));
        const sp = document.createElement("span");
        sp.style.whiteSpace = "nowrap";
        sp.textContent = m;
        frag.append(sp);
        last = off + m.length;
      });
      if (last < txt.length) frag.append(document.createTextNode(txt.slice(last)));
      tn.parentNode?.replaceChild(frag, tn);
    });
    return root;
  }

  // ── drawing ──
  function draw(box) {
    const { p, t } = box;
    p.innerHTML = "";
    const pt = ptOf(t.font);
    const sizeClass = pt == null ? t.font || "normal" : +pt >= 10 ? "normal" : +pt >= 9 ? "small" : +pt >= 8 ? "footnotesize" : "scriptsize";
    const fig = el("figure", `tex-table size-${sizeClass}`);
    if (t.env.startsWith("table*") || t.env.startsWith("sideways")) fig.classList.add("wide");
    const cap = () => {
      if (!t.caption && !t.label) return null;
      const c = el("figcaption");
      const n = t.label ? PCTex.labels[t.label] : null;
      // the number in its own node: PCTex.updateRefs rewrites it when tables move
      const b = el("b", "", "Table");
      if (t.label) { const lab = el("span", "pc-lab", n ?? ""); lab.dataset.key = t.label; b.append(lab); }
      b.append(". ");
      c.append(b, glueMathDelims(PCTex.render(t.caption ?? "")));
      return c;
    };
    if (!t.caption_below) { const c = cap(); if (c) fig.append(c); }
    const table = el("table");
    const colsepPt = (() => {
      const m = String(t.colsep ?? "").match(/^([0-9.]+)pt$/);
      return m ? parseFloat(m[1]) : 5.0;
    })();
    const padPx = (c) => {
      const l = (c === 0 && t.trim_left) ? 0 : Math.max(2, Math.round(colsepPt * 1.1));
      const r = (c === (t.cols?.length ?? 1) - 1 && t.trim_right) ? 0 : Math.max(2, Math.round(colsepPt * 1.1));
      return [l, r];
    };
    const colWidths = (t.cols ?? []).map((spec) => {
      const s = String(spec ?? "");
      const mRel = s.match(/(?:>\{[^}]*\})?[pmb]\{([0-9.]+)\\(?:linewidth|textwidth|columnwidth)\}$/);
      if (mRel) return { val: parseFloat(mRel[1]), unit: "rel" };
      const mPt = s.match(/(?:>\{[^}]*\})?[pmb]\{([0-9.]+)pt\}$/);
      if (mPt) return { val: parseFloat(mPt[1]), unit: "pt" };
      return null;
    });
    if (colWidths.length && colWidths.some((w) => w != null)) {
      table.style.width = "100%";
      table.style.tableLayout = "fixed";
      const cg = el("colgroup");
      const allPt = colWidths.every((w) => w == null || w.unit === "pt");
      if (allPt) {
        const knownSum = colWidths.reduce((s, w) => s + (w ? w.val : 0), 0);
        const avg = knownSum / Math.max(1, colWidths.filter((w) => w != null).length);
        // Match LaTeX geometry 1:1: each column's box width = p{w} + left/right \tabcolsep.
        const boxWidths = colWidths.map((w, i) => {
          const leftSep = (i === 0 && t.trim_left) ? 0 : colsepPt;
          const rightSep = (i === colWidths.length - 1 && t.trim_right) ? 0 : colsepPt;
          return (w ? w.val : avg) + leftSep + rightSep;
        });
        const total = boxWidths.reduce((s, x) => s + x, 0) || 1;
        boxWidths.forEach((bw) => {
          const col = el("col");
          col.style.width = `${((bw / total) * 100).toFixed(2)}%`;
          cg.append(col);
        });
      } else {
        const knownSum = colWidths.reduce((s, w) => s + (w ? w.val : 0), 0);
        const unknownCount = colWidths.filter((w) => w == null).length;
        const rem = Math.max(0.1, 1 - knownSum);
        const total = knownSum + (unknownCount > 0 ? rem : 0);
        colWidths.forEach((w) => {
          const col = el("col");
          const frac = w != null ? w.val / total : (rem / unknownCount) / total;
          col.style.width = `${(frac * 100).toFixed(2)}%`;
          cg.append(col);
        });
      }
      table.append(cg);
    } else if ((t.cols?.length ?? 0) >= 4) {
      table.style.width = "100%";
    }
    const nrows = t.rows.length;
    t.rows.forEach((row, r) => {
      const tr = el("tr");
      row.forEach((cell, c) => {
        if (cell.covered) return;
        const td = el("td");
        if (cell.colspan > 1) td.colSpan = cell.colspan;
        if (cell.rowspan > 1) td.rowSpan = cell.rowspan;
        td.dataset.r = r; td.dataset.c = c;
        const rawSpec = String(cell.align ?? t.cols[c] ?? "l");
        // the column letter stands last; decorators before it name sizes and commands
        const align = rawSpec.includes("\\raggedleft") ? "r" : rawSpec.includes("\\centering") ? "c" : rawSpec.includes("\\raggedright") ? "l"
          : rawSpec.replace(/@\{\}|\||\s/g, "").match(/[lcr]$/)?.[0] ?? "l";
        td.style.textAlign = align === "c" ? "center" : align === "r" ? "right" : "left";
        td.style.whiteSpace = "normal";
        td.style.overflowWrap = "normal";
        td.style.wordBreak = "normal";
        td.style.verticalAlign = "top";
        td.style.boxSizing = "border-box";
        const [pl, pr] = padPx(c);
        td.style.paddingLeft = `${pl}px`;
        td.style.paddingRight = `${pr}px`;
        const rowGap = t.gaps?.[r];
        if (rowGap) {
          const gm = String(rowGap).match(/^([0-9.]+)pt$/);
          if (gm) td.style.paddingBottom = `${Math.round(parseFloat(gm[1]) * 1.4 + 4)}px`;
        }
        td.append(glueMathDelims(PCTex.render(cell.text)));
        // rules: above this row, and below the last row
        const lineStyle = (rules, col) => {
          let w = 0;
          rules.forEach((x) => {
            const inRange = x.from == null || (col + 1 >= x.from && col + 1 <= x.to);
            if (!inRange) return;
            w = Math.max(w, x.kind === "toprule" || x.kind === "bottomrule" || x.kind === "botrule" ? 1.4 : 0.7);
          });
          return w ? `${w}px solid currentColor` : "";
        };
        td.style.borderTop = lineStyle(t.rules[r] ?? [], c);
        if (r + cell.rowspan >= nrows) td.style.borderBottom = lineStyle(t.rules[nrows] ?? [], c);
        if (t.vlines?.[c]) td.style.borderLeft = "0.7px solid currentColor";
        if (t.vlines?.[c + cell.colspan]) td.style.borderRight = "0.7px solid currentColor";
        if (inSel(box, r, c)) td.classList.add("sel");
        td.onmousedown = (e) => { if (e.button === 0) startSelect(box, r, c, e); };
        td.onmouseenter = (e) => { if (e.buttons === 1 && box.dragging) extendSelect(box, r, c); };
        td.ondblclick = (e) => { e.stopPropagation(); editCell(box, td, r, c); };
        td.oncontextmenu = (e) => cellContextMenu(box, td, r, c, e);
        tr.append(td);
      });
      table.append(tr);
    });
    box.table = table;
    tableBoxMap.set(table, box);
    // \resizebox{\textwidth}{!}{…} / adjustbox width=…: LaTeX scales the table
    // to the text width, so the preview does too instead of running off the page.
    if (t.before.some((l) => RESIZED_RE.test(PCTex.stripComments(l)))) {
      const wrap = el("div", "tbl-scale");
      wrap.title = "LaTeX 會把這個表格縮放到版面寬度（\\resizebox）";
      wrap.append(table);
      fig.append(wrap);
      fitWidth(wrap, table);
    } else fig.append(table);
    if (t.caption_below) { const c = cap(); if (c) fig.append(c); }
    // Lines around the tabular: layout commands vanish, notes are shown cleanly.
    const notes = [...t.before, ...t.after]
      .flatMap((l) => String(l).split("\n"))
      .map((l) => PCTex.stripComments(l).trim())
      .filter((l) => l && !/^\\(begin|end)\{(center|flushleft|flushright|small|footnotesize|scriptsize|adjustbox|threeparttable|minipage|tablenotes)\}(\[[^\]]*\])?$/.test(l))
      .filter((l) => !/^(\\(vspace\*?|hspace\*?|bigskip|medskip|smallskip|centering|small|footnotesize|scriptsize|tiny|normalsize|setlength|par(?![a-z])|fontsize\{[^}]*\}\{[^}]*\}\\selectfont|renewcommand|resizebox|scalebox|captionsetup|label|emergencystretch|tolerance)\b[^a-zA-Z]?[^]*|[{}]|\}\s*%?)$/.test(l) || /\\(footnote|tnote|item)/.test(l))
      .map((l) => l.replace(/^\\(footnotesize|scriptsize|small)\s*/, "").replace(/^\\item\[([^\]]+)\]\s*/, "$1 ").replace(/^\\item\s*/, ""));
    if (notes.length) {
      const n = el("div", "tex-notes");
      notes.forEach((line, idx) => {
        if (idx > 0) n.append(document.createElement("br"));
        n.append(PCTex.render(line));
      });
      if (n.textContent.trim()) fig.append(n);
    }
    p.append(fig);
    if (active === box) p.append(toolbar(box));
  }

  /** Scale `table` down to the width of `wrap` (kept in step when the page is resized or zoomed). */
  function fitWidth(wrap, table) {
    let lastW = -1;
    const apply = () => {
      const avail = wrap.clientWidth;
      if (!avail || avail === lastW && table.dataset.scaled) return;
      lastW = avail;
      table.style.transform = "";
      wrap.style.height = "";
      const w = table.offsetWidth;
      if (!w) return;
      const k = Math.min(1, avail / w);
      table.dataset.scaled = String(k);
      table.style.margin = k < 1 ? "0" : "0 auto";
      if (k < 1) {
        table.style.transform = `scale(${k})`;
        wrap.style.height = `${Math.ceil(table.offsetHeight * k)}px`;
      }
    };
    requestAnimationFrame(apply);
    if (window.ResizeObserver) new ResizeObserver(apply).observe(wrap);
  }

  // Selection and toolbar change without rebuilding the table, so a second
  // click (double-click) still lands on the same cell element.
  function paintSel(box) {
    box.p.querySelectorAll("td").forEach((td) => td.classList.toggle("sel", inSel(box, +td.dataset.r, +td.dataset.c)));
  }

  // ── selection ──
  function inSel(box, r, c) {
    const s = box.sel;
    return !!s && r >= Math.min(s.r0, s.r1) && r <= Math.max(s.r0, s.r1) && c >= Math.min(s.c0, s.c1) && c <= Math.max(s.c0, s.c1);
  }
  const rect = (s) => ({ r0: Math.min(s.r0, s.r1), r1: Math.max(s.r0, s.r1), c0: Math.min(s.c0, s.c1), c1: Math.max(s.c0, s.c1) });

  function startSelect(box, r, c, e) {
    if (e.target.isContentEditable) return;
    activate(box);
    if (e.shiftKey && box.sel) { box.sel.r1 = r; box.sel.c1 = c; }
    else box.sel = { r0: r, c0: c, r1: r + box.t.rows[r][c].rowspan - 1, c1: c + box.t.rows[r][c].colspan - 1 };
    box.dragging = true;
    document.addEventListener("mouseup", () => (box.dragging = false), { once: true });
    paintSel(box);
  }
  function extendSelect(box, r, c) {
    box.sel.r1 = r + box.t.rows[r][c].rowspan - 1;
    box.sel.c1 = c + box.t.rows[r][c].colspan - 1;
    paintSel(box);
  }

  function activate(box) {
    if (active === box) return;
    const prev = active;
    active = box;
    if (prev) { prev.sel = null; prev.p.querySelector(".tbl-bar")?.remove(); paintSel(prev); }
    if (!box.sel) box.sel = { r0: 0, c0: 0, r1: 0, c1: 0 };
    select(box.si, box.pi); // highlight in the navigator
    if (!box.p.querySelector(".tbl-bar")) box.p.append(toolbar(box));
    paintSel(box);
    checkFit(box);
  }

  // ── fitting the page: measured by LaTeX with the paper's class ──
  let fitTimer;
  function checkFit(box) {
    clearTimeout(fitTimer);
    fitTimer = setTimeout(async () => {
      if (!state.paper) return;
      const key = `${state.paper.name}\n${JSON.stringify(box.t)}`;
      if (!fits.has(key)) {
        try { fits.set(key, await api(`/api/papers/${encodeURIComponent(state.paper.name)}/table-fit`, { table: box.t })); }
        catch (e) { fits.set(key, { error: e.message }); }
      }
      if (active === box) showFit(box, fits.get(key));
    }, 500);
  }

  const SIZE_NAME = { normalsize: "正常", small: "small", footnotesize: "footnotesize", scriptsize: "scriptsize" };
  const sizeName = (font) => SIZE_NAME[font] ?? (ptOf(font) ? `${ptOf(font)} pt` : font);
  const ENV_NAME = { table: "單欄", "table*": "跨雙欄", sidewaystable: "橫式" };

  function showFit(box, r) {
    const slot = box.p.querySelector(".tbl-bar .fit-slot");
    if (!slot) return;
    slot.innerHTML = "";
    if (r.error) {
      if (r.layout) {
        const L = r.layout;
        const envName = ENV_NAME[L.env.startsWith("sideways") ? "sidewaystable" : L.env] ?? L.env;
        const pct = Math.round((L.used_pt / Math.max(1, L.avail_pt)) * 100);
        const chip = el("span", `fit ${L.needs_compression ? "tight" : "ok"}`, `${L.font_pt}pt · ${pct}%`);
        chip.title = `${envName} ${Math.round(L.used_pt)}/${Math.round(L.avail_pt)}pt（${L.font_pt}pt，最多 ${L.max_cell_lines} 行）` + (L.advice?.length ? `\n${L.advice.join("\n")}` : "");
        slot.append(chip);
        return;
      }
      const chip = el("span", "fit", "—");
      chip.title = r.error;
      slot.append(chip);
      return;
    }
    const a = r.advice;
    const pct = Math.round((a.current.width / a.current.avail) * 100);
    const chip = el("span", `fit ${a.ok ? (pct > 95 ? "tight" : "ok") : "bad"}`, a.ok ? `${pct}%` : a.reason);
    chip.title = `${a.ok ? "" : `${a.reason}：`}${ENV_NAME[a.current.env.startsWith("sideways") ? "sidewaystable" : a.current.env] ?? a.current.env}可用 ${a.current.avail.toFixed(0)}pt · 表格 ${a.current.width.toFixed(0)}pt（${sizeName(a.current.font)}）`;
    slot.append(chip);
    if (!a.ok && a.suggest) {
      const s = a.suggest;
      const label = [s.env !== a.current.env ? ENV_NAME[s.env.startsWith("sideways") ? "sidewaystable" : s.env] : "", s.font !== a.current.font ? sizeName(s.font) : ""].filter(Boolean).join(" + ");
      const fix = el("button", "ghost fit-fix", `改成${label}`);
      fix.onclick = async () => {
        await change(box, (t) => {
          setFont(t, s.font === "normalsize" ? "" : s.font);
          if (s.env !== t.env) { t.env = s.env; if (s.env !== "table") t.placement = s.env.startsWith("sideways") ? null : "t"; }
        });
        if (s.env.startsWith("sideways")) needPackages(["rotating"]);
        checkFit(box);
      };
      slot.append(fix);
    }
  }
  function deactivate() {
    if (!active) return;
    const b = active;
    active = null;
    b.sel = null;
    b.p.querySelector(".tbl-bar")?.remove();
    paintSel(b);
  }

  // ── cell typing ──
  function editCell(box, td, r, c) {
    activate(box);
    const cell = box.t.rows[r][c];
    td.textContent = cell.text;
    td.contentEditable = "plaintext-only";
    td.classList.add("editing");
    td.focus();
    document.getSelection().selectAllChildren(td);
    const done = (move) => {
      td.onblur = null;
      td.contentEditable = "false";
      const v = td.textContent.replace(/\n/g, " ").trim();
      if (v !== cell.text) change(box, (t) => { t.rows[r][c].text = v; });
      else draw(box);
      if (move) {
        // next visible cell, wrapping to the next row
        const flat = [];
        box.t.rows.forEach((row, rr) => row.forEach((x, cc) => { if (!x.covered) flat.push([rr, cc]); }));
        const i = flat.findIndex(([rr, cc]) => rr === r && cc === c) + move;
        const next = flat[(i + flat.length) % flat.length];
        box.sel = { r0: next[0], c0: next[1], r1: next[0], c1: next[1] };
        draw(box);
        const ntd = box.p.querySelector(`td[data-r="${next[0]}"][data-c="${next[1]}"]`);
        if (ntd) editCell(box, ntd, next[0], next[1]);
      }
    };
    td.onkeydown = (e) => {
      if (e.key === "Tab") { e.preventDefault(); done(e.shiftKey ? -1 : 1); }
      else if ((e.key === "Enter" && !e.isComposing) || e.key === "Escape") { e.preventDefault(); done(0); }
      e.stopPropagation();
    };
    td.onblur = () => done(0);
  }

  // ── changes: every edit goes through here, then is saved as LaTeX ──
  async function change(box, fn) {
    box.history.push(JSON.stringify(box.t));
    if (box.history.length > 100) box.history.shift();
    fn(box.t);
    draw(box);
    await save(box);
    if (active === box) checkFit(box);
  }
  async function undo(box) {
    const prev = box.history.pop();
    if (!prev) return;
    box.t = JSON.parse(prev);
    draw(box);
    await save(box);
  }
  async function save(box) {
    let text;
    try { text = (await api("/api/textable/render", box.t)).text; }
    catch (e) { LoreShell.toast(`表格無法寫回：${e.message}`, { err: true, ms: 6000 }); return; }
    cache.set(text, { table: clone(box.t) });
    sections()[box.si].paragraphs[box.pi] = text;
    try { await saveSection(box.si); } catch (e) { LoreShell.toast(`儲存失敗：${e.message}`, { err: true }); }
    refreshGit();
  }

  // ── operations ──
  // Origin (top-left) of the span covering (r, c).
  function origin(t, r, c) {
    for (let rr = r; rr >= 0; rr--) {
      for (let cc = c; cc >= 0; cc--) {
        const x = t.rows[rr][cc];
        if (!x.covered && rr + x.rowspan > r && cc + x.colspan > c) return [rr, cc];
      }
    }
    return [r, c];
  }

  function insertRow(t, k) {
    const row = t.cols.map((_, c) => {
      const cell = blank();
      if (k > 0 && k < t.rows.length) {
        const [or, oc] = origin(t, k, c);
        if (or < k) { cell.covered = true; if (oc === c) t.rows[or][oc].rowspan++; }
      }
      return cell;
    });
    t.rows.splice(k, 0, row);
    t.gaps.splice(k, 0, null);
    t.rules.splice(k === t.rows.length - 1 ? k : k + 1, 0, []);
  }

  function deleteRows(t, r0, r1) {
    const n = r1 - r0 + 1;
    if (n >= t.rows.length) return LoreShell.toast("至少要留一列");
    t.cols.forEach((_, c) => {
      for (let r = 0; r < t.rows.length; r++) {
        const x = t.rows[r][c];
        if (x.covered || x.rowspan === 1) continue;
        const end = r + x.rowspan - 1;
        if (r < r0 && end >= r0) x.rowspan -= Math.min(end, r1) - r0 + 1;
        else if (r >= r0 && r <= r1 && end > r1) {
          // the span outlives the deleted rows: move its origin below them
          const moved = { ...x, rowspan: end - r1 };
          t.rows[r1 + 1][c] = moved;
          for (let k = 1; k < moved.colspan; k++) t.rows[r1 + 1][c + k] = { ...blank(), covered: true };
        }
      }
    });
    const atEnd = r1 === t.rows.length - 1;
    t.rows.splice(r0, n);
    t.gaps.splice(r0, n);
    t.rules.splice(atEnd ? r0 : r0 + 1, n);
  }

  function insertCol(t, k) {
    const ref = t.cols[Math.min(k, t.cols.length - 1)];
    t.cols.splice(k, 0, /^[lcr]$/.test(ref) ? ref : "c");
    t.vlines.splice(k === t.cols.length - 1 ? k : k + 1, 0, false);
    t.rows.forEach((row, r) => {
      const cell = blank();
      if (k > 0 && k < row.length) {
        const [or, oc] = origin(t, r, k);
        if (oc < k) { cell.covered = true; if (or === r) t.rows[or][oc].colspan++; }
      }
      row.splice(k, 0, cell);
    });
    const shift = (x) => (x != null && x >= k + 1 ? x + 1 : x);
    t.rules.forEach((rs) => rs.forEach((x) => { x.from = shift(x.from); x.to = shift(x.to); }));
  }

  function deleteCols(t, c0, c1) {
    const n = c1 - c0 + 1;
    if (n >= t.cols.length) return LoreShell.toast("至少要留一欄");
    t.rows.forEach((row) => {
      for (let c = 0; c < row.length; c++) {
        const x = row[c];
        if (x.covered || x.colspan === 1) continue;
        const end = c + x.colspan - 1;
        if (c < c0 && end >= c0) x.colspan -= Math.min(end, c1) - c0 + 1;
        else if (c >= c0 && c <= c1 && end > c1) row[c1 + 1] = { ...x, colspan: end - c1 };
      }
      row.splice(c0, n);
    });
    const atEnd = c1 === t.cols.length - 1;
    t.cols.splice(c0, n);
    t.vlines.splice(atEnd ? c0 : c0 + 1, n);
    // partial rules: drop deleted columns, shift the rest
    const map = (x) => (x > c1 + 1 ? x - n : Math.min(x, c0 + 1));
    t.rules.forEach((rs, i) => {
      t.rules[i] = rs.filter((x) => {
        if (x.from == null) return true;
        if (x.from >= c0 + 1 && x.to <= c1 + 1) return false;
        x.from = x.from > c1 + 1 ? x.from - n : x.from >= c0 + 1 ? c0 + 1 : x.from;
        x.to = map(x.to);
        return x.to >= x.from;
      });
    });
  }

  // Grow a rectangle until no span crosses its edge.
  function snap(t, s) {
    let { r0, r1, c0, c1 } = s;
    let grew = true;
    while (grew) {
      grew = false;
      for (let r = r0; r <= r1; r++) for (let c = c0; c <= c1; c++) {
        const [or, oc] = origin(t, r, c);
        const x = t.rows[or][oc];
        const nr0 = Math.min(r0, or), nc0 = Math.min(c0, oc), nr1 = Math.max(r1, or + x.rowspan - 1), nc1 = Math.max(c1, oc + x.colspan - 1);
        if (nr0 !== r0 || nc0 !== c0 || nr1 !== r1 || nc1 !== c1) { r0 = nr0; c0 = nc0; r1 = nr1; c1 = nc1; grew = true; }
      }
    }
    return { r0, r1, c0, c1 };
  }

  function merge(t, s) {
    const { r0, r1, c0, c1 } = snap(t, s);
    if (r0 === r1 && c0 === c1) return LoreShell.toast("先拖曳選取要合併的格子");
    const texts = [];
    for (let r = r0; r <= r1; r++) for (let c = c0; c <= c1; c++) {
      const x = t.rows[r][c];
      if (!x.covered && x.text.trim()) texts.push(x.text.trim());
      t.rows[r][c] = { ...blank(), covered: true };
    }
    t.rows[r0][c0] = { text: texts.join(" "), colspan: c1 - c0 + 1, rowspan: r1 - r0 + 1, covered: false, align: c1 > c0 ? "c" : null };
  }

  function split(t, s) {
    const { r0, r1, c0, c1 } = rect(s);
    let any = false;
    for (let r = r0; r <= r1; r++) for (let c = c0; c <= c1; c++) {
      const x = t.rows[r][c];
      if (x.covered || (x.colspan === 1 && x.rowspan === 1)) continue;
      any = true;
      for (let rr = r; rr < r + x.rowspan; rr++) for (let cc = c; cc < c + x.colspan; cc++) t.rows[rr][cc] = blank();
      t.rows[r][c] = { ...blank(), text: x.text };
    }
    if (!any) LoreShell.toast("選取的格子沒有合併");
  }

  // Toggle a rule at boundary b across the selected columns.
  function toggleRule(t, b, c0, c1) {
    const rules = t.rules[b];
    const whole = c0 === 0 && c1 === t.cols.length - 1;
    if (whole) {
      const has = rules.some((x) => FULL.has(x.kind));
      if (has) { t.rules[b] = rules.filter((x) => !FULL.has(x.kind)); return; }
      const kind = !booktabs(t) ? "hline" : b === 0 ? "toprule" : b === t.rows.length ? (t.rules.flat().some((x) => x.kind === "botrule") ? "botrule" : "bottomrule") : "midrule";
      rules.push({ kind, from: null, to: null, trim: null });
      return;
    }
    const from = c0 + 1, to = c1 + 1;
    const i = rules.findIndex((x) => x.from === from && x.to === to);
    if (i >= 0) rules.splice(i, 1);
    else rules.push({ kind: booktabs(t) ? "cmidrule" : "cline", from, to, trim: booktabs(t) ? "lr" : null });
  }

  function ensureFixStyles() {
    if (document.getElementById("pc-tablefix-style")) return;
    const st = document.createElement("style");
    st.id = "pc-tablefix-style";
    st.textContent = `
      .tbl-fix-btn {
        font-size: 12px; font-weight: 600; padding: 3px 10px; border-radius: 6px;
        border: 1px solid color-mix(in srgb, var(--accent, #3b82f6) 45%, transparent);
        background: color-mix(in srgb, var(--accent, #3b82f6) 14%, transparent);
        color: var(--text, inherit); cursor: pointer; white-space: nowrap;
      }
      .tbl-fix-btn:hover { background: color-mix(in srgb, var(--accent, #3b82f6) 24%, transparent); }
      .tbl-fix-btn:disabled { opacity: 0.55; cursor: wait; }
      #tableFixPop {
        position: fixed; z-index: 1200; right: 24px; top: 68px; width: min(560px, calc(100vw - 48px));
        max-height: calc(100vh - 108px); display: flex; flex-direction: column;
        background: color-mix(in srgb, var(--surface, #161b26) 94%, transparent);
        backdrop-filter: blur(18px); -webkit-backdrop-filter: blur(18px);
        border: 1px solid var(--border, rgba(255,255,255,0.12));
        border-top: 1px solid color-mix(in srgb, var(--accent, #3b82f6) 55%, rgba(255,255,255,0.2));
        border-radius: 12px; box-shadow: 0 20px 50px rgba(0,0,0,0.4); color: var(--text, #e5e7eb);
        font-size: 13px; line-height: 1.5;
      }
      #tableFixPop .tf-head {
        display: flex; align-items: center; justify-content: space-between; gap: 10px;
        padding: 12px 16px; border-bottom: 1px solid var(--border, rgba(255,255,255,0.08));
      }
      #tableFixPop .tf-title { font-weight: 600; font-size: 14px; }
      #tableFixPop .tf-hud {
        font-size: 12px; color: var(--muted, #9ca3af); padding-left: 8px;
        border-left: 2px solid var(--accent, #3b82f6);
      }
      #tableFixPop .tf-body { padding: 12px 16px; overflow-y: auto; display: flex; flex-direction: column; gap: 12px; }
      #tableFixPop .tf-sec {
        border: 1px solid var(--border, rgba(255,255,255,0.08)); border-radius: 8px; padding: 10px 12px;
        background: color-mix(in srgb, var(--surface-2, #1f2636) 55%, transparent);
      }
      #tableFixPop .tf-sec h4 { margin: 0 0 6px; font-size: 12.5px; font-weight: 600; }
      #tableFixPop .tf-item { display: flex; gap: 8px; align-items: flex-start; padding: 5px 0; border-top: 1px dashed var(--border, rgba(255,255,255,0.07)); }
      #tableFixPop .tf-item:first-of-type { border-top: none; }
      #tableFixPop .tf-pill {
        font-size: 11px; padding: 1px 6px; border-radius: 4px; font-weight: 600; flex-shrink: 0;
        background: color-mix(in srgb, var(--accent, #3b82f6) 18%, transparent);
      }
      #tableFixPop .tf-pill.warn { background: rgba(245,158,11,0.22); color: #f59e0b; }
      #tableFixPop .tf-pill.ok { background: rgba(16,185,129,0.2); color: #10b981; }
      #tableFixPop .tf-foot {
        display: flex; justify-content: flex-end; gap: 8px; padding: 10px 16px;
        border-top: 1px solid var(--border, rgba(255,255,255,0.08));
      }
      #tableFixPop .tf-btn {
        font-size: 12.5px; padding: 6px 12px; border-radius: 7px; cursor: pointer;
        border: 1px solid var(--border, rgba(255,255,255,0.14)); background: transparent; color: inherit;
      }
      #tableFixPop .tf-btn.primary {
        background: var(--accent, #3b82f6); color: #fff; border-color: transparent; font-weight: 600;
      }
    `;
    document.head.append(st);
  }

  async function runOneClickFix(box, btn) {
    if (!state.paper) return LoreShell.toast("先開啟一篇論文");
    ensureFixStyles();
    const origLabel = btn.textContent;
    btn.disabled = true;
    btn.textContent = "分析與修正中…";
    try {
      const resp = await api(`/api/papers/${encodeURIComponent(state.paper.name)}/table-fix`, {
        table: box.t,
        section_index: box.si,
        paragraph_index: box.pi,
      });
      openFixReview(box, resp);
    } catch (e) {
      LoreShell.toast(`一鍵修正失敗：${e.message}`, { err: true, ms: 6000 });
    } finally {
      btn.disabled = false;
      btn.textContent = origLabel;
    }
  }

  function openFixReview(box, resp) {
    document.querySelector("#tableFixPop")?.remove();
    const pop = el("div");
    pop.id = "tableFixPop";
    pop.onclick = (e) => e.stopPropagation();

    const envLabel = ENV_NAME[resp.layout_after.env.startsWith("sideways") ? "sidewaystable" : resp.layout_after.env] ?? resp.layout_after.env;
    const head = el("div", "tf-head");
    const titleWrap = el("div");
    titleWrap.append(
      el("div", "tf-title", "表格一鍵修正預覽"),
      el("div", "tf-hud", `${resp.layout_after.font_pt}pt · ${envLabel} · ${Math.round(resp.layout_after.used_pt)}/${Math.round(resp.layout_after.avail_pt)}pt · 最多 ${resp.layout_after.max_cell_lines} 行`),
    );
    const closeBtn = el("button", "tf-btn", "關閉");
    closeBtn.onclick = () => pop.remove();
    head.append(titleWrap, closeBtn);

    const body = el("div", "tf-body");
    const sumSec = el("div", "tf-sec");
    sumSec.append(el("h4", "", "排版與精簡摘要"), el("div", "", resp.summary));
    if (resp.term_changes?.length) {
      resp.term_changes.forEach((tc) => {
        const row = el("div", "tf-item");
        row.append(el("span", "tf-pill", "用語"), el("div", "", `${tc.from} → ${tc.to}${tc.reason ? `（${tc.reason}）` : ""}`));
        sumSec.append(row);
      });
    }
    body.append(sumSec);

    // 1. Citing paragraph consistency fixes
    const paraChecks = [];
    const paraSec = el("div", "tf-sec");
    paraSec.append(el("h4", "", `引用段落一致性（${resp.paragraph_fixes?.length ?? 0} 處）`));
    if (!resp.paragraph_fixes?.length) {
      paraSec.append(el("div", "", "引用此表的段落用語一致，無需修改。"));
    } else {
      resp.paragraph_fixes.forEach((pf, idx) => {
        const row = el("label", "tf-item");
        const cb = el("input");
        cb.type = "checkbox";
        cb.checked = true;
        paraChecks.push({ cb, pf });
        const txt = el("div");
        txt.append(
          el("div", "", `${pf.section_title} · 第 ${pf.paragraph_index + 1} 段${pf.reason ? ` — ${pf.reason}` : ""}`),
        );
        row.append(cb, txt);
        paraSec.append(row);
      });
    }
    body.append(paraSec);

    // 2. Notation / variable / abbreviation sync
    const notChecks = [];
    const notSec = el("div", "tf-sec");
    const actionableNot = (resp.notation_sync ?? []).filter((x) => x.status !== "consistent");
    notSec.append(el("h4", "", `變數與縮寫對照表同步（${actionableNot.length} 項）`));
    if (!actionableNot.length) {
      notSec.append(el("div", "", "表格內的變數與縮寫已與對照表一致。"));
    } else {
      actionableNot.forEach((item) => {
        const row = el("label", "tf-item");
        const cb = el("input");
        cb.type = "checkbox";
        cb.checked = true;
        notChecks.push({ cb, item });
        const pill = el("span", `tf-pill ${item.status === "mismatch" ? "warn" : ""}`, item.status === "mismatch" ? "不一致" : "新增");
        const label = item.kind === "abbrev"
          ? `${item.short ?? ""} = ${item.long ?? ""}`
          : `${item.latex ?? ""}${item.meaning ? ` — ${item.meaning}` : ""}`;
        row.append(cb, pill, el("div", "", `${label}${item.note ? `（${item.note}）` : ""}`));
        notSec.append(row);
      });
    }
    body.append(notSec);

    // 3. Equation symbol checks
    const eqSec = el("div", "tf-sec");
    eqSec.append(el("h4", "", `方程式符號一致性檢查（${resp.equation_checks?.length ?? 0} 項）`));
    if (!resp.equation_checks?.length) {
      eqSec.append(el("div", "", "未偵測到表格與方程式之間的符號衝突。"));
    } else {
      resp.equation_checks.forEach((eq) => {
        const row = el("div", "tf-item");
        const isWarn = eq.status !== "consistent";
        const pill = el("span", `tf-pill ${isWarn ? "warn" : "ok"}`, isWarn ? "需注意" : "一致");
        row.append(
          pill,
          el("div", "", `${eq.equation_label || "方程式"} · ${eq.symbol}: 表「${eq.table_form}」 vs 式「${eq.equation_form}」${eq.suggestion ? ` — ${eq.suggestion}` : ""}`),
        );
        eqSec.append(row);
      });
    }
    body.append(eqSec);

    if (resp.notation_issues?.length) {
      const issSec = el("div", "tf-sec");
      issSec.append(el("h4", "", `對照表規則檢查（${resp.notation_issues.length} 項）`));
      resp.notation_issues.slice(0, 6).forEach((msg) => {
        const row = el("div", "tf-item");
        row.append(el("span", "tf-pill warn", "規則"), el("div", "", msg));
        issSec.append(row);
      });
      body.append(issSec);
    }

    const foot = el("div", "tf-foot");
    const cancel = el("button", "tf-btn", "取消");
    cancel.onclick = () => pop.remove();
    const applyBtn = el("button", "tf-btn primary", "套用全部修正");
    applyBtn.onclick = async () => {
      applyBtn.disabled = true;
      applyBtn.textContent = "套用中…";
      try {
        const chosenParas = paraChecks.filter((x) => x.cb.checked).map((x) => x.pf);
        const chosenNot = notChecks.filter((x) => x.cb.checked).map((x) => x.item);
        const res = await api(`/api/papers/${encodeURIComponent(state.paper.name)}/table-fix/apply`, {
          section_index: box.si,
          paragraph_index: box.pi,
          table: resp.table,
          paragraph_fixes: chosenParas,
          notation_sync: chosenNot,
        });
        box.history.push(JSON.stringify(box.t));
        box.t = clone(resp.table);
        cache.set(res.text, { table: clone(resp.table) });
        if (Array.isArray(res.sections)) {
          state.paper.sections = res.sections;
          const touched = new Set([box.si, ...chosenParas.map((p) => p.section_index)]);
          touched.forEach((si) => { if (typeof refreshSection === "function") refreshSection(si); });
        } else {
          sections()[box.si].paragraphs[box.pi] = res.text;
          draw(box);
        }
        await needPackages(resp.packages);
        refreshGit();
        pop.remove();
        LoreShell.toast(`已套用表格修正（同步 ${res.applied_paragraphs} 個引用段落、${res.synced_notation} 筆對照表）`, { ms: 5000 });
      } catch (e) {
        LoreShell.toast(`套用失敗：${e.message}`, { err: true, ms: 6000 });
        applyBtn.disabled = false;
        applyBtn.textContent = "套用全部修正";
      }
    };
    foot.append(cancel, applyBtn);
    pop.append(head, body, foot);
    document.body.append(pop);
  }

  // ── toolbar ──
  function toolbar(box) {
    ensureFixStyles();
    const bar = el("div", "tbl-bar");
    bar.onclick = (e) => e.stopPropagation();
    bar.onmousedown = (e) => e.preventDefault(); // keep cell focus and selection
    const s = () => rect(box.sel);
    const groups = [
      [["rowAbove", "上方插入列", () => change(box, (t) => insertRow(t, s().r0))],
       ["rowBelow", "下方插入列", () => change(box, (t) => insertRow(t, s().r1 + 1))],
       ["colLeft", "左側插入欄", () => change(box, (t) => insertCol(t, s().c0))],
       ["colRight", "右側插入欄", () => change(box, (t) => insertCol(t, s().c1 + 1))]],
      [["rowDelete", "刪除列", () => { const x = s(); change(box, (t) => deleteRows(t, x.r0, x.r1)); box.sel = { r0: Math.max(0, x.r0 - 1), c0: x.c0, r1: Math.max(0, x.r0 - 1), c1: x.c0 }; }],
       ["colDelete", "刪除欄", () => { const x = s(); change(box, (t) => deleteCols(t, x.c0, x.c1)); box.sel = { r0: x.r0, c0: Math.max(0, x.c0 - 1), r1: x.r0, c1: Math.max(0, x.c0 - 1) }; }]],
      [["merge", "合併", () => change(box, (t) => merge(t, s()))],
       ["split", "取消合併", () => change(box, (t) => split(t, s()))]],
      [["lineAbove", "上方加／減線", () => { const x = s(); change(box, (t) => toggleRule(t, x.r0, x.c0, x.c1)); }],
       ["lineBelow", "下方加／減線", () => { const x = s(); change(box, (t) => toggleRule(t, x.r1 + 1, x.c0, x.c1)); }]],
    ];
    groups.forEach((g) => {
      const wrap = el("span", "grp");
      g.forEach(([ic, label, fn]) => wrap.append(iconButton(ic, label, fn)));
      bar.append(wrap);
    });
    const size = el("select", "size");
    size.setAttribute("aria-label", "字體大小");
    SIZES.forEach(([v, l]) => size.append(new Option(l, v)));
    const points = EXPLICIT.map((pt) => [sizeOf(pt), `${pt} pt`]);
    if (ptOf(box.t.font) && !points.some(([v]) => v === box.t.font)) points.push([box.t.font, `${ptOf(box.t.font)} pt`]);
    points.forEach(([v, l]) => size.append(new Option(l, v)));
    size.value = box.t.font ?? "";
    size.onchange = () => change(box, (t) => setFont(t, size.value));
    const sizeWrap = el("span", "grp");
    sizeWrap.append(icon("textSize"), size);
    bar.append(sizeWrap);
    const styleBtn = iconButton("tableStyle", "樣式", () => gallery(styleBtn, box.t.style, (st) => restyle(box, st)));
    const styleWrap = el("span", "grp");
    styleWrap.append(styleBtn);
    bar.prepend(styleWrap);
    const fitSlot = el("span", "grp fit-slot");
    bar.append(fitSlot);
    const fixWrap = el("span", "grp");
    const fixBtn = el("button", "tbl-fix-btn", "一鍵修正");
    fixBtn.title = "依期刊排版規則精簡表格、長說明轉註腳，並同步檢查引用段落與變數／方程式一致性";
    fixBtn.onclick = () => runOneClickFix(box, fixBtn);
    fixWrap.append(fixBtn);
    bar.append(fixWrap);
    const tail = el("span", "grp end");
    tail.append(
      iconButton("undo", "復原 Ctrl+Z", () => undo(box)),
      iconButton("code", "以 LaTeX 編輯", () => { deactivate(); edit(box.p, box.si, box.pi); }),
    );
    bar.append(tail);
    return bar;
  }

  // ── hover + insert pills, split-line indicator & whole-row/col strips ──
  let insLine = null, insPill = null, rowStrip = null, colStrip = null;
  let hoverTable = null, hoverHideTimer = 0;

  function cancelHoverHide() {
    clearTimeout(hoverHideTimer);
    hoverHideTimer = 0;
  }

  function hideHoverChrome() {
    cancelHoverHide();
    insLine?.remove(); insLine = null;
    insPill?.remove(); insPill = null;
    rowStrip?.remove(); rowStrip = null;
    colStrip?.remove(); colStrip = null;
    hoverTable = null;
  }

  function scheduleHoverHide() {
    cancelHoverHide();
    hoverHideTimer = setTimeout(hideHoverChrome, 140);
  }

  function rowMetrics(table) {
    const trs = [...table.querySelectorAll(":scope > tbody > tr, :scope > tr")];
    return trs.map((tr) => tr.getBoundingClientRect());
  }

  function colMetrics(table, ncols) {
    const cols = Array.from({ length: ncols }, () => ({ left: Infinity, right: -Infinity }));
    table.querySelectorAll("td[data-c], th[data-c]").forEach((cell) => {
      const c = +cell.dataset.c;
      const span = cell.colSpan || 1;
      const r = cell.getBoundingClientRect();
      if (!r.width) return;
      if (span === 1 && cols[c]) {
        cols[c].left = Math.min(cols[c].left, r.left);
        cols[c].right = Math.max(cols[c].right, r.right);
      }
    });
    // Fallback for columns only covered by colspans
    const tr = table.getBoundingClientRect();
    const w = tr.width / Math.max(1, ncols);
    cols.forEach((col, c) => {
      if (!Number.isFinite(col.left) || !Number.isFinite(col.right)) {
        col.left = tr.left + c * w;
        col.right = tr.left + (c + 1) * w;
      }
    });
    return cols;
  }

  function showInsertIndicator(box, axis, index, pos, tableRect) {
    insLine?.remove();
    insPill?.remove();
    insLine = el("div", "tbl-ins-line");
    insPill = el("button", "tbl-ins-pill", "+");
    insPill.type = "button";
    insPill.title = axis === "row" ? "在此處插入一列" : "在此處插入一欄";
    insPill.setAttribute("aria-label", insPill.title);
    if (axis === "row") {
      Object.assign(insLine.style, {
        left: `${tableRect.left}px`, top: `${pos - 1}px`,
        width: `${tableRect.width}px`, height: "2px",
      });
      Object.assign(insPill.style, {
        left: `${Math.max(14, tableRect.left - 14)}px`, top: `${pos}px`,
      });
    } else {
      Object.assign(insLine.style, {
        left: `${pos - 1}px`, top: `${tableRect.top}px`,
        width: "2px", height: `${tableRect.height}px`,
      });
      Object.assign(insPill.style, {
        left: `${pos}px`, top: `${Math.max(58, tableRect.top - 14)}px`,
      });
    }
    insPill.onmouseenter = cancelHoverHide;
    insPill.onmouseleave = scheduleHoverHide;
    insPill.onmousedown = (e) => { e.preventDefault(); e.stopPropagation(); };
    insPill.onclick = (e) => {
      e.preventDefault();
      e.stopPropagation();
      hideHoverChrome();
      activate(box);
      if (axis === "row") {
        box.sel = { r0: index, c0: 0, r1: index, c1: Math.max(0, box.t.cols.length - 1) };
        change(box, (t) => insertRow(t, index));
      } else {
        box.sel = { r0: 0, c0: index, r1: Math.max(0, box.t.rows.length - 1), c1: index };
        change(box, (t) => insertCol(t, index));
      }
    };
    document.body.append(insLine, insPill);
  }

  function showStrips(box, tableRect, rowRect, rowIdx, colRect, colIdx) {
    rowStrip?.remove(); rowStrip = null;
    colStrip?.remove(); colStrip = null;
    if (rowRect && rowIdx >= 0) {
      rowStrip = el("button", "tbl-strip");
      rowStrip.type = "button";
      rowStrip.title = `選取第 ${rowIdx + 1} 列`;
      rowStrip.setAttribute("aria-label", rowStrip.title);
      Object.assign(rowStrip.style, {
        left: `${Math.max(4, tableRect.left - 12)}px`,
        top: `${rowRect.top + 2}px`,
        width: "7px",
        height: `${Math.max(10, rowRect.height - 4)}px`,
      });
      rowStrip.onmouseenter = cancelHoverHide;
      rowStrip.onmouseleave = scheduleHoverHide;
      rowStrip.onmousedown = (e) => { e.preventDefault(); e.stopPropagation(); };
      rowStrip.onclick = (e) => {
        e.preventDefault();
        e.stopPropagation();
        activate(box);
        box.sel = { r0: rowIdx, c0: 0, r1: rowIdx, c1: Math.max(0, box.t.cols.length - 1) };
        paintSel(box);
      };
      document.body.append(rowStrip);
    }
    if (colRect && colIdx >= 0) {
      colStrip = el("button", "tbl-strip");
      colStrip.type = "button";
      colStrip.title = `選取第 ${colIdx + 1} 欄`;
      colStrip.setAttribute("aria-label", colStrip.title);
      Object.assign(colStrip.style, {
        left: `${colRect.left + 2}px`,
        top: `${Math.max(52, tableRect.top - 12)}px`,
        width: `${Math.max(10, colRect.right - colRect.left - 4)}px`,
        height: "7px",
      });
      colStrip.onmouseenter = cancelHoverHide;
      colStrip.onmouseleave = scheduleHoverHide;
      colStrip.onmousedown = (e) => { e.preventDefault(); e.stopPropagation(); };
      colStrip.onclick = (e) => {
        e.preventDefault();
        e.stopPropagation();
        activate(box);
        box.sel = { r0: 0, c0: colIdx, r1: Math.max(0, box.t.rows.length - 1), c1: colIdx };
        paintSel(box);
      };
      document.body.append(colStrip);
    }
  }

  function updateTableHover(e) {
    if (e.buttons || document.querySelector("dialog[open], .menu:not([hidden]), #styleGallery, #tableFixPop")) {
      if (hoverTable) hideHoverChrome();
      return;
    }
    if (insPill?.contains(e.target) || rowStrip?.contains(e.target) || colStrip?.contains(e.target)) {
      cancelHoverHide();
      return;
    }
    const para = e.target.closest?.(".para.tbl");
    let table = para?.querySelector("table") ?? null;
    if (!table && hoverTable?.isConnected) {
      const hr = hoverTable.getBoundingClientRect();
      if (e.clientX >= hr.left - 34 && e.clientX <= hr.right + 12 && e.clientY >= hr.top - 32 && e.clientY <= hr.bottom + 12) {
        table = hoverTable;
      }
    }
    if (!table) {
      if (hoverTable) scheduleHoverHide();
      return;
    }
    const box = tableBoxMap.get(table);
    if (!box || table.querySelector("td.editing")) { hideHoverChrome(); return; }

    cancelHoverHide();
    hoverTable = table;
    const tr = table.getBoundingClientRect();
    const x = e.clientX, y = e.clientY;
    const rows = rowMetrics(table);
    const cols = colMetrics(table, box.t.cols.length);

    // Find hovered row & column indices
    const rIdx = rows.findIndex((r) => y >= r.top && y <= r.bottom);
    const cIdx = cols.findIndex((c) => x >= c.left && x <= c.right);

    // Check left border gap between rows for + row insert pill
    const nearLeft = x >= tr.left - 30 && x <= tr.left + 16 && y >= tr.top - 12 && y <= tr.bottom + 12;
    const nearTop = y >= tr.top - 28 && y <= tr.top + 16 && x >= tr.left - 12 && x <= tr.right + 12;

    let inserted = false;
    if (nearLeft && rows.length) {
      const bounds = [rows[0].top, ...rows.map((r) => r.bottom)];
      let bestK = -1, bestD = 11;
      bounds.forEach((by, k) => {
        const d = Math.abs(y - by);
        if (d < bestD) { bestD = d; bestK = k; }
      });
      if (bestK >= 0) {
        showInsertIndicator(box, "row", bestK, bounds[bestK], tr);
        inserted = true;
      }
    }
    if (!inserted && nearTop && cols.length) {
      const bounds = [cols[0].left, ...cols.map((c) => c.right)];
      let bestK = -1, bestD = 11;
      bounds.forEach((bx, k) => {
        const d = Math.abs(x - bx);
        if (d < bestD) { bestD = d; bestK = k; }
      });
      if (bestK >= 0) {
        showInsertIndicator(box, "col", bestK, bounds[bestK], tr);
        inserted = true;
      }
    }
    if (!inserted) {
      insLine?.remove(); insLine = null;
      insPill?.remove(); insPill = null;
    }

    showStrips(
      box, tr,
      rIdx >= 0 ? rows[rIdx] : null, rIdx,
      cIdx >= 0 ? cols[cIdx] : null, cIdx,
    );
  }

  document.addEventListener("mousemove", updateTableHover, { passive: true });
  addEventListener("scroll", hideHoverChrome, true);
  addEventListener("resize", hideHoverChrome);

  // ── cell right-click context menu ──
  function cellContextMenu(box, td, r, c, e) {
    if (e.altKey || e.shiftKey) return; // keep system menu option
    e.preventDefault();
    e.stopPropagation();
    hideHoverChrome();
    activate(box);
    if (!inSel(box, r, c)) {
      const cell = box.t.rows[r][c];
      box.sel = { r0: r, c0: c, r1: r + cell.rowspan - 1, c1: c + cell.colspan - 1 };
      paintSel(box);
    }
    const s = () => rect(box.sel);
    const curSel = s();
    const origCell = box.t.rows[curSel.r0]?.[curSel.c0];
    const singleMerged = !!origCell && (origCell.colspan > 1 || origCell.rowspan > 1)
      && curSel.r1 === curSel.r0 + origCell.rowspan - 1
      && curSel.c1 === curSel.c0 + origCell.colspan - 1;
    const multiCell = curSel.r1 > curSel.r0 || curSel.c1 > curSel.c0;

    LoreShell.menu({ x: e.clientX, y: e.clientY }, [
      { icon: "pen", label: "編輯儲存格", run: () => editCell(box, td, r, c) },
      "-",
      { icon: "rowAbove", label: "上方插入列", run: () => change(box, (t) => insertRow(t, s().r0)) },
      { icon: "rowBelow", label: "下方插入列", run: () => change(box, (t) => insertRow(t, s().r1 + 1)) },
      { icon: "colLeft", label: "左側插入欄", run: () => change(box, (t) => insertCol(t, s().c0)) },
      { icon: "colRight", label: "右側插入欄", run: () => change(box, (t) => insertCol(t, s().c1 + 1)) },
      "-",
      {
        icon: singleMerged ? "split" : "merge",
        label: "合併／分割儲存格",
        run: () => change(box, (t) => (singleMerged || !multiCell ? split(t, s()) : merge(t, s()))),
      },
      { icon: "lineBelow", label: "切換水平線", run: () => { const x = s(); change(box, (t) => toggleRule(t, x.r1 + 1, x.c0, x.c1)); } },
      { icon: "spark", label: "一鍵修正排版", run: () => runOneClickFix(box, box.p.querySelector(".tbl-fix-btn") || document.createElement("button")) },
      "-",
      {
        icon: "rowDelete",
        label: "刪除選取列",
        run: () => {
          const x = s();
          change(box, (t) => deleteRows(t, x.r0, x.r1));
          box.sel = { r0: Math.max(0, x.r0 - 1), c0: x.c0, r1: Math.max(0, x.r0 - 1), c1: x.c0 };
        },
      },
      {
        icon: "colDelete",
        label: "刪除選取欄",
        run: () => {
          const x = s();
          change(box, (t) => deleteCols(t, x.c0, x.c1));
          box.sel = { r0: x.r0, c0: Math.max(0, x.c0 - 1), r1: x.r0, c1: Math.max(0, x.c0 - 1) };
        },
      },
    ]);
  }

  function runFixActive() {
    if (active) {
      return runOneClickFix(active, active.p.querySelector(".tbl-fix-btn") || document.createElement("button"));
    }
    const firstTable = document.querySelector("#paper .para.tbl table");
    const box = firstTable ? tableBoxMap.get(firstTable) : null;
    if (box) {
      activate(box);
      return runOneClickFix(box, box.p.querySelector(".tbl-fix-btn") || document.createElement("button"));
    }
    LoreShell.toast("請先點選一個表格再執行一鍵修正");
  }

  // Click elsewhere ends table editing; keys act on the active table.
  document.addEventListener("click", (e) => { if (active && !e.target.closest(".tbl, .hint, .tip, .menu, .tbl-ins-pill, .tbl-strip, #styleGallery, #tableFixPop")) deactivate(); });
  document.addEventListener("keydown", (e) => {
    if (!active || e.target.isContentEditable || /INPUT|TEXTAREA|SELECT/.test(e.target.tagName)) return;
    if ((e.ctrlKey || e.metaKey) && e.key === "z") { e.preventDefault(); undo(active); }
    else if (e.key === "Escape") deactivate();
    else if ((e.key === "Enter" && !e.isComposing) && active.sel) {
      e.preventDefault();
      const { r0, c0 } = rect(active.sel);
      const [r, c] = origin(active.t, r0, c0);
      const td = active.p.querySelector(`td[data-r="${r}"][data-c="${c}"]`);
      if (td) editCell(active, td, r, c);
    }
  });

  return { isTable, mount, insertNew, runFixActive, ops: { insertRow, deleteRows, insertCol, deleteCols, merge, split, toggleRule } };
})();

// Load the Track-Changes-linked Experiment Todo module alongside the table editor.
if (!window.PCTodos && typeof document !== "undefined") {
  const _s = document.createElement("script");
  _s.src = "todos.js";
  document.head.append(_s);
}
