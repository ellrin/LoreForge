// series: one series as a small chart (bar / line / area) of its buckets.
ChronBlocks.add("series", {
  title: (b, ctx) => ((ctx.series || []).find((s) => s.id === b.series) || {}).name || "數值",
  async render(el, block, ctx) {
    const bs = await ctx.api.buckets(ctx.pid, block.series, block.period || "week");
    const vals = bs.map((b) => b.value ?? 0), max = Math.max(1, ...vals);
    const W = 600, H = 150, pad = 18, bw = (W - pad * 2) / Math.max(1, vals.length);
    let svg = `<line class="ax" x1="${pad}" y1="${H - pad}" x2="${W - pad}" y2="${H - pad}"/>`;
    if ((block.chart || "bar") === "bar") {
      vals.forEach((v, i) => { const h = (H - pad * 2) * v / max; svg += `<rect class="b" x="${pad + i * bw + 3}" y="${H - pad - h}" width="${bw - 6}" height="${h}" rx="2"/>`; });
    } else {
      const pts = vals.map((v, i) => `${pad + i * bw + bw / 2},${H - pad - (H - pad * 2) * v / max}`).join(" ");
      svg += `<polyline class="ln" points="${pts}"/>`;
    }
    bs.forEach((b, i) => { if (i % 3 === 0) svg += `<text class="lbl" x="${pad + i * bw + bw / 2}" y="${H - 4}" text-anchor="middle">${b.start.slice(5)}</text>`; });
    const total = vals.reduce((a, b) => a + b, 0);
    el.innerHTML = `<div class="chart"><svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="none">${svg}</svg></div><div class="sub" style="font:500 11px var(--mono);color:var(--faint)">近 ${vals.length} 週合計 ${total}</div>`;
  },
});
