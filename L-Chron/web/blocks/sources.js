// sources: each source's schedule, last run and next run (summaries only are kept).
ChronBlocks.add("sources", {
  title: "來源",
  async render(el, block, ctx) {
    const { esc } = ChronBlocks.util;
    if (ctx.api.isDemo()) { el.innerHTML = `<div class="set-empty">尚無來源。</div>`; return; }
    const rows = await ctx.api.sources(ctx.pid);
    if (!rows.length) { el.innerHTML = `<div class="set-empty">尚無來源。</div>`; return; }
    const t = (s) => (s ? s.replace("T", " ").slice(5, 16) : "—");
    el.innerHTML = rows.map(({ source: s, last, next }) => `<div class="feed-item"><span class="ft">${esc(s.name)}${s.paused ? "（暫停）" : ""}</span>
      <span class="fm">存到「${esc(s.folder)}」・上次 ${last ? t(last.started) + `・新 ${last.new_items} 則` + (last.errors.length ? "・有錯誤" : "") : "—"}・下次 ${t(next)}</span></div>`).join("");
  },
});
