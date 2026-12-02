// ring: one milestone as a ring.
ChronBlocks.add("ring", {
  title: (b, ctx) => (ctx.progress.find((r) => r.milestone === b.milestone) || {}).title || "進度",
  render(el, block, ctx) {
    const r = ctx.progress.find((x) => x.milestone === block.milestone);
    const pct = r ? r.value.pct : 0, C = 2 * Math.PI * 38;
    el.innerHTML = `<div class="ring"><svg viewBox="0 0 100 100"><circle class="track" cx="50" cy="50" r="38" stroke-width="9" fill="none"/>
      <circle class="val" cx="50" cy="50" r="38" stroke-width="9" fill="none" stroke-dasharray="${C}" stroke-dashoffset="${C * (1 - pct / 100)}" transform="rotate(-90 50 50)"/>
      <text class="num" x="50" y="57" text-anchor="middle">${Math.round(pct)}</text></svg><div>${ChronBlocks.util.esc(r ? r.value.detail : "")}</div></div>`;
  },
});
