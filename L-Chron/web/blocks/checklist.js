// checklist: tactile check rows with live completion bar and counter.
ChronBlocks.add("checklist", {
  title: (b, ctx) => (ctx.progress.find((r) => r.milestone === b.milestone) || {}).title || "清單",
  meta: (b, ctx) => {
    const m = (ctx.milestones || []).find((x) => x.id === b.milestone);
    if (!m || m.progress.kind !== "checklist") return "CHECKLIST";
    const items = m.progress.items || [];
    return `${items.filter((x) => x.done).length}/${items.length}`;
  },
  render(el, block, ctx) {
    const { esc } = ChronBlocks.util;
    const ms = ctx.milestones || [];
    const m = ms.find((x) => x.id === block.milestone);
    if (!m || m.progress.kind !== "checklist") { el.innerHTML = `<div class="set-empty">這個里程碑不是勾選清單。</div>`; return; }
    const items = m.progress.items || [];
    const done = items.filter((it) => it.done).length;
    const pct = items.length ? Math.round((done / items.length) * 100) : 0;
    el.innerHTML = `<div class="check-head"><div class="bar ${pct === 100 ? "done" : ""}"><i style="width:${pct}%"></i></div><span>${done} / ${items.length} (${pct}%)</span></div>`
      + (items.map((it, i) => `<label class="check${it.done ? " is-done" : ""}"><input type="checkbox" data-i="${i}" ${it.done ? "checked" : ""}><span>${esc(it.text)}</span></label>`).join("") || `<div class="set-empty">清單是空的。</div>`);
    el.querySelectorAll("input[data-i]").forEach((cb) => (cb.onchange = async () => {
      m.progress.items[+cb.dataset.i].done = cb.checked;
      try { await ctx.api.putMilestones(ctx.pid, ms); ctx.open("dashboard"); }
      catch (e) { cb.checked = !cb.checked; m.progress.items[+cb.dataset.i].done = cb.checked; LoreShell.toast(e.message, { err: true }); }
    }));
  },
});
