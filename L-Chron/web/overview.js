// Chron home. Keep presentation state in this window, never in the project schema.
window.ChronOverview = (function () {
  const { esc, daysTo } = ChronBlocks.util;
  const iconHtml = n => icon(n).outerHTML;
  const pageSize = 8;
  const view = { angle: .64, paused: false, sort: "order", page: 0, search: "", selected: null, trend: false };
  const pad = i => String(i).padStart(2, "0");
  const shortDate = iso => iso.slice(5).replace("-", "/");
  const day = (iso, ago) => new Date(Date.parse(iso) - ago * 86400000).toISOString().slice(0, 10);
  const learning = p => !p.tags?.includes("kind:project") && (p.tags || []).some(t => ["kind:learning", "學習", "學習計畫"].includes(t));

  function list(cards) {
    let study = 0, projects = 0;
    return cards.map(({project,overview}, index) => {
      const { id, name } = project;
      const { pct = null, incomplete = true, due, through = ChronApi.today(), activity } = overview || {};
      const dates = Array.from({length:84}, (_, i) => day(through, 83-i));
      const counts = dates.map(d => activity?.[d] || 0);
      const days = activity ? counts.slice(-7).filter(Boolean).length : null;
      const isStudy = learning(project);
      const code = isStudy ? "L"+pad(++study) : "P"+pad(++projects);
      const left = due ? daysTo(due, through) : Infinity;
      const tone = left <= 7 ? "urgent" : isStudy ? "study" : "ice";
      return { id,name,index,code,dates,counts,days,due,left,tone,pct,incomplete,isStudy };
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
    const days = r.counts.filter(Boolean).length;
    const weeks = Array.from({length:12},(_,i) => {
      const n = r.counts.slice(i*7, i*7+7).filter(Boolean).length;
      return `<div><b>${n}</b><i style="height:${n/7*70}%"></i><small>${shortDate(r.dates[i*7])}</small></div>`;
    });
    const dates = r.dates.map((d,i) => {
      const n=r.counts[i], tip=`${d}　${n} 筆`;
      return `<button data-day="${d}" title="${tip}" aria-label="${tip}" class="ov-level-${Math.min(3,n)}">${d.endsWith("-01")?d.slice(5,7)+"月":d.slice(-2)}</button>`;
    });
    return `<div class="ov-trend" data-index="${r.index}">
      <div>近十二週　／　${days} 天有紀錄</div>
      ${days ? `<div class="ov-weeks">${weeks.join("")}</div>` : ""}
      <div>每日紀錄　　${shortDate(r.dates[0])} — ${shortDate(r.dates[83])}</div>
      <div class="ov-dates">${dates.join("")}</div></div>`;
  }

  function show(host, cards, open, quick, refresh) {
    const rows = list(cards);
    const studies = rows.filter(r=>r.isStudy).length;
    let city = null;
    const get = s => host.querySelector(s);
    host.innerHTML = `<header class="vhead">
      <div class="vhead-readout"><h1>進度總覽</h1><small>${pad(rows.length-studies)} 專案　／　${pad(studies)} 學習</small></div>
      <div class="ov-controls">
        ${rows.length>pageSize?`<input type="search" placeholder="搜尋專案" aria-label="搜尋專案" value="${esc(view.search)}">`:""}
        <select aria-label="排列方式"><option value="order">專案順序</option><option value="focus">近期活躍</option><option value="due">期限優先</option></select>
        <time>${iconHtml("calendar")}　${(cards[0]?.overview?.through || ChronApi.today()).replaceAll("-", ".")}</time>
        <button data-refresh title="重新整理" aria-label="重新整理">↻</button>
      </div></header>
      <div class="ov-body"><div class="ov-left"><div class="ov-item ov-heading">
        <span>專案與學習</span><span>進度</span><span>近 7 日</span><span>期限</span>
      </div><div class="ov-rows"></div><div class="ov-pages"></div><div class="ov-companion"></div></div>
      <section class="ov-right"></section></div>
      <div class="ov-bottom"><select class="ov-destination" aria-label="記錄到專案">${rows.map(r=>`<option value="${esc(r.id)}">${esc(r.name)}</option>`).join("")}</select>
      <div class="ov-echo">${iconHtml("spark")}　Echo</div></div>`;
    const right = get(".ov-right"), controls=get(".ov-controls select");
    const dest = get(".ov-destination");
    const bar = quick({ get pid() { return dest.value; }, sname: id=>id });
    get(".ov-bottom").insertBefore(bar, get(".ov-echo"));
    if (!get("input[type=search]")) view.search = "";
    controls.value = view.sort;
    controls.onchange = () => { view.sort=controls.value; view.page=0; draw(); };
    const search = get("input[type=search]");
    if (search) search.oninput = () => { view.search=search.value; view.page=0; draw(); };
    get("[data-refresh]").onclick = refresh;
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
  return { show, view, learning };
})();
