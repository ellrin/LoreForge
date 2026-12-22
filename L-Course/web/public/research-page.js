// 教材 of a piece of research (LoreResearch, /research.js): what is still to learn, a course for it, and
// the courses it has. Outside the React app: it lies over it and tells it about a new course with
// `lore-course-made`.
(() => {
  if (!window.LoreResearch) return; // a page without the server (vite preview)
  const { h, sec, docs, style } = LoreResearch;
  // the shared controls, only inside this page: the campus has its own
  const text = (p) => fetch(p).then((r) => (r.ok ? r.text() : ""));
  Promise.all([text("/base.css"), text("/theme.css"), fetch("/api/theme").then((r) => r.json()).catch(() => ({}))]).then(([base, themes, { theme }]) => {
    // the colours all Lore apps share, on this page only: the campus keeps its own light and dark
    const colours = theme ? new RegExp(`:root\\[data-theme="${theme}"\\]\\s*(\\{[^}]*\\})`).exec(themes)?.[1] ?? "" : "";
    document.head.append(h("style", null, `.lrs, .toast-stack { ${base.replace(/:root/g, "&")} }
${colours && `.lrs, .toast-stack ${colours} .lrs { color: var(--text); background-color: var(--bg); }`}
.toast-stack { position: fixed; bottom: 52px; left: 50%; transform: translateX(-50%); z-index: 90; }`));
  });
  style(`
.rt-terms { display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: 12px; margin: 0 0 34px; }
.rt-term { border: 1px solid var(--line); border-radius: 10px; background: var(--panel); padding: 14px 16px; }
.rt-term b { display: block; font-size: 15px; }
.rt-term span { display: block; margin-top: 3px; color: var(--muted); font-size: 13px; line-height: 1.55; }
.rt-stage { display: grid; grid-template-columns: 56px 1fr; gap: 4px 16px; padding: 16px 4px; border-bottom: 1px solid var(--line); }
.rt-stage i { font: 600 13px var(--sans); color: var(--accent-text); padding-top: 2px; }
.rt-stage b { font-size: 15.5px; }
.rt-stage p { grid-column: 2; margin: 0; color: var(--muted); font-size: 14px; line-height: 1.65; }
.rt-stage small { grid-column: 2; color: var(--faint); font-size: 12.5px; }
.rt-gap { color: var(--warn); font-size: 13.5px; margin: 14px 4px 0; }
`);
  const ACT = { 1: "痛點", 2: "試做", 3: "組裝", 4: "排錯", 5: "前沿" };
  let draft = null, picking = false;

  function draw(v, ui) {
    const st = v.stages.find((s) => s.stage === "teach"), mine = st.links.filter((l) => l.app === "crs");
    const learn = v.topics.filter((t) => t.state !== "known").sort((a, b) => (a.state === "unknown" ? 0 : 1) - (b.state === "unknown" ? 0 : 1));
    const plan = async () => { draft = await ui.api("POST", "course", {}); };
    if (draft) {
      const s = draft.syllabus;
      return {
        primary: { label: "就照這樣開課", busy: "開課中", run: async () => {
          await ui.api("POST", "/api/curriculum/approve", { syllabus: s, searchWords: draft.searchWords, papers: draft.papers, research: v.id });
          draft = null;
          window.dispatchEvent(new CustomEvent("lore-course-made", { detail: s }));
          ui.close();
        } },
        body: [sec(s.title, `${s.stages.length} 關`, [
          h("button", { type: "button", class: "ghost", icon: "undo", onclick: () => { draft = null; ui.redraw(); } }, "不要這份"),
          h("button", { type: "button", class: "ghost", icon: "refresh", onclick: () => ui.run("正在重排", plan) }, "重排")]),
          s.stages.map((x) => h("div", { class: "rt-stage" }, h("i", null, ACT[/\d/.exec(x.act)?.[0]] ?? ""), h("b", null, x.title), h("p", null, x.painHook), h("small", null, x.concepts.join("、")))),
          draft.uncovered?.length > 0 && h("p", { class: "rt-gap" }, `這門課沒有教到：${draft.uncovered.join("、")}`)].filter(Boolean),
      };
    }
    const make = { label: "開一門課", busy: "正在排大綱，大約一分鐘", run: plan };
    if (mine.length && !picking) {
      return {
        body: docs(mine, { title: "課程", icon: "book", open: (l) => { location.href = `/?district=${encodeURIComponent(l.key)}`; }, more: learn.length > 0 && h("button", { type: "button", class: "ghost", icon: "plus", onclick: () => { picking = true; ui.redraw(); } }, "再開一門") }),
      };
    }
    if (!learn.length) return { empty: v.topics.length ? "都懂了，沒有要補的概念" : "先分出懂和不懂的概念", primary: v.topics.length ? undefined : { label: "分出懂和不懂", plain: true, run: () => ui.go("know") } };
    return {
      primary: make,
      body: [sec("要學的", `${learn.length} 個概念`), h("div", { class: "rt-terms" }, learn.map((t) => h("div", { class: "rt-term" }, h("b", null, t.zh || t.term), h("span", null, t.why || t.term))))],
    };
  }
  LoreResearch.page({ stage: "teach", draw, opened: () => { draft = null; picking = false; } });
})();
