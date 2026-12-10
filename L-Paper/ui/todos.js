// Track-Changes-linked Experiment Todo List UI (sidecar `.papercomposer/todos.json`
// + `review.json` Track Changes integration + Pre-draft Terminology Normalization).
if (!window.PCTodos) window.PCTodos = (() => {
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
  const PENDING_RE = /\\pending(?:cell|para|dep)?\s*\{\s*([A-Za-z][\w-]*)\s*\}/g;
  const PLACEHOLDER_999_RE = /(?<![\d.])999(?:\.9+)?(?![\d])/g;

  const getState = () => window.state || (typeof state !== "undefined" ? state : null);

  let curPaper = null;
  let data = { todos: { items: [], venue_id: "" }, journal: "", venue_patterns: null };
  let activeCat = "all";
  let drawerOpen = false;
  let escWired = false;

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
        position: fixed; right: 20px; top: 64px; bottom: 64px; width: min(520px, calc(100vw - 40px));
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
        font-size: 12px; color: var(--muted, #9ca3af); padding-left: 8px; margin-top: 3px;
        border-left: 2px solid var(--accent, #3b82f6);
      }
      #pcTodosDrawer .td-hud {
        display: grid; grid-template-columns: repeat(auto-fit, minmax(120px, 1fr)); gap: 8px;
        padding: 10px 16px; border-bottom: 1px solid var(--line, rgba(255,255,255,0.08));
        background: color-mix(in srgb, var(--surface, #1f2636) 55%, transparent);
      }
      #pcTodosDrawer .td-stat {
        padding: 6px 10px; border-left: 2px solid var(--accent, #3b82f6);
        background: color-mix(in srgb, var(--panel, #161b26) 65%, transparent);
        border-radius: 0 7px 7px 0;
      }
      #pcTodosDrawer .td-stat.warn { border-left-color: var(--warn, #f59e0b); }
      #pcTodosDrawer .td-stat-k { font-size: 12px; color: var(--muted, #9ca3af); }
      #pcTodosDrawer .td-stat-v { font: 600 15px/1.3 var(--mono, monospace); color: var(--text, #e5e7eb); }
      #pcTodosDrawer .td-stat.warn .td-stat-v { color: var(--warn, #f59e0b); }
      #pcTodosDrawer .td-999-box {
        padding: 10px 16px; border-bottom: 1px solid var(--line, rgba(255,255,255,0.08));
        background: color-mix(in srgb, var(--warn, #f59e0b) 8%, transparent);
        display: flex; flex-direction: column; gap: 6px;
      }
      #pcTodosDrawer .td-999-head {
        font-size: 12.5px; font-weight: 600; color: var(--warn, #f59e0b);
        display: flex; align-items: center; justify-content: space-between;
      }
      #pcTodosDrawer .td-bar {
        display: flex; flex-wrap: wrap; gap: 6px; padding: 10px 16px;
        border-bottom: 1px solid var(--line, rgba(255,255,255,0.08));
      }
      #pcTodosDrawer .td-btn {
        font: 500 12.5px var(--sans, system-ui); padding: 6px 11px; border-radius: 8px; cursor: pointer;
        border: 1px solid var(--line-strong, rgba(255,255,255,0.14)); background: transparent; color: inherit;
      }
      #pcTodosDrawer .td-btn:hover { border-color: var(--accent-text, #60a5fa); color: var(--accent-text, #60a5fa); }
      #pcTodosDrawer .td-btn.primary {
        background: var(--accent, #3b82f6); color: var(--accent-ink, #fff); border-color: transparent; font-weight: 600;
      }
      #pcTodosDrawer .td-btn.primary:hover { filter: brightness(1.06); color: var(--accent-ink, #fff); }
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
      #pcTodosDrawer .td-empty {
        padding: 20px 16px; border: 1px dashed var(--line-strong, rgba(255,255,255,0.18));
        border-radius: 10px; display: flex; flex-direction: column; align-items: center; gap: 10px;
        text-align: center; color: var(--muted, #9ca3af); font-size: 13px;
      }
      #pcTodosDrawer .td-card {
        border: 1px solid var(--line, rgba(255,255,255,0.1)); border-radius: 10px; padding: 11px 13px;
        background: color-mix(in srgb, var(--surface, #1f2636) 62%, transparent);
        display: flex; flex-direction: column; gap: 6px;
      }
      #pcTodosDrawer .td-card.done { opacity: 0.62; }
      #pcTodosDrawer .td-card-top { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
      #pcTodosDrawer .td-pill {
        font-size: 12px; font-weight: 600; padding: 2px 8px; border-radius: 5px;
        background: color-mix(in srgb, var(--accent, #3b82f6) 20%, transparent); color: var(--accent-text, #93c5fd);
      }
      #pcTodosDrawer .td-pill.in_review { background: rgba(245,158,11,0.22); color: #f59e0b; }
      #pcTodosDrawer .td-pill.done { background: rgba(16,185,129,0.2); color: #10b981; }
      #pcTodosDrawer .td-pill.skipped { background: rgba(148,163,184,0.2); color: #94a3b8; }
      #pcTodosDrawer .td-meta { font-size: 12.5px; color: var(--muted, #9ca3af); }
      #pcTodosDrawer .td-anchors { display: flex; flex-wrap: wrap; gap: 5px; }
      #pcTodosDrawer .td-anchor {
        font: 500 12px var(--mono, monospace); padding: 3px 8px; border-radius: 6px; cursor: pointer;
        border: 1px solid var(--line-strong, rgba(255,255,255,0.14)); background: transparent; color: var(--accent-text, #93c5fd);
      }
      #pcTodosDrawer .td-anchor:hover { border-color: var(--accent-text, #93c5fd); background: var(--accent-soft, rgba(59,130,246,0.14)); }
      #pcTodosDrawer .td-anchor.is-999 { color: var(--warn, #f59e0b); border-color: color-mix(in srgb, var(--warn, #f59e0b) 45%, transparent); }
      #pcTodosDrawer .td-actions { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 2px; }
      #pcTodosDrawer textarea.td-input {
        width: 100%; min-height: 76px; box-sizing: border-box; margin-top: 4px; padding: 8px;
        border-radius: 7px; border: 1px solid var(--line-strong, rgba(255,255,255,0.16));
        background: var(--surface, #0f172a); color: var(--text, #e5e7eb); font: 12.5px var(--mono, monospace);
      }
    `;
    document.head.append(st);
  }

  function stripTexComments(t) {
    return window.PCTex?.stripComments ? window.PCTex.stripComments(t) : String(t ?? "").replace(/(?<!\\)%[^\n]*/g, "");
  }

  /** Scan open paper for `\pending{...}` marks and literal `999` placeholder numbers. */
  function scanPlaceholders() {
    const st = getState();
    const paper = st?.paper;
    if (!paper) return { pendingIds: [], hits999: [], total999: 0 };
    const pendingIds = new Set();
    const hits999 = [];
    let total999 = 0;

    const frontClean = stripTexComments(paper.front ?? "");
    for (const m of frontClean.matchAll(PENDING_RE)) pendingIds.add(m[1]);
    const front999 = [...frontClean.matchAll(PLACEHOLDER_999_RE)];
    if (front999.length) {
      total999 += front999.length;
      hits999.push({ front: true, count: front999.length, label: `摘要／前頁 ×${front999.length}` });
    }

    (paper.sections ?? []).forEach((sec, si) => {
      (sec.paragraphs ?? []).forEach((raw, pi) => {
        const clean = stripTexComments(raw);
        for (const m of clean.matchAll(PENDING_RE)) pendingIds.add(m[1]);
        const found999 = [...clean.matchAll(PLACEHOLDER_999_RE)];
        if (found999.length) {
          total999 += found999.length;
          const lab = clean.match(/\\label\{([^}]+)\}/)?.[1];
          hits999.push({
            file: sec.file,
            si,
            pi,
            count: found999.length,
            label: lab ? `${lab} ×${found999.length}` : `${sec.title || sec.file} #${pi + 1} ×${found999.length}`,
          });
        }
      });
    });

    return { pendingIds: [...pendingIds].sort(), hits999, total999 };
  }

  function openCount() {
    const items = data.todos?.items ?? [];
    return items.filter((i) => i.status === "open" || i.status === "in_review").length;
  }

  function jumpToAnchor(anchor) {
    const st = getState();
    if (!st?.paper) return;
    if (anchor.front) {
      const frontEl = document.getElementById("front");
      if (frontEl) {
        if (window.PCLazy?.jump) window.PCLazy.jump(frontEl, { block: "start", behavior: "smooth", highlight: true });
        else frontEl.scrollIntoView({ behavior: "smooth", block: "start" });
      }
      return;
    }
    if (!st.paper.sections) return;
    const si = anchor.si ?? st.paper.sections.findIndex((s) => s.file === anchor.file);
    if (si < 0) return LoreShell.toast(`找不到章節 ${anchor.file}`);
    let pi = anchor.pi ?? anchor.paragraph_index ?? 0;
    const needle = anchor.table_label || anchor.figure_label;
    if (needle) {
      const found = st.paper.sections[si].paragraphs.findIndex((p) => p.includes(`\\label{${needle}}`));
      if (found >= 0) pi = found;
    }
    const target = document.querySelector(`#paper .para[data-s="${si}"][data-p="${pi}"]`);
    if (target) {
      if (typeof select === "function") select(si, pi);
      if (window.PCLazy?.jump) window.PCLazy.jump(target, { block: "center", behavior: "smooth", highlight: true });
      else target.scrollIntoView({ behavior: "smooth", block: "center" });
      target.classList.remove("pc-jump-flash");
      void target.offsetWidth;
      target.classList.add("pc-jump-flash");
    }
  }

  function wireEsc() {
    if (escWired) return;
    escWired = true;
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && drawerOpen && !document.querySelector("dialog[open]")) {
        close();
      }
    });
  }

  function toggleDrawer() {
    drawerOpen = !drawerOpen;
    if (drawerOpen) renderDrawer();
    else document.getElementById("pcTodosDrawer")?.remove();
  }

  function close() {
    drawerOpen = false;
    document.getElementById("pcTodosDrawer")?.remove();
  }

  function updatePillEl(btn) {
    if (!btn) return;
    const openN = openCount();
    const { total999 } = scanPlaceholders();
    const hasPending = openN > 0 || total999 > 0;
    btn.classList.toggle("has-open", hasPending);
    btn.replaceChildren();
    btn.append(document.createTextNode("實驗待辦"));
    const cnt = document.createElement("span");
    cnt.className = "cnt";
    cnt.textContent = String(openN);
    btn.append(cnt);
    if (total999 > 0) {
      const b999 = document.createElement("span");
      b999.className = "cnt-999";
      b999.textContent = `999×${total999}`;
      btn.append(b999);
    }
    btn.title = total999 > 0
      ? `實驗待辦 ${openN} 項 · 內文尚有 ${total999} 處 999 佔位數值（點擊開啟清單）`
      : `實驗待辦 ${openN} 項（點擊開啟或產生待辦清單）`;
  }

  /** Mount the L-Shelf HUD pill directly inside #statusbar (called by app.js renderStatus). */
  function status(bar) {
    const st = getState();
    if (!bar || !st?.paper?.name) return;
    ensureStyles();
    wireEsc();
    let pill = document.getElementById("pcTodoPill");
    if (!pill || !bar.contains(pill)) {
      pill = document.createElement("button");
      pill.id = "pcTodoPill";
      pill.type = "button";
      pill.className = "todo-pill";
      pill.onclick = toggleDrawer;
      bar.append(pill);
    }
    updatePillEl(pill);
    document.getElementById("pcTodoFab")?.remove();
  }

  function renderFab() {
    ensureStyles();
    wireEsc();
    const pill = document.getElementById("pcTodoPill");
    if (pill && pill.isConnected) {
      updatePillEl(pill);
      document.getElementById("pcTodoFab")?.remove();
      return;
    }
    const bar = document.getElementById("statusbar");
    if (bar && getState()?.paper?.name) {
      status(bar);
      return;
    }
    let fab = document.getElementById("pcTodoFab");
    if (!fab) {
      fab = document.createElement("button");
      fab.id = "pcTodoFab";
      fab.type = "button";
      fab.onclick = toggleDrawer;
      document.body.append(fab);
    }
    updatePillEl(fab);
  }

  async function refresh() {
    const st = getState();
    const paperName = st?.paper?.name ?? null;
    if (!paperName) {
      document.getElementById("pcTodoFab")?.remove();
      document.getElementById("pcTodoPill")?.remove();
      document.getElementById("pcTodosDrawer")?.remove();
      curPaper = null;
      drawerOpen = false;
      data = { todos: { items: [], venue_id: "" }, journal: "", venue_patterns: null };
      return;
    }
    curPaper = paperName;
    try {
      data = await api(`/api/papers/${encodeURIComponent(curPaper)}/todos`);
    } catch {
      data = { todos: { items: [], venue_id: "" }, journal: "", venue_patterns: null };
    }
    renderFab();
    window.updatePendingChip?.();
    if (drawerOpen) renderDrawer();
  }

  async function runGenerate(btn) {
    if (!curPaper) return;
    const orig = btn.textContent;
    btn.disabled = true;
    btn.textContent = "比對藍圖分析中…";
    try {
      const res = await api(`/api/papers/${encodeURIComponent(curPaper)}/todos/generate`, {});
      data.todos = res.todos;
      renderFab();
      window.updatePendingChip?.();
      renderDrawer();
      LoreShell.toast(`已建立 ${res.todos.items.length} 項實驗待辦並匯出 experiment_todo.md`, { ms: 5000 });
    } catch (e) {
      LoreShell.toast(`產生待辦失敗：${e.message}`, { err: true, ms: 6000 });
      btn.disabled = false;
      btn.textContent = orig;
    }
  }

  function renderDrawer() {
    ensureStyles();
    wireEsc();
    document.getElementById("pcTodosDrawer")?.remove();
    if (!curPaper) return;

    const d = document.createElement("aside");
    d.id = "pcTodosDrawer";

    const head = document.createElement("div");
    head.className = "td-head";
    const hLeft = document.createElement("div");
    const t = document.createElement("div");
    t.className = "td-title";
    t.textContent = "實驗待辦清單（追蹤修訂連動）";
    const sub = document.createElement("div");
    sub.className = "td-sub";
    const vp = data.venue_patterns;
    sub.textContent = vp
      ? `${(vp.venue || data.journal || "").toUpperCase()} 藍圖（${vp.papers_analyzed} 篇 · 均 ${vp.avg_tables} 表 / ${vp.avg_figures} 圖）`
      : "貼入數據後自動轉為追蹤修訂供逐筆接受或拒絕";
    hLeft.append(t, sub);
    const closeBtn = document.createElement("button");
    closeBtn.className = "td-btn";
    closeBtn.textContent = "關閉";
    closeBtn.onclick = close;
    head.append(hLeft, closeBtn);

    const items = data.todos?.items ?? [];
    const openN = openCount();
    const { pendingIds, hits999, total999 } = scanPlaceholders();

    const hud = document.createElement("div");
    hud.className = "td-hud";
    const addStat = (k, v, warn = false) => {
      const box = document.createElement("div");
      box.className = `td-stat${warn ? " warn" : ""}`;
      const lk = document.createElement("div");
      lk.className = "td-stat-k";
      lk.textContent = k;
      const lv = document.createElement("div");
      lv.className = "td-stat-v";
      lv.textContent = v;
      box.append(lk, lv);
      hud.append(box);
    };
    addStat("實驗缺口", `${openN} / ${items.length}`);
    addStat("999 佔位數值", `${total999} 處`, total999 > 0);
    if (pendingIds.length > 0) addStat("\\pending 標記", `${pendingIds.length} 項`, true);

    const bar = document.createElement("div");
    bar.className = "td-bar";

    const genBtn = document.createElement("button");
    genBtn.className = "td-btn primary";
    genBtn.textContent = "產生待辦";
    genBtn.title = "依期刊藍圖掃描缺口並產生 T1..Tn 實驗待辦";
    genBtn.onclick = () => runGenerate(genBtn);

    const normBtn = document.createElement("button");
    normBtn.className = "td-btn";
    normBtn.textContent = "術語正規化";
    normBtn.onclick = async () => {
      normBtn.disabled = true;
      normBtn.textContent = "掃描術語中…";
      try {
        const res = await api(`/api/papers/${encodeURIComponent(curPaper)}/terms/normalize`, { apply: true });
        LoreShell.toast(`術語正規化完成：偵測 ${res.mappings.length} 項、產生 ${res.applied_changes} 筆追蹤修訂`, { ms: 6000 });
        if (typeof openPaper === "function") await openPaper(curPaper, { keepHome: true });
      } catch (e) {
        LoreShell.toast(`術語正規化失敗：${e.message}`, { err: true, ms: 6000 });
      } finally {
        normBtn.disabled = false;
        normBtn.textContent = "術語正規化";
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

    let box999 = null;
    if (total999 > 0) {
      box999 = document.createElement("div");
      box999.className = "td-999-box";
      const h999 = document.createElement("div");
      h999.className = "td-999-head";
      h999.textContent = `未回填 999 佔位數值（${total999} 處 · ${hits999.length} 段）`;
      const anchors999 = document.createElement("div");
      anchors999.className = "td-anchors";
      hits999.forEach((h) => {
        const b = document.createElement("button");
        b.type = "button";
        b.className = "td-anchor is-999";
        b.textContent = h.label;
        b.onclick = () => jumpToAnchor(h);
        anchors999.append(b);
      });
      box999.append(h999, anchors999);
    }

    const tabs = document.createElement("div");
    tabs.className = "td-tabs";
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
      empty.className = "td-empty";
      const msg = document.createElement("div");
      msg.textContent = items.length
        ? "此分類沒有待辦項目。"
        : "目前尚未建立實驗待辦項目。";
      empty.append(msg);
      if (!items.length) {
        const go = document.createElement("button");
        go.type = "button";
        go.className = "td-btn primary";
        go.textContent = "產生待辦";
        go.onclick = () => runGenerate(go);
        empty.append(go);
      }
      list.append(empty);
    } else {
      shown.forEach((item) => list.append(buildCard(item)));
    }

    d.append(head, hud, bar);
    if (box999) d.append(box999);
    d.append(tabs, list);
    document.body.append(d);
  }

  function buildCard(item) {
    const st = getState();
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
        if (Array.isArray(res.sections) && st?.paper) st.paper.sections = res.sections;
        if (typeof render === "function") render();
        renderFab();
        window.updatePendingChip?.();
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
        window.updatePendingChip?.();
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
          window.updatePendingChip?.();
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

  // Fallback watcher in case a paper switches outside openPaper().
  setInterval(() => {
    const name = getState()?.paper?.name ?? null;
    if (name !== curPaper) refresh();
  }, 1500);

  return {
    refresh,
    status,
    openCount,
    scanPlaceholders,
    open: () => { drawerOpen = true; refresh(); },
    close,
  };
})();
