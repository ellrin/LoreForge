// Track-Changes-linked Experiment Todo List UI (sidecar `.papercomposer/todos.json`
// + `review.json` Track Changes integration + Pre-draft Terminology Normalization).
window.PCTodos = (() => {
  const CAT_LABEL = {
    compute: "免重訓補算",
    visual: "補定性圖",
    unblind: "待解盲／判讀",
    optional_exp: "選配補強",
  };
  const STATUS_LABEL = {
    open: "待補",
    in_review: "追蹤修訂中",
    done: "已完成",
    skipped: "已略過",
  };

  let curPaper = null;
  let data = { todos: { items: [], venue_id: "" }, journal: "", venue_patterns: null };
  let activeCat = "all";
  let drawerOpen = false;

  function ensureStyles() {
    if (document.getElementById("pc-todos-style")) return;
    const st = document.createElement("style");
    st.id = "pc-todos-style";
    st.textContent = `
      #pcTodoFab {
        position: fixed; right: 20px; bottom: 44px; z-index: 900;
        display: inline-flex; align-items: center; gap: 8px;
        padding: 8px 14px; border-radius: 999px; cursor: pointer;
        font: 600 13px var(--sans, system-ui);
        color: var(--text, #e5e7eb);
        background: color-mix(in srgb, var(--panel, #161b26) 92%, transparent);
        backdrop-filter: blur(16px); -webkit-backdrop-filter: blur(16px);
        border: 1px solid var(--line-strong, rgba(255,255,255,0.16));
        border-top: 1px solid color-mix(in srgb, var(--accent, #3b82f6) 55%, rgba(255,255,255,0.22));
        box-shadow: 0 10px 28px rgba(0,0,0,0.28);
      }
      #pcTodoFab:hover { border-color: var(--accent-text, #60a5fa); }
      #pcTodoFab .cnt {
        padding: 1px 7px; border-radius: 999px; font-size: 12px;
        background: color-mix(in srgb, var(--accent, #3b82f6) 24%, transparent);
        color: var(--accent-text, #60a5fa);
      }
      #pcTodosDrawer {
        position: fixed; right: 20px; top: 64px; bottom: 92px; width: min(500px, calc(100vw - 40px));
        z-index: 1150; display: flex; flex-direction: column;
        background: color-mix(in srgb, var(--panel, #161b26) 95%, transparent);
        backdrop-filter: blur(20px); -webkit-backdrop-filter: blur(20px);
        border: 1px solid var(--line-strong, rgba(255,255,255,0.14));
        border-top: 1px solid color-mix(in srgb, var(--accent, #3b82f6) 55%, rgba(255,255,255,0.24));
        border-radius: 14px; box-shadow: 0 22px 54px rgba(0,0,0,0.42);
        color: var(--text, #e5e7eb); font: 400 13px/1.5 var(--sans, system-ui);
      }
      #pcTodosDrawer .td-head {
        padding: 14px 16px; border-bottom: 1px solid var(--line, rgba(255,255,255,0.08));
        display: flex; align-items: center; justify-content: space-between; gap: 10px;
      }
      #pcTodosDrawer .td-title { font-weight: 600; font-size: 15px; }
      #pcTodosDrawer .td-sub {
        font-size: 12px; color: var(--muted, #9ca3af); padding-left: 8px; margin-top: 2px;
        border-left: 2px solid var(--accent, #3b82f6);
      }
      #pcTodosDrawer .td-bar {
        display: flex; flex-wrap: wrap; gap: 6px; padding: 10px 16px;
        border-bottom: 1px solid var(--line, rgba(255,255,255,0.08));
      }
      #pcTodosDrawer .td-btn {
        font: 500 12.5px var(--sans, system-ui); padding: 5px 10px; border-radius: 7px; cursor: pointer;
        border: 1px solid var(--line-strong, rgba(255,255,255,0.14)); background: transparent; color: inherit;
      }
      #pcTodosDrawer .td-btn:hover { border-color: var(--accent-text, #60a5fa); }
      #pcTodosDrawer .td-btn.primary {
        background: var(--accent, #3b82f6); color: #fff; border-color: transparent; font-weight: 600;
      }
      #pcTodosDrawer .td-btn:disabled { opacity: 0.55; cursor: wait; }
      #pcTodosDrawer .td-tabs {
        display: flex; gap: 4px; padding: 8px 16px 0; overflow-x: auto;
        border-bottom: 1px solid var(--line, rgba(255,255,255,0.08));
      }
      #pcTodosDrawer .td-tab {
        padding: 6px 10px; border: none; background: transparent; color: var(--muted, #9ca3af);
        font: 500 12.5px var(--sans, system-ui); cursor: pointer; border-bottom: 2px solid transparent; white-space: nowrap;
      }
      #pcTodosDrawer .td-tab.on { color: var(--text, #fff); border-bottom-color: var(--accent, #3b82f6); }
      #pcTodosDrawer .td-list {
        flex: 1; overflow-y: auto; padding: 12px 16px; display: flex; flex-direction: column; gap: 10px;
      }
      #pcTodosDrawer .td-card {
        border: 1px solid var(--line, rgba(255,255,255,0.1)); border-radius: 10px; padding: 11px 13px;
        background: color-mix(in srgb, var(--surface, #1f2636) 62%, transparent);
        display: flex; flex-direction: column; gap: 6px;
      }
      #pcTodosDrawer .td-card.done { opacity: 0.62; }
      #pcTodosDrawer .td-card-top { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
      #pcTodosDrawer .td-pill {
        font-size: 11.5px; font-weight: 600; padding: 1px 7px; border-radius: 5px;
        background: color-mix(in srgb, var(--accent, #3b82f6) 20%, transparent); color: var(--accent-text, #93c5fd);
      }
      #pcTodosDrawer .td-pill.in_review { background: rgba(245,158,11,0.22); color: #f59e0b; }
      #pcTodosDrawer .td-pill.done { background: rgba(16,185,129,0.2); color: #10b981; }
      #pcTodosDrawer .td-pill.skipped { background: rgba(148,163,184,0.2); color: #94a3b8; }
      #pcTodosDrawer .td-meta { font-size: 12.5px; color: var(--muted, #9ca3af); }
      #pcTodosDrawer .td-anchors { display: flex; flex-wrap: wrap; gap: 5px; }
      #pcTodosDrawer .td-anchor {
        font: 500 11.5px var(--mono, monospace); padding: 2px 7px; border-radius: 5px; cursor: pointer;
        border: 1px solid var(--line-strong, rgba(255,255,255,0.14)); background: transparent; color: var(--accent-text, #93c5fd);
      }
      #pcTodosDrawer .td-actions { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 2px; }
      #pcTodosDrawer textarea.td-input {
        width: 100%; min-height: 76px; box-sizing: border-box; margin-top: 4px; padding: 8px;
        border-radius: 7px; border: 1px solid var(--line-strong, rgba(255,255,255,0.16));
        background: var(--surface, #0f172a); color: var(--text, #e5e7eb); font: 12.5px var(--mono, monospace);
      }
    `;
    document.head.append(st);
  }

  function jumpToAnchor(anchor) {
    if (!state?.paper?.sections) return;
    const si = state.paper.sections.findIndex((s) => s.file === anchor.file);
    if (si < 0) return LoreShell.toast(`找不到章節 ${anchor.file}`);
    let pi = anchor.paragraph_index ?? 0;
    const needle = anchor.table_label || anchor.figure_label;
    if (needle) {
      const found = state.paper.sections[si].paragraphs.findIndex((p) => p.includes(`\\label{${needle}}`));
      if (found >= 0) pi = found;
    }
    const target = document.querySelector(`#paper .para[data-s="${si}"][data-p="${pi}"]`);
    if (target) {
      if (typeof select === "function") select(si, pi);
      target.scrollIntoView({ behavior: "smooth", block: "center" });
      target.classList.remove("pc-jump-flash");
      void target.offsetWidth;
      target.classList.add("pc-jump-flash");
    }
  }

  async function refresh() {
    if (!window.state?.paper?.name) {
      document.getElementById("pcTodoFab")?.remove();
      document.getElementById("pcTodosDrawer")?.remove();
      curPaper = null;
      return;
    }
    curPaper = state.paper.name;
    try {
      data = await api(`/api/papers/${encodeURIComponent(curPaper)}/todos`);
    } catch {
      data = { todos: { items: [], venue_id: "" }, journal: "", venue_patterns: null };
    }
    renderFab();
    if (drawerOpen) renderDrawer();
  }

  function renderFab() {
    ensureStyles();
    let fab = document.getElementById("pcTodoFab");
    if (!fab) {
      fab = document.createElement("button");
      fab.id = "pcTodoFab";
      fab.type = "button";
      fab.onclick = () => {
        drawerOpen = !drawerOpen;
        if (drawerOpen) renderDrawer();
        else document.getElementById("pcTodosDrawer")?.remove();
      };
      document.body.append(fab);
    }
    const items = data.todos?.items ?? [];
    const openN = items.filter((i) => i.status === "open" || i.status === "in_review").length;
    fab.innerHTML = "";
    fab.append(document.createTextNode("實驗待辦"));
    const cnt = document.createElement("span");
    cnt.className = "cnt";
    cnt.textContent = String(openN);
    fab.append(cnt);
  }

  function renderDrawer() {
    ensureStyles();
    document.getElementById("pcTodosDrawer")?.remove();
    if (!curPaper) return;

    const d = document.createElement("aside");
    d.id = "pcTodosDrawer";

    const head = document.createElement("div");
    head.className = "td-head";
    const hLeft = document.createElement("div");
    const t = document.createElement("div");
    t.className = "td-title";
    t.textContent = "實驗補足待辦（追蹤修訂連動）";
    const sub = document.createElement("div");
    sub.className = "td-sub";
    const vp = data.venue_patterns;
    sub.textContent = vp
      ? `${(vp.venue || data.journal || "").toUpperCase()} 藍圖（${vp.papers_analyzed} 篇 · 均 ${vp.avg_tables} 表 / ${vp.avg_figures} 圖）`
      : "貼入數據後自動轉為追蹤修訂供逐筆接受或拒絕";
    hLeft.append(t, sub);
    const close = document.createElement("button");
    close.className = "td-btn";
    close.textContent = "關閉";
    close.onclick = () => { drawerOpen = false; d.remove(); };
    head.append(hLeft, close);

    const bar = document.createElement("div");
    bar.className = "td-bar";

    const genBtn = document.createElement("button");
    genBtn.className = "td-btn primary";
    genBtn.textContent = "依期刊藍圖產生待辦";
    genBtn.onclick = async () => {
      genBtn.disabled = true;
      genBtn.textContent = "比對藍圖分析中…";
      try {
        const res = await api(`/api/papers/${encodeURIComponent(curPaper)}/todos/generate`, {});
        data.todos = res.todos;
        renderFab();
        renderDrawer();
        LoreShell.toast(`已建立 ${res.todos.items.length} 項實驗待辦並匯出 experiment_todo.md`, { ms: 5000 });
      } catch (e) {
        LoreShell.toast(`產生待辦失敗：${e.message}`, { err: true, ms: 6000 });
        genBtn.disabled = false;
        genBtn.textContent = "依期刊藍圖產生待辦";
      }
    };

    const normBtn = document.createElement("button");
    normBtn.className = "td-btn";
    normBtn.textContent = "術語正規化（去 arm 化）";
    normBtn.onclick = async () => {
      normBtn.disabled = true;
      normBtn.textContent = "掃描術語中…";
      try {
        const res = await api(`/api/papers/${encodeURIComponent(curPaper)}/terms/normalize`, { apply: true });
        LoreShell.toast(`術語正規化完成：偵測 ${res.mappings.length} 項、產生 ${res.applied_changes} 筆追蹤修訂`, { ms: 6000 });
        if (typeof openPaper === "function") await openPaper(curPaper);
      } catch (e) {
        LoreShell.toast(`術語正規化失敗：${e.message}`, { err: true, ms: 6000 });
      } finally {
        normBtn.disabled = false;
        normBtn.textContent = "術語正規化（去 arm 化）";
      }
    };

    const expBtn = document.createElement("button");
    expBtn.className = "td-btn";
    expBtn.textContent = "匯出 todo.md";
    expBtn.onclick = async () => {
      try {
        const r = await api(`/api/papers/${encodeURIComponent(curPaper)}/todos/export-md`, {});
        LoreShell.toast(`已匯出：${r.path}`, { ms: 5000 });
      } catch (e) {
        LoreShell.toast(`匯出失敗：${e.message}`, { err: true });
      }
    };

    bar.append(genBtn, normBtn, expBtn);

    const tabs = document.createElement("div");
    tabs.className = "td-tabs";
    const items = data.todos?.items ?? [];
    [
      ["all", `全部 (${items.length})`],
      ["compute", `免重訓補算 (${items.filter((x) => x.category === "compute").length})`],
      ["visual", `補定性圖 (${items.filter((x) => x.category === "visual").length})`],
      ["unblind", `待解盲 (${items.filter((x) => x.category === "unblind").length})`],
      ["optional_exp", `選配補強 (${items.filter((x) => x.category === "optional_exp").length})`],
    ].forEach(([key, label]) => {
      const b = document.createElement("button");
      b.className = `td-tab ${activeCat === key ? "on" : ""}`;
      b.textContent = label;
      b.onclick = () => { activeCat = key; renderDrawer(); };
      tabs.append(b);
    });

    const list = document.createElement("div");
    list.className = "td-list";
    const shown = activeCat === "all" ? items : items.filter((x) => x.category === activeCat);
    if (!shown.length) {
      const empty = document.createElement("div");
      empty.className = "td-meta";
      empty.textContent = "目前沒有待辦項目。可點上方「依期刊藍圖產生待辦」自動比對缺口。";
      list.append(empty);
    } else {
      shown.forEach((item) => list.append(buildCard(item)));
    }

    d.append(head, bar, tabs, list);
    document.body.append(d);
  }

  function buildCard(item) {
    const card = document.createElement("div");
    card.className = `td-card ${item.status === "done" || item.status === "skipped" ? "done" : ""}`;

    const top = document.createElement("div");
    top.className = "td-card-top";
    const idPill = document.createElement("span");
    idPill.className = "td-pill";
    idPill.textContent = `${item.id} · ${CAT_LABEL[item.category] || item.category}`;
    const stPill = document.createElement("span");
    stPill.className = `td-pill ${item.status}`;
    stPill.textContent = STATUS_LABEL[item.status] || item.status;
    const title = document.createElement("strong");
    title.textContent = item.title;
    top.append(idPill, stPill, title);
    card.append(top);

    if (item.needed_spec) {
      const spec = document.createElement("div");
      spec.className = "td-meta";
      spec.textContent = `需補：${item.needed_spec}`;
      card.append(spec);
    }
    if (item.claim_impact) {
      const imp = document.createElement("div");
      imp.className = "td-meta";
      imp.textContent = `若略過：${item.claim_impact}`;
      card.append(imp);
    }

    if (item.targets?.length) {
      const anchors = document.createElement("div");
      anchors.className = "td-anchors";
      item.targets.forEach((a) => {
        const b = document.createElement("button");
        b.className = "td-anchor";
        b.textContent = a.table_label || a.figure_label || `${a.file} #${(a.paragraph_index ?? 0) + 1}`;
        b.title = a.exact || a.file;
        b.onclick = () => jumpToAnchor(a);
        anchors.append(b);
      });
      card.append(anchors);
    }

    const actions = document.createElement("div");
    actions.className = "td-actions";

    const fillArea = document.createElement("div");
    fillArea.hidden = true;
    const ta = document.createElement("textarea");
    ta.className = "td-input";
    ta.placeholder = "貼上跑完的數字、CSV 或終端機輸出，將自動產生追蹤修訂 Diff 供確認…";
    const submitFill = document.createElement("button");
    submitFill.className = "td-btn primary";
    submitFill.textContent = "寫入追蹤修訂 Diff";
    submitFill.onclick = async () => {
      if (!ta.value.trim()) return LoreShell.toast("請先貼上實驗數據");
      submitFill.disabled = true;
      submitFill.textContent = "回填並建立追蹤修訂…";
      try {
        const res = await api(`/api/papers/${encodeURIComponent(curPaper)}/todos/${encodeURIComponent(item.id)}/fill`, { data: ta.value.trim() });
        data.todos = res.todos;
        if (Array.isArray(res.sections) && state.paper) state.paper.sections = res.sections;
        if (typeof render === "function") render();
        renderFab();
        renderDrawer();
        LoreShell.toast(`已產生 ${res.change_ids.length} 筆追蹤修訂，請於審閱欄確認接受／拒絕`, { ms: 6000 });
      } catch (e) {
        LoreShell.toast(`回填失敗：${e.message}`, { err: true, ms: 6000 });
        submitFill.disabled = false;
        submitFill.textContent = "寫入追蹤修訂 Diff";
      }
    };
    fillArea.append(ta, submitFill);

    if (item.category === "visual") {
      const upBtn = document.createElement("button");
      upBtn.className = "td-btn primary";
      upBtn.textContent = "跳至圖位上傳";
      upBtn.onclick = () => { if (item.targets?.[0]) jumpToAnchor(item.targets[0]); };
      actions.append(upBtn);
    } else if (item.status !== "done") {
      const fillBtn = document.createElement("button");
      fillBtn.className = "td-btn primary";
      fillBtn.textContent = "貼上數據回填";
      fillBtn.onclick = () => { fillArea.hidden = !fillArea.hidden; if (!fillArea.hidden) ta.focus(); };
      actions.append(fillBtn);
    }

    if (item.status !== "done") {
      const doneBtn = document.createElement("button");
      doneBtn.className = "td-btn";
      doneBtn.textContent = "標記完成";
      doneBtn.onclick = async () => {
        const res = await api(`/api/papers/${encodeURIComponent(curPaper)}/todos/${encodeURIComponent(item.id)}/status`, { status: "done" });
        data.todos = res.todos;
        renderFab();
        renderDrawer();
      };
      actions.append(doneBtn);
    }

    if (item.status === "open") {
      const skipBtn = document.createElement("button");
      skipBtn.className = "td-btn";
      skipBtn.textContent = "略過並收斂宣稱";
      skipBtn.onclick = async () => {
        skipBtn.disabled = true;
        try {
          const res = await api(`/api/papers/${encodeURIComponent(curPaper)}/todos/${encodeURIComponent(item.id)}/skip`, { soften_claims: true });
          data.todos = res.todos;
          renderFab();
          renderDrawer();
          LoreShell.toast(`已略過 ${item.id}${res.change_ids?.length ? `（已產生 ${res.change_ids.length} 筆收斂追蹤修訂）` : ""}`, { ms: 5000 });
        } catch (e) {
          LoreShell.toast(`操作失敗：${e.message}`, { err: true });
          skipBtn.disabled = false;
        }
      };
      actions.append(skipBtn);
    }

    card.append(actions, fillArea);
    return card;
  }

  // Watch paper switches cleanly without requiring edits to index.html/app.js.
  setInterval(() => {
    const name = window.state?.paper?.name ?? null;
    if (name !== curPaper) refresh();
  }, 1200);

  return { refresh, open: () => { drawerOpen = true; refresh(); } };
})();
