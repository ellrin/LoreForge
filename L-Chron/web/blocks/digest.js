// digest: the latest summary of a period.
ChronBlocks.add("digest", {
  title: (b) => ({ day: "今日摘要", week: "本週摘要", month: "本月摘要" })[b.period || "week"],
  async render(el, block, ctx) {
    const ds = await ctx.api.digests(ctx.pid, block.period || "week");
    el.innerHTML = `<div class="digest">${ChronBlocks.util.esc(ds[0] ? ds[0].text : "還沒有摘要。")}</div>`;
  },
});
