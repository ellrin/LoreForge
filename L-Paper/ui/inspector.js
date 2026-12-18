// L-Paper UX Enhancements:
// #1 Contextual Inspector (Figure / Table / Equation property card at top of aside.right)
// #2 Left Sidebar Section Word Count & Paper Budget HUD
// #6 Spreadsheet CSV/TSV paste → LaTeX booktabs table converter & dialog

const PCInspector = (() => {
  const CJK_RE = /[\u3040-\u30ff\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff\uac00-\ud7af]|[\ud840-\ud87e][\udc00-\udfff]/g;
  const KEEP_TEXT_CMDS = new Set([
    "emph", "textbf", "textit", "textsl", "textsc", "texttt", "textrm", "textsf",
    "textup", "textmd", "textnormal", "underline", "uline", "hl", "mbox", "text",
    "enquote", "textquote", "caption", "section", "subsection", "subsubsection",
  ]);
  const MATH_ENVS = "equation|align|alignat|flalign|gather|multline|eqnarray|displaymath|math|split";
  const SKIP_ENVS = "verbatim|lstlisting|minted|comment|tikzpicture|pgfpicture";
  const BOOKTABS_RE = /\\(toprule|midrule|bottomrule|botrule|cmidrule)\b/;

  // ── Pure LaTeX Helpers ──

  function stripComments(src) {
    return String(src ?? "").replace(/(^|[^\\])%.*$/gm, "$1");
  }

  /** Return { start, open, close, value } of the first \cmd[opt]{...} with balanced braces. */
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
        return { start: m.index, open, close: i, value: text.slice(open + 1, i) };
      }
    }
    return null;
  }

  function replaceOrInsertBracedCmd(text, cmdName, nextValue, envEndRe) {
    const found = findBracedCmd(text, cmdName);
    const trimmed = String(nextValue ?? "").trim();
    if (found) {
      if (!trimmed) {
        // Remove the entire command line if cleared
        const before = text.slice(0, found.start).replace(/[ \t]*$/, "");
        const after = text.slice(found.close + 1).replace(/^[ \t]*\r?\n/, "");
        return before + (before && after && !before.endsWith("\n") ? "\n" : "") + after;
      }
      return text.slice(0, found.open + 1) + trimmed + text.slice(found.close);
    }
    if (!trimmed) return text;
    const line = `  \\${cmdName}{${trimmed}}\n`;
    const endMatch = envEndRe ? text.match(envEndRe) : null;
    if (endMatch) {
      const idx = endMatch.index;
      const prefix = text.slice(0, idx);
      const sep = prefix.endsWith("\n") ? "" : "\n";
      return prefix + sep + line + text.slice(idx);
    }
    return `${text}\n\\${cmdName}{${trimmed}}`;
  }

  function parseEnvPlacement(text, envPattern) {
    const re = new RegExp(`(\\\\begin\\{(?:${envPattern})\\*?\\})(?:\\[([^\\]]*)\\])?`);
    const m = text.match(re);
    return m ? (m[2] ?? "") : "";
  }

  function patchEnvPlacement(text, envPattern, placement) {
    const re = new RegExp(`(\\\\begin\\{(?:${envPattern})\\*?\\})(?:\\[[^\\]]*\\])?`);
    const clean = String(placement ?? "").replace(/[\[\]\s]/g, "");
    return text.replace(re, (_, head) => (clean ? `${head}[${clean}]` : head));
  }

  // ── #1 Block Detection & Parsing/Patching ──

  function detectBlockKind(text) {
    const clean = stripComments(text).trim();
    if (!clean) return null;
    if (/\\begin\{(?:figure\*?|wrapfigure)\}/.test(clean)) return "figure";
    if (/\\begin\{(?:table\*?|sidewaystable\*?)\}/.test(clean)) return "table";
    if (/\\begin\{(?:equation\*?|align\*?|gather\*?|multline\*?)\}/.test(clean)) return "equation";
    return null;
  }

  function parseFigure(text) {
    const src = String(text ?? "");
    const placement = parseEnvPlacement(src, "figure|wrapfigure");
    const caption = findBracedCmd(src, "caption")?.value ?? "";
    const label = findBracedCmd(src, "label")?.value ?? "";
    let width = "";
    let widthUnit = "\\linewidth";
    const inc = src.match(/\\includegraphics\s*(?:\[([^\]]*)\])?\s*\{([^}]*)\}/);
    if (inc && inc[1]) {
      const wm = inc[1].match(/\bwidth\s*=\s*([0-9.]*)\s*(\\(?:linewidth|textwidth|columnwidth))/);
      if (wm) {
        width = wm[1] === "" ? "1.0" : wm[1];
        widthUnit = wm[2];
      }
    }
    return { width, widthUnit, placement, caption, label, file: inc?.[2] ?? "" };
  }

  function patchFigure(text, patch = {}) {
    let out = String(text ?? "");
    if ("placement" in patch) {
      out = patchEnvPlacement(out, "figure|wrapfigure", patch.placement);
    }
    if ("width" in patch) {
      const wStr = String(patch.width ?? "").trim();
      const unit = patch.widthUnit || "\\linewidth";
      const val = wStr && wStr !== "1" && wStr !== "1.0" ? `${wStr}${unit}` : wStr ? unit : "";
      out = out.replace(/\\includegraphics\s*(?:\[([^\]]*)\])?(\s*\{[^}]*\})/, (full, opts, filePart) => {
        if (opts == null) {
          return val ? `\\includegraphics[width=${val}]${filePart}` : full;
        }
        const parts = opts.split(",").map((s) => s.trim()).filter(Boolean);
        const idx = parts.findIndex((p) => /^width\s*=/.test(p));
        if (val) {
          if (idx >= 0) parts[idx] = `width=${val}`;
          else parts.unshift(`width=${val}`);
        } else if (idx >= 0) {
          parts.splice(idx, 1);
        }
        return parts.length ? `\\includegraphics[${parts.join(", ")}]${filePart}` : `\\includegraphics${filePart}`;
      });
    }
    if ("caption" in patch) {
      out = replaceOrInsertBracedCmd(out, "caption", patch.caption, /\\end\{(?:figure\*?|wrapfigure)\}/);
    }
    if ("label" in patch) {
      out = replaceOrInsertBracedCmd(out, "label", patch.label, /\\end\{(?:figure\*?|wrapfigure)\}/);
    }
    return out;
  }

  function parseTableMeta(text) {
    const src = String(text ?? "");
    const placement = parseEnvPlacement(src, "table|sidewaystable");
    const caption = findBracedCmd(src, "caption")?.value ?? "";
    const label = findBracedCmd(src, "label")?.value ?? "";
    const booktabs = BOOKTABS_RE.test(stripComments(src));
    return { placement, caption, label, booktabs };
  }

  function patchTableMeta(text, patch = {}) {
    let out = String(text ?? "");
    if ("placement" in patch) {
      out = patchEnvPlacement(out, "table|sidewaystable", patch.placement);
    }
    if ("caption" in patch) {
      out = replaceOrInsertBracedCmd(out, "caption", patch.caption, /\\end\{(?:table\*?|sidewaystable\*?)\}/);
    }
    if ("label" in patch) {
      out = replaceOrInsertBracedCmd(out, "label", patch.label, /\\end\{(?:table\*?|sidewaystable\*?)\}/);
    }
    return out;
  }

  function parseEquation(text) {
    const src = String(text ?? "");
    const env = src.match(/\\begin\{(equation\*?|align\*?|gather\*?|multline\*?)\}/)?.[1] ?? "equation";
    const label = findBracedCmd(src, "label")?.value ?? "";
    return { env, label };
  }

  function patchEquation(text, patch = {}) {
    let out = String(text ?? "");
    if ("label" in patch) {
      out = replaceOrInsertBracedCmd(out, "label", patch.label, /\\end\{(?:equation\*?|align\*?|gather\*?|multline\*?)\}/);
    }
    return out;
  }

  // ── #2 Word Count & Budget Computation ──

  function groupEnd(s, i) {
    let d = 0;
    for (; i < s.length; i++) {
      if (s[i] === "\\") { i++; continue; }
      if (s[i] === "{") d++;
      else if (s[i] === "}" && --d === 0) return i + 1;
    }
    return s.length;
  }

  function countWords(src) {
    let s = stripComments(src);
    s = s.replace(/\$\$[\s\S]*?\$\$/g, " ").replace(/\\\[[\s\S]*?\\\]/g, " ");
    s = s.replace(new RegExp(`\\\\begin\\{(${MATH_ENVS}|${SKIP_ENVS})(\\*?)\\}[\\s\\S]*?\\\\end\\{\\1\\2\\}`, "g"), " ");
    s = s.replace(/\$[^$]*\$/g, " ").replace(/\\\([\s\S]*?\\\)/g, " ");
    let out = "";
    for (let i = 0; i < s.length; i++) {
      const ch = s[i];
      if (ch === "\\") {
        let j = i + 1;
        while (j < s.length && /[a-zA-Z@]/.test(s[j])) j++;
        const name = s.slice(i + 1, j);
        if (!name) { i++; out += " "; continue; }
        if (s[j] === "*") j++;
        while (s[j] === " ") j++;
        while (s[j] === "[") {
          const e = s.indexOf("]", j);
          if (e < 0) break;
          j = e + 1;
        }
        if (s[j] === "{" && !KEEP_TEXT_CMDS.has(name)) {
          j = groupEnd(s, j);
        } else if (s[j] === "{") {
          out += " ";
          i = j;
          continue;
        }
        out += " ";
        i = j - 1;
      } else if (ch === "~" || ch === "{" || ch === "}") {
        out += " ";
      } else {
        out += ch;
      }
    }
    const cjk = (out.match(CJK_RE) ?? []).length;
    const latin = out
      .replace(CJK_RE, " ")
      .split(/[\s\u3000-\u303f\uff00-\uffef]+/)
      .filter((t) => /[\p{L}\p{N}]/u.test(t)).length;
    return { words: latin, cjk, total: latin + cjk };
  }

  function countSectionWords(sec) {
    const paras = sec?.paragraphs ?? [];
    let words = 0, cjk = 0;
    for (const p of paras) {
      const r = countWords(p);
      words += r.words;
      cjk += r.cjk;
    }
    return { words, cjk, total: words + cjk };
  }

  function computeBudget(sectionsList, wordLimits) {
    const perSection = (sectionsList ?? []).map((sec) => countSectionWords(sec));
    const total = perSection.reduce((acc, x) => acc + x.total, 0);
    const limit = Number(wordLimits?.total ?? wordLimits?.words ?? 0) || null;
    const pct = limit ? Math.round((total / limit) * 100) : null;
    const over = limit ? total > limit : false;
    return { perSection, total, limit, pct, over };
  }

  // ── #6 CSV / TSV → LaTeX booktabs ──

  function parseCsvLine(line) {
    const cells = [];
    let cur = "";
    let inQuotes = false;
    for (let i = 0; i < line.length; i++) {
      const ch = line[i];
      if (inQuotes) {
        if (ch === '"') {
          if (line[i + 1] === '"') { cur += '"'; i++; }
          else inQuotes = false;
        } else {
          cur += ch;
        }
      } else if (ch === '"') {
        inQuotes = true;
      } else if (ch === ",") {
        cells.push(cur.trim());
        cur = "";
      } else {
        cur += ch;
      }
    }
    cells.push(cur.trim());
    return cells;
  }

  function isNumericCell(raw) {
    const s = String(raw ?? "").trim();
    if (!s || s === "-" || s === "—" || s === "–" || /^n\/?a$/i.test(s)) return true;
    // Allow numbers with sign, decimal, thousand commas, %, ±, scientific notation, comparisons, parenthesized std
    return /^[<>≤≥~≈±+\-]?\s*\$?\s*\d[\d,]*(?:\.\d+)?(?:[eE][+\-]?\d+)?%?(?:\s*(?:±|\+\/-|\\pm)\s*\d[\d,]*(?:\.\d+)?%?)?(?:\s*\(\d[\d,]*(?:\.\d+)?%?\))?\$?$/.test(s);
  }

  function escapeLatexCell(raw) {
    const s = String(raw ?? "").trim();
    if (!s) return "";
    // Preserve $...$ math segments while escaping %, _, &, # outside math
    return s.split(/(\$[^$]*\$)/g).map((part, idx) => {
      if (idx % 2 === 1) return part;
      return part
        .replace(/(?<!\\)%/g, "\\%")
        .replace(/(?<!\\)_/g, "\\_")
        .replace(/(?<!\\)&/g, "\\&")
        .replace(/(?<!\\)#/g, "\\#");
    }).join("");
  }

  function parseSpreadsheet(raw) {
    const lines = String(raw ?? "")
      .replace(/\r\n/g, "\n")
      .replace(/\r/g, "\n")
      .split("\n")
      .filter((l) => l.trim().length > 0);
    if (!lines.length) return { headers: [], rows: [], aligns: [] };
    const isTsv = lines[0].includes("\t");
    const grid = lines.map((l) => (isTsv ? l.split("\t").map((c) => c.trim()) : parseCsvLine(l)));
    const colCount = Math.max(...grid.map((r) => r.length));
    const norm = grid.map((r) => {
      const copy = r.slice();
      while (copy.length < colCount) copy.push("");
      return copy;
    });
    const headers = norm[0];
    const rows = norm.slice(1);
    const sampleRows = rows.length ? rows : [headers];
    const aligns = Array.from({ length: colCount }, (_, c) => {
      const nonEmpty = sampleRows.map((r) => r[c]).filter((v) => v.trim().length > 0);
      if (!nonEmpty.length) return "l";
      return nonEmpty.every(isNumericCell) ? "r" : "l";
    });
    return { headers, rows, aligns };
  }

  function csvToBooktabs(raw, opts = {}) {
    const parsed = parseSpreadsheet(raw);
    if (!parsed.headers.length) return "";
    const aligns = Array.isArray(opts.aligns) && opts.aligns.length === parsed.headers.length
      ? opts.aligns
      : parsed.aligns;
    const caption = String(opts.caption ?? "").trim();
    const label = String(opts.label ?? "").trim();
    const colSpec = aligns.join("");
    const fmtRow = (r) => "    " + r.map(escapeLatexCell).join(" & ") + " \\\\";
    const out = [
      "\\begin{table}[htbp]",
      "  \\centering",
    ];
    if (caption) out.push(`  \\caption{${caption}}`);
    if (label) out.push(`  \\label{${label}}`);
    out.push(`  \\begin{tabular}{${colSpec}}`);
    out.push("    \\toprule");
    out.push(fmtRow(parsed.headers));
    if (parsed.rows.length) {
      out.push("    \\midrule");
      parsed.rows.forEach((r) => out.push(fmtRow(r)));
    }
    out.push("    \\bottomrule");
    out.push("  \\end{tabular}");
    out.push("\\end{table}");
    return out.join("\n");
  }

  // ── Browser DOM Integration ──

  let ctxCard = null;
  let budgetHud = null;
  let csvDialog = null;
  let lastCurKey = "";
  let refreshTimer = null;
  let updatingNav = false;

  const mk = (tag, cls, text) => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  };

  function getSections() {
    return typeof sections === "function" ? sections() : (window.state?.paper?.sections ?? []);
  }

  function ensureInspectorCard() {
    if (ctxCard && ctxCard.isConnected) return ctxCard;
    const right = document.querySelector("aside.right");
    if (!right) return null;
    ctxCard = mk("section", "ctx-insp");
    ctxCard.id = "pcCtxInspector";
    ctxCard.hidden = true;
    right.prepend(ctxCard);
    return ctxCard;
  }

  async function applyParagraphPatch(si, pi, nextText, toastMsg) {
    const secs = getSections();
    if (!secs[si] || secs[si].paragraphs[pi] == null) return;
    if (secs[si].paragraphs[pi] === nextText) return;
    secs[si].paragraphs[pi] = nextText;
    try {
      if (typeof saveSection === "function") await saveSection(si);
      if (typeof refreshSection === "function") refreshSection(si);
      if (typeof refreshGit === "function") refreshGit();
      if (window.LoreShell?.toast) LoreShell.toast(toastMsg || "已更新段落屬性");
    } catch (e) {
      if (window.LoreShell?.toast) LoreShell.toast(`儲存失敗：${e.message}`, { err: true });
    }
    lastCurKey = "";
    renderInspector();
    refreshBudgetHud();
  }

  function renderInspector(force = false) {
    const card = ensureInspectorCard();
    if (!card) return;
    const paper = window.state?.paper;
    const cur = window.state?.cur;
    if (!paper || !cur) {
      card.hidden = true;
      lastCurKey = "";
      return;
    }
    const secs = getSections();
    const text = secs[cur.s]?.paragraphs?.[cur.p];
    if (typeof text !== "string") {
      card.hidden = true;
      lastCurKey = "";
      return;
    }
    const kind = detectBlockKind(text);
    if (!kind) {
      card.hidden = true;
      lastCurKey = "";
      return;
    }
    const key = `${paper.name}:${cur.s}:${cur.p}:${text}`;
    if (!force && key === lastCurKey && !card.hidden) return;
    lastCurKey = key;

    card.hidden = false;
    card.replaceChildren();

    const kindLabel = kind === "figure" ? "圖表" : kind === "table" ? "表格" : "公式";
    const head = mk("div", "ctx-insp-head");
    head.append(mk("span", "ctx-insp-kind", kindLabel));

    const body = mk("div", "ctx-insp-body");
    const si = cur.s, pi = cur.p;

    if (kind === "figure") {
      const info = parseFigure(text);
      head.append(mk("span", "ctx-insp-title", info.label || info.file || "圖片屬性"));
      const grid = mk("div", "ctx-grid");

      const fWidth = mk("label", "ctx-field span2");
      fWidth.append(mk("span", "", "寬度比例"));
      const wRow = mk("div", "ctx-width-row");
      const wIn = mk("input", "mono");
      wIn.type = "text";
      wIn.placeholder = "0.8";
      wIn.value = info.width;
      const uSel = mk("select");
      ["\\linewidth", "\\textwidth", "\\columnwidth"].forEach((u) => {
        const opt = mk("option", "", u);
        opt.value = u;
        if (u === info.widthUnit) opt.selected = true;
        uSel.append(opt);
      });
      wRow.append(wIn, uSel);
      fWidth.append(wRow);

      const fPlace = mk("label", "ctx-field");
      fPlace.append(mk("span", "", "浮動位置"));
      const pIn = mk("input", "mono");
      pIn.placeholder = "htbp";
      pIn.value = info.placement;
      fPlace.append(pIn);

      const fLab = mk("label", "ctx-field");
      fLab.append(mk("span", "", "標籤 \\label"));
      const lIn = mk("input", "mono");
      lIn.placeholder = "fig:example";
      lIn.value = info.label;
      fLab.append(lIn);

      const fCap = mk("label", "ctx-field span2");
      fCap.append(mk("span", "", "圖說 \\caption"));
      const cIn = mk("textarea");
      cIn.rows = 2;
      cIn.value = info.caption;
      fCap.append(cIn);

      grid.append(fWidth, fPlace, fLab, fCap);

      const acts = mk("div", "ctx-actions");
      const saveBtn = mk("button", "primary small", "儲存套用");
      saveBtn.type = "button";
      saveBtn.onclick = () => {
        const next = patchFigure(text, {
          width: wIn.value.trim(),
          widthUnit: uSel.value,
          placement: pIn.value.trim(),
          caption: cIn.value,
          label: lIn.value.trim(),
        });
        applyParagraphPatch(si, pi, next, "已更新圖片屬性");
      };
      acts.append(saveBtn);
      body.append(grid, acts);
    } else if (kind === "table") {
      const info = parseTableMeta(text);
      head.append(
        mk("span", "ctx-insp-title", info.label || "表格屬性"),
        mk("span", `ctx-insp-pill${info.booktabs ? " ok" : ""}`, info.booktabs ? "booktabs ✓" : "傳統橫線"),
      );
      const grid = mk("div", "ctx-grid");

      const fPlace = mk("label", "ctx-field");
      fPlace.append(mk("span", "", "浮動位置"));
      const pIn = mk("input", "mono");
      pIn.placeholder = "htbp";
      pIn.value = info.placement;
      fPlace.append(pIn);

      const fLab = mk("label", "ctx-field");
      fLab.append(mk("span", "", "標籤 \\label"));
      const lIn = mk("input", "mono");
      lIn.placeholder = "tab:results";
      lIn.value = info.label;
      fLab.append(lIn);

      const fCap = mk("label", "ctx-field span2");
      fCap.append(mk("span", "", "表題 \\caption"));
      const cIn = mk("textarea");
      cIn.rows = 2;
      cIn.value = info.caption;
      fCap.append(cIn);

      grid.append(fPlace, fLab, fCap);

      const acts = mk("div", "ctx-actions");
      const csvBtn = mk("button", "ghost", "從試算表貼上");
      csvBtn.type = "button";
      csvBtn.onclick = () => openCsvTableDialog();
      const saveBtn = mk("button", "primary small", "儲存套用");
      saveBtn.type = "button";
      saveBtn.onclick = () => {
        const next = patchTableMeta(text, {
          placement: pIn.value.trim(),
          caption: cIn.value,
          label: lIn.value.trim(),
        });
        applyParagraphPatch(si, pi, next, "已更新表格屬性");
      };
      acts.append(csvBtn, saveBtn);
      body.append(grid, acts);
    } else if (kind === "equation") {
      const info = parseEquation(text);
      head.append(
        mk("span", "ctx-insp-title", info.label || info.env),
        mk("span", "ctx-insp-pill", info.env),
      );
      const fLab = mk("label", "ctx-field");
      fLab.append(mk("span", "", "標籤 \\label"));
      const lIn = mk("input", "mono");
      lIn.placeholder = "eq:main";
      lIn.value = info.label;
      fLab.append(lIn);

      const acts = mk("div", "ctx-actions");
      const copyBtn = mk("button", "ghost", "複製 \\eqref");
      copyBtn.type = "button";
      copyBtn.onclick = async () => {
        const keyVal = lIn.value.trim();
        if (!keyVal) {
          window.LoreShell?.toast?.("請先填寫公式標籤", { err: true });
          return;
        }
        const snippet = `\\eqref{${keyVal}}`;
        try {
          await navigator.clipboard.writeText(snippet);
          window.LoreShell?.toast?.(`已複製 ${snippet}`);
        } catch {
          window.LoreShell?.toast?.(snippet);
        }
      };
      const saveBtn = mk("button", "primary small", "儲存套用");
      saveBtn.type = "button";
      saveBtn.onclick = () => {
        const next = patchEquation(text, { label: lIn.value.trim() });
        applyParagraphPatch(si, pi, next, "已更新公式標籤");
      };
      acts.append(copyBtn, saveBtn);
      body.append(fLab, acts);
    }

    card.append(head, body);
  }

  // ── #2 Left Sidebar Budget HUD & Nav Section Word Counts ──

  function ensureBudgetHud() {
    if (budgetHud && budgetHud.isConnected) return budgetHud;
    const left = document.querySelector("aside.left");
    const navHead = left?.querySelector(".nav-head");
    if (!left || !navHead) return null;
    budgetHud = mk("div", "budget-hud");
    budgetHud.id = "pcBudgetHud";
    budgetHud.hidden = true;
    navHead.after(budgetHud);
    return budgetHud;
  }

  function refreshBudgetHud() {
    const hud = ensureBudgetHud();
    const paper = window.state?.paper;
    if (!paper) {
      if (hud) hud.hidden = true;
      return;
    }
    const secs = getSections();
    const limits = paper.word_limits && Object.keys(paper.word_limits).length
      ? paper.word_limits
      : (paper.limits ?? {});
    const budget = computeBudget(secs, limits);

    if (hud) {
      hud.hidden = false;
      hud.classList.toggle("over", budget.over);
      hud.replaceChildren();
      const row = mk("div", "budget-row");
      row.append(mk("span", "budget-total", `${budget.total.toLocaleString("en-US")} 字`));
      if (budget.limit) {
        row.append(mk("span", "budget-meta", `${budget.pct}% / ${budget.limit.toLocaleString("en-US")}`));
      } else {
        row.append(mk("span", "budget-meta", `${secs.length} 章節`));
      }
      hud.append(row);
      if (budget.limit) {
        const track = mk("div", "budget-track");
        const fill = mk("div", "budget-fill");
        fill.style.width = `${Math.min(100, budget.pct)}%`;
        track.append(fill);
        hud.append(track);
      }
    }

    // Update subtle mono word count badge on each section button in #nav
    const nav = document.querySelector("#nav");
    if (!nav) return;
    updatingNav = true;
    try {
      nav.querySelectorAll(".sec[data-s]").forEach((li) => {
        const si = Number(li.dataset.s);
        const btn = li.querySelector(":scope > button.sec-head");
        const info = budget.perSection[si];
        if (!btn || !info) return;
        let badge = btn.querySelector(".nav-wc");
        const label = `${info.total.toLocaleString("en-US")}字`;
        if (!badge) {
          badge = mk("span", "nav-wc", label);
          const cnt = btn.querySelector(".count");
          if (cnt) cnt.before(badge);
          else btn.append(badge);
        } else if (badge.textContent !== label) {
          badge.textContent = label;
        }
      });
    } finally {
      updatingNav = false;
    }
  }

  // ── #6 Spreadsheet CSV/TSV → booktabs Dialog ──

  function openCsvTableDialog() {
    if (!window.state?.paper) {
      window.LoreShell?.toast?.("先開啟一篇論文");
      return;
    }
    if (!csvDialog) {
      csvDialog = mk("dialog");
      csvDialog.id = "pcCsvDialog";
      csvDialog.setAttribute("aria-label", "從試算表貼上表格");
      document.body.append(csvDialog);
      csvDialog.addEventListener("click", (e) => { if (e.target === csvDialog) csvDialog.close(); });
    }
    csvDialog.replaceChildren();

    const wrap = mk("div", "csv-dlg");
    const head = mk("div", "csv-head");
    head.append(mk("h2", "", "從試算表貼上（轉 booktabs）"));
    const closeBtn = mk("button", "pf-close", "✕");
    closeBtn.type = "button";
    closeBtn.setAttribute("aria-label", "關閉");
    closeBtn.onclick = () => csvDialog.close();
    head.append(closeBtn);

    const body = mk("div", "csv-body");
    const metaGrid = mk("div", "csv-meta-grid");

    const fCap = mk("label", "ctx-field");
    fCap.append(mk("span", "", "表題 \\caption"));
    const capIn = mk("input");
    capIn.placeholder = "實驗結果比較";
    fCap.append(capIn);

    const fLab = mk("label", "ctx-field");
    fLab.append(mk("span", "", "標籤 \\label"));
    const labIn = mk("input", "mono");
    labIn.value = "tab:results";
    fLab.append(labIn);

    metaGrid.append(fCap, fLab);

    const fRaw = mk("label", "ctx-field");
    fRaw.append(mk("span", "", "貼上 Excel / Google Sheets 或 CSV 內容（第一列為標題）"));
    const ta = mk("textarea");
    ta.placeholder = "Method\tAccuracy (%)\tTime (ms)\nBaseline\t84.2\t12.5\nOurs\t91.8\t9.4";
    fRaw.append(ta);

    const alignBar = mk("div", "csv-align-bar");
    const previewWrap = mk("div", "csv-preview-wrap");
    previewWrap.hidden = true;

    let customAligns = null;
    const ALIGN_CYCLE = { l: "c", c: "r", r: "l" };
    const ALIGN_LABEL = { l: "靠左 l", c: "置中 c", r: "靠右 r" };

    const redrawPreview = () => {
      const parsed = parseSpreadsheet(ta.value);
      alignBar.replaceChildren();
      previewWrap.replaceChildren();
      if (!parsed.headers.length) {
        customAligns = null;
        previewWrap.hidden = true;
        return;
      }
      if (!customAligns || customAligns.length !== parsed.headers.length) {
        customAligns = parsed.aligns.slice();
      }
      parsed.headers.forEach((h, idx) => {
        const chip = mk("button", "csv-align-chip", `${h || `欄 ${idx + 1}`}：${ALIGN_LABEL[customAligns[idx]]}`);
        chip.type = "button";
        chip.onclick = () => {
          customAligns[idx] = ALIGN_CYCLE[customAligns[idx]] || "l";
          redrawPreview();
        };
        alignBar.append(chip);
      });

      const tbl = mk("table", "csv-preview-tbl");
      const thead = mk("thead");
      const htr = mk("tr");
      parsed.headers.forEach((h, idx) => {
        const th = mk("th", "", h);
        th.style.textAlign = customAligns[idx] === "r" ? "right" : customAligns[idx] === "c" ? "center" : "left";
        htr.append(th);
      });
      thead.append(htr);
      tbl.append(thead);

      const tbody = mk("tbody");
      parsed.rows.slice(0, 8).forEach((row) => {
        const tr = mk("tr");
        row.forEach((cell, idx) => {
          const td = mk("td", "", cell);
          td.style.textAlign = customAligns[idx] === "r" ? "right" : customAligns[idx] === "c" ? "center" : "left";
          tr.append(td);
        });
        tbody.append(tr);
      });
      tbl.append(tbody);
      previewWrap.append(tbl);
      previewWrap.hidden = false;
    };

    ta.oninput = () => { customAligns = null; redrawPreview(); };

    body.append(metaGrid, fRaw, alignBar, previewWrap);

    const foot = mk("div", "csv-foot");
    const cancelBtn = mk("button", "ghost", "取消");
    cancelBtn.type = "button";
    cancelBtn.onclick = () => csvDialog.close();
    const insertBtn = mk("button", "primary small", "插入表格");
    insertBtn.type = "button";
    insertBtn.onclick = async () => {
      const latex = csvToBooktabs(ta.value, {
        caption: capIn.value,
        label: labIn.value,
        aligns: customAligns,
      });
      if (!latex) {
        window.LoreShell?.toast?.("請先貼上表格內容", { err: true });
        return;
      }
      csvDialog.close();
      const activeTa = document.querySelector("#paper .para textarea");
      if (activeTa && window.PCWrite?.block) {
        await window.PCWrite.block(latex, latex.length);
        return;
      }
      const secs = getSections();
      const si = Math.max(0, Math.min(window.state?.cur?.s ?? 0, secs.length - 1));
      const sec = secs[si];
      if (!sec) return;
      const at = sec.paragraphs.length ? (window.state?.cur?.p ?? 0) + 1 : 0;
      sec.paragraphs.splice(at, 0, latex);
      try {
        if (typeof saveSection === "function") await saveSection(si);
        window.state.cur = { s: si, p: at };
        if (typeof refreshSection === "function") refreshSection(si);
        if (typeof refreshGit === "function") refreshGit();
        window.LoreShell?.toast?.("已插入 booktabs 表格");
      } catch (e) {
        window.LoreShell?.toast?.(`儲存失敗：${e.message}`, { err: true });
      }
      renderInspector(true);
      refreshBudgetHud();
    };
    foot.append(cancelBtn, insertBtn);

    wrap.append(head, body, foot);
    csvDialog.append(wrap);
    csvDialog.showModal();
    setTimeout(() => ta.focus());
  }

  function mountWritebarCsvButton() {
    const bar = document.querySelector("#writebar");
    if (!bar || bar.querySelector("#wbCsvTable")) return;
    const grp = mk("div", "grp");
    const btn = mk("button", "wb-csv-btn", "貼上試算表");
    btn.id = "wbCsvTable";
    btn.type = "button";
    btn.title = "從 Excel / CSV 貼上並自動轉為 booktabs 表格";
    btn.onmousedown = (e) => e.preventDefault();
    btn.onclick = () => openCsvTableDialog();
    grp.append(btn);
    const vaultSlot = bar.querySelector("#paperVaultChip");
    if (vaultSlot) vaultSlot.before(grp);
    else bar.append(grp);
  }

  // ── Observers & Boot ──

  function scheduleRefresh() {
    clearTimeout(refreshTimer);
    refreshTimer = setTimeout(() => {
      renderInspector();
      refreshBudgetHud();
      mountWritebarCsvButton();
    }, 60);
  }

  function init() {
    if (typeof document === "undefined") return;
    const start = () => {
      ensureInspectorCard();
      ensureBudgetHud();
      mountWritebarCsvButton();
      scheduleRefresh();

      const paper = document.querySelector("#paper");
      if (paper) {
        paper.addEventListener("click", () => setTimeout(() => renderInspector(), 20));
        paper.addEventListener("focusin", () => setTimeout(() => renderInspector(), 20));
        new MutationObserver(scheduleRefresh).observe(paper, { childList: true, subtree: false });
      }
      const nav = document.querySelector("#nav");
      if (nav) {
        nav.addEventListener("click", () => setTimeout(() => renderInspector(), 20));
        new MutationObserver(() => {
          if (!updatingNav) scheduleRefresh();
        }).observe(nav, { childList: true, subtree: false });
      }
      const wb = document.querySelector("#writebar");
      if (wb) {
        new MutationObserver(() => mountWritebarCsvButton()).observe(wb, { childList: true });
      }
    };
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
    else start();
  }

  init();

  return {
    detectBlockKind,
    parseFigure,
    patchFigure,
    parseTableMeta,
    patchTableMeta,
    parseEquation,
    patchEquation,
    countWords,
    countSectionWords,
    computeBudget,
    parseSpreadsheet,
    csvToBooktabs,
    openCsvTableDialog,
    renderInspector,
    refreshBudgetHud,
  };
})();

if (typeof window !== "undefined") window.PCInspector = PCInspector;
if (typeof module !== "undefined" && module.exports) module.exports = PCInspector;
