// 論文 of a piece of research (LoreResearch, /research.js): its papers with how far their sections are,
// a new one that brings L-Lab's record along, and general L-Chron project binding.
const PCResearch = (() => {
  const { h, docs, lab } = LoreResearch;
  let far = {}; // path → [{ text, done }]
  const say = (body) => fetch("/api/research/progress", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body), keepalive: true }).then((r) => r.json());

  // N-017: disambiguate identical titles when multiple papers belong to the same research.
  function labelLinks(list) {
    const counts = new Map();
    for (const l of list) counts.set(l.title, (counts.get(l.title) || 0) + 1);
    return list.map((l) => {
      if ((counts.get(l.title) || 0) <= 1) return l;
      const folder = (l.key || "").replace(/\/[^/]*\.tex$/i, "").split("/").filter(Boolean).pop() || "";
      const date = l.added ? `${Number(l.added.slice(5, 7))}/${Number(l.added.slice(8, 10))}` : "";
      const sub = folder && folder !== l.title ? folder : date;
      return sub ? { ...l, title: `${l.title} · ${sub}` } : l;
    });
  }

  function draw(v, ui) {
    const st = v.stages.find((s) => s.stage === "paper"), mine = labelLinks(st.links.filter((l) => l.app === "pc"));
    const write = { label: "開始寫論文", plain: true, run: () => PCNew.open({ research: v }) };
    if (!mine.length) return { primary: write, empty: v.stages.some((s) => s.links.some((l) => l.app === "lb")) ? "L-Lab 的實驗紀錄會一起帶進來" : "還沒有論文" };
    const open = async (l) => { ui.close(); await PCOpen.path(l.key); };
    return {
      primary: st.pct < 100 ? { label: "繼續寫", busy: "正在打開", run: () => open(mine[mine.length - 1]) } : undefined,
      body: docs(mine, { title: "論文", icon: "file", open, items: (l) => far[l.key], more: h("button", { type: "button", class: "ghost", icon: "plus", onclick: write.run }, "再寫一篇") }),
    };
  }
  async function opened(id) {
    far = {};
    if (id === "new") return;
    // the files may have changed since the last look: read their sections again
    const v = await fetch(`/api/research/${id}`).then((r) => r.json()).catch(() => null);
    const mine = (v?.stages ?? []).flatMap((s) => s.links).filter((l) => l.app === "pc");
    await Promise.all(mine.map(async (l) => { try { far[l.key] = (await say({ key: l.key })).items; } catch {} }));
    if (mine.length) LoreResearch.reload();
  }
  /** A paper was made for research `v`: linked, and L-Lab's record is its first material. */
  async function made(v, name) {
    try {
      await api(`/api/research/${v.id}/paper`, { name });
      const record = await lab(v);
      if (record) {
        const r = await fetch(`/api/papers/${encodeURIComponent(name)}/draft/records?file=${encodeURIComponent(`實驗紀錄-${v.name}.json`)}`, { method: "POST", body: JSON.stringify(record, null, 1) });
        if (!r.ok) throw new Error((await r.text()) || "實驗紀錄沒有帶進來");
      }
    } catch (e) { LoreShell.toast(e.message, { err: true, ms: 8000 }); }
    LoreResearch.hide();
  }

  /** Bind the currently open paper to ANY L-Chron project (not just kind:research). */
  async function openBindings() {
    if (typeof state === "undefined" || !state.paper) {
      LoreShell.toast("先開啟一篇論文");
      return;
    }
    const name = state.paper.name;
    const title = state.paper.title || name;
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
              if (selected.size) await say({ name }).catch(() => {});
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

  // leaving the window: bound research & general L-Chron projects learn how far the open paper is
  document.addEventListener("visibilitychange", () => { if (document.hidden && typeof state !== "undefined" && state.paper) say({ name: state.paper.name }).catch(() => {}); });
  LoreResearch.page({ stage: "paper", draw, opened });
  return { made, openBindings };
})();
window.PCResearch = PCResearch;
