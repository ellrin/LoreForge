// L-Shelf filing confirmation panel: lets the author review planned moves (grouped by source,
// readiness bucket, or destination folder), pick research topics cleanly without raw "?" paths,
// edit destinations or outer bundle folder names, mark folder policies (keep / bundle / personal /
// off-hours auto_move), batch-move or trash items, and undo the last batch.
//
// Uses /api/filing/{plan,refresh,move,trash,undo,policy}, LoreShell (menu / ask / toast), and icons.js.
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
    ["inbox", "自動收件匣"],
    ["certain", "規則確定"],
    ["model", "模型建議"],
    ["folders", "資料夾待審"],
    ["need", "需指定去向"],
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

  function needTopicLeaf(row) {
    if (row.need_topic_leaf) return row.need_topic_leaf;
    const m = (row.target || "").match(/^Research\/\?\/(.+)$/);
    return m ? m[1] : null;
  }

  function uiBucket(row) {
    if (row.bucket === "certain") return "certain";
    if (row.bucket === "model") return "model";
    return row.target && !row.target.includes("?") ? "folders" : "need";
  }

  function isValidTarget(t) {
    const s = (t || "").trim();
    return Boolean(s && !s.includes("?") && !/\s/.test(s));
  }

  function formatStamp(s) {
    if (!s) return "尚未執行離峰排程";
    const d = new Date(s);
    if (Number.isNaN(d.getTime())) return s;
    const pad = (n) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }

  function parseTagInput(raw) {
    const out = [];
    const seen = new Set();
    for (const part of String(raw || "").split(/[,，、;；]/)) {
      const t = part.trim();
      if (!t) continue;
      const k = t.toLowerCase();
      if (seen.has(k)) continue;
      seen.add(k);
      out.push(t);
    }
    return out;
  }

  async function openTagForm({ path, paths, name, onApplied } = {}) {
    const list = (paths?.length ? paths : path ? [path] : []).filter(Boolean);
    if (!list.length) {
      LoreShell.toast("找不到檔案路徑", { err: true });
      return;
    }
    await LoreShell.form({
      title: "套用 Finder 標籤",
      build: (body) => {
        const targetEl = list.length > 1
          ? h("label", { class: "field" }, "目標路徑", h("select", { class: "set-input", id: "ft-path" },
              ...list.map((p) => h("option", { value: p }, p))))
          : h("div", { class: "fp-tag-target", title: list[0] }, icon("tag"), h("span", {}, name || folderBasename(list[0])));

        const inp = h("input", {
          type: "text",
          class: "set-input",
          id: "ft-tags",
          placeholder: "輸入標籤，多個以逗號分隔",
          autocomplete: "off",
        });
        const picksWrap = h("div", { class: "fp-tag-picks", hidden: true });
        body.append(targetEl, h("label", { class: "field" }, "標籤", inp), picksWrap);

        const syncPicks = () => {
          const cur = new Set(parseTagInput(inp.value).map((x) => x.toLowerCase()));
          picksWrap.querySelectorAll("button.chip").forEach((b) => {
            b.classList.toggle("on", cur.has(b.dataset.tag.toLowerCase()));
          });
        };
        inp.addEventListener("input", syncPicks);

        api("GET", "/api/filing/tags").then((inv) => {
          if (!body.isConnected) return;
          const seen = new Set();
          const suggestions = [];
          for (const t of [...(inv?.finder_tags ?? []), ...(inv?.topics ?? [])]) {
            const k = String(t || "").trim().toLowerCase();
            if (!k || seen.has(k)) continue;
            seen.add(k);
            suggestions.push(String(t).trim());
          }
          if (!suggestions.length) return;
          picksWrap.hidden = false;
          picksWrap.replaceChildren(
            h("span", { class: "set-label" }, "現有標籤"),
            h("div", { class: "fp-tag-chips" }, ...suggestions.slice(0, 18).map((t) =>
              h("button", {
                type: "button",
                class: "chip",
                "data-tag": t,
                onclick: () => {
                  const cur = parseTagInput(inp.value);
                  const idx = cur.findIndex((x) => x.toLowerCase() === t.toLowerCase());
                  if (idx >= 0) cur.splice(idx, 1);
                  else cur.push(t);
                  inp.value = cur.join(", ");
                  syncPicks();
                  inp.focus();
                },
              }, t)
            ))
          );
          syncPicks();
        }).catch(() => {});
      },
      actions: [
        { label: "取消" },
        {
          label: "套用",
          primary: true,
          run: async (dlg, body) => {
            const targetPath = body.querySelector("#ft-path")?.value || list[0];
            const tags = parseTagInput(body.querySelector("#ft-tags")?.value);
            if (!tags.length) {
              LoreShell.toast("請輸入至少一個標籤", { err: true });
              body.querySelector("#ft-tags")?.focus();
              return false;
            }
            try {
              const res = await api("POST", "/api/filing/tag", { path: targetPath, tags });
              LoreShell.toast(`已套用標籤：${(res.tags || tags).join("、")}`);
              await onApplied?.(res.tags || tags);
              return true;
            } catch (e) {
              LoreShell.toast(e.message, { err: true });
              return false;
            }
          },
        },
      ],
    });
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
      groupByTarget: false,
      expandedGroups: new Set(),
      query: "",
      page: 1,
      showPolicies: false,
      selected: new Set(),      // row.from
      edits: new Map(),         // row.from -> { target, rename }
      inbox: null,              // { count, items, watcher, granite }
      inboxSelected: new Set(), // proposal.from
      inboxEdits: new Map(),    // proposal.from -> { target, rename }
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
    const viewListBtn = h(
      "button",
      {
        type: "button",
        class: "fp-vbtn on",
        "aria-pressed": "true",
        onclick: () => { if (!st.groupByTarget) return; st.groupByTarget = false; renderBody(); },
      },
      icon("listUl"),
      "清單"
    );
    const viewGroupBtn = h(
      "button",
      {
        type: "button",
        class: "fp-vbtn",
        "aria-pressed": "false",
        onclick: () => { if (st.groupByTarget) return; st.groupByTarget = true; renderBody(); },
      },
      icon("layers"),
      "依去向分組"
    );
    const viewToggleEl = h("div", { class: "fp-view", role: "group", "aria-label": "顯示方式" }, viewListBtn, viewGroupBtn);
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
    const barEl = h("div", { class: "fp-bar" }, bucketsEl, viewToggleEl, qInput, pagerEl);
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
      const n = (st.plan?.rows?.length ?? 0) + (st.inbox?.count ?? 0);
      badgeEl.textContent = String(n);
      badgeEl.hidden = n === 0;
      trigBtn.classList.toggle("has-items", n > 0);
    }

    async function loadInbox() {
      if (isDemo?.()) return;
      try {
        const d = await api("GET", "/api/inbox");
        st.inbox = d;
        const valid = new Set((d.items ?? []).map((x) => x.from));
        for (const k of [...st.inboxSelected]) if (!valid.has(k)) st.inboxSelected.delete(k);
        for (const k of [...st.inboxEdits.keys()]) if (!valid.has(k)) st.inboxEdits.delete(k);
        for (const item of d.items ?? []) {
          if (item.status === "pending" && item.suggested_target && !st.inboxSelected.has(item.from)) {
            st.inboxSelected.add(item.from);
          }
        }
        updateBadge();
        if (st.open && st.bucket === "inbox") renderBody();
      } catch {
        // Ignore if server not ready yet.
      }
    }

    async function toggleWatcher() {
      const cur = st.inbox?.watcher?.config;
      if (!cur) return;
      st.busy = true;
      renderBody();
      try {
        await api("PUT", "/api/watcher/config", { ...cur, enabled: !cur.enabled });
        await loadInbox();
        LoreShell.toast(!cur.enabled ? "已開啟背景監聽" : "已暫停背景監聽");
      } catch (e) {
        LoreShell.toast(`切換背景監聽失敗：${e.message}`, { err: true });
      } finally {
        st.busy = false;
        renderBody();
      }
    }

    async function scanInboxNow() {
      st.busy = true;
      renderBody();
      try {
        const res = await api("POST", "/api/inbox/scan", { limit: 20 });
        await loadInbox();
        LoreShell.toast(res.added > 0 ? `已解析 ${res.added} 筆新檔案提案` : "目前沒有新的未處理檔案");
      } catch (e) {
        LoreShell.toast(`掃描失敗：${e.message}`, { err: true });
      } finally {
        st.busy = false;
        renderBody();
      }
    }

    async function dismissInbox(paths) {
      if (!paths.length) return;
      st.busy = true;
      renderBody();
      try {
        await api("POST", "/api/inbox/dismiss", { paths });
        await loadInbox();
        LoreShell.toast(`已略過 ${paths.length} 筆提案`);
      } catch (e) {
        LoreShell.toast(`略過失敗：${e.message}`, { err: true });
      } finally {
        st.busy = false;
        renderBody();
      }
    }

    async function applyInboxSelected() {
      const items = (st.inbox?.items ?? [])
        .filter((it) => st.inboxSelected.has(it.from))
        .map((it) => {
          const ed = st.inboxEdits.get(it.from) ?? {};
          return {
            from: it.from,
            target: (ed.target ?? it.suggested_target ?? "").trim(),
            rename: (ed.rename ?? it.suggested_name ?? "").trim() || null,
            tags: it.suggested_tags ?? [],
            sensitive: Boolean(it.sensitive),
          };
        })
        .filter((x) => isValidTarget(x.target));
      if (!items.length) {
        LoreShell.toast("請先勾選並確認有效的目標去向", { err: true });
        return;
      }
      st.busy = true;
      renderBody();
      try {
        const res = await api("POST", "/api/inbox/apply", { items });
        const moved = res.moved?.length ?? 0;
        LoreShell.toast(`已改名並歸檔 ${moved} 筆檔案（可隨時復原）`);
        await Promise.all([loadInbox(), loadPlan(false)]);
        onMoved?.();
      } catch (e) {
        LoreShell.toast(`套用提案失敗：${e.message}`, { err: true });
      } finally {
        st.busy = false;
        renderBody();
      }
    }

    function targetChoices() {
      const set = new Set(st.plan?.targets ?? []);
      for (const c of st.plan?.courses ?? []) {
        if (c && !c.includes("?")) set.add(c);
      }
      const topics = st.plan?.topics ?? [];
      for (const t of topics) {
        const clean = t.trim().replace(/\s+/g, "_");
        if (!clean || clean === "?") continue;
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
      if (ed && ed.target !== undefined) return ed.target;
      const raw = row.target ?? "";
      return raw.includes("?") ? "" : raw;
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
      const base = rowsAfterSubfolder().filter((r) => uiBucket(r) === st.bucket);
      const q = st.query.trim().toLowerCase();
      if (!q) return base;
      return base.filter((r) => {
        const hay = [r.rel, r.from, effectiveTarget(r), needTopicLeaf(r) ?? "", r.reason, ...(r.labels ?? [])].join(" ").toLowerCase();
        return hay.includes(q);
      });
    }

    function pickInitialBucket() {
      const base = rowsAfterSubfolder();
      const counts = { inbox: st.inbox?.count ?? 0, certain: 0, model: 0, folders: 0, need: 0 };
      for (const r of base) {
        const b = uiBucket(r);
        counts[b] = (counts[b] ?? 0) + 1;
      }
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

    async function updateAutoMove(enabled) {
      st.busy = true;
      render();
      try {
        const res = await api("PUT", "/api/filing/policy", { kind: "auto_move", path: "", enabled });
        if (res.plan) applyPlan(res.plan);
        LoreShell.toast(enabled ? "已開啟離峰自動歸位（僅高信心安全項目）" : "已關閉離峰自動歸位（全部待人工確認）");
      } catch (e) {
        LoreShell.toast(`更新離峰自動歸位失敗：${e.message}`, { err: true });
      } finally {
        st.busy = false;
        render();
      }
    }

    async function runMoveRows(rows, anchor, confirmMsg) {
      const payload = [];
      for (const row of rows) {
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
        payload.push({ from: row.from, target, rename: rename || null });
      }
      if (!payload.length) return;
      if (anchor && confirmMsg && LoreShell.ask) {
        const ok = await LoreShell.ask(anchor, [confirmMsg, "（僅原地改名搬移，隨時可一鍵「復原上一批」）"], [
          { label: "取消", value: null },
          { label: "確定搬移", value: true, primary: true },
        ]);
        if (!ok) return;
      }
      st.busy = true;
      render();
      try {
        const res = await api("POST", "/api/filing/move", { rows: payload });
        const movedN = res.moved?.length ?? 0;
        const skippedN = res.skipped?.length ?? 0;
        for (const item of payload) st.selected.delete(item.from);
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

    async function runMove() {
      const byFrom = new Map((st.plan?.rows ?? []).map((r) => [r.from, r]));
      const rows = [];
      for (const from of st.selected) {
        const row = byFrom.get(from);
        if (row) rows.push(row);
      }
      return runMoveRows(rows);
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
            { icon: "lock", label: "固定不動（keep）", run: () => updatePolicy("keep", folderPath, true) },
            { icon: "layers", label: "整包不拆（bundle）", run: () => updatePolicy("bundle", folderPath, true) },
            { icon: "alert", label: "標為個人資料（不上雲）", run: () => updatePolicy("personal", folderPath, true) },
          ];
      items.push("-", {
        icon: "tag",
        label: "套用 Finder 標籤…",
        run: () => openTagForm({
          path: row.from,
          name: folderBasename(row.from),
          onApplied: () => { loadPlan(false); onMoved?.(); },
        }),
      });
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
      const autoChk = h("input", {
        type: "checkbox",
        disabled: st.busy,
        onchange: (e) => updateAutoMove(e.target.checked),
      });
      autoChk.checked = Boolean(s.auto_move);
      const autoRow = h(
        "label",
        { class: "fp-pol-auto" },
        autoChk,
        h(
          "span",
          { class: "fp-pol-auto-txt" },
          h("b", {}, "離峰排程自動歸位高信心項目"),
          h("span", {}, "僅自動搬移「規則確定」與「既有主題的模型建議」；個人資料、重複檔、新主題、保密盒與未定項目仍留待確認，每次皆可一鍵復原。")
        )
      );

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
        autoRow,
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

    function renderRow(row, onRowEdited) {
      const checked = st.selected.has(row.from);
      const curTarget = effectiveTarget(row);
      const curRename = effectiveRename(row);
      const leaf = needTopicLeaf(row);
      const isBundleOrDir = row.kind === "bundle" || row.kind === "folder" || row.kind === "project" || row.kind === "dataset";
      const targetPlaceholder = leaf
        ? `待選研究主題（將放入 Research/<主題>/${leaf}）`
        : "目標路徑（例：Research/Medical_Imaging/Papers，不可有空白）";
      const targetInp = h("input", {
        type: "text",
        class: "fp-target" + (!isValidTarget(curTarget) ? " warn" : ""),
        list: "filingTargets",
        placeholder: targetPlaceholder,
        value: curTarget,
        oninput: (e) => {
          setEdit(row.from, { target: e.target.value });
          e.target.classList.toggle("warn", !isValidTarget(e.target.value));
          onRowEdited?.();
        },
      });

      let topicSel = null;
      const topics = (st.plan?.topics ?? []).filter((t) => t && t !== "?");
      const courses = (st.plan?.courses ?? []).filter((c) => c && !c.includes("?"));
      if (leaf && topics.length) {
        const suffix = `/${leaf}`;
        const curTopic = curTarget.startsWith("Research/") && curTarget.endsWith(suffix)
          ? curTarget.slice("Research/".length, curTarget.length - suffix.length)
          : "";
        topicSel = h(
          "select",
          {
            class: "fp-topic-pick" + (!curTopic ? " empty" : ""),
            "aria-label": `選擇研究主題（放入 Research/<主題>/${leaf}）`,
            onchange: (e) => {
              const topic = e.target.value;
              if (!topic) return;
              const next = `Research/${topic}/${leaf}`;
              setEdit(row.from, { target: next });
              targetInp.value = next;
              targetInp.classList.remove("warn");
              e.target.classList.remove("empty");
              onRowEdited?.();
            },
          },
          h("option", { value: "" }, `快速選主題（放入 …/${leaf}）`),
          ...topics.map((t) => h("option", { value: t }, t))
        );
        if (curTopic && topics.includes(curTopic)) topicSel.value = curTopic;
      } else if (!leaf && courses.length && (row.target === "Courses" || curTarget === "Courses" || curTarget.startsWith("Courses/"))) {
        const curCourse = courses.includes(curTarget) ? curTarget : "";
        topicSel = h(
          "select",
          {
            class: "fp-topic-pick" + (!curCourse ? " empty" : ""),
            "aria-label": "快速選擇課程資料夾",
            onchange: (e) => {
              const next = e.target.value;
              if (!next) return;
              setEdit(row.from, { target: next });
              targetInp.value = next;
              targetInp.classList.remove("warn");
              e.target.classList.remove("empty");
              onRowEdited?.();
            },
          },
          h("option", { value: "" }, "快速選課程（或保留 Courses）"),
          ...courses.map((c) => h("option", { value: c }, c))
        );
        if (curCourse) topicSel.value = curCourse;
      }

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
        h("div", { class: "fp-dst" }, topicSel, targetInp, renameInp),
        menuBtn
      );
    }

    function renderFoot(list, pageRows) {
      const plan = st.plan;
      const allRows = plan?.rows ?? [];
      const byFrom = new Map(allRows.map((r) => [r.from, r]));
      let selFiles = 0;
      for (const f of st.selected) selFiles += byFrom.get(f)?.files ?? 0;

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

      const readyInList = list.filter((r) => isValidTarget(effectiveTarget(r)));
      const selectableAll = st.bucket === "need" && readyInList.length > 0 ? readyInList : list;
      const allListSelected = selectableAll.length > 0 && selectableAll.every((r) => st.selected.has(r.from));
      const showSelectAllBtn = list.length > 0 && (st.groupByTarget || list.length > pageRows.length || (st.bucket === "need" && readyInList.length > 0));
      const selectAllLabel = allListSelected
        ? "取消全選此分頁"
        : (st.bucket === "need" && readyInList.length > 0 && readyInList.length < list.length
            ? `全選已填去向 (${readyInList.length})`
            : `全選此分頁全部 (${selectableAll.length})`);

      const selectAllBtn = showSelectAllBtn
        ? h(
            "button",
            {
              type: "button",
              class: "chip fp-sel-all" + (allListSelected ? " on" : ""),
              onclick: () => {
                for (const r of selectableAll) {
                  if (allListSelected) st.selected.delete(r.from);
                  else st.selected.add(r.from);
                }
                renderBody();
              },
            },
            selectAllLabel
          )
        : null;

      const clearSelBtn = st.selected.size > 0
        ? h(
            "button",
            {
              type: "button",
              class: "chip fp-sel-clear",
              onclick: () => { st.selected.clear(); renderBody(); },
            },
            "清除勾選"
          )
        : null;

      const foot = h(
        "footer",
        { class: "fp-foot" },
        !st.groupByTarget ? h("label", { class: "fp-all" }, allChk, "全選本頁") : null,
        selectAllBtn,
        clearSelBtn,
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

      footSlot.replaceChildren(foot);
    }

    function render() {
      const plan = st.plan;
      const allRows = plan?.rows ?? [];
      const srcRows = rowsForSource();

      // Header
      const autoStatus = plan ? ` · 離峰自動歸位：${plan.settings?.auto_move ? "開" : "關"}` : "";
      const head = h(
        "header",
        { class: "fp-head" },
        h(
          "div",
          { class: "fp-title" },
          h("h2", {}, "檔案歸位"),
          h("span", { class: "fp-meta" }, plan ? `目標：${plan.root} · 上次排程：${formatStamp(plan.last_auto)}${autoStatus}` : "載入中…")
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

      // Subfolder quick filter when inside a single source with multiple folders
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

    function renderGroupedBody(list, onRowEdited) {
      const groups = new Map();
      for (const r of list) {
        const t = effectiveTarget(r).trim();
        const leaf = needTopicLeaf(r);
        const valid = isValidTarget(t);
        const key = valid ? t : (leaf ? `__TOPIC__:${leaf}` : "__UNPLACED__");
        if (!groups.has(key)) {
          groups.set(key, {
            key,
            validTarget: valid ? t : null,
            title: valid ? t : (leaf ? `待選研究主題（將放入 Research/<主題>/${leaf}）` : "尚未指定去向"),
            rows: [],
            files: 0,
            hasPersonal: false,
          });
        }
        const g = groups.get(key);
        g.rows.push(r);
        g.files += r.files ?? 1;
        if (r.personal) g.hasPersonal = true;
      }

      const sorted = [...groups.values()].sort((a, b) => {
        if (Boolean(a.validTarget) !== Boolean(b.validTarget)) return a.validTarget ? -1 : 1;
        if (b.rows.length !== a.rows.length) return b.rows.length - a.rows.length;
        return a.title.localeCompare(b.title);
      });

      return h(
        "div",
        { class: "fp-list fp-groups" },
        ...sorted.map((g) => {
          const expanded = st.expandedGroups.has(g.key);
          const allSel = g.rows.length > 0 && g.rows.every((r) => st.selected.has(r.from));
          const selInGrp = g.rows.filter((r) => st.selected.has(r.from)).length;
          const preview = g.rows.slice(0, 3).map((r) => folderBasename(r.from)).join("、")
            + (g.rows.length > 3 ? ` 等 ${g.rows.length} 筆` : "");

          const selBtn = h(
            "button",
            {
              type: "button",
              class: "chip fp-grp-btn" + (allSel ? " on" : ""),
              onclick: (e) => {
                e.stopPropagation();
                for (const r of g.rows) {
                  if (allSel) st.selected.delete(r.from);
                  else st.selected.add(r.from);
                }
                renderBody();
              },
            },
            allSel ? "取消這組" : (selInGrp ? `全選這組 (${selInGrp}/${g.rows.length})` : "全選這組")
          );

          const moveGrpBtn = g.validTarget
            ? h(
                "button",
                {
                  type: "button",
                  class: "chip fp-grp-go",
                  disabled: st.busy,
                  onclick: (e) => {
                    e.stopPropagation();
                    const msg = `將這組 ${g.rows.length} 列（${g.files} 個檔案）全部搬移至「${g.validTarget}」？`;
                    runMoveRows(g.rows, e.currentTarget, msg);
                  },
                },
                icon("check"),
                "整組搬移"
              )
            : null;

          const header = h(
            "div",
            {
              class: "fp-grp-head",
              role: "button",
              tabindex: "0",
              "aria-expanded": String(expanded),
              onclick: () => {
                if (expanded) st.expandedGroups.delete(g.key);
                else st.expandedGroups.add(g.key);
                renderBody();
              },
              onkeydown: (e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  if (expanded) st.expandedGroups.delete(g.key);
                  else st.expandedGroups.add(g.key);
                  renderBody();
                }
              },
            },
            h("span", { class: "fp-grp-chev" }, icon(expanded ? "chevron" : "next")),
            h(
              "div",
              { class: "fp-grp-main" },
              h(
                "div",
                { class: "fp-grp-top" },
                h("span", { class: "fp-grp-path" + (g.validTarget ? "" : " warn") }, g.title),
                h("span", { class: "f-n" }, `${g.rows.length} 列 · ${g.files} 檔`),
                g.hasPersonal ? h("span", { class: "fp-pill-pers" }, icon("lock"), "含個人資料") : null
              ),
              !expanded ? h("div", { class: "fp-grp-prev" }, preview) : null
            ),
            h("div", { class: "fp-grp-acts" }, selBtn, moveGrpBtn)
          );

          return h(
            "div",
            { class: "fp-group" + (expanded ? " open" : "") },
            header,
            expanded ? h("div", { class: "fp-grp-body" }, ...g.rows.map((r) => renderRow(r, onRowEdited))) : null
          );
        })
      );
    }

    function renderInboxView() {
      const data = st.inbox;
      const cfg = data?.watcher?.config;
      const rt = data?.watcher?.runtime;
      const g = data?.granite;
      const allItems = data?.items ?? [];
      const q = st.query.trim().toLowerCase();
      const list = !q
        ? allItems
        : allItems.filter((it) => {
            const hay = [it.name, it.suggested_name, it.suggested_target, it.summary, ...(it.suggested_tags ?? [])]
              .join(" ")
              .toLowerCase();
            return hay.includes(q);
          });

      const modelChips = g
        ? [
            ["Docling 500M", g.docling_500m && g.docling_venv],
            ["Vision 5.0 4B", g.vision_4b_q8 || g.vision_4b_q4],
            ["Embed 748M", g.embed_vision && g.embed_venv],
          ].map(([lbl, ok]) => h("span", { class: "fp-in-pill" + (ok ? " ok" : "") }, ok ? `● ${lbl}` : `○ ${lbl}`))
        : [];

      const watchBar = h(
        "div",
        { class: "fp-in-bar" },
        h(
          "button",
          {
            type: "button",
            class: "chip" + (cfg?.enabled ? " on" : ""),
            disabled: st.busy || !cfg,
            onclick: toggleWatcher,
          },
          cfg?.enabled ? "背景監聽：開啟" : "背景監聽：已暫停"
        ),
        rt?.yielded_to_foreground ? h("span", { class: "fp-in-pill warn" }, "讓路前景 App") : null,
        rt?.paused_low_battery ? h("span", { class: "fp-in-pill warn" }, "低電量暫停") : null,
        ...modelChips,
        h(
          "button",
          { type: "button", class: "chip fp-in-scan", disabled: st.busy, onclick: scanInboxNow },
          st.busy ? "處理中…" : "立即掃描新檔"
        )
      );

      const rowsEl = !list.length
        ? h("div", { class: "fp-empty" }, "收件匣目前清空，下載或桌面出現新檔會自動出現在這裡。")
        : h(
            "div",
            { class: "fp-list" },
            ...list.map((it) => {
              const ed = st.inboxEdits.get(it.from) ?? {};
              const renameVal = ed.rename !== undefined ? ed.rename : (it.suggested_name ?? "");
              const targetVal = ed.target !== undefined ? ed.target : (it.suggested_target ?? "");
              const checked = st.inboxSelected.has(it.from);
              const isDup = it.status === "duplicate";
              const updateEdit = (patch) => {
                const cur = st.inboxEdits.get(it.from) ?? {};
                st.inboxEdits.set(it.from, { ...cur, ...patch });
                renderInboxFoot(list);
              };

              return h(
                "div",
                { class: "fp-row fp-in-row" + (checked ? " sel" : "") + (it.sensitive ? " pers" : "") + (isDup ? " dup" : "") },
                h(
                  "label",
                  { class: "fp-chk" },
                  h("input", {
                    type: "checkbox",
                    checked,
                    onchange: (e) => {
                      if (e.target.checked) st.inboxSelected.add(it.from);
                      else st.inboxSelected.delete(it.from);
                      renderInboxView();
                    },
                  })
                ),
                h(
                  "div",
                  { class: "fp-src" },
                  h(
                    "div",
                    { class: "fp-src-top" },
                    h("span", { class: "fp-path", title: it.from }, it.name),
                    it.sensitive ? h("span", { class: "fp-pill-pers" }, icon("lock"), "敏感不離機") : null,
                    isDup ? h("span", { class: "fp-in-pill warn" }, "重複檔") : null,
                    it.visual_indexed ? h("span", { class: "fp-in-pill ok" }, `視覺索引 ${it.visual_pages || 1} 頁`) : null
                  ),
                  h(
                    "div",
                    { class: "fp-src-sub" },
                    h("span", { class: "fp-why" }, it.summary || ""),
                    ...(it.suggested_tags ?? []).map((t) => h("span", { class: "fp-in-tag" }, t))
                  )
                ),
                h("span", { class: "fp-arrow" }, icon("arrowRight")),
                h(
                  "div",
                  { class: "fp-dst" },
                  h("input", {
                    type: "text",
                    class: "fp-in-rename",
                    value: renameVal,
                    placeholder: "建議檔名（留空維持原名）",
                    oninput: (e) => updateEdit({ rename: e.target.value }),
                  }),
                  h("input", {
                    type: "text",
                    class: "fp-target" + (!isDup && !isValidTarget(targetVal) ? " warn" : ""),
                    list: "filingTargets",
                    value: targetVal,
                    placeholder: isDup ? "重複檔無需歸檔，可按右側略過" : "目標資料夾（如 Research/Papers）",
                    oninput: (e) => updateEdit({ target: e.target.value }),
                  })
                ),
                h(
                  "button",
                  {
                    type: "button",
                    class: "chip fp-in-dismiss",
                    disabled: st.busy,
                    title: "略過這筆提案",
                    onclick: () => dismissInbox([it.from]),
                  },
                  "略過"
                )
              );
            })
          );

      bodySlot.replaceChildren(h("div", { class: "fp-in-wrap" }, watchBar, rowsEl));
      renderInboxFoot(list);
    }

    function renderInboxFoot(list) {
      const readySel = list.filter((it) => {
        if (!st.inboxSelected.has(it.from)) return false;
        const ed = st.inboxEdits.get(it.from) ?? {};
        return isValidTarget(ed.target !== undefined ? ed.target : it.suggested_target);
      });
      footSlot.replaceChildren(
        h(
          "div",
          { class: "fp-foot" },
          h(
            "button",
            {
              type: "button",
              class: "chip",
              onclick: () => {
                for (const it of list) if (it.status === "pending") st.inboxSelected.add(it.from);
                renderInboxView();
              },
            },
            "全選待歸檔"
          ),
          h(
            "button",
            {
              type: "button",
              class: "chip",
              onclick: () => {
                st.inboxSelected.clear();
                renderInboxView();
              },
            },
            "取消全選"
          ),
          h("span", { class: "fp-sel-info" }, `已選 ${readySel.length} 筆可套用`),
          h(
            "button",
            {
              type: "button",
              class: "btn",
              disabled: st.busy,
              onclick: async () => {
                st.busy = true;
                renderInboxView();
                try {
                  const res = await api("POST", "/api/filing/undo");
                  LoreShell.toast(`已復原 ${res.restored ?? 0} 筆檔案`);
                  await Promise.all([loadInbox(), loadPlan(false)]);
                  onMoved?.();
                } catch (e) {
                  LoreShell.toast(`復原失敗：${e.message}`, { err: true });
                } finally {
                  st.busy = false;
                  renderInboxView();
                }
              },
            },
            "復原上一批"
          ),
          h(
            "button",
            {
              type: "button",
              class: "btn primary",
              disabled: st.busy || readySel.length === 0,
              onclick: applyInboxSelected,
            },
            `套用已選提案（${readySel.length}）`
          )
        )
      );
    }

    function renderBody() {
      const plan = st.plan;
      const allRows = plan?.rows ?? [];
      const subRows = rowsAfterSubfolder();
      const bucketCounts = { inbox: st.inbox?.count ?? 0, certain: 0, model: 0, folders: 0, need: 0 };
      for (const r of subRows) {
        const b = uiBucket(r);
        bucketCounts[b] = (bucketCounts[b] ?? 0) + 1;
      }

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

      if (st.bucket === "inbox") {
        viewToggleEl.hidden = true;
        pagerEl.hidden = true;
        renderInboxView();
        return;
      }
      viewToggleEl.hidden = false;

      const list = filteredRows();
      const pages = Math.max(1, Math.ceil(list.length / PAGE_SIZE));
      if (st.page > pages) st.page = pages;
      const pageRows = st.groupByTarget ? list : list.slice((st.page - 1) * PAGE_SIZE, st.page * PAGE_SIZE);

      viewListBtn.classList.toggle("on", !st.groupByTarget);
      viewListBtn.setAttribute("aria-pressed", String(!st.groupByTarget));
      viewGroupBtn.classList.toggle("on", st.groupByTarget);
      viewGroupBtn.setAttribute("aria-pressed", String(st.groupByTarget));

      if (!st.groupByTarget && pages > 1) {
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

      const onRowEdited = () => renderFoot(list, pageRows);

      let body;
      if (st.loading && !plan) {
        body = h("div", { class: "fp-empty" }, "正在載入歸位計畫…");
      } else if (!list.length) {
        body = h("div", { class: "fp-empty" }, allRows.length ? "這個分類底下目前沒有待處理項目。" : "所有來源資料夾都已整理完畢！");
      } else if (st.groupByTarget) {
        body = renderGroupedBody(list, onRowEdited);
      } else {
        body = h("div", { class: "fp-list" }, ...pageRows.map((row) => renderRow(row, onRowEdited)));
      }

      bodySlot.replaceChildren(body);
      renderFoot(list, pageRows);
    }

    function open() {
      if (st.open) return;
      st.open = true;
      panelEl.hidden = false;
      trigBtn.setAttribute("aria-expanded", "true");
      onOpenChange?.(true);
      render();
      loadInbox();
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

    // Quiet initial badge refresh (skip in demo mode)
    if (!isDemo?.()) {
      api("GET", "/api/filing/plan").then((d) => applyPlan(d)).catch(() => {});
      loadInbox();
    }

    return {
      open,
      close,
      toggle,
      refresh: () => loadPlan(true),
      isOpen: () => st.open,
    };
  }

  window.LoreFiling = { mount, openTagForm };
})();
