// milestones: the tree with percentages and deadline states.
ChronBlocks.add("milestones", {
  title: "里程碑",
  render(el, block, ctx) {
    const { esc, pctText, stateText, daysTo } = ChronBlocks.util;
    const depthOf = {};
    for (const r of ctx.progress) depthOf[r.milestone] = r.parent ? (depthOf[r.parent] ?? 0) + 1 : 0;
    const max = (block.depth || 5) - 1;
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
      el.append(row);
    }
  },
});
