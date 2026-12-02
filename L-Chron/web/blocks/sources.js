// sources: each source's schedule, status LED, last run, and next run.
ChronBlocks.add("sources", {
  title: "來源",
  async render(el, block, ctx) {
    const { esc } = ChronBlocks.util;
    if (ctx.api.isDemo()) { el.innerHTML = `<div class="set-empty">示範模式無排程來源。</div>`; return; }
    const rows = await ctx.api.sources(ctx.pid);
    if (!rows.length) { el.innerHTML = `<div class="set-empty">尚無來源。</div>`; return; }
    const t = (s) => (s ? s.replace("T", " ").slice(5, 16) : "—");
    el.innerHTML = `<div class="feed-list">${rows.map(({ source: s, last, next }) => {
      const dot = s.paused ? "" : last && last.errors && last.errors.length ? "err" : "ok";
      return `<div class="feed-item">
        <span class="ft" style="display:flex;align-items:center;gap:7px"><i class="pdot ${dot}"></i>${esc(s.name)}${s.paused ? "（暫停）" : ""}</span>
        <span class="fm">資料夾「${esc(s.folder)}」· 上次 ${last ? t(last.started) + ` · 新 ${last.new_items} 則` + (last.errors.length ? " · 有錯誤" : "") : "—"} · 下次 ${t(next)}</span>
      </div>`;
    }).join("")}</div>`;
  },
});
