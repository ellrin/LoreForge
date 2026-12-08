// Figure floating toolbar on click:
// - Always offers 「置換圖片…」 to quickly upload a local PNG/JPG/PDF/EPS and swap
//   the \includegraphics target in-place while preserving \caption and \label.
// - Also shows 「編輯流程圖」 / 「編輯圖表」 when a .flow.json / .plot.json spec
//   lives next to the figure (docs/plot.md §8, docs/flow-figures.md §6).
(() => {
  const base = () => `/api/papers/${encodeURIComponent(state.paper.name)}`;
  const known = new Map(); // path → "plot" | "flow" | null

  async function toolOf(path) {
    if (!path) return null;
    if (known.has(path)) return known.get(path);
    let tool = null;
    for (const t of ["plot", "flow"]) {
      const r = await fetch(`${base()}/${t}?file=${encodeURIComponent(path)}`).catch(() => null);
      if (r?.ok) { tool = t; break; }
    }
    known.set(path, tool);
    return tool;
  }

  const rawPathOf = (img) => img?._path || "";
  const specPathOf = (img) => {
    const p = rawPathOf(img);
    if (!p) return null;
    return /\.pdf$/i.test(p) ? p : /\.(png|jpe?g|eps|svg)$/i.test(p) ? null : `${p}.pdf`;
  };

  let bar = null, cur = null;

  function hide() {
    bar?.remove();
    bar = null;
    document.querySelectorAll("#paper .tex-figure.fig-picked").forEach((f) => f.classList.remove("fig-picked"));
    cur = null;
  }

  function place() {
    if (!bar || !cur?.isConnected) return hide();
    const r = cur.getBoundingClientRect();
    const bw = bar.offsetWidth || 180;
    const bh = bar.offsetHeight || 30;
    const left = Math.max(8, Math.min(r.right - bw - 8, innerWidth - bw - 8));
    const top = Math.max(52, Math.min(r.top + 8, innerHeight - bh - 8));
    Object.assign(bar.style, { left: `${left}px`, top: `${top}px` });
  }

  function sanitizeFilename(origPath, uploadedName, label) {
    const extMatch = String(uploadedName || "").match(/\.(png|jpe?g|pdf|eps)$/i);
    const ext = (extMatch ? extMatch[1] : "png").toLowerCase().replace("jpeg", "jpg");
    // Preserve existing stem (or \label{fig:...} slug for placeholders) so figures/ stays tidy.
    const existing = String(origPath || "").replace(/^figures\//, "").replace(/\.[^.\/]+$/, "");
    const fromLabel = String(label || "").replace(/^[a-z]+:/i, "");
    const rawStem = existing || fromLabel || String(uploadedName || "figure").replace(/\.[^.]+$/, "");
    const stem = rawStem.replace(/[^A-Za-z0-9._-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 48) || "figure";
    return `${stem}.${ext}`;
  }

  async function replaceImage(targetEl) {
    if (!state.paper) return;
    const paraEl = targetEl.closest(".para[data-s][data-p]");
    if (!paraEl) return LoreShell.toast("找不到對應的圖片段落", { err: true });
    const si = Number(paraEl.dataset.s);
    const pi = Number(paraEl.dataset.p);
    const img = targetEl.tagName === "IMG" ? targetEl : targetEl.querySelector("img");
    const origPath = rawPathOf(img);
    const sec0 = sections()[si];
    const oldTex0 = sec0?.paragraphs?.[pi] ?? "";
    const labelMatch = oldTex0.match(/\\label\{([^}]+)\}/);

    const input = document.createElement("input");
    input.type = "file";
    input.accept = ".png,.jpg,.jpeg,.pdf,.eps,image/png,image/jpeg,application/pdf";
    input.onchange = async () => {
      const f = input.files?.[0];
      if (!f) return;
      const fname = sanitizeFilename(origPath, f.name, labelMatch?.[1]);
      try {
        const up = await fetch(`${base()}/figures?file=${encodeURIComponent(fname)}`, {
          method: "POST",
          body: f,
        });
        if (!up.ok) throw new Error(await up.text());
        const res = await up.json();
        const newPath = res.path || `figures/${fname}`;
        const sec = sections()[si];
        if (!sec || typeof sec.paragraphs?.[pi] !== "string") throw new Error("無法讀取該章節段落");
        const oldTex = sec.paragraphs[pi];
        const incRe = /(\\includegraphics\*?(?:\[[^\]]*\])?\{)([^}]*)(\})/;
        let nextTex;
        if (incRe.test(oldTex)) {
          nextTex = oldTex.replace(incRe, `$1${newPath}$3`);
        } else if (/\\fbox\{|\\framebox\{/.test(oldTex)) {
          // Replace placeholder box line with real \includegraphics while preserving \caption & \label.
          nextTex = oldTex.replace(/^[^\n]*\\(?:fbox|framebox)\{[^\n]*$/m, `\\includegraphics[width=\\linewidth]{${newPath}}`);
        } else if (/\\caption\{/.test(oldTex)) {
          nextTex = oldTex.replace(/\\caption\{/, `\\includegraphics[width=\\linewidth]{${newPath}}\n\\caption{`);
        } else {
          throw new Error("此段落不含 \\includegraphics 或圖片佔位框");
        }
        sec.paragraphs[pi] = nextTex;
        await saveSection(si);
        if (origPath) known.delete(origPath);
        known.delete(newPath);
        if (typeof refreshSection === "function") refreshSection(si);
        reload(newPath, newPath);
        if (typeof refreshGit === "function") refreshGit();
        hide();
        LoreShell.toast(`已置換圖片：${newPath}`, { ms: 4000 });
      } catch (e) {
        LoreShell.toast(`置換圖片失敗：${e.message}`, { err: true, ms: 6000 });
      }
    };
    input.click();
  }

  async function pick(targetEl) {
    const figEl = targetEl.closest(".tex-figure") || targetEl;
    const img = targetEl.tagName === "IMG" ? targetEl : figEl.querySelector("img");
    const specPath = specPathOf(img);
    const tool = await toolOf(specPath);
    hide();
    cur = img || figEl;
    figEl.classList.add("fig-picked");

    bar = document.createElement("div");
    Object.assign(bar.style, {
      position: "fixed",
      zIndex: "60",
      display: "flex",
      gap: "6px",
      alignItems: "center",
    });

    const mkBtn = (label, iconName, onClick) => {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "fig-edit";
      b.style.position = "static";
      b.setAttribute("aria-label", label);
      b.title = label;
      b.append(window.icon ? window.icon(iconName) : "✎");
      const lbl = document.createElement("span");
      lbl.textContent = label;
      b.append(lbl);
      b.onclick = (e) => { e.stopPropagation(); onClick(); };
      return b;
    };

    bar.append(mkBtn(img ? "置換圖片…" : "上傳圖片…", "image", () => replaceImage(figEl)));
    if (tool && specPath) {
      const label = tool === "flow" ? "編輯流程圖" : "編輯圖表";
      bar.append(mkBtn(label, tool === "flow" ? "graph" : "chart", async () => {
        const p = specPath;
        hide();
        if (tool === "flow") await window.PCFlow?.reedit(p); else await window.PCPlot?.reedit(p);
      }));
    }

    document.body.append(bar);
    place();
  }

  document.addEventListener("click", (e) => {
    if (bar?.contains(e.target)) return;
    const fig = e.target.closest?.("#paper .tex-figure");
    if (fig) pick(e.target.closest?.("#paper .tex-figure img") || fig); else hide();
  }, true);
  addEventListener("scroll", place, true);
  addEventListener("resize", place);

  /** A figure file was rewritten: reload its pictures (and forget what we knew about it). */
  function reload(path, file) {
    known.delete(path);
    known.delete(file);
    const stem = String(path || "").replace(/\.pdf$/i, "");
    for (const img of document.querySelectorAll("#paper .tex-figure img")) {
      if (img._path !== path && img._path !== stem) continue;
      if (file !== path) continue;
      const u = new URL(img.src, location.href);
      u.searchParams.set("v", Date.now());
      img.src = u.toString();
    }
  }
  window.PCFigures = { reload, pick };
})();
