// milestones: the tree with percentages and deadline states. A manual milestone's % can be
// typed in (click it → number → saved with the whole milestone list).
ChronBlocks.add("milestones", {
  title: "里程碑",
  render(el, block, ctx) {
    const { esc, pctText, stateText, daysTo } = ChronBlocks.util;
    const depthOf = {};
    for (const r of ctx.progress) depthOf[r.milestone] = r.parent ? (depthOf[r.parent] ?? 0) + 1 : 0;
    const max = (block.depth || 5) - 1;
    const manual = (id) => (ctx.milestones || []).find((m) => m.id === id && m.progress.kind === "manual");
    for (const r of ctx.progress) {
      const dep = depthOf[r.milestone];
      if (dep > max) continue;
      const v = r.value;
      const st = v.state || (v.pct >= 100 ? "done" : "");
      const row = document.createElement("div");
      row.className = `mrow d${Math.min(dep, 2)}`;
      const due = v.due ? `${v.due.slice(5)}・${daysTo(v.due, ctx.today) >= 0 ? "剩 " + daysTo(v.due, ctx.today) + " 天" : "已過 " + -daysTo(v.due, ctx.today) + " 天"}` : "無期限";
      row.innerHTML = `<span class="mt">${esc(r.title)}</span><span class="mp">${pctText(v)}</span>
        <div class="bar ${st}"><i style="width:${v.pct}%"></i></div>
        <div class="md"><span>${esc(v.detail || "")}</span><span>${due}</span>${st && block.show !== "pct" ? `<span class="st-${st}">${stateText[st] || ""}</span>` : ""}</div>`;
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
          inp.onkeydown = (ev) => { ev.stopPropagation(); if (ev.key === "Enter") save(); if (ev.key === "Escape") { done = true; ctx.open(ctx.view, ctx.filter); } };
          inp.onblur = save;
          inp.onclick = (ev) => ev.stopPropagation();
        };
      }
      el.append(row);
    }
  },
});
