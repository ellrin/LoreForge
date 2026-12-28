// L-Chron page: floating HUD rail, ambient telemetry stage, per-project views (dashboard from
// layout spec, timeline, milestones, feed, sources, settings), one-sentence command input, and
// the creation flow. Data only through ChronApi (demo data only with `?demo` in the URL).
(async function () {
  const { esc } = ChronBlocks.util;
  const ic = (n) => icon(n).outerHTML;
  const $ = (s, r = document) => r.querySelector(s);
  const qs = new URLSearchParams(location.search);
  const S = { projects: [], pid: null, view: "dashboard", filter: {}, settings: null, collapsed: false, research: new Set() };

  LoreShell.mount({
    app: "ch", brand: "L/CHRON", host: "#top",
    home: () => home(),
    keys: [{ label: "記一筆", keys: "/" }, { label: "新增專案", keys: "N" }],
  });

  // ── ambient telemetry backdrop (L-Shelf lback DNA: static, repainted only on resize / theme) ──
  function parseCol(str) {
    const cv = document.createElement("canvas");
    cv.width = cv.height = 1;
    const x = cv.getContext("2d");
    x.fillStyle = str || "#888";
    x.fillRect(0, 0, 1, 1);
    return x.getImageData(0, 0, 1, 1).data;
  }
  const rgba = (d, a) => `rgba(${d[0]},${d[1]},${d[2]},${a})`;
  function paintAmb() {
    const cv = $("#amb");
    if (!cv) return;
    const W = innerWidth, H = innerHeight;
    const scale = Math.min(2, devicePixelRatio || 1) * 0.5;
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
    const cx = W * 0.56, cy = H * 0.34, R = Math.min(W, H) * 0.34;
    const k = light ? 0.55 : 1;

    // soft central ambient lift
    let g = c.createRadialGradient(cx, cy, 0, cx, cy, Math.max(W, H) * 0.68);
    g.addColorStop(0, rgba(surf, 0.34 * k));
    g.addColorStop(1, rgba(surf, 0));
    c.fillStyle = g;
    c.fillRect(0, 0, W, H);

    // accent-2 orbital halo (signature L-Shelf glow)
    g = c.createRadialGradient(cx, cy, R * 0.55, cx, cy, R * 1.45);
    g.addColorStop(0, rgba(a2, 0));
    g.addColorStop(0.42, rgba(a2, 0.085 * k));
    g.addColorStop(1, rgba(a2, 0));
    c.fillStyle = g;
    c.fillRect(0, 0, W, H);

    // secondary warm/accent counter-glow bottom-right
    g = c.createRadialGradient(W * 0.88, H * 0.82, 0, W * 0.88, H * 0.82, Math.min(W, H) * 0.45);
    g.addColorStop(0, rgba(a1, 0.055 * k));
    g.addColorStop(1, rgba(a1, 0));
    c.fillStyle = g;
    c.fillRect(0, 0, W, H);

    // subtle radial distance rays
    c.lineWidth = 1;
    for (let i = 0; i < 32; i++) {
      const ang = (i / 32) * Math.PI * 2 + 0.09;
      const r0 = R * (1.25 + 0.28 * ((i * 7) % 5) / 4), r1 = Math.max(W, H);
      const ray = c.createLinearGradient(cx + Math.cos(ang) * r0, cy + Math.sin(ang) * r0, cx + Math.cos(ang) * r1, cy + Math.sin(ang) * r1);
      ray.addColorStop(0, rgba(wire, 0));
      ray.addColorStop(0.28, rgba(wire, (light ? 0.22 : 0.16) * (i % 3 ? 0.55 : 1)));
      ray.addColorStop(1, rgba(wire, 0));
      c.strokeStyle = ray;
      c.beginPath();
      c.moveTo(cx + Math.cos(ang) * r0, cy + Math.sin(ang) * r0);
      c.lineTo(cx + Math.cos(ang) * r1, cy + Math.sin(ang) * r1);
      c.stroke();
    }

    // faint orbital guide ring
    c.strokeStyle = rgba(a2, light ? 0.14 : 0.12);
    c.setLineDash([4, 8]);
    c.beginPath();
    c.arc(cx, cy, R * 1.12, 0, Math.PI * 2);
    c.stroke();
    c.setLineDash([]);
  }
  paintAmb();
  window.addEventListener("resize", paintAmb);
  new MutationObserver(paintAmb).observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-mode"] });

  // ── left floating frosted rail ──
  const ACTS = [
    { view: "dashboard", icon: "layout", label: "儀表板" },
    { view: "timeline", icon: "calendar", label: "時間軸" },
    { view: "milestones", icon: "target", label: "里程碑" },
    { view: "feed", icon: "news", label: "動態" },
    { view: "sources", icon: "link", label: "來源" },
    { view: "settings", icon: "gear", label: "設定" },
  ];

  let closeOverview = null;
  let generation = 0;
  let compactHome = true;
  async function home() {
    const token = ++generation;
    try {
      const projects = await ChronApi.projects();
      if (generation !== token) return;
      S.projects = projects;
      return select(null, "overview");
    } catch (e) {
      if (generation === token) LoreShell.toast(e.message, {err:true});
    }
  }
  function rail() {
    const el = $("#rail");
    el.innerHTML = "";
    const empty = !S.projects.length;
    const overview = S.view === "overview" && !empty;
    const collapsed = overview ? compactHome : S.collapsed;
    el.classList.toggle("empty", empty);
    el.classList.toggle("collapsed", !empty && collapsed);

    const topRow = document.createElement("div");
    topRow.className = "rail-top";
    const add = document.createElement("button");
    add.className = "rail-add";
    add.title = "新增專案 (N)";
    add.innerHTML = empty || collapsed ? "＋" : `＋<span class="lbl">新增專案</span>`;
    add.onclick = openCreate;
    const tog = document.createElement("button");
    tog.className = "rail-toggle";
    tog.title = collapsed ? "展開側欄" : "收合側欄";
    tog.setAttribute("aria-label", "切換側欄");
    tog.innerHTML = ic("panelLeft");
    tog.onclick = () => { if (overview) compactHome = !compactHome; else S.collapsed = !S.collapsed; rail(); };
    topRow.append(add, tog);
    el.append(topRow);

    if (!empty) {
      const back = document.createElement("button");
      back.className = "rail-home";
      back.title = "進度總覽";
      back.innerHTML = ic("layout") + "<span>進度總覽</span>";
      back.onclick = () => home();
      el.append(back);
    }
    if (overview && collapsed) {
      for (const a of ACTS.slice(1)) {
        const button = document.createElement("button");
        button.className = "ov-nav";
        button.title = a.label;
        button.setAttribute("aria-label", a.label);
        button.innerHTML = ic(a.icon);
        button.onclick = () => select($(".ov-destination").value, a.view);
        el.append(button);
      }
      return;
    }
    for (const { project: p, top, today, overview: summary } of S.projects) {
      const row = document.createElement("div");
      row.className = "proj" + (p.id === S.pid ? " on" : "");
      row.title = p.name;
      const hasProgress = summary?.pct != null;
      const pct = hasProgress ? Math.round(summary.pct) : null;
      const C = 2 * Math.PI * 12;
      const behind = (today && today.behind) || (top || []).filter((r) => r.value && r.value.state === "behind").length;
      const overdue = (top || []).filter((r) => r.value && r.value.state === "overdue").length;
      const dotCls = overdue ? "err" : behind ? "warn" : hasProgress && pct >= 80 ? "ok" : "";
      const subText = overdue ? `${overdue} 逾期` : behind ? `${behind} 落後` : hasProgress ? `${pct}%` : "";
      row.innerHTML = `<span class="porb">
          <svg viewBox="0 0 34 34">
            <circle class="p-outer" cx="17" cy="17" r="15.5" fill="none" stroke-width="0.9"/>
            <circle class="p-track" cx="17" cy="17" r="12" fill="none" stroke-width="2.4"/>
            <circle class="p-val" cx="17" cy="17" r="12" fill="none" stroke-width="2.4" stroke-dasharray="${C}" stroke-dashoffset="${C * (1 - (hasProgress ? pct : 0) / 100)}" transform="rotate(-90 17 17)"/>
          </svg>
          <span class="p-pct">${hasProgress ? pct : "•"}</span>
        </span>
        <span class="pinfo">
          <span class="pname">${esc(p.name)}</span>
          ${subText ? `<span class="psub"><i class="pdot ${dotCls}"></i>${esc(subText)}</span>` : ""}
        </span>`;
      row.onclick = () => select(p.id, "dashboard");
      el.append(row);
    }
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
    S.pid = pid; S.view = view || "dashboard"; S.filter = filter || {};
    rail();
    const main = $("#main");
    const overview = S.view === "overview" && S.projects.length > 0;
    $("#chron").classList.toggle("overview", overview);
    main.classList.toggle("ov-main", overview);
    main.scrollTop = 0;
    if (overview) {
      closeOverview = ChronOverview.show(main, S.projects, select, quickBar, reloadProjects);
      LoreShell.focus.now();
      return;
    }
    if (!pid) {
      main.innerHTML = `<div class="empty-main"><div><b>還沒有專案</b><br>按左上角的「＋」開始：一件持續在做的事，或一個事件。</div></div>`;
      return;
    }
    let progress, detail;
    try {
      if (!S.settings) S.settings = await ChronApi.settings().catch(() => ({}));
      [progress, detail] = await Promise.all([ChronApi.progress(pid), ChronApi.project(pid)]);
    } catch (e) { main.innerHTML = `<div class="empty-main"><div>讀不到這個專案：${esc(e.message)}</div></div>`; return; }
    const p = detail.project;
    const mtitle = Object.fromEntries([...(detail.milestones || []).map((m) => [m.id, m.title]), ...progress.map((r) => [r.milestone, r.title])]);
    const stitle = Object.fromEntries((detail.series || []).map((s) => [s.id, s.name]));
    const ctx = {
      pid, project: p, progress, series: detail.series || [], milestones: detail.milestones || [], reminders: detail.reminders || [],
      today: ChronApi.today(), api: ChronApi, view: S.view, filter: S.filter,
      open: (v, f) => select(pid, v, f), reloadProjects,
      sname: (id) => stitle[id] || id, mname: (id) => mtitle[id] || id,
    };

    const v = document.createElement("div");
    v.className = "view";
    const viewLabel = { dashboard: "", timeline: "時間軸", milestones: "里程碑", feed: "動態", sources: "來源", settings: "設定" }[S.view];
    const anchorsHtml = (p.anchor || []).map((a) => `<span class="lab rg0">${esc(a.name)} ${esc(a.date)}</span>`).join("");
    const isResearch = S.research.has(pid);
    const tabsHtml = (isResearch ? `<button class="vtab" id="toResearch" title="研究的七站">${ic("target")}<span>研究</span></button>` : "") + ACTS.map((a) => `<button class="vtab${S.view === a.view ? " on" : ""}" data-view="${a.view}" title="${a.label}">${ic(a.icon)}<span>${a.label}</span></button>`).join("");

    v.innerHTML = `<header class="vhead">
        <div class="vhead-readout">
          <h1>${esc(p.name)}</h1>
          ${viewLabel ? `<span class="vmode">／ ${viewLabel}</span>` : ""}
          <div class="vhead-tags">${anchorsHtml}</div>
        </div>
        <div class="vhead-controls">
          <nav class="vtabs" aria-label="檢視切換">${tabsHtml}</nav>
          ${S.view === "dashboard" ? `<button class="hud-btn" id="relayout">${ic("layout")}換版面</button>` : ""}
        </div>
      </header>`;

    v.querySelectorAll(".vtab[data-view]").forEach((b) => (b.onclick = () => select(pid, b.dataset.view)));
    v.querySelector("#toResearch")?.addEventListener("click", () => LoreResearch.show(pid));
    v.append(quickBar(ctx));
    if (S.settings && S.settings.schedule === "missing") {
      const h = document.createElement("div");
      h.className = "sched-hint";
      h.textContent = "排程未安裝：執行 scripts/install-chron-schedule.sh，來源才會自動更新";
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
      blk.querySelectorAll(".seg button").forEach((b) => (b.onclick = () => select(pid, "timeline", { ...S.filter, zoom: b.dataset.z })));
      const x = blk.querySelector(".chip-x");
      if (x) x.onclick = () => select(pid, "timeline", { zoom });
      v.append(blk);
      const q = { zoom };
      if (f) q.milestone = f;
      if (date) q.from = q.to = date;
      try {
        ChronTimeline.draw(blk, await ChronApi.timeline(pid, q), ctx, { zoom, expand: !!date });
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

  // ── one sentence → preview (+ up to 3 Brain cards) → confirm ──
  function quickBar(ctx) {
    const wrap = document.createElement("div");
    wrap.className = "quick-wrap";
    wrap.innerHTML = `<div class="quick">${ic("pen")}<input id="qin" placeholder="記一筆或新增里程碑…"><span class="kbd">/</span><span id="qmic"></span><button class="qsend" id="qgo" aria-label="送出">${ic("send")}</button></div><div id="qprev"></div>`;
    const input = wrap.querySelector("#qin");
    if (window.LoreChoices && LoreChoices.mic) { const m = LoreChoices.mic(input, () => go()); if (m) wrap.querySelector("#qmic").append(m); }
    async function go() {
      const text = input.value.trim(), send = wrap.querySelector("#qgo"), box = wrap.querySelector("#qprev");
      if (!text || send.disabled) return;
      // the reading takes seconds: say so, take no second press, and let him stop it
      let stopped = false, pv;
      send.disabled = input.readOnly = true;
      const over = () => { send.disabled = input.readOnly = false; };
      box.innerHTML = `<div class="preview-card" role="status"><span class="what">整理中…</span><button class="ghost" id="qstop">取消</button></div>`;
      box.querySelector("#qstop").onclick = () => { stopped = true; box.innerHTML = ""; over(); input.focus(); };
      try { pv = await ChronApi.quick(text, ctx.pid); } catch (e) { if (!stopped) { box.innerHTML = ""; over(); LoreShell.toast(e.message, { err: true }); } return; }
      if (stopped) return;
      box.innerHTML = ""; over();
      const destination = S.projects.find(item => item.project.id === pv.project);
      if (!destination) { LoreShell.toast("請重新選取專案", { err: true }); return; }
      const a = pv.action;
      const vals = (v) => Object.entries(v || {}).map(([k, n]) => `${esc(ctx.sname(k))} ${Array.isArray(n) ? esc(n.join("、")) : "+" + n}`).join("・");
      const what = a.do === "milestone" ? `新里程碑 <b>${esc(a.milestone.title)}</b>${a.milestone.deadline ? "" : "（無期限）"}`
        : a.do === "values" ? `數值 <b>${vals(a.values)}</b>`
        : `紀錄 <b>${esc(a.entry.text)}</b>${Object.keys(a.entry.values || {}).length ? "・" + vals(a.entry.values) : ""}`;
      const day = a.do === "values" ? a.date : a.entry ? a.entry.date : "";
      const prev = wrap.querySelector("#qprev");
      prev.innerHTML = `<div class="preview-card"><span class="what"><span class="lab rg0">${esc(destination.project.name)}</span> <span style="font:500 11px var(--mono);color:var(--faint)">${esc(day)}</span><br>${what}<span class="sugg" id="qsug"></span></span><button class="ghost" id="qno">取消</button><button class="btn" id="qok">${ic("check")}確認</button></div>`;
      const used = new Set();
      if (a.do === "entry") {
        ChronApi.suggest(a.entry.text, a.entry.tags || []).then((cards) => {
          const box = prev.querySelector("#qsug");
          if (!box) return;
          for (const c of (cards || []).slice(0, 3)) {
            const chip = document.createElement("button");
            chip.className = "chip sug"; chip.title = c.url;
            chip.textContent = c.title;
            chip.onclick = () => {
              a.entry.refs = a.entry.refs || [];
              if (used.has(c.url)) { used.delete(c.url); a.entry.refs = a.entry.refs.filter((u) => u !== c.url); chip.classList.remove("on"); }
              else { used.add(c.url); a.entry.refs.push(c.url); chip.classList.add("on"); }
            };
            box.append(chip);
          }
        }).catch(() => { /* suggestions are optional */ });
      }
      prev.querySelector("#qno").onclick = () => (prev.innerHTML = "");
      prev.querySelector("#qok").onclick = async () => {
        try { await ChronApi.commit(pv); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
        if (used.size) ChronApi.suggestUsed([...used]).catch(() => {});
        prev.innerHTML = ""; input.value = ""; LoreShell.toast("記下了");
        reloadProjects();
      };
    }
    wrap.querySelector("#qgo").onclick = go;
    input.onkeydown = (e) => { if (e.key === "Enter") go(); };
    return wrap;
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
  catch (e) { $("#main").innerHTML = `<div class="empty-main"><div>連不上 L-Chron 伺服器：${esc(e.message)}</div></div>`; return; }
  const first = S.projects[0] && S.projects[0].project.id;
  LoreShell.focus({
    area: () => ({ clear: $(".ov-left"), room: $(".ov-right") }),
    doc: () => ({ doc: S.pid || "", title: "", state: { view: S.view } }),
  });
  if (qs.has("p") || qs.has("view")) await select(qs.get("p") || first || null, qs.get("view") || "dashboard");
  else await select(null,"overview");
  if (qs.get("create")) openCreate();
  // a research made or changed on its own page (research-page.js)
  window.addEventListener("lore-research-made", (e) => { S.pid = e.detail; S.view = "dashboard"; reloadProjects(); });
  window.addEventListener("lore-research-closed", () => reloadProjects());
  document.addEventListener("keydown", (e) => {
    if (e.target.closest("input, textarea")) return;
    if (e.key === "/") { e.preventDefault(); const i = $("#qin"); if (i) i.focus(); }
    if (e.key === "n" || e.key === "N") openCreate();
  });
})();
