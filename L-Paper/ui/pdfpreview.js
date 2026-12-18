// L-Paper Wave 3 (#4):
// Inline Split PDF Preview & Section SyncTeX-style Jump (雙欄內嵌即時 PDF 預覽與段落同步定位).

const PCPdfPreview = (() => {
  const MIN_ZOOM = 50;
  const MAX_ZOOM = 200;
  const ZOOM_STEP = 15;
  const DEFAULT_ZOOM = 100;

  // ── Pure Helpers (tested in Node) ──

  function clampZoom(z) {
    const n = Number(z);
    if (!Number.isFinite(n)) return DEFAULT_ZOOM;
    return Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, Math.round(n)));
  }

  /**
   * Build the inline PDF preview URL with cache-buster and viewer fragment hints.
   */
  function buildPdfUrl(paperName, opts = {}) {
    if (!paperName) return "";
    const qs = new URLSearchParams({ kind: "pdf" });
    if (opts.version != null) qs.set("v", String(opts.version));
    const hashParts = [];
    if (opts.nameddest) {
      hashParts.push(`nameddest=${encodeURIComponent(opts.nameddest)}`);
    } else if (opts.page && Number(opts.page) >= 1) {
      hashParts.push(`page=${Math.floor(Number(opts.page))}`);
    }
    const zoom = clampZoom(opts.zoom ?? DEFAULT_ZOOM);
    hashParts.push(`zoom=${zoom}`);
    return `/api/papers/${encodeURIComponent(paperName)}/export/file?${qs.toString()}#${hashParts.join("&")}`;
  }

  /**
   * Estimate a 1-based page number for section index `si` when exact SyncTeX
   * page coordinates are unavailable.
   */
  function estimateSectionPage(sectionsList, si, totalPages = null) {
    const secs = Array.isArray(sectionsList) ? sectionsList : [];
    if (!secs.length) return 1;
    const idx = Math.max(0, Math.min(Number(si) || 0, secs.length - 1));
    const weights = secs.map((s) => {
      const chars = (s?.paragraphs ?? []).reduce((sum, p) => sum + String(p ?? "").length, 0);
      return Math.max(200, chars);
    });
    const totalWeight = weights.reduce((a, b) => a + b, 0) || 1;
    let before = 0;
    for (let i = 0; i < idx; i++) before += weights[i];
    const ratio = before / totalWeight;
    const pages = totalPages && totalPages > 0 ? totalPages : Math.max(1, Math.ceil(totalWeight / 2600));
    return Math.max(1, Math.min(pages, Math.floor(ratio * pages) + 1));
  }

  /**
   * Normalize compile response or network error into a clear Traditional Chinese error summary.
   */
  function formatCompileError(resOrErr) {
    if (!resOrErr) return { title: "編譯失敗", details: ["發生未知錯誤"] };
    if (resOrErr instanceof Error) {
      const msg = resOrErr.message || "無法連線至本機伺服器";
      if (/Failed to fetch|NetworkError|fetch failed|ECONNREFUSED/i.test(msg)) {
        return {
          title: "無法連線至伺服器",
          details: ["請確認 L-Paper 本機伺服器正在執行，然後再試一次。"],
        };
      }
      return { title: "編譯請求失敗", details: [msg] };
    }
    if (typeof resOrErr === "string") {
      return { title: "編譯失敗", details: [resOrErr] };
    }
    const errs = Array.isArray(resOrErr.errors) ? resOrErr.errors : [];
    if (!errs.length) {
      return {
        title: "PDF 編譯失敗",
        details: [resOrErr.error || resOrErr.message || "LaTeX 編譯未產生 PDF，請檢查語法與套件。"],
      };
    }
    const details = errs.slice(0, 6).map((e) => {
      const loc = [e.file, e.line ? `L${e.line}` : ""].filter(Boolean).join(":");
      const head = loc ? `[${loc}] ${e.message}` : (e.message || "編譯錯誤");
      return e.hint ? `${head}（建議：${e.hint}）` : head;
    });
    return { title: `編譯發現 ${errs.length} 項錯誤`, details };
  }

  /**
   * Pure preview state controller for predictable transitions & testing.
   */
  function createPreviewController(initial = {}) {
    const st = {
      open: Boolean(initial.open),
      status: initial.status || "idle", // idle | checking | compiling | ready | not_compiled | error
      zoom: clampZoom(initial.zoom ?? DEFAULT_ZOOM),
      page: initial.page || 1,
      totalPages: initial.totalPages || null,
      version: initial.version || 0,
      sectionIndex: initial.sectionIndex ?? 0,
      sectionTitle: initial.sectionTitle || "",
      error: null,
      elapsedSec: 0,
    };

    return {
      getState: () => ({ ...st }),
      setOpen(v) {
        st.open = Boolean(v);
        return this.getState();
      },
      toggle() {
        st.open = !st.open;
        return this.getState();
      },
      zoomIn() {
        st.zoom = clampZoom(st.zoom + ZOOM_STEP);
        return st.zoom;
      },
      zoomOut() {
        st.zoom = clampZoom(st.zoom - ZOOM_STEP);
        return st.zoom;
      },
      zoomReset() {
        st.zoom = DEFAULT_ZOOM;
        return st.zoom;
      },
      setCompiling() {
        st.status = "compiling";
        st.error = null;
        st.elapsedSec = 0;
        return this.getState();
      },
      setReady(pages = null) {
        st.status = "ready";
        st.error = null;
        if (pages && Number(pages) > 0) st.totalPages = Number(pages);
        st.version += 1;
        return this.getState();
      },
      setNotCompiled() {
        st.status = "not_compiled";
        st.error = null;
        return this.getState();
      },
      setError(err) {
        st.status = "error";
        st.error = formatCompileError(err);
        return this.getState();
      },
      syncSection(sectionsList, si) {
        const secs = Array.isArray(sectionsList) ? sectionsList : [];
        const safeSi = Math.max(0, Math.min(Number(si) || 0, Math.max(0, secs.length - 1)));
        st.sectionIndex = safeSi;
        st.sectionTitle = secs[safeSi]?.title || secs[safeSi]?.file || (secs.length ? `第 ${safeSi + 1} 節` : "");
        st.page = estimateSectionPage(secs, safeSi, st.totalPages);
        return this.getState();
      },
    };
  }

  // ── Browser UI Integration ──

  const ctrl = createPreviewController();
  let pane = null;
  let splitter = null;
  let compileTimer = null;
  let compileStartMs = 0;
  let lastPaperName = "";

  const mk = (tag, cls, text) => {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  };

  function getSections() {
    return typeof sections === "function" ? sections() : (window.state?.paper?.sections ?? []);
  }

  function currentPaperName() {
    return window.state?.paper?.name || "";
  }

  function stopTimer() {
    if (compileTimer) {
      clearInterval(compileTimer);
      compileTimer = null;
    }
  }

  function updateToggleButton() {
    const btn = document.querySelector("#wbPdfPreview");
    if (!btn) return;
    const isOpen = ctrl.getState().open;
    btn.classList.toggle("active", isOpen);
    btn.setAttribute("aria-pressed", String(isOpen));
  }

  function applyPaneWidth(px) {
    const pageArea = document.querySelector("#pageArea");
    if (!pageArea || !pane) return;
    const clamped = Math.max(300, Math.min(Math.floor(pageArea.clientWidth * 0.65), Math.round(px)));
    pane.style.width = `${clamped}px`;
    try { localStorage.setItem("pc.pdfPaneWidth", String(clamped)); } catch {}
  }

  function ensurePane() {
    const pageArea = document.querySelector("#pageArea");
    if (!pageArea) return null;
    if (pane && pane.isConnected) return pane;

    splitter = mk("div", "pdf-splitter");
    splitter.setAttribute("role", "separator");
    splitter.setAttribute("aria-orientation", "vertical");
    splitter.title = "拖曳調整 PDF 預覽欄寬";
    splitter.hidden = true;

    splitter.addEventListener("mousedown", (e) => {
      e.preventDefault();
      const startX = e.clientX;
      const startW = pane.getBoundingClientRect().width;
      splitter.classList.add("dragging");
      pane.classList.add("resizing");
      const onMove = (ev) => {
        const dx = startX - ev.clientX;
        applyPaneWidth(startW + dx);
      };
      const onUp = () => {
        splitter.classList.remove("dragging");
        pane.classList.remove("resizing");
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
      };
      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", onUp);
    });

    pane = mk("aside", "pdf-pane");
    pane.id = "pcPdfPane";
    pane.setAttribute("aria-label", "即時 PDF 預覽");
    pane.hidden = true;

    try {
      const saved = Number(localStorage.getItem("pc.pdfPaneWidth"));
      if (saved >= 300) pane.style.width = `${saved}px`;
    } catch {}

    const head = mk("div", "pdf-pane-head");
    const syncInfo = mk("div", "pdf-sync-info");
    syncInfo.id = "pcPdfSyncInfo";
    syncInfo.textContent = "PDF 預覽";

    const tools = mk("div", "pdf-pane-tools");

    const compileBtn = mk("button", "primary small pdf-compile-btn", "重新編譯");
    compileBtn.id = "pcPdfCompileBtn";
    compileBtn.type = "button";
    compileBtn.onclick = () => compileNow();

    const zOut = mk("button", "ghost small pdf-z-btn", "−");
    zOut.type = "button";
    zOut.setAttribute("aria-label", "縮小 PDF");
    zOut.onclick = () => { ctrl.zoomOut(); renderPane(); };

    const zVal = mk("button", "ghost small pdf-z-val", "100%");
    zVal.id = "pcPdfZoomVal";
    zVal.type = "button";
    zVal.title = "重設為 100%";
    zVal.onclick = () => { ctrl.zoomReset(); renderPane(); };

    const zIn = mk("button", "ghost small pdf-z-btn", "+");
    zIn.type = "button";
    zIn.setAttribute("aria-label", "放大 PDF");
    zIn.onclick = () => { ctrl.zoomIn(); renderPane(); };

    const closeBtn = mk("button", "pf-close", "✕");
    closeBtn.type = "button";
    closeBtn.setAttribute("aria-label", "關閉 PDF 預覽 (Esc)");
    closeBtn.onclick = () => close();

    tools.append(compileBtn, zOut, zVal, zIn, closeBtn);
    head.append(syncInfo, tools);

    const body = mk("div", "pdf-pane-body");
    body.id = "pcPdfBody";

    pane.append(head, body);
    pageArea.append(splitter, pane);
    return pane;
  }

  function renderPane() {
    const p = ensurePane();
    const pageArea = document.querySelector("#pageArea");
    if (!p || !pageArea) return;

    const st = ctrl.getState();
    pageArea.classList.toggle("pdf-split", st.open);
    p.hidden = !st.open;
    if (splitter) splitter.hidden = !st.open;
    updateToggleButton();
    if (!st.open) return;

    const syncEl = p.querySelector("#pcPdfSyncInfo");
    const zVal = p.querySelector("#pcPdfZoomVal");
    const compileBtn = p.querySelector("#pcPdfCompileBtn");
    const body = p.querySelector("#pcPdfBody");

    if (syncEl) {
      const secText = st.sectionTitle ? `同步：${st.sectionTitle} · P.${st.page}` : `P.${st.page}`;
      syncEl.textContent = secText;
      syncEl.title = `目前定位至第 ${st.sectionIndex + 1} 節（估計第 ${st.page} 頁）`;
    }
    if (zVal) zVal.textContent = `${st.zoom}%`;
    if (compileBtn) {
      compileBtn.disabled = st.status === "compiling";
      compileBtn.textContent = st.status === "compiling" ? `編譯中 ${st.elapsedSec.toFixed(1)}s` : "重新編譯";
    }

    if (!body) return;
    const name = currentPaperName();
    if (!name) {
      body.replaceChildren(mk("div", "pdf-state", "請先開啟一篇論文"));
      return;
    }

    if (st.status === "compiling") {
      const box = mk("div", "pdf-state");
      box.append(
        mk("div", "pdf-spinner"),
        mk("div", "pdf-state-title", "正在編譯 LaTeX PDF…"),
        mk("div", "pdf-state-sub", `已耗時 ${st.elapsedSec.toFixed(1)} 秒`),
      );
      body.replaceChildren(box);
      return;
    }

    if (st.status === "not_compiled") {
      const box = mk("div", "pdf-state");
      box.append(
        mk("div", "pdf-state-title", "尚未編譯 PDF"),
        mk("div", "pdf-state-sub", "按下「立即編譯 PDF」後即可在此雙欄預覽並同步章節位置。"),
      );
      const goBtn = mk("button", "primary small", "立即編譯 PDF");
      goBtn.type = "button";
      goBtn.onclick = () => compileNow();
      box.append(goBtn);
      body.replaceChildren(box);
      return;
    }

    if (st.status === "error") {
      const err = st.error || { title: "編譯失敗", details: [] };
      const box = mk("div", "pdf-state pdf-err-box");
      box.append(mk("div", "pdf-state-title err", err.title));
      const ul = mk("ul", "pdf-err-list");
      err.details.forEach((d) => ul.append(mk("li", "", d)));
      const retry = mk("button", "primary small", "重試編譯");
      retry.type = "button";
      retry.onclick = () => compileNow();
      box.append(ul, retry);
      body.replaceChildren(box);
      return;
    }

    if (st.status === "ready") {
      const url = buildPdfUrl(name, {
        page: st.page,
        zoom: st.zoom,
        version: st.version,
      });
      let frame = body.querySelector("iframe.pdf-frame");
      if (!frame) {
        frame = mk("iframe", "pdf-frame");
        frame.title = `${name} PDF 預覽`;
        body.replaceChildren(frame);
      }
      if (frame.dataset.url !== url) {
        frame.dataset.url = url;
        frame.src = url;
      }
      return;
    }

    body.replaceChildren(mk("div", "pdf-state", "正在檢查 PDF 檔案…"));
  }

  async function checkExistingPdf() {
    const name = currentPaperName();
    if (!name) return;
    lastPaperName = name;
    ctrl.syncSection(getSections(), window.state?.cur?.s ?? 0);
    renderPane();
    try {
      const r = await fetch(`/api/papers/${encodeURIComponent(name)}/export/file?kind=pdf`, { method: "HEAD" });
      if (r.ok) {
        ctrl.setReady();
      } else if (r.status === 404) {
        ctrl.setNotCompiled();
      } else {
        ctrl.setError(`無法讀取 PDF（HTTP ${r.status}）`);
      }
    } catch (e) {
      ctrl.setError(e);
    }
    renderPane();
  }

  async function compileNow() {
    const name = currentPaperName();
    if (!name) {
      window.LoreShell?.toast?.("先開啟一篇論文");
      return;
    }
    stopTimer();
    compileStartMs = Date.now();
    ctrl.setCompiling();
    renderPane();

    compileTimer = setInterval(() => {
      const elapsed = (Date.now() - compileStartMs) / 1000;
      const btn = pane?.querySelector("#pcPdfCompileBtn");
      const sub = pane?.querySelector(".pdf-state-sub");
      if (btn) btn.textContent = `編譯中 ${elapsed.toFixed(1)}s`;
      if (sub && ctrl.getState().status === "compiling") {
        sub.textContent = `已耗時 ${elapsed.toFixed(1)} 秒`;
      }
    }, 200);

    try {
      const r = await fetch(`/api/papers/${encodeURIComponent(name)}/export`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ kind: "pdf" }),
      });
      if (!r.ok) {
        const txt = await r.text();
        ctrl.setError(txt || `編譯失敗（HTTP ${r.status}）`);
      } else {
        const data = await r.json();
        if (data?.ok) {
          ctrl.setReady(data.pages ?? null);
          ctrl.syncSection(getSections(), window.state?.cur?.s ?? 0);
          window.LoreShell?.toast?.(data.pages ? `PDF 編譯完成（共 ${data.pages} 頁）` : "PDF 編譯完成");
        } else {
          ctrl.setError(data);
        }
      }
    } catch (e) {
      ctrl.setError(e);
    } finally {
      stopTimer();
      renderPane();
    }
  }

  function syncFromCursor() {
    if (!ctrl.getState().open) return;
    const name = currentPaperName();
    if (name && name !== lastPaperName) {
      checkExistingPdf();
      return;
    }
    const prev = ctrl.getState();
    const next = ctrl.syncSection(getSections(), window.state?.cur?.s ?? 0);
    if (prev.sectionIndex !== next.sectionIndex || prev.page !== next.page) {
      renderPane();
    }
  }

  function open() {
    if (!currentPaperName()) {
      window.LoreShell?.toast?.("先開啟一篇論文");
      return;
    }
    ctrl.setOpen(true);
    checkExistingPdf();
  }

  function close() {
    stopTimer();
    ctrl.setOpen(false);
    renderPane();
  }

  function toggle() {
    if (ctrl.getState().open) close();
    else open();
  }

  function mountWritebarButton() {
    const bar = document.querySelector("#writebar");
    if (!bar || bar.querySelector("#wbPdfPreview")) return;
    const grp = mk("div", "grp");
    const btn = mk("button", "wb-csv-btn wb-wave3-btn", "PDF 預覽");
    btn.id = "wbPdfPreview";
    btn.type = "button";
    btn.title = "開啟雙欄內嵌即時 PDF 預覽與章節同步";
    btn.onmousedown = (e) => e.preventDefault();
    btn.onclick = () => toggle();
    grp.append(btn);
    const vaultSlot = bar.querySelector("#paperVaultChip");
    if (vaultSlot) vaultSlot.before(grp);
    else bar.append(grp);
    updateToggleButton();
  }

  function init() {
    if (typeof document === "undefined") return;
    const start = () => {
      mountWritebarButton();
      const wb = document.querySelector("#writebar");
      if (wb) {
        new MutationObserver(() => mountWritebarButton()).observe(wb, { childList: true });
      }
      const paper = document.querySelector("#paper");
      if (paper) {
        paper.addEventListener("click", () => setTimeout(syncFromCursor, 30));
        paper.addEventListener("focusin", () => setTimeout(syncFromCursor, 30));
      }
      const nav = document.querySelector("#nav");
      if (nav) {
        nav.addEventListener("click", () => setTimeout(syncFromCursor, 30));
      }
      document.addEventListener("keydown", (e) => {
        if (e.key === "Escape" && ctrl.getState().open) {
          if (document.querySelector("dialog[open]")) return;
          close();
        }
      });
    };
    if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
    else start();
  }

  init();

  return {
    buildPdfUrl,
    estimateSectionPage,
    formatCompileError,
    createPreviewController,
    open,
    close,
    toggle,
    compileNow,
  };
})();

if (typeof window !== "undefined") window.PCPdfPreview = PCPdfPreview;
if (typeof module !== "undefined" && module.exports) module.exports = PCPdfPreview;
