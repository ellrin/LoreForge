// feed: the latest items of one folder (summaries only, with links).
ChronBlocks.add("feed", {
  title: (b) => "動態・" + (b.folder || ""),
  async render(el, block, ctx) {
    const { esc } = ChronBlocks.util;
    const items = (await ctx.api.feed(ctx.pid, block.folder)).slice(0, block.limit || 5);
    el.innerHTML = items.map((f) => `<div class="feed-item"><span class="ft">${esc(f.title)}</span><span>${esc(f.summary)}</span><span class="fm">${f.date.slice(5)} ${f.time || ""}・<a href="${esc(f.url)}" target="_blank" rel="noopener">來源</a></span></div>`).join("") || `<div class="set-empty">還沒有動態。</div>`;
  },
});
