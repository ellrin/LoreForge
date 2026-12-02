// digest: the newest summary of a period. In week view, a missing one can be made on the spot.
ChronBlocks.add("digest", {
  title: (b) => ({ day: "今日摘要", week: "本週摘要", month: "本月摘要" })[b.period || "week"],
  async render(el, block, ctx) {
    const { esc, isoWeek } = ChronBlocks.util;
    const period = block.period || "week";
    const ds = await ctx.api.digests(ctx.pid, period);
    const last = ds.length ? ds[ds.length - 1] : null;
    if (last && last.text) { el.innerHTML = `<div class="digest">${esc(last.text)}</div>`; return; }
    el.innerHTML = `<div class="digest set-empty">還沒有摘要。</div>`;
    if (period !== "week") return;
    const b = document.createElement("button");
    b.className = "btn small"; b.textContent = "產生本週摘要";
    b.onclick = async () => {
      b.disabled = true; b.textContent = "產生中…";
      try { await ctx.api.rebuildDigest(ctx.pid, isoWeek(ctx.today)); ctx.open(ctx.view, ctx.filter); }
      catch (e) { b.disabled = false; b.textContent = "產生本週摘要"; LoreShell.toast(e.message, { err: true }); }
    };
    el.append(b);
  },
});
