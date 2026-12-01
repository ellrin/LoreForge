// L-Shelf filing confirmation panel: lets the author review planned moves (grouped by source
// and confidence), edit destinations or outer bundle folder names, mark folder policies
// (keep / bundle / personal), execute confirmed batches, and undo the last batch.
//
// Uses /api/filing/{plan,refresh,move,undo,policy}, LoreShell (menu / ask / toast), and icons.js.
"use strict";
(() => {
  const h = (tag, attrs = {}, ...kids) => {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs ?? {})) {
      if (v == null || v === false) continue;
      if (k === "class") e.className = v;
      else if (k.startsWith("on") && typeof v === "function") e.addEventListener(k.slice(2), v);
      else e.setAttribute(k, v === true ? "" : v);
    }
    for (const c of kids.flat()) if (c != null && c !== false) e.append(c);
    return e;
  };

  const KIND_TAG = {
    project: "專案",
    bundle: "保密盒",
    folder: "資料夾",
    dataset: "資料集",
    package: "套件",
    file: "檔案",
  };
  const BUCKETS = [
    ["certain", "規則確定"],
    ["model", "模型建議"],
    ["open", "待確認／例外"],
  ];
  const PAGE_SIZE = 20;

  async function api(method, path, body) {
    const r = await fetch(path, {
      method,
      cache: "no-store",
      headers: body ? { "content-type": "application/json" } : {},
      body: body ? JSON.stringify(body) : undefined,
    });
    const d = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(d.error || `${r.status}`);
    return d;
  }

  function folderBasename(p) {
    return (p || "").replace(/\/+$/, "").split("/").pop() || p || "";
  }

  function parentOf(p) {
    const clean = (p || "").replace(/\/+$/, "");
    const i = clean.lastIndexOf("/");
    return i > 0 ? clean.slice(0, i) : clean;
  }

  function firstSubfolder(rel) {
    const parts = (rel || "").split("/").filter(Boolean);
    return parts.length > 1 ? parts[0] : "";
  }

  function formatStamp(s) {
    if (!s) return "尚未執行離峰排程";
    const d = new Date(s);
    if (Number.isNaN(d.getTime())) return s;
    const pad = (n) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }

  function mount({ slot, host, onOpenChange, onMoved, isDemo }) {
    const st = {
      open: false,
      loading: false,
      busy: false,
      plan: null,
      source: "ALL",
      subfolder: "ALL",
      bucket: "certain",
      query: "",
      page: 1,
      showPolicies: false,
      selected: new Set(),      // row.from
      edits: new Map(),         // row.from -> { target, rename }
    };

    // ── top bar button ──
    const badgeEl = h("span", { class: "filing-badge", hidden: true });
    const trigBtn = h(
      "button",
      {
        type: "button",
        class: "filing-trig",
        "aria-label": "檔案歸位 G",
        "aria-expanded": "false",
        onclick: () => toggle(),
      },
      icon("layers"),
      h("span", {}, "歸位"),
      badgeEl
    );
    slot.append(trigBtn);

    // ── panel container (persistent slots so filter input keeps focus & CJK IME state) ──
    const topSlot = h("div", { class: "fp-top-slot" });
    const bucketsEl = h("div", { class: "fp-buckets", role: "tablist" });
    let composing = false;
    const qInput = h("input", {
      type: "search",
      class: "fp-q",
      placeholder: "過濾路徑、標籤、理由…",
      autocomplete: "off",
      spellcheck: "false",
      oncompositionstart: () => { composing = true; },
      oncompositionend: (e) => { composing = false; st.query = e.target.value; st.page = 1; renderBody(); },
      oninput: (e) => { if (composing) return; st.query = e.target.value; st.page = 1; renderBody(); },
    });
    const pagerEl = h("div", { class: "fp-pager", hidden: true });
    const barEl = h("div", { class: "fp-bar" }, bucketsEl, qInput, pagerEl);
    const bodySlot = h("div", { class: "fp-body-slot" });
    const footSlot = h("div", { class: "fp-foot-slot" });
    const panelEl = h(
      "section",
      { class: "filing-panel", id: "filingPanel", hidden: true, role: "dialog", "aria-label": "檔案歸位審核" },
      topSlot,
      barEl,
      bodySlot,
      footSlot
    );
    const datalistEl = h("datalist", { id: "filingTargets" });
    host.append(panelEl, datalistEl);

    function updateBadge() {
      const n = st.plan?.rows?.length ?? 0;
      badgeEl.textContent = String(n);
      badgeEl.hidden = n === 0;
      trigBtn.classList.toggle("has-items", n > 0);
    }

    function targetChoices() {
      const set = new Set(st.plan?.targets ?? []);
      const topics = st.plan?.topics ?? [];
      for (const t of topics) {
        const clean = t.trim().replace(/\s+/g, "_");
        if (!clean) continue;
        for (const leaf of ["Papers", "Slides", "Datasets", "Code", "Manuscripts"]) {
          set.add(`Research/${clean}/${leaf}`);
        }
      }
      return [...set].sort();
    }

    function syncDatalist() {
      datalistEl.replaceChildren(...targetChoices().map((t) => h("option", { value: t })));
    }

    function effectiveTarget(row) {
      const ed = st.edits.get(row.from);
      return ed && ed.target !== undefined ? ed.target : (row.target ?? "");
    }

    function effectiveRename(row) {
      const ed = st.edits.get(row.from);
      return ed && ed.rename !== undefined ? ed.rename : (row.rename ?? "");
    }

    function setEdit(from, patch) {
      const cur = st.edits.get(from) ?? {};
      st.edits.set(from, { ...cur, ...patch });
    }

    function rowsForSource() {
      const rows = st.plan?.rows ?? [];
      if (st.source === "ALL") return rows;
      return rows.filter((r) => r.source === st.source);
    }

    function subfolderCounts(srcRows) {
      const map = new Map();
      let loose = 0;
      for (const r of srcRows) {
        const sub = firstSubfolder(r.rel);
        if (!sub) loose += 1;
        else map.set(sub, (map.get(sub) ?? 0) + 1);
      }
      return {
        folders: [...map.entries()].sort((a, b) => b[1] - a[1]),
        loose,
      };
    }

    function rowsAfterSubfolder() {
      const srcRows = rowsForSource();
      if (st.source === "ALL" || st.subfolder === "ALL") return srcRows;
      if (st.subfolder === "__LOOSE__") return srcRows.filter((r) => !firstSubfolder(r.rel));
      return srcRows.filter((r) => firstSubfolder(r.rel) === st.subfolder);
    }

    function filteredRows() {
      const base = rowsAfterSubfolder().filter((r) => r.bucket === st.bucket);
      const q = st.query.trim().toLowerCase();
      if (!q) return base;
      return base.filter((r) => {
        const hay = [r.rel, r.from, effectiveTarget(r), r.reason, ...(r.labels ?? [])].join(" ").toLowerCase();
        return hay.includes(q);
      });
    }

    function pickInitialBucket() {
      const base = rowsAfterSubfolder();
      const counts = { certain: 0, model: 0, open: 0 };
      for (const r of base) counts[r.bucket] = (counts[r.bucket] ?? 0) + 1;
      if (counts[st.bucket] > 0) return;
      for (const [b] of BUCKETS) {
        if (counts[b] > 0) { st.bucket = b; return; }
      }
    }

    function applyPlan(plan) {
      st.plan = plan;
      const valid = new Set((plan?.rows ?? []).map((r) => r.from));
      for (const k of [...st.selected]) if (!valid.has(k)) st.selected.delete(k);
      for (const k of [...st.edits.keys()]) if (!valid.has(k)) st.edits.delete(k);
      syncDatalist();
      updateBadge();
      pickInitialBucket();
    }

    async function loadPlan(refresh = false) {
      if (isDemo?.()) {
        LoreShell.toast("示範模式無法讀取本機歸位計畫");
        return;
      }
      st.loading = true;
      if (st.open) render();
      try {
        const data = await api(refresh ? "POST" : "GET", refresh ? "/api/filing/refresh" : "/api/filing/plan");
        applyPlan(data);
      } catch (e) {
        if (st.open) LoreShell.toast(`讀取歸位計畫失敗：${e.message}`, { err: true });
      } finally {
        st.loading = false;
        if (st.open) render();
      }
    }

    async function updatePolicy(kind, path, enabled) {
      if (!path) return;
      st.busy = true;
      render();
      try {
        const res = await api("PUT", "/api/filing/policy", { kind, path, enabled });
        if (res.plan) applyPlan(res.plan);
        const label = { keep: "固定不動", bundle: "整包不拆", personal: "個人資料區" }[kind] ?? kind;
        LoreShell.toast(`${enabled ? "已加入" : "已移除"}${label}：${folderBasename(path)}`);
        onMoved?.();
      } catch (e) {
        LoreShell.toast(`更新策略失敗：${e.message}`, { err: true });
      } finally {
        st.busy = false;
        render();
      }
    }

    async function runMove() {
      const byFrom = new Map((st.plan?.rows ?? []).map((r) => [r.from, r]));
      const payload = [];
      for (const from of st.selected) {
        const row = byFrom.get(from);
        if (!row) continue;
        const target = effectiveTarget(row).trim();
        if (!target || target.includes("?")) {
          LoreShell.toast(`「${folderBasename(row.from)}」尚未指定完整目標路徑`, { err: true });
          return;
        }
        if (/\s/.test(target)) {
          LoreShell.toast(`目標資料夾名稱不可包含空白：「${target}」（請改用底線 _）`, { err: true });
          return;
        }
        const rename = effectiveRename(row).trim();
        const isDir = row.kind === "bundle" || row.kind === "folder" || row.kind === "project" || row.kind === "dataset";
        if (isDir && rename && /\s/.test(rename)) {
          LoreShell.toast(`資料夾改名不可包含空白：「${rename}」（請改用底線 _）`, { err: true });
          return;
        }
        payload.push({ from, target, rename: rename || null });
      }
      if (!payload.length) return;
      st.busy = true;
      render();
      try {
        const res = await api("POST", "/api/filing/move", { rows: payload });
        const movedN = res.moved?.length ?? 0;
        const skippedN = res.skipped?.length ?? 0;
        st.selected.clear();
        if (res.plan) applyPlan(res.plan);
        LoreShell.toast(
          skippedN ? `已搬移 ${movedN} 筆，略過 ${skippedN} 筆` : `已搬移 ${movedN} 筆`,
          movedN ? { action: { label: "復原", run: () => runUndo() }, ms: 6000 } : {}
        );
        onMoved?.();
      } catch (e) {
        LoreShell.toast(`搬移失敗：${e.message}`, { err: true });
      } finally {
        st.busy = false;
        render();
      }
    }

    async function runTrash(fromList, anchor) {
      const paths = [...fromList];
      if (!paths.length) return;
      const byFrom = new Map((st.plan?.rows ?? []).map((r) => [r.from, r]));
      const hasBundle = paths.some((f) => byFrom.get(f)?.kind === "bundle");
      if (hasBundle) {
        LoreShell.toast("整包保密（bundle）資料夾不可由此刪除，請先取消勾選", { err: true });
        return;
      }
      if (anchor && LoreShell.ask) {
        const msg = paths.length === 1
          ? `將「${folderBasename(paths[0])}」移到垃圾桶？`
          : `將勾選的 ${paths.length} 筆項目移到垃圾桶？`;
        const ok = await LoreShell.ask(anchor, [msg, "（移至 macOS 垃圾桶，隨時可按「復原上一批」救回）"], [
          { label: "取消", value: null },
          { label: "移到垃圾桶", value: true, primary: true },
        ]);
        if (!ok) return;
      }
      st.busy = true;
      render();
      try {
        const res = await api("POST", "/api/filing/trash", { rows: paths.map((from) => ({ from })) });
        const n = res.trashed?.length ?? 0;
        const sk = res.skipped?.length ?? 0;
        for (const p of paths) st.selected.delete(p);
        if (res.plan) applyPlan(res.plan);
        LoreShell.toast(
          sk ? `已移至垃圾桶 ${n} 筆，略過 ${sk} 筆` : `已移至垃圾桶 ${n} 筆`,
          n ? { action: { label: "復原", run: () => runUndo() }, ms: 6000 } : {}
        );
        onMoved?.();
      } catch (e) {
        LoreShell.toast(`刪除失敗：${e.message}`, { err: true });
      } finally {
        st.busy = false;
        render();
      }
    }

    async function runUndo(anchor) {
      if (anchor && LoreShell.ask) {
        const ok = await LoreShell.ask(anchor, ["復原上一批歸位搬移？"], [
          { label: "取消", value: null },
          { label: "復原", value: true, primary: true },
        ]);
        if (!ok) return;
      }
      st.busy = true;
      render();
      try {
        const res = await api("POST", "/api/filing/undo");
        if (res.plan) applyPlan(res.plan);
        LoreShell.toast(`已搬回 ${res.restored ?? 0} 筆${res.left?.length ? `，${res.left.length} 筆留在原地` : ""}`);
        onMoved?.();
      } catch (e) {
        LoreShell.toast(`復原失敗：${e.message}`, { err: true });
      } finally {
        st.busy = false;
        render();
      }
    }

    function openRowMenu(btn, row) {
      const isDir = row.kind === "folder" || row.kind === "bundle" || row.kind === "project" || row.kind === "dataset";
      const folderPath = isDir ? row.from : parentOf(row.from);
      const isSourceRoot = !isDir && folderPath === row.source;
      const folderLabel = folderBasename(folderPath);
      const items = isSourceRoot
        ? [{ head: `來源根目錄（${folderLabel}）` }, { label: "無法對整個來源根套用資料夾策略", disabled: true }]
        : [
            { head: `資料夾策略：${folderLabel}` },
            { icon: "lock", label: `固定不動（keep）`, run: () => updatePolicy("keep", folderPath, true) },
            { icon: "layers", label: `整包不拆（bundle）`, run: () => updatePolicy("bundle", folderPath, true) },
            { icon: "alert", label: `標為個人資料（不上雲）`, run: () => updatePolicy("personal", folderPath, true) },
          ];
      if (row.kind !== "bundle") {
        items.push("-", {
          icon: "trash",
          label: "移到垃圾桶",
          run: () => runTrash([row.from], btn),
        });
      }
      if (row.id) {
        items.push("-", {
          icon: "folder",
          label: "在 Finder 顯示",
          run: () => api("POST", `/api/reveal/${encodeURIComponent(row.id)}`).catch((e) => LoreShell.toast(e.message, { err: true })),
        });
      }
      LoreShell.menu(btn, items);
    }

    function renderPolicies() {
      const s = st.plan?.settings;
      if (!s) return null;
      const groups = [
        ["keep", "固定不動（keep）", "原地保留，永遠不出現在歸位清單"],
        ["bundle", "整包不拆（bundle）", "內部檔案鎖在一起，只允許整包搬移或改外層資料夾名"],
        ["personal", "個人資料區（personal）", "此區檔案自動標記「個人資料」，嚴禁雲端讀取內容"],
      ];
      const pathInput = h("input", { type: "text", class: "fp-input", placeholder: "輸入本機資料夾絕對路徑…" });
      const kindSel = h(
        "select",
        { class: "fp-select" },
        h("option", { value: "keep" }, "固定不動 (keep)"),
        h("option", { value: "bundle" }, "整包不拆 (bundle)"),
        h("option", { value: "personal" }, "個人資料區 (personal)")
      );
      const addForm = h(
        "form",
        {
          class: "fp-add",
          onsubmit: (e) => {
            e.preventDefault();
            const p = pathInput.value.trim();
            if (!p) return;
            updatePolicy(kindSel.value, p, true);
            pathInput.value = "";
          },
        },
        kindSel,
        pathInput,
        h("button", { type: "submit", class: "btn", disabled: st.busy }, icon("plus"), "加入策略")
      );

      return h(
        "div",
        { class: "fp-policies" },
        h("div", { class: "fp-pol-grid" }, ...groups.map(([key, title, desc]) => {
          const list = s[key] ?? [];
          return h(
            "div",
            { class: "fp-pol-card" },
            h("div", { class: "fp-pol-head" }, h("b", {}, title), h("span", {}, desc)),
            list.length
              ? h(
                  "div",
                  { class: "fp-pol-chips" },
                  ...list.map((p) =>
                    h(
                      "span",
                      { class: "chip fp-pol-chip", title: p },
                      h("span", {}, folderBasename(p)),
                      h(
                        "button",
                        { type: "button", class: "fp-x", "aria-label": `移除 ${p}`, onclick: () => updatePolicy(key, p, false) },
                        icon("x")
                      )
                    )
                  )
                )
              : h("div", { class: "fp-pol-empty" }, "尚無設定")
          );
        })),
        addForm
      );
    }

    function render() {
      const plan = st.plan;
      const allRows = plan?.rows ?? [];
      const srcRows = rowsForSource();

      // Header
      const head = h(
        "header",
        { class: "fp-head" },
        h(
          "div",
          { class: "fp-title" },
          h("h2", {}, "檔案歸位"),
          h("span", { class: "fp-meta" }, plan ? `目標：${plan.root} · 上次排程：${formatStamp(plan.last_auto)}` : "載入中…")
        ),
        h("div", { class: "fp-spacer" }),
        h(
          "button",
          {
            type: "button",
            class: "chip fp-hbtn" + (st.showPolicies ? " on" : ""),
            onclick: () => { st.showPolicies = !st.showPolicies; render(); },
          },
          icon("lock"),
          "資料夾策略"
        ),
        h(
          "button",
          {
            type: "button",
            class: "chip fp-hbtn",
            disabled: st.loading || st.busy,
            onclick: () => loadPlan(true),
          },
          icon("refresh"),
          "重整計畫"
        ),
        h("button", { type: "button", class: "ico", "aria-label": "關閉 Esc", onclick: () => close() }, icon("x"))
      );

      // Source tabs
      const sources = plan?.sources ?? [];
      const srcTabs = h(
        "div",
        { class: "fp-sources" },
        h(
          "button",
          {
            type: "button",
            class: "chip" + (st.source === "ALL" ? " on" : ""),
            onclick: () => { st.source = "ALL"; st.subfolder = "ALL"; st.page = 1; pickInitialBucket(); render(); },
          },
          "全部來源",
          h("span", { class: "f-n" }, String(allRows.length))
        ),
        ...sources.map((s) =>
          h(
            "button",
            {
              type: "button",
              class: "chip" + (st.source === s.path ? " on" : ""),
              title: s.path,
              onclick: () => { st.source = s.path; st.subfolder = "ALL"; st.page = 1; pickInitialBucket(); render(); },
            },
            s.label,
            h("span", { class: "f-n" }, String(s.total))
          )
        )
      );

      // Subfolder quick filter when inside a single source with multiple folders (e.g. legacy backup in Documents)
      let subBar = null;
      if (st.source !== "ALL") {
        const { folders, loose } = subfolderCounts(srcRows);
        const showSubs = folders.length >= 2 || (folders.length === 1 && loose > 0);
        if (!showSubs) {
          st.subfolder = "ALL";
        } else if (st.subfolder !== "ALL") {
          const stillValid = st.subfolder === "__LOOSE__" ? loose > 0 : folders.some(([name]) => name === st.subfolder);
          if (!stillValid) st.subfolder = "ALL";
        }
        if (showSubs) {
          subBar = h(
            "div",
            { class: "fp-subs" },
            h(
              "button",
              {
                type: "button",
                class: "chip fp-sub" + (st.subfolder === "ALL" ? " on" : ""),
                onclick: () => { st.subfolder = "ALL"; st.page = 1; pickInitialBucket(); render(); },
              },
              "全部子項"
            ),
            loose > 0
              ? h(
                  "button",
                  {
                    type: "button",
                    class: "chip fp-sub" + (st.subfolder === "__LOOSE__" ? " on" : ""),
                    onclick: () => { st.subfolder = "__LOOSE__"; st.page = 1; pickInitialBucket(); render(); },
                  },
                  "頂層散檔",
                  h("span", { class: "f-n" }, String(loose))
                )
              : null,
            ...folders.slice(0, 10).map(([name, cnt]) =>
              h(
                "button",
                {
                  type: "button",
                  class: "chip fp-sub" + (st.subfolder === name ? " on" : ""),
                  onclick: () => { st.subfolder = name; st.page = 1; pickInitialBucket(); render(); },
                },
                icon("folder"),
                name,
                h("span", { class: "f-n" }, String(cnt))
              )
            )
          );
        }
      }

      topSlot.replaceChildren(...[head, st.showPolicies ? renderPolicies() : null, srcTabs, subBar].filter(Boolean));
      if (qInput.value !== st.query) qInput.value = st.query;
      renderBody();
    }

    function renderBody() {
      const plan = st.plan;
      const allRows = plan?.rows ?? [];
      const subRows = rowsAfterSubfolder();
      const bucketCounts = { certain: 0, model: 0, open: 0 };
      for (const r of subRows) bucketCounts[r.bucket] = (bucketCounts[r.bucket] ?? 0) + 1;

      const list = filteredRows();
      const pages = Math.max(1, Math.ceil(list.length / PAGE_SIZE));
      if (st.page > pages) st.page = pages;
      const pageRows = list.slice((st.page - 1) * PAGE_SIZE, st.page * PAGE_SIZE);

      const byFrom = new Map(allRows.map((r) => [r.from, r]));
      let selFiles = 0;
      for (const f of st.selected) selFiles += byFrom.get(f)?.files ?? 0;

      bucketsEl.replaceChildren(
        ...BUCKETS.map(([id, label]) =>
          h(
            "button",
            {
              type: "button",
              role: "tab",
              "aria-selected": String(st.bucket === id),
              class: "fp-tab" + (st.bucket === id ? " on" : ""),
              onclick: () => { st.bucket = id; st.page = 1; renderBody(); },
            },
            label,
            h("span", { class: "f-n" }, String(bucketCounts[id] ?? 0))
          )
        )
      );

      if (pages > 1) {
        pagerEl.hidden = false;
        pagerEl.replaceChildren(
          h("button", { type: "button", class: "chip", disabled: st.page <= 1, onclick: () => { st.page -= 1; renderBody(); } }, "上一頁"),
          h("span", { class: "f-n" }, `${st.page} / ${pages}`),
          h("button", { type: "button", class: "chip", disabled: st.page >= pages, onclick: () => { st.page += 1; renderBody(); } }, "下一頁")
        );
      } else {
        pagerEl.hidden = true;
        pagerEl.replaceChildren();
      }

      // Rows
      let body;
      if (st.loading && !plan) {
        body = h("div", { class: "fp-empty" }, "正在載入歸位計畫…");
      } else if (!pageRows.length) {
        body = h("div", { class: "fp-empty" }, allRows.length ? "這個分類底下目前沒有待處理項目。" : "所有來源資料夾都已整理完畢！");
      } else {
        body = h(
          "div",
          { class: "fp-list" },
          ...pageRows.map((row) => {
            const checked = st.selected.has(row.from);
            const curTarget = effectiveTarget(row);
            const curRename = effectiveRename(row);
            const isBundleOrDir = row.kind === "bundle" || row.kind === "folder" || row.kind === "project" || row.kind === "dataset";
            const targetInp = h("input", {
              type: "text",
              class: "fp-target" + (!curTarget || curTarget.includes("?") || /\s/.test(curTarget) ? " warn" : ""),
              list: "filingTargets",
              placeholder: "目標路徑（例：Research/Trauma_CXR/Papers，不可有空白）",
              value: curTarget,
              oninput: (e) => {
                setEdit(row.from, { target: e.target.value });
                e.target.classList.toggle("warn", !e.target.value.trim() || e.target.value.includes("?") || /\s/.test(e.target.value));
              },
            });
            const renameInp = isBundleOrDir
              ? h("input", {
                  type: "text",
                  class: "fp-rename",
                  placeholder: row.kind === "bundle" ? "外層資料夾改名（不可有空白，請用 _）" : "改名（不可有空白，請用 _）",
                  value: curRename,
                  oninput: (e) => setEdit(row.from, { rename: e.target.value }),
                })
              : null;
            const chk = h("input", {
              type: "checkbox",
              onchange: (e) => {
                if (e.target.checked) st.selected.add(row.from);
                else st.selected.delete(row.from);
                renderBody();
              },
            });
            chk.checked = checked;
            const menuBtn = h("button", {
              type: "button",
              class: "ico fp-more",
              "aria-label": "更多策略",
              onclick: (e) => openRowMenu(e.currentTarget, row),
            }, icon("menu"));

            return h(
              "div",
              { class: "fp-row" + (checked ? " sel" : "") + (row.personal ? " pers" : "") },
              h("label", { class: "fp-chk" }, chk),
              h(
                "div",
                { class: "fp-src" },
                h(
                  "div",
                  { class: "fp-src-top" },
                  h("span", { class: "kind" }, KIND_TAG[row.kind] ?? row.kind),
                  row.personal ? h("span", { class: "fp-pill-pers" }, icon("lock"), "個人資料") : null,
                  row.files > 1 ? h("span", { class: "f-n" }, `${row.files} 檔`) : null,
                  h("span", { class: "fp-path", title: row.from }, row.rel || folderBasename(row.from))
                ),
                h(
                  "div",
                  { class: "fp-src-sub" },
                  row.reason ? h("span", { class: "fp-why" }, row.reason) : null,
                  ...(row.labels ?? []).slice(0, 5).map((lb) => h("span", { class: "lab" }, lb))
                )
              ),
              h("span", { class: "fp-arrow", "aria-hidden": "true" }, icon("arrow")),
              h("div", { class: "fp-dst" }, targetInp, renameInp),
              menuBtn
            );
          })
        );
      }

      // Footer
      const allPageSelected = pageRows.length > 0 && pageRows.every((r) => st.selected.has(r.from));
      const allChk = h("input", {
        type: "checkbox",
        disabled: !pageRows.length,
        onchange: (e) => {
          for (const r of pageRows) {
            if (e.target.checked) st.selected.add(r.from);
            else st.selected.delete(r.from);
          }
          renderBody();
        },
      });
      allChk.checked = allPageSelected;

      const foot = h(
        "footer",
        { class: "fp-foot" },
        h("label", { class: "fp-all" }, allChk, "全選本頁"),
        h("span", { class: "fp-sel-info" }, st.selected.size ? `已勾選 ${st.selected.size} 列（${selFiles} 個檔案）` : "僅搬移你勾選的項目，每次搬移皆可整批復原"),
        h("div", { class: "fp-spacer" }),
        h(
          "button",
          {
            type: "button",
            class: "btn fp-undo",
            disabled: st.busy || !plan?.can_undo,
            onclick: (e) => runUndo(e.currentTarget),
          },
          icon("undo"),
          "復原上一批"
        ),
        h(
          "button",
          {
            type: "button",
            class: "btn danger fp-trash",
            disabled: st.busy || st.selected.size === 0,
            onclick: (e) => runTrash(st.selected, e.currentTarget),
          },
          icon("trash"),
          `移到垃圾桶 (${st.selected.size})`
        ),
        h(
          "button",
          {
            type: "button",
            class: "btn primary fp-go",
            disabled: st.busy || st.selected.size === 0,
            onclick: () => runMove(),
          },
          icon("check"),
          `搬移已勾選 (${st.selected.size})`
        )
      );

      bodySlot.replaceChildren(body);
      footSlot.replaceChildren(foot);
    }

    function open() {
      if (st.open) return;
      st.open = true;
      panelEl.hidden = false;
      trigBtn.setAttribute("aria-expanded", "true");
      onOpenChange?.(true);
      render();
      loadPlan(false);
    }

    function close() {
      if (!st.open) return;
      st.open = false;
      panelEl.hidden = true;
      trigBtn.setAttribute("aria-expanded", "false");
      onOpenChange?.(false);
    }

    function toggle() {
      if (st.open) close();
      else open();
    }

    // Quiet initial badge load
    if (!isDemo?.()) {
      api("GET", "/api/filing/plan").then((d) => applyPlan(d)).catch(() => {});
    }

    return { open, close, toggle, isOpen: () => st.open, refresh: () => loadPlan(true) };
  }

  window.LoreFiling = { mount };
})();
