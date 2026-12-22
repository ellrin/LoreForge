// 匯入新結果 (PCResultIntake):
// Minimal multi-file experiment intake modal:
//   1. Multi-file drag/pick (.md / .csv / .tsv / .json / .txt) + optional note
//   2. Deep-model assessment (Key Value verdict, table/figure balance, conflicts, 3-route recommendation)
//   3. Author explicitly picks: 局部補值 (patch) | 跨章修訂 (revise) | 回到骨架 (skeleton) + data figure checkboxes
if (!window.PCResultIntake) window.PCResultIntake = (() => {
  const getState = () => window.state || (typeof state !== "undefined" ? state : null);
  const VERDICT_ZH = {
    unassessed: "未完成評估",
    unchanged: "核心主張維持",
    strengthened: "核心主張強化",
    weakened: "核心主張弱化",
    reversed: "核心主張反轉",
    expanded: "核心主張擴展",
  };
  const ROUTES = [
    ["patch", "局部補值", "只補缺值與數值，不動段落架構"],
    ["revise", "跨章修訂", "同步修訂內文並繪製數據圖（追蹤修訂）"],
    ["skeleton", "回到骨架", "保留未影響段落，僅標記更新段回骨架調整"],
  ];

  let paper = null;
  let files = [];           // [{ filename, content, bytes }]
  let note = "";
  let preferPlots = true;
  let assessment = null;
  let chosenRoute = "revise";
  let detailsOpen = false;
  let busy = false;
  let busyLabel = "";
  let errMsg = "";
  let modalOpen = false;
  let sessionToken = 0;

  function ensureStyles() {
    if (document.getElementById("pc-intake-style")) return;
    const st = document.createElement("style");
    st.id = "pc-intake-style";
    st.textContent = `
      #pcIntakeOverlay {
        position: fixed; inset: 0; z-index: 1260;
        background: color-mix(in srgb, var(--bg) 60%, transparent);
        backdrop-filter: blur(8px); -webkit-backdrop-filter: blur(8px);
        display: flex; align-items: center; justify-content: center; padding: 24px;
      }
      #pcIntakeModal {
        width: min(760px, calc(100vw - 48px)); max-height: calc(100vh - 72px);
        display: flex; flex-direction: column;
        background: color-mix(in srgb, var(--panel) 95%, transparent);
        backdrop-filter: blur(22px); -webkit-backdrop-filter: blur(22px);
        border: 1px solid var(--line-strong);
        border-top: 1px solid color-mix(in srgb, var(--accent-text) 55%, var(--line-strong));
        border-radius: 14px; box-shadow: 0 28px 68px rgba(0,0,0,0.42);
        color: var(--text); font: 400 14px/1.55 var(--sans);
        overflow: hidden;
      }
      .ri-head {
        display: flex; align-items: center; justify-content: space-between; gap: 12px;
        padding: 14px 20px; border-bottom: 1px solid var(--line);
      }
      .ri-head h2 { margin: 0; font-size: 17px; font-weight: 700; }
      .ri-body {
        padding: 18px 20px; overflow-y: auto; flex: 1;
        display: flex; flex-direction: column; gap: 14px;
      }
      .ri-drop {
        border: 1.5px dashed var(--line-strong); border-radius: 10px;
        padding: 20px 16px; text-align: center; cursor: pointer;
        background: color-mix(in srgb, var(--surface) 60%, transparent);
        transition: border-color .15s, background .15s;
      }
      .ri-drop:hover, .ri-drop.over {
        border-color: var(--accent-text);
        background: color-mix(in srgb, var(--accent-soft) 35%, var(--surface));
      }
      .ri-drop-title { font-size: 15px; font-weight: 600; color: var(--text); }
      .ri-drop-sub { font-size: 13px; color: var(--muted); margin-top: 4px; }
      .ri-files { display: flex; flex-wrap: wrap; gap: 8px; }
      .ri-fchip {
        display: inline-flex; align-items: center; gap: 6px;
        padding: 4px 10px; border-radius: 999px;
        border: 1px solid var(--line-strong); background: var(--surface);
        font: 500 13px var(--mono); color: var(--text);
      }
      .ri-fchip button {
        border: 0; background: none; color: var(--muted); cursor: pointer;
        font-size: 14px; padding: 0 2px; line-height: 1;
      }
      .ri-fchip button:hover { color: var(--warn); }
      .ri-note {
        width: 100%; min-height: 64px; padding: 10px 12px; border-radius: 8px;
        border: 1px solid var(--line-strong); background: var(--bg);
        color: var(--text); font: 400 14px/1.55 var(--sans); resize: vertical; box-sizing: border-box;
      }
      .ri-opt { display: inline-flex; align-items: center; gap: 8px; font-size: 14px; cursor: pointer; }
      .ri-opt input { accent-color: var(--accent); width: 15px; height: 15px; }
      .ri-hud {
        padding: 12px 14px; border-radius: 10px;
        border: 1px solid var(--line); border-left: 3px solid var(--accent-text);
        background: color-mix(in srgb, var(--surface) 75%, transparent);
        display: flex; flex-direction: column; gap: 6px;
      }
      .ri-hud-row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; font: 500 13.5px var(--mono); }
      .ri-badge {
        padding: 2px 9px; border-radius: 999px; font: 600 13px var(--sans);
        background: var(--accent-soft); color: var(--accent-text);
      }
      .ri-badge.warn {
        background: color-mix(in srgb, var(--warn) 16%, transparent); color: var(--warn);
      }
      .ri-reason { margin: 0; font-size: 14.5px; color: var(--text); }
      .ri-routes { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 10px; }
      .ri-route {
        padding: 12px; border-radius: 10px; text-align: left; cursor: pointer;
        border: 1.5px solid var(--line-strong); background: var(--surface);
        display: flex; flex-direction: column; gap: 4px;
        transition: border-color .15s, background .15s;
      }
      .ri-route:hover { border-color: var(--accent-text); }
      .ri-route.selected {
        border-color: var(--accent-text);
        background: color-mix(in srgb, var(--accent-soft) 50%, var(--surface));
      }
      .ri-route-top { display: flex; align-items: center; justify-content: space-between; gap: 6px; }
      .ri-route-name { font-size: 15px; font-weight: 700; color: var(--text); }
      .ri-route-desc { font-size: 13px; color: var(--muted); line-height: 1.45; }
      .ri-sec-title { font-size: 14px; font-weight: 700; color: var(--text); margin: 2px 0 0; }
      .ri-plots { display: flex; flex-direction: column; gap: 8px; }
      .ri-plot {
        display: grid; grid-template-columns: 18px minmax(0, 1fr); gap: 10px; align-items: start;
        padding: 10px 12px; border-radius: 8px; border: 1px solid var(--line);
        background: color-mix(in srgb, var(--surface) 60%, transparent); cursor: pointer;
      }
      .ri-plot input { margin-top: 3px; accent-color: var(--accent); width: 15px; height: 15px; }
      .ri-plot-top { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
      .ri-plot-title { font-size: 14px; font-weight: 600; color: var(--text); }
      .ri-plot-meta { font-size: 13px; color: var(--muted); margin-top: 2px; }
      .ri-await {
        padding: 1px 8px; border-radius: 6px; font-size: 12.5px; font-weight: 600;
        border: 1px dashed color-mix(in srgb, var(--warn) 65%, transparent);
        background: color-mix(in srgb, var(--warn) 12%, transparent); color: var(--warn);
      }
      .ri-details {
        border: 1px solid var(--line); border-radius: 8px; padding: 10px 12px;
        background: color-mix(in srgb, var(--bg) 55%, transparent);
        display: flex; flex-direction: column; gap: 6px; font-size: 13.5px;
      }
      .ri-conflict { color: var(--warn); font-family: var(--mono); font-size: 13px; }
      .ri-err {
        padding: 10px 12px; border-radius: 8px;
        background: color-mix(in srgb, var(--warn) 14%, transparent);
        border: 1px solid color-mix(in srgb, var(--warn) 50%, transparent);
        color: var(--warn); font-size: 13.5px;
      }
      .ri-foot {
        display: flex; align-items: center; justify-content: space-between; gap: 10px;
        padding: 12px 20px; border-top: 1px solid var(--line);
      }
      .ri-foot-right { display: flex; align-items: center; gap: 8px; }
      @media (max-width: 680px) { .ri-routes { grid-template-columns: 1fr; } }
    `;
    document.head.append(st);
  }

  function toast(msg, opt = {}) {
    if (window.LoreShell?.toast) LoreShell.toast(msg, opt);
  }

  async function addFileList(fileList) {
    if (busy) return;
    const allowed = /\.(md|markdown|txt|csv|tsv|json)$/i;
    for (const f of [...fileList]) {
      if (!allowed.test(f.name)) {
        toast(`略過不支援的格式：${f.name}`, { err: true });
        continue;
      }
      const content = await f.text();
      // Disambiguate duplicate filenames from different folders instead of silently overwriting
      let fname = f.name;
      if (files.some((x) => x.filename === fname && x.content !== content)) {
        const dot = fname.lastIndexOf(".");
        const stem = dot > 0 ? fname.slice(0, dot) : fname;
        const ext = dot > 0 ? fname.slice(dot) : "";
        let k = 2;
        while (files.some((x) => x.filename === `${stem}-${k}${ext}`)) k++;
        fname = `${stem}-${k}${ext}`;
      }
      if (!files.some((x) => x.filename === fname && x.content === content)) {
        files.push({ filename: fname, content, bytes: content.length });
      }
    }
    errMsg = "";
    render();
  }

  async function runAssess() {
    if (busy || !paper) return;
    if (!files.length && !note.trim()) {
      errMsg = "請先選取實驗紀錄（.md / .csv / .tsv / .json）或填寫補充說明。";
      render();
      return;
    }
    const tok = sessionToken;
    const targetPaper = paper;
    busy = true;
    busyLabel = "深度模型評估中…";
    errMsg = "";
    render();
    try {
      const res = await api(`/api/papers/${encodeURIComponent(targetPaper)}/intake/assess`, {
        files: files.map((f) => ({ filename: f.filename, content: f.content })),
        note,
        prefer_plots: preferPlots,
      });
      if (tok !== sessionToken || !modalOpen) return;
      assessment = res;
      chosenRoute = res.recommended_route || "revise";
      detailsOpen = (res.conflicts?.length ?? 0) > 0 || (res.warnings?.length ?? 0) > 0;
    } catch (e) {
      if (tok !== sessionToken || !modalOpen) return;
      errMsg = e.message || "評估失敗";
    } finally {
      if (tok === sessionToken && modalOpen) {
        busy = false;
        busyLabel = "";
        render();
      }
    }
  }

  async function runExecute() {
    if (busy || !paper || !assessment) return;
    const tok = sessionToken;
    const targetPaper = paper;
    busy = true;
    busyLabel = chosenRoute === "skeleton"
      ? "更新骨架中…"
      : chosenRoute === "patch"
        ? "局部補值中…"
        : "跨章修訂與繪圖中…";
    errMsg = "";
    render();
    try {
      const res = await api(`/api/papers/${encodeURIComponent(targetPaper)}/intake/execute`, {
        route: chosenRoute,
        files: files.map((f) => ({ filename: f.filename, content: f.content })),
        selected_plots: assessment.plot_candidates || [],
        extracted_experiments: assessment.extracted_experiments || [],
        extracted_tables: assessment.extracted_tables || [],
        affected_paras: assessment.affected_paras || [],
        note,
      });
      if (tok !== sessionToken) return;
      busy = false;
      close();
      const warnCount = res.warnings?.length ?? 0;
      const confCount = res.conflicts?.length ?? 0;
      if (res.open_skeleton && window.PCSkeleton?.open) {
        const msg = [`已匯入 ${res.saved_files?.length ?? 0} 份紀錄`, `標記 ${res.updated_paras ?? 0} 段更新`];
        if (confCount) msg.push(`${confCount} 處衝突`);
        toast(msg.join(" · "));
        PCSkeleton.open(targetPaper);
      } else {
        if (typeof openPaper === "function") {
          try { await openPaper(targetPaper); } catch (re) { toast(`重新載入論文失敗：${re.message}`, { err: true, ms: 5000 }); }
        }
        if (res.open_review && window.PCReview?.setMode) PCReview.setMode("review");
        const figN = res.figures_built?.length ?? 0;
        const todoN = res.added_todos ?? 0;
        const parts = [`已寫入 ${res.applied ?? 0} 處修訂`];
        if (figN) parts.push(`產出 ${figN} 張數據圖`);
        if (todoN) parts.push(`加入 ${todoN} 項待補`);
        if (confCount) parts.push(`${confCount} 處衝突未覆寫`);
        if (warnCount) parts.push(`${warnCount} 項警告：${res.warnings[0]}`);
        toast(parts.join(" · "), { err: warnCount > 0, ms: warnCount > 0 ? 6000 : 3500 });
      }
    } catch (e) {
      if (tok !== sessionToken || !modalOpen) return;
      errMsg = e.message || "執行失敗";
      busy = false;
      busyLabel = "";
      render();
    }
  }

  function h(tag, cls, text) {
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  }

  function render() {
    const ov = document.getElementById("pcIntakeOverlay");
    if (!ov) return;
    const modal = ov.querySelector("#pcIntakeModal");
    modal.replaceChildren();

    const head = h("div", "ri-head");
    head.append(h("h2", "", assessment ? "評估結果與處理方式" : "匯入新實驗結果"));
    const closeBtn = h("button", "ico close", "✕");
    closeBtn.type = "button";
    closeBtn.disabled = busy;
    closeBtn.setAttribute("aria-label", "關閉 Esc");
    closeBtn.onclick = () => { if (!busy) close(); };
    head.append(closeBtn);
    modal.append(head);

    const body = h("div", "ri-body");
    if (errMsg) body.append(h("div", "ri-err", errMsg));

    if (!assessment) {
      // Step 1: Multi-file upload
      const inp = document.createElement("input");
      inp.type = "file";
      inp.multiple = true;
      inp.accept = ".md,.markdown,.txt,.csv,.tsv,.json";
      inp.hidden = true;
      inp.onchange = () => { if (inp.files?.length) addFileList(inp.files); inp.value = ""; };

      const drop = h("div", "ri-drop");
      drop.append(
        h("div", "ri-drop-title", "拖曳或選取實驗紀錄（可多檔）"),
        h("div", "ri-drop-sub", ".md / .csv / .tsv / .json / .txt"),
      );
      drop.onclick = () => { if (!busy) inp.click(); };
      drop.ondragover = (e) => { if (!busy) { e.preventDefault(); drop.classList.add("over"); } };
      drop.ondragleave = () => drop.classList.remove("over");
      drop.ondrop = (e) => {
        e.preventDefault();
        drop.classList.remove("over");
        if (!busy && e.dataTransfer?.files?.length) addFileList(e.dataTransfer.files);
      };
      body.append(inp, drop);

      if (files.length) {
        const list = h("div", "ri-files");
        files.forEach((f, idx) => {
          const chip = h("span", "ri-fchip");
          chip.append(document.createTextNode(`${f.filename} (${Math.max(1, Math.round(f.bytes / 1024))} KB)`));
          const rm = h("button", "", "×");
          rm.type = "button";
          rm.onclick = () => { files.splice(idx, 1); render(); };
          chip.append(rm);
          list.append(chip);
        });
        body.append(list);
      }

      const ta = h("textarea", "ri-note");
      ta.placeholder = "補充說明（可空，例如：這次補了外部驗證與消融數據，希望多畫一張比較圖）";
      ta.value = note;
      ta.oninput = () => { note = ta.value; };
      body.append(ta);

      const opt = h("label", "ri-opt");
      const cb = document.createElement("input");
      cb.type = "checkbox";
      cb.checked = preferPlots;
      cb.onchange = () => { preferPlots = cb.checked; };
      opt.append(cb, h("span", "", "優先評估可新增的數據圖（長條圖、折線圖、誤差分布等）"));
      body.append(opt);
    } else {
      // Step 2: Compact HUD assessment + 3 route buttons + data figure checklist
      const a = assessment;
      const fb = a.float_balance || {};
      const hud = h("div", "ri-hud");
      const r1 = h("div", "ri-hud-row");
      r1.append(
        h("span", "ri-badge", VERDICT_ZH[a.key_value_verdict] || a.key_value_verdict),
        h("span", "", `新增 ${a.files_new?.length ?? 0} 份`),
      );
      if (a.files_skipped?.length) r1.append(h("span", "", `· 略過重複 ${a.files_skipped.length} 份`));
      r1.append(h("span", "", `· 影響 ${a.affected_paras?.length ?? 0} 段`));
      if (a.conflicts?.length) r1.append(h("span", "ri-badge warn", `數值衝突 ${a.conflicts.length} 處`));

      const figTgt = fb.target_figures ? `/${fb.target_figures[0]}–${fb.target_figures[1]}` : "";
      const tabTgt = fb.target_tables ? `/${fb.target_tables[0]}–${fb.target_tables[1]}` : "";
      const r2 = h("div", "ri-hud-row");
      r2.append(h("span", "", `目前圖表：表 ${fb.current_tables ?? 0}${tabTgt} · 圖 ${fb.current_figures ?? 0}${figTgt}（數據圖 ${fb.current_data_plots ?? 0}）`));
      hud.append(r1, r2, h("p", "ri-reason", a.reason_short || a.delta_summary));
      body.append(hud);

      body.append(h("div", "ri-sec-title", "選擇處理方式"));
      const routesBox = h("div", "ri-routes");
      for (const [rid, title, desc] of ROUTES) {
        const b = h("button", `ri-route${chosenRoute === rid ? " selected" : ""}`);
        b.type = "button";
        const top = h("div", "ri-route-top");
        top.append(h("span", "ri-route-name", title));
        if (a.recommended_route === rid) top.append(h("span", "ri-badge", "建議"));
        b.append(top, h("div", "ri-route-desc", desc));
        b.onclick = () => { chosenRoute = rid; render(); };
        routesBox.append(b);
      }
      body.append(routesBox);

      if ((a.plot_candidates ?? []).length) {
        body.append(h("div", "ri-sec-title", "新增數據圖"));
        const plist = h("div", "ri-plots");
        a.plot_candidates.forEach((c) => {
          const row = h("label", "ri-plot");
          const cb = document.createElement("input");
          cb.type = "checkbox";
          cb.checked = !!c.selected;
          cb.onchange = () => { c.selected = cb.checked; };
          const info = h("div");
          const top = h("div", "ri-plot-top");
          top.append(h("span", "ri-plot-title", c.title || c.label));
          if (c.chart_type) top.append(h("span", "sk-src", c.chart_type));
          if (c.readiness === "awaiting") top.append(h("span", "ri-await", "待補資料"));
          info.append(top);
          const metaParts = [c.label, c.target_section, c.missing_spec].filter(Boolean);
          if (metaParts.length) info.append(h("div", "ri-plot-meta", metaParts.join(" · ")));
          row.append(cb, info);
          plist.append(row);
        });
        body.append(plist);
      }

      if ((a.conflicts?.length ?? 0) || (a.affected_paras?.length ?? 0) || (a.warnings?.length ?? 0)) {
        const totalDet = (a.conflicts?.length ?? 0) + (a.affected_paras?.length ?? 0) + (a.warnings?.length ?? 0);
        const detBtn = h("button", "ghost small", detailsOpen ? "收合細節 ▴" : `查看影響段落與警告 (${totalDet}) ▾`);
        detBtn.type = "button";
        detBtn.style.alignSelf = "flex-start";
        detBtn.onclick = () => { detailsOpen = !detailsOpen; render(); };
        body.append(detBtn);

        if (detailsOpen) {
          const det = h("div", "ri-details");
          for (const w of a.warnings ?? []) {
            det.append(h("div", "ri-conflict", `警告：${w}`));
          }
          for (const c of a.conflicts ?? []) {
            det.append(h("div", "ri-conflict", `衝突 [${c.entity}] ${c.metric}：原 ${c.old_value} → 新 ${c.new_value}（${c.source_file}）`));
          }
          for (const p of a.affected_paras ?? []) {
            det.append(h("div", "", `• ${p.section_title || `第 ${p.section_index + 1} 章`} ¶${p.paragraph_index + 1}（${p.severity === "downstream" ? "下游待核" : "直接影響"}）：${p.reason}`));
          }
          body.append(det);
        }
      }
    }

    modal.append(body);

    const foot = h("div", "ri-foot");
    const left = h("div");
    if (assessment) {
      const back = h("button", "ghost small", "← 重新選檔");
      back.type = "button";
      back.disabled = busy;
      back.onclick = () => { assessment = null; errMsg = ""; render(); };
      left.append(back);
    } else if (busy) {
      left.append(h("span", "ri-drop-sub", busyLabel));
    }
    const right = h("div", "ri-foot-right");
    if (busy && assessment) right.append(h("span", "ri-drop-sub", busyLabel));
    const cancel = h("button", "ghost small", "取消");
    cancel.type = "button";
    cancel.disabled = busy;
    cancel.onclick = close;
    const go = h("button", "btn primary small", assessment ? "開始執行" : "深度評估");
    go.type = "button";
    go.disabled = busy;
    go.onclick = assessment ? runExecute : runAssess;
    right.append(cancel, go);
    foot.append(left, right);
    modal.append(foot);
  }

  function onKey(e) {
    if (e.key === "Escape" && modalOpen && !busy) close();
  }

  function open(paperName) {
    const st = getState();
    paper = paperName || st?.paper?.name || "";
    if (!paper) { toast("請先開啟一篇論文", { err: true }); return; }
    sessionToken++;
    ensureStyles();
    files = [];
    note = "";
    preferPlots = true;
    assessment = null;
    chosenRoute = "revise";
    detailsOpen = false;
    busy = false;
    busyLabel = "";
    errMsg = "";
    modalOpen = true;

    let ov = document.getElementById("pcIntakeOverlay");
    if (!ov) {
      ov = h("div");
      ov.id = "pcIntakeOverlay";
      ov.onclick = (e) => { if (e.target === ov && !busy) close(); };
      const m = h("div");
      m.id = "pcIntakeModal";
      ov.append(m);
      document.body.append(ov);
    }
    document.addEventListener("keydown", onKey);
    render();
  }

  function close() {
    modalOpen = false;
    document.removeEventListener("keydown", onKey);
    document.getElementById("pcIntakeOverlay")?.remove();
  }

  return { open, close };
})();
