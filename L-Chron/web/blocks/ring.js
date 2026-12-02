// ring: L-Deck / L-Shelf dual-ring telemetry dial with outer dotted tick scale and HUD readout.
ChronBlocks.add("ring", {
  title: (b, ctx) => (ctx.progress.find((r) => r.milestone === b.milestone) || {}).title || "進度",
  render(el, block, ctx) {
    const { esc, stateText, daysTo } = ChronBlocks.util;
    const r = ctx.progress.find((x) => x.milestone === block.milestone);
    const v = r ? r.value : { pct: 0, detail: "", state: null, due: null };
    const pct = Math.max(0, Math.min(100, v.pct || 0));
    const C = 2 * Math.PI * 36;
    const st = v.state || (pct >= 100 ? "done" : "");
    const due = v.due ? `${v.due.slice(5)} · ${daysTo(v.due, ctx.today) >= 0 ? "剩 " + daysTo(v.due, ctx.today) + " 天" : "已過 " + -daysTo(v.due, ctx.today) + " 天"}` : "無期限";
    el.innerHTML = `<div class="ring ${st}">
      <div class="ring-dial">
        <svg viewBox="0 0 100 100" aria-hidden="true">
          <circle class="ticks" cx="50" cy="50" r="46" stroke-width="1.2" fill="none"/>
          <circle class="track" cx="50" cy="50" r="36" stroke-width="7.5" fill="none"/>
          <circle class="val" cx="50" cy="50" r="36" stroke-width="7.5" fill="none" stroke-dasharray="${C}" stroke-dashoffset="${C * (1 - pct / 100)}" transform="rotate(-90 50 50)"/>
        </svg>
        <div class="ring-center"><span class="ring-num">${Math.round(pct)}</span><span class="ring-unit">%</span></div>
      </div>
      <div class="ring-info">
        <div class="ring-detail">${esc(v.detail || (r ? r.title : ""))}</div>
        <div class="ring-meta">${esc(due)}</div>
        ${st ? `<div><span class="lab ${st === "done" ? "ok" : st === "behind" ? "rg2" : st === "overdue" ? "err" : "rg0"}">${esc(stateText[st] || st)}</span></div>` : ""}
      </div>
    </div>`;
  },
});
