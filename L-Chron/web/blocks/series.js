// series: one series as a small chart (bar / line / area) of its buckets.
ChronBlocks.add("series", {
  title: (b, ctx) => ((ctx.series || []).find((s) => s.id === b.series) || {}).name || "數值",
  async render(el, block, ctx) {
    const period = block.period || "week";
    const bs = await ctx.api.buckets(ctx.pid, block.series, period);
    const vals = bs.map((b) => b.value ?? 0), max = Math.max(1, ...vals);
    const W = 600, H = 150, pad = 18, bw = (W - pad * 2) / Math.max(1, vals.length);
    const x = (i) => pad + i * bw + bw / 2, y = (v) => H - pad - (H - pad * 2) * v / max;
    const chart = block.chart || "bar";
    let svg = `<line class="ax" x1="${pad}" y1="${H - pad}" x2="${W - pad}" y2="${H - pad}"/>`;
    if (chart === "bar") {
      vals.forEach((v, i) => { const h = (H - pad * 2) * v / max; svg += `<rect class="b" x="${pad + i * bw + 3}" y="${H - pad - h}" width="${bw - 6}" height="${h}" rx="2"/>`; });
    } else {
      const pts = vals.map((v, i) => `${x(i)},${y(v)}`);
      if (chart === "area" && vals.length) svg += `<polygon class="ar" points="${x(0)},${H - pad} ${pts.join(" ")} ${x(vals.length - 1)},${H - pad}"/>`;
      svg += `<polyline class="ln" points="${pts.join(" ")}"/>`;
    }
    bs.forEach((b, i) => { if (i % 3 === 0) svg += `<text class="lbl" x="${x(i)}" y="${H - 4}" text-anchor="middle">${b.start.slice(5)}</text>`; });
    const total = vals.reduce((a, b) => a + b, 0);
    const unit = { day: "天", week: "週", month: "月" }[period];
    el.innerHTML = `<div class="chart"><svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none">${svg}</svg></div><div class="sub" style="font:500 11px var(--mono);color:var(--faint)">近 ${vals.length} ${unit}合計 ${Math.round(total * 100) / 100}</div>`;
  },
});
