// 簡報 of a piece of research (LoreResearch, /research.js): its decks, and a new one from its paper or
// from L-Lab's record.
"use strict";
(() => {
  const { h, docs } = LoreResearch;
  LoreResearch.page({
    stage: "deck",
    draw(v) {
      const st = v.stages.find((s) => s.stage === "deck"), mine = st.links.filter((l) => l.app === "sc");
      const make = { label: "做成簡報", plain: true, run: () => openPaperDeck(v) };
      const has = v.stages.flatMap((s) => s.links.filter((l) => (l.app === "pc" && s.stage === "paper") || l.app === "lb"));
      if (!mine.length) return { primary: make, empty: has.length ? `可以從${has.some((l) => l.app === "pc") && (v.stages.find((s) => s.stage === "paper").pct > 0 || !has.some((l) => l.app === "lb")) ? "論文" : "實驗紀錄"}做成簡報` : "還沒有簡報" };
      return {
        primary: st.pct < 100 ? { label: "打開簡報", plain: true, run: () => openByName(mine[mine.length - 1].key) } : undefined,
        body: docs(mine, { title: "簡報", icon: "slides", open: (l) => openByName(l.key), more: h("button", { type: "button", class: "ghost", icon: "plus", onclick: make.run }, "再做一份") }),
      };
    },
  });
})();
