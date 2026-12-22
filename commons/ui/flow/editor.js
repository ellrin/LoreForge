// LoreFlow.edit(): the flow-figure editor, a full-screen dialog over the host page (docs/flow-figures.md).
// Same frame as the plotting editor (LorePlot.edit): top bar · left · figure + ⌘K command bar · right · 助手.
//
//   const r = await LoreFlow.edit({
//     spec,        // a figure to re-open (lore-flow FlowSpec JSON), null = start a new one
//     title,       // shown in the bar
//     target,      // "slide" | "paper" | null: the 完成 label and the frame
//     frame,       // [w, h] pt the figure fits in (default: the spec's, else a 16:9 slide)
//     pageWidth,   // mm: the document's width (a paper's \linewidth), offered as 「本文」 next to 寬
//     doc,         // the document whose notation registry is in force (sent to the server)
//     source,      // starting material (a paper's title and method), or ""
//     sources,     // async () => [{ label, text, load? }]: papers to start from (L-Reader, L-Paper)
//     api,         // "/flow/api"
//     save,        // async ({ spec }) → true | message; 完成 calls it (null: no 完成)
//   });          // → { spec } when saved, null when closed
(() => {
  "use strict";
  const LF = (window.LoreFlow = window.LoreFlow || {});
  const clone = (o) => (o == null ? o : JSON.parse(JSON.stringify(o)));
  const MM_PT = 72 / 25.4;
  const ptToMm1 = (pt) => Math.round((pt / MM_PT) * 10) / 10;

  function h(tag, attrs, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs ?? {})) {
      if (v == null || v === false) continue;
      if (k === "class") e.className = v;
      else if (k.startsWith("on")) e[k] = v;
      else if (k === "value") e.value = v;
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
  // Safe Enter handler that ignores IME candidate confirmation (including macOS WKWebView/Safari
  // where compositionend fires immediately before keydown(Enter)).
  function onEnter(el, fn, { shiftNewline = false } = {}) {
    let composing = false;
    let lastCompEnd = 0;
    el.addEventListener("compositionstart", () => { composing = true; });
    el.addEventListener("compositionend", () => {
      composing = false;
      lastCompEnd = performance.now();
    });
    el.addEventListener("keydown", (e) => {
      if (e.key !== "Enter") return;
      if (shiftNewline && e.shiftKey) return;
      if (composing || e.isComposing || e.keyCode === 229 || (performance.now() - lastCompEnd) < 120) return;
      e.preventDefault();
      fn(e);
    });
  }
  function block(n, title, key, open = true, count = "") {
    if (window.LoreShell?.block) return window.LoreShell.block({ n, title, count, key: `flow.${key}`, open });
    const isOpen = open;
    const toggle = h("button", { type: "button", class: "toggle", "aria-expanded": String(isOpen) }, isOpen ? "−" : "+");
    const c = h("span", { class: "c" }, count);
    const el = h("section", { class: "block", "data-open": String(isOpen) }, h("div", { class: "block-head" }, h("span", { class: "n" }, n), h("h3", {}, title), c, toggle));
    el.body = h("div", { class: "block-body" });
    el.append(el.body);
    el.setCount = (v) => { c.textContent = v ?? ""; };
    el.setOpen = (on) => { el.dataset.open = String(on); toggle.textContent = on ? "−" : "+"; toggle.setAttribute("aria-expanded", String(on)); };
    toggle.onclick = () => el.setOpen(el.dataset.open !== "true");
    el.querySelector("h3").onclick = () => el.setOpen(el.dataset.open !== "true");
    return el;
  }
  async function post(api, path, body) {
    const r = await fetch(`${api}${path}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
    const j = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(j.error || `${r.status}`);
    return j;
  }

  // KaTeX for symbols in the steps (the figure itself is drawn by the server)
  let katexLoading = null;
  function katex(base) {
    if (window.katex) return Promise.resolve();
    if (katexLoading) return katexLoading;
    const css = h("link", { rel: "stylesheet", href: `${base}/katex/katex.min.css` });
    document.head.append(css);
    katexLoading = new Promise((ok) => { const s = h("script", { src: `${base}/katex/katex.min.js` }); s.onload = ok; s.onerror = ok; document.head.append(s); });
    return katexLoading;
  }
  function tex(s, macros = {}) {
    const span = h("span");
    String(s ?? "").split(/(\$[^$]+\$)/).forEach((part) => {
      if (/^\$[^$]+\$$/.test(part) && window.katex) {
        const m = h("span");
        try { window.katex.render(part.slice(1, -1), m, { throwOnError: false, macros }); } catch { m.textContent = part; }
        span.append(m);
      } else span.append(part);
    });
    return span;
  }
  function renderKatexExpr(latex, macros = {}) {
    const m = h("span", { class: "lf-katex" });
    const raw = String(latex ?? "").replace(/^\$|\$$/g, "");
    if (window.katex && raw) {
      try { window.katex.render(raw, m, { throwOnError: false, macros }); return m; } catch {}
    }
    m.textContent = raw ? `$${raw}$` : "";
    return m;
  }

  const DASHES = [["solid", "實線"], ["dash", "虛線"], ["sysDash", "短虛線"], ["sysDot", "點線"], ["lgDash", "長虛線"], ["dashDot", "虛點線"]];
  const DASH_SVG = { solid: "", dash: "4 3", sysDash: "3 1", sysDot: "1 1", lgDash: "8 3", dashDot: "4 3 1 3", lgDashDot: "8 3 1 3", dashed: "4 3", dotted: "1.5 2", none: "" };
  const THEME_SWATCHES = [
    { id: "none",   label: "無", fill: null,      line: "#94a3b8" },
    { id: "white",  label: "白", fill: "#ffffff", line: "#cbd5e1" },
    { id: "blue",   label: "藍", fill: "#dbeafe", line: "#2563eb" },
    { id: "teal",   label: "青", fill: "#ccfbf1", line: "#0d9488" },
    { id: "green",  label: "綠", fill: "#dcfce7", line: "#16a34a" },
    { id: "orange", label: "橘", fill: "#ffedd5", line: "#ea580c" },
    { id: "red",    label: "紅", fill: "#fee2e2", line: "#dc2626" },
    { id: "purple", label: "紫", fill: "#f3e8ff", line: "#7c3aed" },
    { id: "pink",   label: "粉", fill: "#fce7f3", line: "#db2777" },
    { id: "yellow", label: "黃", fill: "#fef9c3", line: "#ca8a04" },
    { id: "brown",  label: "棕", fill: "#efebe9", line: "#795548" },
    { id: "grey",   label: "灰", fill: "#f1f5f9", line: "#64748b" },
  ];
  const TEXT_SWATCHES = [
    { id: "",       label: "預設", hex: "#1e293b" },
    { id: "000000", label: "黑",   hex: "#000000" },
    { id: "FFFFFF", label: "白",   hex: "#ffffff" },
    { id: "blue",   label: "藍",   hex: "#1d4ed8" },
    { id: "teal",   label: "青",   hex: "#0f766e" },
    { id: "green",  label: "綠",   hex: "#15803d" },
    { id: "orange", label: "橘",   hex: "#c2410c" },
    { id: "red",    label: "紅",   hex: "#b91c1c" },
    { id: "purple", label: "紫",   hex: "#6d28d9" },
    { id: "grey",   label: "灰",   hex: "#475569" },
  ];
  const NODE_DASHES = [["solid", "實線"], ["dashed", "虛線"], ["dotted", "點線"], ["none", "無框"]];
  const NODE_LINE_WS = [["0.6", "細"], ["1.0", "標"], ["1.8", "粗"]];
  const NODE_SHAPES = [["rect", "方框"], ["round", "圓角"], ["pill", "膠囊"], ["trapezoid", "梯形"], ["ellipse", "橢圓"], ["can", "圓柱"]];
  const EDGE_SHADES = [["light", "淺"], ["medium", "中"], ["dark", "深"]];
  const EDGE_DASHES_QUICK = [["solid", "實線"], ["dash", "虛線"], ["sysDash", "短虛線"], ["sysDot", "點線"], ["dashDot", "虛點線"]];
  const EDGE_WIDTHS = [["0.7", "細"], ["1.2", "標"], ["2.0", "粗"], ["3.0", "特粗"]];
  const CREATOR_SHAPES = [
    ["rect", "方框"], ["round", "圓角"], ["pill", "膠囊"], ["trapezoid", "梯形"],
    ["hexagon", "六邊形"], ["cylinder", "圓柱"], ["encoder", "編碼器"], ["decoder", "解碼器"], ["layers", "多層堆疊"],
  ];
  const CREATOR_BADGES = [["", "無"], ["snowflake", "❄ 凍結"], ["flame", "🔥 可訓練"], ["lock", "🔒 鎖定"]];
  function resolveSwatchCss(val, role = "fill") {
    const v = String(val ?? "").trim();
    if (!v || v === "none") return null;
    if (/^#?[0-9a-fA-F]{6}$/.test(v)) return v.startsWith("#") ? v : `#${v}`;
    const sw = THEME_SWATCHES.find((s) => s.id === v.toLowerCase());
    if (sw) return role === "line" ? sw.line : (sw.fill || sw.line);
    return null;
  }
  function colorInputHex(val, fallback = "#2563eb", role = "fill") {
    const css = resolveSwatchCss(val, role);
    return css && /^#[0-9a-fA-F]{6}$/.test(css) ? css.toLowerCase() : fallback;
  }
  function hexToDsl(val) {
    return String(val ?? "").replace(/^#/, "").toUpperCase();
  }
  const LINE_NAMES = { data: "資料流", side: "支線", supervision: "監督", feedback: "回饋", "loss-out": "損失輸出", compare: "比較", optional: "可選", shared: "共享權重", skip: "跳接", concat: "串接", down: "降採樣", up: "升採樣", cross: "跨區塊", stage: "階段", repeat: "重複", zoom: "放大" };
  const RATIOS = [[null, "自動"], [[16, 9], "16:9"], [[3, 2], "3:2"], [[5, 6], "5:6"]];
  const CRITIQUE_TAGS = [
    ["缺少圖示", "為適合的階段補上清楚且貼切的圖示（icon）"],
    ["風格單調", "升級為較豐富的積木模組、柔和分群與配色層次"],
    ["版面擁擠", "改善間距、留白與對齊，避免擠在一起或字級過小"],
    ["層次不清", "用清楚的區塊分組與視覺階層呈現各階段關係"],
    ["箭頭太亂", "簡化連線走向、減少轉折與交叉"],
    ["保留數據", "完整保留現有所有樣本數、數值與專有名詞"],
  ];

  // Localized Chinese names, one-line descriptions, and 24x24 currentColor line SVGs for builtin modules
  const BUILTIN_MOD_INFO = {
    box: { name: "標準方塊", desc: "含文字標籤的步驟或模組方塊", svg: '<rect x="3" y="6" width="18" height="12" rx="2"/><line x1="7" y1="12" x2="17" y2="12"/>' },
    op: { name: "運算節點", desc: "加減、乘積、串接等圓形運算子", svg: '<circle cx="12" cy="12" r="8"/><line x1="12" y1="8.5" x2="12" y2="15.5"/><line x1="8.5" y1="12" x2="15.5" y2="12"/>' },
    loss: { name: "損失函數", desc: "標示目標函數或評估指標（如 L_seg）", svg: '<rect x="3" y="6" width="18" height="12" rx="6"/><path d="M9 15l2-6h1l2 6M9.8 13h4.4"/>' },
    label: { name: "純文字標籤", desc: "無外框的輸出類別或註解文字", svg: '<path d="M5 7h14M12 7v10M8.5 17h7"/>' },
    image: { name: "單張影像", desc: "展示輸入影像、遮罩或熱度圖", svg: '<rect x="3" y="5" width="18" height="14" rx="2"/><circle cx="8.5" cy="9.5" r="1.5"/><path d="M21 16l-5-5-7 7"/>' },
    chart: { name: "統計圖表", desc: "長條圖、分布曲線或散點縮圖", svg: '<path d="M4 19h16"/><rect x="6" y="11" width="3" height="8"/><rect x="10.5" y="7" width="3" height="12"/><rect x="15" y="13" width="3" height="6"/>' },
    icon: { name: "圖示元件", desc: "從內建圖示庫挑選的簡潔圖示", svg: '<path d="M12 3l2.4 4.9 5.4.8-3.9 3.8.9 5.4L12 15.3 7.2 17.9l.9-5.4L4.2 8.7l5.4-.8z"/>' },
    "image-stack": { name: "多張影像疊", desc: "多張堆疊錯位排列的影像序列", svg: '<rect x="3" y="7" width="13" height="12" rx="1.5"/><path d="M7 5h12a1.5 1.5 0 0 1 1.5 1.5V17"/>' },
    "feature-stack": { name: "特徵圖堆疊", desc: "捲積特徵圖與多通道張量堆疊", svg: '<rect x="4" y="8" width="10" height="12" rx="1"/><path d="M8 6h9v11M12 4h8v11"/>' },
    "vector-bar": { name: "向量長條", desc: "一維向量或嵌入表示的格狀長條", svg: '<rect x="3" y="9" width="18" height="6" rx="1"/><line x1="7.5" y1="9" x2="7.5" y2="15"/><line x1="12" y1="9" x2="12" y2="15"/><line x1="16.5" y1="9" x2="16.5" y2="15"/>' },
    matrix: { name: "矩陣網格", desc: "二維矩陣或注意力權重方格", svg: '<rect x="4" y="4" width="16" height="16" rx="1.5"/><line x1="4" y1="9.3" x2="20" y2="9.3"/><line x1="4" y1="14.7" x2="20" y2="14.7"/><line x1="9.3" y1="4" x2="9.3" y2="20"/><line x1="14.7" y1="4" x2="14.7" y2="20"/>' },
    "layer-bars": { name: "直立層條", desc: "逐層排列的直立神經網路層條", svg: '<rect x="4" y="5" width="3" height="14" rx=".8"/><rect x="10.5" y="7" width="3" height="10" rx=".8"/><rect x="17" y="9" width="3" height="6" rx=".8"/>' },
    "cuboid-seq": { name: "3D 立體序列", desc: "具深度的立體長方體網路模組", svg: '<path d="M4 9l4-3h12l-4 3z"/><rect x="4" y="9" width="12" height="10"/><path d="M16 9v10l4-3V6"/>' },
    unet: { name: "U-Net 架構", desc: "含跳躍連線的對稱編解碼網路", svg: '<path d="M4 6v10h4v2h8v-2h4V6"/><path d="M7 9h10" stroke-dasharray="2 2"/>' },
    encoder: { name: "編碼器", desc: "沿流程逐步壓縮維度的編碼模組", svg: '<polygon points="4,5 20,9 20,15 4,19"/>' },
    decoder: { name: "解碼器", desc: "沿流程逐步還原維度的解碼模組", svg: '<polygon points="4,9 20,5 20,19 4,15"/>' },
    autoencoder: { name: "自編碼器", desc: "包含瓶頸層的完整編解碼結構", svg: '<polygon points="3,6 10,10 10,14 3,18"/><polygon points="21,6 14,10 14,14 21,18"/><line x1="10" y1="12" x2="14" y2="12"/>' },
    nn: { name: "小型網路", desc: "節點連線組成的輕量神經網路", svg: '<circle cx="5" cy="7" r="1.8"/><circle cx="5" cy="17" r="1.8"/><circle cx="12" cy="12" r="1.8"/><circle cx="19" cy="8" r="1.8"/><circle cx="19" cy="16" r="1.8"/><path d="M6.7 8l3.6 3M6.7 16l3.6-3M13.7 11l3.6-2M13.7 13l3.6 2"/>' },
    brace: { name: "大括號群組", desc: "將多個項目歸納標註的括號", svg: '<path d="M15 4c-2 0-3 1-3 3v3c0 1.2-.8 2-2 2 1.2 0 2 .8 2 2v3c0 2 1 3 3 3"/>' },
  };
  const DEFAULT_MOD_SVG = '<rect x="4" y="6" width="16" height="12" rx="2"/><circle cx="9" cy="12" r="1.2"/><circle cx="15" cy="12" r="1.2"/>';
  function modIconSvg(kind) {
    const inner = BUILTIN_MOD_INFO[kind]?.svg ?? DEFAULT_MOD_SVG;
    const span = h("span", { class: "lf-mod-ico", "aria-hidden": "true" });
    span.innerHTML = `<svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">${inner}</svg>`;
    return span;
  }
  function cleanModuleDesc(raw) {
    let s = String(raw ?? "").trim();
    if (!s) return "";
    s = s.replace(/\s*\((?:params|style|styles)\s*:[^)]*\)/gi, "");
    s = s.replace(/\$([^$]+)\$/g, (_, inner) =>
      inner
        .replace(/\\mathcal\s*\{?([A-Za-z])\}?/g, "$1")
        .replace(/\\boldsymbol\s*\{([^}]+)\}/g, "$1")
        .replace(/\\([A-Za-z]+)/g, "$1")
        .replace(/[{}]/g, "")
        .replace(/\s+/g, " ")
        .trim()
    );
    return s.replace(/\s{2,}/g, " ").replace(/[;,:：；]\s*$/, "").trim();
  }

  // ── DSL surgical helpers for inline node/edge/chart editing & module drawer ──
  const escRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const escQ = (s) => String(s ?? "").replace(/"/g, '\\"');
  const labelToEdit = (s) => String(s ?? "").replace(/\\\\/g, "\n");
  const editToLabel = (s) => String(s ?? "").replace(/\r?\n/g, "\\\\");
  function nodeLineRe(id) {
    return new RegExp(`^(\\s*)(${escRe(id)}):(\\s+)(\\S+)(.*)$`);
  }
  function tokenizeDslLine(raw) {
    const line = String(raw ?? "");
    const indent = /^(\s*)/.exec(line)[1];
    let i = indent.length;
    const tokens = [];
    let comment = "";
    while (i < line.length) {
      const ch = line[i];
      if (/\s/.test(ch)) { i++; continue; }
      if (ch === "#") { comment = line.slice(i); break; }
      if (ch === '"') {
        const start = i++;
        let text = "";
        while (i < line.length) {
          if (line[i] === "\\" && line[i + 1] === '"') { text += '"'; i += 2; }
          else if (line[i] === '"') { i++; break; }
          else { text += line[i++]; }
        }
        tokens.push({ type: "quoted", raw: line.slice(start, i), text });
      } else {
        const start = i;
        let depth = 0, inQ = false;
        while (i < line.length) {
          const c = line[i];
          if (inQ) {
            if (c === "\\" && line[i + 1] === '"') { i += 2; continue; }
            if (c === '"') inQ = false;
            i++;
            continue;
          }
          if (c === "[") depth++;
          else if (c === "]" && depth > 0) depth--;
          else if (c === '"') {
            if (depth > 0 || (i > start && line[i - 1] === "=")) { inQ = true; i++; continue; }
            break;
          } else if (depth === 0 && (/\s/.test(c) || c === "#")) {
            break;
          }
          i++;
        }
        const word = line.slice(start, i);
        tokens.push({ type: "word", raw: word, text: word });
      }
    }
    return { indent, tokens, comment };
  }
  function parseEdgeLine(raw) {
    const { indent, tokens, comment } = tokenizeDslLine(raw);
    if (!tokens.length) return null;
    if (tokens[0].type === "word" && /^(panel|region|var|fig|align|arrange|template|legend)$/.test(tokens[0].raw)) return null;
    if (!tokens.some((t) => t.type === "word" && t.raw === "->")) return null;
    const chain = [];
    const rest = [];
    let expectNode = true, inRest = false;
    for (const t of tokens) {
      if (!inRest && t.type === "word" && t.raw === "->") {
        expectNode = true;
      } else if (!inRest && expectNode && t.type === "word") {
        const ci = t.raw.indexOf(":");
        if (ci >= 0) {
          const lhs = t.raw.slice(0, ci);
          const rhs = t.raw.slice(ci);
          if (lhs) chain.push(lhs);
          rest.push({ type: "word", raw: rhs, text: rhs });
          expectNode = false;
          inRest = true;
        } else {
          chain.push(t.raw);
          expectNode = false;
        }
      } else {
        inRest = true;
        rest.push(t);
      }
    }
    if (chain.length < 2) return null;
    return { indent, chain, rest, comment };
  }
  function edgePairsOf(chain, counts) {
    const pairs = [];
    for (let i = 0; i + 1 < chain.length; i++) {
      const rawFrom = chain[i];
      const rawTo = chain[i + 1];
      const from = rawFrom.includes(">") ? rawFrom.split(">")[0] : rawFrom;
      const to = rawTo;
      const base = `${from}>${to}`;
      const nth = (counts.get(base) || 0) + 1;
      counts.set(base, nth);
      const key = nth <= 1 ? base : `${base}#${nth}`;
      pairs.push({ idx: i, rawFrom, rawTo, from, to, base, nth, key });
    }
    return pairs;
  }
  function formatEdgeLine(indent, chain, restTokens, comment = "") {
    const restStr = restTokens.length ? ` ${restTokens.map((t) => t.raw).join(" ")}` : "";
    const comStr = comment ? ` ${comment}` : "";
    return `${indent}${chain.join(" -> ")}${restStr}${comStr}`;
  }
  function dslDeleteEdge(dsl, edgeKey) {
    const counts = new Map();
    const out = [];
    for (const line of String(dsl ?? "").split("\n")) {
      const parsed = parseEdgeLine(line);
      if (!parsed) { out.push(line); continue; }
      const pairs = edgePairsOf(parsed.chain, counts);
      const hit = pairs.find((p) => p.key === edgeKey);
      if (!hit) { out.push(line); continue; }
      const left = parsed.chain.slice(0, hit.idx + 1);
      const right = parsed.chain.slice(hit.idx + 1);
      let usedComment = false;
      if (left.length >= 2) {
        out.push(formatEdgeLine(parsed.indent, left, parsed.rest, parsed.comment));
        usedComment = true;
      }
      if (right.length >= 2) {
        out.push(formatEdgeLine(parsed.indent, right, parsed.rest, usedComment ? "" : parsed.comment));
      }
    }
    return out.join("\n");
  }
  function dslGetEdgeAttrs(dsl, edgeKey) {
    const counts = new Map();
    for (const line of String(dsl ?? "").split("\n")) {
      const parsed = parseEdgeLine(line);
      if (!parsed) continue;
      const pairs = edgePairsOf(parsed.chain, counts);
      if (!pairs.some((p) => p.key === edgeKey)) continue;
      const attrs = { color: "", shade: "", dash: "", width: "", label: "", curve: false };
      for (const t of parsed.rest) {
        if (t.type === "quoted") {
          if (!attrs.label) attrs.label = t.text;
        } else if (t.type === "word") {
          if (t.raw === "curve") attrs.curve = true;
          else if (t.raw.startsWith("color=")) attrs.color = String(parseDslValue(t.raw.slice(6)));
          else if (t.raw.startsWith("shade=")) attrs.shade = String(parseDslValue(t.raw.slice(6)));
          else if (t.raw.startsWith("dash=")) attrs.dash = String(parseDslValue(t.raw.slice(5)));
          else if (t.raw.startsWith("width=")) attrs.width = String(parseDslValue(t.raw.slice(6)));
        }
      }
      return attrs;
    }
    return { color: "", shade: "", dash: "", width: "", label: "", curve: false };
  }
  function dslSetEdgeAttr(dsl, edgeKey, key, val) {
    const counts = new Map();
    const out = [];
    for (const line of String(dsl ?? "").split("\n")) {
      const parsed = parseEdgeLine(line);
      if (!parsed) { out.push(line); continue; }
      const pairs = edgePairsOf(parsed.chain, counts);
      const hit = pairs.find((p) => p.key === edgeKey);
      if (!hit) { out.push(line); continue; }
      let nextRest = [...parsed.rest];
      if (key === "curve") {
        nextRest = nextRest.filter((t) => !(t.type === "word" && t.raw === "curve"));
        if (val) nextRest.push({ type: "word", raw: "curve", text: "curve" });
      } else if (key === "label") {
        const clean = String(val ?? "");
        const qi = nextRest.findIndex((t) => t.type === "quoted");
        if (!clean) {
          if (qi >= 0) nextRest.splice(qi, 1);
        } else {
          const tok = { type: "quoted", raw: `"${escQ(clean)}"`, text: clean };
          if (qi >= 0) nextRest[qi] = tok;
          else nextRest.push(tok);
        }
      } else {
        const remove = val === null || val === undefined || val === "";
        const formatted = remove ? "" : `${key}=${formatDslParamValue(val)}`;
        let replaced = false;
        const rebuilt = [];
        for (const t of nextRest) {
          if (t.type === "word" && t.raw.startsWith(`${key}=`)) {
            replaced = true;
            if (!remove) rebuilt.push({ type: "word", raw: formatted, text: formatted });
          } else {
            rebuilt.push(t);
          }
        }
        if (!replaced && !remove) rebuilt.push({ type: "word", raw: formatted, text: formatted });
        nextRest = rebuilt;
      }
      if (parsed.chain.length === 2) {
        out.push(formatEdgeLine(parsed.indent, parsed.chain, nextRest, parsed.comment));
      } else {
        const left = parsed.chain.slice(0, hit.idx + 1);
        const right = parsed.chain.slice(hit.idx + 1);
        if (left.length >= 2) out.push(formatEdgeLine(parsed.indent, left, parsed.rest));
        out.push(formatEdgeLine(parsed.indent, [parsed.chain[hit.idx], parsed.chain[hit.idx + 1]], nextRest, parsed.comment));
        if (right.length >= 2) out.push(formatEdgeLine(parsed.indent, right, parsed.rest));
      }
    }
    return out.join("\n");
  }
  function dslIsEdgeCurved(dsl, edgeKey) {
    return dslGetEdgeAttrs(dsl, edgeKey).curve;
  }
  function dslSetEdgeCurve(dsl, edgeKey, curved) {
    return dslSetEdgeAttr(dsl, edgeKey, "curve", Boolean(curved));
  }
  function dslReverseEdge(dsl, edgeKey) {
    const counts = new Map();
    const out = [];
    for (const line of String(dsl ?? "").split("\n")) {
      const parsed = parseEdgeLine(line);
      if (!parsed) { out.push(line); continue; }
      const pairs = edgePairsOf(parsed.chain, counts);
      const hit = pairs.find((p) => p.key === edgeKey);
      if (!hit) { out.push(line); continue; }
      const revRest = parsed.rest.map((t) => {
        if (t.type !== "word") return t;
        if (t.raw.startsWith("from=")) return { ...t, raw: "to=" + t.raw.slice(5), text: "to=" + t.raw.slice(5) };
        if (t.raw.startsWith("to=")) return { ...t, raw: "from=" + t.raw.slice(3), text: "from=" + t.raw.slice(3) };
        return t;
      });
      if (parsed.chain.length === 2) {
        out.push(formatEdgeLine(parsed.indent, [hit.to, hit.from], revRest, parsed.comment));
      } else {
        const left = parsed.chain.slice(0, hit.idx + 1);
        const right = parsed.chain.slice(hit.idx + 1);
        if (left.length >= 2) out.push(formatEdgeLine(parsed.indent, left, parsed.rest));
        out.push(formatEdgeLine(parsed.indent, [hit.to, hit.from], revRest, parsed.comment));
        if (right.length >= 2) out.push(formatEdgeLine(parsed.indent, right, parsed.rest));
      }
    }
    return out.join("\n");
  }
  function dslInsertEdge(dsl, from, to, kind = "data") {
    const text = String(dsl ?? "");
    const lines = text.split("\n");
    const stack = [];
    const nodePanel = new Map();
    const panelEnd = new Map();
    let curPanel = "";
    for (let i = 0; i < lines.length; i++) {
      const { indent, tokens } = tokenizeDslLine(lines[i]);
      if (!tokens.length) continue;
      const head = tokens[0].type === "word" ? tokens[0].raw : "";
      if (head === "panel") {
        const pid = tokens[1]?.text || "";
        stack.push({ kind: "panel", id: pid, indent });
        curPanel = pid;
      } else if (head === "region") {
        stack.push({ kind: "region", id: tokens[1]?.text || "", indent });
      } else if (head === "end") {
        const popped = stack.pop();
        if (popped?.kind === "panel") {
          panelEnd.set(popped.id, { lineIdx: i, indent: popped.indent });
          const outer = [...stack].reverse().find((s) => s.kind === "panel");
          curPanel = outer ? outer.id : "";
        }
      } else if (head.endsWith(":") && head.length > 1) {
        nodePanel.set(head.slice(0, -1), curPanel);
      }
    }
    const pFrom = nodePanel.get(from) ?? "";
    const pTo = nodePanel.get(to) ?? "";
    if (pFrom && pFrom === pTo && panelEnd.has(pFrom)) {
      const { lineIdx, indent } = panelEnd.get(pFrom);
      lines.splice(lineIdx, 0, `${indent}  ${from} -> ${to} : ${kind || "data"}`);
      return lines.join("\n");
    }
    const cross = Boolean((pFrom || pTo) && pFrom !== pTo);
    const effKind = cross && kind === "data" ? "cross" : (kind || "data");
    const edgeLine = `${from} -> ${to} : ${effKind}`;
    const clean = text.endsWith("\n") ? text : (text ? `${text}\n` : "");
    return `${clean}${edgeLine}\n`;
  }
  function dslDuplicateNode(dsl, nodeId) {
    const text = String(dsl ?? "");
    const lines = text.split("\n");
    const re = nodeLineRe(nodeId);
    const idx = lines.findIndex((l) => re.test(l));
    if (idx < 0) return { dsl: text, id: null };
    const used = new Set();
    for (const m of text.matchAll(/^\s*([A-Za-z_][\w-]*):/gm)) used.add(m[1]);
    const base = nodeId.replace(/_\d+$/, "") || nodeId;
    let newId = `${base}_2`;
    for (let k = 2; used.has(newId); k++) newId = `${base}_${k}`;
    const m = re.exec(lines[idx]);
    const [, indent, , sp, mod, rest] = m;
    lines.splice(idx + 1, 0, `${indent}${newId}:${sp}${mod}${rest}`);
    return { dsl: lines.join("\n"), id: newId };
  }
  function parseDslValue(rawVal) {
    if (rawVal.startsWith('"') && rawVal.endsWith('"') && rawVal.length >= 2) {
      return rawVal.slice(1, -1).replace(/\\"/g, '"');
    }
    if (rawVal === "true") return true;
    if (rawVal === "false") return false;
    if (rawVal.startsWith("[") && rawVal.endsWith("]")) {
      try {
        const parsed = JSON.parse(rawVal);
        if (Array.isArray(parsed)) return parsed;
      } catch {}
      const inner = rawVal.slice(1, -1).trim();
      if (!inner) return [];
      return inner.split(",").map((part) => parseDslValue(part.trim()));
    }
    if (/^-?\d+(?:\.\d+)?$/.test(rawVal) && rawVal.length !== 6) {
      const num = Number(rawVal);
      if (Number.isFinite(num)) return num;
    }
    return rawVal;
  }
  function dslGetNodeParams(dsl, nodeId) {
    const re = nodeLineRe(nodeId);
    const params = {};
    for (const line of String(dsl ?? "").split("\n")) {
      const m = re.exec(line);
      if (!m) continue;
      const { tokens } = tokenizeDslLine(m[5]);
      for (const t of tokens) {
        if (t.type !== "word") continue;
        const eq = t.raw.indexOf("=");
        if (eq > 0) {
          const k = t.raw.slice(0, eq);
          const v = t.raw.slice(eq + 1);
          params[k] = parseDslValue(v);
        } else {
          params[t.raw] = true;
        }
      }
      break;
    }
    return params;
  }
  function formatDslParamValue(value) {
    if (Array.isArray(value)) {
      if (value.every((v) => typeof v === "number" && Number.isFinite(v))) {
        return `[${value.join(",")}]`;
      }
      return `[${value.map((v) => `"${escQ(String(v ?? ""))}"`).join(",")}]`;
    }
    if (typeof value === "boolean") return value ? "true" : "false";
    if (typeof value === "number") return String(value);
    const s = String(value);
    return /[\s"#]/.test(s) ? `"${escQ(s)}"` : s;
  }
  function dslSetNodeParam(dsl, nodeId, key, value) {
    const re = nodeLineRe(nodeId);
    const literal = /^part\.[0-9a-f]+\.[0-9a-f]*\.t\d+$/.test(key);
    const remove = value == null || (!literal && value === "");
    const formatted = remove ? "" : key + "=" + (literal ? '"' + escQ(value) + '"' : formatDslParamValue(value));
    return String(dsl ?? "").split("\n").map((line) => {
      const m = re.exec(line);
      if (!m) return line;
      const [, indent, nid, sp, mod, rest] = m;
      const { tokens, comment } = tokenizeDslLine(rest);
      let found = false;
      const next = [];
      for (const t of tokens) {
        const isMatch = t.type === "word" && (t.raw === key || t.raw.startsWith(`${key}=`));
        if (isMatch) {
          found = true;
          if (!remove) next.push({ type: "word", raw: formatted, text: formatted });
        } else {
          next.push(t);
        }
      }
      if (!found && !remove) next.push({ type: "word", raw: formatted, text: formatted });
      const restStr = next.length ? ` ${next.map((t) => t.raw).join(" ")}` : "";
      const comStr = comment ? ` ${comment}` : "";
      return `${indent}${nid}:${sp}${mod}${restStr}${comStr}`;
    }).join("\n");
  }
  function dslSetNodeFlag(dsl, nodeId, flag, enabled) {
    const re = nodeLineRe(nodeId);
    return String(dsl ?? "").split("\n").map((line) => {
      const m = re.exec(line);
      if (!m) return line;
      const [, indent, nid, sp, mod, rest] = m;
      const { tokens, comment } = tokenizeDslLine(rest);
      const next = tokens.filter((t) => !(t.type === "word" && (t.raw === flag || t.raw.startsWith(`${flag}=`))));
      if (enabled) next.push({ type: "word", raw: flag, text: flag });
      const restStr = next.length ? ` ${next.map((t) => t.raw).join(" ")}` : "";
      const comStr = comment ? ` ${comment}` : "";
      return `${indent}${nid}:${sp}${mod}${restStr}${comStr}`;
    }).join("\n");
  }
  function dslClearNodeStyle(dsl, nodeId) {
    const keys = ["fill", "line", "text", "dash", "line_w", "radius", "shape", "alpha", "bold", "small", "text_pt"];
    let d = String(dsl ?? "");
    for (const k of keys) d = dslSetNodeParam(d, nodeId, k, null);
    return d;
  }
  function dslGetNodeLabel(dsl, id) {
    const re = nodeLineRe(id);
    for (const line of String(dsl ?? "").split("\n")) {
      const m = re.exec(line);
      if (!m) continue;
      const { tokens } = tokenizeDslLine(m[5]);
      const q = tokens.find((t) => t.type === "quoted");
      return q ? q.text : "";
    }
    return "";
  }
  function dslSetNodeLabel(dsl, id, label) {
    const re = nodeLineRe(id);
    const quoted = `"${escQ(label)}"`;
    return String(dsl ?? "").split("\n").map((line) => {
      const m = re.exec(line);
      if (!m) return line;
      const [, indent, nid, sp, mod, rest] = m;
      // Find first quoted label before any key=val attribute or comment
      const lm = /^(\s*)"((?:\\"|[^"])*)"(.*)$/.exec(rest);
      if (lm) return `${indent}${nid}:${sp}${mod}${lm[1]}${quoted}${lm[3]}`;
      return `${indent}${nid}:${sp}${mod} ${quoted}${rest}`;
    }).join("\n");
  }
  function panelLineRe(panelId) {
    return new RegExp(`^(\\s*)(panel|region)(\\s+)(${escRe(panelId)})(\\s+.*)?$`);
  }
  function dslGetPanelAttrs(dsl, panelId) {
    const re = panelLineRe(panelId);
    for (const line of String(dsl ?? "").split("\n")) {
      const m = re.exec(line);
      if (!m) continue;
      const { tokens } = tokenizeDslLine(m[5] || "");
      const out = { kind: m[2], title: "", tint: "", line: "", round: false };
      for (const t of tokens) {
        if (t.type === "quoted") { if (!out.title) out.title = t.text; }
        else if (t.type === "word") {
          if (["solid", "dashed", "dotted", "none"].includes(t.raw)) out.line = t.raw;
          else if (t.raw === "round") out.round = true;
          else if (t.raw.startsWith("tint=")) out.tint = String(parseDslValue(t.raw.slice(5)));
          else if (t.raw.startsWith("line=")) out.line = String(parseDslValue(t.raw.slice(5)));
        }
      }
      return out;
    }
    return { kind: "panel", title: "", tint: "", line: "", round: false };
  }
  function dslSetPanelTitle(dsl, panelId, title) {
    const re = panelLineRe(panelId);
    const clean = String(title ?? "");
    return String(dsl ?? "").split("\n").map((line) => {
      const m = re.exec(line);
      if (!m) return line;
      const [, indent, kw, sp, pid, rest = ""] = m;
      const { tokens, comment } = tokenizeDslLine(rest);
      const qi = tokens.findIndex((t) => t.type === "quoted");
      if (!clean) {
        if (qi >= 0) tokens.splice(qi, 1);
      } else {
        const tok = { type: "quoted", raw: `"${escQ(clean)}"`, text: clean };
        if (qi >= 0) tokens[qi] = tok;
        else tokens.unshift(tok);
      }
      const restStr = tokens.length ? ` ${tokens.map((t) => t.raw).join(" ")}` : "";
      const comStr = comment ? ` ${comment}` : "";
      return `${indent}${kw}${sp}${pid}${restStr}${comStr}`;
    }).join("\n");
  }
  function dslSetPanelAttr(dsl, panelId, key, val) {
    const re = panelLineRe(panelId);
    return String(dsl ?? "").split("\n").map((line) => {
      const m = re.exec(line);
      if (!m) return line;
      const [, indent, kw, sp, pid, rest = ""] = m;
      const { tokens, comment } = tokenizeDslLine(rest);
      let next = [...tokens];
      if (key === "line" || key === "border") {
        next = next.filter((t) => !(t.type === "word" && (["solid", "dashed", "dotted", "none"].includes(t.raw) || t.raw.startsWith("line="))));
        if (val) next.push({ type: "word", raw: String(val), text: String(val) });
      } else if (key === "round") {
        next = next.filter((t) => !(t.type === "word" && t.raw === "round"));
        if (val) next.push({ type: "word", raw: "round", text: "round" });
      } else if (key === "tint") {
        const remove = val === null || val === undefined || val === "" || val === "none";
        const formatted = remove ? "" : `tint=${formatDslParamValue(val)}`;
        let found = false;
        const rebuilt = [];
        for (const t of next) {
          if (t.type === "word" && t.raw.startsWith("tint=")) {
            found = true;
            if (!remove) rebuilt.push({ type: "word", raw: formatted, text: formatted });
          } else rebuilt.push(t);
        }
        if (!found && !remove) rebuilt.push({ type: "word", raw: formatted, text: formatted });
        next = rebuilt;
      } else {
        const remove = val === null || val === undefined || val === "";
        const formatted = remove ? "" : `${key}=${formatDslParamValue(val)}`;
        let found = false;
        const rebuilt = [];
        for (const t of next) {
          if (t.type === "word" && (t.raw === key || t.raw.startsWith(`${key}=`))) {
            found = true;
            if (!remove) rebuilt.push({ type: "word", raw: formatted, text: formatted });
          } else rebuilt.push(t);
        }
        if (!found && !remove) rebuilt.push({ type: "word", raw: formatted, text: formatted });
        next = rebuilt;
      }
      const restStr = next.length ? ` ${next.map((t) => t.raw).join(" ")}` : "";
      const comStr = comment ? ` ${comment}` : "";
      return `${indent}${kw}${sp}${pid}${restStr}${comStr}`;
    }).join("\n");
  }
  function dslInsertPanel(dsl, { title = "階段名稱", tint = "blue", line = "solid", round = true, wrapNodeId = null } = {}) {
    const text = String(dsl ?? "");
    const usedPanels = new Set();
    for (const m of text.matchAll(/^\s*(?:panel|region)\s+([A-Za-z_][\w-]*)/gm)) usedPanels.add(m[1]);
    let panelId = "p1";
    for (let k = 1; usedPanels.has(panelId); k++) panelId = `p${k}`;
    const usedNodes = new Set();
    for (const m of text.matchAll(/^\s*([A-Za-z_][\w-]*):/gm)) usedNodes.add(m[1]);
    let starterId = "step1";
    for (let k = 1; usedNodes.has(starterId); k++) starterId = `step${k}`;

    const attrs = [`panel ${panelId}`, `"${escQ(title)}"`];
    if (tint && tint !== "none") attrs.push(`tint=${formatDslParamValue(tint)}`);
    if (line) attrs.push(line);
    if (round) attrs.push("round");
    const header = attrs.join(" ");

    if (!text.trim()) {
      return {
        dsl: `fig flow\n${header}\n  ${starterId}: box "步驟 1"\nend\n`,
        panelId,
        nodeId: starterId,
      };
    }

    if (wrapNodeId) {
      const lines = text.split("\n");
      const re = nodeLineRe(wrapNodeId);
      let depth = 0;
      let targetIdx = -1;
      let inPanel = false;
      for (let i = 0; i < lines.length; i++) {
        const { tokens } = tokenizeDslLine(lines[i]);
        const head = tokens[0]?.type === "word" ? tokens[0].raw : "";
        if (head === "panel" || head === "region") depth++;
        else if (head === "end" && depth > 0) depth--;
        if (re.test(lines[i])) {
          targetIdx = i;
          inPanel = depth > 0;
          break;
        }
      }
      if (targetIdx >= 0 && !inPanel) {
        const origLine = lines[targetIdx].trim();
        lines.splice(targetIdx, 1, header, `  ${origLine}`, "end");
        return { dsl: lines.join("\n"), panelId, nodeId: wrapNodeId };
      }
    }

    const clean = text.endsWith("\n") ? text : `${text}\n`;
    return {
      dsl: `${clean}${header}\n  ${starterId}: box "步驟 1"\nend\n`,
      panelId,
      nodeId: starterId,
    };
  }
  function dslSetNodeModule(dsl, id, newMod) {
    const re = nodeLineRe(id);
    return String(dsl ?? "").split("\n").map((line) => {
      const m = re.exec(line);
      if (!m) return line;
      const [, indent, nid, sp, , rest] = m;
      // Drop stale style= when switching module kind
      const cleaned = rest.replace(/\s+style=(?:"(?:\\"|[^"])*"|\S+)/g, "");
      return `${indent}${nid}:${sp}${newMod}${cleaned}`;
    }).join("\n");
  }
  function dslDeleteNode(dsl, id) {
    const re = nodeLineRe(id);
    const out = [];
    for (const line of String(dsl ?? "").split("\n")) {
      if (re.test(line)) continue;
      // Align lines: remove id; drop if < 2 ids left
      const am = /^(\s*align\s+(?:row|col)\s+)(.+)$/.exec(line);
      if (am) {
        const ids = am[2].trim().split(/\s+/).filter((x) => x !== id);
        if (ids.length >= 2) out.push(`${am[1]}${ids.join(" ")}`);
        continue;
      }
      // Edge lines
      const parsed = parseEdgeLine(line);
      if (parsed) {
        const hasId = parsed.chain.some((x) => x === id || (x.includes(">") && x.split(">")[0] === id));
        if (hasId) {
          const pairs = [];
          for (let i = 0; i + 1 < parsed.chain.length; i++) {
            const a = parsed.chain[i], b = parsed.chain[i + 1];
            const aBase = a.includes(">") ? a.split(">")[0] : a;
            if (aBase !== id && b !== id) pairs.push(formatEdgeLine(parsed.indent, [a, b], parsed.rest));
          }
          out.push(...pairs);
          continue;
        }
      }
      out.push(line);
    }
    return out.join("\n");
  }
  function dslInsertNode(dsl, kind, label, opts = {}) {
    const text = String(dsl ?? "");
    const used = new Set();
    for (const m of text.matchAll(/^\s*([A-Za-z_][\w-]*):/gm)) used.add(m[1]);
    const base = (opts.idBase || kind).replace(/[^A-Za-z0-9_]/g, "_").replace(/^[^A-Za-z_]+/, "") || "n";
    let id = base;
    for (let k = 2; used.has(id); k++) id = `${base}${k}`;
    const extra = opts.extra ? ` ${String(opts.extra).trim()}` : "";
    const snippet = `${id}: ${kind} "${escQ(label ?? kind)}"${extra}`;
    if (!text.trim()) {
      const body = opts.bootstrapPanel
        ? `fig flow\npanel main "流程" tint=blue solid round\n  ${snippet}\nend\n`
        : `fig flow\n  ${snippet}\n`;
      return { dsl: body, id };
    }
    const lines = text.split("\n");
    let inserted = false;
    if (opts.afterNodeId) {
      const re = nodeLineRe(opts.afterNodeId);
      const idx = lines.findIndex((l) => re.test(l));
      if (idx >= 0) {
        const indent = /^(\s*)/.exec(lines[idx])[1];
        lines.splice(idx + 1, 0, `${indent}${snippet}`);
        inserted = true;
      }
    }
    if (!inserted) {
      let lastEnd = -1;
      for (let i = lines.length - 1; i >= 0; i--) {
        if (lines[i].trim() === "end") { lastEnd = i; break; }
      }
      if (lastEnd > 0) {
        lines.splice(lastEnd, 0, `  ${snippet}`);
        inserted = true;
      }
    }
    let nextDsl = inserted ? lines.join("\n") : `${text.endsWith("\n") ? text : `${text}\n`}${snippet}\n`;
    if (opts.connectFrom) {
      nextDsl = dslInsertEdge(nextDsl, opts.connectFrom, id, opts.edgeKind || "data");
    }
    return { dsl: nextDsl, id };
  }

  // Inserting a transform is one undoable graph edit. Reuse an existing
  // segment if possible, otherwise supply editable endpoints in the same scope.
  function dslInsertFunction(dsl, kind, label, { selected, edge, extra = "", replace = false } = {}) {
    let text = String(dsl || "");
    const counts = new Map(), links = [];
    for (const line of text.split("\n")) {
      const p = parseEdgeLine(line);
      if (!p) continue;
      const type = p.rest.filter(t => t.type === "word").map(t => t.raw).join(" ").match(/^:\s*([\w-]+)/)?.[1] || "data";
      for (const pair of edgePairsOf(p.chain, counts)) {
        if (pair.rawFrom !== pair.from || !["data", "side", "concat", "stage"].includes(type)) continue;
        links.push({ ...pair, p });
      }
    }
    const outgoing = links.filter(l => l.from === selected);
    const incoming = links.filter(l => l.to === selected);
    let segment = edge ? links.find(l => l.key === edge) : null;
    if (edge && !segment) throw Error("請選模組內的資料箭頭，保留比較、跨區和回饋線");
    if (!replace && !edge && selected) {
      const sink = dslGetNodeParams(text, selected).role === "output";
      const options = sink ? incoming : outgoing;
      if (options.length > 1) throw Error("有多條支線，請先選要插入的箭頭");
      segment = options[0];
    }
    const add = (mod, name, afterNodeId, attrs) => {
      const node = dslInsertNode(text, mod, name, { extra: attrs, afterNodeId });
      text = node.dsl;
      return node.id;
    };
    let id;
    if (replace) {
      id = selected;
      for (const key of ["role","object_type","w","h","grow","size","style"]) text = dslSetNodeParam(text, id, key, null);
      text = dslSetNodeModule(text, id, kind);
      text = dslSetNodeParam(text, id, "object_type", "function");
      if (extra) text = dslSetNodeParam(text, id, "style", extra.slice(6));
    } else {
      const src = segment?.from || selected || add("box", "Input", null, "role=input");
      id = add(kind, label, src, [extra, "object_type=function"].filter(Boolean).join(" "));
      if (segment) {
        // Split only the selected arrow. Its measurement/label stays on
        // the incoming leg. Never duplicate an annotation along a chain.
        const serial = new Map();
        text = text.split("\n").map(line => {
          const p = parseEdgeLine(line);
          if (!p) return line;
          const pairs = edgePairsOf(p.chain, serial);
          if (!pairs.some(l => l.key === segment.key)) return line;
          return pairs.map((l, i) => {
            const target = l.key === segment.key ? id : l.to;
            const attrs = l.key === segment.key ? p.rest.filter(t => !t.raw.startsWith("to=")) : p.rest;
            return formatEdgeLine(p.indent, [l.rawFrom, target], attrs, i ? "" : p.comment);
          }).join("\n");
        }).join("\n");
        return { id, dsl: dslInsertEdge(text, id, segment.to), split: segment.key };
      }
      text = dslInsertEdge(text, src, id);
    }
    if (replace && !incoming.length) {
      const input = add("box", "Input", id, "role=input");
      text = dslInsertEdge(text, input, id);
    }
    if (!replace || !outgoing.length) {
      const output = add("box", "Output", id, "role=output");
      text = dslInsertEdge(text, id, output);
    }
    return { id, dsl: text };
  }


  // A palette with exactly one entry per point is ordered data. Keep short
  // repeating palettes as styles, and carry explicit point colours with the point.
  function moveTimelinePoint(row, from, to) {
    if (!Number.isInteger(from) || from < 0 || from >= row.points.length) return;
    if (to !== null && (!Number.isInteger(to) || to < 0 || to >= row.points.length)) return;
    const lists = [row.points];
    if (Array.isArray(row.colors) && row.colors.length === row.points.length) lists.push(row.colors);
    for (const list of lists) {
      const [value] = list.splice(from, 1);
      if (to !== null) list.splice(to, 0, value);
    }
  }
  const timelineRows = (tl) => [tl, ...(Array.isArray(tl?.rows_after_v1) ? tl.rows_after_v1 : [])];
  LF._timeline = { timelineRows, moveTimelinePoint };

  // Keep the real edge anchor separate from its handle. At fit-to-page
  // zoom a short label may be thinner than a pair of full-size handles.
  function connectionHandles(x, y, w, h, pixel) {
    const r = 4.6 * pixel;
    const clearance = r + 3 * pixel;
    const dx = Math.max(0, clearance - w / 2);
    const dy = Math.max(0, clearance - h / 2);
    return [
      [x + w / 2, y, 0, -dy],
      [x + w, y + h / 2, dx, 0],
      [x + w / 2, y + h, 0, dy],
      [x, y + h / 2, -dx, 0],
    ].map(([px, py, ox, oy]) => ({ px, py, cx: px + ox, cy: py + oy, r }));
  }
  LF._connectionHandles = connectionHandles;

  LF._dsl = {
    dslInsertFunction,
    dslSetNodeParam, dslSetNodeFlag, dslClearNodeStyle, dslGetNodeParams, dslGetNodeLabel,
    dslSetNodeLabel, dslSetNodeModule, dslDeleteNode, dslDuplicateNode, dslInsertNode,
    dslGetEdgeAttrs, dslSetEdgeAttr, dslIsEdgeCurved, dslSetEdgeCurve, dslReverseEdge, dslDeleteEdge, dslInsertEdge,
    dslGetPanelAttrs, dslSetPanelTitle, dslSetPanelAttr, dslInsertPanel,
  };

  /** Turn an existing L1 DSL into a clean human-readable starting description for re-drafting. */
  function describeDsl(dsl) {
    const cleanText = (s) => String(s ?? "").replace(/\\"/g, '"').replace(/\\\\/g, " / ").replace(/\s+/g, " ").trim();
    const nodes = new Map();
    const items = [];
    const edges = [];
    for (const raw of String(dsl ?? "").split("\n")) {
      const line = raw.trim();
      if (!line || line.startsWith("#") || /^(fig|end|align|var|region|style)\b/.test(line)) continue;
      if (line.startsWith("panel ")) {
        const pm = /"((?:\\"|[^"])*)"/.exec(line);
        if (pm) {
          const title = cleanText(pm[1]);
          if (title && title.toLowerCase() !== "none") items.push(`[區塊] ${title}`);
        }
        continue;
      }
      // Node line: `id: kind "label" ... caption="sub"`
      const nm = /^([A-Za-z_][\w-]*):\s+(\S+)(.*)$/.exec(line);
      if (nm) {
        const [, id, kind, rest] = nm;
        const lm = /^\s*"((?:\\"|[^"])*)"/.exec(rest);
        const label = lm ? cleanText(lm[1]) : id;
        const cm = /\bcaption="((?:\\"|[^"])*)"/.exec(rest);
        const cap = cm ? cleanText(cm[1]) : "";
        nodes.set(id, label);
        items.push(`- ${label}${cap ? `（${cap}）` : ""}`);
        continue;
      }
      // Edge line containing -> outside quotes
      const hasArrow = line.split('"').filter((_, i) => i % 2 === 0).some((p) => p.includes("->"));
      if (hasArrow) {
        let colonIdx = -1, inQ = false;
        for (let i = 0; i < line.length; i++) {
          if (line[i] === '"' && line[i - 1] !== "\\") inQ = !inQ;
          else if (!inQ && line[i] === ":") { colonIdx = i; break; }
        }
        const lhs = (colonIdx >= 0 ? line.slice(0, colonIdx) : line).trim();
        const rhs = colonIdx >= 0 ? line.slice(colonIdx + 1).trim() : "";
        const edgeLabelM = /"((?:\\"|[^"])*)"/.exec(rhs);
        const edgeLabel = edgeLabelM ? `（${cleanText(edgeLabelM[1])}）` : "";
        const chain = lhs.split(/\s*->\s*/).map((s) => s.trim()).filter(Boolean);
        if (chain.length >= 2) {
          edges.push(`- ${chain.map((id) => nodes.get(id) || id).join(" → ")}${edgeLabel}`);
        }
      }
    }
    const parts = [];
    if (items.length) parts.push("節點內容：\n" + items.join("\n"));
    if (edges.length) parts.push("流程連線：\n" + edges.join("\n"));
    return parts.join("\n\n");
  }

  // Private paper photographs never enter a graph, request to an assistant, or
  // saved module. A reference changes only the contents of a measured slot.
  function photoSource(value) {
    return typeof value === "string" && value.length < 12 * 1024 * 1024 &&
      /^data:image\/(png;base64,iVBORw0KGgo|jpeg;base64,\/9j\/)[A-Za-z0-9+/]*={0,2}$/.test(value);
  }
  function photoKey(dsl, id, slot) {
    const re = nodeLineRe(id);
    const module = String(dsl ?? "").split("\n").map(line => re.exec(line)).find(Boolean)?.[4];
    if (!module || !/^(?:[1-9]|[1-5]\d|6[0-4])$/.test(slot)) return null;
    const params = dslGetNodeParams(dsl, id);
    return JSON.stringify([id, module, params.style || "", params.look || "", slot]);
  }
  function photoPlaces(root, dsl) {
    const places = [];
    for (const el of root.querySelectorAll("[data-photo-slot]")) {
      const node = el.closest("[data-node-id]");
      const id = node?.getAttribute("data-node-id");
      const slot = el.getAttribute("data-photo-slot");
      const key = id && photoKey(dsl, id, slot);
      const box = (el.getAttribute("data-photo-box") || "").split(" ").map(Number);
      if (key && box.length === 4 && box.every(Number.isFinite) && box[2] > 0 && box[3] > 0)
        places.push({ el, node, id, slot, key, box });
    }
    return places;
  }
  function photoColumns(slots) {
    // Preserve actual rows on a contact sheet. Stacked frames have
    // overlapping, staggered positions, so give them a compact index.
    const first = slots[0];
    const n = slots.filter(s => Math.abs(s.box[1] - first.box[1]) < 0.1).length;
    if (n > 1 && n <= 8 && slots.length % n === 0 &&
        slots.every((s, i) => Math.abs(s.box[0] - slots[i % n].box[0]) < 0.1 &&
          Math.abs(s.box[1] - slots[i - i % n].box[1]) < 0.1)) return n;
    return Math.min(6, slots.length);
  }
  function bindPhotos(root, dsl, photos) {
    const visible = {};
    if (!photos || !Object.keys(photos).length) return visible;
    for (const {el, node, slot, key, box} of photoPlaces(root, dsl)) {
      if (!photoSource(photos[key])) continue;
      const image = el.ownerDocument.createElementNS("http://www.w3.org/2000/svg", "image");
      for (const [i,k] of ["x","y","width","height"].entries()) image.setAttribute(k, box[i]);
      image.setAttribute("preserveAspectRatio","xMidYMid meet");
      image.setAttribute("href",photos[key]);
      // Keep the coloured boundary (e.g. accepted/rejected) on top, and
      // never crop or stretch a scientific image to match the template.
      for (const d of node.querySelectorAll('[data-photo-detail="'+slot+'"]')) d.setAttribute("display", "none");
      for (const p of el.querySelectorAll("path,rect")) p.setAttribute("fill", "none");
      el.parentNode.insertBefore(image, el);
      visible[key] = photos[key];
    }
    return visible;
  }
  function paperParts(spec) {
    const { paper_photos_v1: photos, ...drawing } = spec;
    return { drawing, photos: Object.fromEntries(Object.entries(photos || {}).filter(([,v]) => photoSource(v))) };
  }
  async function privatePhoto(file) {
    if (!file || file.size > 16 * 1024 * 1024 || !["image/png","image/jpeg"].includes(file.type))
      throw Error("請選擇 16 MB 以內的 PNG 或 JPEG。");
    const bytes = new Uint8Array(await file.slice(0, 8).arrayBuffer());
    const png = bytes[0] === 137 && bytes[1] === 80 && bytes[2] === 78 && bytes[3] === 71;
    if (!png && !(bytes[0] === 255 && bytes[1] === 216 && bytes[2] === 255)) throw Error("影像格式不符。");
    const bitmap = await createImageBitmap(file);
    try {
      if (bitmap.width * bitmap.height > 24000000) throw Error("圖片過大，請先縮小影像。");
      // Strip metadata locally. Do not downsample diagnostic images.
      const c = document.createElement("canvas");
      c.width = bitmap.width; c.height = bitmap.height;
      c.getContext("2d").drawImage(bitmap, 0, 0);
      const src = c.toDataURL("image/png");
      if (!photoSource(src)) throw Error("無損轉存後影像過大，請選擇較小的圖片。");
      return src;
    } finally { bitmap.close(); }
  }

  /**
   * The figure for a paper: its print size in mm, every line holding LaTeX set again with TeX glyphs
   * (KaTeX flattened into SVG by the shared commons/ui/mathsvg.js, as the plotting tool does), so the
   * PDF the server prints has real maths. `macros`: the document's registered macros.
   */
  LF.paperSvg = async function ({ spec, api = "/flow/api", doc = "", macros = {} }) {
    const base = api.replace(/\/api$/, "");
    const r = await fetch(`${api}/svg`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ spec: paperParts(spec).drawing, doc, tex: true }) });
    if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || `${r.status}`);
    const text = await r.text();
    if (!window.LoreMathSvg) await new Promise((ok, no) => { const sc = h("script", { src: `${base}/mathsvg.js` }); sc.onload = ok; sc.onerror = () => no(new Error("讀不到 mathsvg.js")); document.head.append(sc); });
    const MS = window.LoreMathSvg;
    await MS.loadKatex(`${base}/katex/`);
    const dom = new DOMParser().parseFromString(text, "image/svg+xml");
    bindPhotos(dom, spec.dsl, paperParts(spec).photos);
    const lines = [...dom.querySelectorAll("text[data-tex]")];
    const fontOf = (el) => {
      const f = el.getAttribute("data-font") || "";
      return f === "KaTeX_Main" || !f ? "KaTeX_Main, 'Times New Roman', serif" : `'${f}', Carlito, 'Helvetica Neue', Arial, sans-serif`;
    };
    const host = MS.ensureHost();
    const probe = document.createElement("span");
    probe.className = "lp-t";
    probe.innerHTML = lines.map((el) => MS.htmlOf(el.getAttribute("data-tex"), macros)).join(" ");
    host.append(probe);
    try { await document.fonts.ready; } catch {}
    probe.remove();
    for (const el of lines) {
      const m = MS.measure(el.getAttribute("data-tex"), { family: fontOf(el), size: +el.getAttribute("data-size") || 10, weight: el.getAttribute("data-bold") ? 700 : 400, math: "katex", color: el.getAttribute("data-color") || "#000" }, macros);
      const anchor = el.getAttribute("text-anchor") || "start";
      const g = new DOMParser().parseFromString(`<svg xmlns="http://www.w3.org/2000/svg">${m.place(+el.getAttribute("x"), +el.getAttribute("y"), { anchor })}</svg>`, "image/svg+xml").documentElement.firstElementChild;
      if (!g) continue;
      const node = dom.importNode(g, true);
      if (el.getAttribute("transform")) { const w = dom.createElementNS("http://www.w3.org/2000/svg", "g"); w.setAttribute("transform", el.getAttribute("transform")); w.append(node); el.replaceWith(w); } else el.replaceWith(node);
    }
    return new XMLSerializer().serializeToString(dom.documentElement);
  };

  LF.edit = function (opts = {}) {
    return new Promise((resolve) => openEditor(opts, resolve));
  };

  async function openEditor(opts, resolve) {
    const api = opts.api ?? "/flow/api";
    const base = api.replace(/\/api$/, "");
    const frame = opts.frame ?? opts.spec?.frame ?? (opts.target === "paper" ? [496, 300] : [672, 357]);
    const initial = paperParts(opts.spec || { lore_flow: 1, dsl: "", frame });
    const initSpec = clone(initial.drawing);
    // Only a paper can keep the data. History holds immutable references,
    // avoiding hundreds of copies during a drag.
    let photos = opts.target === "paper" ? initial.photos : {};
    initSpec.dsl = initSpec.dsl ?? "";
    initSpec.frame = initSpec.frame ?? frame;

    const S = {
      spec: initSpec,
      hist: [], fut: [], cat: null, info: null,
      leftMode: "quick", // "quick" | "discuss"
      step: null, replies: {}, busy: {}, assist: false,
      draftInfo: null, // { told, provider, passes, settled }
      cmdFeedback: null, // { kind: "ok"|"warn"|"err", text }
      qOpen: false,
      zoom: null, // null = fit, number = explicit scale
      picked: null, // selected edge key
      selectedNode: null, // selected block node id
      selectedGroup: null, // selected panel/region id
      connectMode: false, // 2-click connect mode (shortcut C)
      connectFrom: null, // first node clicked in connect mode
      notationEntries: null, // cached paper notation entries
      modQuery: "", modFilter: "all", modLimit: 60, modAction: "auto",
      modStyles: {}, // chosen style per module kind in drawer
      modsOpen: false,
      timelineIndex: 0,
      rightTab: "style", // "style" | "modules" | "dsl" (or "timeline" | "tl-styles" in timeline mode)
      styleOpen: "layout",
      styleTarget: "",
      figureOpen: "layout",
      layoutsOpen: false,
      emphasis: "", // "" (auto) | "process" (應用流程) | "algorithm" (演算法結構)
      critiqueTags: new Set(),
      critiqueText: "",
    };
    const renderTex = (s) => tex(s, opts.macros ?? {});
    const hasFigure = () => Boolean(S.spec.timeline || (S.spec.dsl ?? "").trim());
    function figureDims(r) {
      const fallbackW = S.spec.page?.width_pt || S.spec.frame?.[0] || 496;
      const fallbackH = S.spec.page?.ratio
        ? (fallbackW * S.spec.page.ratio[1]) / Math.max(1, S.spec.page.ratio[0])
        : (S.spec.frame?.[1] || 300);
      const printPt = r?.print_size ?? (r?.size ? [Math.max(S.spec.frame?.[0] || 0, r.size[0] + 12), r.size[1] + 12] : [fallbackW, fallbackH]);
      const wMm = ptToMm1(printPt[0]);
      const hMm = ptToMm1(printPt[1]);
      const netMm = r?.size ? [ptToMm1(r.size[0]), ptToMm1(r.size[1])] : null;
      return { wMm, hMm, netMm, printPt };
    }
    const disc = () => (S.spec.discussion ??= { source: opts.source ?? "", answers: {} });
    disc();
    if (!S.spec.discussion.source && opts.source) S.spec.discussion.source = opts.source;
    if (!S.spec.discussion.source && (S.spec.dsl ?? "").trim()) {
      S.spec.discussion.source = describeDsl(S.spec.dsl);
    }

    const dlg = h("dialog", { class: "lf-editor", "aria-label": "流程圖" });
    document.body.append(dlg);
    const name = h("span", { class: "lf-name" }, opts.title || "新流程圖");
    const undoB = iconBtn("undo", "復原 ⌘Z", () => undo());
    const redoB = iconBtn("redo", "重做 ⇧⌘Z", () => redo());
    const aiB = h("button", { type: "button", class: "ghost", "aria-label": "助手", "aria-pressed": "false" }, ic("spark"), h("span", { class: "lf-lbl" }, "助手"));
    const FLOW_TASKS = ["sc-flow-graph", "flow-discuss", "flow-assist", "flow-command"];
    const modelChip = opts.localOnly ? h("span", { class: "lf-note" }, "僅限本機模型") : typeof window.LoreShell?.modelMenu === "function"
      ? window.LoreShell.modelMenu({
          task: "sc-flow-graph",
          label: "流程圖模型",
          value: () => {
            const ov = window.LoreShell.engines?.data?.overrides?.["sc-flow-graph"] ?? "";
            return ov && ov.includes(":") ? ov : "";
          },
          google: () => true,
          kinds: () => ["claude", "agy", "local"],
          onChange: async (ref) => {
            const next = ref || "auto";
            const overrides = {};
            for (const t of FLOW_TASKS) overrides[t] = next;
            await window.LoreShell.engines.put({ overrides });
          },
        })
      : null;
    if (modelChip && !opts.localOnly) window.LoreShell.engines?.get?.(true);
    const svgB = iconBtn("download", "下載 SVG", () => downloadSvg());
    const cancelB = h("button", { type: "button", class: "ghost" }, "取消");
    const doneB = h("button", { type: "button", class: "primary small" }, opts.target === "slide" ? "插入投影片" : opts.target === "paper" ? "存入論文" : "完成");
    const top = h("header", { class: "top lf-top" }, h("span", { class: "lf-brand" }, ic("graph"), "流程圖"), name, h("span", { class: "lf-sep" }), undoB, redoB, aiB, modelChip, h("span", { class: "lf-grow" }), svgB, cancelB, opts.save ? doneB : null);

    const left = h("aside", { class: "lf-left", "aria-label": "起草與步驟" });
    const stageWrap = h("div", { class: "lf-stage-wrap" });
    const drawBar = h("div", { class: "lf-drawbar", role: "toolbar", "aria-label": "畫布建立工具列" });
    const layoutWarning = h("div", { class: "lf-layout-warning", role: "alert", hidden: true });
    const connBanner = h("div", { class: "lf-conn-banner", hidden: true });
    const stage = h("main", { class: "lf-stage" });
    const sheet = h("div", { class: "lf-sheet" });
    stage.append(sheet);
    const nodeBar = h("div", { class: "lf-nodebar", hidden: true });
    nodeBar.addEventListener("pointerdown", (e) => e.stopPropagation());
    nodeBar.addEventListener("mousedown", (e) => e.stopPropagation());
    nodeBar.addEventListener("click", (e) => e.stopPropagation());
    const zoomBar = h("div", { class: "lf-zoombar", role: "toolbar", "aria-label": "縮放" });
    stageWrap.append(drawBar, layoutWarning, connBanner, nodeBar, stage, zoomBar);

    // ⌘K one-sentence command bar
    const cmdInput = h("input", {
      type: "text",
      placeholder: "一句話調整版面：例如「把 loss 貼在 encoder 下方」「把 A 和 B 對齊同一列」",
      "aria-label": "一句話調整版面 ⌘K",
    });
    const cmdBtn = h("button", { type: "button", class: "btn small lf-cmd-btn" }, "套用");
    const syncCmdBtnHighlight = () => {
      cmdBtn.classList.toggle("has-text", Boolean(cmdInput.value.trim()) && !cmdBtn.disabled);
    };
    cmdInput.addEventListener("input", syncCmdBtnHighlight);
    const cmdFb = h("div", { class: "lf-cmdfb", hidden: true });
    const cmdWrap = h("div", { class: "lf-cmdwrap" },
      cmdFb,
      h("div", { class: "lf-cmdrow" },
        h("div", { class: "lf-cmdbox" }, ic("spark"), cmdInput, h("kbd", {}, "⌘K")),
        cmdBtn,
      ),
    );

    // Expandable quality & warnings panel + status bar
    let basePillEl = null;
    const qPanel = h("div", { class: "lf-qpanel", hidden: true });
    const info = h("span", { class: "lf-info" });
    const ptBadge = h("span", { class: "lf-badge", hidden: true });
    const qBadge = h("button", { type: "button", class: "lf-badge", hidden: true, "aria-expanded": "false" });
    qBadge.onclick = () => { S.qOpen = !S.qOpen; renderQualityBar(); };
    const hint = h("span", { class: "lf-hint" });
    const status = h("footer", { class: "statusbar lf-status" }, info, ptBadge, qBadge, hint, h("span", { class: "grow" }));

    const tabSlot = h("div", { class: "lf-rtab-slot" });
    const rpanel = h("div", { class: "lf-rpanel" });
    const assist = h("div", { class: "lf-assist", role: "region", "aria-label": "助手", hidden: true });
    const right = h("aside", { class: "lf-right", "aria-label": "版面與顏色" }, tabSlot, rpanel, assist);
    const body = h("div", { class: "lf-body" }, left, h("div", { class: "lf-mid" }, stageWrap, cmdWrap, qPanel, status), right);
    dlg.append(top, body);
    dlg.showModal();
    const focusApi = window.LoreShell?.focus;
    const prevFocus = typeof focusApi?.get === "function" ? focusApi.get() : null;
    if (focusApi) {
      const baseFocus = prevFocus && typeof prevFocus === "object" ? prevFocus : {};
      focusApi({
        ...baseFocus,
        area: () => ({ clear: stageWrap, room: right }),
      });
      focusApi.now?.();
    }
    if (typeof window.paintIcons === "function") window.paintIcons(dlg);
    katex(base).then(() => { if (S.cat) buildLeft(); });

    // ── zoom toolbar & pan/wheel ──
    const zOutB = h("button", { type: "button", title: "縮小" }, "−");
    const zFitB = h("button", { type: "button", title: "適合視窗", "aria-pressed": "true" }, "適合");
    const z100B = h("button", { type: "button", title: "100%", "aria-pressed": "false" }, "100%");
    const zInB = h("button", { type: "button", title: "放大" }, "+");
    const zPct = h("span", { class: "lf-zpct" }, "100%");
    zoomBar.append(zOutB, zFitB, z100B, zInB, zPct);

    function currentScale() {
      const svg = sheet.firstElementChild;
      if (!svg || svg.tagName.toLowerCase() !== "svg") return 1;
      const vb = svg.viewBox?.baseVal;
      if (!vb || !(vb.width > 0 && vb.height > 0)) return 1;
      // Reserve the same space for the two-line selection bar whether or
      // not an object is selected, so a click never moves a drag target.
      const pad = getComputedStyle(sheet);
      const room = stage.clientHeight - parseFloat(pad.paddingTop) - parseFloat(pad.paddingBottom);
      const fit = Math.max(0.15, Math.min((stage.clientWidth - 72) / vb.width, room / vb.height, 3));
      return S.zoom == null ? fit : S.zoom;
    }
    function setZoom(z) {
      S.zoom = z == null ? null : Math.max(0.2, Math.min(4.5, z));
      fitSvg();
    }
    zOutB.onclick = () => setZoom(currentScale() / 1.2);
    zInB.onclick = () => setZoom(currentScale() * 1.2);
    zFitB.onclick = () => setZoom(null);
    z100B.onclick = () => setZoom(1);

    stage.addEventListener("wheel", (e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) {
        e.preventDefault();
        const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
        setZoom(currentScale() * factor);
      }
    }, { passive: false });

    // Prevent accidental full-canvas text selection on mousedown
    const clearSelection = () => { try { window.getSelection?.()?.removeAllRanges(); } catch {} };
    stage.addEventListener("mousedown", (e) => {
      if (e.target.closest?.("input, textarea, select, button, [contenteditable]")) return;
      if (document.activeElement?.matches?.("input, textarea, select, [contenteditable]")) {
        document.activeElement.blur();
      }
      e.preventDefault();
      clearSelection();
    });

    // Pan by middle-click, Space+drag, or dragging empty stage area
    let spaceHeld = false;
    stage.addEventListener("pointerdown", (e) => {
      const onBg = e.target === stage || e.target === sheet;
      if (!(e.button === 1 || (e.button === 0 && (spaceHeld || onBg)))) return;
      e.preventDefault();
      clearSelection();
      stage.classList.add("lf-panning");
      const sx = e.clientX, sy = e.clientY, sl = stage.scrollLeft, st = stage.scrollTop;
      const move = (m) => { stage.scrollLeft = sl - (m.clientX - sx); stage.scrollTop = st - (m.clientY - sy); };
      const up = () => {
        stage.classList.remove("lf-panning");
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
    });

    // ResizeObserver: client-side rescale ONLY (zero /flow/api/preview roundtrip!)
    const stageRO = new ResizeObserver(() => {
      // The create toolbar wraps on small laptops. Follow the actual canvas
      // inset rather than overlapping its second row with the selection bar.
      stageWrap.style.setProperty("--lf-stage-inset", stage.offsetTop + "px");
      fitSvg();
    });
    stageRO.observe(stage);
    const activeObservers = [];
    function clearObservers() { while (activeObservers.length) activeObservers.pop().disconnect(); }

    let chartPopEl = null;
    let stylePopEl = null;
    let iconPopEl = null;
    let notPopEl = null;
    let modCreateBgEl = null;
    let ctxMenuCleanup = null;
    function wirePopoverGuard(el, onEscape) {
      el.addEventListener("pointerdown", (e) => e.stopPropagation());
      el.addEventListener("mousedown", (e) => e.stopPropagation());
      el.addEventListener("click", (e) => e.stopPropagation());
      el.addEventListener("keydown", (e) => {
        if (e.key === "Escape" && !e.isComposing && e.keyCode !== 229) {
          e.preventDefault();
          e.stopPropagation();
          onEscape?.();
        } else {
          e.stopPropagation();
        }
      });
    }
    function closeChartPopover() {
      if (!chartPopEl) return;
      chartPopEl.remove();
      chartPopEl = null;
    }
    function closeStylePopover() {
      if (!stylePopEl) return;
      stylePopEl.remove();
      stylePopEl = null;
      updateNodeBar();
    }
    function closeIconPopover() {
      if (!iconPopEl) return;
      iconPopEl.remove();
      iconPopEl = null;
      renderDrawBar();
    }
    function closeNotationPopover() {
      if (!notPopEl) return;
      notPopEl.remove();
      notPopEl = null;
      renderDrawBar();
    }
    function closeModuleCreator() {
      if (!modCreateBgEl) return;
      modCreateBgEl.remove();
      modCreateBgEl = null;
    }
    function closeAllPopovers(except = "") {
      if (except !== "chart") closeChartPopover();
      if (except !== "style") closeStylePopover();
      if (except !== "icon") closeIconPopover();
      if (except !== "notation") closeNotationPopover();
    }
    function closeCtxMenu() {
      if (!ctxMenuCleanup) return;
      ctxMenuCleanup();
      ctxMenuCleanup = null;
    }

    let closed = false;
    const close = (val) => {
      if (closed) return;
      closed = true;
      closeAllPopovers();
      closeModuleCreator();
      closeCtxMenu();
      stageRO.disconnect();
      clearObservers();
      dlg.close();
      dlg.remove();
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("keyup", onKeyUp, true);
      if (focusApi) {
        focusApi(prevFocus);
        focusApi.now?.();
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
    doneB.onclick = async () => {
      if (!hasFigure()) { toast("還沒有圖", { err: true }); return; }
      if (S.info?.error) { toast(S.info.error, { err: true }); return; }
      doneB.disabled = true;
      try {
        const submitted = photos;
        let checkedSvg = "";
        const spec = clone(S.spec);
        if (!spec.timeline) {
          const checked = await post(api, "/preview", { spec, doc: opts.doc ?? "", width: 1200 });
          if (checked.error) throw Error(checked.error);
          checkedSvg = checked.svg;
          if (checked.contracts?.issues?.length) throw Error(checked.contracts.issues.join("；"));
          if (JSON.stringify(S.spec) !== JSON.stringify(spec) || submitted !== photos) throw Error("圖已改變，請再儲存一次");
        }
        if (!spec.timeline && Object.keys(photos).length) {
          const visible = Object.fromEntries(photoPlaces(new DOMParser().parseFromString(checkedSvg, "image/svg+xml"), spec.dsl)
            .filter(p => photos[p.key]).map(p => [p.key, photos[p.key]]));
          if (Object.keys(visible).length) spec.paper_photos_v1 = visible;
        }
        const ok = await opts.save({ spec });
        if (ok === true) close({ spec });
        else if (ok) toast(ok, { err: true });
      } catch (e) {
        toast(e.message, { err: true });
      } finally {
        doneB.disabled = false;
      }
    };
    const onKey = (e) => {
      if (dlg.querySelector(".lf-photo-panel[open]")) return;
      if (!dlg.open) return;
      if (e.isComposing || e.keyCode === 229) return;
      const inField = e.target.matches?.("input, textarea, select, [contenteditable]");
      if (e.code === "Space" && !inField) spaceHeld = true;
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        cmdInput.focus();
        cmdInput.select();
        return;
      }
      if (e.key === "Escape") {
        if (document.activeElement === cmdInput) {
          e.preventDefault();
          e.stopPropagation();
          cmdInput.blur();
          return;
        }
        if (ctxMenuCleanup) {
          e.preventDefault();
          e.stopPropagation();
          closeCtxMenu();
          return;
        }
        if (iconPopEl) {
          e.preventDefault();
          e.stopPropagation();
          closeIconPopover();
          return;
        }
        if (modCreateBgEl) {
          e.preventDefault();
          e.stopPropagation();
          closeModuleCreator();
          return;
        }
        if (chartPopEl || stylePopEl || notPopEl) {
          e.preventDefault();
          e.stopPropagation();
          closeAllPopovers();
          return;
        }
        const ink = rpanel.querySelector(".lf-ink[open]");
        if (ink && S.rightTab === "style" && !S.assist) {
          e.preventDefault();
          e.stopPropagation();
          ink.open = false;
          ink.querySelector("summary").focus();
          return;
        }
        if (S.connectMode) {
          e.preventDefault();
          e.stopPropagation();
          setConnectMode(false);
          return;
        }
        if (!inField && (S.picked || S.selectedNode || S.selectedGroup)) {
          e.preventDefault();
          e.stopPropagation();
          S.picked = null;
          S.selectedNode = null;
          S.selectedGroup = null;
          renderHands();
          updateNodeBar();
          refreshModDrawerHint();
          return;
        }
      }
      if (!inField) {
        const mod = e.metaKey || e.ctrlKey;
        const low = e.key.toLowerCase();
        if (!mod && !e.altKey && low === "c" && !S.spec.timeline && hasFigure()) {
          e.preventDefault();
          setConnectMode(!S.connectMode);
          return;
        }
        if (mod && low === "z") { e.preventDefault(); e.shiftKey ? redo() : undo(); return; }
        if (mod && low === "y") { e.preventDefault(); redo(); return; }
        if (mod && low === "d" && S.selectedNode && !S.spec.timeline) {
          e.preventDefault();
          duplicateNode(S.selectedNode);
          return;
        }
        if ((e.key === "Delete" || e.key === "Backspace") && !S.spec.timeline) {
          if (S.picked) { e.preventDefault(); deleteEdge(S.picked); return; }
          if (S.selectedNode) { e.preventDefault(); deleteNode(S.selectedNode); return; }
        }
        if (!mod && S.selectedNode && !S.spec.timeline && ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(e.key)) {
          e.preventDefault();
          const step = e.altKey ? 2 : 8;
          const dx = e.key === "ArrowLeft" ? -step : e.key === "ArrowRight" ? step : 0;
          const dy = e.key === "ArrowUp" ? -step : e.key === "ArrowDown" ? step : 0;
          const nid = S.selectedNode;
          change((sp) => {
            const was = sp.place?.[nid] ?? [0, 0];
            sp.place = { ...(sp.place ?? {}), [nid]: [Math.round((was[0] + dx) * 10) / 10, Math.round((was[1] + dy) * 10) / 10] };
          }, `nudge-${nid}`);
          return;
        }
      }
      if ((e.metaKey || e.ctrlKey) && e.key === "Enter" && opts.save && document.activeElement !== cmdInput) { e.preventDefault(); doneB.click(); }
    };
    const onKeyUp = (e) => { if (e.code === "Space") spaceHeld = false; };
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("keyup", onKeyUp, true);

    function setAssist(on) {
      S.assist = Boolean(on);
      aiB.setAttribute("aria-pressed", String(S.assist));
      rpanel.hidden = S.assist;
      assist.hidden = !S.assist;
      if (S.assist && !assist.childElementCount) buildAssist();
      buildRight();
      if (S.assist) assist.querySelector("textarea")?.focus();
    }
    aiB.onclick = () => setAssist(!S.assist);

    try { S.cat = await (await fetch(`${api}/catalogue`)).json(); }
    catch (e) { toast("讀不到流程圖設定：" + e.message, { err: true }); S.cat = { steps: [], layouts: [], themes: [], modules: [], timelines: [], palette: [], lines: [] }; }
    aiB.disabled = !S.cat.llm;

    async function loadNotation(force = false) {
      if (S.notationEntries && !force) return S.notationEntries;
      try {
        const r = await post(api, "/notation", { doc: opts.doc ?? "" });
        S.notationEntries = r.entries ?? [];
      } catch {
        S.notationEntries = S.notationEntries ?? [];
      }
      return S.notationEntries;
    }
    if (opts.doc) loadNotation();

    async function reloadCatalogue() {
      try {
        S.cat = await (await fetch(`${api}/catalogue`)).json();
        buildRight();
        updateNodeBar();
      } catch {}
    }

    const STEPS = [...(S.cat.steps ?? []).map((s) => ({
      ...s,
      title: s.id === "blocks" ? "幾個區塊" : String(s.title ?? "").replace(/\bblock\b/gi, "區塊"),
    })), { id: "list", title: "線性列表" }];
    const begun = Object.keys(S.spec.discussion?.answers ?? {}).length > 0;
    S.leftMode = (!hasFigure() && begun) ? "discuss" : "quick";
    S.step = hasFigure() ? null : begun ? (STEPS.find((s) => !answered(s.id))?.id ?? "list") : "start";

    // ── history ──
    let typing = null;
    function pushHistory(before, coalesce) {
      if (!(coalesce && typing === coalesce)) {
        S.hist.push({ spec: before, photos });
        if (S.hist.length > 200) S.hist.shift();
      }
      typing = coalesce ?? null;
      S.fut = [];
      undoB.disabled = !S.hist.length;
      redoB.disabled = !S.fut.length;
    }
    function change(fn, coalesce) {
      const before = JSON.stringify(S.spec);
      fn(S.spec);
      S.spec.dsl = S.spec.dsl ?? "";
      if (JSON.stringify(S.spec) === before) return;
      pushHistory(before, coalesce);
      refresh(!coalesce);
    }
    function undo() {
      if (!S.hist.length) return;
      S.fut.push({ spec: JSON.stringify(S.spec), photos });
      const entry = S.hist.pop();
      S.spec = JSON.parse(entry.spec);
      photos = entry.photos;
      S.spec.dsl = S.spec.dsl ?? "";
      typing = null;
      S.picked = null;
      S.selectedNode = null;
      S.selectedGroup = null;
      closeAllPopovers();
      refresh(true);
    }
    function redo() {
      if (!S.fut.length) return;
      S.hist.push({ spec: JSON.stringify(S.spec), photos });
      const entry = S.fut.pop();
      S.spec = JSON.parse(entry.spec);
      photos = entry.photos;
      S.spec.dsl = S.spec.dsl ?? "";
      typing = null;
      S.picked = null;
      S.selectedNode = null;
      S.selectedGroup = null;
      closeAllPopovers();
      refresh(true);
    }

    // ── ⌘K command bar execution ──
    function renderCmdFeedback() {
      cmdFb.innerHTML = "";
      if (!S.cmdFeedback) { cmdFb.hidden = true; return; }
      cmdFb.hidden = false;
      cmdFb.className = `lf-cmdfb ${S.cmdFeedback.kind || ""}`;
      const closeX = h("button", { type: "button", class: "lf-x", "aria-label": "關閉訊息" }, "×");
      closeX.onclick = () => { S.cmdFeedback = null; renderCmdFeedback(); };
      cmdFb.append(h("div", { class: "lf-cmdfb-body" }, S.cmdFeedback.text), closeX);
    }
    function syncCmdBar() {
      const disabled = !S.cat?.llm || !S.spec.dsl?.trim() || Boolean(S.spec.timeline) || Boolean(S.busy.cmd);
      cmdInput.disabled = !S.cat?.llm || Boolean(S.busy.cmd);
      cmdBtn.disabled = disabled;
      cmdBtn.textContent = S.busy.cmd ? "套用中…" : "套用";
      syncCmdBtnHighlight();
      if (S.spec.timeline) cmdInput.placeholder = "時間軸模式請使用右側時間軸面板編輯";
      else if (!S.cat?.llm) cmdInput.placeholder = "尚未連接模型（無法使用一句話調整）";
      else cmdInput.placeholder = "一句話調整版面：例如「把 loss 貼在 encoder 下方」「把 A 和 B 對齊同一列」";
    }
    async function runCommand() {
      const instruction = cmdInput.value.trim();
      if (!instruction) return;
      if (!S.cat?.llm) { toast("尚未連接模型", { err: true }); return; }
      if (S.spec.timeline) { toast("時間軸模式請在右側面板編輯", { err: true }); return; }
      if (!S.spec.dsl?.trim()) { toast("請先建立初稿再調整", { err: true }); return; }
      S.busy.cmd = true;
      S.cmdFeedback = null;
      renderCmdFeedback();
      syncCmdBar();
      try {
        const r = await post(api, "/command", { spec: S.spec, instruction, doc: opts.doc ?? "", width: 1200 });
        const applied = r.applied ?? [];
        const cannot = r.cannot ?? [];
        const unclear = (r.unclear ?? "").trim();
        const lines = [];
        if (applied.length) lines.push(`已套用：${applied.join("；")}`);
        for (const c of cannot) {
          lines.push(c.who?.length ? `無法套用：${c.why}（相關：${c.who.join("、")}）` : `無法套用：${c.why}`);
        }
        if (unclear) lines.push(`待釐清：${unclear}`);
        if (!lines.length && r.note) lines.push(r.note);
        if (!lines.length) lines.push("沒有變更。");

        const kind = cannot.length || unclear ? (applied.length ? "warn" : "warn") : "ok";
        S.cmdFeedback = { kind, text: lines.join("\n") };
        renderCmdFeedback();

        if (r.spec && (applied.length > 0 || r.spec.dsl !== S.spec.dsl)) {
          const before = JSON.stringify(S.spec);
          const keepDisc = S.spec.discussion;
          S.spec = clone(r.spec);
          S.spec.dsl = S.spec.dsl ?? "";
          S.spec.discussion = keepDisc;
          S.spec.frame = S.spec.frame ?? frame;
          pushHistory(before);
          cmdInput.value = "";
          applyPreview(normalizePreview(r));
          buildLeft();
        }
      } catch (e) {
        S.cmdFeedback = { kind: "err", text: e.message };
        renderCmdFeedback();
      }
      S.busy.cmd = false;
      syncCmdBar();
    }
    cmdBtn.onclick = runCommand;
    onEnter(cmdInput, () => runCommand());

    // ── preview & quality ──
    let tok = 0, timer = null, layTok = 0;
    function normalizePreview(r) {
      if (!r) return null;
      if (r.info && typeof r.info === "object") {
        return {
          ...r.info,
          svg: r.svg,
          warnings: r.warnings ?? [],
          quality: r.quality ?? null,
          error: r.error ?? null,
          notation_findings: r.notation_findings ?? r.info.notation_findings ?? [],
        };
      }
      return r;
    }
    function refresh(rebuild = true) {
      undoB.disabled = !S.hist.length;
      redoB.disabled = !S.fut.length;
      syncCmdBar();
      if (rebuild) buildLeft();
      clearTimeout(timer);
      timer = setTimeout(draw, 120);
    }

    function computeMinTextPt(r, svg) {
      if (typeof r?.quality?.min_text_pt === "number" && Number.isFinite(r.quality.min_text_pt)) {
        return r.quality.min_text_pt;
      }
      if (!svg || !(S.spec.frame?.[0] > 0)) return null;
      const vb = svg.viewBox?.baseVal;
      if (!vb || !(vb.width > 0)) return null;
      let minFs = Infinity;
      for (const t of svg.querySelectorAll("text[font-size]")) {
        const fs = parseFloat(t.getAttribute("font-size"));
        if (fs > 0 && fs < minFs) minFs = fs;
      }
      if (!Number.isFinite(minFs)) return null;
      return minFs * (S.spec.frame[0] / vb.width);
    }

    function ptGrade(pt) {
      if (pt >= 7) return "ok";
      if (pt >= 5.5) return "warn";
      return "err";
    }

    function measuredBars(values, labels = []) {
      if (!Array.isArray(values) || !values.length || values.length > 12) return null;
      if (labels.length && labels.length !== values.length) return null;
      const numbers = values.map(v => typeof v === "number" || (typeof v === "string" && v.trim()) ? Number(v) : NaN);
      return numbers.every(n => Number.isFinite(n) && n >= 0) ? numbers : null;
    }

    function notationGrade(f) {
      if (f.severity === "info") return "info";
      return f.severity === "error" || f.severity === "err" ? "err" : "warn";
    }

    // A suggestion can outlive the label that produced it. Never guess which
    // of the remaining formulae it referred to, or replace a partial token.
    function bindRegistered(label, latex, id) {
      if (!latex || !id) return label;
      for (const match of label.matchAll(/(?<![\\$])\$([^$\n]+)\$(?!\$)/g)) {
        if (match[1] !== latex) continue;
        const rest = label.slice(match.index + match[0].length);
        if (/^[A-Za-z0-9_.:-]/.test(rest)) return label;
        return label.slice(0, match.index) + "@" + id + rest;
      }
      return label;
    }

    function reviewSummary(review, changed) {
      if (!review) return "";
      if (changed) return "圖稿已修改，上次核對僅適用於初稿";
      const n = review.issues?.length ?? 0;
      if (n) return "本機核對有 " + n + " 項待確認";
      return review.incomplete ? "本機核對的證據不足" : "本機核對未提出疑點";
    }

    function collectQualityItems(r, pt) {
      const items = [];
      const seen = new Set();
      const push = (kind, tag, text) => {
        const t = String(text ?? "").trim();
        if (!t || seen.has(t)) return;
        seen.add(t);
        items.push({ kind, tag, text: t });
      };
      if (r?.error) push("err", "錯誤", r.error);
      for (const p of r?.problems ?? []) push("err", "問題", p);
      for (const c of r?.cannot ?? []) push("warn", "樣式限制", c);
      for (const w of r?.warnings ?? []) push("warn", "警告", w);
      for (const f of r?.quality?.findings ?? []) push("warn", "排版", f);
      if (pt != null && ptGrade(pt) !== "ok") {
        push(ptGrade(pt), "印刷", `最小字級 ${pt.toFixed(1)} pt。建議放寬圖面或縮短標籤，畫布縮放不影響印刷。`);
      }
      // Keep one entry point to the existing symbol checker, even for a
      // figure with many references. Informational suggestions stay neutral.
      const findings = r?.notation_findings ?? [];
      if (findings.length) {
        const grades = findings.map(notationGrade);
        const kind = grades.includes("err") ? "err" : grades.includes("warn") ? "warn" : "info";
        const issues = grades.filter(g => g !== "info").length;
        items.push({ kind, tag: "符號", notation: true,
          text: issues ? "有 " + issues + " 項需核對論文變數或標記。" : "有 " + findings.length + " 項可登錄至論文變數表。" });
      }
      const barSeries = new Map();
      for (const n of r?.nodes ?? []) {
        if (n.module !== "chart" || String(n.params?.chart).toLowerCase() !== "bars") continue;
        const values = measuredBars(n.params.values, n.params.labels);
        if (!values) {
          items.push({ kind: "err", tag: "數據", node: n.id, text: `「${n.label || n.id}」請填入 1–12 筆非負數值，逐筆對應標籤。` });
          continue;
        }
        const key = JSON.stringify(values);
        if (barSeries.has(key)) {
          items.push({ kind: "warn", tag: "核對", node: n.id, text: `「${n.label || n.id}」與「${barSeries.get(key)}」數值完全相同，請核對來源。` });
        } else barSeries.set(key, n.label || n.id);
      }
      if (!r?.error && !r?.timeline) {
        const crossings = r?.quality?.crossings;
        if (Number.isInteger(crossings) && crossings > 0)
          push("warn", "動線", "連線有 " + crossings + " 處交叉，請確認分支容易追蹤。");
        const targets = new Set(r?.quality?.returns ?? []);
        for (const n of r?.nodes ?? []) {
          if (!targets.has(n.id)) continue;
          const label = (n.label || n.id).replace(/\\+/g, " ");
          items.push({kind:"warn", tag:"動線", node:n.id, text:"往「" + label + "」的連線折返，請確認閱讀順序。"});
        }
      }
      // A clean route says nothing about a block omitted from the graph.
      // Exclude standalone illustrations, legend panels and implicit brace links.
      if (!r?.error && !r?.timeline && Array.isArray(r?.story?.findings)) {
        const nodes = new Map((r.nodes ?? []).map(n => [n.id, n]));
        const advice = new Map([
          ["isolated", "未連到流程，請確認用途或改列為註解。"],
          ["separate", "屬於另一條流程，請確認是否獨立比較。"],
          ["direction", "角色與箭頭方向不符，請核對輸入與輸出。"],
          ["precedence", "排在主輸入之前，請確認讀者應先看到哪個來源。"],
        ]);
        for (const { node, code } of r.story.findings) {
          const n = nodes.get(node);
          if (!n || !advice.has(code)) continue;
          const label = (n.label || n.id).replace(/\\+/g, " ");
          items.push({ kind: "warn", tag: "敘事", node, text: "「" + label + "」" + advice.get(code) });
        }
      } else if (!r?.error && !r?.timeline && r?.geom?.edges?.length) {
        const joined = new Set(r.geom.edges.flatMap(e => [e.from, e.to]));
        const nodes = r.nodes ?? [];
        for (const n of nodes) {
          if (n.module !== "brace") continue;
          joined.add(n.id);
          for (const id of [n.params?.toward, n.params?.gathers].flat()) {
            if (typeof id === "string") joined.add(id);
          }
        }
        const panels = new Set(nodes.filter(n => joined.has(n.id)).map(n => n.panel));
        for (const n of nodes) {
          if (!panels.has(n.panel) || joined.has(n.id)) continue;
          if (!/^(box|trapezoid-network|feature-stack|frame-stack|mask|image|network|decision)$/.test(n.module)) continue;
          const label = (n.label || n.id).replace(/\\+/g, " ");
          items.push({ kind: "warn", tag: "連線", node: n.id, text: `「${label}」沒有連線。若為獨立示意，可保留。` });
        }
      }
      return items;
    }

    function locateNode(id) {
      if (!S.info?.nodes?.some(n => n.id === id)) return;
      S.qOpen = false;
      closeAllPopovers();
      S.selectedNode = id;
      S.picked = S.selectedGroup = null;
      renderQualityBar();
      renderHands();
      updateNodeBar();
      refreshModDrawerHint();
    }

    function renderQualityBar() {
      const r = S.info;
      const svg = sheet.firstElementChild;
      const pt = r && !r.error ? computeMinTextPt(r, svg) : null;
      if (pt != null) {
        const g = ptGrade(pt);
        ptBadge.hidden = false;
        ptBadge.className = `lf-badge ${g}`;
        ptBadge.textContent = `最小印刷字級 ${pt.toFixed(1)} pt`;
        ptBadge.title = g === "ok" ? "印刷字級清晰（≥ 7 pt）" : g === "warn" ? "印刷字級偏小（5.5–7 pt），建議加大寬度或精簡文字" : "印刷字級過小（< 5.5 pt），印刷會難以辨識";
      } else {
        ptBadge.hidden = true;
      }

      const items = collectQualityItems(r, pt);
      const syncBasePill = () => {
        if (!basePillEl || !basePillEl.isConnected) return;
        const cnt = items.filter((it) => it.kind !== "info").length;
        basePillEl.setAttribute("aria-expanded", String(S.qOpen));
        basePillEl.textContent = `已帶入現版 · ${cnt} 提示 ${S.qOpen ? "▴" : "▾"}`;
      };
      if (!r) {
        qBadge.hidden = true;
        qPanel.hidden = true;
        return;
      }
      qBadge.hidden = false;
      const hasErr = items.some((x) => x.kind === "err");
      const onlyInfo = items.every(x => x.kind === "info");
      if (!items.length) {
        qBadge.className = "lf-badge ok";
        qBadge.textContent = "品質通過";
        qBadge.title = "";
        qBadge.setAttribute("aria-expanded", "false");
        S.qOpen = false;
        qPanel.hidden = true;
        return;
      }
      qBadge.className = `lf-badge ${hasErr ? "err" : onlyInfo ? "info" : "warn"}${S.qOpen ? " open" : ""}`;
      qBadge.textContent = `${hasErr ? "✕" : onlyInfo ? "ⓘ" : "⚠"} ${items.length} 個提示 ${S.qOpen ? "▴" : "▾"}`;
      qBadge.title = "點擊展開或收合品質提示";
      qBadge.setAttribute("aria-expanded", String(S.qOpen));
      syncBasePill();
      qPanel.hidden = !S.qOpen;
      if (S.qOpen) {
        qPanel.innerHTML = "";
        const closeB = h("button", { type: "button", class: "ghost", style: "margin-left:auto;height:24px;padding:0 8px;font-size:12px" }, "收合");
        closeB.onclick = () => { S.qOpen = false; renderQualityBar(); };
        qPanel.append(
          h("div", { class: "lf-qpanel-head" }, `品質與警告（${items.length}）`, closeB),
          h("ul", { class: "lf-qlist" }, ...items.map((it) => h("li", { class: `lf-qitem ${it.kind}` }, h("span", { class: "lf-qtag" }, it.tag), h("span", {}, it.text),
            it.notation ? h("button", {
              type: "button", class: "lf-nid lf-nid-btn",
              onclick: () => {
                S.qOpen = false;
                renderQualityBar();
                openNotationPopover(null, "check");
              },
            }, "一致性檢查") : it.node ? h("button", {
              type: "button", class: "lf-nid lf-nid-btn",
              title: "在畫布選取 " + it.node,
              onclick: () => locateNode(it.node),
            }, "定位") : null))),
        );
      }
    }

    function fitSvg() {
      const svg = sheet.firstElementChild;
      if (!svg || svg.tagName.toLowerCase() !== "svg") return;
      const vb = svg.viewBox?.baseVal;
      if (!vb || !(vb.width > 0 && vb.height > 0)) return;
      const z = currentScale();
      svg.style.width = `${Math.max(80, vb.width * z)}px`;
      svg.style.height = `${Math.max(40, vb.height * z)}px`;
      svg.removeAttribute("width");
      svg.removeAttribute("height");
      zFitB.setAttribute("aria-pressed", String(S.zoom == null));
      z100B.setAttribute("aria-pressed", String(S.zoom === 1));
      zPct.textContent = `${Math.round(z * 100)}%`;
      if (S.info?.geom) renderHands();
    }

    let pendingFocusNodeId = null;
    let pendingOpenChartNodeId = null;

    // Leave the fallback visible for editing. Only the explicit detach action
    // removes the measured layout, so undo retains positions, routes and photos.
    function showLayoutWarning(r) {
      const invalid = S.spec.composition_v1 != null && !S.spec.timeline && r?.error;
      const message = r?.contracts?.composition_issue || (invalid && "無法預覽此版型，請檢查原始碼。");
      layoutWarning.hidden = !message;
      layoutWarning.replaceChildren();
      if (!message) return;
      layoutWarning.append(h("span", {}, message));
      if (S.hist.length) {
        layoutWarning.append(h("button", { type: "button", class: "btn small", onclick: undo }, "復原修改"));
      }
      layoutWarning.append(h("button", { type: "button", class: "btn small",
        title: "解除版型，保留物件、連線與手動調整。可復原。",
        onclick: () => change(sp => { delete sp.composition_v1; }) }, "改用自由編排"));
    }

    function applyPreview(r) {
      S.info = r;
      showLayoutWarning(r);
      // Clear selectedNode / picked / selectedGroup if no longer present in new geometry
      if (S.selectedNode && !(r?.nodes ?? []).some((n) => n.id === S.selectedNode)) {
        S.selectedNode = null;
        closeChartPopover();
        closeStylePopover();
      }
      if (S.picked && !(r?.geom?.edges ?? []).some((e) => e.key === S.picked)) {
        S.picked = null;
        closeStylePopover();
      }
      if (S.selectedGroup && !(r?.geom?.groups ?? []).some((g) => g.id === S.selectedGroup)) {
        S.selectedGroup = null;
        closeStylePopover();
      }

      if (r?.svg) {
        sheet.innerHTML = r.svg;
        bindPhotos(sheet,S.spec.dsl,photos);
        fitSvg();
        const dims = figureDims(r);
        const dimText = `${dims.wMm} × ${dims.hMm} mm`;
        info.title = dims.netMm
          ? `最終輸出印刷尺寸 ${dimText}（淨內容尺寸 ${dims.netMm[0]} × ${dims.netMm[1]} mm）`
          : `最終輸出印刷尺寸 ${dimText}`;
        if (r.timeline) {
          info.textContent = `${dimText} · ${timelineRows(S.spec.timeline).reduce((n, row) => n + (row?.points?.length ?? 0), 0)} 個點 · ${r.style ?? ""}`;
          hint.textContent = "在右側編輯時間點或切換時間軸樣式";
        } else {
          info.textContent = `${dimText} · ${(r.blocks ?? []).length} 個區塊`;
        }
      }
      renderDrawBar();
      renderQualityBar();
      updateNodeBar();
      buildRight();
      buildList();
      syncCmdBar();

      if (pendingFocusNodeId && S.selectedNode === pendingFocusNodeId) {
        pendingFocusNodeId = null;
        requestAnimationFrame(() => {
          const ta = nodeBar.querySelector(".lf-nodelbl");
          if (ta) { ta.focus(); ta.select(); }
        });
      }
      if (pendingOpenChartNodeId && S.selectedNode === pendingOpenChartNodeId) {
        const cid = pendingOpenChartNodeId;
        pendingOpenChartNodeId = null;
        openChartPopover(cid);
      }
    }

    async function draw() {
      if (!hasFigure()) {
        ++tok;
        showLayoutWarning(null);
        S.info = null;
        S.picked = null;
        S.selectedNode = null;
        S.selectedGroup = null;
        setConnectMode(false, true);
        closeAllPopovers();
        sheet.innerHTML = "";
        const startBoxBtn = h("button", { type: "button", class: "btn lf-accent-btn lf-empty-cta", onclick: () => quickInsertBox() }, ic("plus"), "從空白畫布開始畫（新增第一個方塊）");
        const startPanelBtn = h("button", { type: "button", class: "btn small", onclick: () => quickInsertPanel() }, ic("group"), "新增群組框");
        const openModsBtn = h("button", { type: "button", class: "btn small", onclick: () => openModulesDrawer() }, ic("puzzle"), "瀏覽模組庫");
        sheet.append(h("div", { class: "lf-empty" },
          h("div", { class: "lf-empty-title" }, "開始建立流程圖"),
          h("p", { class: "lf-empty-sub" }, "可以直接從空白畫布拖拉繪製，或在左側貼上論文方法一鍵出初稿"),
          startBoxBtn,
          h("div", { class: "lf-empty-row" }, startPanelBtn, openModsBtn),
        ));
        info.textContent = "";
        info.title = "";
        hint.textContent = "";
        renderDrawBar();
        renderQualityBar();
        updateNodeBar();
        buildRight();
        syncCmdBar();
        return;
      }
      const my = ++tok;
      let r;
      try { r = await post(api, "/preview", { spec: S.spec, doc: opts.doc ?? "", width: 1200 }); }
      catch (e) {
        S.info = { error: e.message };
        renderDrawBar();
        renderQualityBar();
        return;
      }
      if (my !== tok) return;
      applyPreview(r);
    }

    // ── shared node & edge actions + context menu ──
    function openContextMenu(ev, items) {
      ev.preventDefault();
      ev.stopPropagation();
      closeCtxMenu();
      const pt = { x: ev.clientX, y: ev.clientY };
      if (typeof window.LoreShell?.menu === "function") {
        window.LoreShell.menu(pt, items);
        return;
      }
      const m = h("div", { class: "lf-ctxmenu", role: "menu" });
      for (const it of items) {
        if (it === "-") { m.append(h("div", { class: "lf-ctx-sep", role: "separator" })); continue; }
        const btn = h("button", { type: "button", role: "menuitem", disabled: Boolean(it.disabled) });
        if (it.icon) btn.append(ic(it.icon));
        btn.append(h("span", { class: "lbl" }, it.label));
        if (it.kbd) btn.append(h("kbd", {}, it.kbd));
        btn.onclick = () => { closeCtxMenu(); it.run?.(); };
        m.append(btn);
      }
      dlg.append(m);
      const w = m.offsetWidth || 190, hh = m.offsetHeight || 160;
      m.style.left = `${Math.max(8, Math.min(pt.x, window.innerWidth - w - 8))}px`;
      m.style.top = `${Math.max(8, Math.min(pt.y, window.innerHeight - hh - 8))}px`;
      const away = (e) => { if (!m.contains(e.target)) closeCtxMenu(); };
      setTimeout(() => document.addEventListener("pointerdown", away, true), 0);
      ctxMenuCleanup = () => {
        m.remove();
        document.removeEventListener("pointerdown", away, true);
      };
    }

    function deleteNode(id) {
      if (!id) return;
      closeChartPopover();
      if (S.selectedNode === id) S.selectedNode = null;
      change((sp) => {
        sp.dsl = dslDeleteNode(sp.dsl, id);
        if (sp.place) { delete sp.place[id]; if (!Object.keys(sp.place).length) delete sp.place; }
        if (sp.nodes) { delete sp.nodes[id]; if (!Object.keys(sp.nodes).length) delete sp.nodes; }
        if (sp.ends) {
          for (const k of Object.keys(sp.ends)) {
            const base = k.split("#")[0];
            const [a, b] = base.split(">");
            if (a === id || b === id) delete sp.ends[k];
          }
          if (!Object.keys(sp.ends).length) delete sp.ends;
        }
      });
    }

    function duplicateNode(id) {
      if (!id) return;
      let newId = null;
      change((sp) => {
        const res = dslDuplicateNode(sp.dsl, id);
        if (!res.id) return;
        sp.dsl = res.dsl;
        newId = res.id;
        if (sp.place?.[id]) {
          sp.place = { ...sp.place, [newId]: [Math.round((sp.place[id][0] + 18) * 10) / 10, Math.round((sp.place[id][1] + 18) * 10) / 10] };
        }
        if (sp.nodes?.[id]) {
          sp.nodes = { ...sp.nodes, [newId]: sp.nodes[id] };
        }
      });
      if (newId) {
        S.selectedNode = newId;
        S.picked = null;
      }
    }

    function resetNodePos(id) {
      if (!id || !S.spec.place?.[id]) return;
      change((sp) => {
        if (sp.place) {
          delete sp.place[id];
          if (!Object.keys(sp.place).length) delete sp.place;
        }
      });
    }

    function pruneEndsForDeletedEdge(sp, edgeKey) {
      if (!sp.ends) return;
      const [base, nthStr] = edgeKey.split("#");
      const targetNth = nthStr ? Number(nthStr) : 1;
      delete sp.ends[edgeKey];
      const nextEnds = {};
      for (const [k, v] of Object.entries(sp.ends)) {
        const [kb, kn] = k.split("#");
        const n = kn ? Number(kn) : 1;
        if (kb === base && n > targetNth) {
          const shifted = n - 1 <= 1 ? base : `${base}#${n - 1}`;
          nextEnds[shifted] = v;
        } else {
          nextEnds[k] = v;
        }
      }
      if (Object.keys(nextEnds).length) sp.ends = nextEnds;
      else delete sp.ends;
    }

    function deleteEdge(edgeKey) {
      if (!edgeKey) return;
      if (S.picked === edgeKey) S.picked = null;
      change((sp) => {
        sp.dsl = dslDeleteEdge(sp.dsl, edgeKey);
        pruneEndsForDeletedEdge(sp, edgeKey);
      });
    }

    function isEdgeCurved(edgeKey) {
      const ge = (S.info?.geom?.edges ?? []).find((x) => x.key === edgeKey);
      if (Array.isArray(ge?.curve) && ge.curve.length >= 2) return true;
      return dslIsEdgeCurved(S.spec.dsl, edgeKey);
    }

    function toggleEdgeCurve(edgeKey) {
      if (!edgeKey) return;
      const nextCurved = !isEdgeCurved(edgeKey);
      change((sp) => { sp.dsl = dslSetEdgeCurve(sp.dsl, edgeKey, nextCurved); });
    }

    function reverseEdge(edgeKey) {
      if (!edgeKey) return;
      const [base] = edgeKey.split("#");
      const [from, to] = base.split(">");
      if (!from || !to) return;
      // Count existing `to>from` edges before reversal to predict the reversed edge key
      let revCount = 0;
      const revBase = `${to}>${from}`;
      for (const ge of S.info?.geom?.edges ?? []) {
        if (ge.key && ge.key.split("#")[0] === revBase) revCount++;
      }
      const nextKey = revCount === 0 ? revBase : `${revBase}#${revCount + 1}`;
      S.picked = nextKey;
      change((sp) => {
        const oldEnds = sp.ends?.[edgeKey] ? clone(sp.ends[edgeKey]) : null;
        sp.dsl = dslReverseEdge(sp.dsl, edgeKey);
        pruneEndsForDeletedEdge(sp, edgeKey);
        if (oldEnds && (oldEnds.from != null || oldEnds.to != null)) {
          const swapped = {};
          if (oldEnds.to != null) swapped.from = oldEnds.to;
          if (oldEnds.from != null) swapped.to = oldEnds.from;
          sp.ends = { ...(sp.ends ?? {}), [nextKey]: swapped };
        }
      });
    }

    function resetEdgeEnds(edgeKey) {
      if (!edgeKey || !S.spec.ends?.[edgeKey]) return;
      change((sp) => {
        if (sp.ends) {
          delete sp.ends[edgeKey];
          if (!Object.keys(sp.ends).length) delete sp.ends;
        }
      });
    }

    // ── statistical chart node visual editor (DeckCraft chart_data popover) ──
    const CHART_TYPES = [
      ["bars", "長條圖"],
      ["bells", "多組分布"],
      ["bell", "單一分布"],
      ["membership", "隸屬函數"],
      ["scatter", "散佈圖"],
      ["surface", "曲面"],
    ];

    function openChartPopover(nodeId) {
      closeAllPopovers("chart");
      if (!nodeId || S.spec.timeline) return;
      const params = dslGetNodeParams(S.spec.dsl, nodeId);
      const rawChart = String(params.chart ?? "bars").toLowerCase();
      let chartType = CHART_TYPES.some(([k]) => k === rawChart) ? rawChart : "bars";
      const rawLabels = Array.isArray(params.labels) ? params.labels.map((x) => String(x)) : [];
      const rawValues = Array.isArray(params.values) ? params.values : [];
      const count = Math.max(rawValues.length, rawLabels.length) || 3;
      const rows = Array.from({ length: count }, (_, i) => ({
        label: rawLabels[i] ?? (chartType === "bars" ? String.fromCharCode(65 + (i % 26)) : ""),
        value: rawValues[i] ?? "",
      }));
      let seriesN = Number.isFinite(Number(params.n)) ? Math.max(1, Math.min(5, Math.round(Number(params.n)))) : (chartType === "bells" ? 2 : 3);
      let multiColor = String(params.colors ?? "").toLowerCase() === "each";
      let showValues = params.show_values === true || String(params.show_values ?? "").toLowerCase() === "true";
      let showAxes = params.axes === undefined ? true : !(params.axes === false || String(params.axes).toLowerCase() === "false");
      const area = params.curve_fill ?? params.fill;
      let fillCurve = area == null || String(area).toLowerCase() !== "false";

      const isCurve = () => ["bell", "bells", "membership"].includes(chartType);
      const controls = ["centres", "spreads", "gains", "slopes", "series_inks"];
      const edits = Object.fromEntries(controls.map(k => [k, Array.isArray(params[k]) ? [...params[k]] : []]));
      const curveCount = () => chartType === "bell" ? 1 : Math.max(2, seriesN);
      let activeCurve = 0;
      const fallback = (key, i) => {
        if (key === "series_inks") return "auto";
        if (key === "slopes" || key === "gains") return 1;
        const n = curveCount(), step = 1 / Math.max(1, n - 1), d = 0.6 / n;
        if (chartType === "bell") return key === "centres" ? .5 + Number(params.mu ?? 0) / 7 : Math.abs(Number(params.sigma ?? 1)) / 7;
        if (chartType === "membership") {
          const edge = i === 0 || i === n - 1;
          if (key === "centres") return edge ? (i ? 1 - step / 2 : step / 2) : i * step;
          return edge ? step / 8 : step / 2 / 1.1774;
        }
        return key === "centres" ? .5 + (i - (n - 1) / 2) * d : d / 2.355;
      };
      const curveValue = (key, i) => edits[key][i] ?? fallback(key, i);
      const reliefColors = ["443477", "24978E", "F4DB58"].map((fallback, i) => {
        const value = String(edits.series_inks[i] ?? "").replace(/^#/,"");
        return /^[a-f0-9]{6}$/i.test(value) ? value : fallback;
      });
      const relief = { surface_fill: String(params.surface_fill) === "true", surface_profile: params.surface_profile === "ramp" ? "ramp" : null, radius: Number(params.radius ?? .62), steepness: Number(params.steepness ?? 6) };
      const pop = h("div", { class: "lf-chartpop", role: "dialog", "aria-label": "編輯圖表數據" });
      wirePopoverGuard(pop, closeChartPopover);

      const applyChart = () => {
        const values = measuredBars(rows.map(r => r.value));
        if (chartType === "bars" && !values) {
          toast("請填妥每一列的非負數值，最多 12 筆。未套用變更。");
          return;
        }
        change((sp) => {
          let d = sp.dsl;
          d = dslSetNodeParam(d, nodeId, "chart", chartType);
          d = dslSetNodeParam(d, nodeId, "axes", showAxes ? true : false);
          if (chartType === "bars") {
            const labels = rows.map(r => String(r.label ?? "").trim());
            d = dslSetNodeParam(d, nodeId, "labels", labels.some(Boolean) ? labels : null);
            d = dslSetNodeParam(d, nodeId, "values", values);
            d = dslSetNodeParam(d, nodeId, "colors", multiColor ? "each" : null);
            d = dslSetNodeParam(d, nodeId, "show_values", showValues ? true : null);
            d = dslSetNodeParam(d, nodeId, "n", null);
          } else if (chartType === "surface") {
            for (const [key, value] of Object.entries(relief)) d = dslSetNodeParam(d, nodeId, key, value);
          } else if (chartType === "bell") {
            const lbl = rows[0]?.label?.trim();
            d = dslSetNodeParam(d, nodeId, "labels", lbl ? [lbl] : null);
            d = dslSetNodeParam(d, nodeId, "values", null);
            d = dslSetNodeParam(d, nodeId, "colors", null);
            d = dslSetNodeParam(d, nodeId, "show_values", null);
            d = dslSetNodeParam(d, nodeId, "n", null);
          } else {
            const maxN = chartType === "scatter" ? 4 : 5;
            const minN = chartType === "scatter" ? 1 : 2;
            const nClamped = Math.max(minN, Math.min(maxN, seriesN));
            const labels = rows.slice(0, nClamped).map((r) => String(r.label ?? "").trim());
            d = dslSetNodeParam(d, nodeId, "n", nClamped);
            d = dslSetNodeParam(d, nodeId, "labels", labels.some(Boolean) ? labels : null);
            d = dslSetNodeParam(d, nodeId, "values", null);
            d = dslSetNodeParam(d, nodeId, "colors", null);
            d = dslSetNodeParam(d, nodeId, "show_values", null);
          }
          if (isCurve()) {
            for (const key of controls) {
              const values = Array.from({ length: curveCount() }, (_, i) => curveValue(key, i));
              d = dslSetNodeParam(d, nodeId, key, edits[key].some(v => v != null) ? values : null);
            }
            d = dslSetNodeParam(d, nodeId, "curve_fill", fillCurve);
          } else if (chartType === "surface") {
            d = dslSetNodeParam(d, nodeId, "series_inks", reliefColors);
          } else {
            for (const key of controls) d = dslSetNodeParam(d, nodeId, key, null);
          }
          sp.dsl = d;
        });
      };

      const renderPop = () => {
        pop.innerHTML = "";
        const closeX = iconBtn("x", "關閉", () => closeChartPopover(), "ico tiny");
        pop.append(h("div", { class: "lf-chartpop-head" },
          ic("chart"),
          h("h4", {}, "統計圖表數據"),
          h("span", { class: "lf-nid" }, nodeId),
          closeX,
        ));

        // Chart type switcher
        const typeRow = h("div", { class: "lf-chart-types", role: "group", "aria-label": "圖表類型" },
          ...CHART_TYPES.map(([k, lbl]) => {
            const b = h("button", { type: "button", "aria-pressed": String(chartType === k) }, lbl);
            b.onclick = () => {
              chartType = k;
              if (chartType === "bells" && seriesN < 2) seriesN = 2;
              if (chartType === "membership" && seriesN < 2) seriesN = 3;
              if (chartType === "scatter" && seriesN > 4) seriesN = 3;
              renderPop();
              applyChart();
            };
            return b;
          }),
        );
        pop.append(h("div", { class: "lf-chartpop-sec" }, h("div", { class: "lf-chartpop-lbl" }, "圖表類型"), typeRow));

        // Data table section
        const dataSec = h("div", { class: "lf-chartpop-sec" });
        if (chartType === "bars") {
          const addRowBtn = h("button", { type: "button", class: "btn small", onclick: () => {
            if (rows.length >= 12) { toast("長條圖最多 12 個項目"); return; }
            rows.push({ label: `項目 ${rows.length + 1}`, value: "" });
            renderPop();
          } }, ic("plus"), "新增項目");
          dataSec.append(h("div", { class: "lf-chartpop-lbl" }, h("span", {}, `資料項目（${rows.length}）`), addRowBtn));
          const grid = h("div", { class: "lf-chart-grid" },
            h("div", { class: "lf-chart-grid-head" }, h("span", {}, "標籤"), h("span", {}, "數值"), h("span", {})),
          );
          rows.forEach((row, idx) => {
            const lIn = h("input", { type: "text", class: "set-input", value: row.label ?? "", placeholder: `項目 ${idx + 1}`, "aria-label": "項目標籤" });
            lIn.oninput = () => { row.label = lIn.value; };
            onEnter(lIn, () => applyChart());
            const vIn = h("input", { type: "number", class: "set-input", step: "any", min: "0", placeholder: "待填", value: String(row.value ?? ""), "aria-label": "項目數值" });
            vIn.oninput = () => { row.value = vIn.value; };
            onEnter(vIn, () => applyChart());
            const del = h("button", { type: "button", class: "lf-del-row", title: "刪除此列", "aria-label": "刪除此列" }, "×");
            del.onclick = () => {
              if (rows.length <= 1) return;
              rows.splice(idx, 1);
              renderPop();
              applyChart();
            };
            grid.append(h("div", { class: "lf-chart-row" }, lIn, vIn, del));
          });
          dataSec.append(grid);
        } else if (chartType === "surface") {
          const profile = h("select",{class:"set-input", "aria-label":"曲面形狀"},
            h("option",{value:"peak"},"峰面"), h("option",{value:"ramp"},"階坡"));
          profile.value = relief.surface_profile || "peak";
          profile.onchange = () => { relief.surface_profile = profile.value === "ramp" ? "ramp" : null; applyChart(); };
          const fill = h("input",{ type:"checkbox", checked:relief.surface_fill, "aria-label":"高度著色" });
          fill.onchange = () => { relief.surface_fill = fill.checked; applyChart(); renderPop(); };
          dataSec.append(h("div",{class:"lf-chart-row"},profile,h("label",{},fill," 高度著色")));
          const colors = h("div",{class:"lf-chart-row"});
          for (const [i,label] of (relief.surface_fill ? ["低","中","高"] : ["線色"]).entries()) {
            const pick = h("input",{type:"color",value:"#"+reliefColors[i], "aria-label":"曲面"+label});
            pick.onchange = () => { reliefColors[i] = pick.value.slice(1); applyChart(); };
            colors.append(h("label",{},label," ",pick));
          }
          dataSec.append(colors);
          for (const [key, label, min, max] of [["radius","半徑",.1,1.4], ["steepness","坡度",.5,30]]) {
            const input = h("input", { type:"range", min, max, step:.01, value:relief[key], "aria-label":label });
            const value = h("output", {}, input.value);
            input.oninput = () => { value.textContent = input.value; relief[key] = Number(input.value); };
            input.onchange = applyChart;
            dataSec.append(h("label", {class:"lf-curve-adj"}, label, input, value));
          }
        } else if (chartType === "bell") {
          dataSec.append(h("div", { class: "lf-chartpop-lbl" }, "X 軸標籤"));
          if (!rows.length) rows.push({ label: "", value: 0.5 });
          const lIn = h("input", { type: "text", class: "set-input", value: rows[0].label ?? "", placeholder: "例如：score / μ", "aria-label": "X 軸標籤" });
          lIn.oninput = () => { rows[0].label = lIn.value; };
          onEnter(lIn, () => applyChart());
          dataSec.append(lIn);
        } else {
          const minN = chartType === "scatter" ? 1 : 2;
          const maxN = chartType === "scatter" ? 4 : 5;
          seriesN = Math.max(minN, Math.min(maxN, seriesN));
          while (rows.length < seriesN) rows.push({ label: "", value: "" });
          const nSeg = h("span", { class: "lf-seg" },
            ...Array.from({ length: maxN - minN + 1 }, (_, i) => minN + i).map((val) => {
              const b = h("button", { type: "button", "aria-pressed": String(seriesN === val) }, `${val} 組`);
              b.onclick = () => { seriesN = val; renderPop(); applyChart(); };
              return b;
            }),
          );
          dataSec.append(h("div", { class: "lf-chartpop-lbl" }, h("span", {}, "組別數量與標籤"), nSeg));
          const grid = h("div", { class: "lf-chart-grid" });
          for (let i = 0; i < seriesN; i++) {
            const row = rows[i];
            const lIn = h("input", { type: "text", class: "set-input", value: row.label ?? "", placeholder: `組別 ${i + 1} 標籤`, "aria-label": `組別 ${i + 1} 標籤` });
            lIn.oninput = () => { row.label = lIn.value; };
            onEnter(lIn, () => applyChart());
            const clearB = h("button", { type: "button", class: "lf-del-row", title: "清空標籤" }, "×");
            clearB.onclick = () => { row.label = ""; lIn.value = ""; applyChart(); };
            grid.append(h("div", { class: "lf-chart-row labels-only" }, lIn, clearB));
          }
          dataSec.append(grid);
        }
        pop.append(dataSec);

        if (isCurve()) {
          const n = curveCount();
          activeCurve = Math.min(activeCurve, n - 1);
          const i = activeCurve;
          const colour = h("input", {type:"color", "aria-label":"曲線顏色"});
          const raw = String(curveValue("series_inks",i)).replace(/^#/, "");
          colour.value = "#" + (/^[0-9a-f]{6}$/i.test(raw) ? raw : ["3b5bdb","2b8a8e","e67700","c2255c","2f9e44"][i]);
          colour.onchange = () => { edits.series_inks[i] = colour.value.slice(1); applyChart(); };
          const select = h("span", {class:"lf-seg"}, Array.from({length:n}, (_, j) =>
            h("button",{type:"button","aria-pressed":String(j===i),"aria-label":"曲線 "+(j+1), onclick:()=>{activeCurve=j;renderPop();}}, String(j+1))));
          const reset = h("button", {type:"button",class:"btn small",onclick:()=>{
            for (const key of controls) delete edits[key][i];
            renderPop(); applyChart();
          }}, "還原此條");
          dataSec.append(h("div", {class:"lf-chartpop-lbl"}, "示意曲線", select, colour, reset));
          for (const [key, label, min, max] of [["centres","中心",0,1],["spreads","寬度",.02,1],["slopes","斜率",.2,5],["gains","高度",.05,1]]) {
            const range = h("input",{type:"range",min,max,step:.001,value:curveValue(key,i),"aria-label":label});
            const val = h("input",{type:"number",class:"set-input",min,max,step:.001,value:range.value,"aria-label":label+"數值"});
            range.oninput = () => { val.value = range.value; edits[key][i]=Number(range.value); };
            range.onchange = applyChart;
            val.onchange = () => {
              if (Number.isFinite(val.valueAsNumber)) range.value = val.value;
              range.oninput(); applyChart();
            };
            dataSec.append(h("label", {class:"lf-curve-adj"},label,range,val));
          }
        }

        // Display options (show only relevant controls per chart type)
        const optsBox = h("div", { class: "lf-chart-opts" });
        if (chartType === "bars") {
          const colSeg = h("span", { class: "lf-seg", role: "group", "aria-label": "長條配色" },
            h("button", { type: "button", "aria-pressed": String(multiColor), onclick: () => { multiColor = true; renderPop(); applyChart(); } }, "多色"),
            h("button", { type: "button", "aria-pressed": String(!multiColor), onclick: () => { multiColor = false; renderPop(); applyChart(); } }, "單色"),
          );
          optsBox.append(colSeg);
          const svChk = h("input", { type: "checkbox", checked: showValues });
          svChk.onchange = () => { showValues = svChk.checked; applyChart(); };
          optsBox.append(h("label", { class: "lf-chart-chk" }, svChk, "顯示數值"));
        }
        if (isCurve()) {
          const flChk = h("input", { type: "checkbox", checked: fillCurve });
          flChk.onchange = () => { fillCurve = flChk.checked; applyChart(); };
          optsBox.append(h("label", { class: "lf-chart-chk" }, flChk, "填滿面積"));
        }
        const axChk = h("input", { type: "checkbox", checked: showAxes });
        axChk.onchange = () => { showAxes = axChk.checked; applyChart(); };
        optsBox.append(h("label", { class: "lf-chart-chk" }, axChk, "座標軸"));
        pop.append(optsBox);

        // Footer actions
        const closeBtn = h("button", { type: "button", class: "btn small", onclick: () => closeChartPopover() }, "關閉");
        const applyBtn = h("button", { type: "button", class: "btn small lf-accent-btn", onclick: () => applyChart() }, "套用更新");
        pop.append(h("div", { class: "lf-chartpop-acts" }, closeBtn, applyBtn));
      };

      renderPop();
      dlg.append(pop);
      chartPopEl = pop;
    }

    // ── Canvas Creation Toolbar (DeckCraft style, draw-from-scratch) ──
    function setConnectMode(on, silent = false) {
      S.connectMode = Boolean(on) && !S.spec.timeline;
      if (!S.connectMode) S.connectFrom = null;
      stage.classList.toggle("lf-connect-mode", S.connectMode);
      if (!silent) {
        renderDrawBar();
        renderHands();
      }
    }

    function openModulesDrawer() {
      S.rightTab = "modules";
      if (S.assist) setAssist(false);
      else buildRight();
      requestAnimationFrame(() => modSearchEl?.focus());
    }

    function quickInsertBox() {
      const fromId = S.selectedNode;
      let newId = null;
      change((sp) => {
        const res = dslInsertNode(sp.dsl, "box", fromId ? "下一步" : "步驟 1", {
          afterNodeId: fromId,
          connectFrom: fromId,
          bootstrapPanel: false,
        });
        sp.dsl = res.dsl;
        newId = res.id;
      });
      if (newId) {
        S.selectedNode = newId;
        S.picked = null;
        S.selectedGroup = null;
        pendingFocusNodeId = newId;
        closeAllPopovers();
      }
    }

    function quickInsertLabel() {
      const afterId = S.selectedNode;
      let newId = null;
      change((sp) => {
        const res = dslInsertNode(sp.dsl, "label", "註解文字", {
          idBase: "txt",
          afterNodeId: afterId,
        });
        sp.dsl = res.dsl;
        newId = res.id;
      });
      if (newId) {
        S.selectedNode = newId;
        S.picked = null;
        S.selectedGroup = null;
        pendingFocusNodeId = newId;
        closeAllPopovers();
      }
    }

    function quickInsertChart() {
      const fromId = S.selectedNode;
      let newId = null;
      change((sp) => {
        const res = dslInsertNode(sp.dsl, "chart", "指標比較", {
          idBase: "chart",
          extra: 'chart=bars labels=["A","B","C"] colors=each',
          afterNodeId: fromId,
          connectFrom: fromId,
        });
        sp.dsl = res.dsl;
        newId = res.id;
      });
      if (newId) {
        S.selectedNode = newId;
        S.picked = null;
        S.selectedGroup = null;
        pendingOpenChartNodeId = newId;
        closeAllPopovers();
      }
    }

    function quickInsertPanel(wrapId = S.selectedNode) {
      let panelId = null;
      change((sp) => {
        const res = dslInsertPanel(sp.dsl, {
          title: "階段名稱",
          tint: "blue",
          line: "solid",
          round: true,
          wrapNodeId: wrapId || null,
        });
        sp.dsl = res.dsl;
        panelId = res.panelId;
      });
      if (panelId) {
        S.selectedGroup = panelId;
        S.selectedNode = null;
        S.picked = null;
        closeAllPopovers();
      }
    }

    function renderDrawBar() {
      if (S.spec.timeline) {
        drawBar.hidden = true;
        connBanner.hidden = true;
        return;
      }
      drawBar.hidden = false;
      drawBar.innerHTML = "";
      const findingsCount = (S.info?.notation_findings ?? []).length;
      const selNode = S.selectedNode ? (S.info?.nodes ?? []).find((n) => n.id === S.selectedNode) : null;

      const mkBtn = (iconName, text, title, onClick, { pressed = false, badge = 0 } = {}) => {
        const b = h("button", {
          type: "button",
          class: "lf-db-btn",
          title,
          "aria-pressed": pressed ? "true" : null,
          onclick: onClick,
        }, ic(iconName), h("span", {}, text));
        if (badge > 0) b.append(h("span", { class: "lf-db-badge", title: `${badge} 個符號一致性提示` }, String(badge)));
        return b;
      };

      drawBar.append(
        mkBtn("square", "+ 方塊", "新增方塊（已選取方塊時會自動連線）", () => quickInsertBox()),
        mkBtn("text", "+ 文字", "新增無外框浮動文字", () => quickInsertLabel()),
        mkBtn("star", "+ 圖示", "從圖示庫挑選圖示（已選圖示節點時會直接更換）", () => {
          if (iconPopEl) closeIconPopover();
          else if (selNode?.module === "icon") openIconPicker({ mode: "swap", nodeId: selNode.id });
          else openIconPicker({ mode: "insert" });
        }, { pressed: Boolean(iconPopEl) }),
        mkBtn("chart", "+ 統計圖", "新增統計圖表並開啟數據編輯", () => quickInsertChart()),
        mkBtn("puzzle", "+ 模組", "開啟右側模組庫與自訂模組", () => openModulesDrawer(), { pressed: !S.assist && S.rightTab === "modules" }),
        mkBtn("group", "+ 群組框", "新增群組框（或包住目前選取的方塊）", () => quickInsertPanel()),
        h("span", { class: "lf-db-sep" }),
        mkBtn("conn", "連線", "兩點連線模式 (快捷鍵 C)", () => setConnectMode(!S.connectMode), { pressed: S.connectMode }),
        mkBtn("sigma", "變數 / 公式", "插入論文變數、方程式或檢查一致性", () => {
          if (notPopEl) closeNotationPopover();
          else openNotationPopover(null, findingsCount > 0 && !S.selectedNode && !S.picked ? "check" : "symbols");
        }, { pressed: Boolean(notPopEl), badge: findingsCount }),
      );

      // Connect mode status banner
      if (S.connectMode) {
        connBanner.hidden = false;
        connBanner.innerHTML = "";
        const msg = S.connectFrom
          ? `已選起點「${S.connectFrom}」→ 點選目標方塊完成連線（Esc 結束）`
          : "連線模式：點選起點方塊…（Esc 結束）";
        connBanner.append(
          ic("conn"),
          h("span", {}, msg),
          h("button", { type: "button", class: "btn small", onclick: () => setConnectMode(false) }, "結束"),
        );
      } else {
        connBanner.hidden = true;
      }
    }

    // ── Shared Swatch Row Builder ──
    function buildSwatchRow(swatches, curVal, role, onPick, { allowCustom = true, allowDefault = false } = {}) {
      const curLow = String(curVal ?? "").trim().toLowerCase();
      const row = h("div", { class: "lf-sw-row" });
      if (allowDefault) {
        const defB = h("button", {
          type: "button",
          class: "lf-sw-chip lf-sw-def",
          title: "使用預設色",
          "aria-pressed": String(!curLow),
          onclick: () => onPick(""),
        }, "預設");
        row.append(defB);
      }
      for (const sw of swatches) {
        const isNone = sw.id === "none";
        const bg = role === "line" ? sw.line : (sw.fill ?? sw.hex ?? null);
        const active = curLow === sw.id.toLowerCase();
        const b = h("button", {
          type: "button",
          class: `lf-sw-dot${isNone ? " is-none" : ""}`,
          title: sw.label,
          "aria-label": sw.label,
          "aria-pressed": String(active),
          style: isNone ? "" : `background:${bg};border-color:${sw.line || sw.border || "#94a3b8"}`,
          onclick: () => onPick(sw.id),
        });
        row.append(b);
      }
      if (allowCustom) {
        const isCustom = Boolean(curLow && /^#?[0-9a-f]{6}$/i.test(curLow) && !swatches.some((s) => s.id.toLowerCase() === curLow));
        const colIn = h("input", {
          type: "color",
          class: "lf-color-in",
          value: colorInputHex(curVal, role === "line" ? "#2563eb" : "#dbeafe", role),
          title: "自訂色碼",
          "aria-label": "自訂色碼",
        });
        colIn.oninput = () => onPick(hexToDsl(colIn.value));
        const wrap = h("label", { class: `lf-sw-custom${isCustom ? " active" : ""}`, title: "自訂色碼" }, colIn, h("span", {}, "#"));
        row.append(wrap);
      }
      return row;
    }

    // The canvas popover and inspector edit the same DSL attributes. Only the
    // inspector collapses palettes so the drawing can remain fully visible.
    function styleColour(label, swatches, value, role, pick, inline) {
      const row = buildSwatchRow(swatches, value, role, pick, { allowDefault: true });
      if (!inline) return h("div", { class: "lf-pop-sec" }, h("div", { class: "lf-pop-lbl" }, label), row);
      const sw = swatches.find((s) => s.id === value);
      const css = sw?.hex || resolveSwatchCss(value, role);
      const dot = h("span", { class: "lf-dot-ind", "aria-hidden": "true" });
      if (css) dot.style.background = css;
      const summary = h("summary", {}, label, dot, h("span", {}, sw?.label || value || "預設"));
      const fold = h("details", { class: "lf-ink" }, summary, row);
      fold.ontoggle = () => {
        if (!fold.open || !fold.isConnected) return;
        for (const other of inline.querySelectorAll(".lf-ink[open]")) {
          if (other !== fold) other.open = false;
        }
      };
      // Keep the platform colour picker mounted through intermediate changes.
      const custom = row.querySelector('input[type="color"]');
      if (custom) {
        custom.onchange = custom.oninput;
        custom.oninput = null;
      }
      row.addEventListener("click", (ev) => {
        if (ev.target.closest("button")) { fold.open = false; summary.focus(); }
      }, true);
      return fold;
    }

    // ── Node Appearance Style Popover (.lf-stylepop) ──
    // Keep the part selection while the SVG refreshes after a local edit.
    // The saved artwork and other instances of it remain unchanged.
    const partChoice = new Map();
    function partControls(node, params, setP) {
      const list = node.parts || [];
      if (!list.length) return null;
      const title = item => (item.words[0]?.value || item.name || "圖形").slice(0, 45);
      const selected = list.find(x => x.key === partChoice.get(node.id)) || list[0];
      const pick = h("select", { class: "set-input", "aria-label": "內部物件" },
        ...list.map(x => h("option", { value: x.key, selected: x === selected }, x.index + "　" + title(x))));
      const items = h("div", {class:"lf-part-fields"});
      const show = item => {
        items.replaceChildren();
        const keys = [];
        for (const [idx, field] of item.words.entries()) {
          keys.push(field.key);
          const input = h("input", { type:"text", class:"set-input", value:params[field.key] ?? field.value,
            "aria-label":"內部文字 " + (idx + 1), title:item.name });
          input.onchange = () => {
            // A trailing backslash would consume the closing quote in the DSL.
            if (input.value.endsWith("\\")) {
              input.value = params[field.key] ?? field.value;
              toast("請補完最後一個反斜線後的文字", {err:true});
              return;
            }
            setP(field.key, input.value);
          };
          onEnter(input, () => input.blur());
          if (!Number.isFinite(field.size)) {
            items.append(input);
            continue;
          }
          const sizeKey = field.key + ".pt";
          keys.push(sizeKey);
          const size = h("input", { type:"number", min:1, max:144, step:"any", class:"set-input",
            "aria-label":"內部字級 " + (idx + 1), title:"字級（pt） · 留空沿用模組",
            value:params[sizeKey] ?? "", placeholder:String(+field.size.toFixed(1)) });
          size.onchange = () => {
            if (!size.checkValidity()) {
              size.value = params[sizeKey] ?? "";
              return;
            }
            setP(sizeKey, size.value === "" ? null : size.valueAsNumber);
          };
          onEnter(size, () => size.blur());
          items.append(h("div", {class:"lf-part-word"}, input, size));
        }
        const colors = h("div", {class:"lf-part-paints"});
        for (const [channel, label] of [["fill","填色"],["line","框線"],["ink","字色"]]) {
          const key = item.key + "." + channel;
          const value = params[key] || item.colors[channel];
          if (!/^[0-9A-Fa-f]{6}$/.test(value || "")) continue;
          keys.push(key);
          colors.append(h("label", null, label, h("input", {type:"color", "aria-label":"局部" + label, value:"#" + value,
            onchange: e => setP(key, e.target.value.slice(1).toUpperCase())})));
        }
        if (keys.some(k => Object.hasOwn(params, k))) {
          colors.append(iconBtn("rotate-ccw", "還原這個內部物件", () => {
            change(sp => { for (const k of keys) sp.dsl = dslSetNodeParam(sp.dsl, node.id, k, null); });
            closeStylePopover();
          }, "ico tiny"));
        }
        items.append(colors);
      };
      pick.onchange = () => {
        partChoice.set(node.id, pick.value);
        show(list[pick.selectedIndex]);
      };
      show(selected);
      return h("div", { class:"lf-part-tools" },
        h("div", { class:"lf-f" }, h("span", {class:"k"}, "內部"), pick), items);
    }

    function openNodeStylePopover(nodeId, inline = null) {
      if (!inline) closeAllPopovers("style");
      const node = (S.info?.nodes ?? []).find((n) => n.id === nodeId);
      if (!node || S.spec.timeline) return;
      const pop = inline || h("div", { class: "lf-stylepop", role: "dialog", "aria-label": "方塊外觀樣式" });
      if (!inline) wirePopoverGuard(pop, closeStylePopover);

      const render = () => {
        pop.innerHTML = "";
        const params = dslGetNodeParams(S.spec.dsl, nodeId);
        const modInfo = (S.cat?.modules ?? []).find((m) => m.kind === node.module);
        const styles = modInfo?.styles ?? [];
        const closeX = iconBtn("x", "關閉", () => closeStylePopover(), "ico tiny");
        if (!inline) pop.append(h("div", { class: "lf-pop-head" },
          ic("palette"),
          h("h4", {}, "外觀樣式"),
          h("span", { class: "lf-nid" }, nodeId),
          closeX,
        ));

        const setP = (k, v) => {
          change((sp) => { sp.dsl = dslSetNodeParam(sp.dsl, nodeId, k, v); });
          if (!inline) render();
        };
        const setFlag = (flag, on) => {
          change((sp) => { sp.dsl = dslSetNodeFlag(sp.dsl, nodeId, flag, on); });
          if (!inline) render();
        };

        const parts = partControls(node, params, setP);
        if (parts) pop.append(parts);
        pop.append(
          styleColour("填色", THEME_SWATCHES, params.fill ?? "", "fill", (v) => setP("fill", v || null), inline),
          styleColour("外框色", THEME_SWATCHES, params.line ?? "", "line", (v) => setP("line", v || null), inline),
        );

        const curDash = String(params.dash ?? "solid");
        const dashSeg = h("div", { class: "lf-seg lf-seg-fill" }, ...NODE_DASHES.map(([v, lbl]) =>
          h("button", { type: "button", "aria-pressed": String(curDash === v), onclick: () => setP("dash", v === "solid" ? null : v) }, lbl),
        ));
        const curLw = params.line_w;
        const lwSeg = h("div", { class: "lf-seg lf-seg-fill" },
          h("button", { type: "button", "aria-pressed": String(curLw == null), onclick: () => setP("line_w", null) }, "預設"),
          ...NODE_LINE_WS.map(([v, lbl]) =>
          h("button", { type: "button", "aria-pressed": String(Math.abs(Number(curLw) - Number(v)) < 0.05), onclick: () => setP("line_w", Number(v)) }, `${lbl} ${v}`),
        ));
        pop.append(
          h("div", { class: "lf-pop-grid2" },
            h("div", { class: "lf-pop-sec" }, h("div", { class: "lf-pop-lbl" }, "外框線型"), dashSeg),
            h("div", { class: "lf-pop-sec" }, h("div", { class: "lf-pop-lbl" }, "外框粗細"), lwSeg),
          ),
        );

        if (node.module === "box") {
          const curShape = String(params.shape ?? "");
          const shRow = h("div", { class: "lf-chips" }, ...NODE_SHAPES.map(([v, lbl]) =>
            h("button", { type: "button", class: "lf-chipbtn", "aria-pressed": String(curShape === v), onclick: () => setP("shape", v) }, lbl),
          ));
          const shape = inline ? h("select", { class: "set-input", "aria-label": "方塊形狀", onchange: (ev) => setP("shape", ev.target.value) },
            h("option", { value: "", selected: !curShape }, "跟隨樣式"),
            ...NODE_SHAPES.map(([v, lbl]) => h("option", { value: v, selected: curShape === v }, lbl)),
            curShape && !NODE_SHAPES.some(([v]) => v === curShape) && h("option", { value: curShape, selected: true }, curShape)) : shRow;
          pop.append(h("div", { class: "lf-pop-sec" }, h("div", { class: "lf-pop-lbl" }, "方塊形狀"), shape));
        }

        // Typography & opacity
        const isBold = Boolean(params.bold);
        const isSmall = Boolean(params.small);
        const alphaVal = Number.isFinite(Number(params.alpha)) ? Math.max(0.2, Math.min(1, Number(params.alpha))) : 1;
        const alphaLbl = h("span", { class: "lf-alpha-val" }, `${Math.round(alphaVal * 100)}%`);
        const alphaIn = h("input", { type: "range", min: "0.2", max: "1.0", step: "0.05", value: String(alphaVal), class: "lf-range", "aria-label": "不透明度" });
        alphaIn.oninput = () => { alphaLbl.textContent = `${Math.round(Number(alphaIn.value) * 100)}%`; };
        alphaIn.onchange = () => {
          const v = Math.round(Number(alphaIn.value) * 100) / 100;
          setP("alpha", v >= 0.99 ? null : v);
        };
        if (["label", "loss", "box", "layer-bars"].includes(node.module) || node.parts?.some(part => part.has_label)) {
          const input = h("input", {type: "number", class: "set-input", min: 1, max: 144, step: "any",
            style: "width:78px", value: params.text_pt ?? "", placeholder: isSmall ? "小字" : "自動",
            "aria-label": "物件字級", title: "圖稿原始字級，印刷時依欄寬縮放。清空恢復預設。"});
          input.onchange = () => {
            if (!input.checkValidity()) {
              input.value = params.text_pt ?? "";
              toast("字級範圍為 1 到 144 pt", {err: true});
              return;
            }
            setP("text_pt", input.value === "" ? null : input.valueAsNumber);
          };
          onEnter(input, () => input.blur());
          pop.append(h("label", {class: "lf-pop-inline"}, h("span", {class: "lf-pop-lbl"}, "字級"), input, "pt"));
        }
        const typoRow = h("div", { class: "lf-pop-inline" },
          h("button", { type: "button", class: "btn small", "aria-pressed": String(isBold), onclick: () => setFlag("bold", !isBold) }, ic("bold"), "粗體"),
          h("button", { type: "button", class: "btn small", "aria-pressed": String(isSmall), disabled: params.text_pt != null, title: params.text_pt != null ? "清空字級後可使用小字" : "跟隨小字設定", onclick: () => setFlag("small", !isSmall) }, "小字"),
          h("span", { class: "lf-pop-lbl", style: "margin-left:auto" }, "不透明度"),
          alphaIn,
          alphaLbl,
        );
        const inks = TEXT_SWATCHES.filter((s) => s.id);
        const setText = (v) => setP("text", v || null);
        if (inline) {
          pop.append(typoRow, styleColour("文字色", inks, params.text ?? "", "text", setText, inline));
        } else {
          pop.append(h("div", { class: "lf-pop-sec" }, h("div", { class: "lf-pop-lbl" }, "文字與透明度"),
            typoRow, buildSwatchRow(inks, params.text ?? "", "text", setText, { allowDefault: true })));
        }

        if (styles.length > 1) {
          const curStyle = String(params.style ?? "");
          const stSel = h("select", { class: "set-input", "aria-label": "模組風格" },
            h("option", { value: "", selected: !curStyle }, "主題預設"),
            ...styles.map((st) => h("option", { value: st, selected: curStyle === st }, st)),
          );
          stSel.onchange = () => {
            if (node.module !== "box" || !params.shape) return setP("style", stSel.value || null);
            // A previously chosen shape overrides a box style in the renderer.
            // Make the explicit style choice take effect in one undo step.
            change((sp) => { sp.dsl = dslSetNodeParam(dslSetNodeParam(sp.dsl, nodeId, "shape", null), nodeId, "style", stSel.value || null); });
            if (!inline) render();
          };
          pop.append(h("div", { class: "lf-pop-sec" }, h("div", { class: "lf-pop-lbl" }, "樣式風格"), stSel));
        }

        const saveModBtn = h("button", {
          type: "button",
          class: "btn small",
          onclick: () => {
            closeStylePopover();
            openModuleCreator({
              kind: `${node.module}-custom`,
              shape: String(params.shape || (["encoder", "decoder"].includes(node.module) ? node.module : "round")),
              fill: String(params.fill || "blue"),
              line: String(params.line || "blue"),
              icon: String(params.icon || ""),
              label: node.label || "{{label}}",
            });
          },
        }, ic("plus"), "存為自訂模組…");
        const clearBtn = h("button", {
          type: "button",
          class: "btn small",
          onclick: () => { change((sp) => { sp.dsl = dslClearNodeStyle(sp.dsl, nodeId); }); if (!inline) render(); },
        }, "重設外觀");
        const doneBtn = h("button", { type: "button", class: "btn small lf-accent-btn", onclick: () => closeStylePopover() }, "完成");
        pop.append(h("div", { class: "lf-pop-acts" }, saveModBtn, h("span", { class: "lf-grow" }), clearBtn, !inline && doneBtn));
      };

      render();
      if (!inline) {
        stageWrap.append(pop);
        stylePopEl = pop;
      }
    }

    // ── Edge Style Popover (.lf-stylepop) ──
    function openEdgeStylePopover(edgeKey, inline = null) {
      if (!inline) closeAllPopovers("style");
      const edge = (S.info?.geom?.edges ?? []).find((e) => e.key === edgeKey);
      if (!edge || S.spec.timeline) return;
      const pop = inline || h("div", { class: "lf-stylepop", role: "dialog", "aria-label": "線條外觀樣式" });
      if (!inline) wirePopoverGuard(pop, closeStylePopover);

      const render = () => {
        pop.innerHTML = "";
        const attrs = dslGetEdgeAttrs(S.spec.dsl, edgeKey);
        const curColor = attrs.color || "";
        const curShade = attrs.shade || edge.shade || "medium";
        const curDash = attrs.dash || edge.dash || "solid";
        const curWidth = String(attrs.width || edge.width || "1.2");

        const setE = (k, v) => {
          change((sp) => { sp.dsl = dslSetEdgeAttr(sp.dsl, edgeKey, k, v); });
          if (!inline) render();
        };

        const closeX = iconBtn("x", "關閉", () => closeStylePopover(), "ico tiny");
        if (!inline) pop.append(h("div", { class: "lf-pop-head" },
          ic("conn"),
          h("h4", {}, "線條樣式"),
          h("span", { class: "lf-nid" }, `${edge.from} → ${edge.to}`),
          closeX,
        ));

        pop.append(
          styleColour("顏色", THEME_SWATCHES.filter((s) => s.id !== "none" && s.id !== "white"),
            curColor, "line", (v) => setE("color", v || null), inline),
        );

        const shadeSeg = h("div", { class: "lf-seg lf-seg-fill" }, ...EDGE_SHADES.map(([v, lbl]) =>
          h("button", { type: "button", "aria-pressed": String(curShade === v), onclick: () => setE("shade", v === "medium" && !attrs.shade ? null : v) }, lbl),
        ));
        const dashSeg = h("div", { class: "lf-seg lf-seg-fill" }, ...EDGE_DASHES_QUICK.map(([v, lbl]) =>
          h("button", { type: "button", "aria-pressed": String(curDash === v), onclick: () => setE("dash", v) }, lbl),
        ));
        const widthSeg = h("div", { class: "lf-seg lf-seg-fill" }, ...EDGE_WIDTHS.map(([v, lbl]) =>
          h("button", { type: "button", "aria-pressed": String(Math.abs(Number(curWidth) - Number(v)) < 0.08), onclick: () => setE("width", Number(v)) }, `${lbl} ${v}`),
        ));

        pop.append(
          h("div", { class: "lf-pop-sec" }, h("div", { class: "lf-pop-lbl" }, "深淺"), shadeSeg),
          h("div", { class: "lf-pop-sec" }, h("div", { class: "lf-pop-lbl" }, "線型"), dashSeg),
          h("div", { class: "lf-pop-sec" }, h("div", { class: "lf-pop-lbl" }, "粗細"), widthSeg),
          h("div", { class: "lf-pop-acts" },
            h("button", {
              type: "button",
              class: "btn small",
              onclick: () => {
                change((sp) => {
                  let d = sp.dsl;
                  for (const k of ["color", "shade", "dash", "width"]) d = dslSetEdgeAttr(d, edgeKey, k, null);
                  sp.dsl = d;
                });
                if (!inline) render();
              },
            }, "重設樣式"),
            h("span", { class: "lf-grow" }),
            !inline && h("button", { type: "button", class: "btn small lf-accent-btn", onclick: () => closeStylePopover() }, "完成"),
          ),
        );
      };

      render();
      if (!inline) {
        stageWrap.append(pop);
        stylePopEl = pop;
      }
    }

    // ── Group Tint Popover ──
    function openGroupTintPopover(panelId, inline = null) {
      if (!inline) closeAllPopovers("style");
      const pop = inline || h("div", { class: "lf-stylepop lf-stylepop-sm", role: "dialog", "aria-label": "群組底色" });
      if (!inline) wirePopoverGuard(pop, closeStylePopover);
      const render = () => {
        pop.innerHTML = "";
        const attrs = dslGetPanelAttrs(S.spec.dsl, panelId);
        const closeX = iconBtn("x", "關閉", () => closeStylePopover(), "ico tiny");
        pop.append(
          !inline && h("div", { class: "lf-pop-head" }, ic("palette"), h("h4", {}, "群組底色"), h("span", { class: "lf-nid" }, panelId), closeX),
          h("div", { class: "lf-pop-sec" },
            buildSwatchRow(THEME_SWATCHES, attrs.tint || "none", "fill", (v) => {
              change((sp) => { sp.dsl = dslSetPanelAttr(sp.dsl, panelId, "tint", v === "none" ? "" : v); });
              if (!inline) render();
            }),
          ),
        );
        if (inline) {
          const dash = attrs.line || "solid";
          pop.append(h("div", { class: "lf-pop-sec" }, h("div", { class: "lf-pop-lbl" }, "外框線型"),
            h("div", { class: "lf-seg lf-seg-fill" }, ...NODE_DASHES.map(([v, label]) =>
              h("button", { type: "button", "aria-pressed": String(dash === v), onclick: () =>
                change((sp) => { sp.dsl = dslSetPanelAttr(sp.dsl, panelId, "line", v); }) }, label)))));
        }
      };
      render();
      if (!inline) {
        stageWrap.append(pop);
        stylePopEl = pop;
      }
    }

    // ── Searchable Icon Picker Popover (7,000+ Tabler & HealthIcons) ──
    function openIconPicker({ mode = "insert", nodeId = null, onPick = null } = {}) {
      if (!onPick) closeAllPopovers("icon");
      else closeIconPopover();
      let q = "";
      let iconSet = "all";
      let iconLook = "all";
      let fetchTok = 0;
      let debounceT = null;

      const pop = h("div", { class: `lf-iconpop${onPick ? " is-modal-child" : ""}`, role: "dialog", "aria-label": "選擇圖示" });
      wirePopoverGuard(pop, closeIconPopover);

      const totalPill = h("span", { class: "lf-meta-pill" }, "");
      const closeX = iconBtn("x", "關閉", () => closeIconPopover(), "ico tiny");
      const titleText = onPick ? "挑選模組圖示" : mode === "swap" ? `更換圖示（${nodeId}）` : "插入圖示";
      const head = h("div", { class: "lf-pop-head" }, ic("star"), h("h4", {}, titleText), totalPill, closeX);

      const searchIn = h("input", {
        type: "search",
        class: "set-input",
        placeholder: "搜尋圖示（中/英文，如 肺、醫院、鎖、大腦、brain、cpu）",
        "aria-label": "搜尋圖示",
      });

      const mkPills = (list, getCur, setCur) => {
        const seg = h("span", { class: "lf-seg" });
        const btns = list.map(([v, lbl]) => {
          const b = h("button", { type: "button", "aria-pressed": String(getCur() === v) }, lbl);
          b.onclick = () => {
            setCur(v);
            for (const x of btns) x.setAttribute("aria-pressed", String(x === b));
            loadIcons();
          };
          return b;
        });
        seg.append(...btns);
        return seg;
      };
      const filterRow = h("div", { class: "lf-icon-filters" },
        mkPills([["all", "全部"], ["tabler", "Tabler"], ["healthicons", "醫學"]], () => iconSet, (v) => { iconSet = v; }),
        mkPills([["all", "全部"], ["line", "線條"], ["filled", "實心"]], () => iconLook, (v) => { iconLook = v; }),
      );

      const grid = h("div", { class: "lf-icon-grid" });

      async function loadIcons() {
        const my = ++fetchTok;
        grid.innerHTML = "";
        grid.append(h("div", { class: "lf-icon-empty" }, "載入圖示中…"));
        try {
          const params = new URLSearchParams({ q: q.trim(), set: iconSet, look: iconLook, limit: "48" });
          const r = await fetch(`${api}/icons?${params}`);
          if (!r.ok) throw new Error(`${r.status}`);
          const data = await r.json();
          if (my !== fetchTok) return;
          const items = data.icons ?? [];
          totalPill.textContent = data.total != null ? `${data.total} 個` : `${items.length} 個`;
          grid.innerHTML = "";
          if (!items.length) {
            grid.append(h("div", { class: "lf-icon-empty" }, "找不到符合的圖示，試試其他關鍵字"));
            return;
          }
          for (const it of items) {
            const cell = h("button", {
              type: "button",
              class: "lf-icon-cell",
              title: `${it.title || it.id}\n${it.id}`,
            });
            const pic = h("span", { class: "lf-icon-svg", "aria-hidden": "true" });
            pic.innerHTML = it.svg || "";
            const cap = h("span", { class: "lf-icon-cap" }, it.title || it.id.split(":").pop());
            cell.append(pic, cap);
            cell.onclick = () => {
              if (onPick) {
                onPick(it);
                closeIconPopover();
                return;
              }
              if (mode === "swap" && nodeId) {
                change((sp) => { sp.dsl = dslSetNodeParam(sp.dsl, nodeId, "icon", it.id); });
                closeIconPopover();
              } else {
                const fromId = S.selectedNode;
                let newId = null;
                change((sp) => {
                  const res = dslInsertNode(sp.dsl, "icon", it.title || it.id.split(":").pop() || "圖示", {
                    idBase: "ico",
                    extra: `icon=${it.id}`,
                    afterNodeId: fromId,
                    connectFrom: fromId,
                  });
                  sp.dsl = res.dsl;
                  newId = res.id;
                });
                if (newId) {
                  S.selectedNode = newId;
                  S.picked = null;
                  S.selectedGroup = null;
                }
                closeIconPopover();
              }
            };
            grid.append(cell);
          }
        } catch (e) {
          if (my !== fetchTok) return;
          grid.innerHTML = "";
          grid.append(h("div", { class: "lf-icon-empty lf-err" }, `圖示載入失敗：${e.message}`));
        }
      }

      searchIn.oninput = () => {
        q = searchIn.value;
        clearTimeout(debounceT);
        debounceT = setTimeout(loadIcons, 180);
      };

      pop.append(head, searchIn, filterRow, grid);
      (onPick ? dlg : stageWrap).append(pop);
      iconPopEl = pop;
      renderDrawBar();
      loadIcons();
      requestAnimationFrame(() => searchIn.focus());
    }

    // ── Custom Module Creator Modal (自己增加模塊) ──
    function openModuleCreator(prefill = null) {
      closeAllPopovers();
      closeModuleCreator();

      const state = {
        kind: (prefill?.kind || "").toLowerCase().replace(/[^a-z0-9-]/g, "-") || "my-module",
        style: prefill?.style || "default",
        description: prefill?.description || "",
        tags: Array.isArray(prefill?.tags) ? prefill.tags.join(", ") : (prefill?.tags || "custom"),
        shape: prefill?.shape || "round",
        fill: prefill?.fill || "blue",
        line: prefill?.line || "blue",
        icon: prefill?.icon || "",
        iconSvg: "",
        badge: prefill?.badge || "",
        label: prefill?.label || "{{label}}",
        layers: Number(prefill?.layers) || 3,
        insertAfter: !prefill,
        saving: false,
      };

      const bg = h("div", { class: "lf-modal-bg", role: "dialog", "aria-modal": "true", "aria-label": "新增自訂模組" });
      bg.addEventListener("click", (e) => { if (e.target === bg) closeModuleCreator(); });
      const modal = h("div", { class: "lf-modal lf-modcreate" });
      wirePopoverGuard(modal, closeModuleCreator);

      const previewBox = h("div", { class: "lf-mc-preview" });
      function renderPreview() {
        const fillCss = resolveSwatchCss(state.fill, "fill") || "#dbeafe";
        const lineCss = resolveSwatchCss(state.line, "line") || "#2563eb";
        const dispLabel = (state.label || "{{label}}").replace(/\{\{label\}\}/g, state.kind || "模組");
        let shapeSvg = "";
        switch (state.shape) {
          case "rect":
            shapeSvg = `<rect x="26" y="18" width="168" height="64" rx="2" fill="${fillCss}" stroke="${lineCss}" stroke-width="2"/>`;
            break;
          case "pill":
            shapeSvg = `<rect x="26" y="18" width="168" height="64" rx="32" fill="${fillCss}" stroke="${lineCss}" stroke-width="2"/>`;
            break;
          case "trapezoid":
            shapeSvg = `<polygon points="40,18 180,18 196,82 24,82" fill="${fillCss}" stroke="${lineCss}" stroke-width="2"/>`;
            break;
          case "hexagon":
            shapeSvg = `<polygon points="44,18 176,18 196,50 176,82 44,82 24,50" fill="${fillCss}" stroke="${lineCss}" stroke-width="2"/>`;
            break;
          case "cylinder":
            shapeSvg = `<path d="M36,28 A74,10 0 1,0 184,28 L184,74 A74,10 0 1,1 36,74 Z" fill="${fillCss}" stroke="${lineCss}" stroke-width="2"/><ellipse cx="110" cy="28" rx="74" ry="10" fill="${fillCss}" stroke="${lineCss}" stroke-width="2"/>`;
            break;
          case "encoder":
            shapeSvg = `<polygon points="28,14 192,28 192,72 28,86" fill="${fillCss}" stroke="${lineCss}" stroke-width="2"/>`;
            break;
          case "decoder":
            shapeSvg = `<polygon points="28,28 192,14 192,86 28,72" fill="${fillCss}" stroke="${lineCss}" stroke-width="2"/>`;
            break;
          case "layers": {
            const n = Math.max(2, Math.min(5, state.layers || 3));
            const parts = [];
            for (let i = n - 1; i >= 0; i--) {
              const ox = 22 + i * 7, oy = 26 - i * 4;
              parts.push(`<rect x="${ox}" y="${oy}" width="152" height="58" rx="6" fill="${fillCss}" stroke="${lineCss}" stroke-width="1.8"/>`);
            }
            shapeSvg = parts.join("");
            break;
          }
          default:
            shapeSvg = `<rect x="26" y="18" width="168" height="64" rx="10" fill="${fillCss}" stroke="${lineCss}" stroke-width="2"/>`;
        }
        const badgeGlyph = state.badge === "snowflake" ? "❄" : state.badge === "flame" ? "🔥" : state.badge === "lock" ? "🔒" : "";
        const badgeSvg = badgeGlyph
          ? `<circle cx="188" cy="22" r="11" fill="#fff" stroke="${lineCss}" stroke-width="1.5"/><text x="188" y="26" text-anchor="middle" font-size="11">${badgeGlyph}</text>`
          : "";
        const iconHint = state.icon
          ? `<text x="110" y="38" text-anchor="middle" font-size="10" fill="${lineCss}" opacity="0.85">[${state.icon.split(":").pop()}]</text>`
          : "";
        const textY = state.icon ? 58 : 54;
        const safeLabel = dispLabel.replace(/[<>&]/g, (c) => ({ "<": "&lt;", ">": "&gt;", "&": "&amp;" }[c]));
        previewBox.innerHTML = `<svg viewBox="0 0 220 100" width="220" height="100">${shapeSvg}${iconHint}<text x="110" y="${textY}" text-anchor="middle" font-size="13" font-weight="600" fill="#1e293b">${safeLabel}</text>${badgeSvg}</svg>`;
      }

      const renderForm = () => {
        modal.innerHTML = "";
        const closeX = iconBtn("x", "關閉", () => closeModuleCreator(), "ico tiny");
        modal.append(h("div", { class: "lf-modal-head" },
          h("h3", {}, "新增自訂模組"),
          h("span", { class: "lf-modal-sub" }, "儲存後可重複使用"),
          closeX,
        ));

        const kindIn = h("input", { type: "text", class: "set-input", value: state.kind, placeholder: "例如：my-decoder（小寫英文與連字號）" });
        kindIn.oninput = () => { state.kind = kindIn.value.toLowerCase().replace(/[^a-z0-9-_]/g, "-"); renderPreview(); };
        const styleIn = h("input", { type: "text", class: "set-input", value: state.style, placeholder: "default" });
        styleIn.oninput = () => { state.style = styleIn.value.trim() || "default"; };
        const descIn = h("input", { type: "text", class: "set-input", value: state.description, placeholder: "簡短說明此模組用途" });
        descIn.oninput = () => { state.description = descIn.value; };
        const tagsIn = h("input", { type: "text", class: "set-input", value: state.tags, placeholder: "decoder, attention, custom" });
        tagsIn.oninput = () => { state.tags = tagsIn.value; };
        const lblIn = h("input", { type: "text", class: "set-input", value: state.label, placeholder: "{{label}}" });
        lblIn.oninput = () => { state.label = lblIn.value; renderPreview(); };

        const shapeSel = h("select", { class: "set-input", "aria-label": "基礎形狀" },
          ...CREATOR_SHAPES.map(([v, lbl]) => h("option", { value: v, selected: state.shape === v }, lbl)),
        );
        shapeSel.onchange = () => { state.shape = shapeSel.value; renderForm(); };

        const layersRow = state.shape === "layers"
          ? h("div", { class: "lf-f" },
              h("span", { class: "k" }, "層數"),
              h("span", { class: "lf-seg" }, ...[2, 3, 4, 5].map((n) =>
                h("button", { type: "button", "aria-pressed": String(state.layers === n), onclick: () => { state.layers = n; renderForm(); } }, `${n} 層`),
              )),
            )
          : null;

        const iconRow = h("div", { class: "lf-f" },
          h("span", { class: "k" }, "圖示"),
          h("button", {
            type: "button",
            class: "btn small",
            onclick: () => openIconPicker({
              mode: "pick",
              onPick: (it) => { state.icon = it.id; state.iconSvg = it.svg || ""; renderForm(); },
            }),
          }, ic("star"), state.icon ? state.icon : "選擇圖示（選填）"),
          state.icon ? h("button", { type: "button", class: "ico tiny", title: "移除圖示", onclick: () => { state.icon = ""; renderForm(); } }, ic("x")) : null,
        );

        const badgeSeg = h("span", { class: "lf-seg lf-seg-fill" }, ...CREATOR_BADGES.map(([v, lbl]) =>
          h("button", { type: "button", "aria-pressed": String(state.badge === v), onclick: () => { state.badge = v; renderForm(); } }, lbl),
        ));

        const insChk = h("input", { type: "checkbox", checked: state.insertAfter });
        insChk.onchange = () => { state.insertAfter = insChk.checked; };

        const saveBtn = h("button", {
          type: "button",
          class: "btn lf-accent-btn",
          disabled: state.saving,
          onclick: async () => {
            const slug = state.kind.trim().toLowerCase().replace(/[^a-z0-9-]+/g, "-").replace(/^-+|-+$/g, "");
            if (!slug) { toast("請輸入英文模組代號（例如 my-decoder）", { err: true }); kindIn.focus(); return; }
            const styleSlug = (state.style.trim() || "default").toLowerCase().replace(/[^a-z0-9-_]+/g, "-");
            const tags = state.tags.split(/[,，\s]+/).map((t) => t.trim()).filter(Boolean);
            state.saving = true;
            renderForm();
            try {
              const payload = {
                kind: slug,
                style: styleSlug,
                description: state.description.trim() || slug,
                tags,
                shape: state.shape,
                fill: state.fill,
                line: state.line,
                icon: state.icon || undefined,
                badge: state.badge || undefined,
                label: state.label.trim() || "{{label}}",
                layers: state.shape === "layers" ? state.layers : undefined,
              };
              const res = await post(api, "/modules", payload);
              await reloadCatalogue();
              S.rightTab = "modules";
              S.modFilter = "custom";
              buildRight();
              if (state.insertAfter) {
                let newId = null;
                change((sp) => {
                  const ins = dslInsertNode(sp.dsl, res.kind || slug, state.description.trim() || slug, {
                    extra: styleSlug !== "default" ? `style=${styleSlug}` : "",
                    afterNodeId: S.selectedNode,
                  });
                  sp.dsl = ins.dsl;
                  newId = ins.id;
                });
                if (newId) S.selectedNode = newId;
              }
              closeModuleCreator();
              toast(`已儲存自訂模組「${res.kind || slug}」`);
            } catch (e) {
              state.saving = false;
              renderForm();
              toast(`儲存失敗：${e.message}`, { err: true });
            }
          },
        }, state.saving ? "儲存中…" : "儲存到我的模組庫");

        modal.append(
          previewBox,
          h("div", { class: "lf-mc-grid2" },
            h("div", { class: "lf-modal-field" }, h("label", {}, "模組代號 (kind)"), kindIn),
            h("div", { class: "lf-modal-field" }, h("label", {}, "風格名 (style)"), styleIn),
          ),
          h("div", { class: "lf-mc-grid2" },
            h("div", { class: "lf-modal-field" }, h("label", {}, "說明"), descIn),
            h("div", { class: "lf-modal-field" }, h("label", {}, "標籤（逗號分隔）"), tagsIn),
          ),
          h("div", { class: "lf-mc-grid2" },
            h("div", { class: "lf-modal-field" }, h("label", {}, "基礎形狀"), shapeSel),
            h("div", { class: "lf-modal-field" }, h("label", {}, "預設標籤"), lblIn),
          ),
          layersRow,
          h("div", { class: "lf-pop-sec" },
            h("div", { class: "lf-pop-lbl" }, "填色"),
            buildSwatchRow(THEME_SWATCHES, state.fill, "fill", (v) => { state.fill = v; renderForm(); }),
          ),
          h("div", { class: "lf-pop-sec" },
            h("div", { class: "lf-pop-lbl" }, "外框色"),
            buildSwatchRow(THEME_SWATCHES, state.line, "line", (v) => { state.line = v; renderForm(); }),
          ),
          iconRow,
          h("div", { class: "lf-f" }, h("span", { class: "k" }, "徽章"), badgeSeg),
          h("div", { class: "lf-modal-acts" },
            h("label", { class: "lf-chart-chk", style: "margin-right:auto" }, insChk, "建立後插入畫布"),
            h("button", { type: "button", class: "btn small", onclick: () => closeModuleCreator() }, "取消"),
            saveBtn,
          ),
        );
        renderPreview();
      };

      renderForm();
      bg.append(modal);
      dlg.append(bg);
      modCreateBgEl = bg;
    }

    // ── Paper Symbol & Equation Popover (.lf-notpop) ──
    function openNotationPopover(target = null, initialTab = "symbols") {
      closeAllPopovers("notation");
      const effTarget = target ?? (S.selectedNode ? { kind: "node", id: S.selectedNode } : S.picked ? { kind: "edge", key: S.picked } : null);
      let tab = initialTab;
      let query = "";
      let regIdx = -1;

      const pop = h("div", { class: "lf-notpop", role: "dialog", "aria-label": "論文變數與公式" });
      wirePopoverGuard(pop, closeNotationPopover);

      const appendToTarget = (snippet) => {
        if (effTarget?.kind === "node") {
          const cur = dslGetNodeLabel(S.spec.dsl, effTarget.id);
          const next = cur ? `${cur} ${snippet}` : snippet;
          change((sp) => { sp.dsl = dslSetNodeLabel(sp.dsl, effTarget.id, next); });
          toast(`已插入 ${snippet} 至「${effTarget.id}」`);
        } else if (effTarget?.kind === "edge") {
          const cur = dslGetEdgeAttrs(S.spec.dsl, effTarget.key).label;
          const next = cur ? `${cur} ${snippet}` : snippet;
          change((sp) => { sp.dsl = dslSetEdgeAttr(sp.dsl, effTarget.key, "label", next); });
          toast(`已插入 ${snippet} 至箭頭標籤`);
        } else {
          toast("請先點選一個方塊或箭頭");
        }
      };

      const render = () => {
        pop.innerHTML = "";
        const entries = S.notationEntries ?? [];
        const findings = S.info?.notation_findings ?? [];
        const symbols = entries.filter((e) => !e.kind || e.kind === "symbol" || e.kind === "operator");
        const equations = entries.filter((e) => e.kind === "equation");
        const closeX = iconBtn("x", "關閉", () => closeNotationPopover(), "ico tiny");

        const targetPill = effTarget
          ? h("span", { class: "lf-nid" }, effTarget.kind === "node" ? effTarget.id : effTarget.key)
          : null;
        pop.append(h("div", { class: "lf-pop-head" }, ic("sigma"), h("h4", {}, "論文變數與公式"), targetPill, closeX));

        const tabBar = h("div", { class: "lf-not-tabs", role: "tablist" },
          ...[
            ["symbols", `變數符號 (${symbols.length})`],
            ["equations", `方程式 (${equations.length})`],
            ["check", "一致性檢查", findings.length],
          ].map(([id, lbl, badge]) => {
            const b = h("button", { type: "button", role: "tab", "aria-selected": String(tab === id), onclick: () => { tab = id; regIdx = -1; render(); } }, lbl);
            if (badge > 0) b.append(h("span", { class: "lf-db-badge" }, String(badge)));
            return b;
          }),
        );
        pop.append(tabBar);

        const body = h("div", { class: "lf-not-body" });

        if (tab === "symbols" || tab === "equations") {
          const sIn = h("input", {
            type: "search",
            class: "set-input",
            value: query,
            placeholder: tab === "symbols" ? "搜尋符號、中文意義、@id…" : "搜尋方程式、標籤、意義…",
            "aria-label": "搜尋符號或公式",
          });
          sIn.oninput = () => { query = sIn.value; renderList(); };
          const listEl = h("div", { class: "lf-not-list" });
          const renderList = () => {
            listEl.innerHTML = "";
            const q = query.trim().toLowerCase();
            const src = tab === "symbols" ? symbols : equations;
            const matched = src.filter((e) => !q
              || (e.id || "").toLowerCase().includes(q)
              || (e.latex || "").toLowerCase().includes(q)
              || (e.meaning || "").toLowerCase().includes(q)
              || (e.meaning_en || "").toLowerCase().includes(q)
              || (e.label || "").toLowerCase().includes(q)
              || (e.tags || []).some((t) => String(t).toLowerCase().includes(q)));
            if (!matched.length) {
              listEl.append(h("div", { class: "lf-icon-empty" }, src.length ? "找不到符合項目" : (tab === "symbols" ? "目前論文尚無已登錄的變數符號" : "目前論文尚無已登錄的方程式")));
              return;
            }
            for (const e of matched) {
              const row = h("div", { class: "lf-not-item" });
              if (tab === "symbols") {
                const meta = [e.unit, e.shape].filter(Boolean).join(" · ");
                row.append(
                  h("div", { class: "lf-not-main" },
                    h("div", { class: "lf-not-top" },
                      renderKatexExpr(e.latex || e.id, opts.macros ?? {}),
                      h("span", { class: "lf-not-id" }, `@${e.id}`),
                      meta ? h("span", { class: "lf-meta-pill" }, meta) : null,
                    ),
                    e.meaning ? h("div", { class: "lf-not-desc" }, e.meaning) : null,
                  ),
                  h("div", { class: "lf-not-acts" },
                    effTarget ? h("button", { type: "button", class: "btn small lf-accent-btn", onclick: () => appendToTarget(`@${e.id}`) }, "插入標籤") : null,
                    h("button", {
                      type: "button",
                      class: "btn small",
                      onclick: () => {
                        let newId = null;
                        change((sp) => {
                          const ins = dslInsertNode(sp.dsl, "box", `@${e.id}`, {
                            idBase: e.id.replace(/[^A-Za-z0-9_]/g, "_") || "var",
                            extra: `var=${e.id}`,
                            afterNodeId: S.selectedNode,
                          });
                          sp.dsl = ins.dsl;
                          newId = ins.id;
                        });
                        if (newId) S.selectedNode = newId;
                        closeNotationPopover();
                      },
                    }, "新增方塊"),
                  ),
                );
              } else {
                const eqNum = opts.labels?.[e.label] ?? opts.labels?.[e.id] ?? "?";
                const eqBadge = `Eq. (${eqNum})`;
                const uses = Array.isArray(e.uses) && e.uses.length
                  ? h("div", { class: "lf-mod-tags" }, ...e.uses.slice(0, 6).map((u) => h("span", {}, `@${u}`)))
                  : null;
                row.append(
                  h("div", { class: "lf-not-main" },
                    h("div", { class: "lf-not-top" },
                      h("span", { class: "lf-nid" }, eqBadge),
                      e.label ? h("span", { class: "lf-not-id" }, e.label) : null,
                    ),
                    h("div", { class: "lf-not-eq" }, renderKatexExpr(e.latex || "", opts.macros ?? {})),
                    e.meaning ? h("div", { class: "lf-not-desc" }, e.meaning) : null,
                    uses,
                  ),
                  h("div", { class: "lf-not-acts" },
                    h("button", {
                      type: "button",
                      class: "btn small lf-accent-btn",
                      onclick: () => {
                        const isLoss = /\\mathcal\s*\{?L\}?|\bL_/.test(e.latex || "");
                        const mod = isLoss ? "loss" : "box";
                        let newId = null;
                        change((sp) => {
                          const ins = dslInsertNode(sp.dsl, mod, `$${e.latex || e.id}$`, {
                            idBase: isLoss ? "loss" : "eq",
                            extra: `caption="${escQ(eqBadge)}"`,
                            afterNodeId: S.selectedNode,
                          });
                          sp.dsl = ins.dsl;
                          newId = ins.id;
                        });
                        if (newId) S.selectedNode = newId;
                        closeNotationPopover();
                      },
                    }, "插入公式方塊"),
                    effTarget ? h("button", { type: "button", class: "btn small", onclick: () => appendToTarget(eqNum !== "?" ? eqBadge : `$${e.latex}$`) }, "插入引用") : null,
                  ),
                );
              }
              listEl.append(row);
            }
          };
          renderList();
          body.append(sIn, listEl);
        } else {
          // Tab 3: Consistency check
          if (!findings.length) {
            body.append(h("div", { class: "lf-icon-empty" }, "目前沒有符號檢查提示"));
          } else {
            const listEl = h("div", { class: "lf-not-list" });
            findings.forEach((f, idx) => {
              const sev = notationGrade(f);
              const tags = { use_registered: "已有符號", unknown_ref: "找不到變數", unregistered_symbol: "未登錄", unknown_param: "參數", loss_style: "損失函數", hardcoded_reference: "交叉引用", spelling_variants: "拼寫" };
              const item = h("div", { class: `lf-not-finding ${sev}` });
              const headRow = h("div", { class: "lf-not-top" },
                h("span", { class: `lf-qtag ${sev}`, title: f.code }, tags[f.code] || "檢查"),
                f.node ? h("button", {
                  type: "button",
                  class: "lf-nid lf-nid-btn",
                  title: "在畫布上選取此方塊",
                  onclick: () => locateNode(f.node),
                }, f.node) : null,
              );
              const msgEl = h("div", { class: "lf-not-desc" }, f.message);
              const actRow = h("div", { class: "lf-not-acts" });

              if (f.code === "use_registered" && f.node) {
                const sugId = (String(f.suggestion || "").match(/@([A-Za-z_][\w-.:]*)/) || String(f.message || "").match(/@([A-Za-z_][\w-.:]*)/))?.[1];
                const rawLatex = String(f.message || "").match(/\$([^$]+)\$/)?.[1];
                if (sugId) {
                  actRow.append(h("button", {
                    type: "button",
                    class: "btn small lf-accent-btn",
                    onclick: () => {
                      const cur = dslGetNodeLabel(S.spec.dsl, f.node);
                      const next = bindRegistered(cur, rawLatex, sugId);
                      if (next === cur) {
                        toast("找不到可安全替換的原公式，請核對方塊標籤。", { err: true });
                        return;
                      }
                      closeNotationPopover();
                      change((sp) => { sp.dsl = dslSetNodeLabel(sp.dsl, f.node, next); });
                      toast("已套用 @" + sugId);
                    },
                  }, `套用 @${sugId}`));
                }
              }

              if (f.code === "unregistered_symbol" && typeof opts.registerNotation === "function") {
                const rawLatex = String(f.message || "").match(/\$([^$]+)\$/)?.[1] || String(f.suggestion || "").replace(/^\$|\$$/g, "");
                actRow.append(h("button", {
                  type: "button",
                  class: "btn small lf-accent-btn",
                  onclick: () => { regIdx = regIdx === idx ? -1 : idx; render(); },
                }, "加入論文變數表"));
                if (regIdx === idx) {
                  const defaultId = (rawLatex || "sym").replace(/\\/g, "").replace(/[^A-Za-z0-9]+/g, "_").replace(/^_+|_+$/g, "").toLowerCase() || "sym";
                  const idIn = h("input", { type: "text", class: "set-input", value: defaultId, placeholder: "變數 id（英文）" });
                  const meanIn = h("input", { type: "text", class: "set-input", placeholder: "輸入簡短中文意義…" });
                  const okB = h("button", {
                    type: "button",
                    class: "btn small lf-accent-btn",
                    onclick: async () => {
                      const id = idIn.value.trim();
                      if (!id) { toast("請輸入變數 id", { err: true }); return; }
                      okB.disabled = true;
                      try {
                        const res = await opts.registerNotation({ id, kind: "symbol", latex: rawLatex, meaning: meanIn.value.trim() });
                        const finalId = res?.id || id;
                        if (f.node && rawLatex) {
                          const cur = dslGetNodeLabel(S.spec.dsl, f.node);
                          const next = bindRegistered(cur, rawLatex, finalId);
                          if (next !== cur) change((sp) => { sp.dsl = dslSetNodeLabel(sp.dsl, f.node, next); });
                        }
                        await loadNotation(true);
                        regIdx = -1;
                        draw();
                        render();
                        toast(`已登錄 @${finalId} 至論文變數表`);
                      } catch (e) {
                        okB.disabled = false;
                        toast(`登錄失敗：${e.message}`, { err: true });
                      }
                    },
                  }, "儲存");
                  item.append(headRow, msgEl, actRow, h("div", { class: "lf-not-regform" }, idIn, meanIn, okB));
                  listEl.append(item);
                  return;
                }
              }

              item.append(headRow, msgEl);
              if (actRow.childElementCount) item.append(actRow);
              listEl.append(item);
            });
            body.append(listEl);
          }
        }
        pop.append(body);

        if (typeof opts.openNotation === "function") {
          pop.append(h("div", { class: "lf-pop-acts" },
            h("button", {
              type: "button",
              class: "btn small",
              onclick: () => { closeNotationPopover(); opts.openNotation(); },
            }, ic("external"), "開啟論文完整符號表 ↗"),
          ));
        }
      };

      stageWrap.append(pop);
      notPopEl = pop;
      renderDrawBar();
      render();
      if (!S.notationEntries) {
        loadNotation(true).then(() => { if (notPopEl === pop) render(); });
      }
    }

    // ── floating block / edge / group inspector bar ──
    function photoButton(id) {
      if (opts.target !== "paper") return null;
      const slots = photoPlaces(sheet, S.spec.dsl).filter(p => p.id === id)
        .sort((a,b) => Number(a.slot) - Number(b.slot));
      if (!slots.length) return null;
      const count = slots.filter(s => photos[s.key]).length;
      return h("button", { type:"button", class:"btn small lf-photo-open", title:"逐格替換示意圖", onclick() {
        const pending = { ...photos };
        const grid = h("div", { class:"lf-photo-grid" });
        grid.style.setProperty("--photo-cols", photoColumns(slots));
        const status = h("small",{ role:"status" }, "請使用去識別化影像。只存入本機稿件和匯出圖，保留原比例。");
        const panel = h("dialog",{ class:"lf-photo-panel", "aria-label":"替換影像" });
        panel.onclose = () => panel.remove();
        panel.onkeydown = (e) => e.stopPropagation();
        const done = h("button", { type:"button", class:"btn small", onclick() {
          if (JSON.stringify(pending) !== JSON.stringify(photos)) {
            pushHistory(JSON.stringify(S.spec));
            photos = pending;
            paint();
          }
          panel.close();
        }}, "套用");
        const paint = () => {
          if (S.info?.svg) { sheet.innerHTML = S.info.svg; bindPhotos(sheet,S.spec.dsl,photos); fitSvg(); }
          updateNodeBar();
        };
        function draw() {
          grid.replaceChildren();
          for (const [i,s] of slots.entries()) {
            const picker = h("input",{ type:"file", accept:"image/png,image/jpeg", multiple:true, hidden:true });
            picker.onchange = async () => {
              const files = [...picker.files]; picker.value = "";
              if (!files.length) return;
              if (files.length > slots.length - i) { status.textContent = "從此格開始沒有足夠的位置。"; return; }
              grid.inert = true; done.disabled = true;
              try {
                const next = { ...pending };
                for (const [j,file] of files.entries()) next[slots[i+j].key] = await privatePhoto(file);
                if (JSON.stringify(next).length > 20 * 1024 * 1024) throw Error("此圖所有影像合計超過上限。");
                Object.assign(pending, next);
                status.textContent = "已放入 "+files.length+" 張，按套用確認。";
                draw();
              } catch(e) { status.textContent = e.message; }
              finally { grid.inert = false; done.disabled = false; }
            };
            const src = pending[s.key];
            const edit = h("button",{ type:"button", class:"lf-photo-choose", "aria-label":"選擇第 "+s.slot+" 格影像", onclick:() => picker.click() },
              src ? h("img",{src,alt:""}) : h("span",{},"＋"), h("small",{},s.slot));
            grid.append(h("div",{}, picker,edit, src && h("button",{ type:"button",class:"ghost",onclick(){ delete pending[s.key];draw(); }, title:"還原示意圖" },"還原")));
          }
        }
        draw();
        panel.append(h("strong",{}, "替換影像 · "+(S.info?.geom?.nodes?.find(n=>n.id===id)?.label || id)),grid,status,
          h("footer",{},h("button",{type:"button",class:"ghost",onclick:()=>panel.close()},"取消"), done));
        dlg.append(panel); panel.showModal();
      }}, "影像 "+count+"/"+slots.length);
    }

    function updateNodeBar() {
      // A click changes selection without requesting a fresh preview. Don't
      // replace an open module search, source editor or assistant mid-task.
      if (!S.assist && !S.spec.timeline && S.rightTab === "style" &&
          S.styleTarget !== (styleTarget(S)?.key ?? "")) {
        buildRight();
      }
      if (S.spec.timeline) {
        nodeBar.hidden = true;
        nodeBar.innerHTML = "";
        closeAllPopovers();
        return;
      }

      // 0) Floating Group Inspector Bar when a panel/region is selected
      if (S.selectedGroup) {
        const g = (S.info?.geom?.groups ?? []).find((x) => x.id === S.selectedGroup);
        if (!g) {
          nodeBar.hidden = true;
          nodeBar.innerHTML = "";
          return;
        }
        closeChartPopover();
        nodeBar.hidden = false;
        nodeBar.innerHTML = "";
        const attrs = dslGetPanelAttrs(S.spec.dsl, g.id);
        const titleIn = h("input", {
          type: "text",
          class: "set-input lf-grpttl",
          value: attrs.title || g.title || "",
          placeholder: "群組標題…",
          "aria-label": "群組標題",
        });
        const commitTitle = () => {
          const next = titleIn.value.trim();
          if (next === (attrs.title || "")) return;
          change((sp) => { sp.dsl = dslSetPanelTitle(sp.dsl, g.id, next); });
        };
        onEnter(titleIn, () => { commitTitle(); titleIn.blur(); });
        titleIn.onblur = commitTitle;

        const tintCss = resolveSwatchCss(attrs.tint || g.tint, "fill");
        const tintBtn = h("button", {
          type: "button",
          class: "btn small",
          title: "群組底色 (tint)",
          onclick: () => {
            if (stylePopEl) closeStylePopover();
            else openGroupTintPopover(g.id);
          },
        }, h("span", { class: "lf-dot-ind", style: tintCss ? `background:${tintCss}` : "" }), "底色");

        const curLine = attrs.line || g.line || "solid";
        const lineSeg = h("span", { class: "lf-seg" }, ...NODE_DASHES.map(([v, lbl]) =>
          h("button", {
            type: "button",
            "aria-pressed": String(curLine === v),
            onclick: () => change((sp) => { sp.dsl = dslSetPanelAttr(sp.dsl, g.id, "line", v); }),
          }, lbl),
        ));

        const roundBtn = h("button", {
          type: "button",
          class: "btn small",
          "aria-pressed": String(Boolean(attrs.round)),
          title: "圓角外框",
          onclick: () => change((sp) => { sp.dsl = dslSetPanelAttr(sp.dsl, g.id, "round", !attrs.round); }),
        }, "圓角");

        const hasMoved = (g.members ?? []).some((mid) => Boolean(S.spec.place?.[mid]));
        const resetBtn = hasMoved
          ? h("button", {
              type: "button",
              class: "btn small",
              title: "重設群組內所有方塊的手動位置",
              onclick: () => change((sp) => {
                if (!sp.place) return;
                for (const mid of g.members ?? []) delete sp.place[mid];
                if (!Object.keys(sp.place).length) delete sp.place;
              }),
            }, "歸位")
          : null;

        const closeX = iconBtn("x", "取消選取", () => {
          S.selectedGroup = null;
          closeStylePopover();
          renderHands();
          updateNodeBar();
        }, "ico tiny");

        nodeBar.append(...[
          h("span", { class: "lf-nid", title: `群組：${g.id}` }, g.id),
          titleIn,
          tintBtn,
          lineSeg,
          roundBtn,
          resetBtn,
          closeX,
        ].filter(Boolean));
        return;
      }

      // 1) Floating Edge Inspector Bar when an arrow is selected
      if (S.picked) {
        const edge = (S.info?.geom?.edges ?? []).find((e) => e.key === S.picked);
        if (!edge) {
          nodeBar.hidden = true;
          nodeBar.innerHTML = "";
          return;
        }
        closeChartPopover();
        nodeBar.hidden = false;
        nodeBar.innerHTML = "";

        const attrs = dslGetEdgeAttrs(S.spec.dsl, edge.key);
        const curLabel = attrs.label || edge.label || "";
        const lblIn = h("input", {
          type: "text",
          class: "set-input lf-edgelbl",
          value: curLabel,
          placeholder: "箭頭文字（支援 $...$ / @id）",
          "aria-label": "箭頭文字",
        });
        const commitEdgeLabel = () => {
          const next = lblIn.value.trim();
          if (next === (attrs.label || "")) return;
          change((sp) => { sp.dsl = dslSetEdgeAttr(sp.dsl, edge.key, "label", next); });
        };
        onEnter(lblIn, () => { commitEdgeLabel(); lblIn.blur(); });
        lblIn.onblur = commitEdgeLabel;

        const symBtn = h("button", {
          type: "button",
          class: "btn small",
          title: "插入論文變數或公式至箭頭文字",
          onclick: () => openNotationPopover({ kind: "edge", key: edge.key }),
        }, ic("sigma"));

        const curved = isEdgeCurved(edge.key);
        const curveBtn = h("button", {
          type: "button",
          class: "btn small",
          "aria-pressed": String(curved),
          title: curved ? "切換為直角折線" : "切換為平滑曲線",
          onclick: () => toggleEdgeCurve(edge.key),
        }, ic(curved ? "curve" : "line"), curved ? "曲線" : "直線");

        const edgeColCss = resolveSwatchCss(attrs.color || edge.color, "line") || "#475569";
        const edgeDashSvg = DASH_SVG[attrs.dash || edge.dash || "solid"] ?? "";
        const dashPreview = h("span", { class: "lf-edge-prev", "aria-hidden": "true" });
        dashPreview.innerHTML = `<svg viewBox="0 0 20 8" width="20" height="8"><line x1="1" y1="4" x2="19" y2="4" stroke="${edgeColCss}" stroke-width="2" stroke-dasharray="${edgeDashSvg}"/></svg>`;
        const styleBtn = h("button", {
          type: "button",
          class: "btn small",
          "aria-pressed": String(Boolean(stylePopEl)),
          title: "線條顏色、深淺、線型與粗細",
          onclick: () => {
            if (stylePopEl) closeStylePopover();
            else openEdgeStylePopover(edge.key);
          },
        }, dashPreview, "線條樣式");

        const revBtn = h("button", {
          type: "button",
          class: "btn small",
          title: "反轉箭頭方向",
          onclick: () => reverseEdge(edge.key),
        }, "反轉");
        const hasManual = Boolean(S.spec.ends?.[edge.key]);
        const resetBtn = hasManual
          ? h("button", {
              type: "button",
              class: "btn small",
              title: "重設手動接點、轉彎與文字位移",
              onclick: () => resetEdgeEnds(edge.key),
            }, "歸位")
          : null;
        const delBtn = h("button", {
          type: "button",
          class: "btn small danger",
          title: "刪除此箭頭 (⌫)",
          onclick: () => deleteEdge(edge.key),
        }, "刪除");
        const closeX = iconBtn("x", "取消選取", () => { S.picked = null; closeStylePopover(); renderHands(); updateNodeBar(); refreshModDrawerHint(); }, "ico tiny");
        nodeBar.append(...[
          h("span", { class: "lf-nid", title: `箭頭：${edge.key}` }, `${edge.from} → ${edge.to}`),
          lblIn,
          symBtn,
          curveBtn,
          styleBtn,
          revBtn,
          resetBtn,
          h("span", { class: "lf-bar-sep" }),
          delBtn,
          closeX,
        ].filter(Boolean));
        return;
      }

      // 2) Floating Node Inspector Bar when a block is selected
      const id = S.selectedNode;
      const node = id ? (S.info?.nodes ?? []).find((n) => n.id === id) : null;
      if (!node) {
        nodeBar.hidden = true;
        nodeBar.innerHTML = "";
        closeChartPopover();
        return;
      }
      if (chartPopEl && node.module !== "chart") closeChartPopover();
      nodeBar.hidden = false;
      nodeBar.innerHTML = "";

      const params = dslGetNodeParams(S.spec.dsl, id);
      const lblIn = h("textarea", {
        class: "set-input lf-nodelbl",
        rows: "1",
        value: labelToEdit(node.label ?? ""),
        "aria-label": "方塊文字（Enter 送出，Shift+Enter 換行）",
        placeholder: "標籤文字（Shift+Enter 換行）",
        title: "Enter 送出 · Shift+Enter 換行",
      });
      const autoGrow = () => {
        lblIn.style.height = "auto";
        lblIn.style.height = `${Math.min(64, Math.max(28, lblIn.scrollHeight))}px`;
      };
      const commitLabel = () => {
        const next = editToLabel(lblIn.value);
        if (next === (node.label ?? "")) return;
        change((sp) => { sp.dsl = dslSetNodeLabel(sp.dsl, id, next); });
      };
      onEnter(lblIn, () => { commitLabel(); lblIn.blur(); }, { shiftNewline: true });
      lblIn.oninput = autoGrow;
      lblIn.addEventListener("keydown", (e) => {
        if (e.key === "Escape" && !e.isComposing && e.keyCode !== 229) {
          e.stopPropagation();
          S.selectedNode = null;
          closeAllPopovers();
          renderHands();
          updateNodeBar();
          refreshModDrawerHint();
        }
      });
      lblIn.onblur = commitLabel;

      const mods = S.cat?.modules ?? [];
      const builtins = mods.filter((m) => m.builtin);
      const customs = mods.filter((m) => !m.builtin);
      const modSel = h("select", { class: "set-input", "aria-label": "方塊種類" });
      const addGroup = (label, list) => {
        if (!list.length) return;
        const og = h("optgroup", { label });
        for (const m of list) {
          const loc = BUILTIN_MOD_INFO[m.kind];
          og.append(h("option", { value: m.kind, selected: m.kind === node.module }, loc ? `${loc.name} (${m.kind})` : m.kind));
        }
        modSel.append(og);
      };
      if (!mods.some((m) => m.kind === node.module)) modSel.append(h("option", { value: node.module, selected: true }, node.module));
      addGroup("常用內建", builtins);
      addGroup("自訂積木", customs);
      modSel.onchange = () => {
        if (modSel.value && modSel.value !== node.module) {
          if (modSel.value !== "chart") closeChartPopover();
          change((sp) => { sp.dsl = dslSetNodeModule(sp.dsl, id, modSel.value); });
        }
      };

      const fillInd = resolveSwatchCss(params.fill, "fill");
      const lineInd = resolveSwatchCss(params.line, "line");
      const styleBtn = h("button", {
        type: "button",
        class: "btn small",
        "aria-pressed": String(Boolean(stylePopEl)),
        title: "填色、外框、形狀、字體與透明度",
        onclick: () => {
          if (stylePopEl) closeStylePopover();
          else openNodeStylePopover(id);
        },
      },
        fillInd || lineInd
          ? h("span", { class: "lf-dot-ind", style: `background:${fillInd || "transparent"};border-color:${lineInd || "currentColor"}` })
          : ic("palette"),
        "外觀樣式",
      );

      const iconSwapBtn = node.module === "icon"
        ? h("button", {
            type: "button",
            class: "btn small lf-accent-btn",
            title: "更換圖示",
            onclick: () => openIconPicker({ mode: "swap", nodeId: id }),
          }, ic("star"), "圖示")
        : null;

      const chartBtn = node.module === "chart"
        ? h("button", {
            type: "button",
            class: "btn small lf-accent-btn",
            title: "開啟統計圖表數據編輯器",
            onclick: () => {
              if (chartPopEl) closeChartPopover();
              else openChartPopover(id);
            },
          }, ic("chart"), "圖表數據")
        : null;

      const symBtn = h("button", {
        type: "button",
        class: "btn small",
        title: "插入論文變數或公式",
        onclick: () => openNotationPopover({ kind: "node", id }),
      }, ic("sigma"), "變數");

      const resetBtn = S.spec.place?.[id]
        ? h("button", { type: "button", class: "btn small", title: "放回自動排版位置", onclick: () => resetNodePos(id) }, "歸位")
        : null;

      const delBtn = h("button", { type: "button", class: "btn small danger", title: "刪除此方塊與連線 (⌫)", onclick: () => deleteNode(id) }, "刪除");

      const closeX = iconBtn("x", "取消選取", () => { S.selectedNode = null; closeAllPopovers(); renderHands(); updateNodeBar(); refreshModDrawerHint(); }, "ico tiny");
      nodeBar.append(...[
        h("span", { class: "lf-nid", title: `節點 id：${id}` }, id),
        lblIn,
        photoButton(id),
        modSel,
        styleBtn,
        iconSwapBtn,
        chartBtn,
        symBtn,
        resetBtn,
        delBtn,
        closeX,
      ].filter(Boolean));
      requestAnimationFrame(autoGrow);
    }

    // ── hands on the figure (100% client-side overlay; zero preview roundtrip on selection!) ──
    const SVGNS = "http://www.w3.org/2000/svg";
    const sv = (tag, attrs = {}) => { const e = document.createElementNS(SVGNS, tag); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v); return e; };

    // The hit layer is rebuilt after selection. Browsers cannot deliver
    // dblclick when the two pointer-ups hit different DOM elements.
    let lastBlockClick;
    function renderHands() {
      const svg = sheet.firstElementChild;
      const geom = S.info?.geom;
      if (!svg || svg.tagName.toLowerCase() !== "svg" || !geom) return;
      svg.querySelector(".lf-hands")?.remove();

      const vb = svg.viewBox.baseVal;
      const unit = () => vb.width / Math.max(1, svg.getBoundingClientRect().width);
      const clientToSvg = (cx, cy) => {
        const rc = svg.getBoundingClientRect();
        return [
          vb.x + ((cx - rc.left) / Math.max(1, rc.width)) * vb.width,
          vb.y + ((cy - rc.top) / Math.max(1, rc.height)) * vb.height,
        ];
      };
      const layer = sv("g", { class: "lf-hands" });
      svg.append(layer);
      const nodeOf = (id) => geom.nodes.find((n) => n.id === id);

      // Compute rendered node bounding boxes once (shared by hitboxes, snap guides & port drops)
      const nodeBBoxes = new Map();
      for (const el of svg.querySelectorAll("[data-node-id]")) {
        const nid = el.getAttribute("data-node-id");
        if (!nid || typeof el.getBBox !== "function") continue;
        try {
          const bb = el.getBBox();
          if (bb && bb.width > 0 && bb.height > 0) nodeBBoxes.set(nid, [bb.x, bb.y, bb.width, bb.height]);
        } catch {}
      }
      const rectOf = (n) => nodeBBoxes.get(n.id) ?? n.rect;

      // Smart alignment snap helper (DeckCraft snap_edges pattern)
      const guideLayer = sv("g", { class: "lf-guides" });
      function clearGuides() { guideLayer.innerHTML = ""; }
      function computeSnap(dragRect, excludeIds, tol, bypass) {
        clearGuides();
        if (bypass) return [0, 0];
        const [dx0, dy0, dw, dh] = dragRect;
        const dragXs = [dx0, dx0 + dw / 2, dx0 + dw];
        const dragYs = [dy0, dy0 + dh / 2, dy0 + dh];
        const sibs = geom.nodes.filter((m) => !excludeIds.has(m.id)).map((m) => rectOf(m));
        let bestDx = 0, bestXDist = tol + 1e-6, snapXVal = null;
        let bestDy = 0, bestYDist = tol + 1e-6, snapYVal = null;
        for (const [sx, sy, sw, sh] of sibs) {
          const sXs = [sx, sx + sw / 2, sx + sw];
          const sYs = [sy, sy + sh / 2, sy + sh];
          for (const a of dragXs) {
            for (const b of sXs) {
              const dist = Math.abs(b - a);
              if (dist < bestXDist) { bestXDist = dist; bestDx = b - a; snapXVal = b; }
            }
          }
          for (const a of dragYs) {
            for (const b of sYs) {
              const dist = Math.abs(b - a);
              if (dist < bestYDist) { bestYDist = dist; bestDy = b - a; snapYVal = b; }
            }
          }
        }
        const pad = 10 * Math.max(0.7, unit());
        const fx0 = dx0 + bestDx, fy0 = dy0 + bestDy;
        if (snapXVal !== null) {
          let yMin = fy0, yMax = fy0 + dh;
          for (const [sx, sy, sw, sh] of sibs) {
            if ([sx, sx + sw / 2, sx + sw].some((v) => Math.abs(v - snapXVal) < 0.6)) {
              yMin = Math.min(yMin, sy);
              yMax = Math.max(yMax, sy + sh);
            }
          }
          guideLayer.append(sv("line", { x1: snapXVal, y1: yMin - pad, x2: snapXVal, y2: yMax + pad, class: "lf-guide" }));
        }
        if (snapYVal !== null) {
          let xMin = fx0, xMax = fx0 + dw;
          for (const [sx, sy, sw, sh] of sibs) {
            if ([sy, sy + sh / 2, sy + sh].some((v) => Math.abs(v - snapYVal) < 0.6)) {
              xMin = Math.min(xMin, sx);
              xMax = Math.max(xMax, sx + sw);
            }
          }
          guideLayer.append(sv("line", { x1: xMin - pad, y1: snapYVal, x2: xMax + pad, y2: snapYVal, class: "lf-guide" }));
        }
        if (guideLayer.childElementCount && !guideLayer.isConnected) layer.append(guideLayer);
        return [snapXVal !== null ? bestDx : 0, snapYVal !== null ? bestDy : 0];
      }

      // Background click clears selection client-side (bind once per svg instance)
      if (!svg._lfBgBound) {
        svg._lfBgBound = true;
        svg.addEventListener("click", () => {
          closeCtxMenu();
          closeAllPopovers();
          if (S.connectMode && S.connectFrom) {
            S.connectFrom = null;
            renderDrawBar();
            renderHands();
            return;
          }
          if (S.picked || S.selectedNode || S.selectedGroup) {
            S.picked = null;
            S.selectedNode = null;
            S.selectedGroup = null;
            renderHands();
            updateNodeBar();
            refreshModDrawerHint();
          }
        });
      }

      // Lines: cubic Bezier curve hitbox when e.curve is present, polyline fallback otherwise
      function edgePathD(e) {
        if (Array.isArray(e.curve) && e.curve.length === 4) {
          const [p0, p1, p2, p3] = e.curve;
          return `M${p0[0]} ${p0[1]} C${p1[0]} ${p1[1]}, ${p2[0]} ${p2[1]}, ${p3[0]} ${p3[1]}`;
        }
        if (Array.isArray(e.curve) && e.curve.length >= 2) {
          return e.curve.map((p, i) => `${i ? "L" : "M"}${p[0]} ${p[1]}`).join(" ");
        }
        if (e.points?.length) {
          return e.points.map((p, i) => `${i ? "L" : "M"}${p[0]} ${p[1]}`).join(" ");
        }
        return "";
      }

      for (const e of geom.edges) {
        const d = e.key ? edgePathD(e) : "";
        if (!d) continue;
        const on = S.picked === e.key;
        const hit = sv("path", { d, class: `lf-line${on ? " on" : ""}` });
        hit.addEventListener("click", (ev) => {
          ev.stopPropagation();
          closeCtxMenu();
          closeAllPopovers();
          S.picked = S.picked === e.key ? null : e.key;
          S.selectedNode = null;
          S.selectedGroup = null;
          renderHands();
          updateNodeBar();
          refreshModDrawerHint();
        });
        hit.addEventListener("dblclick", (ev) => {
          ev.stopPropagation();
          S.picked = null;
          resetEdgeEnds(e.key);
        });
        hit.addEventListener("contextmenu", (ev) => {
          S.picked = e.key;
          S.selectedNode = null;
          S.selectedGroup = null;
          closeAllPopovers();
          renderHands();
          updateNodeBar();
          refreshModDrawerHint();
          const curved = isEdgeCurved(e.key);
          const hasLabelOff = Array.isArray(S.spec.ends?.[e.key]?.label_offset);
          openContextMenu(ev, [
            { icon: "pen", label: "編輯箭頭文字", run: () => { const inp = nodeBar.querySelector(".lf-edgelbl"); inp?.focus(); inp?.select(); } },
            { icon: "palette", label: "線條樣式…", run: () => openEdgeStylePopover(e.key) },
            { icon: curved ? "line" : "curve", label: curved ? "切換為直線" : "切換為曲線", run: () => toggleEdgeCurve(e.key) },
            { icon: "refresh", label: "反轉方向", run: () => reverseEdge(e.key) },
            ...(hasLabelOff ? [{ icon: "target", label: "重設文字位置", run: () => change((sp) => {
              if (!sp.ends?.[e.key]) return;
              delete sp.ends[e.key].label_offset;
              if (!Object.keys(sp.ends[e.key]).length) delete sp.ends[e.key];
              if (!Object.keys(sp.ends).length) delete sp.ends;
            }) }] : []),
            { icon: "target", label: "歸位", disabled: !S.spec.ends?.[e.key], run: () => resetEdgeEnds(e.key) },
            "-",
            { icon: "trash", label: "刪除箭頭", kbd: "⌫", run: () => deleteEdge(e.key) },
          ]);
        });
        layer.append(hit);
        if (on) layer.append(sv("path", { d, class: "lf-line-hi" }));
      }

      // Draggable edge labels (when geom.edges[].label_rect is provided)
      for (const e of geom.edges) {
        if (!e.key || !Array.isArray(e.label_rect) || e.label_rect.length < 4) continue;
        const [lx, ly, lw, lh] = e.label_rect;
        if (!(lw > 0 && lh > 0)) continue;
        const pad = 2.5 * Math.max(0.7, unit());
        const lblRect = sv("rect", {
          x: lx - pad,
          y: ly - pad,
          width: lw + pad * 2,
          height: lh + pad * 2,
          rx: 3,
          class: `lf-edge-lbl-handle${S.picked === e.key ? " selected" : ""}`,
        });
        lblRect.append(sv("title", {}, "拖曳移動線段文字（連按兩下歸位）"));
        lblRect.addEventListener("click", (ev) => ev.stopPropagation());
        lblRect.addEventListener("pointerdown", (ev) => {
          if (ev.button !== 0 || spaceHeld) return;
          ev.preventDefault();
          ev.stopPropagation();
          clearSelection();
          try { lblRect.setPointerCapture(ev.pointerId); } catch {}
          const start = [ev.clientX, ev.clientY], k = unit();
          const ghost = sv("rect", { x: lx, y: ly, width: lw, height: lh, rx: 3, class: "lf-ghost" });
          let rawD = [0, 0];
          const move = (m) => {
            rawD = [(m.clientX - start[0]) * k, (m.clientY - start[1]) * k];
            if (Math.hypot(...rawD) <= 2 * k) return;
            if (!ghost.isConnected) layer.append(ghost);
            ghost.setAttribute("x", lx + rawD[0]);
            ghost.setAttribute("y", ly + rawD[1]);
          };
          const up = () => {
            lblRect.removeEventListener("pointermove", move);
            lblRect.removeEventListener("pointerup", up);
            lblRect.removeEventListener("pointercancel", up);
            ghost.remove();
            if (Math.hypot(...rawD) <= 2 * k) {
              S.picked = e.key;
              S.selectedNode = null;
              S.selectedGroup = null;
              closeAllPopovers();
              renderHands();
              updateNodeBar();
              requestAnimationFrame(() => {
                const inp = nodeBar.querySelector(".lf-edgelbl");
                inp?.focus();
                inp?.select();
              });
              return;
            }
            const sc = geom.scale || 1;
            const dx = Math.round((rawD[0] / sc) * 10) / 10;
            const dy = Math.round((rawD[1] / sc) * 10) / 10;
            change((sp) => {
              const prev = sp.ends?.[e.key] ?? {};
              const was = Array.isArray(prev.label_offset) ? prev.label_offset : [0, 0];
              sp.ends = {
                ...(sp.ends ?? {}),
                [e.key]: {
                  ...prev,
                  label_offset: [Math.round((was[0] + dx) * 10) / 10, Math.round((was[1] + dy) * 10) / 10],
                },
              };
            });
          };
          lblRect.addEventListener("pointermove", move);
          lblRect.addEventListener("pointerup", up);
          lblRect.addEventListener("pointercancel", up);
        });
        lblRect.addEventListener("dblclick", (ev) => {
          ev.stopPropagation();
          change((sp) => {
            if (!sp.ends?.[e.key]) return;
            delete sp.ends[e.key].label_offset;
            if (!Object.keys(sp.ends[e.key]).length) delete sp.ends[e.key];
            if (!Object.keys(sp.ends).length) delete sp.ends;
          });
        });
        layer.append(lblRect);
      }

      // Groups (region / panel frames): click top bar to edit style/title, drag to move all member blocks
      for (const g of geom.groups ?? []) {
        const [gx, gy, gw, gh] = g.rect;
        const gSel = S.selectedGroup === g.id;
        if (gSel) {
          layer.append(sv("rect", { x: gx, y: gy, width: gw, height: gh, rx: 4, class: "lf-group-outline" }));
        }
        const barH = Math.max(18 * Math.max(0.7, unit()), g.title_rect ? g.title_rect[3] + 8 : 22);
        const hy = g.title_rect ? Math.min(gy, g.title_rect[1] - 2) : gy;
        const handle = sv("rect", { x: gx, y: hy, width: gw, height: Math.min(barH, gh), class: `lf-group-handle${gSel ? " selected" : ""}` });
        handle.append(sv("title", {}, `點擊編輯群組「${g.title || g.id}」，拖曳移動整組（連按兩下歸位）`));
        handle.addEventListener("click", (ev) => ev.stopPropagation());
        handle.addEventListener("pointerdown", (ev) => {
          if (ev.button !== 0 || spaceHeld) return;
          ev.preventDefault();
          ev.stopPropagation();
          clearSelection();
          try { handle.setPointerCapture(ev.pointerId); } catch {}
          const start = [ev.clientX, ev.clientY], k = unit();
          const snapTol = 5 * Math.max(0.7, k);
          const exclude = new Set(g.members ?? []);
          const ghost = sv("rect", { x: gx, y: gy, width: gw, height: gh, class: "lf-ghost" });
          let rawD = [0, 0], snappedD = [0, 0];
          const move = (m) => {
            rawD = [(m.clientX - start[0]) * k, (m.clientY - start[1]) * k];
            if (Math.hypot(...rawD) <= 2 * k) return;
            if (!ghost.isConnected) layer.append(ghost);
            const [sdx, sdy] = computeSnap([gx + rawD[0], gy + rawD[1], gw, gh], exclude, snapTol, m.metaKey);
            snappedD = [rawD[0] + sdx, rawD[1] + sdy];
            ghost.setAttribute("x", gx + snappedD[0]);
            ghost.setAttribute("y", gy + snappedD[1]);
          };
          const up = () => {
            handle.removeEventListener("pointermove", move);
            handle.removeEventListener("pointerup", up);
            handle.removeEventListener("pointercancel", up);
            ghost.remove();
            clearGuides();
            guideLayer.remove();
            if (Math.hypot(...rawD) <= 2 * k) {
              closeAllPopovers();
              S.selectedGroup = S.selectedGroup === g.id ? null : g.id;
              S.selectedNode = null;
              S.picked = null;
              renderHands();
              updateNodeBar();
              refreshModDrawerHint();
              return;
            }
            const sc = geom.scale || 1;
            const dx = Math.round((snappedD[0] / sc) * 10) / 10;
            const dy = Math.round((snappedD[1] / sc) * 10) / 10;
            change((sp) => {
              sp.place = { ...(sp.place ?? {}) };
              for (const mid of g.members ?? []) {
                const was = sp.place[mid] ?? [0, 0];
                sp.place[mid] = [Math.round((was[0] + dx) * 10) / 10, Math.round((was[1] + dy) * 10) / 10];
              }
            });
          };
          handle.addEventListener("pointermove", move);
          handle.addEventListener("pointerup", up);
          handle.addEventListener("pointercancel", up);
        });
        handle.addEventListener("dblclick", (ev) => {
          ev.stopPropagation();
          change((sp) => {
            if (!sp.place) return;
            for (const mid of g.members ?? []) delete sp.place[mid];
            if (!Object.keys(sp.place).length) delete sp.place;
          });
        });
        layer.append(handle);
      }

      // Blocks + visual port-to-port connection handles
      const blockEls = new Map();
      const screen = layer.getScreenCTM();
      const pixel = screen && Math.hypot(screen.a, screen.b) > 0
        ? 1 / Math.hypot(screen.a, screen.b) : unit();
      for (const n of geom.nodes) {
        const [x, y, w, hh] = rectOf(n);
        const moved = !!S.spec.place?.[n.id];
        const sel = S.selectedNode === n.id;
        const isConnSrc = S.connectMode && S.connectFrom === n.id;
        const nodeG = sv("g", { class: `lf-node-g${sel ? " selected" : ""}`, "data-nid": n.id });
        const box = sv("rect", { x, y, width: w, height: hh, class: `lf-block${moved ? " moved" : ""}${sel ? " selected" : ""}${isConnSrc ? " lf-conn-src" : ""}` });
        blockEls.set(n.id, box);
        box.addEventListener("click", (ev) => ev.stopPropagation());
        box.addEventListener("pointerdown", (ev) => {
          if (ev.button !== 0 || spaceHeld) return;
          ev.preventDefault();
          ev.stopPropagation();
          clearSelection();
          if (S.connectMode) {
            if (!S.connectFrom) {
              S.connectFrom = n.id;
              renderDrawBar();
              renderHands();
            } else if (S.connectFrom === n.id) {
              S.connectFrom = null;
              renderDrawBar();
              renderHands();
            } else {
              const fromId = S.connectFrom;
              S.connectFrom = null;
              change((sp) => { sp.dsl = dslInsertEdge(sp.dsl, fromId, n.id); });
              renderDrawBar();
            }
            return;
          }
          try { box.setPointerCapture(ev.pointerId); } catch {}
          const start = [ev.clientX, ev.clientY], k = unit();
          const snapTol = 5 * Math.max(0.7, k);
          const exclude = new Set([n.id]);
          const ghost = sv("rect", { x, y, width: w, height: hh, class: "lf-ghost" });
          let rawD = [0, 0], snappedD = [0, 0];
          const move = (m) => {
            rawD = [(m.clientX - start[0]) * k, (m.clientY - start[1]) * k];
            if (Math.hypot(...rawD) <= 2 * k) return;
            if (!ghost.isConnected) layer.append(ghost);
            const [sdx, sdy] = computeSnap([x + rawD[0], y + rawD[1], w, hh], exclude, snapTol, m.metaKey);
            snappedD = [rawD[0] + sdx, rawD[1] + sdy];
            ghost.setAttribute("x", x + snappedD[0]);
            ghost.setAttribute("y", y + snappedD[1]);
          };
          const up = (event) => {
            box.removeEventListener("pointermove", move);
            box.removeEventListener("pointerup", up);
            box.removeEventListener("pointercancel", up);
            ghost.remove();
            clearGuides();
            guideLayer.remove();
            if (Math.hypot(...rawD) <= 2 * k) {
              if (event.type !== "pointerup") { lastBlockClick = null; return; }
              const previous = lastBlockClick;
              lastBlockClick = { id: n.id, time: event.timeStamp, start };
              if (previous?.id === n.id && event.timeStamp - previous.time < 420 &&
                  Math.hypot(previous.start[0] - start[0], previous.start[1] - start[1]) <= 5) {
                openNodeEditor(event);
                return;
              }
              // Pure click: toggle inline block selection (zero server roundtrip!)
              const nextSel = S.selectedNode === n.id ? null : n.id;
              if (nextSel !== S.selectedNode) closeAllPopovers();
              S.selectedNode = nextSel;
              S.picked = null;
              S.selectedGroup = null;
              renderHands();
              updateNodeBar();
              refreshModDrawerHint();
              return;
            }
            const sc = geom.scale || 1;
            change((sp) => {
              const was = sp.place?.[n.id] ?? [0, 0];
              sp.place = { ...(sp.place ?? {}), [n.id]: [Math.round((was[0] + snappedD[0] / sc) * 10) / 10, Math.round((was[1] + snappedD[1] / sc) * 10) / 10] };
            });
          };
          box.addEventListener("pointermove", move);
          box.addEventListener("pointerup", up);
          box.addEventListener("pointercancel", up);
        });
        box.addEventListener("dblclick", openNodeEditor);
        function openNodeEditor(ev) {
          lastBlockClick = null;
          ev.stopPropagation();
          if (S.connectMode) return;
          const nodeInfo = (S.info?.nodes ?? []).find((x) => x.id === n.id);
          S.selectedNode = n.id;
          S.picked = null;
          S.selectedGroup = null;
          renderHands();
          updateNodeBar();
          refreshModDrawerHint();
          if (nodeInfo?.module === "chart") {
            openChartPopover(n.id);
          } else if (nodeInfo?.module === "icon") {
            openIconPicker({ mode: "swap", nodeId: n.id });
          } else {
            requestAnimationFrame(() => {
              const ta = nodeBar.querySelector(".lf-nodelbl");
              if (ta) { ta.focus(); ta.select(); }
            });
          }
        }
        box.addEventListener("contextmenu", (ev) => {
          if (S.selectedNode !== n.id) closeAllPopovers();
          S.selectedNode = n.id;
          S.picked = null;
          S.selectedGroup = null;
          renderHands();
          updateNodeBar();
          refreshModDrawerHint();
          const nodeInfo = (S.info?.nodes ?? []).find((x) => x.id === n.id);
          const items = [
            { icon: "pen", label: "編輯標籤", run: () => { const ta = nodeBar.querySelector(".lf-nodelbl"); ta?.focus(); ta?.select(); } },
            { icon: "palette", label: "外觀樣式…", run: () => openNodeStylePopover(n.id) },
            ...(nodeInfo?.module === "icon" ? [{ icon: "star", label: "更換圖示…", run: () => openIconPicker({ mode: "swap", nodeId: n.id }) }] : []),
            ...(nodeInfo?.module === "chart" ? [{ icon: "chart", label: "編輯圖表…", run: () => openChartPopover(n.id) }] : []),
            { icon: "sigma", label: "插入變數 / 公式…", run: () => openNotationPopover({ kind: "node", id: n.id }) },
            { icon: "group", label: "包成群組框", run: () => quickInsertPanel(n.id) },
            { icon: "dup", label: "複製節點", kbd: "⌘D", run: () => duplicateNode(n.id) },
            { icon: "refresh", label: "歸位", disabled: !S.spec.place?.[n.id], run: () => resetNodePos(n.id) },
            "-",
            { icon: "trash", label: "刪除節點", kbd: "⌫", run: () => deleteNode(n.id) },
          ];
          openContextMenu(ev, items);
        });
        nodeG.append(box);

        // 4 side port handles for visual drag-to-connect
        for (const { px, py, cx, cy, r: portR } of connectionHandles(x, y, w, hh, pixel)) {
          const plusHalf = portR * 0.48;
          const port = sv("g", { class: "lf-port" });
          port.append(
            sv("title", {}, "拖曳連線到其他方塊"),
            sv("circle", { cx, cy, r: portR, class: "lf-port-bg" }),
            sv("path", {
              d: `M${cx - plusHalf} ${cy} H${cx + plusHalf} M${cx} ${cy - plusHalf} V${cy + plusHalf}`,
              class: "lf-port-plus",
            }),
          );
          port.addEventListener("click", (ev) => ev.stopPropagation());
          port.addEventListener("pointerdown", (ev) => {
            if (ev.button !== 0 || spaceHeld) return;
            ev.preventDefault();
            ev.stopPropagation();
            clearSelection();
            try { port.setPointerCapture(ev.pointerId); } catch {}
            layer.classList.add("lf-connecting");
            const preview = sv("path", { d: `M${px} ${py} L${px} ${py}`, class: "lf-conn-preview" });
            const tipDot = sv("circle", { cx: px, cy: py, r: portR * 0.65, class: "lf-conn-dot" });
            layer.append(preview, tipDot);
            let targetId = null;
            const hitPad = 6 * Math.max(0.7, unit());
            const setHighlight = (nextId) => {
              if (targetId === nextId) return;
              if (targetId) blockEls.get(targetId)?.classList.remove("lf-drop-target");
              targetId = nextId;
              if (targetId) blockEls.get(targetId)?.classList.add("lf-drop-target");
            };
            const nearestPortOf = (nid, mx, my) => {
              const targetNode = nodeOf(nid);
              if (!targetNode) return [mx, my];
              const [tx, ty, tw, th] = rectOf(targetNode);
              const cands = [
                [tx + tw / 2, ty],
                [tx + tw, ty + th / 2],
                [tx + tw / 2, ty + th],
                [tx, ty + th / 2],
              ];
              let best = cands[0], bestD = Infinity;
              for (const c of cands) {
                const d2 = Math.hypot(c[0] - mx, c[1] - my);
                if (d2 < bestD) { bestD = d2; best = c; }
              }
              return best;
            };
            const move = (m) => {
              const [mx, my] = clientToSvg(m.clientX, m.clientY);
              let hitId = null;
              for (const other of geom.nodes) {
                if (other.id === n.id) continue;
                const [ox, oy, ow, oh] = rectOf(other);
                if (mx >= ox - hitPad && mx <= ox + ow + hitPad && my >= oy - hitPad && my <= oy + oh + hitPad) {
                  hitId = other.id;
                  break;
                }
              }
              setHighlight(hitId);
              const [ex, ey] = hitId ? nearestPortOf(hitId, px, py) : [mx, my];
              preview.setAttribute("d", `M${px} ${py} L${ex} ${ey}`);
              tipDot.setAttribute("cx", ex);
              tipDot.setAttribute("cy", ey);
            };
            const up = (event) => {
              port.removeEventListener("pointermove", move);
              port.removeEventListener("pointerup", up);
              port.removeEventListener("pointercancel", up);
              const dstId = event.type === "pointerup" ? targetId : null;
              setHighlight(null);
              preview.remove();
              tipDot.remove();
              layer.classList.remove("lf-connecting");
              if (dstId && dstId !== n.id) {
                change((sp) => { sp.dsl = dslInsertEdge(sp.dsl, n.id, dstId); });
              }
            };
            port.addEventListener("pointermove", move);
            port.addEventListener("pointerup", up);
            port.addEventListener("pointercancel", up);
          });
          nodeG.append(port);
        }
        layer.append(nodeG);
      }

      // Picked line: 16 connection points of its two blocks
      const e = geom.edges.find((x) => x.key === S.picked);
      if (e && e.from !== e.to) {
        const rad = 3.2 * Math.max(0.7, unit());
        for (const [end, id, used] of [["from", e.from, e.from_site], ["to", e.to, e.to_site]]) {
          (nodeOf(id)?.sites ?? []).forEach((p, i) => {
            const dot = sv("circle", { cx: p[0], cy: p[1], r: rad, class: `lf-site${i === used ? " on" : ""}` });
            dot.addEventListener("click", (ev) => {
              ev.stopPropagation();
              change((sp) => { sp.ends = { ...(sp.ends ?? {}), [e.key]: { ...(sp.ends?.[e.key] ?? {}), [end]: i } }; });
            });
            layer.append(dot);
          });
        }
      }

      // Picked line's slidable runs
      if (e) {
        const k0 = Math.max(0.7, unit()), sc = geom.scale || 1;
        for (const r of e.runs ?? []) {
          const vert = r.axis === "x", mid = [(r.a[0] + r.b[0]) / 2, (r.a[1] + r.b[1]) / 2];
          const len = Math.min(22 * k0, Math.max(8 * k0, Math.hypot(r.b[0] - r.a[0], r.b[1] - r.a[1]) * 0.6)), th = 7 * k0;
          const [w, hh] = vert ? [th, len] : [len, th];
          const bar = sv("rect", { x: mid[0] - w / 2, y: mid[1] - hh / 2, width: w, height: hh, rx: th / 2, class: `lf-turn ${vert ? "x" : "y"}` });
          bar.addEventListener("click", (ev) => ev.stopPropagation());
          bar.addEventListener("pointerdown", (ev) => {
            if (ev.button !== 0) return;
            ev.preventDefault(); ev.stopPropagation();
            clearSelection();
            try { bar.setPointerCapture(ev.pointerId); } catch {}
            const start = vert ? ev.clientX : ev.clientY, k = unit();
            const ghost = sv("path", { class: "lf-turn-ghost" });
            let d = 0;
            const move = (m) => {
              d = ((vert ? m.clientX : m.clientY) - start) * k;
              if (!ghost.isConnected && Math.abs(d) > 2 * k) layer.append(ghost);
              const pts = e.points.map((q) => [...q]), i = r.index + 1;
              for (const j of [i, i + 1]) if (pts[j]) pts[j][vert ? 0 : 1] += d;
              ghost.setAttribute("d", pts.map((q, idx) => `${idx ? "L" : "M"}${q[0]} ${q[1]}`).join(" "));
              bar.setAttribute(vert ? "x" : "y", (vert ? mid[0] - w / 2 : mid[1] - hh / 2) + d);
            };
            const up = () => {
              bar.removeEventListener("pointermove", move);
              bar.removeEventListener("pointerup", up);
              bar.removeEventListener("pointercancel", up);
              ghost.remove();
              if (Math.abs(d) <= 2 * k) { renderHands(); return; }
              const turns = e.runs.map((u) => Math.round((u.value + (u.index === r.index ? d / sc : 0)) * 10) / 10);
              change((sp) => { sp.ends = { ...(sp.ends ?? {}), [e.key]: { ...(sp.ends?.[e.key] ?? {}), turns } }; });
            };
            bar.addEventListener("pointermove", move);
            bar.addEventListener("pointerup", up);
            bar.addEventListener("pointercancel", up);
          });
          layer.append(bar);
        }
      }

      if (S.connectMode) {
        hint.textContent = S.connectFrom
          ? `連線模式：已選起點「${S.connectFrom}」，點選目標方塊完成連線（Esc 結束）`
          : "連線模式：點選起點方塊…（Esc 結束）";
      } else if (S.selectedGroup) {
        hint.textContent = "在上方工具列修改群組標題、底色與邊框 · 拖曳標題列移動整組";
      } else if (S.picked) {
        hint.textContent = e?.runs?.length
          ? "點接點改位置 · 拖短桿移轉彎 · 拖線段文字調位移 · ⌫ 刪除箭頭"
          : "點接點改位置 · 拖線段文字調位移 · ⌫ 刪除箭頭";
      } else if (S.selectedNode) {
        hint.textContent = "連按兩下編輯 · 拖曳邊緣 + 連線 · 方向鍵微調（⌥ 2pt）· ⌘D 複製 · ⌫ 刪除";
      } else {
        hint.textContent = "點方塊或群組編輯 · 拖方塊對齊移動 · 按 C 進入連線模式 · ⌘K 一句話調整";
      }
    }

    async function downloadSvg() {
      try {
        const r = await fetch(`${api}/svg`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ spec: S.spec, doc: opts.doc ?? "" }) });
        if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || r.status);
        const doc = new DOMParser().parseFromString(await r.text(), "image/svg+xml");
        bindPhotos(doc,S.spec.dsl,photos);
        const blob = new Blob([new XMLSerializer().serializeToString(doc)], {type:"image/svg+xml"});
        const a = h("a", { href: URL.createObjectURL(blob), download: `${(opts.title || "flow").replace(/[\\/:*?"<>|]/g, "_")}.svg` });
        a.click();
        setTimeout(() => URL.revokeObjectURL(a.href), 30000);
      } catch (e) { toast(e.message, { err: true }); }
    }

    // ── shared source picker (L-Paper + L-Reader) ──
    function makeSourcePicker(onPicked) {
      if (!opts.sources) return null;
      const pick = h("button", { type: "button", class: "btn small" }, ic("news"), "從論文");
      pick.onclick = async () => {
        let list = [];
        try { list = await opts.sources(); } catch (e) { toast(e.message, { err: true }); return; }
        if (!list.length) { toast("沒有可用的論文來源"); return; }
        const items = list.map((x) => ({
          label: x.label,
          run: async () => {
            let text = x.text ?? "";
            if (typeof x.load === "function") {
              try { text = (await x.load()) || text; } catch {}
            }
            onPicked(text);
          },
        }));
        if (window.LoreShell?.menu) window.LoreShell.menu(pick, items);
        else items[0].run();
      };
      return pick;
    }

    // ── left panel: Quick Draft (fast path) + Guided Discussion (7-step optional mode) ──
    function answered(id) {
      const a = S.spec.discussion?.answers?.[id];
      if (id === "list") return !!(S.spec.dsl ?? "").trim();
      if (id === "start") return !!(a || S.spec.discussion?.source || "").trim();
      return Array.isArray(a) ? a.length > 0 : !!(a && String(a).trim());
    }
    function summary(id) {
      const a = S.spec.discussion?.answers?.[id];
      if (id === "list") return (S.spec.dsl ?? "").trim() ? `${(S.info?.blocks ?? []).length || ""} 區塊` : "";
      if (id === "start") return a || S.spec.discussion?.source || "";
      if (Array.isArray(a)) return id === "vars" ? a.map((x) => x.latex ? `$${x.latex}$` : x.id).join(" ") : `${a.length} 個區塊`;
      return a ?? "";
    }
    function setAnswer(id, v, coalesce) {
      change((sp) => { (sp.discussion ??= { source: "", answers: {} }).answers ??= {}; sp.discussion.answers[id] = v; }, coalesce);
    }

    async function runQuickDraft() {
      const description = (S.spec.discussion?.source ?? "").trim();
      const previousDsl = (S.spec.dsl ?? "").trim();
      if (!description && !previousDsl) { toast("請先輸入論文方法或圖的描述", { err: true }); return; }
      if (!S.cat?.llm) { toast("這個 app 沒有接模型", { err: true }); return; }

      const tagLines = CRITIQUE_TAGS
        .filter(([label]) => S.critiqueTags.has(label))
        .map(([label, detail]) => `- ${label}：${detail}`);
      const customNote = S.critiqueText.trim();
      const critique = [...tagLines, ...(customNote ? [customNote] : [])].join("\n");
      const previousIssues = previousDsl
        ? collectQualityItems(S.info).filter((it) => it.kind !== "info").map((it) => it.text)
        : [];

      S.busy.draft = true;
      modelChip?.busy?.(true);
      buildLeft();
      try {
        const r = await post(api, "/draft", {
          description,
          doc: opts.doc ?? "",
          page: S.spec.page ?? null,
          traits: S.emphasis ? { emphasis: S.emphasis } : {},
          width: 1200,
          previous_dsl: previousDsl,
          critique,
          previous_issues: previousIssues,
        });
        if (r.provider) modelChip?.actual?.(r.provider);
        const before = JSON.stringify(S.spec);
        const keepDisc = S.spec.discussion;
        const keepFrame = S.spec.frame;
        const keepTheme = S.spec.theme;
        const keepPage = S.spec.page;
        S.spec = clone(r.spec);
        S.spec.dsl = S.spec.dsl ?? "";
        S.spec.discussion = keepDisc;
        S.spec.frame = S.spec.frame ?? keepFrame;
        if (keepTheme) S.spec.theme = keepTheme;
        if (keepPage && !S.spec.page) S.spec.page = keepPage;
        delete S.spec.timeline;
        S.picked = null;
        S.selectedNode = null;
        S.critiqueTags.clear();
        S.critiqueText = "";
        S.draftInfo = {
          told: r.told ?? { modules: [], examples: [] },
          provider: r.provider ?? "",
          passes: r.info?.passes ?? 0,
          review: r.info?.review,
          originalDsl: S.spec.dsl,
          settled: r.info?.settled ?? [],
        };
        pushHistory(before);
        photos = {};
        if (keepTheme) {
          refresh(true);
        } else {
          applyPreview(normalizePreview(r));
          buildLeft();
        }
      } catch (e) {
        toast(e.message, { err: true });
      }
      S.busy.draft = false;
      modelChip?.busy?.(false);
      buildLeft();
    }

    function buildQuickPanel() {
      const wrap = h("div", { class: "lf-quick" });
      const redrawing = hasFigure() && !S.spec.timeline;
      const ta = h("textarea", { class: "set-input lf-ta", rows: redrawing ? 7 : 10, placeholder: "貼上論文方法段落，或輸入架構描述…", "aria-label": "圖的描述" });
      ta.value = S.spec.discussion?.source ?? "";
      ta.oninput = () => change((sp) => { disc(); sp.discussion.source = ta.value; }, "source");

      const pick = makeSourcePicker((text) => {
        ta.value = text;
        change((sp) => { disc(); sp.discussion.source = text; });
      });

      const empSeg = h("div", { class: "lf-seg lf-seg-fill lf-emp-seg", role: "group", "aria-label": "流程與結構比例" },
        ...[["", "自動"], ["process", "流程"], ["both", "混合"], ["algorithm", "結構"]].map(([val, label]) => {
          const btn = h("button", { type: "button", "aria-pressed": String(S.emphasis === val) }, label);
          btn.onclick = () => {
            S.emphasis = val;
            for (const b of empSeg.querySelectorAll("button")) b.setAttribute("aria-pressed", String(b === btn));
          };
          return btn;
        }),
      );

      const descCard = h("section", { class: "lf-qcard" },
        h("div", { class: "lf-quick-head" }, h("span", { class: "lf-quick-title" }, "圖的描述"), pick),
        empSeg,
        ta,
      );
      wrap.append(descCard);

      if (redrawing) {
        const issueItems = collectQualityItems(S.info).filter((it) => it.kind !== "info");
        const issueCount = issueItems.length;
        let basePill;
        if (issueCount > 0) {
          const previewTip = issueCount === 1
            ? `提示：${issueItems[0].text}（點擊展開明細）`
            : `點擊展開 ${issueCount} 個品質提示：\n${issueItems.slice(0, 3).map((it) => `• ${it.text}`).join("\n")}`;
          basePill = h("button", {
            type: "button",
            class: "lf-base-pill is-clickable",
            "aria-expanded": String(S.qOpen),
            title: previewTip,
            onclick: () => {
              S.qOpen = !S.qOpen;
              renderQualityBar();
            },
          }, `已帶入現版 · ${issueCount} 提示 ${S.qOpen ? "▴" : "▾"}`);
          basePillEl = basePill;
        } else {
          basePill = h("span", { class: "lf-base-pill", title: "重畫時會自動帶入目前這張圖的結構與數據" }, "已帶入現版");
          basePillEl = null;
        }
        const tagGrid = h("div", { class: "lf-crit-grid" },
          ...CRITIQUE_TAGS.map(([label, detail]) => {
            const btn = h("button", {
              type: "button",
              class: "lf-crit-tag",
              "aria-pressed": String(S.critiqueTags.has(label)),
              title: detail,
            }, label);
            btn.onclick = () => {
              if (S.critiqueTags.has(label)) S.critiqueTags.delete(label);
              else S.critiqueTags.add(label);
              btn.setAttribute("aria-pressed", String(S.critiqueTags.has(label)));
            };
            return btn;
          }),
        );
        const critTa = h("textarea", {
          class: "set-input lf-ta lf-crit-ta",
          rows: 3,
          placeholder: "這版哪裡不好？例如：Stage A 旁加 CXR 圖示、三個驗證排同一列…",
          "aria-label": "這版想怎麼改",
        });
        critTa.value = S.critiqueText;
        critTa.oninput = () => { S.critiqueText = critTa.value; };
        wrap.append(h("section", { class: "lf-qcard" },
          h("div", { class: "lf-quick-head" }, h("span", { class: "lf-quick-title" }, "這版想怎麼改"), basePill),
          tagGrid,
          critTa,
        ));
      } else {
        basePillEl = null;
      }

      const ctaLabel = S.busy.draft
        ? (redrawing ? "正在參考現版重畫…" : "自動起草與檢查中…")
        : (redrawing ? "依現版重新產生" : "產生初稿");
      const draftBtn = h("button", {
        type: "button",
        class: "btn lf-accent-btn lf-quick-cta",
        disabled: !S.cat?.llm || Boolean(S.busy.draft),
        onclick: runQuickDraft,
      }, ic("spark"), ctaLabel);
      wrap.append(draftBtn);

      if (S.busy.draft) wrap.append(h("p", { class: "lf-wait" }, redrawing ? "正在依批評與知識庫重畫" : "正在參考知識庫、圖示與風格排版"));

      if (S.cat?.knowledge || !S.cat?.llm) {
        const pill = S.cat?.knowledge
          ? h("span", { class: "lf-meta-pill" }, "已連線知識庫與圖示庫")
          : h("span", { class: "lf-meta-pill" }, "尚未接模型");
        wrap.append(h("div", { class: "lf-row" }, pill));
      }

      // Show subtle "已參考 N 個知識庫模組／範例" pill when available
      if (S.draftInfo) {
        const mods = S.draftInfo.told?.modules ?? [];
        const exs = S.draftInfo.told?.examples ?? [];
        const total = mods.length + exs.length;
        const det = h("details", { class: "lf-told" });
        const review = S.draftInfo.review;
        const changed = S.draftInfo.originalDsl !== S.spec.dsl;
        const summaryText = reviewSummary(review, changed) || (total > 0
          ? `已參考 ${total} 個知識庫模組／範例（${mods.length} 模組 · ${exs.length} 範例）`
          : "已依內建規則產出初稿");
        det.append(h("summary", {}, summaryText));
        const ul = h("ul", { class: "lf-told-list" });
        for (const m of mods) ul.append(h("li", {}, h("b", {}, m.kind), m.title ? ` ${m.title}` : "", m.why ? ` — ${m.why}` : ""));
        for (const x of exs) ul.append(h("li", {}, h("b", {}, `範例：${x.title || x.id}`), x.why ? ` — ${x.why}` : ""));
        if (review) {
          if (!changed) {
            for (const issue of review.issues ?? []) {
              ul.append(h("li", {}, h("b", {}, issue.claim), "　", issue.reason));
            }
            if (review.incomplete) ul.append(h("li", {}, "無法逐字對上的引文已排除，請對照原始資料。"));
          }
          ul.append(h("li", {}, "初稿查證模型　", review.model));
        }
        if (S.draftInfo.passes > 0) ul.append(h("li", {}, `自動幾何修正：${S.draftInfo.passes} 輪`));
        if (S.draftInfo.provider) ul.append(h("li", {}, `模型：${S.draftInfo.provider}`));
        if (ul.children.length) det.append(ul);
        wrap.append(det);
      }

      return wrap;
    }

    function buildLeft() {
      const keep = left.scrollTop;
      const act = document.activeElement;
      if (left.contains(act) && act.matches("textarea, input")) return;
      left.innerHTML = "";
      const mQuick = h("button", { type: "button", role: "tab", "aria-selected": String(S.leftMode === "quick"), onclick: () => { S.leftMode = "quick"; buildLeft(); } }, "快速初稿");
      const mDisc = h("button", { type: "button", role: "tab", "aria-selected": String(S.leftMode === "discuss"), onclick: () => { S.leftMode = "discuss"; if (!S.step) S.step = "start"; buildLeft(); } }, "引導討論");
      left.append(h("div", { class: "lf-modebar", role: "tablist" }, mQuick, mDisc));

      if (S.leftMode === "quick") {
        left.append(buildQuickPanel());
      } else {
        const list = h("ol", { class: "lf-steps" });
        STEPS.forEach((st, i) => {
          const cur = S.step === st.id;
          const li = h("li", { class: `lf-step${cur ? " cur" : ""}${answered(st.id) ? " done" : ""}` });
          const v = summary(st.id);
          const head = h("button", { type: "button", class: "lf-sh", "aria-expanded": String(cur) }, h("span", { class: "n" }, String(i + 1)), h("span", { class: "t" }, st.title), h("span", { class: "v" }, cur ? "" : renderTex(String(v).replace(/\s+/g, " "))));
          head.onclick = () => { S.step = cur ? null : st.id; buildLeft(); };
          li.append(head);
          if (cur) li.append(stepBody(st, i));
          list.append(li);
        });
        left.append(list);
      }
      left.scrollTop = keep;
    }
    function nav(i) {
      const prev = i > 0 ? h("button", { type: "button", class: "btn small", onclick: () => { S.step = STEPS[i - 1].id; buildLeft(); } }, "上一步") : null;
      const next = i < STEPS.length - 1 ? h("button", { type: "button", class: "btn small lf-accent-btn lf-next-btn", onclick: () => { S.step = STEPS[i + 1].id; buildLeft(); if (S.cat.llm && !S.replies[S.step] && S.step !== "list") ask(S.step); } }, "下一步") : null;
      return h("div", { class: "lf-row lf-nav-row" }, prev, h("span", { class: "lf-grow" }), next);
    }
    async function ask(step, feedback = "") {
      S.busy[step] = true;
      buildLeft();
      try {
        S.replies[step] = await post(api, "/discuss", {
          step,
          source: S.spec.discussion?.source ?? "",
          answers: S.spec.discussion?.answers ?? {},
          doc: opts.doc ?? "",
          feedback,
        });
        const r = S.replies[step];
        if (step === "io" && Array.isArray(r.rows) && !(S.spec.discussion?.answers?.io ?? []).length) setAnswer("io", r.rows);
      } catch (e) { toast(e.message, { err: true }); }
      S.busy[step] = false;
      buildLeft();
    }
    function redoStepImpact(stepIdx) {
      const kept = [];
      for (let j = 0; j < stepIdx; j++) {
        const s = STEPS[j];
        if (answered(s.id)) kept.push(`${j + 1}. ${s.title}`);
      }
      const dropped = [];
      for (let j = stepIdx; j < STEPS.length; j++) {
        const s = STEPS[j];
        if (s.id === "list") {
          if ((S.spec.dsl ?? "").trim()) {
            const hasManual = Object.keys(S.spec.place ?? {}).length > 0 || Object.keys(S.spec.ends ?? {}).length > 0;
            dropped.push(hasManual ? `${j + 1}. 畫布流程圖（含手動位置與接點）` : `${j + 1}. 畫布流程圖`);
          }
        } else if (answered(s.id) || S.replies[s.id]) {
          const tag = s.id === "start" && !(S.spec.discussion?.answers?.start) ? "（模型建議）" : "";
          dropped.push(`${j + 1}. ${s.title}${tag}`);
        }
      }
      return { kept, dropped };
    }
    function openRedoStepDialog(stepIdx) {
      const st = STEPS[stepIdx];
      const { kept, dropped } = redoStepImpact(stepIdx);
      if (!dropped.length) {
        if (st.id === "list") runListGen();
        else if (S.cat?.llm) ask(st.id);
        return;
      }

      const bg = h("div", { class: "lf-modal-bg", role: "dialog", "aria-modal": "true", "aria-label": `從「${st.title}」重來` });
      const closeModal = () => { bg.remove(); document.removeEventListener("keydown", onEsc, true); };
      const onEsc = (e) => {
        if (e.key === "Escape" && !e.isComposing && e.keyCode !== 229) { e.preventDefault(); e.stopPropagation(); closeModal(); }
      };
      bg.addEventListener("click", (e) => { if (e.target === bg) closeModal(); });
      document.addEventListener("keydown", onEsc, true);

      const noteIn = st.id !== "list"
        ? h("input", { type: "text", class: "set-input", placeholder: "這步想怎麼調整（選填，例如：拆成 4 個區塊）", "aria-label": "重來調整方向" })
        : null;

      const confirmRedo = () => {
        const fb = noteIn ? noteIn.value.trim() : "";
        closeModal();
        const before = JSON.stringify(S.spec);
        disc();
        S.spec.discussion.answers ??= {};
        for (let j = stepIdx; j < STEPS.length; j++) {
          const sid = STEPS[j].id;
          if (sid === "list") {
            S.spec.dsl = "";
            delete S.spec.place;
            delete S.spec.ends;
            delete S.spec.dirs;
            delete S.spec.timeline;
          } else {
            delete S.spec.discussion.answers[sid];
            delete S.replies[sid];
          }
        }
        S.picked = null;
        S.selectedNode = null;
        S.step = st.id;
        pushHistory(before);
        photos = {};
        refresh(true);
        if (st.id === "list") runListGen();
        else if (S.cat?.llm) ask(st.id, fb);
      };

      if (noteIn) onEnter(noteIn, confirmRedo);

      const cancelBtn = h("button", { type: "button", class: "btn small", onclick: closeModal }, "取消");
      const okBtn = h("button", { type: "button", class: "btn small danger", onclick: confirmRedo }, "確認重來");

      const modal = h("div", { class: "lf-modal" },
        h("div", { class: "lf-modal-head" },
          h("h3", {}, `從「${stepIdx + 1}. ${st.title}」重來？`),
          h("span", { class: "lf-modal-sub" }, "可隨時按 ⌘Z 復原"),
        ),
        kept.length ? h("div", { class: "lf-impact keep" },
          h("div", { class: "lf-impact-title" }, "將保留（前序產出）"),
          h("ul", {}, ...kept.map((t) => h("li", {}, t))),
        ) : null,
        h("div", { class: "lf-impact drop" },
          h("div", { class: "lf-impact-title" }, "將會清除"),
          h("ul", {}, ...dropped.map((t) => h("li", {}, t))),
        ),
        noteIn ? h("div", { class: "lf-modal-field" }, h("label", {}, "這步想怎麼調整（選填）"), noteIn) : null,
        h("div", { class: "lf-modal-acts" }, cancelBtn, okBtn),
      );
      bg.append(modal);
      dlg.append(bg);
      (noteIn ?? okBtn).focus();
    }
    function reply(step) {
      const r = S.replies[step];
      const out = [];
      if (S.busy[step]) out.push(h("p", { class: "lf-busy-note" }, "模型思考中… 可先調整右側外觀或拖移畫布方塊"));
      if (r?.say) out.push(h("p", { class: "lf-say" }, r.say));
      if (r?.question) out.push(h("p", { class: "lf-q" }, r.question));
      return out;
    }
    function askBtn(step) {
      return S.cat?.llm ? h("button", { type: "button", class: "btn small", disabled: S.busy[step], onclick: () => ask(step) }, ic("spark"), S.replies[step] ? "再問一次" : "問模型") : null;
    }
    function stepBody(st, i) {
      const b = h("div", { class: "lf-sbody" });
      const a = S.spec.discussion?.answers ?? {};
      if (st.id === "start") {
        const ta = h("textarea", { class: "set-input lf-ta", rows: 9, placeholder: "論文題目與方法，或一段描述", "aria-label": "出發點" });
        ta.value = S.spec.discussion?.source ?? "";
        ta.oninput = () => change((sp) => { disc(); sp.discussion.source = ta.value; }, "source");
        b.append(ta);
        b.pick = makeSourcePicker((text) => { ta.value = text; change((sp) => { disc(); sp.discussion.source = text; }); });
      }
      if (st.id !== "list") b.append(...reply(st.id));
      if (st.id === "vars") b.append(varsPicker());
      else if (st.id === "io") b.append(ioTable());
      else if (st.id === "list") b.append(listStep());
      else {
        const opts2 = S.replies[st.id]?.options ?? [];
        const cur = a[st.id] ?? "";
        const ta = h("textarea", { class: "set-input lf-ta", rows: 3, "aria-label": st.title, placeholder: "你的決定" });
        if (opts2.length) {
          const box = h("div", { class: "lf-opts" });
          opts2.forEach((o, k) => {
            const text = o.detail ? `${o.label}：${o.detail}` : o.label;
            const btn = h("button", { type: "button", class: `lf-opt${S.replies[st.id].pick === k ? " rec" : ""}`, "aria-pressed": String(cur === text) }, h("b", {}, o.label), o.detail ? h("span", {}, o.detail) : null);
            btn.onclick = () => setAnswer(st.id, text);
            box.append(btn);
          });
          b.append(box);
        }
        if (st.id !== "start") {
          ta.value = cur;
          ta.oninput = () => setAnswer(st.id, ta.value, `a-${st.id}`);
          b.append(ta);
        }
      }
      const { dropped } = redoStepImpact(i);
      const redoBtn = dropped.length
        ? h("button", { type: "button", class: "ghost lf-redo-btn", disabled: Boolean(S.busy[st.id]), onclick: () => openRedoStepDialog(i) }, "從這步重來")
        : null;
      const actRow = h("div", { class: "lf-row" }, st.id !== "list" ? askBtn(st.id) : null, b.pick ?? null, redoBtn ? h("span", { class: "lf-grow" }) : null, redoBtn);
      if (actRow.children.length) b.append(actRow);
      b.append(nav(i));
      return b;
    }
    function varsPicker() {
      const wrap = h("div", { class: "lf-opts" });
      const chosen = () => S.spec.discussion?.answers?.vars ?? [];
      const has = (id) => chosen().some((x) => x.id === id);
      const toggle = (x, on) => setAnswer("vars", on ? [...chosen().filter((y) => y.id !== x.id), x] : chosen().filter((y) => y.id !== x.id));
      const row = (x) => {
        const cb = h("input", { type: "checkbox", checked: has(x.id) });
        cb.onchange = () => toggle({ id: x.id, latex: x.latex, meaning: x.meaning ?? "", registered: x.registered !== false }, cb.checked);
        return h("label", { class: "lf-sym" }, cb, h("span", { class: "m" }, renderTex(`$${x.latex}$`)), h("span", { class: "d" }, x.meaning ?? ""), x.registered === false ? h("span", { class: "lf-new" }, "新") : null);
      };
      const seen = new Set();
      for (const x of [...(S.replies.vars?.options ?? []), ...chosen()]) { if (seen.has(x.id)) continue; seen.add(x.id); wrap.append(row(x)); }
      const sel = h("select", { class: "set-input", "aria-label": "從對照表加" }, h("option", { value: "" }, "從對照表加…"));
      const fill = () => (S.notationEntries ?? []).filter((e) => !seen.has(e.id)).forEach((e) => sel.append(h("option", { value: e.id }, `${e.id} — ${e.meaning || e.latex}`)));
      if (S.notationEntries) fill(); else loadNotation().then(() => fill()).catch(() => {});
      sel.onchange = () => { const e = (S.notationEntries ?? []).find((x) => x.id === sel.value); if (e) toggle({ id: e.id, latex: e.latex, meaning: e.meaning, registered: true }, true); };
      wrap.append(sel);
      return wrap;
    }
    function ioTable() {
      const rows = S.spec.discussion?.answers?.io ?? [];
      const wrap = h("div", { class: "lf-opts" });
      const put = (i, k, v) => setAnswer("io", rows.map((r, j) => (j === i ? { ...r, [k]: v } : r)), `io-${i}-${k}`);
      rows.forEach((r, i) => {
        const field = (k, label) => { const x = h("input", { class: "set-input", value: r[k] ?? "", "aria-label": label }); x.oninput = () => put(i, k, x.value); return h("div", { class: "lf-f" }, h("span", { class: "k" }, label), x); };
        const bname = h("input", { class: "set-input lf-bname", value: r.block ?? "", "aria-label": "區塊名稱" });
        bname.oninput = () => put(i, "block", bname.value);
        wrap.append(h("div", { class: "lf-type" }, bname, field("input", "輸入"), field("output", "輸出"), field("what", "是什麼")));
      });
      const add = h("button", { type: "button", class: "btn small", onclick: () => setAnswer("io", [...rows, { block: `區塊 ${rows.length + 1}`, input: "", output: "", what: "" }]) }, ic("plus"), "區塊");
      wrap.append(h("div", { class: "lf-row" }, add));
      return wrap;
    }
    let listEl = null;
    async function runListGen() {
      if (!S.cat?.llm || S.busy.list) return;
      S.busy.list = true; buildLeft();
      try {
        const r = await post(api, "/graph", { source: S.spec.discussion?.source ?? "", answers: S.spec.discussion?.answers ?? {}, doc: opts.doc ?? "", page: S.spec.page ?? null });
        change((sp) => { sp.dsl = r.dsl; delete sp.timeline; });
        if (r.findings?.length) toast(r.findings.map((f) => f.message).join("；"));
      } catch (e) { toast(e.message, { err: true }); }
      S.busy.list = false; buildLeft();
    }
    function listStep() {
      const wrap = h("div", { class: "lf-opts" });
      const gen = h("button", { type: "button", class: "btn small", disabled: !S.cat?.llm || S.busy.list, onclick: runListGen }, ic("spark"), (S.spec.dsl ?? "").trim() ? "重新產生" : "產生列表");
      if (S.busy.list) wrap.append(h("p", { class: "lf-busy-note" }, "模型思考中… 可先調整右側外觀或拖移畫布方塊"));
      listEl = h("pre", { class: "lf-linear", "aria-label": "每個區塊一行" });
      fillList();
      wrap.append(listEl, h("div", { class: "lf-row" }, gen));
      return wrap;
    }
    function fillList() { if (listEl) listEl.textContent = (S.info?.linear ?? []).join("\n") || "—"; }
    function buildList() { fillList(); const s = left.querySelector(".lf-step:last-child .lf-sh .v"); if (s && S.step !== "list") s.textContent = summary("list"); }

    // ── right panel: tabbed inspector (外觀 / 積木 / 原始碼, or 時間軸 / 樣式) ──
    let codeEl = null;
    let modSearchEl = null;
    let modListEl = null;
    let modHintEl = null;
    let layCache = { key: "", list: [] };

    function secCard(title, headRight, ...kids) {
      const bodyKids = kids.flat().filter((x) => x != null && x !== false);
      const head = h("div", { class: "lf-sec-head" }, h("h3", {}, title), headRight ?? null);
      const el = h("section", { class: "lf-sec" }, head);
      if (bodyKids.length) {
        const body = h("div", { class: "lf-sec-body" }, ...bodyKids);
        el.append(body);
        el.body = body;
      }
      return el;
    }

    function styleTarget(state) {
      if (state.spec.timeline || state.info?.error) return null;
      const { nodes, geom } = state.info ?? {};
      const group = state.selectedGroup && geom?.groups?.find((g) => g.id === state.selectedGroup);
      if (group) return { key: "group:" + group.id, title: "群組", name: group.title || group.id,
        mount: (host) => openGroupTintPopover(group.id, host) };
      const edge = state.picked && geom?.edges?.find((e) => e.key === state.picked);
      if (edge) return { key: "edge:" + edge.key, title: "連線", name: edge.from + " → " + edge.to,
        mount: (host) => openEdgeStylePopover(edge.key, host) };
      const node = state.selectedNode && nodes?.find((n) => n.id === state.selectedNode);
      if (node) return { key: "node:" + node.id, title: "物件", name: node.label?.replace(/\\\\/g, " ") || node.id,
        mount: (host) => openNodeStylePopover(node.id, host) };
      return null;
    }

    function followSelection(state, key) {
      if (state.styleTarget === key) return false;
      if (!state.styleTarget) state.figureOpen = state.styleOpen;
      state.styleTarget = key;
      state.styleOpen = key ? "selection" : state.figureOpen;
      return true;
    }

    function buildRight() {
      const prevBody = rpanel.querySelector(".lf-rbody");
      let keep = prevBody ? prevBody.scrollTop : rpanel.scrollTop;
      const act = document.activeElement;
      if (act && (act === codeEl || act === modSearchEl)) return;
      if (rpanel.contains(act) && act.matches("input[type=text], input[type=number], input:not([type]), textarea")) {
        act.addEventListener("blur", () => setTimeout(buildRight), { once: true });
        return;
      }
      const controls = ".lf-object button, .lf-object summary, .lf-object select, .lf-object input";
      const focused = act?.closest(".lf-object") ? [...rpanel.querySelectorAll(controls)].indexOf(act) : -1;
      clearObservers();
      tabSlot.innerHTML = "";
      rpanel.innerHTML = "";
      codeEl = null;
      modSearchEl = null;
      modListEl = null;
      modHintEl = null;

      const isTl = Boolean(S.spec.timeline);
      const modsCount = (S.cat?.modules ?? []).length;
      const tabs = isTl
        ? [["timeline", "時間軸"], ["tl-styles", "樣式"]]
        : [["style", "外觀"], ["modules", "積木", modsCount ? String(modsCount) : ""], ["dsl", "原始碼"]];
      if (!tabs.some(([id]) => id === S.rightTab)) S.rightTab = tabs[0][0];

      const tabBar = h("div", { class: "lf-rtabs", role: "tablist", "aria-label": "右側面板分頁" },
        ...tabs.map(([id, label, count]) => {
          const btn = h("button", {
            type: "button",
            role: "tab",
            "aria-selected": String(!S.assist && S.rightTab === id),
            onclick: () => {
              if (!S.assist && S.rightTab === id) return;
              S.rightTab = id;
              if (S.assist) {
                setAssist(false);
                return;
              }
              buildRight();
              renderDrawBar();
            },
          }, label, count ? h("span", { class: "lf-tcnt" }, count) : null);
          return btn;
        }),
      );

      const rbody = h("div", { class: `lf-rbody${S.rightTab === "modules" || S.rightTab === "dsl" ? " lf-rbody-flex" : ""}` });
      tabSlot.append(tabBar);
      rpanel.append(rbody);

      if (isTl) {
        if (S.rightTab === "tl-styles") buildTimelineStylesTab(rbody);
        else buildTimelineTab(rbody);
      } else if (S.rightTab === "modules") {
        buildModulesTab(rbody);
      } else if (S.rightTab === "dsl") {
        buildDslTab(rbody);
      } else {
        const target = styleTarget(S);
        const changed = followSelection(S, target?.key ?? "");
        if (changed) keep = 0;
        buildStyleTab(rbody, target);
        if (!changed && focused >= 0) {
          rbody.querySelectorAll(controls)[focused]?.focus({ preventScroll: true });
        }
      }
      rbody.scrollTop = keep;
    }

    // ── Timeline tabs ──
    function timelinePicker(container) {
      const rows = timelineRows(S.spec.timeline);
      if (!rows[S.timelineIndex]) S.timelineIndex = 0;
      const index = S.timelineIndex;
      if (rows.length > 1) {
        const pick = h("select", { class: "set-input", "aria-label": "編輯列" },
          ...rows.map((row, n) => h("option", { value: String(n), selected: index === n },
            `第 ${n + 1} 列　${row?.points?.[0]?.time || row?.points?.[0]?.title || row?.title || ""}（${row?.points?.length || 0}）`)));
        pick.onchange = () => { S.timelineIndex = Number(pick.value); typing = null; buildRight(); };
        container.append(h("div", { class: "lf-f" }, h("span", { class: "k" }, "編輯列"), pick));
      }
      return (sp) => timelineRows(sp.timeline)[index];
    }

    function buildTimelineTab(container) {
      const active = timelinePicker(container);
      const tl = active(S.spec);
      if (!tl) return;
      const key = "tl-" + S.timelineIndex;
      const titleIn = h("input", { type: "text", class: "set-input", value: tl.title ?? "", placeholder: "時間軸標題", "aria-label": "標題" });
      titleIn.oninput = () => change((sp) => { active(sp).title = titleIn.value; }, key + "-title");

      const styles = S.cat?.timelines ?? [];
      const stSel = h("select", { class: "set-input", "aria-label": "時間軸樣式" },
        ...styles.map((st) => h("option", { value: st.id, selected: (tl.style || styles[0]?.id) === st.id }, `${st.name || st.id}${st.private ? "（我的）" : ""}`)),
      );
      stSel.onchange = () => change((sp) => { active(sp).style = stSel.value; });

      container.append(secCard("基本設定", null,
        h("div", { class: "lf-f" }, h("span", { class: "k" }, "標題"), titleIn),
        h("div", { class: "lf-f" }, h("span", { class: "k" }, "樣式"), stSel),
      ));

      const pts = tl.points ?? [];
      const dated = styles.find(st => st.id === tl.style)?.spacing === "date" || pts.some(pt => pt.date);
      const addPt = h("button", { type: "button", class: "btn small", onclick: () => change((sp) => { (active(sp).points ??= []).push({ time: "", title: `節點 ${pts.length + 1}`, body: "", icon: "" }); }) }, ic("plus"), "新增");
      const ptNodes = pts.map((pt, idx) => {
        const upB = h("button", { type: "button", class: "ico tiny", disabled: idx === 0, title: "上移", onclick: () => change((sp) => { moveTimelinePoint(active(sp), idx, idx - 1); }) }, "↑");
        const dnB = h("button", { type: "button", class: "ico tiny", disabled: idx === pts.length - 1, title: "下移", onclick: () => change((sp) => { moveTimelinePoint(active(sp), idx, idx + 1); }) }, "↓");
        const delB = iconBtn("trash", "刪除時間點", () => change((sp) => { moveTimelinePoint(active(sp), idx, null); }), "ico tiny");
        const c = pt.color || tl.colors?.[idx % tl.colors.length];
        const swatch = /^[0-9a-f]{6}$/i.test(c ?? "") && h("input", { type: "color", value: "#" + c,
          "aria-label": `節點 ${idx + 1} 顏色`, title: "節點顏色",
          onchange: e => change(sp => { active(sp).points[idx].color = e.target.value.slice(1).toUpperCase(); }) });
        const date = dated && h("input", { type: "date", class: "set-input", value: pt.date ?? "",
          "aria-label": `節點 ${idx + 1} 日期`,
          onchange: e => change(sp => { active(sp).points[idx].date = e.target.value; }) });
        const tIn = h("input", { type: "text", class: "set-input", value: pt.time ?? "", placeholder: "時間（如 2024）", "aria-label": "時間" });
        tIn.oninput = () => change((sp) => { active(sp).points[idx].time = tIn.value; }, `${key}-t-${idx}`);
        const hIn = h("input", { type: "text", class: "set-input", value: pt.title ?? "", placeholder: "標題", "aria-label": "標題" });
        hIn.oninput = () => change((sp) => { active(sp).points[idx].title = hIn.value; }, `${key}-h-${idx}`);
        const bIn = h("input", { type: "text", class: "set-input", value: pt.body ?? "", placeholder: "說明", "aria-label": "說明" });
        bIn.oninput = () => change((sp) => { active(sp).points[idx].body = bIn.value; }, `${key}-b-${idx}`);
        return h("div", { class: "lf-tl-pt" },
          h("div", { class: "lf-tl-head" }, h("span", { class: "lf-tl-idx" }, `#${idx + 1}`), swatch, tIn, upB, dnB, delB),
          date && h("div", { class: "lf-f" }, h("span", { class: "k" }, "日期"), date),
          h("div", { class: "lf-f" }, h("span", { class: "k" }, "標題"), hIn),
          h("div", { class: "lf-f" }, h("span", { class: "k" }, "說明"), bIn),
        );
      });
      container.append(secCard(`時間點（${pts.length}）`, addPt, ...ptNodes));
    }

    function buildTimelineStylesTab(container) {
      const active = timelinePicker(container);
      const tl = active(S.spec);
      if (!tl) return;
      const { rows_after_v1, ...single } = tl;
      const grid = h("div", { class: "lf-layouts" });
      const fill = (list) => {
        grid.innerHTML = "";
        for (const l of list) {
          const btn = h("button", { type: "button", class: "lf-lay", "aria-pressed": String((tl.style ?? "") === l.id), title: l.note || l.name }, h("span", { class: "lf-pic" }), h("span", {}, l.name, l.private ? h("span", { class: "lf-mine" }, " 我的") : null));
          btn.querySelector(".lf-pic").innerHTML = l.svg;
          btn.onclick = () => change((sp) => { active(sp).style = l.id; });
          grid.append(btn);
        }
      };
      const key = JSON.stringify(["tl", single, S.spec.frame]);
      if (layCache.key === key) {
        fill(layCache.list);
      } else {
        grid.append(h("p", { class: "lf-wait" }, "載入樣式"));
        const my = ++layTok;
        post(api, "/layouts", { spec: { ...S.spec, timeline: single }, doc: opts.doc ?? "", width: 160 }).then((r) => {
          if (my !== layTok) return;
          layCache = { key, list: r.layouts ?? [] };
          fill(layCache.list);
        }).catch(() => {});
      }
      container.append(secCard("時間軸樣式", null, grid));
    }

    // ── DSL tab ──
    function buildDslTab(container) {
      codeEl = h("textarea", {
        class: "set-input lf-code lf-code-full",
        spellcheck: "false",
        "aria-label": "列表原始碼（L1）",
        placeholder: "fig flow\n  ...",
      });
      codeEl.value = S.spec.dsl ?? "";
      codeEl.oninput = () => change((sp) => { sp.dsl = codeEl.value; }, "dsl");
      container.append(codeEl);
    }

    // ── Style tab (外觀): 尺寸與版面 · 主題與配色 · 線條 · 圖例（互斥單開手風琴） ──
    function buildStyleTab(container, target) {
      if (!S.info || S.info.error) {
        const msg = S.info?.error
          ? h("div", { class: "lf-rempty" },
              h("p", { class: "lf-err" }, S.info.error),
              h("button", { type: "button", class: "btn small", onclick: () => { S.rightTab = "dsl"; buildRight(); } }, "切到原始碼檢查"),
            )
          : h("div", { class: "lf-rempty" }, h("p", {}, "建立初稿後，可在此調整尺寸、顏色與圖例。"));
        container.append(msg);
        return;
      }
      if (S.styleOpen === "lines" && !(S.info.lines ?? []).length) S.styleOpen = "layout";
      container.classList.add("lf-inspector");
      const accSections = [];
      const setStyleOpen = (id) => {
        S.styleOpen = S.styleOpen === id ? null : id;
        for (const sec of accSections) {
          const on = S.styleOpen === sec.dataset.secId;
          sec.dataset.open = String(on);
          if (!on) for (const fold of sec.querySelectorAll(".lf-ink[open]")) fold.open = false;
          const tog = sec.querySelector(".lf-sec-toggle");
          if (tog) tog.setAttribute("aria-expanded", String(on));
          const ind = sec.querySelector(".lf-sec-ind");
          if (ind) ind.textContent = on ? "▾" : "▸";
        }
      };
      const makeAcc = (id, card) => {
        if (!card) return null;
        const open = S.styleOpen === id;
        card.dataset.secId = id;
        card.dataset.open = String(open);
        const head = card.querySelector(".lf-sec-head");
        const h3 = head?.querySelector("h3");
        if (head && h3) {
          const ind = h("span", { class: "lf-sec-ind", "aria-hidden": "true" }, open ? "▾" : "▸");
          const tog = h("button", {
            type: "button",
            class: "lf-sec-toggle",
            "aria-expanded": String(open),
            onclick: () => setStyleOpen(id),
          }, ind, h3);
          head.prepend(tog);
          head.onclick = (e) => {
            if (e.target.closest("button, input, select, a, label, .lf-seg")) return;
            setStyleOpen(id);
          };
        }
        accSections.push(card);
        return card;
      };
      if (target) {
        const host = h("div", { class: "lf-object", role: "group", "aria-label": target.title + "外觀" });
        const name = h("span", { class: "lf-object-name", title: target.name }, target.name);
        host.addEventListener("pointerdown", () => closeStylePopover(), true);
        target.mount(host);
        container.append(makeAcc("selection", secCard(target.title, name, host)));
      }
      container.append(makeAcc("layout", layoutSection()), makeAcc("colour", colourSection()));
      const ls = makeAcc("lines", linesSection());
      if (ls) container.append(ls);
      container.append(makeAcc("legend", legendSection()));
    }

    function layoutSection() {
      const pt = computeMinTextPt(S.info, sheet.firstElementChild);
      const ptPill = pt != null
        ? h("span", { class: `lf-badge ${ptGrade(pt)}`, title: "最小印刷字級" }, `${pt.toFixed(1)} pt`)
        : null;

      const { wMm: wNow, hMm: hNow, netMm } = figureDims(S.info);
      const setSize = (wMm, hMm, keepRatio) => {
        if (!(wMm >= 20) || !(hMm >= 20)) return;
        change((sp) => {
          const wPt = Math.round(wMm * MM_PT * 10) / 10;
          const hPt = Math.round(hMm * MM_PT * 10) / 10;
          if (keepRatio && sp.page?.ratio) {
            const [a, br] = sp.page.ratio;
            sp.page = { ...sp.page, width_pt: wPt };
            sp.frame = [wPt, Math.round((wPt * br) / Math.max(1, a))];
          } else if (keepRatio && !sp.page) {
            const k = wPt / Math.max(1, sp.frame[0]);
            sp.frame = [wPt, Math.round(sp.frame[1] * k)];
          } else {
            const rw = Math.max(1, Math.round(wMm * 10));
            const rh = Math.max(1, Math.round(hMm * 10));
            sp.page = { width_pt: wPt, ratio: [rw, rh], arrangement: sp.page?.arrangement ?? "" };
            sp.frame = [wPt, hPt];
          }
        });
      };

      const wChips = h("div", { class: "lf-chips" });
      for (const [label, mm] of [["單欄 85mm", 85], ["雙欄 175mm", 175], ...(opts.pageWidth ? [[`本文 ${opts.pageWidth}mm`, opts.pageWidth]] : [])]) {
        wChips.append(h("button", { type: "button", class: "lf-chipbtn", "aria-pressed": String(Math.abs(wNow - mm) < 0.8), onclick: () => setSize(mm, hNow, true) }, label));
      }

      const wIn = h("input", { class: "set-input lf-w", type: "number", step: "1", min: "20", value: String(wNow), "aria-label": "寬度 mm" });
      const hIn = h("input", { class: "set-input lf-w", type: "number", step: "1", min: "20", value: String(hNow), "aria-label": "高度 mm" });
      wIn.onchange = () => setSize(+wIn.value, +hIn.value || hNow, Boolean(S.spec.page?.ratio && RATIOS.some(([v]) => v && v[0] === S.spec.page.ratio[0] && v[1] === S.spec.page.ratio[1])));
      hIn.onchange = () => setSize(+wIn.value || wNow, +hIn.value, false);
      const wRowTitle = netMm
        ? `最終輸出印刷尺寸（淨內容尺寸 ${netMm[0]} × ${netMm[1]} mm）`
        : "最終輸出印刷尺寸";
      const wRow = h("div", { class: "lf-f", title: wRowTitle }, h("span", { class: "k" }, "寬 × 高"), wIn, h("span", { class: "lf-unit" }, "×"), hIn, h("span", { class: "lf-unit" }, "mm"));

      const curRatio = S.spec.page?.ratio ?? null;
      const rSeg = h("span", { class: "lf-seg lf-seg-fill" }, ...RATIOS.map(([val, label]) => {
        const active = val == null ? !curRatio : (curRatio && curRatio[0] === val[0] && curRatio[1] === val[1]);
        const btn = h("button", { type: "button", "aria-pressed": String(Boolean(active)) }, label);
        btn.onclick = () => change((sp) => {
          if (val == null) {
            delete sp.page;
          } else {
            const wPt = Math.round(((sp.page?.width_pt || sp.frame[0]) || 496) * 10) / 10;
            sp.page = { width_pt: wPt, ratio: val, arrangement: sp.page?.arrangement ?? "" };
            sp.frame = [wPt, Math.round((wPt * val[1]) / val[0])];
          }
        });
        return btn;
      }));
      const rRow = h("div", { class: "lf-f" }, h("span", { class: "k" }, "比例"), rSeg);

      // Direction: if there is a single unnamed block (like id "p"), show one clean "方向" row instead of a cryptic "p"
      const dirNodes = [];
      const blocks = S.info?.blocks ?? [];
      const dirSeg = (blId) => {
        const dir = S.spec.dirs?.[blId] ?? (blocks.find(b => b.id === blId)?.dir === "left" ? "left" : "");
        return h("span", { class: "lf-seg lf-seg-fill" }, ...[["", "自動"], ["right", "→"], ["left", "←"], ["down", "↓"]].map(([v, t]) => {
          const x = h("button", { type: "button", "aria-pressed": String(dir === v), "aria-label": v === "right" ? "左到右" : v === "left" ? "右到左" : v === "down" ? "上到下" : "自動" }, t);
          x.onclick = () => change((sp) => { sp.dirs ??= {}; if (v) sp.dirs[blId] = v; else delete sp.dirs[blId]; });
          return x;
        }));
      };
      if (blocks.length === 1 && (!blocks[0].title || blocks[0].title === blocks[0].id)) {
        dirNodes.push(h("div", { class: "lf-f" }, h("span", { class: "k" }, "方向"), dirSeg(blocks[0].id)));
      } else if (blocks.length > 0) {
        dirNodes.push(h("div", { class: "lf-sub" }, "區塊方向"));
        for (const bl of blocks) {
          const label = bl.title || bl.id;
          dirNodes.push(h("div", { class: "lf-f" }, h("span", { class: "k", title: label }, label), dirSeg(bl.id)));
        }
      }

      // Collapsible layout templates (lazy-loaded on open)
      const grid = h("div", { class: "lf-layouts" });
      const fill = (list) => {
        grid.innerHTML = "";
        for (const l of list) {
          const pressed = !S.spec.page && ((S.spec.layout ?? "") === (l.id === "auto" ? "" : l.id) || S.spec.layout === l.id);
          const btn = h("button", { type: "button", class: "lf-lay", "aria-pressed": String(pressed), title: l.name }, h("span", { class: "lf-pic" }), h("span", {}, l.name, l.private ? h("span", { class: "lf-mine" }, " 我的") : null));
          btn.querySelector(".lf-pic").innerHTML = l.svg;
          btn.onclick = () => change((sp) => {
            sp.layout = l.id === "auto" ? "" : l.id;
            sp.dirs = {};
            delete sp.place;
            delete sp.ends;
            delete sp.page;
          });
          grid.append(btn);
        }
      };
      const key = JSON.stringify([S.spec.dsl, S.spec.theme ?? "", S.spec.page ?? null]);
      const loadLayouts = () => {
        if (layCache.key === key) { fill(layCache.list); return; }
        grid.innerHTML = "";
        grid.append(h("p", { class: "lf-wait" }, "載入版面範本"));
        const my = ++layTok;
        post(api, "/layouts", { spec: S.spec, doc: opts.doc ?? "", width: 160 }).then((r) => {
          if (my !== layTok) return;
          layCache = { key, list: r.layouts ?? [] };
          fill(layCache.list);
        }).catch(() => {});
      };
      const layFold = h("details", { class: "lf-fold", open: S.layoutsOpen },
        h("summary", {}, "版面範本"),
        grid,
      );
      layFold.ontoggle = () => {
        S.layoutsOpen = layFold.open;
        if (layFold.open) loadLayouts();
      };
      if (S.layoutsOpen) loadLayouts();

      return secCard("尺寸與版面", ptPill, wChips, wRow, rRow, ...dirNodes, layFold);
    }

    function swatchPop(anchor, colours, pick) {
      const pop = h("div", { class: "menu lf-swatches" });
      for (const [nm, fill, line] of colours) {
        const x = h("button", { type: "button", title: nm, style: `background:#${fill};border:2px solid #${line}` });
        x.onclick = () => { pop.remove(); pick(fill, line); };
        pop.append(x);
      }
      const r = anchor.getBoundingClientRect();
      Object.assign(pop.style, { position: "fixed", left: `${Math.min(r.left, innerWidth - 240)}px`, top: `${r.bottom + 4}px`, width: "220px", zIndex: 1000 });
      dlg.append(pop);
      setTimeout(() => document.addEventListener("click", (e) => { if (!pop.contains(e.target)) pop.remove(); }, { once: true }));
    }

    function colourSection() {
      const kids = [];
      const themes = S.cat?.themes ?? [];
      if (themes.length) {
        const curTheme = S.spec.theme ?? "";
        const thSel = h("select", { class: "set-input", "aria-label": "圖形主題" },
          h("option", { value: "", selected: !curTheme }, "預設主題"),
          ...themes.map((t) => h("option", { value: t.id, selected: curTheme === t.id }, t.name || t.id)),
        );
        thSel.onchange = () => change((sp) => { if (thSel.value) sp.theme = thSel.value; else delete sp.theme; });
        kids.push(h("div", { class: "lf-f" }, h("span", { class: "k" }, "主題"), thSel));
      }

      const types = S.spec.types ?? [];
      const pal = S.cat?.palette ?? [];
      const addType = h("button", { type: "button", class: "btn small lf-inline-btn" }, ic("plus"), "種類");
      addType.onclick = () => {
        S.styleOpen = "colour";
        change((sp) => {
          sp.types ??= [];
          let n = sp.types.length + 1;
          while (sp.types.some((t) => t.id === `t${n}`)) n++;
          const [, fill, line] = pal[(sp.types.length) % Math.max(1, pal.length)] ?? ["", "EDEDED", "595959"];
          sp.types.push({ id: `t${n}`, label: "", fill, line });
        });
      };

      if (types.length) {
        kids.push(h("div", { class: "lf-sub-row" }, h("span", {}, "方塊種類"), addType));
        types.forEach((t, i) => {
          const sw = h("button", { type: "button", class: "lf-sw", "aria-label": "顏色", style: `background:#${t.fill};border:2px solid #${t.line}` });
          sw.onclick = () => swatchPop(sw, pal, (fill, line) => change((sp) => { sp.types[i] = { ...sp.types[i], fill, line }; }));
          const lab = h("input", { class: "set-input", value: t.label ?? "", placeholder: "種類名稱", "aria-label": "名稱" });
          lab.oninput = () => change((sp) => { sp.types[i].label = lab.value; }, `type-${i}`);
          const del = iconBtn("trash", "刪除", () => change((sp) => {
            const id = sp.types[i].id;
            sp.types.splice(i, 1);
            for (const m of [sp.blocks ?? {}, sp.nodes ?? {}]) for (const k of Object.keys(m)) if (m[k] === id) delete m[k];
          }), "ico small");
          kids.push(h("div", { class: "lf-f" }, sw, lab, del));
        });

        const typeSel = (val, set) => {
          const s = h("select", { class: "set-input" }, h("option", { value: "" }, "—"), ...types.map((t) => h("option", { value: t.id, selected: val === t.id }, t.label || t.id)));
          s.onchange = () => set(s.value);
          return s;
        };
        const assignFold = h("details", { class: "lf-fold", open: Object.keys(S.spec.nodes ?? {}).length > 0 || Object.keys(S.spec.blocks ?? {}).length > 0 || S.modsOpen },
          h("summary", {}, "套用到區塊與方塊"),
        );
        assignFold.ontoggle = () => { S.modsOpen = assignFold.open; };
        for (const bl of S.info.blocks ?? []) {
          const blLabel = bl.title || bl.id;
          assignFold.append(h("div", { class: "lf-f" }, h("span", { class: "k", title: blLabel }, blLabel), typeSel(S.spec.blocks?.[bl.id] ?? "", (v) => change((sp) => { sp.blocks ??= {}; if (v) sp.blocks[bl.id] = v; else delete sp.blocks[bl.id]; }))));
        }
        for (const n of S.info.nodes ?? []) {
          if (["label", "op"].includes(n.module)) continue;
          assignFold.append(h("div", { class: "lf-f" }, h("span", { class: "k", title: n.label || n.id }, n.id), typeSel(S.spec.nodes?.[n.id] ?? "", (v) => change((sp) => { sp.nodes ??= {}; if (v) sp.nodes[n.id] = v; else delete sp.nodes[n.id]; }))));
        }
        kids.push(assignFold);
      }

      return secCard("主題與配色", types.length ? null : addType, ...kids);
    }

    function linesSection() {
      const lines = S.info.lines ?? [];
      if (!lines.length) return null;
      const pal = S.cat?.palette ?? [];
      const inks = [["黑", "000000", "000000"], ["灰", "7F7F7F", "7F7F7F"], ...pal.map(([n, , l]) => [n, l, l])];
      const rows = lines.map((l) => {
        const look = S.spec.lines?.[l.id] ?? {};
        const color = look.color ?? l.color;
        const sw = h("button", { type: "button", class: "lf-sw", "aria-label": "顏色", style: `background:#${color}` });
        sw.onclick = () => swatchPop(sw, inks, (c) => change((sp) => { sp.lines ??= {}; sp.lines[l.id] = { ...(sp.lines[l.id] ?? {}), color: c }; }));
        const dash = h("select", { class: "set-input", "aria-label": "線型" }, ...DASHES.map(([v, t]) => h("option", { value: v, selected: (look.dash ?? l.dash) === v }, t)));
        dash.onchange = () => change((sp) => { sp.lines ??= {}; sp.lines[l.id] = { ...(sp.lines[l.id] ?? {}), dash: dash.value }; });
        const mean = h("input", { class: "set-input lf-line-note", value: look.meaning ?? "", placeholder: "圖例說明（選填）", "aria-label": "圖例說明" });
        mean.oninput = () => change((sp) => { sp.lines ??= {}; sp.lines[l.id] = { ...(sp.lines[l.id] ?? {}), meaning: mean.value }; }, `mean-${l.id}`);
        return h("div", { class: "lf-line-item" },
          h("div", { class: "lf-f" }, h("span", { class: "k" }, LINE_NAMES[l.id] ?? l.id), sw, dash),
          mean,
        );
      });
      return secCard("線條", null, ...rows);
    }

    function markSvg(key) {
      const [kind, id] = key.split(":");
      const svg = (inner) => { const s = h("span", { class: "lf-mark" }); s.innerHTML = `<svg viewBox="0 0 26 14" width="26" height="14">${inner}</svg>`; return s; };
      if (kind === "line") {
        const l = (S.info.lines ?? []).find((x) => x.id === id) ?? {};
        const look = S.spec.lines?.[id] ?? {};
        return svg(`<line x1="1" y1="7" x2="25" y2="7" stroke="#${look.color ?? l.color ?? "000000"}" stroke-width="1.6" stroke-dasharray="${DASH_SVG[look.dash ?? l.dash] ?? ""}"/>`);
      }
      const t = (S.spec.types ?? []).find((x) => x.id === id);
      return svg(t ? `<rect x="7" y="1" width="12" height="12" fill="#${t.fill}" stroke="#${t.line}"/>` : "");
    }

    function legendSection() {
      const lg = S.spec.legend ?? {};
      const show = lg.show || (lg.rows?.length ? "on" : "auto");
      const seg = (vals, cur, set) => h("span", { class: "lf-seg" }, ...vals.map(([v, t]) => { const x = h("button", { type: "button", "aria-pressed": String(cur === v) }, t); x.onclick = () => set(v); return x; }));
      const modeSeg = seg([["auto", "自動"], ["on", "自選"], ["off", "不放"]], show, (v) => {
        if (v === "on") S.styleOpen = "legend";
        change((sp) => {
          sp.legend ??= {};
          sp.legend.show = v;
          if (v === "on" && !(sp.legend.rows ?? []).length) sp.legend.rows = clone(S.info.suggestions ?? []);
        });
      });

      const kids = [];
      if (show === "on") {
        kids.push(h("div", { class: "lf-f" }, h("span", { class: "k" }, "位置"), seg([["below", "圖下方"], ["above", "圖上方"]], lg.pos || "below", (v) => change((sp) => { sp.legend.pos = v; }))));
        const rows = lg.rows ?? [];
        const all = [...rows, ...(S.info.suggestions ?? []).filter((s) => !rows.some((r) => r.key === s.key))];
        for (const r of all) {
          const on = rows.some((x) => x.key === r.key);
          const cb = h("input", { type: "checkbox", checked: on, "aria-label": "放進圖例" });
          cb.onchange = () => change((sp) => { sp.legend.rows = cb.checked ? [...(sp.legend.rows ?? []), { key: r.key, label: r.label }] : (sp.legend.rows ?? []).filter((x) => x.key !== r.key); });
          const lab = h("input", { type: "text", class: "set-input", value: r.label ?? "", disabled: !on, "aria-label": "文字" });
          lab.oninput = () => change((sp) => { const x = sp.legend.rows.find((y) => y.key === r.key); if (x) x.label = lab.value; }, `leg-${r.key}`);
          kids.push(h("label", { class: "lf-legrow" }, cb, markSvg(r.key), lab));
        }
      }
      return secCard("圖例", modeSeg, ...kids);
    }

    // ── Modules tab (增強積木與模組庫 + 自訂模組) ──
    const NETWORK_MODS = new Set(["encoder", "decoder", "autoencoder", "unet", "nn", "cuboid-seq", "feature-stack", "layer-bars", "badged-network"]);
    const CHART_MODS = new Set(["chart", "matrix", "vector-bar"]);
    const BASIC_MODS = new Set(["box", "op", "loss", "label", "icon", "image", "image-stack", "brace"]);

    function moduleCategory(m) {
      if (!m.builtin) return "custom";
      if (NETWORK_MODS.has(m.kind)) return "network";
      if (CHART_MODS.has(m.kind)) return "chart";
      if (BASIC_MODS.has(m.kind)) return "basic";
      const hay = `${m.kind} ${m.description || ""} ${(m.tags || []).join(" ")}`.toLowerCase();
      if (/(encoder|decoder|unet|neural|network|layer|conv|transformer|attention|cnn|mlp|resnet|vit)/.test(hay)) return "network";
      if (/(chart|plot|bar|matrix|vector|table|histogram|graph|scatter|bell)/.test(hay)) return "chart";
      return "basic";
    }

    function refreshModDrawerHint() {
      if (!modHintEl) return;
      modHintEl.hidden = false;
      modHintEl.innerHTML = "";
      if (S.selectedNode && S.modAction !== "insert") {
        modHintEl.className = "lf-mod-hint is-replace";
        const swapOff = h("button", { type: "button", class: "ghost lf-mod-swap", onclick: () => { S.modAction = "insert"; refreshModDrawerHint(); renderModList(); } }, "改為新增");
        modHintEl.append(h("span", {}, `已選「${S.selectedNode}」，點卡片直接替換或點按鈕插入`), swapOff);
      } else if (S.selectedNode && S.modAction === "insert") {
        modHintEl.className = "lf-mod-hint";
        const swapOn = h("button", { type: "button", class: "ghost lf-mod-swap", onclick: () => { S.modAction = "auto"; refreshModDrawerHint(); renderModList(); } }, "改為替換");
        modHintEl.append(h("span", {}, "點模組卡片新增到畫布"), swapOn);
      } else {
        modHintEl.className = "lf-mod-hint";
        modHintEl.append(h("span", {}, "點模組卡片即可插入畫布"));
      }
    }

    function modThumbEl(m, activeStyle) {
      const wantImg = !m.builtin || (Array.isArray(m.styles) && m.styles.length > 0);
      if (!wantImg) return modIconSvg(m.kind);
      const wrap = h("span", { class: "lf-mod-ico lf-mod-prev-wrap", "aria-hidden": "true" });
      const qs = new URLSearchParams({ kind: m.kind });
      if (activeStyle) qs.set("style", activeStyle);
      const img = h("img", {
        class: "lf-mod-prev",
        src: `${api}/module-preview?${qs}`,
        loading: "lazy",
        alt: "",
      });
      img.onerror = () => { wrap.replaceWith(modIconSvg(m.kind)); };
      wrap.append(img);
      return wrap;
    }

    function renderModList() {
      if (!modListEl) return;
      const all = S.cat?.modules ?? [];
      const q = S.modQuery.trim().toLowerCase();
      const filtered = all.filter((m) => {
        if (S.modFilter === "custom" && m.builtin) return false;
        if (S.modFilter === "network" && moduleCategory(m) !== "network" && !(m.tags || []).some((t) => /net|enc|dec|layer|conv|attn/i.test(String(t)))) return false;
        if (S.modFilter === "basic" && moduleCategory(m) !== "basic") return false;
        if (S.modFilter === "chart" && moduleCategory(m) !== "chart") return false;
        if (!q) return true;
        const loc = BUILTIN_MOD_INFO[m.kind];
        return (
          (m.kind ?? "").toLowerCase().includes(q)
          || (loc?.name ?? "").toLowerCase().includes(q)
          || (loc?.desc ?? "").toLowerCase().includes(q)
          || (m.description ?? "").toLowerCase().includes(q)
          || (m.tags ?? []).some((t) => String(t).toLowerCase().includes(q))
          || (m.styles ?? []).some((st) => String(st).toLowerCase().includes(q))
        );
      });
      modListEl.innerHTML = "";
      if (!filtered.length) {
        const emptyKids = [h("p", { class: "lf-meta-pill" }, S.modFilter === "custom" ? "尚未建立自訂模組" : "找不到符合的模組")];
        if (S.modFilter === "custom") {
          emptyKids.push(h("button", { type: "button", class: "btn small lf-accent-btn", onclick: () => openModuleCreator() }, ic("plus"), "建立第一個自訂模組"));
        }
        modListEl.append(h("div", { class: "lf-rempty" }, ...emptyKids));
        return;
      }

      const model = (m, st) => {
        const types = S.cat?.object_types ?? {};
        return ["encoder","decoder","unet","nn","autoencoder","cuboid-seq"].includes(m.kind)
          || (types[m.kind + "/" + st] ?? types[m.kind]) === "function";
      };
      const putModel = (m, st, replace) => {
        try {
          const res = dslInsertFunction(S.spec.dsl, m.kind, BUILTIN_MOD_INFO[m.kind]?.name || m.kind, {
            extra: st && st !== "default" ? "style=" + st : "", selected: S.selectedNode, edge: S.picked, replace,
          });
          change(sp => {
            sp.dsl = res.dsl;
            if (res.split) pruneEndsForDeletedEdge(sp, res.split);
          });
          S.selectedNode = res.id;
          S.picked = S.selectedGroup = null;
        } catch (e) { toast(e.message, { err:true }); }
      };
      const insertMod = (m, chosenStyle, loc) => {
        if (model(m, chosenStyle)) return putModel(m, chosenStyle, false);
        let newId = null;
        const extraStyle = chosenStyle && chosenStyle !== "default" ? `style=${chosenStyle}` : "";
        change((sp) => {
          const res = dslInsertNode(sp.dsl, m.kind, loc?.name || m.kind, {
            extra: extraStyle,
            afterNodeId: S.selectedNode,
          });
          sp.dsl = res.dsl;
          newId = res.id;
        });
        if (newId) {
          S.selectedNode = newId;
          S.picked = null;
          S.selectedGroup = null;
        }
      };

      const replaceMod = (m, chosenStyle) => {
        if (!S.selectedNode) return;
        if (model(m, chosenStyle)) return putModel(m, chosenStyle, true);
        const targetId = S.selectedNode;
        change((sp) => {
          let d = dslSetNodeModule(sp.dsl, targetId, m.kind);
          d = dslSetNodeParam(d, targetId, "object_type", null);
          if (chosenStyle && chosenStyle !== "default") d = dslSetNodeParam(d, targetId, "style", chosenStyle);
          sp.dsl = d;
        });
      };

      for (const m of filtered.slice(0, S.modLimit)) {
        const loc = BUILTIN_MOD_INFO[m.kind];
        const title = loc ? loc.name : m.kind;
        const desc = loc ? loc.desc : cleanModuleDesc(m.description);
        const styles = Array.isArray(m.styles) ? m.styles : [];
        const activeStyle = S.modStyles[m.kind] && styles.includes(S.modStyles[m.kind]) ? S.modStyles[m.kind] : (styles[0] ?? "");
        const fullTip = m.description ? `${m.kind} — ${m.description}` : m.kind;

        const delBtn = !m.builtin
          ? h("button", {
              type: "button",
              class: "lf-mod-del",
              title: `刪除自訂模組「${m.kind}」`,
              "aria-label": `刪除自訂模組 ${m.kind}`,
              onclick: async (ev) => {
                ev.stopPropagation();
                const stName = activeStyle || "default";
                const ok = window.LoreShell?.ask
                  ? (await window.LoreShell.ask(ev.currentTarget, [`刪除自訂模組「${m.kind} (${stName})」？`], [{ label: "刪除", value: true }, { label: "取消", value: null, primary: true }])) === true
                  : confirm(`刪除自訂模組「${m.kind} (${stName})」？`);
                if (!ok) return;
                try {
                  const r = await fetch(`${api}/modules/${encodeURIComponent(m.kind)}/${encodeURIComponent(stName)}`, { method: "DELETE" });
                  if (!r.ok) throw new Error(`${r.status}`);
                  await reloadCatalogue();
                  toast(`已刪除自訂模組「${m.kind}」`);
                } catch (err) {
                  toast(`刪除失敗：${err.message}`, { err: true });
                }
              },
            }, "×")
          : null;

        const styleChips = styles.length > 1
          ? h("div", { class: "lf-mod-styles" }, ...styles.map((st) => {
              const sb = h("button", {
                type: "button",
                class: "lf-mod-stchip",
                "aria-pressed": String(activeStyle === st),
                onclick: (ev) => {
                  ev.stopPropagation();
                  S.modStyles[m.kind] = st;
                  renderModList();
                },
              }, st);
              return sb;
            }))
          : null;

        const dualActs = S.selectedNode
          ? h("div", { class: "lf-mod-acts" },
              h("button", { type: "button", class: "btn small", onclick: (ev) => { ev.stopPropagation(); insertMod(m, activeStyle, loc); } }, "插入"),
              h("button", { type: "button", class: "btn small lf-accent-btn", onclick: (ev) => { ev.stopPropagation(); replaceMod(m, activeStyle); } }, "替換"),
            )
          : null;

        const badgeLbl = model(m, activeStyle) ? "輸入 → 模型 → 輸出" : !m.builtin ? "我的" : (m.level === "builtin" ? "內建" : m.level === "component" ? "元件" : "模組");
        const card = h("div", { class: "lf-mod-card", role: "button", tabindex: "0", title: fullTip },
          modThumbEl(m, activeStyle),
          h("div", { class: "lf-mod-body" },
            h("div", { class: "lf-mod-top" },
              h("span", { class: "lf-mod-kind" }, title, loc ? h("span", { class: "lf-mod-slug" }, m.kind) : null),
              h("span", { class: `lf-mod-lvl${!m.builtin ? " is-mine" : ""}` }, badgeLbl),
              delBtn,
            ),
            desc ? h("div", { class: "lf-mod-desc" }, desc) : null,
            styleChips,
            m.tags?.length && !styleChips ? h("div", { class: "lf-mod-tags" }, ...m.tags.slice(0, 4).map((t) => h("span", {}, t))) : null,
            dualActs,
          ),
        );
        const onCardActivate = () => {
          if (S.selectedNode && S.modAction !== "insert") replaceMod(m, activeStyle);
          else insertMod(m, activeStyle, loc);
        };
        card.onclick = onCardActivate;
        card.onkeydown = (ev) => { if (ev.key === "Enter" || ev.key === " ") { ev.preventDefault(); onCardActivate(); } };
        modListEl.append(card);
      }
      if (filtered.length > S.modLimit) {
        const more = h("button", { type: "button", class: "btn small", style: "margin-top:4px;justify-content:center" }, `顯示更多（剩餘 ${filtered.length - S.modLimit} 個）`);
        more.onclick = () => { S.modLimit += 60; renderModList(); };
        modListEl.append(more);
      }
    }

    function buildModulesTab(container) {
      const top = h("div", { class: "lf-mod-head" });
      const newModBtn = h("button", {
        type: "button",
        class: "btn small lf-accent-btn lf-newmod-btn",
        onclick: () => openModuleCreator(),
      }, ic("plus"), "新增自訂模組");

      modHintEl = h("div", { class: "lf-mod-hint" });
      refreshModDrawerHint();

      modSearchEl = h("input", { type: "search", class: "set-input", value: S.modQuery, placeholder: "搜尋模組，例如 decoder, unet, 網路…", "aria-label": "搜尋模組" });
      modSearchEl.oninput = () => { S.modQuery = modSearchEl.value; S.modLimit = 60; renderModList(); };

      const filters = [["all", "全部"], ["network", "網路架構"], ["basic", "基礎元件"], ["chart", "資料圖表"], ["custom", "我的模組"]];
      const fRow = h("div", { class: "lf-chips" });
      const fBtns = [];
      for (const [id, label] of filters) {
        const btn = h("button", { type: "button", class: "lf-chipbtn", "aria-pressed": String(S.modFilter === id) }, label);
        btn.onclick = () => {
          S.modFilter = id;
          S.modLimit = 60;
          for (const [fid, fb] of fBtns) fb.setAttribute("aria-pressed", String(fid === id));
          renderModList();
        };
        fBtns.push([id, btn]);
        fRow.append(btn);
      }
      top.append(newModBtn, modSearchEl, fRow, modHintEl);

      modListEl = h("div", { class: "lf-mod-list" });
      renderModList();
      container.append(top, modListEl);
    }

    // ── 助手 ──
    function buildAssist() {
      assist.innerHTML = "";
      const ta = h("textarea", { class: "set-input lf-ta", rows: 3, placeholder: "例：區塊 2 改成直的、圖例放下面", "aria-label": "要怎麼改" });
      const out = h("div", { class: "lf-alts" });
      const go = h("button", { type: "button", class: "btn small lf-accent-btn" }, "照這句改");
      const alts = h("button", { type: "button", class: "btn small" }, "幾種版面");
      const busy = (on) => { go.disabled = alts.disabled = on; if (on) { out.innerHTML = ""; out.append(h("p", { class: "lf-wait" }, "想一下")); } };
      go.onclick = async () => {
        if (!ta.value.trim() || !(S.spec.dsl ?? "").trim()) return;
        busy(true);
        try {
          const r = await post(api, "/assist", { mode: "adjust", spec: S.spec, request: ta.value, doc: opts.doc ?? "" });
          out.innerHTML = "";
          if (r.note) out.append(h("p", { class: "lf-note" }, r.note));
          if (r.question) out.append(h("p", { class: "lf-q" }, r.question));
          const keep = S.spec.discussion;
          change((sp) => { for (const k of Object.keys(sp)) delete sp[k]; Object.assign(sp, r.spec, { discussion: keep }); });
          out.append(h("ol", { class: "lf-changes" }, ...(r.changes ?? []).map((c) => h("li", {}, h("b", {}, c.path), " ", h("span", {}, `${JSON.stringify(c.before) ?? "—"} → ${JSON.stringify(c.after)}`), c.why ? h("i", {}, c.why) : null))));
        } catch (e) { out.innerHTML = ""; out.append(h("p", { class: "lf-note lf-err" }, e.message)); }
        busy(false);
      };
      alts.onclick = async () => {
        if (!(S.spec.dsl ?? "").trim()) return;
        busy(true);
        try {
          const r = await post(api, "/assist", { mode: "alternatives", spec: S.spec, request: ta.value, doc: opts.doc ?? "" });
          out.innerHTML = "";
          if (r.note) out.append(h("p", { class: "lf-note" }, r.note));
          for (const a of r.alternatives ?? []) {
            const pic = h("div", { class: "lf-pic" });
            pic.innerHTML = a.svg;
            const use = h("button", { type: "button", class: "btn small" }, "套用");
            use.onclick = () => change((sp) => { sp.layout = a.spec.layout ?? ""; sp.dirs = a.spec.dirs ?? {}; sp.legend = a.spec.legend ?? sp.legend; delete sp.place; delete sp.ends; });
            out.append(h("div", { class: "lf-alt" }, pic, h("p", {}, a.why), use));
          }
        } catch (e) { out.innerHTML = ""; out.append(h("p", { class: "lf-note lf-err" }, e.message)); }
        busy(false);
      };
      assist.append(ta, h("div", { class: "lf-row" }, go, alts), out);
    }

    renderDrawBar();
    refresh(true);
  }
})();
