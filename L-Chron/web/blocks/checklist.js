// checklist: a checklist milestone's items; ticking one writes the milestone list back.
ChronBlocks.add("checklist", {
  title: (b, ctx) => (ctx.progress.find((r) => r.milestone === b.milestone) || {}).title || "清單",
  render(el, block, ctx) {
    const { esc } = ChronBlocks.util;
    if (ctx.api.isDemo()) {
      const demo = ["護照影本", "轉接頭", "常備藥", "雨具", "行動電源", "保險證明"];
      el.innerHTML = demo.map((t, i) => `<label class="check"><input type="checkbox" ${i < 2 ? "checked" : ""}> ${esc(t)}</label>`).join("");
      return;
    }
    const ms = ctx.milestones || [];
    const m = ms.find((x) => x.id === block.milestone);
    if (!m || m.progress.kind !== "checklist") { el.innerHTML = `<div class="set-empty">這個里程碑不是勾選清單。</div>`; return; }
    el.innerHTML = m.progress.items.map((it, i) => `<label class="check"><input type="checkbox" data-i="${i}" ${it.done ? "checked" : ""}> ${esc(it.text)}</label>`).join("") || `<div class="set-empty">清單是空的。</div>`;
    el.querySelectorAll("input[data-i]").forEach((cb) => (cb.onchange = async () => {
      m.progress.items[+cb.dataset.i].done = cb.checked;
      try { await ctx.api.putMilestones(ctx.pid, ms); ctx.open("dashboard"); }
      catch (e) { cb.checked = !cb.checked; m.progress.items[+cb.dataset.i].done = cb.checked; LoreShell.toast(e.message, { err: true }); }
    }));
  },
});
