// L-Paper UX Enhancement #3:
// Live Autocomplete for \ref / \eqref, \cite / \citep / \citet, and lore-notation / LaTeX macros.

const PCAutocomplete = (() => {
  const COMMON_MACROS = [
    { key: "\\textbf{}", badge: "格式", sub: "粗體文字" },
    { key: "\\emph{}", badge: "格式", sub: "強調斜體" },
    { key: "\\textit{}", badge: "格式", sub: "斜體文字" },
    { key: "\\texttt{}", badge: "格式", sub: "等寬字體" },
    { key: "\\ref{}", badge: "參照", sub: "引用標籤" },
    { key: "\\eqref{}", badge: "參照", sub: "引用公式編號" },
    { key: "\\cite{}", badge: "引用", sub: "引用文獻" },
    { key: "\\citep{}", badge: "引用", sub: "括號文獻引用" },
    { key: "\\citet{}", badge: "引用", sub: "行內作者引用" },
    { key: "\\label{}", badge: "標籤", sub: "定義交叉參照標籤" },
    { key: "\\caption{}", badge: "圖表", sub: "圖表說明" },
    { key: "\\footnote{}", badge: "註腳", sub: "頁尾註腳" },
    { key: "\\frac{}{}", badge: "數學", sub: "分數" },
    { key: "\\sqrt{}", badge: "數學", sub: "平方根" },
    { key: "\\sum", badge: "數學", sub: "連加符號 ∑" },
    { key: "\\prod", badge: "數學", sub: "連乘符號 ∏" },
    { key: "\\int", badge: "數學", sub: "積分符號 ∫" },
    { key: "\\partial", badge: "數學", sub: "偏微分 ∂" },
    { key: "\\nabla", badge: "數學", sub: "梯度 ∇" },
    { key: "\\mathbb{}", badge: "數學", sub: "黑板粗體 ℝ, 𝔼" },
    { key: "\\mathcal{}", badge: "數學", sub: "花體字母" },
    { key: "\\mathrm{}", badge: "數學", sub: "正體數學符號" },
    { key: "\\alpha", badge: "希臘", sub: "α" },
    { key: "\\beta", badge: "希臘", sub: "β" },
    { key: "\\gamma", badge: "希臘", sub: "γ" },
    { key: "\\delta", badge: "希臘", sub: "δ" },
    { key: "\\epsilon", badge: "希臘", sub: "ε" },
    { key: "\\theta", badge: "希臘", sub: "θ" },
    { key: "\\lambda", badge: "希臘", sub: "λ" },
    { key: "\\mu", badge: "希臘", sub: "μ" },
    { key: "\\sigma", badge: "希臘", sub: "σ" },
    { key: "\\omega", badge: "希臘", sub: "ω" },
    { key: "\\leq", badge: "符號", sub: "≤" },
    { key: "\\geq", badge: "符號", sub: "≥" },
    { key: "\\approx", badge: "符號", sub: "≈" },
    { key: "\\neq", badge: "符號", sub: "≠" },
    { key: "\\times", badge: "符號", sub: "×" },
    { key: "\\cdot", badge: "符號", sub: "·" },
    { key: "\\pm", badge: "符號", sub: "±" },
    { key: "\\infty", badge: "符號", sub: "∞" },
    { key: "\\begin{}", badge: "環境", sub: "開始 LaTeX 環境" },
    { key: "\\includegraphics[width=0.8\\linewidth]{}", badge: "圖表", sub: "插入圖片" },
  ];

  // ── Pure Functions ──

  /**
   * Detect autocomplete trigger before `caret` in `text`.
   * Returns { kind: "ref"|"cite"|"macro", prefix, start, cmd } or null.
   */
  function detectTrigger(text, caret) {
    const before = String(text ?? "").slice(0, caret);

    // 1. \ref{... or \eqref{... or \autoref{... or \cref{...
    const refM = before.match(/\\(eq|auto|c)?ref\{([^}\s]*)$/);
    if (refM) {
      const fullInside = refM[2];
      const lastComma = fullInside.lastIndexOf(",");
      const prefix = lastComma >= 0 ? fullInside.slice(lastComma + 1).trimStart() : fullInside;
      return {
        kind: "ref",
        cmd: `${refM[1] || ""}ref`,
        prefix,
        start: caret - prefix.length,
      };
    }

    // 2. \cite{..., \citep{..., \citet{..., \citeauthor{... (supports optional [...] args and comma-separated keys)
    const citeM = before.match(/\\(cite(?:p|t|alp|alt|author|year)?\*?)(?:\[[^\]]*\])*\{([^}\n]*)$/);
    if (citeM) {
      const fullInside = citeM[2];
      const lastComma = fullInside.lastIndexOf(",");
      const rawPrefix = lastComma >= 0 ? fullInside.slice(lastComma + 1) : fullInside;
      if (/\s/.test(rawPrefix.trimStart())) return null;
      const prefix = rawPrefix.trimStart();
      return {
        kind: "cite",
        cmd: citeM[1],
        prefix,
        start: caret - prefix.length,
      };
    }

    // 3. \<macroPrefix (>= 2 ASCII letters, not inside an unclosed \ref{ or \cite{)
    const macroM = before.match(/(?:^|[^\\])\\([a-zA-Z]{2,})$/);
    if (macroM) {
      const prefix = macroM[1];
      return {
        kind: "macro",
        cmd: "macro",
        prefix,
        start: caret - prefix.length - 1, // includes leading backslash
      };
    }

    return null;
  }

  function labelBadge(key, context) {
    const k = String(key ?? "").toLowerCase();
    if (k.startsWith("fig:") || k.startsWith("fig-") || k.startsWith("fig_")) return "圖";
    if (k.startsWith("tab:") || k.startsWith("tab-") || k.startsWith("tbl:")) return "表";
    if (k.startsWith("eq:") || k.startsWith("eq-") || k.startsWith("eqn:")) return "式";
    if (k.startsWith("sec:") || k.startsWith("subsec:") || k.startsWith("ch:")) return "節";
    if (k.startsWith("alg:")) return "算";
    if (k.startsWith("thm:") || k.startsWith("lem:") || k.startsWith("def:")) return "定";
    const ctx = String(context ?? "");
    if (/\\begin\{(?:figure\*?|wrapfigure)\}/.test(ctx)) return "圖";
    if (/\\begin\{(?:table\*?|sidewaystable\*?)\}/.test(ctx)) return "表";
    if (/\\begin\{(?:equation\*?|align\*?|gather\*?|multline\*?)\}/.test(ctx)) return "式";
    if (/\\(?:sub)*section\*?\{/.test(ctx)) return "節";
    return "標";
  }

  /** Extract all \label{...} items from sections list. */
  function extractLabels(sectionsList) {
    const out = [];
    const seen = new Set();
    for (const sec of sectionsList ?? []) {
      const secTitle = sec?.title || sec?.file || "";
      const chunks = [];
      if (sec?.tail) chunks.push(sec.tail);
      for (const p of sec?.paragraphs ?? []) chunks.push(p);
      for (const chunk of chunks) {
        const clean = String(chunk ?? "").replace(/(^|[^\\])%.*$/gm, "$1");
        if (!clean.includes("\\label")) continue;
        for (const m of clean.matchAll(/\\label\s*\{([^}]+)\}/g)) {
          const key = m[1].trim();
          if (!key || seen.has(key)) continue;
          seen.add(key);
          out.push({
            key,
            badge: labelBadge(key, clean),
            sub: secTitle,
          });
        }
      }
    }
    return out;
  }

  /** Filter items by prefix (prefix matches ranked ahead of substring matches). */
  function filterItems(items, prefix, limit = 12) {
    const q = String(prefix ?? "").trim().toLowerCase();
    if (!q) return items.slice(0, limit);
    const starts = [];
    const contains = [];
    for (const item of items) {
      const key = String(item.key ?? "").toLowerCase();
      const bareKey = key.startsWith("\\") ? key.slice(1) : key;
      const sub = String(item.sub ?? "").toLowerCase();
      if (bareKey.startsWith(q) || key.startsWith(q)) starts.push(item);
      else if (bareKey.includes(q) || sub.includes(q)) contains.push(item);
    }
    return [...starts, ...contains].slice(0, limit);
  }

  /**
   * Apply a chosen completion item to `text` at `caret` using `trigger`.
   * Closes `}` for ref/cite if not already right after caret.
   * For macros ending with `{}`, places caret inside `{}`.
   */
  function applyCompletion(text, caret, trigger, value) {
    const src = String(text ?? "");
    const before = src.slice(0, trigger.start);
    const after = src.slice(caret);
    if (trigger.kind === "ref" || trigger.kind === "cite") {
      const hasClose = after.startsWith("}");
      const insert = hasClose ? value : `${value}}`;
      const nextText = before + insert + after;
      const nextCaret = before.length + value.length + 1; // right after `}`
      return { text: nextText, caret: nextCaret };
    }
    // Macro
    const nextText = before + value + after;
    const emptyBrace = value.indexOf("{}");
    const nextCaret = emptyBrace >= 0
      ? before.length + emptyBrace + 1
      : before.length + value.length;
    return { text: nextText, caret: nextCaret };
  }

  // ── Browser Runtime & Caches ──

  let refsCache = null;
  let refsLoading = false;
  let notationCache = { paper: null, items: [] };
  let notationLoading = null;

  let pop = null;
  let activeTa = null;
  let activeTrigger = null;
  let activeItems = [];
  let activeIdx = 0;

  const mk = (tag, cls, text) => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  };

  async function ensureRefs() {
    if (Array.isArray(window.state?.refs) && window.state.refs.length) {
      return window.state.refs;
    }
    if (refsCache) return refsCache;
    if (refsLoading) return [];
    refsLoading = true;
    try {
      const r = await api("/api/refs");
      refsCache = Array.isArray(r?.refs) ? r.refs : [];
    } catch {
      refsCache = [];
    } finally {
      refsLoading = false;
    }
    return refsCache;
  }

  async function ensureNotationMacros() {
    const paperName = window.state?.paper?.name;
    if (!paperName) return [];
    if (notationCache.paper === paperName) return notationCache.items;
    if (notationLoading === paperName) return notationCache.items;
    notationLoading = paperName;
    try {
      const r = await api(`/api/papers/${encodeURIComponent(paperName)}/notation`);
      const entries = r?.notation?.entries ?? [];
      const seen = new Set();
      const items = [];
      for (const e of entries) {
        const raw = e?.macro || e?.cmd || (typeof e?.latex === "string" && /^\\[a-zA-Z]{2,}$/.test(e.latex.trim()) ? e.latex.trim() : "");
        if (!raw) continue;
        const key = raw.startsWith("\\") ? raw : `\\${raw}`;
        if (seen.has(key)) continue;
        seen.add(key);
        items.push({
          key,
          badge: "符號",
          sub: e.meaning || e.desc || e.name || e.latex || "lore-notation",
        });
      }
      notationCache = { paper: paperName, items };
    } catch {
      notationCache = { paper: paperName, items: [] };
    } finally {
      notationLoading = null;
    }
    return notationCache.items;
  }

  function closePop() {
    if (pop) {
      pop.remove();
      pop = null;
    }
    activeTrigger = null;
    activeItems = [];
    activeIdx = 0;
  }

  function caretPosition(ta, idx) {
    const cs = getComputedStyle(ta);
    const mirror = document.createElement("div");
    const props = [
      "boxSizing", "width", "paddingTop", "paddingRight", "paddingBottom", "paddingLeft",
      "borderTopWidth", "borderRightWidth", "borderBottomWidth", "borderLeftWidth",
      "fontFamily", "fontSize", "fontWeight", "fontStyle", "letterSpacing", "lineHeight",
      "whiteSpace", "wordWrap", "overflowWrap",
    ];
    Object.assign(mirror.style, {
      position: "fixed", left: "-9999px", top: "0", visibility: "hidden",
      whiteSpace: "pre-wrap", wordWrap: "break-word",
    });
    props.forEach((k) => { mirror.style[k] = cs[k]; });
    mirror.textContent = ta.value.slice(0, idx);
    const mark = document.createElement("span");
    mark.textContent = "\u200b";
    mirror.append(mark);
    document.body.append(mirror);
    const r = ta.getBoundingClientRect();
    const lh = parseFloat(cs.lineHeight) || (parseFloat(cs.fontSize) || 14) * 1.45;
    const left = Math.max(r.left + 8, Math.min(r.left + mark.offsetLeft - ta.scrollLeft, r.right - 20));
    const top = Math.max(r.top, Math.min(r.top + mark.offsetTop - ta.scrollTop, r.bottom - lh));
    mirror.remove();
    return { left, top, bottom: top + lh };
  }

  function pickItem(idx) {
    if (!activeTa || !activeTrigger || !activeItems[idx]) return;
    const chosen = activeItems[idx];
    const res = applyCompletion(activeTa.value, activeTa.selectionStart, activeTrigger, chosen.key);
    activeTa.value = res.text;
    activeTa.setSelectionRange(res.caret, res.caret);
    activeTa.dispatchEvent(new Event("input", { bubbles: true }));
    activeTa.focus();
    closePop();
  }

  function renderPop(ta, trigger, items) {
    if (!items.length) { closePop(); return; }
    activeTa = ta;
    activeTrigger = trigger;
    activeItems = items;
    activeIdx = 0;

    if (!pop) {
      pop = mk("div", "ac-pop");
      pop.setAttribute("role", "listbox");
      document.body.append(pop);
    }
    pop.replaceChildren();

    items.forEach((it, i) => {
      const btn = mk("button", `ac-item${i === 0 ? " on" : ""}`);
      btn.type = "button";
      btn.setAttribute("role", "option");
      btn.append(mk("span", "ac-badge", it.badge || "項"));
      const main = mk("span", "ac-main");
      main.append(mk("span", "ac-key", it.key));
      if (it.sub) main.append(mk("span", "ac-sub", it.sub));
      btn.append(main);
      btn.onmousedown = (e) => { e.preventDefault(); pickItem(i); };
      btn.onmouseenter = () => highlight(i);
      pop.append(btn);
    });
    pop.append(mk("div", "ac-hint", "↑↓ 選擇 · Enter / Tab 插入 · Esc 關閉"));

    const pos = caretPosition(ta, ta.selectionStart);
    const pw = pop.offsetWidth || 280;
    const ph = pop.offsetHeight || 200;
    const left = Math.max(8, Math.min(pos.left, window.innerWidth - pw - 8));
    const top = pos.bottom + 6 + ph > window.innerHeight - 8 && pos.top - ph - 6 > 8
      ? pos.top - ph - 6
      : Math.max(8, Math.min(pos.bottom + 6, window.innerHeight - ph - 8));
    pop.style.left = `${left}px`;
    pop.style.top = `${top}px`;
  }

  function highlight(nextIdx) {
    if (!pop || !activeItems.length) return;
    activeIdx = ((nextIdx % activeItems.length) + activeItems.length) % activeItems.length;
    pop.querySelectorAll(".ac-item").forEach((elItem, i) => {
      const on = i === activeIdx;
      elItem.classList.toggle("on", on);
      if (on) elItem.scrollIntoView({ block: "nearest" });
    });
  }

  async function updateForTextarea(ta) {
    if (!ta || ta.selectionStart !== ta.selectionEnd) { closePop(); return; }
    const trigger = detectTrigger(ta.value, ta.selectionStart);
    if (!trigger) { closePop(); return; }

    let pool = [];
    if (trigger.kind === "ref") {
      const secs = typeof sections === "function" ? sections() : (window.state?.paper?.sections ?? []);
      pool = extractLabels(secs);
    } else if (trigger.kind === "cite") {
      const list = await ensureRefs();
      // Re-check caret hasn't moved while awaiting
      if (document.activeElement !== ta) return;
      pool = list.map((r) => ({
        key: r.key,
        badge: r.year ? String(r.year) : "文獻",
        sub: [r.authors, r.title].filter(Boolean).join(" — "),
      }));
    } else if (trigger.kind === "macro") {
      const notationItems = await ensureNotationMacros();
      if (document.activeElement !== ta) return;
      const seen = new Set(notationItems.map((x) => x.key));
      pool = [...notationItems, ...COMMON_MACROS.filter((x) => !seen.has(x.key))];
    }

    const filtered = filterItems(pool, trigger.prefix, 12);
    renderPop(ta, trigger, filtered);
  }

  function init() {
    if (typeof document === "undefined") return;
    const attach = () => {
      const paper = document.querySelector("#paper");
      if (!paper) return;

      paper.addEventListener("input", (e) => {
        const ta = e.target;
        if (!ta?.matches?.(".para textarea")) return;
        updateForTextarea(ta);
      });

      paper.addEventListener("keydown", (e) => {
        if (!pop || !activeTa || e.target !== activeTa) return;
        if (e.isComposing) return;
        if (e.key === "ArrowDown") {
          e.preventDefault();
          e.stopPropagation();
          highlight(activeIdx + 1);
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          e.stopPropagation();
          highlight(activeIdx - 1);
        } else if (e.key === "Enter" || e.key === "Tab") {
          if (activeItems[activeIdx]) {
            e.preventDefault();
            e.stopPropagation();
            pickItem(activeIdx);
          }
        } else if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          closePop();
        }
      }, true);

      paper.addEventListener("focusout", (e) => {
        if (e.target === activeTa) {
          setTimeout(() => {
            if (document.activeElement !== activeTa) closePop();
          }, 120);
        }
      });

      document.addEventListener("mousedown", (e) => {
        if (pop && !pop.contains(e.target) && e.target !== activeTa) closePop();
      });
    };

    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", attach);
    else attach();
  }

  init();

  return {
    detectTrigger,
    extractLabels,
    filterItems,
    applyCompletion,
    close: closePop,
  };
})();

if (typeof window !== "undefined") window.PCAutocomplete = PCAutocomplete;
if (typeof module !== "undefined" && module.exports) module.exports = PCAutocomplete;
