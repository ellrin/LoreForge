// heatmap: Monday-aligned calendar matrix with explicit month/week date headers,
// single-hue intensity ramp, today outline, and hover readout.
ChronBlocks.add("heatmap", {
  title: "紀錄熱度",
  async render(el, block, ctx) {
    const range = block.range === "1y" ? "1y" : "90d";
    const weeks = range === "1y" ? 52 : 13;
    const counts = {};
    const cells = await ctx.api.timeline(ctx.pid, { range });
    for (const c of cells) counts[c.start] = c.entries.length + c.values.length + (block.series ? 0 : c.feed.length);

    const todayDate = new Date(ctx.today + "T00:00:00");
    // Align end column to the current week's Monday..Sunday (Mon=0..Sun=6)
    const todayDow = (todayDate.getDay() + 6) % 7;
    const startMonday = new Date(todayDate);
    startMonday.setDate(todayDate.getDate() - todayDow - (weeks - 1) * 7);

    const iso = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    const md = (d) => `${d.getMonth() + 1}/${d.getDate()}`;
    const todayKey = iso(todayDate);

    // Build all day cells across exact Monday-aligned weeks
    let max = 1, total = 0, streak = 0, best = 0;
    const cols = [];
    for (let w = 0; w < weeks; w++) {
      const colDays = [];
      for (let r = 0; r < 7; r++) {
        const d = new Date(startMonday);
        d.setDate(startMonday.getDate() + w * 7 + r);
        const key = iso(d);
        const future = d > todayDate;
        const n = future ? 0 : (counts[key] || 0);
        if (!future) {
          if (n > max) max = n;
          total += n;
          if (n > 0) { streak++; if (streak > best) best = streak; } else streak = 0;
        }
        colDays.push({ d, key, n, future });
      }
      cols.push(colDays);
    }

    // Explicit date headers above columns: show month transition or every 2nd week's Monday date
    let lastMonth = -1;
    const dateHeaders = cols.map((col, w) => {
      const mon = col[0].d;
      const m = mon.getMonth() + 1;
      let lbl = "";
      if (w === 0 || m !== lastMonth) {
        lbl = `${m}月`;
        lastMonth = m;
      } else if (weeks <= 16 && w % 2 === 0) {
        lbl = md(mon);
      } else if (w === weeks - 1) {
        lbl = md(mon);
      }
      return `<span>${lbl}</span>`;
    }).join("");

    let squares = "";
    for (const col of cols) {
      for (const cell of col) {
        if (cell.future) {
          squares += `<i class="pad"></i>`;
        } else {
          const lv = cell.n === 0 ? "" : cell.n / max > 0.66 ? "l3" : cell.n / max > 0.33 ? "l2" : "l1";
          const td = cell.key === todayKey ? " today" : "";
          squares += `<i class="${lv}${td}" role="button" tabindex="0" aria-label="${cell.key}　${cell.n} 筆" data-d="${cell.key}" data-n="${cell.n}" title="${cell.key}：${cell.n} 筆"></i>`;
        }
      }
    }

    const startLabel = md(startMonday);
    const endLabel = md(todayDate);
    el.innerHTML = `<div class="heat-wrap">
      <div class="heat-scroll">
        <div class="heat-table">
          <div class="heat-dates">${dateHeaders}</div>
          <div class="heat-days"><span>一</span><span></span><span>三</span><span></span><span>五</span><span></span><span>日</span></div>
          <div class="heat">${squares}</div>
        </div>
      </div>
      <div class="heat-foot">
        <span class="heat-stat">${startLabel} – ${endLabel} · 累計 ${total} 筆 · 最長連續 ${best} 天</span>
        <span class="heat-legend">少<i></i><i class="l1"></i><i class="l2"></i><i class="l3"></i>多</span>
      </div>
    </div>`;

    const stat = el.querySelector(".heat-stat");
    const base = stat.textContent;
    el.querySelectorAll(".heat i:not(.pad)").forEach((cell) => {
      cell.onclick = () => ctx.open("timeline", { date: cell.dataset.d, zoom: "day" });
      cell.onkeydown = e => {
        if (e.key === "Enter" || e.key === " ") { e.preventDefault(); cell.click(); }
      };
      cell.onfocus = cell.onmouseenter = () => { stat.textContent = `${cell.dataset.d} · ${cell.dataset.n} 筆`; };
      cell.onblur = cell.onmouseleave = () => { stat.textContent = base; };
    });
  },
});
