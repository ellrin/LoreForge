// Block registry: one file per block kind (the list in lore-chron layout::BLOCKS). A block is
//   ChronBlocks.add(kind, { title?, meta?, render(el, params, ctx) })
// ctx = { pid, project, progress (rows), open(view, q), api: ChronApi }. Blocks read data only
// through ctx.api and never touch another block.
window.ChronBlocks = (function () {
  const kinds = {};
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  const pctText = (v) => (v.known === false ? "—" : Math.round(v.pct) + "%");
  const stateText = { done: "完成", overdue: "逾期", behind: "落後", on_track: "進度正常" };
  const daysTo = (iso, today) => Math.round((new Date(iso) - new Date(today)) / 864e5);
  const isoWeek = (iso) => {
    const d = new Date(iso + "T00:00:00Z");
    const dow = (d.getUTCDay() + 6) % 7;
    d.setUTCDate(d.getUTCDate() - dow + 3);
    const year = d.getUTCFullYear();
    const first = new Date(Date.UTC(year, 0, 4));
    const week = 1 + Math.round(((d - first) / 864e5 - 3 + ((first.getUTCDay() + 6) % 7)) / 7);
    return { period: "week", year, week };
  };
  return {
    add(kind, def) { kinds[kind] = def; },
    async render(block, ctx) {
      const el = document.createElement("section");
      el.className = "blk blk-type-" + block.type;
      el.style.gridColumn = `span ${Math.max(1, Math.min(12, block.span || 12))}`;
      const def = kinds[block.type];
      if (!def) { el.innerHTML = `<div class="blk-title">未知元件 ${esc(block.type)}</div>`; return el; }
      if (def.title) {
        const t = document.createElement("div");
        t.className = "blk-title";
        const label = typeof def.title === "function" ? def.title(block, ctx) : def.title;
        const meta = def.meta ? (typeof def.meta === "function" ? def.meta(block, ctx) : def.meta) : "";
        t.innerHTML = `<span>${esc(label)}</span>${meta ? `<span class="blk-meta">${esc(meta)}</span>` : ""}`;
        el.append(t);
      }
      const body = document.createElement("div");
      body.className = "blk-body-" + block.type;
      el.append(body);
      try { await def.render(body, block, ctx); } catch (e) { body.textContent = "讀不到：" + e.message; }
      return el;
    },
    util: { esc, pctText, stateText, daysTo, isoWeek },
  };
})();
