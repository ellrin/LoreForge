// 加入新實驗紀錄 (PCResultIntake):
// Clean 1-step upload dialog feeding directly into the Skeleton's incremental review
// (`POST /api/papers/{name}/intake/propose` -> `PCSkeleton.openDelta`).
// Never mutates `.tex` or `session.json` during analysis.
if (!window.PCResultIntake) window.PCResultIntake = (() => {
  const getState = () => window.state || (typeof state !== "undefined" ? state : null);

  let paper = null;
  let files = [];            // [{ filename, content, bytes }]
  let note = "";
  let preferPlots = true;
  let forceInclude = false;  // default: real content-hash dedup!
  let selectedEngine = "";
  let engineOptions = [];    // [{ value, label }]
  let busy = false;
  let busyMsg = "";
  let errMsg = "";
  let pendingConflict = null; // { existing_files, existing_ops, existing_questions }
  let needsSkeleton = false;
  let skippedOnly = [];
  let modalOpen = false;
  let sessionToken = 0;
  let activeAc = null;

  function ensureStyles() {
    if (document.getElementById("pc-intake-style")) return;
    const st = document.createElement("style");
    st.id = "pc-intake-style";
    st.textContent = `
      #pcIntakeOverlay {
        position: fixed; inset: 0; z-index: 1260;
        background: color-mix(in srgb, var(--bg) 62%, transparent);
        backdrop-filter: blur(8px); -webkit-backdrop-filter: blur(8px);
        display: flex; align-items: center; justify-content: center; padding: 24px;
      }
      #pcIntakeModal {
        width: min(680px, calc(100vw - 48px)); max-height: calc(100vh - 72px);
        display: flex; flex-direction: column;
        background: color-mix(in srgb, var(--panel) 96%, transparent);
        backdrop-filter: blur(22px); -webkit-backdrop-filter: blur(22px);
        border: 1px solid var(--line-strong);
        border-top: 1px solid color-mix(in srgb, var(--accent-text) 55%, var(--line-strong));
        border-radius: 14px; box-shadow: 0 28px 68px rgba(0, 0, 0, .42);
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
        padding: 22px 16px; text-align: center; cursor: pointer;
        background: color-mix(in srgb, var(--surface) 60%, transparent);
        transition: border-color .15s, background .15s;
      }
      .ri-drop:hover, .ri-drop.over {
        border-color: var(--accent-text);
        background: color-mix(in srgb, var(--accent-soft) 35%, var(--surface));
      }
      .ri-drop-title { font-size: 15px; font-weight: 600; color: var(--text); }
      .ri-drop-sub { font-size: 13.5px; color: var(--muted); margin-top: 4px; }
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
        width: 100%; min-height: 68px; padding: 10px 12px; border-radius: 8px;
        border: 1px solid var(--line-strong); background: var(--bg);
        color: var(--text); font: 400 14px/1.55 var(--sans); resize: vertical; box-sizing: border-box;
      }
      .ri-row {
        display: flex; align-items: center; justify-content: space-between;
        gap: 12px; flex-wrap: wrap;
      }
      .ri-model-wrap { display: inline-flex; align-items: center; gap: 8px; font-size: 13.5px; color: var(--muted); }
      .ri-model-wrap select {
        height: 32px; padding: 0 10px; border-radius: 8px;
        border: 1px solid var(--line-strong); background: var(--bg);
        color: var(--text); font: 500 13.5px var(--sans); max-width: 280px;
      }
      .ri-opt { display: inline-flex; align-items: center; gap: 8px; font-size: 14px; cursor: pointer; }
      .ri-opt input { accent-color: var(--accent); width: 15px; height: 15px; }
      .ri-safe {
        padding: 8px 12px; border-radius: 8px;
        border-left: 3px solid var(--accent-text);
        background: color-mix(in srgb, var(--surface) 70%, transparent);
        font-size: 13.5px; color: var(--muted);
      }
      .ri-err, .ri-warnbox {
        padding: 10px 12px; border-radius: 8px;
        background: color-mix(in srgb, var(--warn) 12%, transparent);
        border: 1px solid color-mix(in srgb, var(--warn) 48%, transparent);
        color: var(--text); font-size: 13.5px;
        display: flex; flex-direction: column; gap: 8px;
      }
      .ri-err { color: var(--warn); }
      .ri-warn-acts { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
      .ri-foot {
        display: flex; align-items: center; justify-content: space-between; gap: 10px;
        padding: 12px 20px; border-top: 1px solid var(--line);
      }
      .ri-foot-right { display: flex; align-items: center; gap: 8px; }
    `;
    document.head.append(st);
  }

  function toast(msg, opt = {}) {
    if (window.LoreShell?.toast) LoreShell.toast(msg, opt);
  }

  async function loadEngines() {
    const opts = [{ value: "", label: "預設（系統設定模型）" }];
    try {
      const r = await fetch("/api/engines", { cache: "no-store" });
      if (r.ok) {
        const d = await r.json();
        const addOpt = (val, lbl) => {
          if (val && !opts.some((x) => x.value === val)) opts.push({ value: val, label: lbl || val });
        };
        const agyModels = (d?.google?.available !== false ? d?.google?.models ?? [] : []).filter((m) => !/^claude/i.test(m.id));
        for (const m of agyModels) addOpt(`agy:${m.id}`, m.label || m.name || m.id);
        const claudeModels = d?.claude?.models?.length
          ? d.claude.models
          : [{ id: "opus", label: "Opus" }, { id: "sonnet", label: "Sonnet" }, { id: "haiku", label: "Haiku" }];
        for (const m of claudeModels) addOpt(`claude:${m.id}`, `Claude ${m.label || m.id}`);
        if (d?.local?.state && d.local.state !== "missing") {
          addOpt("local:current", d.local.label ? `本機 ${d.local.label}` : "本機模型");
        }
        const legacy = d?.models || d?.choices || [];
        for (const m of legacy) addOpt(m.ref || m.id || m.value || "", m.label || m.name);
      }
    } catch { /* keep real default only; never fabricate unverified models */ }
    engineOptions = opts;
    if (modalOpen) render();
  }

  async function readUtf8Checked(file) {
    const buf = await file.arrayBuffer();
    const bytes = new Uint8Array(buf);
    // Reject UTF-16 BOM or raw NUL bytes
    if (
      (bytes.length >= 2 && ((bytes[0] === 0xff && bytes[1] === 0xfe) || (bytes[0] === 0xfe && bytes[1] === 0xff)))
      || bytes.slice(0, 512).includes(0)
    ) {
      throw new Error(`「${file.name}」似乎是 UTF-16 或二進位格式，請先轉存為 UTF-8 再上傳。`);
    }
    const dec = new TextDecoder("utf-8", { fatal: true });
    try {
      return { text: dec.decode(bytes), byteLen: bytes.byteLength };
    } catch {
      throw new Error(`「${file.name}」不是有效的 UTF-8 編碼（可能是 Big5），請先轉存為 UTF-8 再上傳。`);
    }
  }

  async function addFileList(fileList) {
    if (busy) return;
    const allowed = /\.(md|markdown|txt|csv|tsv|json)$/i;
    for (const f of [...fileList]) {
      if (!allowed.test(f.name)) {
        toast(`略過不支援的格式：${f.name}`, { err: true });
        continue;
      }
      try {
        const { text: content, byteLen } = await readUtf8Checked(f);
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
          files.push({ filename: fname, content, bytes: byteLen });
        }
      } catch (e) {
        errMsg = e.message || `讀取 ${f.name} 失敗`;
      }
    }
    pendingConflict = null;
    skippedOnly = [];
    render();
  }

  async function initSkeletonFromTex() {
    if (busy || !paper) return;
    const tok = sessionToken;
    const targetPaper = paper;
    busy = true;
    busyMsg = "正在從既有論文建立骨架（不更動原稿）…";
    errMsg = "";
    render();
    try {
      await api(`/api/papers/${encodeURIComponent(targetPaper)}/draft/skeleton/distill`, {
        init_from_tex: true,
        engine: selectedEngine || null,
      });
      // P1-12: If user clicked "取消分析" or closed modal while initializing, do NOT auto-start propose!
      if (tok !== sessionToken || !modalOpen || !busy) return;
      needsSkeleton = false;
      busy = false;
      busyMsg = "";
      toast("已從既有正文建立骨架，現在繼續分析新實驗紀錄…");
      runPropose();
    } catch (e) {
      if (tok !== sessionToken || !modalOpen) return;
      errMsg = e.message || "建立骨架失敗";
      busy = false;
      busyMsg = "";
      render();
    }
  }

  async function runPropose(opts = {}) {
    if (busy || !paper) return;
    if (!files.length && !note.trim()) {
      errMsg = "請先拖曳或選取至少一份實驗紀錄（.md / .csv / .tsv / .json），或填寫補充說明。";
      render();
      return;
    }
    const tok = sessionToken;
    const targetPaper = paper;
    activeAc?.abort();
    const ac = new AbortController();
    activeAc = ac;
    busy = true;
    busyMsg = "正在比對骨架與產出修改建議…";
    errMsg = "";
    pendingConflict = null;
    needsSkeleton = false;
    skippedOnly = [];
    render();
    try {
      const r = await fetch(`/api/papers/${encodeURIComponent(targetPaper)}/intake/propose`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        signal: ac.signal,
        body: JSON.stringify({
          files: files.map((f) => ({ filename: f.filename, content: f.content })),
          note,
          prefer_plots: preferPlots,
          engine: selectedEngine || null,
          force_include_existing: forceInclude || !!opts.forceInclude,
          replace_existing: !!opts.replaceExisting,
          merge_existing_files: !!opts.mergeExistingFiles,
        }),
      });
      const raw = await r.text();
      let data = {};
      try { data = raw ? JSON.parse(raw) : {}; } catch { data = { error: raw }; }
      if (tok !== sessionToken) return;
      if (!r.ok) {
        busy = false;
        busyMsg = "";
        if (r.status === 409 && data.has_pending_delta) {
          pendingConflict = {
            existing_files: data.existing_files || [],
            existing_ops: data.existing_ops || 0,
            existing_questions: data.existing_questions || 0,
          };
        } else if (data.needs_skeleton) {
          needsSkeleton = true;
          errMsg = data.error || "尚未建立骨架";
        } else if (Array.isArray(data.files_skipped) && data.files_skipped.length) {
          skippedOnly = data.files_skipped;
          errMsg = data.error || "檔案已存在於紀錄庫中";
        } else {
          errMsg = data.error || `分析失敗（HTTP ${r.status}）`;
        }
        render();
        return;
      }
      busy = false;
      busyMsg = "";
      close();
      const d = data.delta;
      const opN = d?.ops?.length ?? 0;
      const qN = d?.questions?.length ?? 0;
      toast(`分析完成：${opN} 處修改建議、${qN} 題待確認（原稿未改動）`, { ms: 4200 });
      if (window.PCSkeleton?.openDelta) {
        PCSkeleton.openDelta(targetPaper, d);
      } else if (window.PCSkeleton?.open) {
        PCSkeleton.open(targetPaper);
      }
    } catch (e) {
      if (tok !== sessionToken || !modalOpen) return;
      if (e.name === "AbortError") {
        errMsg = "已取消本次分析（原稿與骨架均未改動）。";
      } else {
        errMsg = e.message || "分析失敗";
      }
      busy = false;
      busyMsg = "";
      render();
    } finally {
      if (activeAc === ac) activeAc = null;
    }
  }

  function cancelRun() {
    if (activeAc) activeAc.abort();
    busy = false;
    busyMsg = "";
    render();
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
    head.append(h("h2", "", "加入新實驗紀錄"));
    const closeBtn = h("button", "ico close", "✕");
    closeBtn.type = "button";
    closeBtn.setAttribute("aria-label", "關閉 Esc");
    closeBtn.onclick = () => { if (busy) cancelRun(); close(); };
    head.append(closeBtn);
    modal.append(head);

    const body = h("div", "ri-body");

    if (pendingConflict) {
      const wb = h("div", "ri-warnbox");
      wb.append(
        h("div", "", `目前還有一份待審核的修改建議（${pendingConflict.existing_ops} 處建議、${pendingConflict.existing_questions} 題待答）。直接重跑會先封存舊建議。`),
      );
      const acts = h("div", "ri-warn-acts");
      const cont = h("button", "btn primary small", "繼續審核既有建議");
      cont.type = "button";
      cont.onclick = () => {
        const p = paper;
        close();
        if (window.PCSkeleton?.open) PCSkeleton.open(p);
      };
      const merge = h("button", "btn small", "併入這批檔案重新分析");
      merge.type = "button";
      merge.onclick = () => runPropose({ replaceExisting: true, mergeExistingFiles: true });
      const repl = h("button", "ghost small", "只用這批重新分析");
      repl.type = "button";
      repl.onclick = () => runPropose({ replaceExisting: true, mergeExistingFiles: false });
      acts.append(cont, merge, repl);
      wb.append(acts);
      body.append(wb);
    }

    if (needsSkeleton) {
      const wb = h("div", "ri-warnbox");
      wb.append(h("div", "", errMsg || "這篇論文尚未建立骨架。"));
      const acts = h("div", "ri-warn-acts");
      const initBtn = h("button", "btn primary small", "從既有正文建立骨架並繼續分析");
      initBtn.type = "button";
      initBtn.onclick = initSkeletonFromTex;
      acts.append(initBtn);
      wb.append(acts);
      body.append(wb);
    } else if (errMsg) {
      const eb = h("div", "ri-err");
      eb.append(h("div", "", errMsg));
      if (skippedOnly.length) {
        const retry = h("button", "btn small", "仍要重新分析這些檔案");
        retry.type = "button";
        retry.style.alignSelf = "flex-start";
        retry.style.marginTop = "6px";
        retry.onclick = () => runPropose({ forceInclude: true });
        eb.append(retry);
      }
      body.append(eb);
    }

    const inp = document.createElement("input");
    inp.type = "file";
    inp.multiple = true;
    inp.accept = ".md,.markdown,.txt,.csv,.tsv,.json";
    inp.hidden = true;
    inp.onchange = () => { if (inp.files?.length) addFileList(inp.files); inp.value = ""; };

    const drop = h("div", "ri-drop");
    drop.append(
      h("div", "ri-drop-title", "拖曳多份實驗紀錄到此，或點擊選取檔案"),
      h("div", "ri-drop-sub", "支援 .md / .csv / .tsv / .json / .txt（UTF-8）"),
    );
    drop.onclick = () => { if (!busy) inp.click(); };
    drop.ondragenter = (e) => { if (!busy) { e.preventDefault(); drop.classList.add("over"); } };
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
        rm.disabled = busy;
        rm.onclick = () => { files.splice(idx, 1); render(); };
        chip.append(rm);
        list.append(chip);
      });
      body.append(list);
    }

    const ta = h("textarea", "ri-note");
    ta.placeholder = "補充說明（可空，例如：補上消融數據與外部驗證，希望新增趨勢圖）";
    ta.value = note;
    ta.disabled = busy;
    ta.oninput = () => { note = ta.value; };
    body.append(ta);

    const row = h("div", "ri-row");
    const opt = h("label", "ri-opt");
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.checked = preferPlots;
    cb.disabled = busy;
    cb.onchange = () => { preferPlots = cb.checked; };
    opt.append(cb, h("span", "", "優先評估可新增的數據圖"));

    const mwrap = h("label", "ri-model-wrap");
    mwrap.append(h("span", "", "分析模型"));
    const sel = document.createElement("select");
    sel.disabled = busy;
    for (const o of engineOptions) {
      const op = document.createElement("option");
      op.value = o.value;
      op.textContent = o.label;
      if (o.value === selectedEngine) op.selected = true;
      sel.append(op);
    }
    sel.onchange = () => { selectedEngine = sel.value; };
    mwrap.append(sel);
    row.append(opt, mwrap);
    body.append(row);

    body.append(h("div", "ri-safe", "確認前不會改動論文，所有變動與問題都會在骨架上標示出來讓你逐項拍板。"));

    modal.append(body);

    const foot = h("div", "ri-foot");
    const left = h("div");
    if (busy) left.append(h("span", "ri-drop-sub", busyMsg || "分析中…"));
    const right = h("div", "ri-foot-right");
    const cancel = h("button", "ghost small", busy ? "取消分析" : "取消");
    cancel.type = "button";
    cancel.onclick = () => { if (busy) cancelRun(); else close(); };
    const go = h("button", "btn primary small", busy ? "分析中…" : "產出修改建議");
    go.type = "button";
    go.disabled = busy;
    go.onclick = () => runPropose();
    right.append(cancel, go);
    foot.append(left, right);
    modal.append(foot);
  }

  function onKey(e) {
    if (e.key === "Escape" && modalOpen) {
      if (busy) cancelRun();
      else close();
    }
  }

  // P1-24: Window-level drag-drop interception while modal is open so dropping outside `.ri-drop`
  // never navigates the WKWebView and still accepts dropped experiment files!
  function onWinDragOver(e) {
    if (!modalOpen) return;
    e.preventDefault();
    document.querySelector("#pcIntakeModal .ri-drop")?.classList.add("over");
  }
  function onWinDrop(e) {
    if (!modalOpen) return;
    e.preventDefault();
    document.querySelector("#pcIntakeModal .ri-drop")?.classList.remove("over");
    if (!busy && e.dataTransfer?.files?.length) addFileList(e.dataTransfer.files);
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
    forceInclude = false;
    busy = false;
    busyMsg = "";
    errMsg = "";
    pendingConflict = null;
    needsSkeleton = false;
    skippedOnly = [];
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
    window.addEventListener("dragover", onWinDragOver);
    window.addEventListener("drop", onWinDrop);
    render();
    loadEngines();
  }

  function close() {
    activeAc?.abort();
    activeAc = null;
    modalOpen = false;
    document.removeEventListener("keydown", onKey);
    window.removeEventListener("dragover", onWinDragOver);
    window.removeEventListener("drop", onWinDrop);
    document.getElementById("pcIntakeOverlay")?.remove();
  }

  return { open, close };
})();
