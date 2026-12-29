// 簡報 of a piece of research (LoreResearch, /research.js): its decks, a new one from its paper or
// from L-Lab's record, N-017 duplicate title disambiguation, and general L-Chron project binding.
"use strict";
const SCResearch = (() => {
  const { h, docs } = LoreResearch;

  // N-017: when multiple decks share the same title, append a short distinguishing subtitle (slug or date).
  function labelDecks(list) {
    const counts = new Map();
    for (const l of list) counts.set(l.title, (counts.get(l.title) || 0) + 1);
    return list.map((l) => {
      if ((counts.get(l.title) || 0) <= 1) return l;
      const slug = (l.key || "").trim();
      const date = l.added ? `${Number(l.added.slice(5, 7))}/${Number(l.added.slice(8, 10))}` : "";
      const sub = slug && slug !== l.title ? slug : date;
      return sub ? { ...l, title: `${l.title} · ${sub}` } : l;
    });
  }

  LoreResearch.page({
    stage: "deck",
    draw(v) {
      const st = v.stages.find((s) => s.stage === "deck"), mine = labelDecks(st.links.filter((l) => l.app === "sc"));
      const make = { label: "做成簡報", plain: true, run: () => openPaperDeck(v) };
      const has = v.stages.flatMap((s) => s.links.filter((l) => (l.app === "pc" && s.stage === "paper") || l.app === "lb"));
      if (!mine.length) return { primary: make, empty: has.length ? `可以從${has.some((l) => l.app === "pc") && (v.stages.find((s) => s.stage === "paper").pct > 0 || !has.some((l) => l.app === "lb")) ? "論文" : "實驗紀錄"}做成簡報` : "還沒有簡報" };
      return {
        primary: st.pct < 100 ? { label: "打開簡報", plain: true, run: () => openByName(mine[mine.length - 1].key) } : undefined,
        body: docs(mine, { title: "簡報", icon: "slides", open: (l) => openByName(l.key), more: h("button", { type: "button", class: "ghost", icon: "plus", onclick: make.run }, "再做一份") }),
      };
    },
  });

  function reportProgress() {
    if (typeof S === "undefined" || !S.name) return;
    fetch("/api/chron/progress", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name: S.name, slides: S.deck?.slides?.length || 0 }),
      keepalive: true,
    }).catch(() => {});
  }

  /** Bind the currently open deck to ANY L-Chron project (not just kind:research). */
  async function openBindings() {
    if (typeof S === "undefined" || !S.name) {
      LoreShell.toast("先開啟一份簡報");
      return;
    }
    const name = S.name;
    const title = S.deck?.title || name;
    let projects = [];
    try {
      const r = await fetch(`/api/chron/projects?name=${encodeURIComponent(name)}`);
      const v = await r.json().catch(() => ({}));
      if (!r.ok) throw new Error(v.error || "讀不到 L-Chron 專案");
      projects = v.projects || [];
    } catch (e) {
      LoreShell.toast(e.message, { err: true });
      return;
    }
    const selected = new Set(projects.filter((p) => p.bound).map((p) => p.id));
    LoreShell.form({
      title: "連結 L-Chron 專案",
      build(body) {
        if (!projects.length) {
          body.append(h("p", { class: "muted" }, "L-Chron 目前沒有進行中的專案"));
          return;
        }
        const list = h("div", { style: { display: "grid", gap: "8px" } },
          projects.map((p) => {
            const cb = h("input", { type: "checkbox", checked: selected.has(p.id), onchange: (e) => (e.target.checked ? selected.add(p.id) : selected.delete(p.id)) });
            return h("label", { style: { display: "flex", alignItems: "center", gap: "10px", padding: "8px 10px", border: "1px solid var(--line)", borderRadius: "8px", cursor: "pointer" } },
              cb,
              h("span", { style: { fontWeight: "600" } }, p.name),
              p.is_research ? h("span", { class: "chip", style: { marginLeft: "auto", fontSize: "12px" } }, "研究") : null);
          }));
        body.append(list);
      },
      actions: [
        { label: "取消" },
        {
          label: "儲存並回報進度",
          primary: true,
          run: async () => {
            try {
              for (const p of projects) {
                const want = selected.has(p.id);
                if (want && !p.bound) {
                  const r = await fetch(`/api/chron/projects/${encodeURIComponent(p.id)}/bind`, {
                    method: "POST",
                    headers: { "content-type": "application/json" },
                    body: JSON.stringify({ name, title }),
                  });
                  if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || "連結失敗");
                } else if (!want && p.bound) {
                  const r = await fetch(`/api/chron/projects/${encodeURIComponent(p.id)}/bind?name=${encodeURIComponent(name)}`, { method: "DELETE" });
                  if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || "解除失敗");
                }
              }
              if (selected.size) reportProgress();
              LoreShell.toast(selected.size ? "已連結 L-Chron 並更新進度" : "已更新 L-Chron 連結");
            } catch (e) {
              LoreShell.toast(e.message, { err: true });
              return false;
            }
          },
        },
      ],
    });
  }

  return { openBindings, reportProgress };
})();
window.SCResearch = SCResearch;
