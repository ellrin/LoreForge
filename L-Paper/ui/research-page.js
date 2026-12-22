// 論文 of a piece of research (LoreResearch, /research.js): its papers with how far their sections are,
// and a new one that brings L-Lab's record along.
const PCResearch = (() => {
  const { h, docs, lab } = LoreResearch;
  let far = {}; // path → [{ text, done }]
  const say = (body) => fetch("/api/research/progress", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body), keepalive: true }).then((r) => r.json());

  function draw(v, ui) {
    const st = v.stages.find((s) => s.stage === "paper"), mine = st.links.filter((l) => l.app === "pc");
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
  // leaving the window: the research learns how far the open paper is
  document.addEventListener("visibilitychange", () => { if (document.hidden && typeof state !== "undefined" && state.paper) say({ name: state.paper.name }).catch(() => {}); });
  LoreResearch.page({ stage: "paper", draw, opened });
  return { made };
})();
window.PCResearch = PCResearch;
