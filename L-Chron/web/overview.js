// Chron home. Keep presentation state in this window, never in the project schema.
window.ChronOverview = (function () {
  const { esc, daysTo } = ChronBlocks.util;
  const iconHtml = n => icon(n).outerHTML;
  const pageSize = 8;
  const view = { angle: .64, paused: false, sort: "order", page: 0, search: "", selected: null, trend: false };
  const pad = i => String(i).padStart(2, "0");
  const WD = ["一", "二", "三", "四", "五", "六", "日"];
  const shortDate = iso => iso.slice(5).replace("-", "/");
  const parseIso = iso => { const [y, m, d] = iso.split("-").map(Number); return new Date(Date.UTC(y, m - 1, d)); };
  const fmtIso = dt => dt.toISOString().slice(0, 10);
  const addDays = (dt, n) => new Date(dt.getTime() + n * 86400000);
  const day = (iso, ago) => fmtIso(addDays(parseIso(iso), -ago));
  const learning = p => !p.tags?.includes("kind:project") && (p.tags || []).some(t => ["kind:learning", "學習", "學習計畫"].includes(t));

  function meta(cards) {
    let study = 0, projects = 0;
    const out = new Map();
    for (const { project, overview } of cards || []) {
      const { pct = null, incomplete = true, due, through = ChronApi.today() } = overview || {};
      const isStudy = learning(project);
      const code = isStudy ? "L" + pad(++study) : "P" + pad(++projects);
      const left = due ? daysTo(due, through) : Infinity;
      const tone = left <= 7 ? "urgent" : isStudy ? "study" : "ice";
      out.set(project.id, { code, tone, pct, incomplete, due, left, isStudy });
    }
    return out;
  }

  function list(cards) {
    const info = meta(cards);
    return cards.map(({ project, overview }, index) => {
      const { id, name } = project;
      const { through = ChronApi.today(), activity } = overview || {};
      const dates = Array.from({ length: 84 }, (_, i) => day(through, 83 - i));
      const counts = dates.map(d => activity?.[d] || 0);
      const days = activity ? counts.slice(-7).filter(Boolean).length : null;
      const { code, tone, pct, incomplete, due, left, isStudy } = info.get(id);
      return { id, name, index, code, dates, counts, days, due, left, tone, pct, incomplete, isStudy, through, activity };
    });
  }

  function label(r) {
    if (!r.due) return "無期限";
    if (r.left < 0) return "逾期 " + (-r.left) + " 天";
    return r.left === 0 ? "今天到期" : shortDate(r.due) + " 到期";
  }

  function progress(r) {
    if (r.pct == null) return `<span class="ov-missing">${r.incomplete ? "讀不到" : "尚無目標"}</span>`;
    const pct = Math.round(r.pct);
    return `<span class="ov-progress" title="${r.incomplete ? "僅計可讀取的目標" : "依最上層目標權重計算"}">
      <span class="ov-meter"><i style="width:${pct}%"></i></span><strong>${pct}%${r.incomplete?"*":""}</strong></span>`;
  }

  function rowHtml(r) {
    const max = Math.max(1,...r.counts.slice(-7));
    const bars = r.days == null ? "讀不到" : r.counts.slice(-7).map((n,i) => {
      const date = r.dates[77+i];
      const t = `${date}　${n} 筆`;
      return `<button data-day="${date}" aria-label="${t}" title="${t}"><i class="${n?"has":""}" style="height:${n?4+18*n/max:2}px"></i></button>`;
    }).join("");
    return `<div class="ov-item ov-${r.tone}" data-index="${r.index}">
      <button class="ov-link" data-open="dashboard" title="${esc(r.name)}"><span>${r.code}</span><b>${esc(r.name)}</b></button>
      <button data-open="milestones" aria-label="${esc(r.name)} 里程碑">${progress(r)}</button>
      <div class="ov-week">${bars}${r.days == null ? "" : `<button class="ov-days" data-trend title="十二週活動" aria-label="${esc(r.name)} 十二週活動">${r.days}</button>`}</div>
      <button class="ov-due" data-open="milestones" title="${label(r)}">${r.due ? (r.left<0?"! ":"")+shortDate(r.due) : "—"}</button></div>`;
  }

  function trendHtml(r) {
    if (r.days == null) return '<p>活動紀錄讀取失敗，請重新整理。</p>';
    const weeksCount = 12;
    const endDt = parseIso(r.through);
    // Align end column to the current week's Monday..Sunday (Mon=0..Sun=6).
    const endDow = (endDt.getUTCDay() + 6) % 7;
    const startMonday = addDays(endDt, -endDow - (weeksCount - 1) * 7);
    const cols = [];
    let activeDays = 0;
    for (let w = 0; w < weeksCount; w++) {
      const colDays = [];
      let weekActive = 0;
      for (let row = 0; row < 7; row++) {
        const dt = addDays(startMonday, w * 7 + row);
        const iso = fmtIso(dt);
        const future = dt > endDt;
        const n = future ? 0 : (r.activity?.[iso] || 0);
        if (!future && n > 0) { activeDays++; weekActive++; }
        colDays.push({ dt, iso, dayNum: pad(dt.getUTCDate()), month: dt.getUTCMonth() + 1, dow: row, n, future });
      }
      cols.push({ days: colDays, active: weekActive });
    }
    // Dedicated month header row separated from day cells: label the week column containing day 01.
    const firstMonth = (col) => col.days.find(c => !c.future && c.dt.getUTCDate() === 1)?.month || null;
    const months = cols.map((col, w) => {
      let m = firstMonth(col);
      if (!m && w === 0 && !firstMonth(cols[1])) m = col.days[0].month;
      return `<span>${m ? m + "月" : ""}</span>`;
    }).join("");
    const weeks = cols.map(col => {
      const n = col.active;
      const lastValid = [...col.days].reverse().find(c => !c.future) || col.days[6];
      const tip = `${shortDate(col.days[0].iso)} – ${shortDate(lastValid.iso)}　${n} 天有紀錄`;
      return `<div title="${tip}"><b class="${n ? "" : "zero"}">${n}</b><i class="${n ? "has" : ""}" style="height:${n ? Math.max(8, Math.round(n / 7 * 76)) : 0}%"></i></div>`;
    }).join("");
    const weekdays = WD.map(w => `<span>${w}</span>`).join("");
    let cells = "";
    for (const col of cols) {
      for (const c of col.days) {
        if (c.future) {
          cells += `<span class="ov-pad" aria-hidden="true"></span>`;
        } else {
          const tip = `${c.iso}（週${WD[c.dow]}）　${c.n} 筆`;
          const td = c.iso === r.through ? " ov-today" : "";
          cells += `<button data-day="${c.iso}" title="${tip}" aria-label="${tip}" class="ov-level-${Math.min(3, c.n)}${td}">${c.dayNum}</button>`;
        }
      }
    }
    return `<div class="ov-trend" data-index="${r.index}">
      <div class="ov-trend-head"><span>近十二週　／　${activeDays} 天有紀錄</span><small>${shortDate(cols[0].days[0].iso)} — ${shortDate(r.through)}</small></div>
      <div class="ov-cal">
        ${activeDays ? `<span class="ov-cal-pad" aria-hidden="true"></span><div class="ov-weeks">${weeks}</div>` : ""}
        <span class="ov-cal-pad" aria-hidden="true"></span><div class="ov-months" aria-hidden="true">${months}</div>
        <div class="ov-weekdays" aria-hidden="true">${weekdays}</div>
        <div class="ov-dates">${cells}</div>
      </div></div>`;
  }

  function show(host, cards, open, quick, refresh, onCreate) {
    const rows = list(cards);
    const studies = rows.filter(r=>r.isStudy).length;
    let city = null;
    const get = s => host.querySelector(s);
    host.innerHTML = `<header class="vhead ov-head">
      <div class="vhead-readout">
        <h1>進度總覽</h1>
        <small class="ov-count">${pad(rows.length-studies)} 專案　／　${pad(studies)} 學習</small>
      </div>
      <div class="ov-controls">
        ${rows.length>pageSize?`<input class="ov-search" type="search" placeholder="搜尋專案" aria-label="搜尋專案" value="${esc(view.search)}">`:""}
        <select class="ov-sort" aria-label="排列方式"><option value="order">專案順序</option><option value="focus">近期活躍</option><option value="due">期限優先</option></select>
        <time class="ov-date">${iconHtml("calendar")}<span>${(cards[0]?.overview?.through || ChronApi.today()).replaceAll("-", ".")}</span></time>
        ${ChronApi.isDemo() ? "" : `<button type="button" class="hud-btn" data-sync-git title="整理已綁定的 Git 進度">${iconHtml("layers")}<span>整理</span></button>`}
        <button type="button" class="hud-btn hud-primary" data-create title="新增專案 (N)">${iconHtml("plus")}<span>新增</span></button>
      </div></header>
      <div class="ov-body"><div class="ov-left"><div class="ov-item ov-heading">
        <span>專案與學習</span><span>進度</span><span>近 7 日</span><span>期限</span>
      </div><div class="ov-rows"></div><div class="ov-pages"></div><div class="ov-companion"></div></div>
      <section class="ov-right"></section></div>
      <div class="ov-bottom"><select class="ov-destination" aria-label="記錄到專案">${rows.map(r=>`<option value="${esc(r.id)}">${esc(r.name)}</option>`).join("")}</select>
      <button type="button" class="ov-echo" data-echo title="喚起 L-Echo 討論進度或草擬里程碑" aria-label="喚起 L-Echo">${iconHtml("spark")}<span>Echo</span></button></div>`;
    const right = get(".ov-right"), controls=get(".ov-controls select");
    const dest = get(".ov-destination");
    const echoBtn = get("[data-echo]");
    const bar = quick({ get pid() { return dest.value; }, sname: id=>id });
    get(".ov-bottom").insertBefore(bar, echoBtn);
    dest.onchange = () => { LoreShell.focus.now(); };
    if (echoBtn) echoBtn.onclick = async () => {
      if (ChronApi.isDemo()) { LoreShell.toast("示範模式無法喚起 L-Echo"); return; }
      const input = get("#qin");
      const text = input?.value.trim() || "";
      const pid = dest.value || active?.id || "";
      const row = rows.find(r => r.id === pid);
      echoBtn.disabled = true;
      try {
        await LoreShell.focus.invoke({
          doc: pid,
          title: row ? row.name : "進度總覽",
          state: { view: "overview", ...(pid ? { selected: pid } : {}) },
          prompt: text || undefined,
          launch: true,
        });
      } finally {
        if (echoBtn.isConnected) echoBtn.disabled = false;
      }
    };
    if (!get("input[type=search]")) view.search = "";
    controls.value = view.sort;
    controls.onchange = () => { view.sort=controls.value; view.page=0; draw(); };
    const search = get("input[type=search]");
    if (search) search.oninput = () => { view.search=search.value; view.page=0; draw(); };
    const createBtn = get("[data-create]");
    if (createBtn && onCreate) createBtn.onclick = onCreate;
    const syncBtn = get("[data-sync-git]");
    if (syncBtn) syncBtn.onclick = async () => {
      syncBtn.disabled = true;
      syncBtn.innerHTML = `${iconHtml("layers")}<span>整理中…</span>`;
      try {
        const res = await ChronApi.syncGit({ force: true });
        const errs = (res?.results || []).filter(x => x.error);
        if (res && res.created > 0) {
          LoreShell.toast(`已整理 ${res.created} 筆進度`);
          await refresh();
          return;
        }
        if (errs.length) LoreShell.toast(errs[0].error, { err: true });
        else if (!res || res.repos_scanned === 0) LoreShell.toast("尚未綁定 Git 倉庫");
        else LoreShell.toast("目前沒有新進度");
      } catch (e) {
        LoreShell.toast(e.message, { err: true });
      }
      syncBtn.disabled = false;
      syncBtn.innerHTML = `${iconHtml("layers")}<span>整理</span>`;
    };
    let current = [], active, leader, nearest;
    const stop = () => { city?.destroy(); city=null; };
    function draw() {
      const filtered = rows.filter(r => r.name.toLowerCase().includes(view.search.trim().toLowerCase()));
      leader = filtered.filter(r=>r.days>0).sort((a,b)=>b.days-a.days)[0];
      nearest = filtered.filter(r=>r.due).sort((a,b)=>a.left-b.left)[0];
      if (view.sort === "focus") filtered.sort((a,b)=>(b.days??-1)-(a.days??-1));
      if (view.sort === "due") filtered.sort((a,b)=>a.left-b.left);
      const pages = Math.ceil(filtered.length/pageSize);
      view.page = Math.max(0,Math.min(view.page,pages-1));
      current = filtered.slice(view.page*pageSize, (view.page+1)*pageSize);
      get(".ov-rows").innerHTML = current.map(rowHtml).join("") || '<p>沒有符合的專案</p>';
      get(".ov-pages").innerHTML = pages>1 ? `<button data-page="-1" ${view.page?"":"disabled"}>← 上一頁</button>　${view.page+1} / ${pages}　<button data-page="1" ${view.page+1===pages?"disabled":""}>下一頁 →</button>` : "";
      active = current.find(r=>r.id===view.selected) || current.find(r=>r===leader) || current[0];
      if (active && !get("#qin").value && !get("#qprev").children.length) dest.value=active.id;
      detail();
    }
    // Preview never changes the destination of an in-progress quick note.
    function preview(row) {
      const r = row ?? active, box = get(".ov-focus");
      if (!r || !box || view.trend) return;
      for (const el of host.querySelectorAll(".ov-rows .ov-item")) el.classList.toggle("selected", +el.dataset.index===r.index);
      if (rows.length <= 3) get(".ov-companion").innerHTML = trendHtml(r);
      box.className = "ov-focus ov-" + r.tone;
      box.querySelector("small").textContent = (r===leader?"近 7 日最常記錄":"近 7 日")+"　／　"+r.code;
      const title=box.querySelector("h2");
      title.title=title.textContent=r.name;
      const progress=r.pct==null ? "" : Math.round(r.pct)+"%"+(r.incomplete?"*":"")+"　·　";
      box.querySelector("span").textContent=(row ? progress : "")+(r.days==null?"紀錄讀取失敗":r.days+" / 7 天");
    }
    function detail() {
      stop();
      for (const el of host.querySelectorAll(".ov-rows .ov-item")) el.classList.toggle("selected", +el.dataset.index===active?.index);
      const companion = get(".ov-companion");
      companion.replaceChildren();
      const paired = rows.length <= 3;
      host.classList.toggle("ov-paired", paired);
      if (!active) { right.replaceChildren(); return; }
      const r=active;
      if (paired) {
        view.trend = false;
        companion.innerHTML = trendHtml(r);
      }
      const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
      right.innerHTML=`<div class="ov-focus ov-${r.tone}">
        <div><small>${r===leader?"近 7 日最常記錄":"近 7 日"}　／　${r.code}</small>
        <h2 title="${esc(r.name)}">${esc(r.name)}</h2>
        <span>${r.days==null?"紀錄讀取失敗":r.days+" / 7 天"}</span></div>
        <div>${paired?"":`<button data-switch>${view.trend?"返回城市":"十二週趨勢"}</button>`}
        ${view.trend||reduced?"":`<button data-motion aria-label="切換城市旋轉" aria-pressed="${!view.paused}">${view.paused?"旋轉":"暫停"}</button>`}</div>
        </div>${view.trend ? trendHtml(r) : '<canvas class="ov-city" role="img" aria-label="專案進度城市，塔高表示進度"></canvas>'}
        <div class="ov-foot"><small>${view.trend?"色深代表筆數":current.some(r=>r.pct==null && !r.incomplete)?"實塔為進度，線框為近七日活動":"塔高　／　目標進度"}</small>
        ${nearest ? `<button class="ov-${nearest.tone}" data-index="${nearest.index}" data-open="milestones">${esc(nearest.name)}　${label(nearest)}</button>`:""}</div>`;
      if (!view.trend) city = ChronCity.mount(get(".ov-city"),current,view,id=>open(id,"dashboard"),preview);
    }
    get(".ov-body").onclick = e => {
      const b=e.target.closest("button");
      if (!b) return;
      const r=rows[b.closest("[data-index]")?.dataset.index];
      if (r) view.selected=r.id;
      if (b.dataset.open) return open(r.id,b.dataset.open);
      if (b.dataset.day) return open(r.id,"timeline",{ date:b.dataset.day,zoom:"day" });
      if (b.dataset.page) { view.page+=Number(b.dataset.page); draw(); }
      if (b.hasAttribute("data-switch")) { view.trend=!view.trend; detail(); }
      if (b.hasAttribute("data-trend")) {
        active=r;
        if (!get("#qin").value && !get("#qprev").children.length) dest.value=r.id;
        view.trend=true;
        detail();
      }
      if (b.hasAttribute("data-motion")) {
        view.paused=!view.paused;
        b.setAttribute("aria-pressed", String(!view.paused));
        b.textContent=view.paused?"旋轉":"暫停";
        city?.sync();
      }
    };
    const rowList=get(".ov-rows");
    function showRow(e) {
      const el=e.target.closest(".ov-item[data-index]");
      if (!city || !el || el.contains(e.relatedTarget)) return;
      const row=rows[el.dataset.index];
      city.highlight(row.id);
      preview(row);
    }
    function resetRow() {
      if (!city) return;
      city.highlight(null);
      preview(null);
    }
    rowList.onmouseover=showRow;
    rowList.onmouseleave=resetRow;
    rowList.addEventListener("focusin",showRow);
    rowList.addEventListener("focusout",e=>{
      if (!e.target.closest(".ov-item")?.contains(e.relatedTarget)) resetRow();
    });
    draw();
    return () => { stop(); get(".ov-body").onclick=null; };
  }
  return { show, view, learning, meta };
})();
