// timeline (block form): the last days with their summary line; 展開 shows the items.
ChronBlocks.add("timeline", {
  title: "時間軸",
  async render(el, block, ctx) {
    const cells = await ctx.api.timeline(ctx.pid, { zoom: "day", range: block.range || "30d" });
    ChronTimeline.draw(el, cells.slice(0, 5), ctx, { zoom: "day" });
    const more = document.createElement("button");
    more.className = "tl-toggle"; more.textContent = "完整時間軸 →";
    more.onclick = () => ctx.open("timeline", {});
    el.append(more);
  },
});

// The timeline list shared by the block and the full view. Names (series, milestones) come
// from ctx.sname / ctx.mname; entries can be edited and deleted in place.
window.ChronTimeline = {
  draw(el, cells, ctx, opts) {
    const { esc, isoWeek } = ChronBlocks.util;
    const zoom = (opts && opts.zoom) || "day";
    const wk = ["日", "一", "二", "三", "四", "五", "六"];
    const sname = ctx.sname || ((x) => x), mname = ctx.mname || ((x) => x);
    const reload = () => ctx.open(ctx.view, ctx.filter);
    const tl = document.createElement("div");
    tl.className = "tl";
    for (const c of cells) {
      const n = c.entries.length + c.values.length + c.done.length + c.feed.length;
      if (!n && !c.digest) continue;
      const cell = document.createElement("div");
      const single = n === 1 && !c.digest;
      // Only day-level cells auto-expand when jumped to by date; week/month cells stay collapsed so large periods stay scannable.
      cell.className = "tl-cell" + (single || (opts?.expand && zoom === "day") ? " open" : "");
      const dt = new Date(c.start + "T00:00:00");
      const sortedEntries = zoom === "day"
        ? c.entries
        : [...c.entries].sort((a, b) => (b.date + (b.time || "")).localeCompare(a.date + (a.time || "")));
      const head = c.digest || (sortedEntries[0] ? sortedEntries[0].text : c.feed[0] ? c.feed[0].title : "");
      const label = zoom === "month" ? `<div class="tl-date">${c.start.slice(0, 7)}</div>`
        : zoom === "week" ? `<div class="tl-date">${c.start.slice(5)}<small>～${c.end.slice(5)}</small></div>`
        : `<div class="tl-date">${c.start.slice(5)}<small>週${wk[dt.getDay()]}</small></div>`;
      const vals = c.values.map((v) => `<div class="tl-item"><span class="k val">數值</span><span>${esc(sname(v.series))} ${esc(v.names && v.names.length ? v.names.join("、") : v.value)}</span></div>`);
      const dones = c.done.map((t) => `<div class="tl-item"><span class="k done">完成</span><span>${esc(mname(t))}</span></div>`);
      const feeds = c.feed.map((f) => `<div class="tl-item"><span class="k feed">動態</span><span>${esc(f.title)}：${esc(f.summary)}</span></div>`);
      cell.innerHTML = `${label}<div class="tl-body">${single ? "" : `<div class="tl-digest">${esc(head)}</div>`}${n > 1 || c.digest ? `<button class="tl-toggle">${n} 項 ▾</button>` : ""}<div class="tl-items"></div></div>`;
      const items = cell.querySelector(".tl-items");
      for (const e of sortedEntries) items.append(entryRow(e));
      items.insertAdjacentHTML("beforeend", [...vals, ...dones, ...feeds].join(""));
      if (zoom === "week" || zoom === "month") {
        const b = document.createElement("button");
        const word = zoom === "month" ? "月摘要" : "週摘要";
        const idle = c.digest ? `更新${word}` : `整理${word}`;
        b.className = "btn small"; b.textContent = idle;
        b.onclick = async () => {
          b.disabled = true; b.textContent = "整理中…";
          const period = zoom === "month"
            ? { period: "month", year: Number(c.start.slice(0, 4)), month: Number(c.start.slice(5, 7)) }
            : isoWeek(c.start);
          try { await ctx.api.rebuildDigest(ctx.pid, period); reload(); }
          catch (err) { b.disabled = false; b.textContent = idle; LoreShell.toast(err.message, { err: true }); }
        };
        cell.querySelector(".tl-body").insertBefore(b, items);
      }
      const tg = cell.querySelector(".tl-toggle");
      if (tg) {
        const sync = () => tg.setAttribute("aria-expanded", String(cell.classList.contains("open")));
        tg.onclick = () => { cell.classList.toggle("open"); sync(); };
        sync();
      }
      tl.append(cell);
    }
    if (!tl.children.length) tl.innerHTML = `<div class="set-empty">這段時間還沒有紀錄。</div>`;
    el.append(tl);

    function entryRow(e) {
      const row = document.createElement("div");
      row.className = "tl-item";
      const ms = e.milestone ? ` <span class="chip">${esc(mname(e.milestone))}</span>` : "";
      row.innerHTML = `<span class="k">紀錄</span><span class="et">${esc(e.text)}${ms}${e.refs && e.refs.length ? ` <span class="chip">${e.refs.length} 個連結</span>` : ""}</span><span class="eact"><button class="ico" title="編輯" data-a="edit">${icon("pen").outerHTML}</button><button class="ico" title="刪除" data-a="del">${icon("trash").outerHTML}</button></span>`;
      row.querySelector('[data-a="edit"]').onclick = () => {
        const ta = document.createElement("textarea");
        ta.className = "set-input"; ta.value = e.text; ta.rows = 2; ta.style.flex = "1";
        const ok = document.createElement("button"); ok.className = "btn small primary"; ok.textContent = "存";
        const no = document.createElement("button"); no.className = "ghost"; no.textContent = "取消";
        row.replaceChildren(ta, ok, no);
        ta.focus();
        no.onclick = reload;
        ok.onclick = async () => {
          const text = ta.value.trim();
          if (!text) { LoreShell.toast("內容不能是空的", { err: true }); return; }
          try { await ctx.api.putEntry(ctx.pid, { ...e, text }); reload(); } catch (err) { LoreShell.toast(err.message, { err: true }); }
        };
      };
      row.querySelector('[data-a="del"]').onclick = async (ev) => {
        // not confirm(): in the Mac app it returns a promise, so the entry went without asking
        if (!(await LoreShell.ask(ev.currentTarget, "刪除這一筆紀錄？", [{ label: "取消", value: null }, { label: "刪除", value: true, danger: true }]))) return;
        try { await ctx.api.deleteEntry(ctx.pid, e.id); reload(); } catch (err) { LoreShell.toast(err.message, { err: true }); }
      };
      return row;
    }
  },
};
