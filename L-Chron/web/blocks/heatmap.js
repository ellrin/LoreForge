// heatmap: how much was recorded each day (entries + values + feed items) over the range.
ChronBlocks.add("heatmap", {
  title: "紀錄熱度",
  async render(el, block, ctx) {
    const range = block.range === "1y" ? "1y" : "90d";
    const days = range === "1y" ? 364 : 91;
    const counts = {};
    if (!ctx.api.isDemo()) {
      const cells = await ctx.api.timeline(ctx.pid, { range });
      for (const c of cells) counts[c.start] = c.entries.length + c.values.length + (block.series ? 0 : c.feed.length);
    }
    const t = new Date(ctx.today);
    const max = Math.max(1, ...Object.values(counts));
    let h = "";
    for (let i = days - 1; i >= 0; i--) {
      const d = new Date(t); d.setDate(d.getDate() - i);
      const key = d.toISOString().slice(0, 10);
      const n = ctx.api.isDemo() ? Math.round(((Math.sin(i * 1.7) + Math.cos(i * 0.31) + 2) / 4) * 3) : counts[key] || 0;
      const lv = n === 0 ? "" : n / max > 0.66 ? "l3" : n / max > 0.33 ? "l2" : "l1";
      h += `<i class="${lv}" title="${key}：${n}"></i>`;
    }
    const total = Object.values(counts).reduce((a, b) => a + b, 0);
    el.innerHTML = `<div class="heat">${h}</div><div style="font:500 10.5px var(--mono);color:var(--faint)">近 ${Math.round(days / 7)} 週${ctx.api.isDemo() ? "" : `・${total} 筆`}</div>`;
  },
});
