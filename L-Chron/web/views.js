// Two project screens: the source editor (「來源」) and project settings (anchor dates).
// Both read and write only through ChronApi.
window.ChronViews = (function () {
  const { esc } = ChronBlocks.util;
  const ic = (n) => icon(n).outerHTML;
  const newId = (prefix) => prefix + Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
  const t = (s) => (s ? s.replace("T", " ").slice(5, 16) : "—");
  const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];
  const hhmm = (s) => (s || "08:00").slice(0, 5);

  const schedText = (x) => ({ manual: "手動", daily: `每天 ${hhmm(x.at)}`, hours: `每 ${x.hours} 小時`, weekly: `每週${WEEKDAYS[x.weekday] || ""} ${hhmm(x.at)}` })[x.every] || "";
  const kindText = { feed: "RSS／Atom", page: "網頁", search: "搜尋", local: "本機資料夾", lore: "Lore", import: "匯入" };

  // ── sources ──
  async function sources(el, ctx) {
    el.innerHTML = "";
    const rows = await ctx.api.sources(ctx.pid);
    const defs = rows.map((r) => r.source);
    const folders = [...new Set(defs.map((d) => d.folder))];
    const blk = document.createElement("section");
    blk.className = "blk";
    blk.innerHTML = `<div class="blk-title">來源<span class="more" id="addsrc">＋ 新增來源</span></div>`;
    const body = document.createElement("div");
    blk.append(body);
    if (!rows.length) body.innerHTML = `<div class="set-empty">還沒有來源。新增後，抓到的訊息會依資料夾和月份放在「動態」，數字會進數值。</div>`;
    for (const { source: s, last, next } of rows) {
      const url = s.url || s.query || s.path || "";
      const row = document.createElement("div");
      row.className = "feed-item src-row";
      row.innerHTML = `<span class="ft">${esc(s.name)}${s.paused ? "（暫停）" : ""} <span class="chip">${esc(kindText[s.kind] || s.kind)}</span></span>
        <span class="fm">${esc(url)}</span>
        <span class="fm">存到「${esc(s.folder)}」・${esc(schedText(s.schedule))}・上次 ${last ? t(last.started) + `・新 ${last.new_items} 則` + (last.errors.length ? "・有錯誤" : "") : "—"}・下次 ${t(next)}</span>
        <span class="src-act"><button class="btn small" data-a="run">${ic("refresh")}立刻抓</button><button class="btn small" data-a="edit">編輯</button><button class="ghost" data-a="del">${ic("trash")}</button></span>`;
      row.querySelector('[data-a="run"]').onclick = async (ev) => {
        const b = ev.currentTarget; b.disabled = true;
        try {
          const r = await ctx.api.runSource(ctx.pid, s.id);
          LoreShell.toast(`抓到 ${r.new_items} 則新的${r.points ? "、" + r.points + " 個數值" : ""}${r.errors.length ? "；有錯誤：" + r.errors[0] : ""}`, r.errors.length ? { err: true } : undefined);
        } catch (e) { LoreShell.toast(e.message, { err: true }); }
        ctx.open("sources");
      };
      row.querySelector('[data-a="edit"]').onclick = () => edit(s);
      row.querySelector('[data-a="del"]').onclick = async (e) => {
        // not confirm(): in the Mac app it returns a promise, so the source went without asking
        if (!(await LoreShell.ask(e.currentTarget, `刪除來源「${s.name}」？已抓到的動態會留著。`, [{ label: "取消", value: null }, { label: "刪除", value: true, danger: true }]))) return;
        try { await ctx.api.putSources(ctx.pid, defs.filter((d) => d.id !== s.id)); } catch (e) { LoreShell.toast(e.message, { err: true }); }
        ctx.open("sources");
      };
      body.append(row);
    }
    blk.querySelector("#addsrc").onclick = () => edit(null);
    el.append(blk);

    function edit(src) {
      const isNew = !src;
      const cur = src || { id: newId("src_"), name: "", kind: "feed", url: "", folder: "", schedule: { every: "daily", at: "08:00:00" }, outputs: { feed: true, series: null }, paused: false, tags: [] };
      const kind = cur.kind === "page" ? "page" : "feed";
      const dlg = document.createElement("dialog");
      dlg.className = "dialog small";
      dlg.innerHTML = `<div class="dlg-head"><b>${isNew ? "新增來源" : "編輯來源"}</b><span style="flex:1"></span><button class="ico" id="x">${ic("x")}</button></div>
        <div class="dlg-body"><div class="form">
          <label>名稱</label><input class="set-input" id="sname" value="${esc(cur.name)}">
          <label>種類</label><span class="seg" id="skind"><button data-k="feed" aria-pressed="${kind === "feed"}">RSS／Atom</button><button data-k="page" aria-pressed="${kind === "page"}">網頁</button></span>
          <label>網址</label><input class="set-input" id="surl" value="${esc(cur.url || "")}" placeholder="https://">
          <div class="full" id="pagebox" hidden>
            <div class="form"><label>要抓什麼</label><input class="set-input" id="swant" placeholder="例如：收盤價">
            <label></label><span class="row"><button class="btn small" id="sample">抓樣本</button><span id="sres" class="chip" hidden></span><button class="btn small primary" id="sok" hidden>值是對的</button></span></div>
            <label class="check full" id="mkseriesrow"><input type="checkbox" id="mkseries" ${cur.outputs && cur.outputs.series ? "checked disabled" : "checked"}> 同時建立一個數值（Number），每次抓到就記一點</label>
          </div>
          <label>資料夾</label><input class="set-input" id="sfolder" list="sfolders" value="${esc(cur.folder)}"><datalist id="sfolders">${folders.map((f) => `<option value="${esc(f)}">`).join("")}</datalist>
          <label>排程</label><span class="row"><select class="set-input" id="severy"><option value="manual">手動</option><option value="daily">每天</option><option value="weekly">每週</option></select>
            <select class="set-input" id="sweekday">${WEEKDAYS.map((w, i) => `<option value="${i}">週${w}</option>`).join("")}</select><input class="set-input" type="time" id="sat" value="${hhmm(cur.schedule.at)}"></span>
          <label>暫停</label><label class="check"><input type="checkbox" id="spaused" ${cur.paused ? "checked" : ""}> 暫時不抓</label>
        </div></div>
        <div class="dlg-foot"><span style="flex:1"></span><button class="ghost" id="cancel">取消</button><button class="btn primary" id="save">儲存</button></div>`;
      document.body.append(dlg);
      dlg.showModal();
      const $ = (s) => dlg.querySelector(s);
      let k = kind, rule = cur.rule || null, confirmed = !!(cur.rule && cur.rule.sample);
      const every = cur.schedule.every === "daily" || cur.schedule.every === "weekly" ? cur.schedule.every : cur.schedule.every === "manual" ? "manual" : "daily";
      $("#severy").value = every;
      $("#sweekday").value = String(cur.schedule.weekday || 0);
      const sync = () => {
        $("#pagebox").hidden = k !== "page";
        $("#sweekday").hidden = $("#severy").value !== "weekly";
        $("#sat").hidden = $("#severy").value === "manual";
        if (confirmed && rule) { $("#sres").hidden = false; $("#sres").textContent = "已確認：" + rule.sample; }
      };
      $("#skind").querySelectorAll("button").forEach((b) => (b.onclick = () => {
        k = b.dataset.k;
        $("#skind").querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
        sync();
      }));
      $("#severy").onchange = sync;
      sync();
      const close = () => { dlg.close(); dlg.remove(); };
      $("#x").onclick = close; $("#cancel").onclick = close;
      let sampleValue = null;
      $("#sample").onclick = async () => {
        const url = $("#surl").value.trim(), want = $("#swant").value.trim();
        if (!url || !want) { LoreShell.toast("先填網址和要抓什麼", { err: true }); return; }
        const b = $("#sample"); b.disabled = true; b.textContent = "抓取中…";
        try {
          const r = await ctx.api.extract(url, want);
          rule = r.rule; sampleValue = String(r.value);
          confirmed = false;
          $("#sres").hidden = false; $("#sres").textContent = "抓到：" + sampleValue;
          $("#sok").hidden = false;
        } catch (e) { LoreShell.toast(e.message, { err: true }); }
        b.disabled = false; b.textContent = "抓樣本";
      };
      $("#sok").onclick = () => {
        rule = { ...rule, sample: sampleValue, broken: false }; confirmed = true;
        $("#sok").hidden = true; $("#sres").textContent = "已確認：" + sampleValue;
      };
      $("#save").onclick = async () => {
        const name = $("#sname").value.trim(), folder = $("#sfolder").value.trim(), url = $("#surl").value.trim();
        if (!name || !folder || !url) { LoreShell.toast("名稱、網址、資料夾都要填", { err: true }); return; }
        if (k === "page" && !confirmed) { LoreShell.toast("網頁來源要先「抓樣本」並確認值", { err: true }); return; }
        const ev = $("#severy").value, at = ($("#sat").value || "08:00") + ":00";
        const schedule = ev === "manual" ? { every: "manual" } : ev === "daily" ? { every: "daily", at } : { every: "weekly", weekday: +$("#sweekday").value, at };
        const next = { ...cur, name, folder, url, schedule, paused: $("#spaused").checked, kind: k };
        if (k === "page") next.rule = rule; else delete next.rule;
        try {
          if (k === "page" && $("#mkseries").checked && !$("#mkseries").disabled) {
            const sid = newId("s_");
            const defs = [...(ctx.series || []), { id: sid, name: $("#swant").value.trim() || name, unit: "", kind: "number", period: "day", aggregate: "last", tags: [] }];
            await ctx.api.putSeries(ctx.pid, defs);
            next.outputs = { feed: false, series: sid };
          }
          await ctx.api.putSources(ctx.pid, isNew ? [...defs, next] : defs.map((d) => (d.id === cur.id ? next : d)));
        } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
        close();
        ctx.open("sources");
      };
    }
  }

  // ── project settings: anchor dates ──
  async function settings(el, ctx) {
    el.innerHTML = "";
    const p = ctx.project;
    const blk = document.createElement("section");
    blk.className = "blk";
    blk.innerHTML = `<div class="blk-title">關鍵日期</div>`;
    const body = document.createElement("div");
    blk.append(body);
    // Keep this preference with its project. Re-read before PUT so a recent
    // anchor shift or layout selection isn't overwritten by the open settings view.
    const category = document.createElement("section");
    category.className = "blk";
    category.innerHTML = `<div class="blk-title">首頁分類</div>
      <label class="set-row"><input type="checkbox" id="study-project">列為學習計畫</label>`;
    const box = category.querySelector("input");
    box.checked = ChronOverview.learning(p);
    box.disabled = ctx.api.isDemo();
    box.onchange = async () => {
      const checked = box.checked;
      box.disabled = true;
      try {
        const {project} = await ctx.api.project(ctx.pid);
        const tags = (project.tags || []).filter(t => t !== "kind:learning" && t !== "kind:project");
        if (checked) tags.push("kind:learning");
        else if (ChronOverview.learning({tags})) tags.push("kind:project");
        await ctx.api.putProject({...project, tags});
        if (category.isConnected) await ctx.reloadProjects();
      } catch (err) {
        box.checked = !checked;
        LoreShell.toast(err.message, {err:true});
      } finally { box.disabled = false; }
    };
    el.append(category);
    const sched = document.createElement("section");
    sched.className = "blk";
    sched.innerHTML = `<div class="blk-title">背景排程</div>
      <label class="set-row"><input type="checkbox" id="bg-schedule">每 15 分鐘自動更新來源與提醒</label>`;
    const schedBox = sched.querySelector("#bg-schedule");
    let schedState = ctx.settings?.schedule;
    if (!schedState && ctx.api.settings) {
      const st = await ctx.api.settings().catch(() => null);
      schedState = st?.schedule;
    }
    schedBox.checked = schedState === "installed";
    schedBox.disabled = ctx.api.isDemo() || !ctx.api.installSchedule;
    schedBox.onchange = async () => {
      const on = schedBox.checked;
      schedBox.disabled = true;
      try {
        const next = on ? await ctx.api.installSchedule() : await ctx.api.uninstallSchedule();
        if (next) ctx.onSettings?.(next);
        LoreShell.toast(on ? "已開啟背景排程" : "已關閉背景排程");
      } catch (err) {
        schedBox.checked = !on;
        LoreShell.toast(err.message, { err: true });
      } finally {
        schedBox.disabled = ctx.api.isDemo();
      }
    };
    el.append(sched);
    await renderBindings(el, ctx);
    const anchors = p.anchor || [];
    if (!anchors.length) body.innerHTML = `<div class="set-empty">這個專案沒有關鍵日期。</div>`;
    for (const a of anchors) {
      const row = document.createElement("div");
      row.className = "set-row anchor-row";
      row.innerHTML = `<b style="min-width:100px">${esc(a.name)}</b><input class="set-input" type="date" value="${esc(a.date)}"><span class="shifts"></span>`;
      const input = row.querySelector("input"), out = row.querySelector(".shifts");
      input.onchange = async () => {
        if (!input.value || input.value === a.date) { out.innerHTML = ""; return; }
        let shifts;
        try { shifts = await ctx.api.putAnchors(ctx.pid, a.name, input.value, true); } catch (e) { LoreShell.toast(e.message, { err: true }); input.value = a.date; return; }
        out.innerHTML = `<div class="shift-list">${shifts.length ? shifts.map((s) => `<div>${esc(s.title)}：${esc(s.old)} → ${esc(s.new)}</div>`).join("") : "<div>沒有里程碑的期限會跟著動。</div>"}</div><button class="btn small primary" id="apply">套用</button> <button class="ghost" id="undo">取消</button>`;
        out.querySelector("#undo").onclick = () => { input.value = a.date; out.innerHTML = ""; };
        out.querySelector("#apply").onclick = async () => {
          try { await ctx.api.putAnchors(ctx.pid, a.name, input.value, false); } catch (e) { LoreShell.toast(e.message, { err: true }); return; }
          LoreShell.toast(`「${a.name}」改成 ${input.value}，${shifts.length} 個期限跟著動`);
          ctx.reloadProjects();
        };
      };
      body.append(row);
    }
    el.append(blk);
    const rem = ctx.reminders || [];
    if (rem.length) {
      const rb = document.createElement("section");
      rb.className = "blk";
      const what = (r) => r.text || (r.when === "daily" ? `每天 ${hhmm(r.at)}` : r.when === "before_anchor" ? `${r.anchor} 前 ${r.days} 天` : `期限前 ${r.days} 天`);
      rb.innerHTML = `<div class="blk-title">提醒</div>` + rem.map((r) => `<div class="feed-item"><span>${esc(what(r))}</span></div>`).join("");
      el.append(rb);
    }
  }

  const APP_NAME = { lb: "L-Lab", pc: "L-Paper", sc: "L-Slide", crs: "L-Course", lr: "L-Reader", kb: "L-Brain", lc: "L-Council" };

  async function renderBindings(el, ctx) {
    if (!ctx.api.bindings) return;
    const demo = ctx.api.isDemo();
    let data = await ctx.api.bindings(ctx.pid).catch(() => ({ project_id: ctx.pid, repos: [], apps: [] }));
    const repos = () => data.repos || [];
    const apps = () => data.apps || [];
    const toInput = (rv) => ({
      id: rv.id || "",
      label: rv.label,
      role: rv.role,
      remote_slug: rv.remote_slug || null,
      account: rv.account || null,
      auto_rollup: rv.auto_rollup !== false,
      path: rv.local ? rv.local.path : (rv.path || null),
    });

    const repoBlk = document.createElement("section");
    repoBlk.className = "blk";
    el.append(repoBlk);

    const appBlk = document.createElement("section");
    appBlk.className = "blk";
    el.append(appBlk);

    async function save(nextRepos, nextApps) {
      data = await ctx.api.putBindings(ctx.pid, { repos: nextRepos.map(toInput), apps: nextApps });
      draw();
    }

    function draw() {
      const rlist = repos();
      repoBlk.innerHTML = `<div class="blk-title">Git 倉庫${demo ? "" : `<span class="bind-head-acts"><button type="button" class="more" id="bindAddRepo">＋ 綁定資料夾</button><button type="button" class="more" id="bindNewPriv">＋ 建立私人 repo</button></span>`}</div>`;
      const body = document.createElement("div");
      body.className = "bind-list";
      repoBlk.append(body);
      if (!rlist.length) {
        body.innerHTML = `<div class="set-empty">尚未綁定 Git 倉庫。</div>`;
      }
      for (const rv of rlist) {
        const isPub = rv.role === "public_demo" || rv.can_write === false;
        const locPath = rv.local?.path || "";
        const synced = rv.local?.last_synced_at ? `上次整理 ${t(rv.local.last_synced_at)}` : "";
        const row = document.createElement("div");
        row.className = "feed-item bind-row";
        row.innerHTML = `<div class="bind-top">
            <span class="ft">${esc(rv.label)}</span>
            <span class="lab ${isPub ? "" : "rg0"}">${isPub ? "公開展示・唯讀" : "私人工作"}</span>
            ${rv.remote_slug ? `<span class="chip">${esc(rv.remote_slug)}</span>` : ""}
          </div>
          <div class="fm bind-meta">${esc(locPath || "這台電腦尚未設定路徑")}${synced ? "・" + esc(synced) : ""}</div>
          ${demo ? "" : `<div class="bind-acts">
            <label class="bind-auto"><input type="checkbox" ${rv.auto_rollup !== false ? "checked" : ""}>自動整理</label>
            <button type="button" class="ghost" data-del aria-label="移除">${ic("trash")}</button>
          </div>`}`;
        if (!demo) {
          const cb = row.querySelector("input[type=checkbox]");
          cb.onchange = async () => {
            cb.disabled = true;
            try {
              const next = rlist.map((x) => (x.id === rv.id ? { ...x, auto_rollup: cb.checked } : x));
              await save(next, apps());
            } catch (e) {
              cb.checked = !cb.checked;
              LoreShell.toast(e.message, { err: true });
            } finally { cb.disabled = false; }
          };
          row.querySelector("[data-del]").onclick = async (ev) => {
            if (!(await LoreShell.ask(ev.currentTarget, `移除倉庫綁定「${rv.label}」？不會刪除本機檔案。`, [{ label: "取消", value: null }, { label: "移除", value: true, danger: true }]))) return;
            try {
              await save(rlist.filter((x) => x.id !== rv.id), apps());
              LoreShell.toast("已移除綁定");
            } catch (e) { LoreShell.toast(e.message, { err: true }); }
          };
        }
        body.append(row);
      }
      if (!demo) {
        repoBlk.querySelector("#bindAddRepo").onclick = openBindRepo;
        repoBlk.querySelector("#bindNewPriv").onclick = openCreatePrivate;
      }

      const alist = apps();
      appBlk.hidden = !alist.length;
      if (alist.length) {
        appBlk.innerHTML = `<div class="blk-title">關聯內容</div>`;
        const ab = document.createElement("div");
        ab.className = "bind-list";
        appBlk.append(ab);
        for (const a of alist) {
          const row = document.createElement("div");
          row.className = "feed-item bind-row";
          row.innerHTML = `<div class="bind-top">
              <span class="lab rg1">${esc(APP_NAME[a.app] || a.app)}</span>
              <span class="ft">${esc(a.title)}</span>
              ${a.subtitle ? `<span class="fm">${esc(a.subtitle)}</span>` : ""}
              ${demo ? "" : `<button type="button" class="ghost bind-rm" aria-label="移除">${ic("x")}</button>`}
            </div>`;
          if (!demo) {
            row.querySelector(".bind-rm").onclick = async (ev) => {
              if (!(await LoreShell.ask(ev.currentTarget, `解除「${a.title}」的關聯？`, [{ label: "取消", value: null }, { label: "解除", value: true, danger: true }]))) return;
              try {
                await save(repos(), alist.filter((x) => !(x.app === a.app && x.key === a.key)));
              } catch (e) { LoreShell.toast(e.message, { err: true }); }
            };
          }
          ab.append(row);
        }
      }
    }

    function openBindRepo() {
      const dlg = document.createElement("dialog");
      dlg.className = "dialog small";
      dlg.innerHTML = `<div class="dlg-head"><b>綁定 Git 資料夾</b><span style="flex:1"></span><button type="button" class="ico" id="x">${ic("x")}</button></div>
        <div class="dlg-body"><div class="form">
          <label>本機資料夾</label>
          <span class="row"><input class="set-input" id="rpath" style="flex:1" placeholder="選擇或貼上 Git 資料夾路徑"><button type="button" class="btn small" id="rpick">${ic("folder")}選擇</button></span>
          <label>名稱</label><input class="set-input" id="rlabel" placeholder="例如：核心程式碼、公開展示頁">
          <label>角色</label>
          <span class="row"><span class="seg" id="rrole"><button type="button" data-r="private_work" aria-pressed="true">私人工作</button><button type="button" data-r="public_demo" aria-pressed="false">公開展示（唯讀）</button></span><span class="bind-detect" id="rdetect"></span></span>
          <label>自動整理</label><label class="check"><input type="checkbox" id="rauto" checked>開啟 L-Chron 時自動整理新進度</label>
        </div></div>
        <div class="dlg-foot"><span style="flex:1"></span><button type="button" class="ghost" id="cancel">取消</button><button type="button" class="btn primary" id="ok">綁定</button></div>`;
      document.body.append(dlg);
      dlg.showModal();
      const $ = (s) => dlg.querySelector(s);
      let role = "private_work";
      const setRole = (next) => {
        role = next;
        $("#rrole").querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(x.dataset.r === next)));
      };
      $("#rrole").querySelectorAll("button").forEach((b) => (b.onclick = () => setRole(b.dataset.r)));
      let probeSeq = 0;
      const detect = async (path) => {
        const clean = (path || "").trim();
        const out = $("#rdetect");
        if (!clean || !ctx.api.inspectRepo) { out.textContent = ""; return; }
        const seq = ++probeSeq;
        out.textContent = "偵測中…";
        const info = await ctx.api.inspectRepo(clean).catch(() => null);
        if (seq !== probeSeq || !dlg.isConnected) return;
        if (!info) { out.textContent = ""; return; }
        if (info.suggested_role) setRole(info.suggested_role);
        out.textContent = info.hint || "";
      };
      $("#rpath").onblur = () => detect($("#rpath").value);
      $("#rpick").onclick = async () => {
        const res = await ctx.api.pick("folder").catch((e) => { LoreShell.toast(e.message, { err: true }); return null; });
        const item = res?.items?.[0];
        if (!item) return;
        $("#rpath").value = item.path;
        if (!$("#rlabel").value.trim()) $("#rlabel").value = item.name;
        detect(item.path);
      };
      const close = () => { dlg.close(); dlg.remove(); };
      $("#x").onclick = close; $("#cancel").onclick = close;
      $("#ok").onclick = async () => {
        const path = $("#rpath").value.trim();
        const label = $("#rlabel").value.trim() || path.split("/").filter(Boolean).pop() || "";
        if (!path || !label) { LoreShell.toast("請選擇資料夾並填寫名稱", { err: true }); return; }
        const btn = $("#ok"); btn.disabled = true;
        try {
          await save([...repos(), { id: "", label, role, auto_rollup: $("#rauto").checked, path }], apps());
          close();
          LoreShell.toast("已綁定倉庫");
        } catch (e) {
          btn.disabled = false;
          LoreShell.toast(e.message, { err: true });
        }
      };
    }

    async function openCreatePrivate() {
      const accts = (await ctx.api.ghAccounts?.().catch(() => null))?.accounts || [];
      const dlg = document.createElement("dialog");
      dlg.className = "dialog small";
      const acctField = accts.length
        ? `<select class="set-input" id="pacct">${accts.map((a) => `<option value="${esc(a)}">${esc(a)}</option>`).join("")}</select>`
        : `<input class="set-input" id="pacct" placeholder="GitHub 帳號（留空用目前登入）">`;
      dlg.innerHTML = `<div class="dlg-head"><b>建立私人 repo</b><span style="flex:1"></span><button type="button" class="ico" id="x">${ic("x")}</button></div>
        <div class="dlg-body"><div class="form">
          <label>本機資料夾</label>
          <span class="row"><input class="set-input" id="ppath" style="flex:1" placeholder="選擇要初始化的資料夾"><button type="button" class="btn small" id="ppick">${ic("folder")}選擇</button></span>
          <label>GitHub 帳號</label>${acctField}
          <label>Repo 名稱</label><input class="set-input" id="pname" placeholder="例如：my-private-work">
          <label>顯示名稱</label><input class="set-input" id="plabel" placeholder="選填，預設同 Repo 名稱">
        </div></div>
        <div class="dlg-foot"><span style="flex:1"></span><button type="button" class="ghost" id="cancel">取消</button><button type="button" class="btn primary" id="ok">建立並綁定</button></div>`;
      document.body.append(dlg);
      dlg.showModal();
      const $ = (s) => dlg.querySelector(s);
      $("#ppick").onclick = async () => {
        const res = await ctx.api.pick("folder").catch((e) => { LoreShell.toast(e.message, { err: true }); return null; });
        const item = res?.items?.[0];
        if (!item) return;
        $("#ppath").value = item.path;
        if (!$("#pname").value.trim()) $("#pname").value = item.name.replace(/[^A-Za-z0-9._-]+/g, "-");
        if (!$("#plabel").value.trim()) $("#plabel").value = item.name;
      };
      const close = () => { dlg.close(); dlg.remove(); };
      $("#x").onclick = close; $("#cancel").onclick = close;
      $("#ok").onclick = async () => {
        const path = $("#ppath").value.trim();
        const name = $("#pname").value.trim();
        const account = $("#pacct").value.trim() || null;
        const label = $("#plabel").value.trim();
        if (!path || !name) { LoreShell.toast("請填寫資料夾與 Repo 名稱", { err: true }); return; }
        const btn = $("#ok"); btn.disabled = true; btn.textContent = "建立中…";
        try {
          const res = await ctx.api.createPrivateRepo(ctx.pid, { path, name, account, label, auto_rollup: true });
          if (res?.view) data = res.view;
          draw();
          close();
          LoreShell.toast(`已建立私人 repo：${res?.created?.slug || name}`);
        } catch (e) {
          btn.disabled = false; btn.textContent = "建立並綁定";
          LoreShell.toast(e.message, { err: true });
        }
      };
    }

    draw();
  }

  return { sources, settings };
})();
