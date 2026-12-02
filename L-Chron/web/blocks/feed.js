// feed: editorial-telemetry summary cards (no full text kept, link to source).
ChronBlocks.add("feed", {
  title: (b) => "動態 · " + (b.folder || ""),
  async render(el, block, ctx) {
    const { esc } = ChronBlocks.util;
    const items = (await ctx.api.feed(ctx.pid, block.folder)).slice(0, block.limit || 5);
    const hostOf = (u) => { try { return new URL(u).hostname.replace(/^www\./, ""); } catch { return "來源"; } };
    el.innerHTML = items.length
      ? `<div class="feed-list">${items.map((f) => `<article class="feed-item">
          <span class="ft">${esc(f.title)}</span>
          <span class="fs">${esc(f.summary)}</span>
          <span class="fm"><span>${f.date.slice(5)} ${f.time || ""}</span><span>·</span><a href="${esc(f.url)}" target="_blank" rel="noopener">${esc(hostOf(f.url))} ↗</a></span>
        </article>`).join("")}</div>`
      : `<div class="set-empty">還沒有動態。</div>`;
  },
});
