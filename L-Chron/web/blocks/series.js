// series: Precision Telemetry Chart (bar / line / area) with unstretched responsive SVG,
// KPI headline + trend delta, dashed reference gridlines, gradient fills, and hover readout.
ChronBlocks.add("series", {
  title: (b, ctx) => ((ctx.series || []).find((s) => s.id === b.series) || {}).name || "數值",
  async render(el, block, ctx) {
    const { esc } = ChronBlocks.util;
    const period = block.period || "week";
    const sdef = (ctx.series || []).find((s) => s.id === block.series) || {};
    const unit = sdef.unit || "";
    const bs = await ctx.api.buckets(ctx.pid, block.series, period);
    if (!bs.length) {
      el.innerHTML = `<div class="set-empty">這段期間還沒有數值紀錄。</div>`;
      return;
    }

    const vals = bs.map((b) => b.value ?? 0);
    const nonZero = vals.filter((v) => v > 0);
    const total = vals.reduce((a, b) => a + b, 0);
    const latest = vals[vals.length - 1];
    const prev = vals.length >= 2 ? vals[vals.length - 2] : null;
    const isLast = sdef.aggregate === "last" || block.chart === "line" || block.chart === "area";
    const headline = isLast ? latest : total;
    const fmt = (n) => (Number.isInteger(n) ? String(n) : String(Math.round(n * 100) / 100));
    const delta = prev != null ? latest - prev : null;
    const deltaTag = delta != null && delta !== 0
      ? `<span class="lab ${delta > 0 ? "ok" : "rg2"}">${delta > 0 ? "▲ +" : "▼ "}${fmt(delta)}${esc(unit)}</span>`
      : "";
    const pUnit = { day: "天", week: "週", month: "月" }[period] || "期";
    const avg = nonZero.length ? total / vals.length : 0;

    const kpi = document.createElement("div");
    kpi.className = "chart-kpi";
    kpi.innerHTML = `<div class="chart-val"><b>${fmt(headline)}</b><span>${esc(unit)}${isLast ? " · 最新" : ` · 近 ${vals.length} ${pUnit}累計`}</span></div>
      <div class="chart-sub">${deltaTag}<span>均 ${fmt(avg)}${esc(unit)}</span></div>`;
    el.append(kpi);

    const wrap = document.createElement("div");
    wrap.className = "chart";
    const tip = document.createElement("div");
    tip.className = "chart-tip";
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    wrap.append(svg, tip);
    el.append(wrap);

    const uid = "cg_" + Math.random().toString(36).slice(2, 8);
    const chart = block.chart || "bar";

    const draw = () => {
      const W = Math.max(260, Math.round(wrap.clientWidth || 420));
      const H = Math.max(148, Math.round(wrap.clientHeight || 168));
      const padL = 34, padR = 10, padT = 14, padB = 22;
      const plotW = W - padL - padR, plotH = H - padT - padB;
      const rawMax = Math.max(...vals), rawMin = Math.min(...vals);
      const minV = isLast && rawMin > 0 && rawMax > rawMin ? Math.max(0, rawMin - (rawMax - rawMin) * 0.28) : 0;
      const maxV = Math.max(minV + 1, rawMax * (isLast ? 1.04 : 1.12));
      const spanV = maxV - minV;
      const bw = plotW / Math.max(1, vals.length);
      const xAt = (i) => padL + i * bw + bw / 2;
      const yAt = (v) => padT + plotH - ((v - minV) / spanV) * plotH;

      let out = `<defs>
        <linearGradient id="${uid}_bar" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="var(--accent)" stop-opacity="0.95"/>
          <stop offset="100%" stop-color="var(--accent-2)" stop-opacity="0.45"/>
        </linearGradient>
        <linearGradient id="${uid}_area" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="var(--accent-2)" stop-opacity="0.34"/>
          <stop offset="100%" stop-color="var(--accent-2)" stop-opacity="0.01"/>
        </linearGradient>
      </defs>`;

      // 3 dashed gridlines + Y ticks
      for (let t = 0; t <= 2; t++) {
        const frac = t / 2;
        const yv = padT + plotH * (1 - frac);
        const val = minV + spanV * frac;
        out += `<line class="${t === 0 ? "ax" : "grid-ln"}" x1="${padL}" y1="${yv.toFixed(1)}" x2="${W - padR}" y2="${yv.toFixed(1)}"/>`;
        out += `<text class="lbl" x="${padL - 6}" y="${(yv + 3.5).toFixed(1)}" text-anchor="end">${fmt(val)}</text>`;
      }

      if (chart === "bar") {
        const gap = Math.min(8, bw * 0.24);
        const barW = Math.max(4, bw - gap);
        vals.forEach((v, i) => {
          const yv = yAt(v);
          const bh = Math.max(2, padT + plotH - yv);
          out += `<rect class="b" data-i="${i}" x="${(xAt(i) - barW / 2).toFixed(1)}" y="${yv.toFixed(1)}" width="${barW.toFixed(1)}" height="${bh.toFixed(1)}" rx="3" fill="url(#${uid}_bar)" opacity="${i === vals.length - 1 ? "1" : "0.82"}"/>`;
        });
      } else {
        const pts = vals.map((v, i) => `${xAt(i).toFixed(1)},${yAt(v).toFixed(1)}`);
        if (vals.length) {
          out += `<polygon fill="url(#${uid}_area)" points="${xAt(0).toFixed(1)},${(padT + plotH).toFixed(1)} ${pts.join(" ")} ${xAt(vals.length - 1).toFixed(1)},${(padT + plotH).toFixed(1)}"/>`;
        }
        out += `<polyline class="ln" points="${pts.join(" ")}"/>`;
        vals.forEach((v, i) => {
          out += `<circle class="pt" data-i="${i}" cx="${xAt(i).toFixed(1)}" cy="${yAt(v).toFixed(1)}" r="${i === vals.length - 1 ? 4 : 3}"/>`;
        });
      }

      const step = Math.max(1, Math.ceil(bs.length / Math.max(3, Math.floor(plotW / 56))));
      bs.forEach((b, i) => {
        if (i % step === 0 || i === bs.length - 1) {
          out += `<text class="lbl" x="${xAt(i).toFixed(1)}" y="${H - 5}" text-anchor="middle">${b.start.slice(5)}</text>`;
        }
      });

      svg.setAttribute("viewBox", `0 0 ${W} ${H}`);
      svg.innerHTML = out;

      svg.querySelectorAll("[data-i]").forEach((elItem) => {
        const i = +elItem.dataset.i;
        elItem.addEventListener("mouseenter", () => {
          tip.textContent = `${bs[i].start.slice(5)} · ${fmt(vals[i])}${unit ? " " + unit : ""}`;
          tip.classList.add("show");
        });
        elItem.addEventListener("mouseleave", () => tip.classList.remove("show"));
      });
    };

    new ResizeObserver(draw).observe(wrap);
  },
});
