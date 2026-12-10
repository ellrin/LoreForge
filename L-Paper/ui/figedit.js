// Figure 1-click per-cell hover HUD, drag-and-drop swap, and interactive Multi-Panel Grid Editor.
// - Single-panel figures: pre-warms /plot and /flow concurrently; shows L-Shelf glass HUD pill.
// - Multi-panel figures: anchors glass HUD pill on each hovered panel cell with primary
//   「換此格圖片」(replaces ONLY the N-th \includegraphics) + 「組圖排版…」; supports drag-and-drop
//   of local PNG/JPG/PDF files directly onto any cell.
// - Interactive Multi-Panel Grid Editor (openGridEditor / insertGrid): visual Rows × Columns matrix
//   with editable headers, row labels, thumbnails, 1-click swap & drag-and-drop, serializing clean
//   publication-ready LaTeX \begin{figure*}[t] ... \begin{tabular} ... \end{figure*}.
(() => {
  const base = () => `/api/papers/${encodeURIComponent(state.paper.name)}`;
  const cacheKey = (path) => `${state.paper?.name ?? ""}\0${path}`;
  const known = new Map();    // "${paper}\0${path}" → "plot" | "flow" | null
  const inflight = new Map(); // "${paper}\0${path}" → Promise<"plot" | "flow" | null>
  const ACCEPT_RE = /\.(png|jpe?g|pdf|eps)$/i;

  async function toolOf(path) {
    if (!path || !state.paper) return null;
    const key = cacheKey(path);
    if (known.has(key)) return known.get(key);
    if (inflight.has(key)) return inflight.get(key);
    const urlBase = base();
    const q = encodeURIComponent(path);
    const p = Promise.all([
      fetch(`${urlBase}/plot?file=${q}`).then((r) => (r?.ok ? "plot" : null)).catch(() => null),
      fetch(`${urlBase}/flow?file=${q}`).then((r) => (r?.ok ? "flow" : null)).catch(() => null),
    ]).then(([plotRes, flowRes]) => {
      const tool = plotRes || flowRes || null;
      known.set(key, tool);
      inflight.delete(key);
      return tool;
    }).catch(() => {
      inflight.delete(key);
      return null;
    });
    inflight.set(key, p);
    return p;
  }

  function cachedToolOf(path) {
    if (!path || !state.paper) return undefined;
    const key = cacheKey(path);
    return known.has(key) ? known.get(key) : undefined;
  }

  const rawPathOf = (elOrImg) => {
    if (!elOrImg) return "";
    if (elOrImg.tagName === "IMG") return elOrImg._path || "";
    const ds = elOrImg.dataset?.src;
    if (ds) return ds;
    const img = elOrImg.querySelector?.("img");
    return img?._path || "";
  };

  const specPathOf = (img) => {
    const p = rawPathOf(img);
    if (!p) return null;
    return /\.pdf$/i.test(p) ? p : /\.(png|jpe?g|eps|svg)$/i.test(p) ? null : `${p}.pdf`;
  };

  /** Replace ONLY the `panelIdx`-th (0-based) uncommented `\includegraphics` in `oldTex`. */
  function replaceNthIncludeGraphics(oldTex, newPath, panelIdx = 0) {
    const re = /(\\includegraphics\*?\s*(?:\[[^\]]*\])?\s*\{)([^}]*)(\})/g;
    let idx = 0;
    let replaced = false;
    const tex = String(oldTex ?? "").replace(re, (full, pre, _oldPath, post, offset, src) => {
      const lineStart = src.lastIndexOf("\n", offset) + 1;
      const beforeOnLine = src.slice(lineStart, offset);
      if (/(?<!\\)%/.test(beforeOnLine)) return full;
      if (idx++ === panelIdx) {
        replaced = true;
        return `${pre}${newPath}${post}`;
      }
      return full;
    });
    return { tex, replaced, count: idx };
  }

  /** Replace the N-th `\fbox{...}` / `\framebox{...}` placeholder cell with `\includegraphics`. */
  function replaceNthPlaceholderBox(oldTex, newPath, phIdx = 0, widthSpec = "0.22\\textwidth") {
    const src = String(oldTex ?? "");
    const re = /\\(?:fbox|framebox)\b/g;
    let m, seen = 0;
    while ((m = re.exec(src))) {
      const lineStart = src.lastIndexOf("\n", m.index) + 1;
      if (/(?<!\\)%/.test(src.slice(lineStart, m.index))) continue;
      let j = m.index + m[0].length;
      while (src[j] === " ") j++;
      for (let k = 0; k < 2 && src[j] === "["; k++) {
        let d = 0;
        for (; j < src.length; j++) {
          if (src[j] === "{") d++;
          else if (src[j] === "}") d--;
          else if (src[j] === "]" && d === 0) { j++; break; }
        }
        while (src[j] === " ") j++;
      }
      if (src[j] !== "{") continue;
      let depth = 0, end = j;
      for (; end < src.length; end++) {
        if (src[end] === "\\") { end++; continue; }
        if (src[end] === "{") depth++;
        else if (src[end] === "}" && --depth === 0) { end++; break; }
      }
      if (seen++ === phIdx) {
        return {
          tex: src.slice(0, m.index) + `\\includegraphics[width=${widthSpec}]{${newPath}}` + src.slice(end),
          replaced: true,
        };
      }
      re.lastIndex = end;
    }
    return { tex: src, replaced: false };
  }

  function sanitizeFilename(origPath, uploadedName, label, panelIdx = 0, oldTex = "") {
    const extMatch = String(uploadedName || "").match(ACCEPT_RE);
    const ext = (extMatch ? extMatch[1] : "png").toLowerCase().replace("jpeg", "jpg");
    const origStem = String(origPath || "").replace(/^figures\//, "").replace(/\.[^.\/]+$/, "");
    // Avoid overwriting a shared placeholder file used by multiple panels in the same figure
    const escapedOrig = String(origPath || "").replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const origOccurrences = origPath && oldTex
      ? (oldTex.match(new RegExp(`\\{${escapedOrig}\\}`, "g"))?.length ?? 0)
      : 0;
    const isGeneric = !origStem || /^(placeholder|todo|missing|tbd|example-image)/i.test(origStem) || origOccurrences > 1;
    const uploadedStem = String(uploadedName || "").replace(/\.[^.]+$/, "");
    const fromLabel = String(label || "").replace(/^[a-z]+:/i, "");
    const rawStem = !isGeneric
      ? origStem
      : uploadedStem || (fromLabel ? `${fromLabel}-p${panelIdx + 1}` : `figure-p${panelIdx + 1}`);
    const stem = rawStem.replace(/[^A-Za-z0-9._-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 52) || `figure-p${panelIdx + 1}`;
    return `${stem}.${ext}`;
  }

  async function uploadFigureFile(file, fname) {
    const up = await fetch(`${base()}/figures?file=${encodeURIComponent(fname)}`, {
      method: "POST",
      body: file,
    });
    if (!up.ok) throw new Error(await up.text());
    const res = await up.json();
    return res.path || `figures/${fname}`;
  }

  function isMultiPanel(fig) {
    if (!fig) return false;
    if (fig.classList.contains("is-multipanel")) return true;
    if (Number(fig.dataset.panelCount) > 1) return true;
    if (fig.querySelector(".tex-figgrid, .tex-figgrid-table")) return true;
    return fig.querySelectorAll(".tex-panel-slot, .img").length > 1;
  }

  let bar = null, cur = null, curFig = null, curSlot = null, pinned = false, hideTimer = 0, renderSeq = 0;

  function cancelHide() {
    clearTimeout(hideTimer);
    hideTimer = 0;
  }

  function scheduleHide() {
    if (pinned) return;
    cancelHide();
    hideTimer = setTimeout(() => {
      if (!pinned) hide();
    }, 140);
  }

  function clearActiveMarks() {
    document.querySelectorAll("#paper .tex-figure.fig-picked").forEach((f) => f.classList.remove("fig-picked"));
    document.querySelectorAll("#paper .tex-panel-slot.panel-active").forEach((s) => s.classList.remove("panel-active"));
  }

  function hide() {
    cancelHide();
    bar?.remove();
    bar = null;
    clearActiveMarks();
    cur = null;
    curFig = null;
    curSlot = null;
    pinned = false;
  }

  function place() {
    if (!bar || !cur?.isConnected) return hide();
    const r = cur.getBoundingClientRect();
    if (!r.width && !r.height) return;
    const bw = bar.offsetWidth || 200;
    const bh = bar.offsetHeight || 38;
    const left = Math.max(8, Math.min(r.right - bw - 6, innerWidth - bw - 8));
    const top = Math.max(54, Math.min(r.top + 6, innerHeight - bh - 8));
    Object.assign(bar.style, { left: `${left}px`, top: `${top}px` });
  }

  async function uploadAndReplacePanel(paraEl, panelIdx, file, origPath = "", phIdx = -1) {
    if (!state.paper || !paraEl) return;
    const si = Number(paraEl.dataset.s);
    const pi = Number(paraEl.dataset.p);
    const sec0 = sections()[si];
    const oldTex0 = sec0?.paragraphs?.[pi] ?? "";
    const labelMatch = oldTex0.match(/\\label\{([^}]+)\}/);
    const fname = sanitizeFilename(origPath, file.name, labelMatch?.[1], Math.max(0, panelIdx), oldTex0);
    try {
      const newPath = await uploadFigureFile(file, fname);
      const sec = sections()[si];
      if (!sec || typeof sec.paragraphs?.[pi] !== "string") throw new Error("無法讀取該章節段落");
      const oldTex = sec.paragraphs[pi];
      let nextTex;
      if (panelIdx >= 0) {
        const res = replaceNthIncludeGraphics(oldTex, newPath, panelIdx);
        if (res.replaced) {
          nextTex = res.tex;
        } else if (/\\fbox\{|\\framebox\{/.test(oldTex)) {
          const ph = replaceNthPlaceholderBox(oldTex, newPath, Math.max(0, phIdx), "\\linewidth");
          nextTex = ph.replaced ? ph.tex : oldTex.replace(/^[^\n]*\\(?:fbox|framebox)\{[^\n]*$/m, `\\includegraphics[width=\\linewidth]{${newPath}}`);
        } else if (/\\caption\{/.test(oldTex)) {
          nextTex = oldTex.replace(/\\caption\{/, `\\includegraphics[width=\\linewidth]{${newPath}}\n\\caption{`);
        } else {
          throw new Error("此段落不含 \\includegraphics 或圖片佔位框");
        }
      } else {
        // Placeholder cell inside a multi-panel grid (\fbox / \framebox)
        const ph = replaceNthPlaceholderBox(oldTex, newPath, Math.max(0, phIdx));
        if (!ph.replaced) throw new Error("找不到對應的佔位圖片格");
        nextTex = ph.tex;
      }
      sec.paragraphs[pi] = nextTex;
      await saveSection(si);
      if (origPath) known.delete(cacheKey(origPath));
      known.delete(cacheKey(newPath));
      if (typeof refreshSection === "function") refreshSection(si);
      reload(newPath, newPath);
      if (typeof refreshGit === "function") refreshGit();
      hide();
      LoreShell.toast(`已置換圖片：${newPath}`, { ms: 4000 });
    } catch (e) {
      LoreShell.toast(`置換圖片失敗：${e.message}`, { err: true, ms: 6000 });
    }
  }

  async function replaceImage(targetEl, explicitPanelIdx) {
    if (!state.paper || !targetEl) return;
    const paraEl = targetEl.closest(".para[data-s][data-p]");
    if (!paraEl) return LoreShell.toast("找不到對應的圖片段落", { err: true });
    const figEl = targetEl.closest(".tex-figure") || paraEl.querySelector(".tex-figure");
    const slot = targetEl.closest?.(".tex-panel-slot, .img") || figEl?.querySelector(".tex-panel-slot, .img");
    const panelIdx = typeof explicitPanelIdx === "number"
      ? explicitPanelIdx
      : (slot?.dataset?.panelIdx != null ? Number(slot.dataset.panelIdx) : 0);
    const origPath = rawPathOf(slot || targetEl);
    let phIdx = -1;
    if (panelIdx < 0 && figEl && slot) {
      const phSlots = [...figEl.querySelectorAll(".tex-panel-slot[data-placeholder-cell='1']")];
      phIdx = Math.max(0, phSlots.indexOf(slot));
    }

    const input = document.createElement("input");
    input.type = "file";
    input.accept = ".png,.jpg,.jpeg,.pdf,.eps,image/png,image/jpeg,application/pdf";
    input.onchange = async () => {
      const f = input.files?.[0];
      if (!f) return;
      await uploadAndReplacePanel(paraEl, panelIdx, f, origPath, phIdx);
    };
    input.click();
  }

  function mkBtn(label, iconName, onClick, primary = false) {
    const b = document.createElement("button");
    b.type = "button";
    b.className = primary ? "fig-edit fig-primary" : "fig-edit";
    b.setAttribute("aria-label", label);
    b.title = label;
    b.append(window.icon ? window.icon(iconName) : "✎");
    const lbl = document.createElement("span");
    lbl.textContent = label;
    b.append(lbl);
    b.onmousedown = (e) => e.stopPropagation();
    b.onclick = (e) => { e.stopPropagation(); onClick(); };
    return b;
  }

  function renderButtons(figEl, slotEl, img, specPath, tool, multi) {
    if (!bar) return;
    bar.replaceChildren();
    if (multi) {
      if (slotEl) {
        const panelIdx = slotEl.dataset?.panelIdx != null ? Number(slotEl.dataset.panelIdx) : 0;
        bar.append(mkBtn("換此格圖片", "image", () => replaceImage(slotEl, panelIdx), true));
        bar.append(mkBtn("組圖排版…", "tableStyle", () => { hide(); openGridEditor(figEl); }, false));
      } else {
        bar.append(mkBtn("組圖排版…", "tableStyle", () => { hide(); openGridEditor(figEl); }, true));
      }
      place();
      return;
    }
    // Single-panel figure: LorePlot / LoreFlow primary button FIRST when editable
    if (tool && specPath) {
      const label = tool === "flow" ? "編輯流程圖" : "編輯圖表";
      bar.append(mkBtn(label, tool === "flow" ? "graph" : "chart", async () => {
        const p = specPath;
        hide();
        if (tool === "flow") await window.PCFlow?.reedit(p); else await window.PCPlot?.reedit(p);
      }, true));
    }
    bar.append(mkBtn(img ? "置換圖片…" : "上傳圖片…", "image", () => replaceImage(slotEl || figEl, 0), !(tool && specPath)));
    bar.append(mkBtn("組圖排版…", "tableStyle", () => { hide(); openGridEditor(figEl); }, false));
    place();
  }

  function showHud(targetEl, pin) {
    if (!state.paper || !targetEl) return;
    const figEl = targetEl.closest?.(".tex-figure") || targetEl;
    if (!figEl || !figEl.isConnected) return;
    const multi = isMultiPanel(figEl);
    const slotEl = targetEl.closest?.(".tex-panel-slot, .img") || (!multi ? figEl.querySelector(".tex-panel-slot, .img") : null);
    const anchorEl = multi && slotEl ? slotEl : figEl;
    const img = (slotEl || figEl).querySelector?.("img") || (targetEl.tagName === "IMG" ? targetEl : null);
    const specPath = !multi ? specPathOf(img) : null;
    cancelHide();

    if (!bar || !bar.isConnected) {
      bar = document.createElement("div");
      bar.id = "pcFigHud";
      bar.className = "fig-hud-bar";
      bar.addEventListener("mouseenter", cancelHide);
      bar.addEventListener("mouseleave", scheduleHide);
      document.body.append(bar);
    }

    clearActiveMarks();
    cur = anchorEl;
    curFig = figEl;
    curSlot = slotEl;
    if (pin) {
      pinned = true;
      figEl.classList.add("fig-picked");
    }
    if (multi && slotEl) slotEl.classList.add("panel-active");

    const seq = ++renderSeq;
    if (multi) {
      renderButtons(figEl, slotEl, img, null, null, true);
      return;
    }
    const cached = cachedToolOf(specPath);
    if (cached !== undefined) {
      renderButtons(figEl, slotEl, img, specPath, cached, false);
      return;
    }
    renderButtons(figEl, slotEl, img, specPath, null, false);
    if (specPath) {
      toolOf(specPath).then((tool) => {
        if (seq !== renderSeq || curFig !== figEl || !bar?.isConnected) return;
        if (tool) renderButtons(figEl, slotEl, img, specPath, tool, false);
      });
    }
  }

  async function pick(targetEl) {
    showHud(targetEl, true);
  }

  // Hover pre-warm + per-cell HUD pill on #paper .tex-figure
  document.addEventListener("mouseover", (e) => {
    if (!state.paper) return;
    const fig = e.target.closest?.("#paper .tex-figure");
    if (!fig) return;
    const multi = isMultiPanel(fig);
    const slot = e.target.closest?.("#paper .tex-figure .tex-panel-slot, #paper .tex-figure .img");
    if (multi) {
      // Allow moving across distinct panel cells inside the same multi-panel figure!
      if (slot && curSlot === slot && e.relatedTarget && slot.contains(e.relatedTarget)) return;
      if (!slot && curFig === fig && !curSlot && e.relatedTarget && fig.contains(e.relatedTarget)) return;
      if (pinned && curFig && curFig !== fig) return;
      showHud(slot || fig, pinned && curFig === fig);
      return;
    }
    if (e.relatedTarget && fig.contains(e.relatedTarget)) return;
    if (pinned && curFig && curFig !== fig) return;
    const img = e.target.closest?.("#paper .tex-figure img") || fig.querySelector("img");
    showHud(img || fig, pinned && curFig === fig);
  }, true);

  document.addEventListener("mouseout", (e) => {
    const fig = e.target.closest?.("#paper .tex-figure");
    if (!fig || fig !== curFig) return;
    if (e.relatedTarget && (fig.contains(e.relatedTarget) || bar?.contains(e.relatedTarget))) return;
    scheduleHide();
  }, true);

  // Drag-and-drop a local PNG/JPG/PDF file directly onto any panel cell or figure to swap immediately
  document.addEventListener("dragover", (e) => {
    if (!state.paper || !e.dataTransfer?.types?.includes("Files")) return;
    const target = e.target.closest?.("#paper .tex-panel-slot, #paper .tex-figure");
    if (!target) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    document.querySelectorAll("#paper .panel-drop-over").forEach((n) => { if (n !== target) n.classList.remove("panel-drop-over"); });
    target.classList.add("panel-drop-over");
  }, true);

  document.addEventListener("dragleave", (e) => {
    const target = e.target.closest?.("#paper .tex-panel-slot, #paper .tex-figure");
    if (!target) return;
    if (e.relatedTarget && target.contains(e.relatedTarget)) return;
    target.classList.remove("panel-drop-over");
  }, true);

  document.addEventListener("drop", async (e) => {
    if (!state.paper || !e.dataTransfer?.files?.length) return;
    const target = e.target.closest?.("#paper .tex-panel-slot, #paper .tex-figure");
    if (!target) return;
    e.preventDefault();
    e.stopPropagation();
    document.querySelectorAll("#paper .panel-drop-over").forEach((n) => n.classList.remove("panel-drop-over"));
    const file = [...e.dataTransfer.files].find((f) => ACCEPT_RE.test(f.name) || /^image\/(png|jpeg)$/.test(f.type) || f.type === "application/pdf");
    if (!file) return LoreShell.toast("僅支援 PNG、JPG、PDF 或 EPS 圖片檔", { err: true });
    const paraEl = target.closest(".para[data-s][data-p]");
    const figEl = target.closest(".tex-figure") || target;
    const slot = target.classList.contains("tex-panel-slot") ? target : figEl.querySelector(".tex-panel-slot, .img");
    const panelIdx = slot?.dataset?.panelIdx != null ? Number(slot.dataset.panelIdx) : 0;
    const origPath = rawPathOf(slot || figEl);
    let phIdx = -1;
    if (panelIdx < 0 && slot) {
      const phSlots = [...figEl.querySelectorAll(".tex-panel-slot[data-placeholder-cell='1']")];
      phIdx = Math.max(0, phSlots.indexOf(slot));
    }
    await uploadAndReplacePanel(paraEl, panelIdx, file, origPath, phIdx);
  }, true);

  // Double-click directly opens LorePlot / LoreFlow editor (or Grid Editor for multi-panel figures)
  document.addEventListener("dblclick", async (e) => {
    if (!state.paper || bar?.contains(e.target)) return;
    const fig = e.target.closest?.("#paper .tex-figure");
    if (!fig) return;
    if (isMultiPanel(fig)) {
      e.preventDefault();
      e.stopPropagation();
      hide();
      openGridEditor(fig);
      return;
    }
    const img = e.target.closest?.("#paper .tex-figure img") || fig.querySelector("img");
    const specPath = specPathOf(img);
    if (!specPath) return;
    const tool = await toolOf(specPath);
    if (!tool) return;
    e.preventDefault();
    e.stopPropagation();
    hide();
    if (tool === "flow") await window.PCFlow?.reedit(specPath);
    else if (tool === "plot") await window.PCPlot?.reedit(specPath);
  }, true);

  document.addEventListener("click", (e) => {
    if (bar?.contains(e.target)) return;
    const fig = e.target.closest?.("#paper .tex-figure");
    if (fig) {
      const slot = e.target.closest?.("#paper .tex-figure .tex-panel-slot, #paper .tex-figure .img");
      pick(slot || e.target.closest?.("#paper .tex-figure img") || fig);
    } else {
      hide();
    }
  }, true);
  addEventListener("scroll", place, true);
  addEventListener("resize", place);

  // ── Multi-Panel Grid Parser & Serializer ───────────────────────────────
  function stripComments(s) {
    return window.PCTex?.stripComments ? window.PCTex.stripComments(s) : String(s ?? "").replace(/(?<!\\)%[^\n]*/g, "");
  }

  function readBraced(s, i) {
    let j = i;
    while (s[j] === " " || s[j] === "\n" || s[j] === "\t") j++;
    if (s[j] !== "{") return null;
    let d = 0;
    for (let k = j; k < s.length; k++) {
      if (s[k] === "\\") { k++; continue; }
      if (s[k] === "{") d++;
      else if (s[k] === "}" && --d === 0) return [s.slice(j + 1, k), k + 1];
    }
    return [s.slice(j + 1), s.length];
  }

  function readBracketed(s, i) {
    let j = i;
    while (s[j] === " ") j++;
    if (s[j] !== "[") return null;
    let d = 0;
    for (let k = j; k < s.length; k++) {
      if (s[k] === "{") d++;
      else if (s[k] === "}") d--;
      else if (s[k] === "]" && d === 0) return [s.slice(j + 1, k), k + 1];
    }
    return null;
  }

  function splitRowCells(row) {
    const out = [];
    let d = 0, math = false, cur = "";
    for (let i = 0; i < row.length; i++) {
      const c = row[i];
      if (c === "\\") { cur += c + (row[i + 1] ?? ""); i++; continue; }
      if (c === "{") d++;
      else if (c === "}") d--;
      else if (c === "$") math = !math;
      else if (c === "&" && d === 0 && !math) { out.push(cur); cur = ""; continue; }
      cur += c;
    }
    out.push(cur);
    return out;
  }

  function cleanCellText(raw) {
    return String(raw ?? "")
      .replace(/\\(?:textbf|textit|emph|small|footnotesize|scriptsize|tiny|centering|bfseries|itshape|rmfamily|sffamily|noindent)\b/g, " ")
      .replace(/\\(?:multicolumn)\s*\{\d+\}\s*\{[^}]*\}/g, "")
      .replace(/\\(?:rotatebox|parbox|raisebox)\*?(?:\[[^\]]*\])?(?:\{[^}]*\})?/g, " ")
      .replace(/\\\\/g, " ")
      .replace(/[{}~]/g, " ")
      .replace(/\s+/g, " ")
      .trim();
  }

  function extractMainCaptionAndLabel(tex) {
    // Strip subfigure blocks so we capture the main figure's \caption and \label
    let outer = stripComments(tex);
    outer = outer.replace(/\\begin\{subfigure\}[\s\S]*?\\end\{subfigure\}/g, "");
    let caption = "";
    let idx = outer.lastIndexOf("\\caption");
    while (idx >= 0 && /^\\caption(of|setup|width)/.test(outer.slice(idx))) {
      idx = outer.lastIndexOf("\\caption", idx - 1);
    }
    if (idx >= 0) {
      let j = idx + 8;
      const o = readBracketed(outer, j);
      if (o) j = o[1];
      const g = readBraced(outer, j);
      if (g) caption = g[0].trim();
    }
    const labels = [...outer.matchAll(/\\label\{([^}]*)\}/g)];
    const label = labels.length ? labels[labels.length - 1][1].trim() : "";
    return { caption, label };
  }

  function parseGridFromLatex(oldTex) {
    const clean = stripComments(oldTex);
    const envM = clean.match(/\\begin\{(figure\*?)\}(?:\[([^\]]*)\])?/);
    const env = envM ? envM[1] : "figure*";
    const placement = envM?.[2] || "t";
    const { caption, label } = extractMainCaptionAndLabel(clean);

    // 1. Parse existing \begin{tabular...}...\end{tabular...}
    const tabM = clean.match(/\\begin\{(tabular\*?|tabularx|tabulary)\}/);
    if (tabM) {
      let j = clean.indexOf(tabM[0]) + tabM[0].length;
      if (tabM[1] !== "tabular") { const w = readBraced(clean, j); if (w) j = w[1]; }
      const pos = readBracketed(clean, j); if (pos) j = pos[1];
      const spec = readBraced(clean, j); if (spec) j = spec[1];
      const endTag = `\\end{${tabM[1]}}`;
      const endPos = clean.indexOf(endTag, j);
      const tabBody = endPos >= 0 ? clean.slice(j, endPos) : clean.slice(j);
      const ruleRe = /^\s*(\\(hline|toprule|midrule|bottomrule|cline\s*\{[^}]*\}|cmidrule\s*(\([^)]*\))?\s*\{[^}]*\}|addlinespace(?:\[[^\]]*\])?)\s*)+/;
      const splitTopRows = (s) => {
        const out = [];
        let cur = "", depth = 0, i = 0;
        while (i < s.length) {
          const ch = s[i];
          if (ch === "\\" && i + 1 < s.length) {
            if (depth === 0 && s[i + 1] === "\\") {
              let k = i + 2;
              if (s[k] === "[") { const cl = s.indexOf("]", k + 1); if (cl >= 0) k = cl + 1; }
              out.push(cur); cur = ""; i = k; continue;
            }
            if (depth === 0 && s.startsWith("\\tabularnewline", i) && !/[A-Za-z]/.test(s[i + 15] || "")) {
              out.push(cur); cur = ""; i += 15; continue;
            }
            cur += s.slice(i, i + 2); i += 2; continue;
          }
          if (ch === "{") depth++;
          else if (ch === "}" && depth > 0) depth--;
          cur += ch; i++;
        }
        if (cur.trim()) out.push(cur);
        return out;
      };
      const rawRows = splitTopRows(tabBody).map((r) => r.replace(ruleRe, "").trim()).filter(Boolean);
      const parsed = rawRows.map((r) => {
        const cells = splitRowCells(r).map((c) => {
          const inc = c.match(/\\includegraphics\*?\s*(?:\[[^\]]*\])?\s*\{([^}]*)\}/);
          const isPh = !inc && /\\(?:fbox|framebox)\b/.test(c);
          return { raw: c.trim(), path: inc ? inc[1].trim() : "", isVisual: !!inc || isPh, text: cleanCellText(c) };
        });
        return { cells, hasVisual: cells.some((c) => c.isVisual) };
      });
      const imgRows = parsed.filter((r) => r.hasVisual);
      if (imgRows.length) {
        const hasRowLabels = imgRows.every((r) => r.cells.length > 1 && !r.cells[0].isVisual);
        const startCol = hasRowLabels ? 1 : 0;
        const nCols = Math.max(1, ...imgRows.map((r) => r.cells.length - startCol));
        const headRow = parsed.find((r) => !r.hasVisual);
        const colHeaders = Array.from({ length: nCols }, (_, ci) => {
          const cell = headRow?.cells?.[ci + startCol];
          return cell?.text || `(${String.fromCharCode(97 + (ci % 26))}) Panel ${ci + 1}`;
        });
        const rows = imgRows.map((r, ri) => ({
          label: hasRowLabels ? (r.cells[0]?.text || `Case ${ri + 1}`) : `Case ${ri + 1}`,
          cells: Array.from({ length: nCols }, (_, ci) => r.cells[ci + startCol]?.path ?? ""),
        }));
        return { env, placement, caption, label, hasRowLabels, colHeaders, rows };
      }
    }

    // 2. Parse existing \begin{subfigure} / \subcaptionbox / multiple \includegraphics
    const panels = [];
    const subRe = /\\begin\{subfigure\}(?:\[[^\]]*\])?\{([^}]*)\}([\s\S]*?)\\end\{subfigure\}/g;
    let sm;
    while ((sm = subRe.exec(clean))) {
      const fracM = sm[1].match(/([\d.]+)\s*\\(?:textwidth|linewidth|columnwidth)/);
      const inc = sm[2].match(/\\includegraphics\*?\s*(?:\[[^\]]*\])?\s*\{([^}]*)\}/);
      let cap = "";
      const ci = sm[2].indexOf("\\caption");
      if (ci >= 0) {
        let k = ci + 8;
        const o = readBracketed(sm[2], k); if (o) k = o[1];
        const g = readBraced(sm[2], k); if (g) cap = cleanCellText(g[0]);
      }
      panels.push({ path: inc ? inc[1].trim() : "", frac: fracM ? parseFloat(fracM[1]) : null, cap });
    }
    if (!panels.length) {
      for (const m of clean.matchAll(/\\includegraphics\*?\s*(\[[^\]]*\])?\s*\{([^}]*)\}/g)) {
        const fracM = m[1]?.match(/([\d.]+)\s*\\(?:textwidth|linewidth|columnwidth)/);
        panels.push({ path: m[2].trim(), frac: fracM ? parseFloat(fracM[1]) : null, cap: "" });
      }
    }
    if (panels.length) {
      const fracs = panels.map((p) => p.frac).filter((f) => Number.isFinite(f) && f > 0);
      const nCols = fracs.length
        ? Math.max(2, Math.min(4, Math.floor(1.02 / (fracs.reduce((a, b) => a + b, 0) / fracs.length))))
        : Math.max(2, Math.min(4, panels.length));
      const nRows = Math.max(1, Math.ceil(panels.length / nCols));
      const colHeaders = Array.from({ length: nCols }, (_, ci) => panels[ci]?.cap || `(${String.fromCharCode(97 + (ci % 26))}) Panel ${ci + 1}`);
      const rows = Array.from({ length: nRows }, (_, ri) => ({
        label: `Case ${ri + 1}`,
        cells: Array.from({ length: nCols }, (_, ci) => panels[ri * nCols + ci]?.path ?? ""),
      }));
      return { env: "figure*", placement, caption, label, hasRowLabels: nRows > 1, colHeaders, rows };
    }

    // 3. Default template (2 rows × 4 cols qualitative comparison)
    return {
      env: "figure*",
      placement: "t",
      caption: caption || "Qualitative comparison across representative cases.",
      label: label || "fig:qualitative",
      hasRowLabels: true,
      colHeaders: ["(a) Original CXR", "(b) Ground Truth", "(c) Proxy", "(d) Fine-tuned Grad-CAM"],
      rows: [
        { label: "Case 1", cells: ["", "", "", ""] },
        { label: "Case 2", cells: ["", "", "", ""] },
      ],
    };
  }

  function serializeGridLatex(model) {
    const env = model.env === "figure" ? "figure" : "figure*";
    const placement = model.placement || "t";
    const nCols = Math.max(1, model.colHeaders.length);
    const hasRow = !!model.hasRowLabels;
    const widthUnit = env === "figure*" ? "\\textwidth" : "\\linewidth";
    const budget = hasRow ? 0.80 : 0.94;
    const cellW = Math.max(0.12, Math.min(0.95, budget / nCols)).toFixed(2);
    const colSpec = `@{}${hasRow ? "l" : ""}${"c".repeat(nCols)}@{}`;

    const lines = [
      `\\begin{${env}}[${placement}]`,
      `  \\centering`,
      `  \\setlength{\\tabcolsep}{3pt}`,
      `  \\renewcommand{\\arraystretch}{1.15}`,
      `  \\begin{tabular}{${colSpec}}`,
    ];

    const hasHeaders = model.colHeaders.some((h) => String(h || "").trim());
    if (hasHeaders) {
      const hCells = model.colHeaders.map((h) => `\\small\\textbf{${String(h || "").trim()}}`);
      const prefix = hasRow ? "    & " : "    ";
      lines.push(`${prefix}${hCells.join(" & ")} \\\\[3pt]`);
    }

    model.rows.forEach((row, ri) => {
      const parts = [];
      if (hasRow) parts.push(`\\small ${String(row.label || "").trim()}`);
      for (let ci = 0; ci < nCols; ci++) {
        const p = String(row.cells[ci] || "").trim();
        if (p) {
          parts.push(`\\includegraphics[width=${cellW}${widthUnit}]{${p}}`);
        } else {
          const hint = String(model.colHeaders[ci] || `Panel ${ci + 1}`).trim();
          parts.push(`\\fbox{\\parbox[c][2.2cm][c]{${cellW}${widthUnit}}{\\centering\\scriptsize ${hint}}}`);
        }
      }
      const sep = ri < model.rows.length - 1 ? " \\\\[4pt]" : "";
      lines.push(`    ${parts.join(" & ")}${sep}`);
    });

    lines.push("  \\end{tabular}");
    if (String(model.caption || "").trim()) lines.push(`  \\caption{${model.caption.trim()}}`);
    if (String(model.label || "").trim()) lines.push(`  \\label{${model.label.trim()}}`);
    lines.push(`\\end{${env}}`);
    return lines.join("\n");
  }

  // ── Interactive Multi-Panel Grid Editor Modal ──────────────────────────
  function openGridEditor(figElOrOpts) {
    if (!state.paper) return LoreShell.toast("先開啟一篇論文");
    document.querySelector("dialog.pc-grid-dlg")?.remove();

    const isInsert = !figElOrOpts || figElOrOpts.isNew === true;
    let si = state.cur?.s ?? 0;
    let pi = sections()[si]?.paragraphs?.length ? (state.cur?.p ?? 0) + 1 : 0;
    let model;

    if (!isInsert) {
      const paraEl = figElOrOpts.closest?.(".para[data-s][data-p]");
      if (!paraEl) return LoreShell.toast("找不到對應的圖片段落", { err: true });
      si = Number(paraEl.dataset.s);
      pi = Number(paraEl.dataset.p);
      const oldTex = sections()[si]?.paragraphs?.[pi] ?? "";
      model = parseGridFromLatex(oldTex);
    } else {
      if (!curSection()) return LoreShell.toast("請先選擇章節");
      model = parseGridFromLatex("");
    }

    const dlg = document.createElement("dialog");
    dlg.className = "dialog pc-grid-dlg";
    dlg.setAttribute("aria-label", "多圖對照組圖排版");

    const closeDlg = () => { dlg.close(); dlg.remove(); };

    const thumbUrl = (path) => `${base()}/figure?path=${encodeURIComponent(path)}&w=384&v=${Date.now()}`;

    async function uploadCellFile(ri, ci, file) {
      const orig = model.rows[ri]?.cells?.[ci] ?? "";
      const stemBase = `${(model.label || "fig-grid").replace(/^[a-z]+:/i, "")}-r${ri + 1}c${ci + 1}`;
      const fname = sanitizeFilename(orig, file.name, stemBase, ri * model.colHeaders.length + ci, "");
      try {
        const newPath = await uploadFigureFile(file, fname);
        model.rows[ri].cells[ci] = newPath;
        renderModal();
        LoreShell.toast(`已上傳：${newPath}`, { ms: 3000 });
      } catch (e) {
        LoreShell.toast(`上傳失敗：${e.message}`, { err: true, ms: 5000 });
      }
    }

    function pickCellFile(ri, ci) {
      const input = document.createElement("input");
      input.type = "file";
      input.accept = ".png,.jpg,.jpeg,.pdf,.eps,image/png,image/jpeg,application/pdf";
      input.onchange = () => { const f = input.files?.[0]; if (f) uploadCellFile(ri, ci, f); };
      input.click();
    }

    function renderModal() {
      dlg.replaceChildren();
      const wrap = document.createElement("div");
      wrap.className = "pc-grid-inner";

      // Header
      const head = document.createElement("div");
      head.className = "pc-grid-head";
      const hLeft = document.createElement("div");
      const title = document.createElement("h2");
      title.textContent = isInsert ? "插入多圖對照組圖" : "多圖對照組圖排版";
      const sub = document.createElement("div");
      sub.className = "pc-grid-sub";
      sub.textContent = `${model.rows.length} 列 × ${model.colHeaders.length} 欄 · 支援點按換圖或直接拖曳圖片檔到格子中`;
      hLeft.append(title, sub);
      const xBtn = document.createElement("button");
      xBtn.type = "button";
      xBtn.className = "ico close";
      xBtn.setAttribute("aria-label", "關閉");
      xBtn.textContent = "×";
      xBtn.onclick = closeDlg;
      head.append(hLeft, xBtn);

      // Controls bar
      const ctrl = document.createElement("div");
      ctrl.className = "pc-grid-ctrl";

      const wideLbl = document.createElement("label");
      wideLbl.className = "pc-grid-chk";
      const wideChk = document.createElement("input");
      wideChk.type = "checkbox";
      wideChk.checked = model.env === "figure*";
      wideChk.onchange = () => { model.env = wideChk.checked ? "figure*" : "figure"; };
      wideLbl.append(wideChk, "雙欄跨頁 (figure*)");

      const rowLbl = document.createElement("label");
      rowLbl.className = "pc-grid-chk";
      const rowChk = document.createElement("input");
      rowChk.type = "checkbox";
      rowChk.checked = !!model.hasRowLabels;
      rowChk.onchange = () => { model.hasRowLabels = rowChk.checked; renderModal(); };
      rowLbl.append(rowChk, "顯示列標題欄");

      const spacer = document.createElement("span");
      spacer.style.flex = "1";

      const addRowBtn = document.createElement("button");
      addRowBtn.type = "button";
      addRowBtn.className = "ghost small";
      addRowBtn.textContent = "+ 列";
      addRowBtn.onclick = () => {
        model.rows.push({
          label: `Case ${model.rows.length + 1}`,
          cells: Array.from({ length: model.colHeaders.length }, () => ""),
        });
        renderModal();
      };

      const addColBtn = document.createElement("button");
      addColBtn.type = "button";
      addColBtn.className = "ghost small";
      addColBtn.textContent = "+ 欄";
      addColBtn.onclick = () => {
        const idx = model.colHeaders.length;
        model.colHeaders.push(`(${String.fromCharCode(97 + (idx % 26))}) Panel ${idx + 1}`);
        model.rows.forEach((r) => r.cells.push(""));
        renderModal();
      };

      ctrl.append(wideLbl, rowLbl, spacer, addRowBtn, addColBtn);

      // Matrix table
      const matWrap = document.createElement("div");
      matWrap.className = "pc-grid-matrix-wrap";
      const table = document.createElement("table");
      table.className = "pc-grid-matrix";

      const thead = document.createElement("thead");
      const htr = document.createElement("tr");
      const corner = document.createElement("th");
      corner.className = "gm-corner";
      corner.textContent = model.hasRowLabels ? "列標題" : "#";
      htr.append(corner);

      model.colHeaders.forEach((h, ci) => {
        const th = document.createElement("th");
        th.className = "gm-col-th";
        const box = document.createElement("div");
        box.className = "gm-hdr-edit";
        const inp = document.createElement("input");
        inp.type = "text";
        inp.value = h;
        inp.placeholder = `欄 ${ci + 1} 標題`;
        inp.oninput = () => { model.colHeaders[ci] = inp.value; };
        const del = document.createElement("button");
        del.type = "button";
        del.className = "gm-del";
        del.textContent = "×";
        del.title = "刪除此欄";
        del.disabled = model.colHeaders.length <= 1;
        del.onclick = () => {
          model.colHeaders.splice(ci, 1);
          model.rows.forEach((r) => r.cells.splice(ci, 1));
          renderModal();
        };
        box.append(inp, del);
        th.append(box);
        htr.append(th);
      });
      thead.append(htr);
      table.append(thead);

      const tbody = document.createElement("tbody");
      model.rows.forEach((row, ri) => {
        const tr = document.createElement("tr");
        const rth = document.createElement("th");
        rth.className = "gm-row-th";
        const rbox = document.createElement("div");
        rbox.className = "gm-hdr-edit";
        if (model.hasRowLabels) {
          const inp = document.createElement("input");
          inp.type = "text";
          inp.value = row.label;
          inp.placeholder = `Case ${ri + 1}`;
          inp.oninput = () => { row.label = inp.value; };
          rbox.append(inp);
        } else {
          const idxSp = document.createElement("span");
          idxSp.className = "gm-row-idx";
          idxSp.textContent = `#${ri + 1}`;
          rbox.append(idxSp);
        }
        const delR = document.createElement("button");
        delR.type = "button";
        delR.className = "gm-del";
        delR.textContent = "×";
        delR.title = "刪除此列";
        delR.disabled = model.rows.length <= 1;
        delR.onclick = () => { model.rows.splice(ri, 1); renderModal(); };
        rbox.append(delR);
        rth.append(rbox);
        tr.append(rth);

        for (let ci = 0; ci < model.colHeaders.length; ci++) {
          const td = document.createElement("td");
          td.className = "gm-cell";
          const cellBox = document.createElement("div");
          cellBox.className = "gm-cell-box";
          const path = row.cells[ci] || "";

          const prev = document.createElement("div");
          prev.className = "gm-thumb";
          if (path) {
            const img = document.createElement("img");
            img.src = thumbUrl(path);
            img.alt = path;
            img.onerror = () => {
              prev.replaceChildren();
              const miss = document.createElement("div");
              miss.className = "gm-thumb-empty";
              miss.textContent = path.split("/").pop() || "未找到圖檔";
              prev.append(miss);
            };
            prev.append(img);
          } else {
            const empty = document.createElement("div");
            empty.className = "gm-thumb-empty";
            empty.textContent = "拖曳圖片或點換圖";
            prev.append(empty);
          }
          prev.onclick = () => pickCellFile(ri, ci);

          const foot = document.createElement("div");
          foot.className = "gm-cell-foot";
          const nameEl = document.createElement("span");
          nameEl.className = "gm-cell-name";
          nameEl.textContent = path ? path.split("/").pop() : "尚未指定";
          nameEl.title = path || "";
          const swapBtn = document.createElement("button");
          swapBtn.type = "button";
          swapBtn.className = "gm-swap";
          swapBtn.textContent = "換圖";
          swapBtn.onclick = () => pickCellFile(ri, ci);
          foot.append(nameEl, swapBtn);
          if (path) {
            const clr = document.createElement("button");
            clr.type = "button";
            clr.className = "gm-del";
            clr.textContent = "×";
            clr.title = "清除此格圖片";
            clr.onclick = () => { row.cells[ci] = ""; renderModal(); };
            foot.append(clr);
          }

          cellBox.ondragover = (e) => {
            if (!e.dataTransfer?.types?.includes("Files")) return;
            e.preventDefault();
            cellBox.classList.add("drop-on");
          };
          cellBox.ondragleave = () => cellBox.classList.remove("drop-on");
          cellBox.ondrop = async (e) => {
            e.preventDefault();
            cellBox.classList.remove("drop-on");
            const f = [...(e.dataTransfer?.files ?? [])].find((x) => ACCEPT_RE.test(x.name) || /^image\/(png|jpeg)$/.test(x.type) || x.type === "application/pdf");
            if (f) await uploadCellFile(ri, ci, f);
          };

          cellBox.append(prev, foot);
          td.append(cellBox);
          tr.append(td);
        }
        tbody.append(tr);
      });
      table.append(tbody);
      matWrap.append(table);

      // Caption & Label fields
      const meta = document.createElement("div");
      meta.className = "pc-grid-meta";
      const capLbl = document.createElement("label");
      capLbl.className = "gm-field gm-cap";
      const capSpan = document.createElement("span");
      capSpan.textContent = "圖說 (\\caption)";
      const capInp = document.createElement("input");
      capInp.type = "text";
      capInp.value = model.caption;
      capInp.placeholder = "Qualitative comparison across representative cases.";
      capInp.oninput = () => { model.caption = capInp.value; };
      capLbl.append(capSpan, capInp);

      const labLbl = document.createElement("label");
      labLbl.className = "gm-field gm-lab";
      const labSpan = document.createElement("span");
      labSpan.textContent = "標籤 (\\label)";
      const labInp = document.createElement("input");
      labInp.type = "text";
      labInp.value = model.label;
      labInp.placeholder = "fig:qualitative";
      labInp.oninput = () => { model.label = labInp.value; };
      labLbl.append(labSpan, labInp);
      meta.append(capLbl, labLbl);

      // Footer
      const footer = document.createElement("div");
      footer.className = "pc-grid-foot";
      const cancelBtn = document.createElement("button");
      cancelBtn.type = "button";
      cancelBtn.className = "ghost";
      cancelBtn.textContent = "取消";
      cancelBtn.onclick = closeDlg;

      const applyBtn = document.createElement("button");
      applyBtn.type = "button";
      applyBtn.className = "primary";
      applyBtn.textContent = "套用組圖排版";
      applyBtn.onclick = async () => {
        applyBtn.disabled = true;
        applyBtn.textContent = "寫入中…";
        try {
          const sec = sections()[si];
          if (!sec) throw new Error("找不到目標章節");
          const tex = serializeGridLatex(model);
          if (isInsert) {
            sec.paragraphs.splice(pi, 0, tex);
            state.cur = { s: si, p: pi };
          } else {
            sec.paragraphs[pi] = tex;
          }
          await saveSection(si);
          if (typeof refreshSection === "function") refreshSection(si);
          if (typeof refreshGit === "function") refreshGit();
          closeDlg();
          LoreShell.toast(isInsert ? "已插入多圖對照組圖" : "已套用組圖排版", { ms: 4000 });
        } catch (e) {
          LoreShell.toast(`套用失敗：${e.message}`, { err: true, ms: 6000 });
          applyBtn.disabled = false;
          applyBtn.textContent = "套用組圖排版";
        }
      };
      footer.append(cancelBtn, applyBtn);

      wrap.append(head, ctrl, matWrap, meta, footer);
      dlg.append(wrap);
    }

    dlg.addEventListener("click", (e) => { if (e.target === dlg) closeDlg(); });
    dlg.addEventListener("cancel", (e) => { e.preventDefault(); closeDlg(); });
    renderModal();
    document.body.append(dlg);
    dlg.showModal();
  }

  function insertGrid() {
    openGridEditor({ isNew: true });
  }

  /** Mount a 1-click 「組圖」 button in #writebar right next to the 圖 button. */
  function mountToolbarButton() {
    const barEl = document.getElementById("writebar");
    if (!barEl || barEl.querySelector("#wbFigGrid")) return;
    const imgBtn = barEl.querySelector('button[title="圖"], button[aria-label="圖"]');
    const btn = document.createElement("button");
    btn.type = "button";
    btn.id = "wbFigGrid";
    btn.className = "ico";
    btn.title = "多圖對照組圖排版";
    btn.setAttribute("aria-label", "多圖對照組圖排版");
    if (window.icon) btn.append(window.icon("cards"));
    else btn.textContent = "組圖";
    btn.onclick = () => insertGrid();
    if (imgBtn) imgBtn.after(btn);
    else {
      const grp = barEl.querySelectorAll(".grp")[2] || barEl.firstElementChild;
      if (grp) grp.append(btn);
    }
  }

  /** A figure file was rewritten: reload its pictures (and forget what we knew about it). */
  function reload(path, file) {
    if (path) known.delete(cacheKey(path));
    if (file) known.delete(cacheKey(file));
    const stem = String(path || "").replace(/\.pdf$/i, "");
    for (const img of document.querySelectorAll("#paper .tex-figure img")) {
      if (img._path !== path && img._path !== stem) continue;
      if (file !== path) continue;
      const u = new URL(img.src, location.href);
      u.searchParams.set("v", Date.now());
      img.src = u.toString();
    }
  }

  window.PCFigures = {
    reload,
    pick,
    hide,
    toolOf,
    specPathOf,
    replaceImage,
    replaceNthIncludeGraphics,
    openGridEditor,
    insertGrid,
    mountToolbarButton,
    parseGridFromLatex,
    serializeGridLatex,
  };
})();
