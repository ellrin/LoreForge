// 文獻 of a piece of research (LoreResearch, /research.js): find, pick with ✓ and ✕, fetch the picked
// ones, then a review of them in L-Paper.
(() => {
  const { h, sec, chips, style } = LoreResearch;
  style(`
.rp-row { display: grid; grid-template-columns: 1fr 84px auto; gap: 2px 18px; padding: 13px 4px; border-bottom: 1px solid var(--line); align-items: center; }
.rp-t { grid-column: 1; border: 0; background: none; color: var(--text); text-align: left; padding: 0; font: 600 14.5px/1.45 var(--sans); cursor: pointer; }
.rp-t:hover { color: var(--accent-text); }
.rp-s { grid-column: 1; color: var(--muted); font-size: 13px; }
.rp-s a, .rp-s button { border: 0; background: none; padding: 0; font: inherit; color: var(--accent-text); cursor: pointer; text-decoration: none; }
.rp-s a:hover, .rp-s button:hover { text-decoration: underline; }
.rp-s .bad { color: var(--warn); }
.rp-n { grid-column: 2; grid-row: 1 / span 2; text-align: right; font: 500 12.5px var(--mono); color: var(--muted); }
.rp-p { grid-column: 3; grid-row: 1 / span 2; display: flex; gap: 8px; }
.rp-p button { width: 36px; height: 36px; padding: 0; border-radius: 50%; border: 1px solid var(--line-strong); background: none; color: var(--faint); display: grid; place-items: center; cursor: pointer; }
.rp-p button > span { display: grid; }
.rp-p svg.i { width: 17px; height: 17px; }
.rp-p button:hover { color: var(--text); border-color: var(--text); }
.rp-row.picked .yes { background: var(--accent); border-color: var(--accent); color: var(--accent-ink); }
.rp-row.dropped .no { border-color: var(--text); color: var(--text); }
.rp-row.dropped .rp-t, .rp-row.dropped .rp-s, .rp-row.dropped .rp-n { opacity: .45; }
.rp-a { grid-column: 1 / -1; margin: 8px 0 2px; max-width: 78ch; color: var(--muted); font-size: 14px; line-height: 1.7; }
.rp-words { margin: 0 0 22px; }
.rp-none { color: var(--muted); padding: 30px 4px; }
`);
  const SHOW = [["all", "全部", () => true], ["found", "還沒看", (p) => p.pick === "found"], ["picked", "選好的", (p) => p.pick === "picked"], ["dropped", "不要的", (p) => p.pick === "dropped"]];
  let show = "all", words = null, seen = new Set(), failed = {}, kept = null;

  const by = (p) => [p.authors.length > 3 ? `${p.authors.slice(0, 3).join("、")} 等` : p.authors.join("、"), p.year, p.venue].filter(Boolean).join(" · ");

  function draw(v, ui) {
    const find = async () => {
      const r = await ui.api("POST", "find", words ? { queries: words } : {});
      words = null; show = "all"; kept = null;
      ui.set(r.view);
      LoreShell.toast(r.added ? `多了 ${r.added} 篇` : "沒有新的文獻");
      for (const n of r.notes ?? []) LoreShell.toast(n, { err: true });
    };
    if (!v.papers.length && !words) words = [...v.keywords];
    if (words) {
      return {
        body: [sec("用哪些字找"), h("div", { class: "rp-words" }, chips(words, (l) => (words = l), "再加一個"))],
        primary: { label: "找文獻", busy: "正在找文獻", run: async () => { if (!words.length) throw new Error("先加一個搜尋用的字"); await find(); } },
      };
    }
    const choose = async (p, pick) => {
      try { ui.set(await ui.api("PUT", "papers", { id: p.id, pick: p.pick === pick ? "found" : pick })); } catch (e) { LoreShell.toast(e.message, { err: true }); }
    };
    const fetchThem = async (ids) => {
      const r = await ui.api("POST", "fetch", { ids: ids ?? missing.map((p) => p.id) });
      for (const a of r.added) delete failed[a.id];
      for (const f of r.failed) failed[f.id] = f;
      ui.set(r.view);
      if (r.failed.length) LoreShell.toast(`${r.failed.length} 篇下載不到，原因寫在那一篇下面`, { err: true });
      else if (r.added.length) LoreShell.toast(`${r.added.length} 篇進了書庫`);
    };
    const picked = v.papers.filter((p) => p.pick === "picked"), here = picked.filter((p) => p.reader);
    const missing = picked.filter((p) => !p.reader && !failed[p.id]);
    // one without an open copy cannot be fetched: it kept the review behind a download that never works
    const open = missing.filter((p) => p.pdf_url || p.arxiv), todo = open.length || here.length ? open : missing;
    const review = async () => {
      const port = await LoreLinks.ensure("pc", { onWait: () => LoreShell.toast("正在開啟 L-Paper…") });
      if (!port) throw new Error("L-Paper 沒有開啟，請開啟後再按一次");
      const r = await fetch(`http://127.0.0.1:${port}/api/research/${v.id}/review`, { method: "POST", headers: { "content-type": "application/json" }, body: "{}" });
      const b = await r.json().catch(() => ({}));
      if (!r.ok) throw new Error(b.error || `L-Paper：${r.status}`);
      LoreLinks.open("pc", { booksetup: b.setup });
    };
    const written = v.stages.find((s) => s.stage === "literature").links.find((l) => l.app === "pc");

    // a filter keeps the rows he just decided on until he picks a filter again: a row never jumps away under the pointer
    const test = SHOW.find((s) => s[0] === show)[2];
    kept ??= new Set(v.papers.filter(test).map((p) => p.id));
    const list = v.papers.filter((p) => kept.has(p.id));
    const row = (p) => {
      const f = failed[p.id] ?? (p.pick === "picked" && !p.reader && here.length && !p.pdf_url && !p.arxiv ? { error: "沒有開放取用的 PDF", url: p.url } : null);
      return h("article", { class: `rp-row ${p.pick}` },
        h("button", { type: "button", class: "rp-t", "aria-expanded": String(seen.has(p.id)), onclick: () => { seen.has(p.id) ? seen.delete(p.id) : seen.add(p.id); ui.redraw(); } }, p.title),
        h("div", { class: "rp-s" }, by(p),
          p.reader && [" · ", h("a", { href: `/?paper=${p.reader}` }, "已在書庫")],
          f && !p.reader && [h("span", { class: "bad" }, ` · ${f.error} `), f.url && h("a", { href: f.url, target: "_blank", rel: "noopener" }, "開網頁"), " · ", h("button", { type: "button", title: "自己下載放進書庫後按這裡，會對上這一篇", onclick: () => ui.run("正在下載", () => fetchThem([p.id])) }, "再試一次")]),
        h("div", { class: "rp-n", title: "被引用次數" }, p.citations != null ? `引用 ${p.citations}` : ""),
        h("div", { class: "rp-p" },
          h("button", { type: "button", class: "no", "aria-label": "不要", "aria-pressed": String(p.pick === "dropped"), icon: "x", onclick: () => choose(p, "dropped") }),
          h("button", { type: "button", class: "yes", "aria-label": "選這篇", "aria-pressed": String(p.pick === "picked"), icon: "check", onclick: () => choose(p, "picked") })),
        seen.has(p.id) && h("p", { class: "rp-a" }, p.abstract || "沒有摘要"));
    };
    const seg = h("div", { class: "seg", role: "group", "aria-label": "顯示" }, SHOW.map(([id, label, t]) => h("button", { type: "button", "aria-pressed": String(show === id), onclick: () => { show = id; kept = null; ui.redraw(); } }, `${label} ${v.papers.filter(t).length}`)));
    const primary = todo.length ? { label: `下載選好的 ${todo.length} 篇`, busy: "正在下載", run: () => fetchThem() }
      : here.length && !written ? { label: "整理成綜述", busy: "正在開 L-Paper", run: review } : undefined;
    return {
      primary,
      body: [sec("文獻", null, [written && h("button", { type: "button", class: "ghost", icon: "book", onclick: () => LoreLinks.open("pc", { path: written.key }) }, "看綜述"), seg, h("button", { type: "button", class: "ghost", icon: "search", onclick: () => { words = [...v.keywords]; ui.redraw(); } }, "用別的字找")]),
        list.length ? list.map(row) : h("p", { class: "rp-none" }, "這裡沒有文獻")],
    };
  }
  LoreResearch.page({ stage: "literature", draw, opened: () => { show = "all"; words = kept = null; seen = new Set(); failed = {}; } });
})();
