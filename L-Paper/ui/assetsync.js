// L-Paper Wave 3 (#5 & #10):
// #5 Cross-App lore-plot / lore-flow Spec Export & Sync Panel (圖表與流程圖跨 App 資產同步面板)
// #10 LaTeX ⇄ Word Bidirectional Structure & OMML Readiness Analyzer (跨格式結構保留檢查)

const PCAssetSync = (() => {
  // Standard LaTeX / AMS / OMML math control sequences supported by lore-math / Pandoc OMML
  const STANDARD_OMML_MACROS = new Set([
    // Greek letters
    "alpha", "beta", "gamma", "delta", "epsilon", "varepsilon", "zeta", "eta", "theta", "vartheta",
    "iota", "kappa", "lambda", "mu", "nu", "xi", "pi", "varpi", "rho", "varrho", "sigma", "varsigma",
    "tau", "upsilon", "phi", "varphi", "chi", "psi", "omega",
    "Gamma", "Delta", "Theta", "Lambda", "Xi", "Pi", "Sigma", "Upsilon", "Phi", "Psi", "Omega",
    // Operators & relations
    "sum", "prod", "coprod", "int", "iint", "iiint", "oint", "lim", "limsup", "liminf",
    "sup", "inf", "max", "min", "arg", "argmin", "argmax", "det", "dim", "exp", "log", "ln", "lg",
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh",
    "Pr", "gcd", "deg", "hom", "ker", "mod", "bmod", "pmod", "pod",
    "pm", "mp", "times", "div", "cdot", "cdots", "ldots", "vdots", "ddots", "dots", "ast", "star",
    "circ", "bullet", "oplus", "ominus", "otimes", "oslash", "odot", "cup", "cap", "bigcup", "bigcap",
    "sqcup", "sqcap", "vee", "wedge", "bigvee", "bigwedge", "setminus", "wr",
    "leq", "le", "geq", "ge", "neq", "ne", "approx", "equiv", "sim", "simeq", "cong", "propto",
    "ll", "gg", "subset", "supset", "subseteq", "supseteq", "in", "notin", "ni", "mid", "parallel",
    "perp", "prec", "succ", "preceq", "succeq", "models", "vdash", "dashv", "asymp", "doteq",
    // Arrows
    "leftarrow", "rightarrow", "leftrightarrow", "Leftarrow", "Rightarrow", "Leftrightarrow",
    "to", "gets", "mapsto", "longmapsto", "longrightarrow", "longleftarrow", "Longrightarrow",
    "Longleftarrow", "iff", "implies", "impliedby", "uparrow", "downarrow", "updownarrow",
    "nearrow", "searrow", "swarrow", "nwarrow",
    // Accents, fonts, structures
    "frac", "dfrac", "tfrac", "cfrac", "sqrt", "binom", "tbinom", "dbinom", "choose",
    "hat", "widehat", "tilde", "widetilde", "bar", "overline", "underline", "vec", "dot", "ddot",
    "dddot", "acute", "grave", "breve", "check", "mathring", "overbrace", "underbrace",
    "overset", "underset", "stackrel", "substack", "limits", "nolimits",
    "mathbf", "mathit", "mathrm", "mathsf", "mathtt", "mathcal", "mathbb", "mathfrak", "mathscr",
    "boldsymbol", "bm", "pmb", "text", "textrm", "textbf", "textit", "textsf", "texttt", "mbox",
    "operatorname", "operatorname*", "displaystyle", "textstyle", "scriptstyle", "scriptscriptstyle",
    // Delimiters & spacing
    "left", "right", "big", "Big", "bigg", "Bigg", "bigl", "bigr", "Bigl", "Bigr", "biggl", "biggr",
    "langle", "rangle", "lfloor", "rfloor", "lceil", "rceil", "lvert", "rvert", "lVert", "rVert",
    "vert", "Vert", "backslash", "quad", "qquad", "enspace", "thinspace", "negthinspace", "hspace", "phantom",
    // Misc symbols & environments
    "infty", "partial", "nabla", "forall", "exists", "nexists", "neg", "lnot", "land", "lor",
    "emptyset", "varnothing", "aleph", "hbar", "ell", "wp", "Re", "Im", "prime", "angle", "triangle",
    "square", "blacksquare", "dagger", "ddagger", "top", "bot", "flat", "natural", "sharp",
    "begin", "end", "label", "tag", "notag", "nonumber", "qquad", "hline", "cline", "multicolumn",
    "matrix", "pmatrix", "bmatrix", "Bmatrix", "vmatrix", "Vmatrix", "smallmatrix", "cases", "aligned",
    "split", "gathered", "array", "cr", "newline", "color", "textcolor", "boxed",
    "ref", "eqref", "cite", "citep", "citet",
  ]);

  const HARDCODED_REF_RE = /\b(?:Tables?|Figures?|Fig\.|Sections?|Sec\.|Equations?|Eq\.|Algorithms?|Alg\.)\s*(?:\(\s*\d+(?:\.\d+)?\s*\)|\d+(?:\.\d+)?)\b/g;
  const REF_CMD_RE = /\\(?:eq|auto|c|page)?ref\s*\{([^}]*)\}/g;
  const LABEL_CMD_RE = /\\label\s*\{([^}]+)\}/g;
  const CITE_CMD_RE = /\\cite(?:p|t|alp|alt|author|year|num|s)?\*?(?:\[[^\]]*\]){0,2}\s*\{([^}]*)\}/g;
  const DISPLAY_ENV_RE = /\\begin\{(equation|align|alignat|flalign|gather|multline|eqnarray|split)(\*?)\}([\s\S]*?)\\end\{\1\2\}/g;

  function stripComments(src) {
    return String(src ?? "").replace(/(^|[^\\])%.*$/gm, "$1");
  }

  function findBracedCmd(text, cmdName) {
    const re = new RegExp(`\\\\${cmdName}\\*?\\s*(?:\\[[^\\]]*\\]\\s*)?\\{`, "g");
    const m = re.exec(text);
    if (!m) return null;
    const open = m.index + m[0].length - 1;
    let depth = 0;
    for (let i = open; i < text.length; i++) {
      if (text[i] === "\\") { i++; continue; }
      if (text[i] === "{") depth++;
      else if (text[i] === "}" && --depth === 0) {
        return text.slice(open + 1, i);
      }
    }
    return null;
  }

  function normalizeFigurePath(raw) {
    const p = String(raw ?? "").trim();
    if (!p) return "";
    if (/\.[A-Za-z0-9]{2,5}$/.test(p)) return p;
    return `${p}.pdf`;
  }

  // ── #5 Pure Figure Scanner & Asset Status Evaluator ──

  /**
   * Scan paper sections for all `\includegraphics` references along with their
   * surrounding `\label` and `\caption`.
   */
  function scanPaperFigures(sectionsList) {
    const secs = Array.isArray(sectionsList) ? sectionsList : [];
    const byFile = new Map();
    const out = [];

    secs.forEach((sec, si) => {
      const secName = sec?.title || sec?.file || `第 ${si + 1} 節`;
      const paras = sec?.paragraphs ?? [];
      paras.forEach((raw, pi) => {
        const clean = stripComments(raw);
        const re = /\\includegraphics\s*(?:\[[^\]]*\])?\s*\{([^}]+)\}/g;
        const label = findBracedCmd(clean, "label") || "";
        const caption = findBracedCmd(clean, "caption") || "";
        let m;
        while ((m = re.exec(clean))) {
          const rawPath = m[1].trim();
          const file = normalizeFigurePath(rawPath);
          if (!file) continue;
          const usage = { si, pi, section: secName, rawPath, label, caption };
          if (byFile.has(file)) {
            const entry = byFile.get(file);
            entry.usages.push(usage);
            if (!entry.label && label) entry.label = label;
            if (!entry.caption && caption) entry.caption = caption;
          } else {
            const entry = {
              file,
              rawPath,
              label,
              caption,
              si,
              pi,
              section: secName,
              usages: [usage],
            };
            byFile.set(file, entry);
            out.push(entry);
          }
        }
      });
    });

    return out;
  }

  /**
   * Evaluate whether a scanned figure is backed by `lore-plot`, `lore-flow`, or a static file,
   * whether its rendered image is stale compared to its spec, and produce a portable L-Slide JSON payload.
   */
  function evaluateAssetStatus(fig, plotSpec, flowSpec, meta = {}) {
    const kind = plotSpec ? "plot" : flowSpec ? "flow" : "static";
    const spec = plotSpec || flowSpec || null;
    let stale = false;
    if (spec && meta) {
      if (meta.specMtime && meta.imageMtime && Number(meta.specMtime) > Number(meta.imageMtime)) {
        stale = true;
      }
      if (meta.specHash && meta.renderedHash && meta.specHash !== meta.renderedHash) {
        stale = true;
      }
    }
    const statusLabel = kind === "static"
      ? "外部圖檔（無 Spec）"
      : stale
        ? "Spec 已更新・建議重繪"
        : "Spec 已同步";
    const exportPayload = spec
      ? {
          lore_asset_version: 1,
          kind: kind === "plot" ? "lore-plot" : "lore-flow",
          source_app: "L-Paper",
          file: fig.file,
          label: fig.label || "",
          caption: fig.caption || spec.caption || "",
          spec,
        }
      : null;

    return {
      ...fig,
      kind,
      spec,
      stale,
      statusLabel,
      exportPayload,
    };
  }

  // ── #10 Pure Word / OMML Readiness Analyzer ──

  function normalizeKnownMacros(knownMacros) {
    const set = new Set();
    if (!knownMacros) return set;
    const addKey = (k) => {
      const clean = String(k ?? "").trim().replace(/^\\/, "");
      if (clean) set.add(clean);
    };
    if (knownMacros instanceof Set) {
      knownMacros.forEach(addKey);
    } else if (Array.isArray(knownMacros)) {
      knownMacros.forEach(addKey);
    } else if (typeof knownMacros === "object") {
      Object.keys(knownMacros).forEach(addKey);
    }
    return set;
  }

  function extractMathBlocks(clean) {
    const blocks = [];
    let masked = clean;

    // 1. Display environments
    masked = masked.replace(DISPLAY_ENV_RE, (full, env, star, inner) => {
      blocks.push({ kind: "display", content: inner, env: env + star });
      return " ".repeat(full.length);
    });

    // 2. $$ ... $$
    masked = masked.replace(/\$\$([\s\S]*?)\$\$/g, (full, inner) => {
      blocks.push({ kind: "display", content: inner, env: "$$" });
      return " ".repeat(full.length);
    });

    // 3. \[ ... \]
    masked = masked.replace(/\\\[([\s\S]*?)\\\]/g, (full, inner) => {
      blocks.push({ kind: "display", content: inner, env: "\\[" });
      return " ".repeat(full.length);
    });

    // 4. \( ... \)
    masked = masked.replace(/\\\(([\s\S]*?)\\\)/g, (full, inner) => {
      blocks.push({ kind: "inline", content: inner, env: "\\(" });
      return " ".repeat(full.length);
    });

    // 5. Inline $ ... $ (ignoring escaped \$)
    const noEsc = masked.replace(/\\\$/g, "  ");
    const inlineRe = /\$([^$\n]+?)\$/g;
    let m;
    while ((m = inlineRe.exec(noEsc))) {
      blocks.push({ kind: "inline", content: m[1], env: "$" });
    }

    return blocks;
  }

  /**
   * Analyze LaTeX sections for Word (.docx) export & round-trip readiness:
   * - Counts display/inline math blocks that convert via lore-math OMML
   * - Flags unsupported custom macros inside math (not in standard LaTeX math or lore-notation macros)
   * - Checks cross-reference integrity (\ref/\eqref/\cite) & hardcoded numbers (`word::reference_findings` parity)
   */
  function analyzeWordSyncReadiness(sectionsList, knownMacros = {}) {
    const secs = Array.isArray(sectionsList) ? sectionsList : [];
    const known = normalizeKnownMacros(knownMacros);

    const definedLabels = new Set();
    secs.forEach((sec) => {
      if (sec?.tail) {
        for (const m of stripComments(sec.tail).matchAll(LABEL_CMD_RE)) {
          const k = m[1].trim();
          if (k) definedLabels.add(k);
        }
      }
      (sec?.paragraphs ?? []).forEach((raw) => {
        for (const m of stripComments(raw).matchAll(LABEL_CMD_RE)) {
          const k = m[1].trim();
          if (k) definedLabels.add(k);
        }
      });
    });

    let displayMath = 0;
    let inlineMath = 0;
    let refs = 0;
    let cites = 0;
    const unsupportedMacros = new Set();
    const findings = [];

    secs.forEach((sec, si) => {
      const secName = sec?.title || sec?.file || `第 ${si + 1} 節`;
      (sec?.paragraphs ?? []).forEach((raw, pi) => {
        const clean = stripComments(raw);
        if (!clean.trim()) return;

        // 1. Math & OMML macro check
        const mathBlocks = extractMathBlocks(clean);
        const flaggedHere = new Set();
        for (const blk of mathBlocks) {
          if (blk.kind === "display") displayMath++;
          else inlineMath++;

          const cmdRe = /\\([a-zA-Z@]+)/g;
          let cm;
          while ((cm = cmdRe.exec(blk.content))) {
            const name = cm[1];
            if (STANDARD_OMML_MACROS.has(name) || known.has(name)) continue;
            unsupportedMacros.add(`\\${name}`);
            if (!flaggedHere.has(name)) {
              flaggedHere.add(name);
              findings.push({
                severity: "warn",
                category: "omml_macro",
                si,
                pi,
                section: secName,
                macro: `\\${name}`,
                message: `數學式中使用未登錄自訂巨集 \\${name}，轉 Word OMML 時可能無法展開`,
                snippet: blk.content.replace(/\s+/g, " ").trim().slice(0, 72),
              });
            }
          }
        }

        // 2. \ref / \eqref integrity for Word cross-references
        for (const m of clean.matchAll(REF_CMD_RE)) {
          const keys = m[1].split(",").map((x) => x.trim()).filter(Boolean);
          if (!keys.length) {
            findings.push({
              severity: "err",
              category: "word_ref",
              si,
              pi,
              section: secName,
              message: `空的交叉引用指令 ${m[0]}，匯出 Word 後會失去編號`,
              snippet: m[0],
            });
            continue;
          }
          refs += keys.length;
          for (const k of keys) {
            if (!definedLabels.has(k)) {
              findings.push({
                severity: "err",
                category: "word_ref",
                si,
                pi,
                section: secName,
                message: `引用標籤 \\label{${k}} 未定義，Word 匯出將顯示為 [${k}]`,
                snippet: m[0],
              });
            }
          }
        }

        // 3. Hardcoded reference numbers (`word::reference_findings` parity)
        for (const m of clean.matchAll(HARDCODED_REF_RE)) {
          findings.push({
            severity: "warn",
            category: "word_hardcoded",
            si,
            pi,
            section: secName,
            message: `硬編碼編號「${m[0]}」在 Word 雙向對齊後無法自動重編，建議改用 \\ref / \\eqref`,
            snippet: m[0],
          });
        }

        // 4. \cite integrity
        for (const m of clean.matchAll(CITE_CMD_RE)) {
          const keys = m[1].split(",").map((x) => x.trim()).filter(Boolean);
          if (!keys.length) {
            findings.push({
              severity: "err",
              category: "word_cite",
              si,
              pi,
              section: secName,
              message: `空的文獻引用 ${m[0]}，Word 匯出時將遺漏書目編號`,
              snippet: m[0],
            });
          } else {
            cites += keys.length;
          }
        }
      });
    });

    const errCount = findings.filter((f) => f.severity === "err").length;
    const warnCount = findings.filter((f) => f.severity === "warn").length;
    return {
      ready: errCount === 0 && warnCount === 0,
      hasErrors: errCount > 0,
      stats: {
        displayMath,
        inlineMath,
        totalMath: displayMath + inlineMath,
        labels: definedLabels.size,
        refs,
        cites,
        unsupportedMacros: Array.from(unsupportedMacros),
      },
      findings,
    };
  }

  // ── Browser UI Integration (#5 Asset Sync Dialog) ──

  let dialog = null;

  const mk = (tag, cls, text) => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  };

  function getSections() {
    return typeof sections === "function" ? sections() : (window.state?.paper?.sections ?? []);
  }

  function paperBase() {
    const name = window.state?.paper?.name;
    return name ? `/api/papers/${encodeURIComponent(name)}` : null;
  }

  async function loadAssetsForPaper() {
    const base = paperBase();
    const figs = scanPaperFigures(getSections());
    if (!base) return [];

    // 1. Fetch all lore-plot specs in one call
    const plotMap = new Map();
    try {
      const r = await fetch(`${base}/plot/list`);
      if (r.ok) {
        const list = await r.json();
        if (Array.isArray(list)) {
          list.forEach((item) => {
            if (item?.file) plotMap.set(normalizeFigurePath(item.file), item);
          });
        }
      }
    } catch {}

    // 2. Merge with scanned figures (also include any plot files in figures/ even if not yet referenced)
    const allFigs = figs.slice();
    const seen = new Set(figs.map((f) => f.file));
    for (const [file, item] of plotMap.entries()) {
      if (!seen.has(file)) {
        seen.add(file);
        allFigs.push({
          file,
          rawPath: file,
          label: "",
          caption: item.spec?.caption || "",
          si: -1,
          pi: -1,
          section: "未插入正文",
          usages: [],
        });
      }
    }

    // 3. Probe lore-flow for figures not in plotMap
    const results = await Promise.all(
      allFigs.map(async (fig) => {
        const plotEntry = plotMap.get(fig.file);
        if (plotEntry) {
          return evaluateAssetStatus(fig, plotEntry.spec, null, {
            specMtime: plotEntry.spec_mtime,
            imageMtime: plotEntry.image_mtime,
          });
        }
        let flowSpec = null;
        let meta = {};
        try {
          const fr = await fetch(`${base}/flow?file=${encodeURIComponent(fig.file)}`);
          if (fr.ok) {
            const fd = await fr.json();
            flowSpec = fd?.spec ?? null;
            meta = { specMtime: fd?.spec_mtime, imageMtime: fd?.image_mtime };
          }
        } catch {}
        return evaluateAssetStatus(fig, null, flowSpec, meta);
      }),
    );

    return results;
  }

  async function copySpecJson(asset) {
    if (!asset?.exportPayload) return;
    const text = JSON.stringify(asset.exportPayload, null, 2);
    try {
      await navigator.clipboard.writeText(text);
      window.LoreShell?.toast?.(`已複製 ${asset.file} 的 Spec JSON（可直接匯入 L-Slide）`);
    } catch {
      window.LoreShell?.toast?.("無法存取剪貼簿，請手動複製", { err: true });
    }
  }

  async function reopenEditor(asset) {
    if (!asset?.file) return;
    if (dialog?.open) dialog.close();
    if (asset.kind === "plot") {
      const plotApi = window.PCPlot || window.PCFigPlot;
      if (plotApi?.reedit) {
        const ok = await plotApi.reedit(asset.file);
        if (!ok) window.LoreShell?.toast?.("找不到此圖的繪圖 Spec", { err: true });
        return;
      }
    } else if (asset.kind === "flow") {
      const flowApi = window.PCFlow || window.PCFigFlow;
      if (flowApi?.reedit) {
        const ok = await flowApi.reedit(asset.file);
        if (!ok) window.LoreShell?.toast?.("找不到此圖的流程圖 Spec", { err: true });
        return;
      }
    }
    window.LoreShell?.toast?.("目前頁面未載入對應圖表編輯器", { err: true });
  }

  async function openDialog() {
    if (!window.state?.paper) {
      window.LoreShell?.toast?.("先開啟一篇論文");
      return;
    }
    if (!dialog) {
      dialog = mk("dialog", "pc-wave3-dlg");
      dialog.id = "pcAssetSyncDialog";
      dialog.setAttribute("aria-label", "圖表與流程圖資產同步");
      document.body.append(dialog);
      dialog.addEventListener("click", (e) => {
        if (e.target === dialog) dialog.close();
      });
    }
    dialog.replaceChildren();

    const wrap = mk("div", "asset-dlg");
    const head = mk("div", "asset-head");
    head.append(mk("h2", "", "跨 App 圖表與流程圖資產同步"));
    const closeBtn = mk("button", "pf-close", "✕");
    closeBtn.type = "button";
    closeBtn.setAttribute("aria-label", "關閉");
    closeBtn.onclick = () => dialog.close();
    head.append(closeBtn);

    const body = mk("div", "asset-body");
    body.append(mk("div", "diff-empty", "正在掃描論文圖表與 Spec…"));

    wrap.append(head, body);
    dialog.append(wrap);
    dialog.showModal();

    const assets = await loadAssetsForPaper();
    body.replaceChildren();

    if (!assets.length) {
      body.append(mk("div", "diff-empty", "本篇論文目前沒有偵測到任何 \\includegraphics 圖檔或 lore-plot / lore-flow 資產。"));
      return;
    }

    const specCount = assets.filter((a) => a.kind !== "static").length;
    const summary = mk("div", "asset-summary");
    summary.append(
      mk("span", "", `共掃描 ${assets.length} 張圖表`),
      mk("span", "asset-summary-pill", `可同步 Spec：${specCount} 張`),
    );
    body.append(summary);

    const list = mk("div", "asset-list");
    assets.forEach((a) => {
      const card = mk("div", `asset-card${a.stale ? " stale" : ""}`);

      const top = mk("div", "asset-card-top");
      const kindText = a.kind === "plot" ? "lore-plot" : a.kind === "flow" ? "lore-flow" : "靜態圖檔";
      top.append(
        mk("span", `asset-kind ${a.kind}`, kindText),
        mk("span", "asset-file mono", a.file),
        mk("span", `asset-status${a.stale ? " warn" : a.kind !== "static" ? " ok" : ""}`, a.statusLabel),
      );

      const metaRow = mk("div", "asset-card-meta");
      const locText = a.si >= 0 ? `${a.section} · 第 ${a.pi + 1} 段` : a.section;
      metaRow.append(mk("span", "", locText));
      if (a.label) metaRow.append(mk("span", "mono", `\\label{${a.label}}`));

      card.append(top, metaRow);

      if (a.caption) {
        card.append(mk("div", "asset-caption", a.caption));
      }

      if (a.kind !== "static") {
        const acts = mk("div", "asset-actions");
        const copyBtn = mk("button", "ghost small", "複製 Spec JSON（給 L-Slide 匯入）");
        copyBtn.type = "button";
        copyBtn.onclick = () => copySpecJson(a);

        const editBtn = mk("button", a.stale ? "primary small" : "ghost small", a.stale ? "重繪並更新圖檔" : "重新開啟編輯器微調");
        editBtn.type = "button";
        editBtn.onclick = () => reopenEditor(a);

        acts.append(copyBtn, editBtn);
        card.append(acts);
      }

      list.append(card);
    });

    body.append(list);
  }

  function mountWritebarButton() {
    const bar = document.querySelector("#writebar");
    if (!bar || bar.querySelector("#wbAssetSync")) return;
    const grp = mk("div", "grp");
    const btn = mk("button", "wb-csv-btn wb-wave3-btn", "資產同步");
    btn.id = "wbAssetSync";
    btn.type = "button";
    btn.title = "檢視並匯出 lore-plot / lore-flow Spec JSON 至 L-Slide 或重新微調";
    btn.onmousedown = (e) => e.preventDefault();
    btn.onclick = () => openDialog();
    grp.append(btn);
    const vaultSlot = bar.querySelector("#paperVaultChip");
    if (vaultSlot) vaultSlot.before(grp);
    else bar.append(grp);
  }

  function injectInspectorButton() {
    const card = document.querySelector("#pcCtxInspector");
    if (!card || card.hidden) return;
    const kindBadge = card.querySelector(".ctx-insp-kind");
    if (!kindBadge || kindBadge.textContent !== "圖表") return;
    const acts = card.querySelector(".ctx-actions");
    if (!acts || acts.querySelector("#ctxAssetSyncBtn")) return;
    const btn = mk("button", "ghost", "資產同步");
    btn.id = "ctxAssetSyncBtn";
    btn.type = "button";
    btn.onclick = () => openDialog();
    acts.prepend(btn);
  }

  function init() {
    if (typeof document === "undefined") return;
    const start = () => {
      mountWritebarButton();
      const wb = document.querySelector("#writebar");
      if (wb) {
        new MutationObserver(() => mountWritebarButton()).observe(wb, { childList: true });
      }
      const right = document.querySelector("aside.right");
      if (right) {
        new MutationObserver(() => injectInspectorButton()).observe(right, { childList: true, subtree: true });
      }
    };
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
    else start();
  }

  init();

  return {
    scanPaperFigures,
    evaluateAssetStatus,
    analyzeWordSyncReadiness,
    open: openDialog,
  };
})();

if (typeof window !== "undefined") window.PCAssetSync = PCAssetSync;
if (typeof module !== "undefined" && module.exports) module.exports = PCAssetSync;
