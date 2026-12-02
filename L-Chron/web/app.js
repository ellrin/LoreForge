// L-Chron page: the left rail (only ＋ at first), the per-project views (dashboard from the
// layout spec, timeline, milestones), the one-sentence input, and the creation flow.
// Draft of the screens (docs/l-chron.md §6–7); data through ChronApi (demo data offline).
(async function () {
  const { esc } = ChronBlocks.util;
  const ic = (n) => icon(n).outerHTML;
  const $ = (s, r = document) => r.querySelector(s);
  const qs = new URLSearchParams(location.search);
  const S = { projects: [], pid: null, view: "dashboard", filter: {} };

  const shell = LoreShell.mount({
    app: "ch", brand: "L/CHRON", host: "#top",
    home: () => select(S.projects[0] && S.projects[0].project.id, "dashboard"),
    keys: [{ label: "記一筆", keys: "/" }, { label: "新增專案", keys: "N" }],
  });
  void shell;

  // ── left rail ──
  const ACTS = [
    { view: "dashboard", icon: "layout", label: "儀表板" },
    { view: "timeline", icon: "calendar", label: "時間軸" },
    { view: "milestones", icon: "target", label: "里程碑" },
    { view: "feed", icon: "news", label: "動態" },
  ];
  function rail() {
    const el = $("#rail");
    el.innerHTML = "";
    el.classList.toggle("empty", !S.projects.length);
    const add = document.createElement("button");
    add.className = "rail-add";
    add.title = "新增專案";
    add.innerHTML = S.projects.length ? `＋<span class="lbl">新增專案</span>` : "＋";
    add.onclick = openCreate;
    el.append(add);
    for (const { project: p, top } of S.projects) {
      const row = document.createElement("div");
      row.className = "proj" + (p.id === S.pid ? " on" : "");
      const pct = top[0] ? top[0].value.pct : 0, C = 2 * Math.PI * 8;
      row.innerHTML = `<span class="pname">${esc(p.name)}</span>
        <svg class="pmini" viewBox="0 0 22 22"><circle cx="11" cy="11" r="8" fill="none" stroke="var(--line)" stroke-width="3"/>
        <circle cx="11" cy="11" r="8" fill="none" stroke="var(--accent)" stroke-width="3" stroke-dasharray="${C}" stroke-dashoffset="${C * (1 - pct / 100)}" transform="rotate(-90 11 11)"/></svg>
        <span class="pacts"></span>`;
      const acts = row.querySelector(".pacts");
      for (const a of ACTS) {
        const b = document.createElement("button");
        b.className = "pact" + (p.id === S.pid && S.view === a.view ? " on" : "");
        b.title = a.label;
        b.innerHTML = ic(a.icon);
        b.onclick = (e) => { e.stopPropagation(); select(p.id, a.view); };
        acts.append(b);
      }
      row.onclick = () => select(p.id, "dashboard");
      el.append(row);
    }
  }

  // ── views ──
  async function select(pid, view, filter) {
    S.pid = pid; S.view = view || "dashboard"; S.filter = filter || {};
    rail();
    const main = $("#main");
    if (!pid) {
      main.innerHTML = `<div class="empty-main"><div><b>還沒有專案</b><br>按左上角的「＋」開始：一件持續在做的事，或一個事件。</div></div>`;
      return;
    }
    const card = S.projects.find((x) => x.project.id === pid);
    const p = card.project;
    const [progress, detail] = await Promise.all([ChronApi.progress(pid), ChronApi.project(pid)]);
    const today = ChronApi.isDemo() ? window.CHRON_DEMO.today : new Date(Date.now() - new Date().getTimezoneOffset() * 6e4).toISOString().slice(0, 10);
    const ctx = { pid, project: p, progress, series: detail.series, milestones: detail.milestones || [], today, api: ChronApi, open: (v, f) => select(pid, v, f) };
    const v = document.createElement("div");
    v.className = "view";
    const title = { dashboard: "", timeline: "時間軸", milestones: "里程碑", feed: "動態" }[S.view];
    v.innerHTML = `<div class="vhead"><h1>${esc(p.name)}</h1>${title ? `<span class="sub">／ ${title}</span>` : ""}<span class="sub">${esc(p.description)}</span><span class="spacer"></span>
      ${S.view === "dashboard" ? `<button class="btn" id="relayout">${ic("layout")}換版面</button>` : ""}</div>`;
    v.append(quickBar(ctx));
    main.innerHTML = "";
    main.append(v);
    if (S.view === "dashboard") {
      const lay = await ChronApi.currentLayout(pid, p.layout);
      ctx.layout = lay;
      const grid = document.createElement("div");
      grid.className = "grid";
      v.append(grid);
      for (const b of lay.spec.blocks) grid.append(await ChronBlocks.render(b, ctx));
      $("#relayout").onclick = () => openLayouts(ctx);
    } else if (S.view === "timeline") {
      const blk = document.createElement("section");
      blk.className = "blk";
      const f = S.filter.milestone ? progress.find((r) => r.milestone === S.filter.milestone) : null;
      blk.innerHTML = `<div class="blk-title"><span class="seg"><button class="on">日</button><button>週</button><button>月</button></span>${f ? `<span class="chip">篩選：${esc(f.title)} ✕</span>` : ""}</div>`;
      v.append(blk);
      ChronTimeline.draw(blk, await ChronApi.timeline(pid, { zoom: "day", ...S.filter }), ctx);
    } else if (S.view === "milestones") {
      const g = document.createElement("div"); g.className = "grid"; v.append(g);
      g.append(await ChronBlocks.render({ type: "milestones", span: 12, show: "pct+status" }, ctx));
    } else if (S.view === "feed") {
      const g = document.createElement("div"); g.className = "grid"; v.append(g);
      const folders = await ChronApi.feedFolders(pid);
      if (!folders.length) g.innerHTML = `<div class="set-empty">還沒有動態。來源設定好之後，抓到的訊息會依資料夾和月份放在這裡。</div>`;
      for (const { folder } of folders) g.append(await ChronBlocks.render({ type: "feed", span: 6, folder, limit: 10 }, ctx));
    }
  }

  // ── one sentence → preview → confirm ──
  function quickBar(ctx) {
    const wrap = document.createElement("div");
    wrap.innerHTML = `<div class="quick">${ic("pen")}<input id="qin" placeholder="記一筆，或加一個里程碑：「今天讀完兩篇論文」「加一個 RL 實驗，月底前」"><span id="qmic"></span><button class="btn" id="qgo">${ic("send")}</button></div><div id="qprev"></div>`;
    const input = wrap.querySelector("#qin");
    if (window.LoreChoices && LoreChoices.mic) { const m = LoreChoices.mic(input, () => go()); if (m) wrap.querySelector("#qmic").append(m); }
    async function go() {
      const text = input.value.trim();
      if (!text) return;
      let pv;
      try { pv = await ChronApi.quick(text, ctx.pid); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
      const a = pv.action;
      const sname = (sid) => ((ctx.series || []).find((x) => x.id === sid) || {}).name || sid;
      const vals = (v) => Object.entries(v || {}).map(([k, n]) => `${esc(sname(k))} ${Array.isArray(n) ? esc(n.join("、")) : "+" + n}`).join("・");
      const what = a.do === "milestone" ? `新里程碑 <b>${esc(a.milestone.title)}</b>${a.milestone.deadline ? "" : "（無期限）"}`
        : a.do === "values" ? `數值 <b>${vals(a.values)}</b>`
        : `紀錄 <b>${esc(a.entry.text)}</b>${Object.keys(a.entry.values || {}).length ? "・" + vals(a.entry.values) : ""}`;
      const day = a.do === "values" ? a.date : a.entry ? a.entry.date : "";
      wrap.querySelector("#qprev").innerHTML = `<div class="preview-card"><span class="what">${esc(ctx.project.name)}・${esc(day)}<br>${what}</span><button class="ghost" id="qno">取消</button><button class="btn" id="qok">${ic("check")}確認</button></div>`;
      wrap.querySelector("#qno").onclick = () => (wrap.querySelector("#qprev").innerHTML = "");
      wrap.querySelector("#qok").onclick = async () => {
        try { await ChronApi.commit(pv); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
        wrap.querySelector("#qprev").innerHTML = ""; input.value = ""; LoreShell.toast("記下了");
        if (!ChronApi.isDemo()) { S.projects = await ChronApi.projects(); select(S.pid, S.view, S.filter); }
      };
    }
    wrap.querySelector("#qgo").onclick = go;
    input.onkeydown = (e) => { if (e.key === "Enter") go(); };
    return wrap;
  }

  // ── creation: starters + form → (questions → draft → layouts) ──
  async function openCreate() {
    const starters = await ChronApi.starters();
    const dlg = document.createElement("dialog");
    dlg.className = "dialog create";
    dlg.innerHTML = `<div class="dlg-head"><b>新增專案</b><span class="steps"><span class="on">1 基本資料</span>›<span>2 補充問題</span>›<span>3 草稿</span>›<span>4 版面</span></span><span style="flex:1"></span><button class="ico" id="x">${ic("x")}</button></div>
      <div class="dlg-body">
        <div class="set-label">從範例開始（可略過）</div>
        <div class="starters">${starters.map((s) => `<button class="starter" data-id="${esc(s.id)}"><span class="st">${esc(s.title)}</span><span class="sb">${esc(s.blurb)}</span></button>`).join("")}<button class="starter blank on" data-id=""><span class="st">從空白開始</span><span class="sb">只填名稱與描述，其他交給模型提議。</span></button></div>
        <div class="form">
          <label>名稱</label><input class="set-input" id="fname" placeholder="例如：一個你想持續記錄的主題">
          <label>一句話說明</label><input class="set-input" id="fsum" placeholder="想達成什麼，或只是想記錄什麼">
          <label>總期限</label><div class="row"><span class="seg"><button class="on">沒有</button><button>有</button></span><input class="set-input" type="date" disabled></div>
          <label>關鍵日期</label><div class="row"><input class="set-input" placeholder="名稱，例如 出發日" style="width:160px"><input class="set-input" type="date"><button class="ghost">${ic("plus")}再加一個</button></div>
          <label class="full">描述（打字或按住說話）</label>
          <textarea class="set-input full" id="fdesc" placeholder="想到什麼就說什麼：要追蹤什麼、多久看一次、哪些資料夾或網站有相關的東西…"></textarea>
        </div>
      </div>
      <div class="dlg-foot"><span class="chip">送出後模型會問 3–5 題選擇題，只問一次</span><span style="flex:1"></span><button class="ghost" id="cancel">取消</button><button class="btn" id="next">下一步</button></div>`;
    document.body.append(dlg);
    dlg.showModal();
    dlg.querySelectorAll(".starter").forEach((b) => (b.onclick = () => {
      dlg.querySelectorAll(".starter").forEach((x) => x.classList.remove("on"));
      b.classList.add("on");
      const s = starters.find((x) => x.id === b.dataset.id);
      if (s) { $("#fname", dlg).value = s.title; $("#fsum", dlg).value = s.blurb; }
    }));
    if (window.LoreChoices && LoreChoices.mic) { const m = LoreChoices.mic($("#fdesc", dlg), () => {}); if (m) $("#fdesc", dlg).after(m); }
    const close = () => { dlg.close(); dlg.remove(); };
    $("#x", dlg).onclick = close; $("#cancel", dlg).onclick = close;
    $("#next", dlg).onclick = () => stepQuestions(dlg, close, readForm(dlg));
    if (qs.get("step") === "2") stepQuestions(dlg, close, readForm(dlg));
  }

  function readForm(dlg) {
    const ins = dlg.querySelectorAll(".form .row input");
    const anchorName = ins[1] ? ins[1].value.trim() : "", anchorDate = ins[2] ? ins[2].value : "";
    return {
      name: $("#fname", dlg).value.trim(), summary: $("#fsum", dlg).value.trim(),
      has_deadline: false, deadline: null,
      anchors: anchorName && anchorDate ? [{ name: anchorName, date: anchorDate }] : [],
      description: $("#fdesc", dlg).value.trim(),
    };
  }

  function setStep(dlg, n) { dlg.querySelectorAll(".steps > span").forEach((s, i) => s.classList.toggle("on", i === n - 1)); }
  function busy(dlg, on, text) { const b = $("#next", dlg); b.disabled = on; if (text) b.textContent = text; }

  async function stepQuestions(dlg, close, form) {
    if (!ChronApi.isDemo() && !form.name) { LoreShell.toast("先填名稱", { err: true }); return; }
    let qsx = [
      { id: "q1", text: "多久看一次這個專案？", options: ["每天", "每週", "有事才看"] },
      { id: "q2", text: "完成度要怎麼算？", options: ["自己勾選或拉", "從卡片熟悉度", "從論文讀懂多少", "不用算，純記錄"] },
      { id: "q3", text: "要不要自動帶入外面的資料？", options: ["要，每天一次", "要，每週一次", "不用"] },
      { id: "q4", text: "首頁最想先看到什麼？", options: ["一張圖看各部分進度", "趨勢圖", "倒數與清單", "最近的紀錄"] },
    ];
    if (!ChronApi.isDemo()) {
      busy(dlg, true, "模型出題中…");
      try { qsx = await ChronApi.questions(form); } catch (e) { busy(dlg, false, "下一步"); LoreShell.toast(e.message, { err: true }); return; }
      busy(dlg, false);
    }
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
    $(".dlg-foot .chip", dlg).textContent = "送出後產生專案草稿：里程碑、數值、來源";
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
    let draft = null;
    if (!ChronApi.isDemo()) {
      busy(dlg, true, "產生草稿中…");
      try { draft = await ChronApi.draft(intake); } catch (e) { busy(dlg, false, "產生草稿"); LoreShell.toast(e.message, { err: true }); return; }
      busy(dlg, false);
    }
    setStep(dlg, 3);
    const dl = (m) => !m.deadline ? "無期限" : m.deadline.kind === "date" ? "期限 " + m.deadline.date : `${m.deadline.anchor}${m.deadline.offset_days ? (m.deadline.offset_days < 0 ? "前 " : "後 ") + Math.abs(m.deadline.offset_days) + " 天" : ""}`;
    const kindName = { manual: "手動", checklist: "勾選", counter: "計數", series_goal: "數值目標", children: "子項加權", brain: "卡片熟悉度", reader: "論文讀懂", folder: "資料夾" };
    const sched = (x) => ({ manual: "手動", daily: `每天 ${(x.at || "").slice(0, 5)}`, hours: `每 ${x.hours} 小時`, weekly: `每週 ${"一二三四五六日"[x.weekday] || ""} ${(x.at || "").slice(0, 5)}` })[x.every] || "";
    let rows;
    if (draft) {
      const depth = {};
      for (const m of draft.milestones) depth[m.id] = m.parent ? (depth[m.parent] ?? 0) + 1 : 0;
      rows = [
        ...draft.milestones.map((m) => ["里程碑", "　".repeat(depth[m.id]) + `${m.title}（${kindName[m.progress.kind] || m.progress.kind}・${dl(m)}）`, "可改"]),
        ...draft.series.map((x) => ["數值", `${x.name}${x.unit ? "（" + x.unit + "）" : ""}`, "可改"]),
        ...draft.sources.map((x) => ["來源", `${x.name}・${sched(x.schedule)}・存到「${x.folder}」${x.url ? "・" + x.url : ""}`, "會連網"]),
        ...draft.reminders.map((x) => ["提醒", x.text || x.when, "可改"]),
      ];
    } else {
      rows = [["里程碑", "主要目標（有期限・子項加權）", "可改"], ["里程碑", "　第一階段 ・ 期限：目標日前 120 天", "可改"], ["里程碑", "　　2000 個字（計數）", "可改"],
        ["數值", "背了幾個字（每週合計）", "可改"], ["來源", "每天 08:00 一個 RSS（只留兩三句摘要）・連到 1 個網站", "會連網"], ["提醒", "每天 21:30 問今天做了什麼", "可改"]];
    }
    const newTags = draft ? draft.new_tags : ["self-study"];
    $(".dlg-body", dlg).innerHTML = `<div class="set-label">專案草稿：每一項都可以刪、改、加；確認後才建立</div>` + rows.map(([k, t, n]) => `<div class="set-row" style="border-top:1px solid var(--line);padding:6px 0"><span class="chip">${k}</span><span style="flex:1">${esc(t)}</span><span class="chip">${n}</span><button class="ico">${ic("trash")}</button></div>`).join("") +
      (newTags.length ? `<div class="set-row"><span class="chip">新標籤</span><span style="color:var(--muted);font-size:12.5px">${newTags.map((t) => "「" + esc(t) + "」").join("")}不在既有標籤裡，要新增嗎？</span><button class="ghost">新增</button><button class="ghost">改用既有的</button></div>` : "");
    $(".dlg-foot .chip", dlg).textContent = "建立後在背景產生 3 個版面";
    $("#next", dlg).textContent = "建立";
    $("#next", dlg).onclick = async () => {
      if (!draft) { close(); LoreShell.toast("專案建立了，版面在背景產生中…"); return; }
      let p;
      try { p = await ChronApi.create(intake.form, draft); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
      close();
      S.projects = await ChronApi.projects();
      select(p.id, "dashboard");
      LoreShell.toast("專案建立了，版面在背景產生中…");
      ChronApi.round(p.id, [], "").then((r) => r && watchJob(r.job, p.id)).catch((e) => LoreShell.toast(e.message, { err: true }));
    };
  }

  // ── layout rounds: three choices, keep some, prompt → next round (docs/l-chron.md §7) ──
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
    const demo = ChronApi.isDemo();
    let shown = [];
    if (demo) {
      shown = [
        { id: "A", name: "主視覺＋拉線", spec: { blocks: [{ type: "hero", span: 8 }, { type: "milestones", span: 4 }, { span: 6 }, { span: 6 }, { span: 12 }] }, keep: true },
        { id: "B", name: "里程碑樹＋趨勢", spec: { blocks: [{ span: 7 }, { span: 5 }, { span: 12 }, { span: 6 }, { span: 6 }] }, keep: true },
        { id: "D", name: "時間軸為主", spec: { blocks: [{ span: 12 }, { span: 4 }, { span: 4 }, { span: 4 }, { span: 12 }] } },
      ];
    } else {
      const all = await ChronApi.layouts(pid);
      const last = all.reduce((m, x) => Math.max(m, x.round), 0);
      const metas = all.filter((x) => x.round === last && last > 0);
      shown = await Promise.all(metas.map(async (m, i) => ({ id: m.id, name: "ABCDEFGH"[i] || m.id, meta: m, error: m.error, spec: m.error ? null : (await ChronApi.layout(pid, m.id)).spec })));
    }
    const round = demo ? 2 : shown[0] ? shown[0].meta.round : 0;
    const dlg = document.createElement("dialog");
    dlg.className = "dialog create";
    dlg.innerHTML = `<div class="dlg-head"><b>換版面</b><span class="chip">${round ? "第 " + round + " 輪" : "還沒有版面"}</span><span style="flex:1"></span><button class="ico" id="x">${ic("x")}</button></div>
      <div class="dlg-body">${shown.length ? `<div class="choices3">${shown.map((o) => `<div class="lchoice${o.keep ? " keep" : ""}" data-id="${esc(o.id)}"><div class="lc-head">${esc(o.name)}${o.meta && o.meta.hero ? "・主視覺" : ""}<span class="spacer"></span><label style="font:500 11.5px var(--sans);display:flex;gap:4px;align-items:center"><input type="checkbox" class="keep" ${o.keep ? "checked" : ""} ${o.error ? "disabled" : ""}>保留</label></div>${o.error ? `<div class="set-empty">沒有做成：${esc(o.error)}</div>` : `<div class="mini">${mini(o.spec)}</div>`}<button class="btn use" ${o.error ? "disabled" : ""}>用這個</button></div>`).join("")}</div>` : `<div class="set-empty">還沒有產生過版面。按「再生一輪」做三個。</div>`}
      <label class="set-label">想要怎麼改（下一輪只重生沒保留的）</label><textarea class="set-input" id="lprompt" style="min-height:64px" placeholder="例如：主視覺大一點，把動態放到右邊"></textarea></div>
      <div class="dlg-foot"><span class="chip">版面只改畫面，資料與功能不變</span><span style="flex:1"></span><button class="ghost" id="cancel">關閉</button><button class="btn" id="again">${ic("refresh")}再生一輪</button></div>`;
    document.body.append(dlg);
    dlg.showModal();
    const close = () => { dlg.close(); dlg.remove(); };
    $("#x", dlg).onclick = close; $("#cancel", dlg).onclick = close;
    dlg.querySelectorAll(".lchoice .keep").forEach((cb) => (cb.onchange = () => cb.closest(".lchoice").classList.toggle("keep", cb.checked)));
    dlg.querySelectorAll(".lchoice .use").forEach((b) => (b.onclick = async () => {
      if (demo) return close();
      try { await ChronApi.useLayout(pid, b.closest(".lchoice").dataset.id); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
      close(); select(pid, "dashboard");
    }));
    $("#again", dlg).onclick = async () => {
      if (demo) return close();
      const keep = [...dlg.querySelectorAll(".lchoice")].filter((x) => x.querySelector(".keep").checked).map((x) => x.dataset.id);
      let r;
      try { r = await ChronApi.round(pid, keep, $("#lprompt", dlg).value.trim()); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
      close();
      LoreShell.toast(`第 ${r.plan.round} 輪：保留 ${keep.length} 個，重生 ${r.plan.make} 個…`);
      watchJob(r.job, pid);
    };
  }

  // ── start ──
  S.projects = qs.get("empty") ? [] : await ChronApi.projects();
  const first = S.projects[0] && S.projects[0].project.id;
  await select(qs.get("p") || first || null, qs.get("view") || "dashboard");
  if (qs.get("create")) openCreate();
  if (qs.get("layouts")) openLayouts({});
  document.addEventListener("keydown", (e) => {
    if (e.target.closest("input, textarea")) return;
    if (e.key === "/") { e.preventDefault(); const i = $("#qin"); if (i) i.focus(); }
    if (e.key === "n" || e.key === "N") openCreate();
  });
})();
