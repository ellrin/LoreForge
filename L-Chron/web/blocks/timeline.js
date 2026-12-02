// timeline (block form): the last days with their summary line; 展開 shows the items.
ChronBlocks.add("timeline", {
  title: "時間軸",
  async render(el, block, ctx) {
    const cells = await ctx.api.timeline(ctx.pid, { zoom: "day", range: block.range || "30d" });
    ChronTimeline.draw(el, cells.slice(0, 5), ctx);
    const more = document.createElement("button");
    more.className = "tl-toggle"; more.textContent = "完整時間軸 →";
    more.onclick = () => ctx.open("timeline", {});
    el.append(more);
  },
});
window.ChronTimeline = {
  draw(el, cells, ctx) {
    const { esc } = ChronBlocks.util;
    const wk = ["日", "一", "二", "三", "四", "五", "六"];
    const tl = document.createElement("div");
    tl.className = "tl";
    for (const c of cells) {
      const n = c.entries.length + c.values.length + c.done.length + c.feed.length;
      if (!n && !c.digest) continue;
      const cell = document.createElement("div");
      cell.className = "tl-cell";
      const dt = new Date(c.start);
      const head = c.digest || (c.entries[0] ? c.entries[0].text : c.feed[0] ? c.feed[0].title : "");
      const items = [
        ...c.entries.map((e) => `<div class="tl-item"><span class="k">紀錄</span><span>${esc(e.text)}${e.refs && e.refs.length ? ` <span class="chip">${e.refs.length} 個連結</span>` : ""}</span></div>`),
        ...c.values.map((v) => `<div class="tl-item"><span class="k val">數值</span><span>${esc(v.series)} ${esc(v.value)}</span></div>`),
        ...c.done.map((t) => `<div class="tl-item"><span class="k done">完成</span><span>${esc(t)}</span></div>`),
        ...c.feed.map((f) => `<div class="tl-item"><span class="k feed">動態</span><span>${esc(f.title)}：${esc(f.summary)}</span></div>`),
      ].join("");
      cell.innerHTML = `<div class="tl-date">${c.start.slice(5)}<small>週${wk[dt.getDay()]}</small></div>
        <div class="tl-body"><div class="tl-digest">${esc(head)}</div>${n > 1 || c.digest ? `<button class="tl-toggle">${n} 項 ▾</button>` : ""}<div class="tl-items">${items}</div></div>`;
      const tg = cell.querySelector(".tl-toggle");
      if (tg) tg.onclick = () => cell.classList.toggle("open");
      tl.append(cell);
    }
    if (!tl.children.length) tl.innerHTML = `<div class="set-empty">這段時間還沒有紀錄。</div>`;
    el.append(tl);
  },
};
