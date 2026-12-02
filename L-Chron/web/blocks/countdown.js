// countdown: days to an anchor date or a milestone's deadline.
ChronBlocks.add("countdown", {
  title: (b) => (b.anchor ? "距離" + b.anchor : "距離期限"),
  render(el, block, ctx) {
    const { daysTo, esc } = ChronBlocks.util;
    let date = null;
    if (block.anchor) date = ((ctx.project.anchor || []).find((a) => a.name === block.anchor) || {}).date;
    else { const r = ctx.progress.find((x) => x.milestone === block.milestone); date = r && r.value.due; }
    if (!date) { el.innerHTML = `<div class="count"><span class="u">無期限</span></div>`; return; }
    const n = daysTo(date, ctx.today);
    el.innerHTML = `<div class="count"><span class="n">${Math.abs(n)}</span><span class="u">${n >= 0 ? "天" : "天前"}</span></div><div style="color:var(--muted);font-size:12.5px">${esc(date)}</div>`;
  },
});
