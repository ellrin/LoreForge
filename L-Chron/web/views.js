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

  return { sources, settings };
})();
