// 懂與不懂 of a piece of research (LoreResearch, /research.js): the concepts it needs in three columns.
// His cards sort them; he moves one by dragging it, or from its menu.
(() => {
  const { h, sec, style } = LoreResearch;
  const COLS = [["unknown", "不懂", "--err"], ["learning", "在學", "--warn"], ["known", "懂", "--ok"]];
  style(`
.rk { display: grid; grid-template-columns: repeat(3, 1fr); gap: 18px; align-items: start; }
.rk-col { border: 1px solid var(--line); border-radius: 12px; background: var(--panel); padding: 14px; min-height: 180px; transition: border-color .12s, background .12s; }
.rk-col.over { border-color: var(--accent-text); background: var(--accent-soft); }
.rk-col h3 { margin: 0 4px 12px; font: 700 14.5px var(--sans); display: flex; align-items: center; gap: 9px; min-height: 28px; }
.rk-col h3::before { content: ""; width: 9px; height: 9px; border-radius: 50%; background: var(--c); }
.rk-col h3 b { font: 600 12.5px var(--mono); color: var(--faint); }
.rk-col h3 .ghost { margin-left: auto; color: var(--accent-text); }
.rk-card { display: block; width: 100%; box-sizing: border-box; text-align: left; border: 1px solid transparent; border-radius: 8px; background: var(--surface); color: var(--text); padding: 9px 12px; margin-top: 8px; font: 14px/1.5 var(--sans); cursor: grab; }
.rk-card:hover, .rk-card:focus-visible, .rk-card[aria-expanded=true] { border-color: var(--accent-text); outline: none; }
.rk-card.drag { opacity: .4; }
.rk-card b { font-weight: 600; margin-right: 8px; }
.rk-card span { color: var(--muted); font-size: 13px; }
.rk-card p { margin: 2px 0 0; color: var(--muted); font-size: 13px; line-height: 1.5; }
.rk-add { width: 220px; height: 30px; padding: 0 10px !important; font-size: 13.5px !important; }
@media (max-width: 860px) { .rk { grid-template-columns: 1fr; } }
`);

  let synced = null, adding = false, held = null;

  function draw(v, ui) {
    if (synced !== v.id) {
      synced = v.id;
      // his cards may have changed since: read them again
      if (v.topics.length) ui.api("POST", "topics/sync", {}).then((r) => r.changed && ui.set(r.view)).catch((e) => LoreShell.toast(`知識卡沒有讀到：${e.message}`, { err: true }));
    }
    const suggest = async () => { const r = await ui.api("POST", "topics/suggest", {}); ui.set(r.view); if (!r.added) LoreShell.toast("沒有找到新的概念"); };
    if (!v.topics.length && !adding) return { empty: v.question || v.name, primary: { label: "列出要懂的概念", busy: "正在列出概念", run: suggest } };

    const say = async (term, state) => {
      const t = v.topics.find((x) => x.term === term);
      if (!t || t.state === state) return;
      try { ui.set(await ui.api("PUT", "topics", { term, state })); } catch (e) { LoreShell.toast(e.message, { err: true }); }
    };
    const drop = async (term) => { try { ui.set(await ui.api("DELETE", `topics?term=${encodeURIComponent(term)}`)); } catch (e) { LoreShell.toast(e.message, { err: true }); } };
    // the names go along: an empty form made him type the concept again
    const make = (t) => { window.addEventListener("hashchange", () => newFromTitle(t.zh || t.term, t.zh ? t.term : ""), { once: true }); S.from = `#/research/${v.id}`; location.hash = "#/new"; };
    const card = (t) => {
      const el = h("button", { type: "button", class: "rk-card", draggable: "true",
        onclick: () => LoreShell.menu(el, [
          ...COLS.map(([state, label]) => ({ label, current: t.state === state, run: () => say(t.term, state) })), "-",
          t.card ? { label: "看知識卡", icon: "cards", run: () => { S.from = `#/research/${v.id}`; location.hash = `#/node/${t.card}`; } } : { label: "加成知識卡", icon: "plus", run: () => make(t) },
          { label: "不需要這個概念", icon: "trash", run: () => drop(t.term) },
        ]),
        ondragstart: (e) => { held = t.term; e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", t.term); el.classList.add("drag"); },
        ondragend: () => { held = null; el.classList.remove("drag"); },
      }, t.zh ? [h("b", null, t.zh), h("span", null, t.term)] : h("b", null, t.term), t.why && t.state !== "known" && h("p", null, t.why));
      return el;
    };
    const cols = COLS.map(([state, label, colour]) => {
      const list = v.topics.filter((t) => t.state === state);
      const col = h("section", { class: "rk-col", style: { "--c": `var(${colour})` }, "aria-label": label,
        ondragover: (e) => { if (held) { e.preventDefault(); col.classList.add("over"); } },
        ondragleave: (e) => { if (!col.contains(e.relatedTarget)) col.classList.remove("over"); },
        ondrop: (e) => { e.preventDefault(); col.classList.remove("over"); if (held) say(held, state); },
      }, h("h3", null, label, h("b", null, String(list.length)), state === "unknown" && list.length > 0 && h("button", { type: "button", class: "ghost", icon: "cap", onclick: () => ui.go("teach") }, "開一門課")), list.map(card));
      return col;
    });
    const box = adding && h("input", { class: "lrs-in2 rk-add", type: "text", placeholder: "概念的名稱", "aria-label": "概念的名稱",
      onkeydown: async (e) => {
        if (LoreShell.composing?.(e)) return;
        if (e.key === "Escape") { adding = false; return ui.redraw(); }
        if (e.key !== "Enter" || !box.value.trim()) return;
        try { await ui.api("POST", "topics", { topics: [{ term: box.value.trim() }] }); synced = null; ui.set(await ui.api("GET", "")); } catch (x) { LoreShell.toast(x.message, { err: true }); }
      }, onblur: () => { if (!box.value.trim() && box.isConnected) { adding = false; ui.redraw(); } } });
    if (box) setTimeout(() => box.isConnected && box.focus());
    return {
      body: [sec(`這個研究要懂的 ${v.topics.length} 個概念`, null, [
        box || h("button", { type: "button", class: "ghost", icon: "plus", onclick: () => { adding = true; ui.redraw(); } }, "加概念"),
        h("button", { type: "button", class: "ghost", icon: "search", onclick: () => ui.run("正在找概念", suggest) }, "再找一些"),
      ]), h("div", { class: "rk" }, cols)],
    };
  }
  LoreResearch.page({ stage: "know", draw, opened: () => { synced = null; adding = false; } });
})();
