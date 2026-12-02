// countdown: Telemetry Countdown with tabular numeral, urgency tone, and segmented time ruler.
ChronBlocks.add("countdown", {
  title: (b) => (b.anchor ? "距離" + b.anchor : "距離期限"),
  render(el, block, ctx) {
    const { daysTo, esc } = ChronBlocks.util;
    let date = null;
    if (block.anchor) date = ((ctx.project.anchor || []).find((a) => a.name === block.anchor) || {}).date;
    else { const r = ctx.progress.find((x) => x.milestone === block.milestone); date = r && r.value.due; }
    if (!date) { el.innerHTML = `<div class="count"><span class="u">尚未設定</span></div>`; return; }

    const n = daysTo(date, ctx.today);
    const cls = n < 0 ? "past" : n <= 14 ? "urgent" : "";
    const created = ctx.project && ctx.project.created ? ctx.project.created : ctx.today;
    const span = Math.max(1, daysTo(date, created));
    const elapsed = Math.max(0, Math.min(span, span - Math.max(0, n)));
    const segs = 14;
    const filled = n < 0 ? segs : Math.max(1, Math.round((elapsed / span) * segs));
    const ruler = Array.from({ length: segs }, (_, i) => `<i class="${i < filled ? "on" : ""}"></i>`).join("");
    const weeks = Math.floor(Math.abs(n) / 7);

    el.innerHTML = `<div class="count-card">
      <div class="count ${cls}"><span class="n">${Math.abs(n)}</span><span class="u">${n >= 0 ? "天" : "天前"}</span></div>
      <div class="count-ruler ${cls}">${ruler}</div>
      <div class="count-meta"><span>${esc(date)}</span><span>${weeks > 0 ? `約 ${weeks} 週` : n === 0 ? "今天" : ""}</span></div>
    </div>`;
  },
});
