// L-Chron page: sidebar-less spatial HUD, ambient telemetry stage, overview + breadcrumb project
// views (dashboard from layout spec, timeline, milestones, feed, sources, settings), manual
// entry & milestone forms, and the creation flow. Data only through ChronApi (demo data only with `?demo`).
(async function () {
  const { esc } = ChronBlocks.util;
  const ic = (n) => icon(n).outerHTML;
  const $ = (s, r = document) => r.querySelector(s);
  const qs = new URLSearchParams(location.search);
  const S = { projects: [], pid: null, view: "dashboard", filter: {}, settings: null, research: new Set() };

  async function buildGeneral(el) {
    const demo = ChronApi.isDemo();
    const st = S.settings || (await ChronApi.settings().catch(() => ({})));
    S.settings = st;

    const schedSec = document.createElement("div");
    schedSec.className = "set-sec";
    schedSec.innerHTML = `<div class="set-label">背景排程</div>
      <label class="set-check"><input type="checkbox" id="gen-schedule">每 15 分鐘自動更新來源與提醒</label>`;
    const schedBox = schedSec.querySelector("#gen-schedule");
    schedBox.checked = st.schedule === "installed";
    schedBox.disabled = demo;
    schedBox.onchange = async () => {
      const on = schedBox.checked;
      schedBox.disabled = true;
      try {
        const next = on ? await ChronApi.installSchedule() : await ChronApi.uninstallSchedule();
        S.settings = next || { ...S.settings, schedule: on ? "installed" : "missing" };
        const projBox = $("#bg-schedule");
        if (projBox) projBox.checked = S.settings.schedule === "installed";
        const hint = $(".sched-hint");
        if (S.settings.schedule === "installed" && hint) hint.remove();
        LoreShell.toast(on ? "已開啟背景排程" : "已關閉背景排程");
      } catch (e) {
        schedBox.checked = !on;
        LoreShell.toast(e.message, { err: true });
      } finally {
        schedBox.disabled = demo;
      }
    };
    el.append(schedSec);

    const revSec = document.createElement("div");
    revSec.className = "set-sec";
    const curTime = (st.daily_review || "").slice(0, 5);
    revSec.innerHTML = `<div class="set-label">每日回顧</div>
      <div class="set-row"><span class="k">提醒時間</span>
        <input class="set-input" type="time" id="gen-review" value="${esc(curTime)}" ${demo ? "disabled" : ""}>
        ${demo ? "" : `<button type="button" class="btn small" id="gen-review-clear">停用</button>`}
      </div>`;
    const revInput = revSec.querySelector("#gen-review");
    const saveReview = async (val) => {
      try {
        const payload = { daily_review: val ? `${val}:00` : null, aliases: (S.settings && S.settings.aliases) || {} };
        S.settings = (await ChronApi.putSettings(payload)) || { ...S.settings, ...payload };
        LoreShell.toast(val ? `每日回顧已設為 ${val}` : "已停用每日回顧");
      } catch (e) {
        LoreShell.toast(e.message, { err: true });
      }
    };
    if (!demo) {
      revInput.onchange = () => saveReview(revInput.value);
      revSec.querySelector("#gen-review-clear").onclick = () => { revInput.value = ""; saveReview(""); };
    }
    el.append(revSec);

    const bindSec = document.createElement("div");
    bindSec.className = "set-sec";
    bindSec.innerHTML = `<div class="set-label">專案 Git 綁定</div>`;
    if (!S.projects.length) {
      bindSec.insertAdjacentHTML("beforeend", `<div class="set-row"><span class="k">尚未建立專案</span><button type="button" class="btn small" id="gen-new-proj">新增專案</button></div>`);
      bindSec.querySelector("#gen-new-proj").onclick = () => { el.closest("dialog")?.close(); openCreate(); };
    } else {
      for (const { project: p } of S.projects) {
        const row = document.createElement("div");
        row.className = "set-row";
        row.innerHTML = `<span class="k">${esc(p.name)}</span><span class="chip" data-cnt>讀取中…</span><button type="button" class="btn small">設定綁定</button>`;
        row.querySelector("button").onclick = async () => {
          el.closest("dialog")?.close();
          await select(p.id, "settings");
          $("#main")?.querySelector("#bindAddRepo")?.scrollIntoView({ behavior: "smooth", block: "center" });
        };
        bindSec.append(row);
        ChronApi.bindings(p.id).then((b) => {
          if (!row.isConnected) return;
          const n = (b?.repos || []).length;
          const chip = row.querySelector("[data-cnt]");
          chip.textContent = n ? `已綁 ${n} 個倉庫` : "未綁定";
          if (n) chip.classList.add("ok");
        }).catch(() => {
          if (row.isConnected) row.querySelector("[data-cnt]").textContent = "—";
        });
      }
    }
    el.append(bindSec);
  }

  let echoBusy = false;
  async function invokeEcho() {
    if (ChronApi.isDemo()) { LoreShell.toast("示範模式無法喚起 L-Echo"); return; }
    if (echoBusy) return;
    echoBusy = true;
    try {
      const cur = S.pid ? S.projects.find((x) => x.project.id === S.pid)?.project : null;
      const selId = S.pid || ChronOverview.view.selected || S.projects[0]?.project.id || "";
      const selProj = selId ? S.projects.find((x) => x.project.id === selId)?.project : null;
      await LoreShell.focus.invoke({
        doc: selId,
        title: cur ? cur.name : (selProj ? selProj.name : "進度總覽"),
        state: S.pid ? { view: S.view } : { view: "overview", ...(selId ? { selected: selId } : {}) },
        launch: true,
      });
    } catch (e) {
      LoreShell.toast(e.message, { err: true });
    } finally {
      echoBusy = false;
    }
  }

  LoreShell.mount({
    app: "ch", brand: "L/CHRON", host: "#top",
    home: () => home(),
    ai: { icon: "spark", label: "Echo", run: invokeEcho },
    general: buildGeneral,
    keys: [{ label: "手動記一筆", keys: "/" }, { label: "新增專案", keys: "N" }],
  });

  // ── ambient telemetry backdrop (L-Shelf lback DNA: static, repainted only on resize / theme) ──
  function parseCol(str) {
    if (!str) return [128, 128, 128, 255];
    const cv = document.createElement("canvas");
    cv.width = cv.height = 1;
    const x = cv.getContext("2d");
    x.fillStyle = str;
    x.fillRect(0, 0, 1, 1);
    return x.getImageData(0, 0, 1, 1).data;
  }
  const rgba = (d, a) => `rgba(${d[0]},${d[1]},${d[2]},${a})`;
  function paintAmb() {
    const cv = $("#amb");
    if (!cv) return;
    const W = innerWidth, H = innerHeight;
    const scale = Math.max(1, Math.min(2, devicePixelRatio || 1) * 0.5);
    cv.width = Math.max(1, Math.round(W * scale));
    cv.height = Math.max(1, Math.round(H * scale));
    const c = cv.getContext("2d");
    c.setTransform(scale, 0, 0, scale, 0, 0);
    c.clearRect(0, 0, W, H);
    const st = getComputedStyle(document.documentElement);
    const light = document.documentElement.dataset.mode === "light";
    const a1 = parseCol(st.getPropertyValue("--accent").trim());
    const a2 = parseCol(st.getPropertyValue("--accent-2").trim());
    const wire = parseCol(st.getPropertyValue("--line-strong").trim());
    const surf = parseCol(st.getPropertyValue("--surface").trim());
    const cx = W * 0.68, cy = H * 0.34, R = Math.min(W, H) * 0.33;
    const k = light ? 0.58 : 1;

    // Layer 1: soft central surface lift
    let g = c.createRadialGradient(cx, cy, 0, cx, cy, Math.max(W, H) * 0.64);
    g.addColorStop(0, rgba(surf, 0.30 * k));
    g.addColorStop(1, rgba(surf, 0));
    c.fillStyle = g;
    c.fillRect(0, 0, W, H);

    // Layer 2: signature accent-2 orbital limb halo
    g = c.createRadialGradient(cx, cy, R * 0.62, cx, cy, R * 1.42);
    g.addColorStop(0, rgba(a2, 0));
    g.addColorStop(0.45, rgba(a2, 0.095 * k));
    g.addColorStop(1, rgba(a2, 0));
    c.fillStyle = g;
    c.fillRect(0, 0, W, H);

    // Layer 3: subtle bottom-left accent counter-bloom
    g = c.createRadialGradient(W * 0.14, H * 0.84, 0, W * 0.14, H * 0.84, Math.min(W, H) * 0.44);
    g.addColorStop(0, rgba(a1, 0.055 * k));
    g.addColorStop(1, rgba(a1, 0));
    c.fillStyle = g;
    c.fillRect(0, 0, W, H);

    // Layer 4: L-Shelf broken 4-quadrant orbital arc + precision outer compass ticks
    c.save();
    c.translate(cx, cy);
    c.rotate(-Math.PI / 12);
    c.lineWidth = 1;
    c.strokeStyle = rgba(a2, 0.18 * k);
    for (let i = 0; i < 4; i++) {
      c.beginPath();
      c.arc(0, 0, R * 1.06, 0, Math.PI * 0.42);
      c.stroke();
      c.rotate(Math.PI / 2);
    }
    for (let i = 0; i < 64; i++) {
      if (i % 16 < 14) {
        const major = i % 8 === 0;
        c.strokeStyle = rgba(major ? a2 : wire, (major ? 0.24 : 0.14) * k);
        c.beginPath();
        c.moveTo(R * 1.11, 0);
        c.lineTo(R * 1.11 + (major ? 9 : 4), 0);
        c.stroke();
      }
      c.rotate(Math.PI / 32);
    }
    c.restore();

    // 20 faint tapered distance rays
    c.lineWidth = 1;
    for (let i = 0; i < 20; i++) {
      const ang = (i / 20) * Math.PI * 2 + 0.09;
      const r0 = R * (1.45 + 0.22 * ((i * 7) % 5) / 4), r1 = Math.max(W, H);
      const x0 = cx + Math.cos(ang) * r0, y0 = cy + Math.sin(ang) * r0;
      const x1 = cx + Math.cos(ang) * r1, y1 = cy + Math.sin(ang) * r1;
      const ray = c.createLinearGradient(x0, y0, x1, y1);
      ray.addColorStop(0, rgba(wire, 0));
      ray.addColorStop(0.28, rgba(wire, (light ? 0.14 : 0.11) * (i % 3 ? 0.6 : 1)));
      ray.addColorStop(1, rgba(wire, 0));
      c.strokeStyle = ray;
      c.beginPath();
      c.moveTo(x0, y0);
      c.lineTo(x1, y1);
      c.stroke();
    }
  }
  paintAmb();
  window.addEventListener("resize", paintAmb);
  new MutationObserver(paintAmb).observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-mode"] });

  // ── navigation & view lifecycle ──
  const ACTS = [
    { view: "dashboard", icon: "layout", label: "儀表板" },
    { view: "timeline", icon: "calendar", label: "時間軸" },
    { view: "milestones", icon: "target", label: "里程碑" },
    { view: "feed", icon: "news", label: "動態" },
    { view: "sources", icon: "link", label: "來源" },
    { view: "settings", icon: "gear", label: "設定" },
  ];

  let closeOverview = null;
  let closeView = null;
  let generation = 0;

  async function home() {
    const token = ++generation;
    try {
      const projects = await ChronApi.projects();
      if (generation !== token) return;
      S.projects = projects;
      return select(null, "overview");
    } catch (e) {
      if (generation === token) LoreShell.toast(e.message, { err: true });
    }
  }

  function renderEmptyError(main, msg) {
    main.innerHTML = `<div class="empty-main">
      <div class="empty-card empty-err">
        <div class="empty-mark" aria-hidden="true">${ic("alert")}</div>
        <h2>無法載入</h2>
        <p>${esc(msg)}</p>
      </div>
    </div>`;
  }

  async function reloadProjects() {
    try { [S.projects, S.research] = await Promise.all([ChronApi.projects(), ChronApi.research()]); }
    catch (e) { LoreShell.toast(e.message, { err: true }); return; }
    return select(S.pid, S.view, S.filter);
  }

  // ── views ──
  async function select(pid, view, filter) {
    const token = ++generation;
    closeOverview?.();
    closeOverview = null;
    closeView?.();
    closeView = null;
    S.pid = pid; S.view = view || "dashboard"; S.filter = filter || {};
    const main = $("#main");
    const overview = S.view === "overview" && S.projects.length > 0;
    $("#chron").classList.toggle("overview", overview);
    main.classList.toggle("ov-main", overview);
    main.scrollTop = 0;
    if (overview) {
      closeOverview = ChronOverview.show(main, S.projects, select, { onAddMenu: openAddMenu }, reloadProjects);
      LoreShell.focus.now();
      return;
    }
    if (!pid) {
      main.innerHTML = `<div class="empty-main">
        <div class="empty-card">
          <div class="empty-mark" aria-hidden="true">${ic("layers")}</div>
          <h2>還沒有專案</h2>
          <p>建立一個持續推進的專案，或追蹤一個目標事件。</p>
          <button type="button" class="hud-btn hud-primary empty-cta" id="emptyCreate">
            ${ic("plus")}<span>新增第一個專案</span>
          </button>
        </div>
      </div>`;
      const emptyBtn = $("#emptyCreate", main);
      if (emptyBtn) emptyBtn.onclick = openCreate;
      return;
    }
    let progress, detail;
    try {
      if (!S.settings) S.settings = await ChronApi.settings().catch(() => ({}));
      [progress, detail] = await Promise.all([ChronApi.progress(pid), ChronApi.project(pid)]);
    } catch (e) {
      if (generation === token) renderEmptyError(main, `讀不到這個專案：${e.message}`);
      return;
    }
    if (generation !== token) return;
    const p = detail.project;
    const mtitle = Object.fromEntries([...(detail.milestones || []).map((m) => [m.id, m.title]), ...progress.map((r) => [r.milestone, r.title])]);
    const stitle = Object.fromEntries((detail.series || []).map((s) => [s.id, s.name]));
    const ctx = {
      pid, project: p, progress, series: detail.series || [], milestones: detail.milestones || [], reminders: detail.reminders || [],
      today: ChronApi.today(), api: ChronApi, view: S.view, filter: S.filter,
      settings: S.settings || {},
      onSettings: (next) => {
        if (!next) return;
        S.settings = next;
        const hint = main.querySelector(".sched-hint");
        if (next.schedule === "installed" && hint) hint.remove();
      },
      open: (v, f) => select(pid, v, f), reloadProjects,
      sname: (id) => stitle[id] || id, mname: (id) => mtitle[id] || id,
    };

    const metaMap = ChronOverview.meta(S.projects);
    const curFallbackStudy = ChronOverview.learning(p);
    const curMeta = metaMap.get(pid) || { code: curFallbackStudy ? "L01" : "P01", tone: curFallbackStudy ? "study" : "ice" };
    const menuItemsHtml = S.projects.map(({ project: item, top, today, overview: summary }) => {
      const m = metaMap.get(item.id) || { code: "P01", tone: "ice" };
      const isCurrent = item.id === pid;
      const hasProgress = summary?.pct != null;
      const pct = hasProgress ? Math.round(summary.pct) : null;
      const pctText = hasProgress ? `${pct}%` : "";
      const behind = (today && today.behind) || (top || []).filter((r) => r.value && r.value.state === "behind").length;
      const overdue = (top || []).filter((r) => r.value && r.value.state === "overdue").length;
      const dotCls = overdue ? "err" : behind ? "warn" : hasProgress && pct >= 80 ? "ok" : "";
      return `<button type="button" class="proj-opt${isCurrent ? " on" : ""}" role="menuitemradio" aria-checked="${isCurrent}" data-pid="${esc(item.id)}">
        <span class="proj-opt-code ov-${m.tone}">${esc(m.code)}</span>
        <span class="proj-opt-name">${esc(item.name)}</span>
        <span class="proj-opt-meta">${pctText ? `<span>${pctText}</span>` : ""}${dotCls ? `<i class="proj-opt-dot ${dotCls}"></i>` : ""}</span>
      </button>`;
    }).join("");

    const v = document.createElement("div");
    v.className = "view";
    const viewLabel = { dashboard: "", timeline: "時間軸", milestones: "里程碑", feed: "動態", sources: "來源", settings: "設定" }[S.view];
    const anchorsHtml = (p.anchor || []).map((a) => `<span class="lab rg0">${esc(a.name)} ${esc(a.date)}</span>`).join("");
    const isResearch = S.research.has(pid);
    const tabsHtml = (isResearch ? `<button type="button" class="vtab" id="toResearch" title="研究的七站">${ic("target")}<span>研究</span></button>` : "") + ACTS.map((a) => `<button type="button" class="vtab${S.view === a.view ? " on" : ""}" data-view="${a.view}" title="${a.label}">${ic(a.icon)}<span>${a.label}</span></button>`).join("");

    v.innerHTML = `<header class="vhead proj-head">
        <div class="vhead-readout">
          <nav class="bc" aria-label="專案導覽">
            <button type="button" class="bc-home" id="bcHome" title="返回進度總覽">
              ${ic("back")}<span>總覽</span>
            </button>
            <span class="bc-sep" aria-hidden="true">／</span>
            <div class="proj-switch" id="projSwitch">
              <button type="button" class="proj-trigger" id="projTrigger" aria-haspopup="menu" aria-expanded="false" title="切換專案">
                <span class="proj-code ov-${curMeta.tone}">${esc(curMeta.code)}</span>
                <h1 class="proj-title">${esc(p.name)}</h1>
                <span class="proj-caret" aria-hidden="true">${ic("chevron")}</span>
              </button>
              <div class="proj-menu" id="projMenu" role="menu" hidden>
                ${menuItemsHtml}
                <div class="proj-menu-sep" role="separator"></div>
                <button type="button" class="proj-opt proj-opt-add" role="menuitem" id="projMenuAdd">
                  ${ic("plus")}<span>新增專案</span><kbd>N</kbd>
                </button>
              </div>
            </div>
          </nav>
          ${viewLabel ? `<span class="vmode">／ ${viewLabel}</span>` : ""}
          <div class="vhead-tags">${anchorsHtml}</div>
        </div>
        <div class="vhead-controls">
          <nav class="vtabs" aria-label="檢視切換">${tabsHtml}</nav>
          ${ChronApi.isDemo() ? "" : `<button type="button" class="hud-btn" id="syncGitBtn" title="整理這個專案的 Git 進度">${ic("layers")}<span>整理</span></button>`}
          ${S.view === "dashboard" ? `<button type="button" class="hud-btn" id="relayout">${ic("layout")}<span>換版面</span></button>` : ""}
          <button type="button" class="hud-btn hud-primary" id="projAddBtn" aria-haspopup="menu" aria-expanded="false" title="新增">${ic("plus")}<span>新增</span><span class="btn-caret" aria-hidden="true">${ic("chevron")}</span></button>
        </div>
      </header>`;

    // Breadcrumb & project switcher interactions
    v.querySelector("#bcHome").onclick = () => home();
    const projSwitch = v.querySelector("#projSwitch");
    const projTrigger = v.querySelector("#projTrigger");
    const projMenu = v.querySelector("#projMenu");
    let menuOpen = false;
    const menuItems = () => [...projMenu.querySelectorAll(".proj-opt")];

    function onDocPointerDown(e) {
      if (!projSwitch.contains(e.target)) closeMenu(false);
    }
    function onDocKeyDown(e) {
      if (!menuOpen) return;
      if (e.key === "Escape") {
        e.preventDefault();
        closeMenu(true);
        return;
      }
      if (e.key === "Tab") {
        closeMenu(false);
        return;
      }
      const items = menuItems();
      if (!items.length) return;
      const idx = items.indexOf(document.activeElement);
      if (e.key === "ArrowDown") {
        e.preventDefault();
        items[(idx + 1 + items.length) % items.length].focus();
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        items[(idx <= 0 ? items.length : idx) - 1].focus();
      } else if (e.key === "Home") {
        e.preventDefault();
        items[0].focus();
      } else if (e.key === "End") {
        e.preventDefault();
        items[items.length - 1].focus();
      }
    }
    function openMenu(focusMode) {
      if (menuOpen) return;
      menuOpen = true;
      projMenu.hidden = false;
      projTrigger.setAttribute("aria-expanded", "true");
      document.addEventListener("pointerdown", onDocPointerDown);
      document.addEventListener("keydown", onDocKeyDown);
      if (focusMode) {
        const items = menuItems();
        if (focusMode === "last") items[items.length - 1]?.focus();
        else (projMenu.querySelector(".proj-opt.on") || items[0])?.focus();
      }
    }
    function closeMenu(restoreFocus) {
      if (!menuOpen) return;
      menuOpen = false;
      projMenu.hidden = true;
      projTrigger.setAttribute("aria-expanded", "false");
      document.removeEventListener("pointerdown", onDocPointerDown);
      document.removeEventListener("keydown", onDocKeyDown);
      if (restoreFocus && projTrigger.isConnected) projTrigger.focus();
    }
    closeView = () => closeMenu(false);

    projTrigger.onclick = () => (menuOpen ? closeMenu(false) : openMenu(null));
    projTrigger.onkeydown = (e) => {
      if (e.key === "ArrowDown") { e.preventDefault(); openMenu("first"); }
      else if (e.key === "ArrowUp") { e.preventDefault(); openMenu("last"); }
    };
    projMenu.querySelectorAll(".proj-opt[data-pid]").forEach((btn) => {
      btn.onclick = () => {
        const nextPid = btn.dataset.pid;
        if (nextPid === pid) { closeMenu(true); return; }
        closeMenu(false);
        const nextView = ACTS.some((a) => a.view === S.view) ? S.view : "dashboard";
        select(nextPid, nextView);
      };
    });
    projMenu.querySelector("#projMenuAdd").onclick = () => {
      closeMenu(false);
      openCreate();
    };

    v.querySelectorAll(".vtab[data-view]").forEach((b) => (b.onclick = () => select(pid, b.dataset.view)));
    v.querySelector("#toResearch")?.addEventListener("click", () => LoreResearch.show(pid));
    const syncBtn = v.querySelector("#syncGitBtn");
    if (syncBtn) syncBtn.onclick = async () => {
      syncBtn.disabled = true;
      syncBtn.innerHTML = `${ic("layers")}<span>整理中…</span>`;
      try {
        const res = await ChronApi.syncProjectGit(pid, { force: true });
        const errs = (res?.results || []).filter((x) => x.error);
        if (res && res.created > 0) {
          LoreShell.toast(`已整理 ${res.created} 筆進度`);
          await reloadProjects();
          return;
        }
        if (errs.length) LoreShell.toast(errs[0].error, { err: true });
        else if (!res || res.repos_scanned === 0) LoreShell.toast("尚未綁定 Git 倉庫", { action: { label: "設定", run: () => select(pid, "settings") } });
        else LoreShell.toast("目前沒有新進度");
      } catch (e) {
        LoreShell.toast(e.message, { err: true });
      }
      syncBtn.disabled = false;
      syncBtn.innerHTML = `${ic("layers")}<span>整理</span>`;
    };
    const projAddBtn = v.querySelector("#projAddBtn");
    if (projAddBtn) projAddBtn.onclick = () => openAddMenu(projAddBtn, pid);
    if (S.settings && S.settings.schedule === "missing") {
      const h = document.createElement("div");
      h.className = "sched-hint";
      h.innerHTML = `<span>背景排程未開啟</span><button type="button" class="btn small" id="schedInstall">開啟排程</button>`;
      const btn = h.querySelector("#schedInstall");
      btn.onclick = async () => {
        btn.disabled = true;
        btn.textContent = "開啟中…";
        try {
          const next = await ChronApi.installSchedule();
          S.settings = next || { ...S.settings, schedule: "installed" };
          h.remove();
          const sw = main.querySelector("#bg-schedule");
          if (sw) sw.checked = true;
          LoreShell.toast("已開啟背景排程");
        } catch (e) {
          btn.disabled = false;
          btn.textContent = "開啟排程";
          LoreShell.toast(e.message, { err: true });
        }
      };
      v.append(h);
    }
    main.innerHTML = "";
    main.append(v);
    LoreShell.focus.now();

    if (S.view === "dashboard") {
      const lay = await ChronApi.currentLayout(pid, p.layout);
      ctx.layout = lay;
      const grid = document.createElement("div");
      grid.className = "grid";
      v.append(grid);
      for (const b of lay.spec.blocks) grid.append(await ChronBlocks.render(b, ctx));
      const rel = $("#relayout");
      if (rel) rel.onclick = () => openLayouts(ctx);
    } else if (S.view === "timeline") {
      const zoom = S.filter.zoom || "day";
      const blk = document.createElement("section");
      blk.className = "blk blk-type-timeline";
      const f = S.filter.milestone;
      const date = S.filter.date;
      const seg = ["day", "week", "month"].map((z) => `<button data-z="${z}" aria-pressed="${z === zoom}">${{ day: "日", week: "週", month: "月" }[z]}</button>`).join("");
      blk.innerHTML = `<div class="blk-title">時間軸<span class="seg" style="margin-left:8px">${seg}</span>${date || f ? `<span class="chip">篩選：${esc(date || ctx.mname(f))} <button class="ghost chip-x" title="清除篩選">✕</button></span>` : ""}</div>`;
      blk.querySelectorAll(".seg button").forEach((b) => (b.onclick = () => {
        const next = { ...S.filter, zoom: b.dataset.z };
        if (b.dataset.z !== "day") delete next.date;
        select(pid, "timeline", next);
      }));
      const x = blk.querySelector(".chip-x");
      if (x) x.onclick = () => select(pid, "timeline", { zoom });
      v.append(blk);
      const q = { zoom };
      if (f) q.milestone = f;
      if (date && zoom === "day") q.from = q.to = date;
      try {
        ChronTimeline.draw(blk, await ChronApi.timeline(pid, q), ctx, { zoom, expand: !!date && zoom === "day" });
      } catch (err) {
        const error = document.createElement("p");
        error.textContent = "時間軸讀取失敗：" + err.message;
        blk.append(error);
      }
    } else if (S.view === "milestones") {
      const g = document.createElement("div"); g.className = "grid"; v.append(g);
      g.append(await ChronBlocks.render({ type: "milestones", span: 12, show: "pct+status" }, ctx));
    } else if (S.view === "feed") {
      const g = document.createElement("div"); g.className = "grid"; v.append(g);
      const folders = await ChronApi.feedFolders(pid);
      if (!folders.length) g.innerHTML = `<div class="set-empty">還沒有動態。來源設定好之後，抓到的訊息會依資料夾和月份放在這裡。</div>`;
      for (const { folder } of folders) g.append(await ChronBlocks.render({ type: "feed", span: 6, folder, limit: 10 }, ctx));
    } else if (S.view === "sources") {
      const box = document.createElement("div"); v.append(box);
      await ChronViews.sources(box, ctx);
    } else if (S.view === "settings") {
      const box = document.createElement("div"); box.className = "grid-1"; v.append(box);
      await ChronViews.settings(box, ctx);
    }
  }

  // ── folded manual add menu & Zero-AI modal forms ──
  function openAddMenu(anchor, defaultPid) {
    closeView?.();
    const targetPid = defaultPid || S.pid || ChronOverview.view.selected || S.projects[0]?.project.id || "";
    const items = [];
    if (S.projects.length) {
      items.push(
        { icon: "pen", label: "手動記一筆", kbd: "/", run: () => openAddEntry(targetPid) },
        { icon: "target", label: "手動新增里程碑", run: () => openAddMilestone(targetPid) },
        "-",
      );
    }
    items.push({ icon: "plus", label: "新增專案", kbd: "N", run: () => openCreate() });
    LoreShell.menu(anchor, items);
  }

  async function openAddEntry(defaultPid) {
    closeView?.();
    if (!S.projects.length) { LoreShell.toast("請先建立專案"); return; }
    const initPid = (defaultPid && S.projects.some((x) => x.project.id === defaultPid))
      ? defaultPid
      : S.projects[0].project.id;
    const projOpts = S.projects.map(({ project: p }) =>
      `<option value="${esc(p.id)}"${p.id === initPid ? " selected" : ""}>${esc(p.name)}</option>`
    ).join("");

    let curSeries = [];
    await LoreShell.form({
      title: "手動記一筆",
      build: (body) => {
        body.innerHTML = `<div class="ch-form-grid">
          <label class="field"><span>專案</span><select class="set-input" id="me-pid">${projOpts}</select></label>
          <label class="field"><span>日期</span><input class="set-input" type="date" id="me-date" value="${esc(ChronApi.today())}"></label>
          <label class="field full"><span>內容</span><textarea class="set-input" id="me-text" rows="3" placeholder="做了什麼、進度或想法…"></textarea></label>
          <label class="field full" id="me-ms-wrap" hidden><span>關聯里程碑（選填）</span><select class="set-input" id="me-ms"></select></label>
          <label class="field" id="me-sid-wrap" hidden><span>數值項目（選填）</span><select class="set-input" id="me-sid"></select></label>
          <label class="field" id="me-val-wrap" hidden><span>數值</span><input class="set-input" id="me-val" placeholder="輸入數值"></label>
        </div>`;

        const pidSel = body.querySelector("#me-pid");
        const msWrap = body.querySelector("#me-ms-wrap");
        const msSel = body.querySelector("#me-ms");
        const sidWrap = body.querySelector("#me-sid-wrap");
        const sidSel = body.querySelector("#me-sid");
        const valWrap = body.querySelector("#me-val-wrap");
        const valInp = body.querySelector("#me-val");

        const syncValInput = () => {
          const s = curSeries.find((x) => x.id === sidSel.value);
          valWrap.hidden = !s;
          if (!s) { valInp.value = ""; return; }
          if (s.kind === "set") {
            valInp.type = "text";
            valInp.removeAttribute("step");
            valInp.placeholder = "多個以逗號分隔";
          } else {
            valInp.type = "number";
            valInp.step = "any";
            valInp.placeholder = s.unit ? `數值（${s.unit}）` : "輸入數值";
          }
        };

        let loadSeq = 0;
        const loadProjectMeta = async (pid) => {
          const seq = ++loadSeq;
          const detail = await ChronApi.project(pid).catch(() => null);
          if (seq !== loadSeq || !body.isConnected) return;
          const ms = detail?.milestones || [];
          msWrap.hidden = !ms.length;
          msSel.innerHTML = `<option value="">不指定</option>` + ms.map((m) => `<option value="${esc(m.id)}">${esc(m.title)}</option>`).join("");
          curSeries = detail?.series || [];
          sidWrap.hidden = !curSeries.length;
          sidSel.innerHTML = `<option value="">不記錄數值</option>` + curSeries.map((s) => `<option value="${esc(s.id)}">${esc(s.name)}${s.unit ? `（${esc(s.unit)}）` : ""}</option>`).join("");
          syncValInput();
        };

        pidSel.onchange = () => loadProjectMeta(pidSel.value);
        sidSel.onchange = syncValInput;
        loadProjectMeta(initPid);
      },
      actions: [
        { label: "取消" },
        {
          label: "儲存",
          primary: true,
          run: async (dlg, body) => {
            const targetPid = body.querySelector("#me-pid").value;
            const date = body.querySelector("#me-date").value;
            const text = body.querySelector("#me-text").value.trim();
            const msId = body.querySelector("#me-ms")?.value || "";
            const sid = body.querySelector("#me-sid")?.value || "";
            const rawVal = body.querySelector("#me-val")?.value.trim() || "";
            const values = {};
            if (sid && rawVal) {
              const s = curSeries.find((x) => x.id === sid);
              if (s?.kind === "set") {
                const names = rawVal.split(/[,，、;；]/).map((x) => x.trim()).filter(Boolean);
                if (names.length) values[sid] = names;
              } else {
                const num = Number(rawVal);
                if (!Number.isFinite(num)) { LoreShell.toast("數值格式不正確", { err: true }); return false; }
                values[sid] = num;
              }
            }
            if (!date) { LoreShell.toast("請選擇日期", { err: true }); return false; }
            if (!text && !Object.keys(values).length) { LoreShell.toast("請輸入內容或數值", { err: true }); body.querySelector("#me-text").focus(); return false; }
            if (ChronApi.isDemo()) { LoreShell.toast("示範模式無法寫入紀錄"); return true; }
            try {
              await ChronApi.addEntry(targetPid, {
                id: "",
                date,
                text,
                tags: [],
                refs: [],
                milestone: msId || null,
                values,
                origin: "manual",
              });
              LoreShell.toast("已記下一筆");
              reloadProjects();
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

  async function openAddMilestone(defaultPid) {
    closeView?.();
    if (!S.projects.length) { LoreShell.toast("請先建立專案"); return; }
    const initPid = (defaultPid && S.projects.some((x) => x.project.id === defaultPid))
      ? defaultPid
      : S.projects[0].project.id;
    const projOpts = S.projects.map(({ project: p }) =>
      `<option value="${esc(p.id)}"${p.id === initPid ? " selected" : ""}>${esc(p.name)}</option>`
    ).join("");

    await LoreShell.form({
      title: "手動新增里程碑",
      build: (body) => {
        body.innerHTML = `<div class="ch-form-grid">
          <label class="field full"><span>專案</span><select class="set-input" id="mm-pid">${projOpts}</select></label>
          <label class="field full"><span>標題</span><input class="set-input" id="mm-title" placeholder="例如：完成初稿、通過檢定"></label>
          <label class="field"><span>期限（選填）</span><input class="set-input" type="date" id="mm-due"></label>
          <label class="field"><span>目前進度（%）</span><input class="set-input" type="number" id="mm-pct" min="0" max="100" value="0"></label>
        </div>`;
      },
      actions: [
        { label: "取消" },
        {
          label: "新增",
          primary: true,
          run: async (dlg, body) => {
            const targetPid = body.querySelector("#mm-pid").value;
            const title = body.querySelector("#mm-title").value.trim();
            const due = body.querySelector("#mm-due").value;
            const pct = Math.max(0, Math.min(100, Number(body.querySelector("#mm-pct").value) || 0));
            if (!title) { LoreShell.toast("請輸入里程碑標題", { err: true }); body.querySelector("#mm-title").focus(); return false; }
            if (ChronApi.isDemo()) { LoreShell.toast("示範模式無法新增里程碑"); return true; }
            try {
              const detail = await ChronApi.project(targetPid);
              const existing = detail?.milestones || [];
              const nextOrder = existing
                .filter((m) => !m.parent)
                .reduce((mx, m) => Math.max(mx, m.order || 0), -1) + 1;
              const next = {
                id: "",
                parent: null,
                title,
                tags: [],
                start: null,
                created: ChronApi.today(),
                deadline: due ? { kind: "date", date: due } : null,
                weight: 1.0,
                order: nextOrder,
                done_at: null,
                progress: { kind: "manual", pct },
              };
              await ChronApi.putMilestones(targetPid, [...existing, next]);
              LoreShell.toast("已新增里程碑");
              reloadProjects();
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

  // ── creation: starters + form + native file/folder picker → 直接建立 or model flow ──
  const STARTER_META = {
    health: { icon: "flame", short: "體重・運動・飲食紀錄" },
    language: { icon: "languages", short: "考試倒數・單字・文法" },
    research: { icon: "book", short: "論文閱讀・實驗・卡片" },
    stocks: { icon: "chart", short: "收盤走勢・精簡動態" },
    travel: { icon: "calendar", short: "出發倒數・航線清單" },
  };

  async function openCreate() {
    closeView?.();
    let starters;
    try { starters = await ChronApi.starters(); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
    let starter = null;
    const attached = []; // { path, name, is_dir }

    const cardHtml = (s) => {
      const m = STARTER_META[s.id] || { icon: "target", short: s.blurb || "" };
      return `<button type="button" class="starter" data-id="${esc(s.id)}">
        <span class="st-head"><span class="st-ico">${ic(m.icon)}</span><span class="st">${esc(s.title)}</span></span>
        <span class="sb">${esc(m.short)}</span>
      </button>`;
    };

    const dlg = document.createElement("dialog");
    dlg.className = "dialog create";
    dlg.innerHTML = `<div class="dlg-head cr-head">
        <b>新增專案</b>
        <span class="steps"><span class="on"><i>1</i>基本</span><span><i>2</i>問題</span><span><i>3</i>草稿</span><span><i>4</i>版面</span></span>
        <span style="flex:1"></span>
        <button type="button" class="cr-close" id="x" aria-label="關閉">${ic("x")}</button>
      </div>
      <div class="dlg-body cr-body">
        <div class="cr-sec">
          <div class="cr-sec-title">起手範本</div>
          <div class="starters">
            <button type="button" class="starter" id="newResearch">
              <span class="st-head"><span class="st-ico">${ic("target")}</span><span class="st">一個新研究</span></span>
              <span class="sb">從想法到簡報，排成七站</span>
            </button>
            ${starters.map(cardHtml).join("")}
            <button type="button" class="starter blank on" data-id="">
              <span class="st-head"><span class="st-ico">${ic("plus")}</span><span class="st">從空白開始</span></span>
              <span class="sb">自由設定，由模型規劃</span>
            </button>
          </div>
        </div>
        <div class="cr-grid">
          <div class="cr-field">
            <label for="fname">專案名稱</label>
            <input class="set-input" id="fname" placeholder="例如：機器人視覺研究、京都行程">
          </div>
          <div class="cr-field">
            <label for="fsum">目標一句話（選填）</label>
            <input class="set-input" id="fsum" placeholder="想完成什麼，或想追蹤什麼">
          </div>
          <div class="cr-field">
            <label>總期限</label>
            <div class="cr-inline">
              <span class="seg" id="fdl"><button type="button" data-v="0" aria-pressed="true">無期限</button><button type="button" data-v="1" aria-pressed="false">有期限</button></span>
              <input class="set-input" type="date" id="fdldate" hidden>
            </div>
          </div>
          <div class="cr-field">
            <label>關鍵日期</label>
            <div id="anchors" class="cr-anchors"></div>
          </div>
          <div class="cr-field full">
            <label>關聯資料夾與檔案</label>
            <div class="cr-attach">
              <div class="cr-attach-acts">
                <button type="button" class="hud-btn cr-pick" id="pickDir">${ic("folder")}選擇資料夾</button>
                <button type="button" class="hud-btn cr-pick" id="pickFiles">${ic("file")}新增檔案</button>
                <span class="cr-attach-hint" id="attachHint">可讓範例或模型直接連結本機資料夾與參考檔</span>
              </div>
              <div class="cr-attach-list" id="attachList"></div>
            </div>
          </div>
          <div class="cr-field full">
            <label for="fdesc">補充說明</label>
            <div class="cr-ta-wrap">
              <textarea class="set-input" id="fdesc" placeholder="要追蹤什麼、多久看一次、相關網站或筆記重點…"></textarea>
              <span class="cr-mic-slot" id="fmic"></span>
            </div>
          </div>
        </div>
      </div>
      <div class="dlg-foot cr-foot">
        <span class="cr-hint" id="fhint"></span>
        <span style="flex:1"></span>
        <button type="button" class="ghost" id="cancel">取消</button>
        <button type="button" class="btn" id="direct">直接建立</button>
        <button type="button" class="btn primary" id="next">下一步</button>
      </div>`;
    document.body.append(dlg);
    dlg.showModal();
    $("#fname", dlg).focus();

    const anchorsBox = $("#anchors", dlg);
    function blankAnchorRow() {
      const r = document.createElement("div");
      r.className = "cr-inline arow";
      r.innerHTML = `<input class="set-input aname" placeholder="例如：出發日"><input class="set-input" type="date">`;
      return r;
    }
    function drawAnchors() {
      anchorsBox.innerHTML = "";
      if (starter && (starter.anchors || []).length) {
        for (const a of starter.anchors) {
          const r = document.createElement("div");
          r.className = "cr-inline arow"; r.dataset.name = a.name; r.dataset.required = a.required ? "1" : "";
          r.innerHTML = `<span class="cr-aname">${esc(a.name)}${a.required ? " <em>*</em>" : ""}</span><input class="set-input" type="date">`;
          anchorsBox.append(r);
        }
      } else {
        anchorsBox.append(blankAnchorRow());
        const more = document.createElement("button");
        more.type = "button";
        more.className = "ghost cr-more-a"; more.innerHTML = `${ic("plus")}加日期`;
        more.onclick = () => anchorsBox.insertBefore(blankAnchorRow(), more);
        anchorsBox.append(more);
      }
    }
    drawAnchors();

    function renderAttachments() {
      const list = $("#attachList", dlg);
      const hint = $("#attachHint", dlg);
      hint.hidden = attached.length > 0;
      list.innerHTML = "";
      attached.forEach((it, idx) => {
        const chip = document.createElement("span");
        chip.className = "cr-chip" + (it.is_dir ? " dir" : "");
        chip.title = it.path;
        chip.innerHTML = `${ic(it.is_dir ? "folder" : "file")}<span>${esc(it.name)}</span><button type="button" aria-label="移除">✕</button>`;
        chip.querySelector("button").onclick = () => { attached.splice(idx, 1); renderAttachments(); };
        list.append(chip);
      });
    }
    async function doPick(kind, btn) {
      if (ChronApi.isDemo()) { LoreShell.toast("示範模式不開啟本機檔案視窗"); return; }
      btn.disabled = true;
      try {
        const res = await ChronApi.pick(kind);
        for (const it of (res && res.items) || []) {
          if (!attached.some((x) => x.path === it.path)) attached.push(it);
        }
        renderAttachments();
      } catch (e) { LoreShell.toast(e.message, { err: true }); }
      btn.disabled = false;
    }
    $("#pickDir", dlg).onclick = (e) => doPick("folder", e.currentTarget);
    $("#pickFiles", dlg).onclick = (e) => doPick("files", e.currentTarget);

    dlg.querySelectorAll("#fdl button").forEach((b) => (b.onclick = () => {
      dlg.querySelectorAll("#fdl button").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
      const show = b.dataset.v === "1";
      const inp = $("#fdldate", dlg);
      inp.hidden = !show;
      if (show) inp.focus();
    }));
    $("#newResearch", dlg).onclick = () => { close(); LoreResearch.show("new"); };
    dlg.querySelectorAll(".starter[data-id]").forEach((b) => (b.onclick = () => {
      dlg.querySelectorAll(".starter").forEach((x) => x.classList.remove("on"));
      b.classList.add("on");
      starter = starters.find((x) => x.id === b.dataset.id) || null;
      if (starter) {
        const curName = $("#fname", dlg).value.trim();
        if (!curName || starters.some((s) => s.title === curName)) $("#fname", dlg).value = starter.title;
      }
      drawAnchors();
    }));
    if (window.LoreChoices && LoreChoices.mic) {
      const m = LoreChoices.mic($("#fdesc", dlg), () => {});
      if (m) $("#fmic", dlg).append(m);
    }
    const close = () => { dlg.close(); dlg.remove(); };
    $("#x", dlg).onclick = close; $("#cancel", dlg).onclick = close;
    const form = () => readForm(dlg, attached);
    $("#next", dlg).onclick = () => { const f = form(); if (check(f)) stepQuestions(dlg, close, f); };
    $("#direct", dlg).onclick = async () => {
      const f = form();
      if (!check(f)) return;
      const b = $("#direct", dlg); b.disabled = true;
      try {
        let r;
        const folders = attached.filter((x) => x.is_dir).map((x) => x.path);
        if (starter) r = await ChronApi.createFromStarter(starter.id, { name: f.name, summary: f.summary, description: f.description, anchors: f.anchors }, folders);
        else r = await ChronApi.create(f, null);
        if (!r) { LoreShell.toast("示範模式不能建立專案", { err: true }); b.disabled = false; return; }
        const p = r.project || r;
        close();
        S.projects = await ChronApi.projects();
        select(p.id, "dashboard");
        LoreShell.toast("專案建立了");
      } catch (e) { b.disabled = false; LoreShell.toast(e.message, { err: true }); }
    };

    function check(f) {
      if (!f.name) { LoreShell.toast("先填名稱", { err: true }); $("#fname", dlg).focus(); return false; }
      if (starter) {
        const miss = [...anchorsBox.querySelectorAll(".arow")].find((r) => r.dataset.required && !r.querySelector("input").value);
        if (miss) { LoreShell.toast(`請選擇「${miss.dataset.name}」`, { err: true }); miss.querySelector("input").focus(); return false; }
      }
      return true;
    }
  }

  function readForm(dlg, attached) {
    const anchors = [];
    dlg.querySelectorAll("#anchors .arow").forEach((r) => {
      const name = (r.dataset.name || r.querySelector(".aname").value).trim(), date = r.querySelector("input[type=date]").value;
      if (name && date) anchors.push({ name, date });
    });
    const has = $("#fdl button[aria-pressed=true]", dlg).dataset.v === "1" && $("#fdldate", dlg).value;
    const extra = [];
    const dirs = (attached || []).filter((x) => x.is_dir).map((x) => x.path);
    const files = (attached || []).filter((x) => !x.is_dir).map((x) => x.path);
    if (dirs.length) extra.push("關聯資料夾：" + dirs.join("、"));
    if (files.length) extra.push("關聯檔案：" + files.join("、"));
    const baseDesc = $("#fdesc", dlg).value.trim();
    const description = [baseDesc, ...extra].filter(Boolean).join("\n");
    return {
      name: $("#fname", dlg).value.trim(), summary: $("#fsum", dlg).value.trim(),
      has_deadline: !!has, deadline: has ? $("#fdldate", dlg).value : null,
      anchors, description,
    };
  }

  function setStep(dlg, n) { dlg.querySelectorAll(".steps > span").forEach((s, i) => s.classList.toggle("on", i === n - 1)); }
  function busy(dlg, on, text) { const b = $("#next", dlg); b.disabled = on; if (text) b.textContent = text; }

  async function stepQuestions(dlg, close, form) {
    let qsx;
    busy(dlg, true, "模型出題中…");
    try { qsx = await ChronApi.questions(form); } catch (e) { busy(dlg, false, "下一步"); LoreShell.toast(e.message, { err: true }); return; }
    if (!qsx) { busy(dlg, false, "下一步"); LoreShell.toast("示範模式不能建立專案", { err: true }); return; }
    busy(dlg, false);
    $("#direct", dlg).hidden = true;
    setStep(dlg, 2);
    const picked = qsx.map(() => new Set([0]));
    $(".dlg-body", dlg).innerHTML = `<div class="set-label">模型想再確認幾件事（只問這一次；都不合適就選「其他」）</div>` + qsx.map((q, i) => `
      <div class="set-sec" data-q="${i}"><b style="font-size:13.5px">${i + 1}. ${esc(q.text)}${q.multi ? "（可複選）" : ""}</b><div class="row" style="display:flex;gap:8px;flex-wrap:wrap">${q.options.map((o, j) => `<button class="starter${j === 0 ? " on" : ""}" data-o="${j}" style="padding:8px 12px"><span class="st" style="font-weight:500">${esc(o)}</span></button>`).join("")}<input class="set-input other" placeholder="其他…" style="width:200px"></div></div>`).join("");
    dlg.querySelectorAll(".set-sec[data-q]").forEach((sec) => {
      const i = +sec.dataset.q;
      sec.querySelectorAll("button[data-o]").forEach((b) => (b.onclick = () => {
        const o = +b.dataset.o;
        if (!qsx[i].multi) { picked[i].clear(); sec.querySelectorAll("button[data-o]").forEach((x) => x.classList.remove("on")); }
        if (picked[i].has(o)) { picked[i].delete(o); b.classList.remove("on"); } else { picked[i].add(o); b.classList.add("on"); }
      }));
    });
    $("#fhint", dlg).textContent = "送出後產生專案草稿：里程碑、數值、來源";
    $("#next", dlg).textContent = "產生草稿";
    $("#next", dlg).onclick = () => {
      const answers = qsx.map((q, i) => {
        const other = dlg.querySelector(`.set-sec[data-q="${i}"] .other`).value.trim();
        return { question: q.id, picked: [...picked[i]], other: other || null };
      });
      stepDraft(dlg, close, { form, questions: qsx, answers });
    };
  }

  async function stepDraft(dlg, close, intake) {
    let draft;
    busy(dlg, true, "產生草稿中…");
    try { draft = await ChronApi.draft(intake); } catch (e) { busy(dlg, false, "產生草稿"); LoreShell.toast(e.message, { err: true }); return; }
    busy(dlg, false);
    setStep(dlg, 3);
    const dl = (m) => !m.deadline ? "無期限" : m.deadline.kind === "date" ? "期限 " + m.deadline.date : `${m.deadline.anchor}${m.deadline.offset_days ? (m.deadline.offset_days < 0 ? "前 " : "後 ") + Math.abs(m.deadline.offset_days) + " 天" : ""}`;
    const kindName = { manual: "手動", checklist: "勾選", counter: "計數", series_goal: "數值目標", children: "子項加權", brain: "卡片熟悉度", reader: "論文讀懂", folder: "資料夾" };
    const sched = (x) => ({ manual: "手動", daily: `每天 ${(x.at || "").slice(0, 5)}`, hours: `每 ${x.hours} 小時`, weekly: `每週 ${"一二三四五六日"[x.weekday] || ""} ${(x.at || "").slice(0, 5)}` })[x.every] || "";
    const depth = {};
    for (const m of draft.milestones) depth[m.id] = m.parent ? (depth[m.parent] ?? 0) + 1 : 0;
    const rows = [
      ...draft.milestones.map((m) => ["里程碑", "　".repeat(depth[m.id]) + `${m.title}（${kindName[m.progress.kind] || m.progress.kind}・${dl(m)}）`, ""]),
      ...draft.series.map((x) => ["數值", `${x.name}${x.unit ? "（" + x.unit + "）" : ""}`, ""]),
      ...draft.sources.map((x) => ["來源", `${x.name}・${sched(x.schedule)}・存到「${x.folder}」${x.url ? "・" + x.url : ""}`, "會連網"]),
      ...draft.reminders.map((x) => ["提醒", x.text || x.when, ""]),
    ];
    const newTags = draft.new_tags || [];
    $(".dlg-body", dlg).innerHTML = `<div class="set-label">專案草稿：確認後才建立，之後都能在各畫面改</div>` + rows.map(([k, t, n]) => `<div class="set-row" style="border-top:1px solid var(--line);padding:6px 0"><span class="chip">${k}</span><span style="flex:1">${esc(t)}</span>${n ? `<span class="chip">${n}</span>` : ""}</div>`).join("") +
      (newTags.length ? `<div class="set-row"><span class="chip">新標籤</span><span style="color:var(--muted);font-size:12.5px">${newTags.map((t) => "「" + esc(t) + "」").join("")}會一起新增。</span></div>` : "");
    $("#fhint", dlg).textContent = "建立後在背景產生 3 個版面";
    $("#next", dlg).textContent = "建立";
    $("#next", dlg).onclick = async () => {
      let p;
      try { p = await ChronApi.create(intake.form, draft); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
      p = p.project || p;
      close();
      S.projects = await ChronApi.projects();
      select(p.id, "dashboard");
      LoreShell.toast("專案建立了，版面在背景產生中…");
      ChronApi.round(p.id, [], "").then((r) => r && watchJob(r.job, p.id)).catch((e) => LoreShell.toast(e.message, { err: true }));
    };
  }

  // ── layout rounds ──
  async function watchJob(id, pid, onDone) {
    let after = null;
    for (;;) {
      let j;
      try { j = await ChronApi.job(id, after); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
      after = j.seq;
      if (j.state === "done") { LoreShell.toast("新版面好了", { action: { label: "看看", run: () => openLayouts({ pid }) } }); if (onDone) onDone(); return; }
      if (j.state === "failed") { LoreShell.toast("版面沒有做成：" + (j.message || ""), { err: true }); if (onDone) onDone(); return; }
    }
  }

  const mini = (spec) => (spec ? spec.blocks : []).map((b) => `<i class="${b.type === "hero" ? "hero" : ""}" style="grid-column:span ${Math.min(12, b.span || 12)}" title="${esc(b.type)}"></i>`).join("");

  async function openLayouts(ctx) {
    const pid = ctx.pid || S.pid;
    if (ChronApi.isDemo()) { LoreShell.toast("示範模式沒有版面可換"); return; }
    const all = await ChronApi.layouts(pid);
    const last = all.reduce((m, x) => Math.max(m, x.round), 0);
    const metas = all.filter((x) => x.round === last && last > 0);
    const shown = await Promise.all(metas.map(async (m, i) => ({ id: m.id, name: "ABCDEFGH"[i] || m.id, meta: m, error: m.error, spec: m.error ? null : (await ChronApi.layout(pid, m.id)).spec })));
    const round = shown[0] ? shown[0].meta.round : 0;
    const dlg = document.createElement("dialog");
    dlg.className = "dialog create";
    dlg.innerHTML = `<div class="dlg-head"><b>換版面</b><span class="chip">${round ? "第 " + round + " 輪" : "還沒有版面"}</span><span style="flex:1"></span><button class="ico" id="x">${ic("x")}</button></div>
      <div class="dlg-body">${shown.length ? `<div class="choices3">${shown.map((o) => `<div class="lchoice" data-id="${esc(o.id)}"><div class="lc-head">${esc(o.name)}${o.meta && o.meta.hero ? "・主視覺" : ""}<span class="spacer"></span><label style="font:500 11.5px var(--sans);display:flex;gap:4px;align-items:center"><input type="checkbox" class="keep" ${o.error ? "disabled" : ""}>保留</label></div>${o.error ? `<div class="set-empty">沒有做成：${esc(o.error)}</div>` : `<div class="mini">${mini(o.spec)}</div>`}<button class="btn use" ${o.error ? "disabled" : ""}>用這個</button></div>`).join("")}</div>` : `<div class="set-empty">還沒有產生過版面。按「再生一輪」做三個。</div>`}
      <label class="set-label">想要怎麼改（下一輪只重生沒保留的）</label><textarea class="set-input" id="lprompt" style="min-height:64px" placeholder="例如：主視覺大一點，把動態放到右邊"></textarea></div>
      <div class="dlg-foot"><span class="chip">版面只改畫面，資料與功能不變</span><span style="flex:1"></span><button class="ghost" id="cancel">關閉</button><button class="btn" id="again">${ic("refresh")}再生一輪</button></div>`;
    document.body.append(dlg);
    dlg.showModal();
    const close = () => { dlg.close(); dlg.remove(); };
    $("#x", dlg).onclick = close; $("#cancel", dlg).onclick = close;
    dlg.querySelectorAll(".lchoice .keep").forEach((cb) => (cb.onchange = () => cb.closest(".lchoice").classList.toggle("keep", cb.checked)));
    dlg.querySelectorAll(".lchoice .use").forEach((b) => (b.onclick = async () => {
      try { await ChronApi.useLayout(pid, b.closest(".lchoice").dataset.id); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
      close(); select(pid, "dashboard");
    }));
    $("#again", dlg).onclick = async () => {
      const keep = [...dlg.querySelectorAll(".lchoice")].filter((x) => x.querySelector(".keep").checked).map((x) => x.dataset.id);
      let r;
      try { r = await ChronApi.round(pid, keep, $("#lprompt", dlg).value.trim()); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
      close();
      LoreShell.toast(`第 ${r.plan.round} 輪：保留 ${keep.length} 個，重生 ${r.plan.make} 個…`);
      watchJob(r.job, pid);
    };
  }

  // ── start ──
  await ChronApi.init();
  try { [S.projects, S.research] = await Promise.all([ChronApi.projects(), ChronApi.research()]); }
  catch (e) { renderEmptyError($("#main"), `連不上 L-Chron 伺服器：${e.message}`); return; }
  const first = S.projects[0] && S.projects[0].project.id;
  LoreShell.focus({
    area: () => ({ clear: $(".ov-left"), room: $(".ov-right") }),
    doc: () => {
      const cur = S.pid ? S.projects.find((x) => x.project.id === S.pid)?.project : null;
      const selected = !S.pid ? (ChronOverview.view.selected || S.projects[0]?.project.id || "") : "";
      const state = { view: S.view };
      if (selected) state.selected = selected;
      return {
        doc: S.pid || "",
        title: cur ? cur.name : (S.view === "overview" ? "進度總覽" : ""),
        state,
      };
    },
    onTurn: () => {
      if (ChronApi.isDemo()) return;
      if (document.querySelector("dialog[open]") || $("#projMenu:not([hidden])")) return;
      reloadProjects();
    },
  });
  if (qs.has("p") || qs.has("view")) await select(qs.get("p") || first || null, qs.get("view") || "dashboard");
  else await select(null, "overview");
  if (qs.get("create")) openCreate();
  // Non-blocking startup auto-rollup: silently scans bound repos with auto_rollup enabled.
  if (!ChronApi.isDemo() && S.projects.length > 0 && ChronApi.syncGit) {
    ChronApi.syncGit({ force: false }).then((res) => {
      if (res && res.created > 0) {
        LoreShell.toast(`已自動整理 ${res.created} 筆進度`);
        reloadProjects();
      }
    }).catch(() => {});
  }
  // Silent auto-refresh when returning to the L-Chron window (replaces manual refresh button).
  let lastAutoRefresh = Date.now();
  const silentRefresh = () => {
    if (ChronApi.isDemo()) return;
    if (document.hidden || document.querySelector("dialog[open]") || $("#projMenu:not([hidden])")) return;
    const now = Date.now();
    if (now - lastAutoRefresh < 5000) return;
    lastAutoRefresh = now;
    reloadProjects();
  };
  window.addEventListener("focus", silentRefresh);
  document.addEventListener("visibilitychange", () => { if (!document.hidden) silentRefresh(); });
  // a research made or changed on its own page (research-page.js)
  window.addEventListener("lore-research-made", (e) => { S.pid = e.detail; S.view = "dashboard"; reloadProjects(); });
  window.addEventListener("lore-research-closed", () => reloadProjects());
  document.addEventListener("keydown", (e) => {
    if (e.target.closest("input, textarea, select") || document.querySelector("dialog[open]")) return;
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === "/" && S.projects.length) { e.preventDefault(); openAddEntry(S.pid || ChronOverview.view.selected); }
    if (e.key === "n" || e.key === "N") { e.preventDefault(); openCreate(); }
  });
})();
