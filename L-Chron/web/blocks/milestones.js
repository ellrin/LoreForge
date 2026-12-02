// milestones: HUD milestone hierarchy with status dots, guide rails, inline editable manual %,
// luminous progress bars, and monospace deadline readouts.
ChronBlocks.add("milestones", {
  title: "里程碑",
  meta: (b, ctx) => {
    const rows = ctx.progress || [];
    const done = rows.filter((r) => r.value && (r.value.state === "done" || r.value.pct >= 100)).length;
    return `${done} / ${rows.length}`;
  },
  render(el, block, ctx) {
    const { esc, pctText, stateText, daysTo } = ChronBlocks.util;
    const depthOf = {};
    for (const r of ctx.progress) depthOf[r.milestone] = r.parent ? (depthOf[r.parent] ?? 0) + 1 : 0;
    const max = (block.depth || 5) - 1;
    const manual = (id) => (ctx.milestones || []).find((m) => m.id === id && m.progress.kind === "manual");
    const list = document.createElement("div");
    list.className = "ms-list";

    for (const r of ctx.progress) {
      const dep = depthOf[r.milestone];
      if (dep > max) continue;
      const v = r.value;
      const st = v.state || (v.pct >= 100 ? "done" : "");
      const row = document.createElement("div");
      row.className = `mrow d${Math.min(dep, 2)}${st ? " st-" + st : ""}`;
      const due = v.due
        ? `${v.due.slice(5)} · ${daysTo(v.due, ctx.today) >= 0 ? "剩 " + daysTo(v.due, ctx.today) + " 天" : "已過 " + -daysTo(v.due, ctx.today) + " 天"}`
        : "無期限";
      row.innerHTML = `<i class="mdot"></i><span class="mt">${esc(r.title)}</span><span class="mp">${pctText(v)}</span>
        <div class="bar ${st}"><i style="width:${Math.max(0, Math.min(100, v.pct || 0))}%"></i></div>
        <div class="md">${v.detail ? `<span>${esc(v.detail)}</span>` : ""}<span>${due}</span>${st && block.show !== "pct" ? `<span class="st-tag st-${st}">${stateText[st] || ""}</span>` : ""}</div>`;
      row.onclick = () => ctx.open("timeline", { milestone: r.milestone });

      const m = manual(r.milestone);
      if (m) {
        const mp = row.querySelector(".mp");
        mp.classList.add("edit");
        mp.title = "點一下改百分比";
        mp.onclick = (e) => {
          e.stopPropagation();
          const inp = document.createElement("input");
          inp.type = "number"; inp.min = 0; inp.max = 100; inp.className = "set-input pct-in"; inp.value = Math.round(m.progress.pct);
          mp.replaceWith(inp); inp.focus(); inp.select();
          let done = false;
          const save = async () => {
            if (done) return; done = true;
            const n = Math.max(0, Math.min(100, Number(inp.value)));
            if (!Number.isFinite(n) || n === m.progress.pct) { ctx.open(ctx.view, ctx.filter); return; }
            m.progress.pct = n;
            try { await ctx.api.putMilestones(ctx.pid, ctx.milestones); } catch (err) { LoreShell.toast(err.message, { err: true }); }
            ctx.open(ctx.view, ctx.filter);
          };
          inp.onblur = save;
          inp.onkeydown = (ev) => {
            if (ev.key === "Enter") save();
            if (ev.key === "Escape") { done = true; ctx.open(ctx.view, ctx.filter); }
          };
        };
      }
      list.append(row);
    }
    if (!list.children.length) list.innerHTML = `<div class="set-empty">還沒有里程碑。</div>`;
    el.append(list);
  },
});
