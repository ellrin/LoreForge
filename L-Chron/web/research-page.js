// 時程 of a piece of research (LoreResearch, /research.js): an idea becomes a name, a question, search
// words and seven dates he can drag; later the same dates, still his to move.
(() => {
  const { h, sec, chips, call, style } = LoreResearch;
  const DAY = 864e5;
  const num = (d) => Date.UTC(+d.slice(0, 4), +d.slice(5, 7) - 1, +d.slice(8, 10)) / DAY;
  const iso = (n) => new Date(n * DAY).toISOString().slice(0, 10);
  const now = () => { const d = new Date(); return Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / DAY; };

  style(`
.rf { display: grid; grid-template-columns: 104px 1fr; gap: 16px 18px; align-items: center; }
.rf > label { color: var(--muted); font-size: 13.5px; }
.rf .lrs-in2 { font-size: 15px; }
.rg { margin-top: 30px; border: 1px solid var(--line); border-radius: 12px; background: var(--panel); padding: 12px 24px 16px; }
.rg-axis, .rg-row { display: grid; grid-template-columns: 96px 1fr 132px; gap: 14px; align-items: center; }
.rg-axis { height: 26px; }
.rg-axis div { position: relative; height: 100%; }
.rg-axis span { position: absolute; top: 5px; font: 500 11.5px var(--mono); color: var(--faint); transform: translateX(-50%); white-space: nowrap; }
.rg-row { height: 42px; }
.rg-row b { font-weight: 600; }
.rg-row.done b { color: var(--muted); font-weight: 500; }
.rg-bar { position: relative; height: 14px; border-radius: 7px; background: var(--surface); }
.rg-bar u { position: absolute; top: 0; bottom: 0; border-radius: 7px; background: linear-gradient(90deg, var(--accent-2), var(--accent)); }
.rg-row.done u { background: var(--line-strong); }
.rg-grip { position: absolute; top: -5px; width: 24px; height: 24px; margin-left: -12px; box-sizing: border-box; padding: 0; border-radius: 50%; background: var(--text); border: 5px solid var(--accent); cursor: ew-resize; touch-action: none; }
.rg-grip:hover, .rg-grip:focus-visible { box-shadow: 0 0 0 6px var(--accent-soft); outline: none; }
.rg-row.done .rg-grip { display: none; }
.rg input[type=date] { justify-self: end; width: 126px; box-sizing: border-box; background: none; border: 1px solid transparent; border-radius: 6px; color: var(--text); font: 500 13px var(--mono); padding: 4px 4px; color-scheme: inherit; }
.rg input[type=date]:disabled { color: var(--muted); }
.rg input[type=date]:hover, .rg input[type=date]:focus { border-color: var(--line-strong); outline: none; }
.rg input[type=date]::-webkit-calendar-picker-indicator { opacity: .5; margin-left: 2px; }
[data-mode=dark] .rg input[type=date] { color-scheme: dark; }
`);

  /** Seven bars. `rows`: [{ stage, title, due, done }]; `moved(rows, i)` when he let go. Dragging the last one takes the others along. */
  function gantt(rows, moved) {
    rows = rows.map((r) => ({ ...r }));
    const first = now(), last = rows.length - 1;
    const begin = Math.min(first, ...rows.filter((r) => r.due).map((r) => num(r.due) - 1));
    const end = Math.max(first + 14, ...rows.filter((r) => r.due).map((r) => num(r.due)));
    const span = Math.ceil((end - begin) * 1.12) || 14;
    const at = (n) => Math.max(0, Math.min(100, ((n - begin) / span) * 100));
    const box = h("div", { class: "rg" });

    const move = (from, i, n) => {
      const out = from.map((r) => ({ ...r }));
      const before = out.slice(0, i).reverse().find((r) => r.due), after = out.slice(i + 1).find((r) => r.due);
      if (i === last) {
        const old = num(from[i].due ?? iso(end)), done = out.filter((r) => r.done && r.due).map((r) => num(r.due));
        n = Math.max(n, first + 1, ...done);
        for (const r of out) if (!r.done && r.due) r.due = iso(Math.max(first + 1, Math.min(n, first + Math.round(((num(r.due) - first) * (n - first)) / Math.max(1, old - first)))));
        out[i].due = iso(n);
      } else out[i].due = iso(Math.max(before ? num(before.due) : first, Math.min(n, after ? num(after.due) : begin + span)));
      return out;
    };
    const paint = () => {
      let start = begin;
      rows.forEach((r, i) => {
        const el = lines[i], n = r.due ? num(r.due) : null;
        el.bar.hidden = el.grip.hidden = n === null;
        if (n === null) return;
        el.bar.style.left = `${at(start)}%`;
        el.bar.style.width = `${Math.max(1.4, at(n) - at(start))}%`;
        el.grip.style.left = `${Math.max(at(n), at(start) + 1.4)}%`;
        el.grip.setAttribute("aria-valuenow", n);
        el.grip.setAttribute("aria-valuetext", r.due);
        if (el.date.value !== r.due) el.date.value = r.due;
        start = n;
      });
    };
    const commit = (next, i) => { const same = next.every((r, k) => r.due === rows[k].due); rows = next; paint(); if (!same) moved(rows, i); };
    const lines = rows.map((r, i) => {
      const bar = h("u"), track = h("div", { class: "rg-bar" }, bar);
      const grip = h("button", { type: "button", class: "rg-grip", role: "slider", "aria-label": `${r.title}要完成的日期`, "aria-valuemin": first, "aria-valuemax": begin + span,
        onkeydown: (e) => { const d = { ArrowLeft: -1, ArrowRight: 1, ArrowDown: -7, ArrowUp: 7 }[e.key]; if (d) { e.preventDefault(); commit(move(rows, i, num(rows[i].due) + d), i); } },
        onpointerdown: (e) => {
          if (e.button) return;
          e.preventDefault();
          grip.focus({ preventScroll: true });
          grip.setPointerCapture(e.pointerId);
          const from = rows, w = track.getBoundingClientRect(), off = e.clientX - (w.left + (parseFloat(grip.style.left) / 100) * w.width);
          const go = (ev) => { rows = move(from, i, begin + Math.round(((ev.clientX - off - w.left) / w.width) * span)); paint(); };
          const up = (ev) => {
            grip.removeEventListener("pointermove", go); grip.removeEventListener("pointerup", up); grip.removeEventListener("pointercancel", up);
            const next = rows; rows = from;
            if (ev.type === "pointercancel") return paint();
            commit(next, i);
          };
          grip.addEventListener("pointermove", go); grip.addEventListener("pointerup", up); grip.addEventListener("pointercancel", up);
        } });
      track.append(grip);
      const date = h("input", { type: "date", value: r.due ?? "", min: iso(first), disabled: r.done, "aria-label": `${r.title}的日期`, onchange: () => { if (date.value) commit(move(rows, i, num(date.value)), i); else date.value = rows[i].due ?? ""; } });
      box.append(h("div", { class: `rg-row${r.done ? " done" : ""}` }, h("b", null, r.title), track, date));
      return { bar, grip, date };
    });
    // months, or half months when it is short
    const ticks = [];
    for (let n = begin; n <= begin + span; n++) { const d = new Date(n * DAY), k = d.getUTCDate(); if (k === 1 || (span < 75 && k === 15)) ticks.push([n, `${d.getUTCMonth() + 1}/${k}`]); }
    box.prepend(h("div", { class: "rg-axis" }, h("b"), h("div", null, ticks.map(([n, t]) => h("span", { style: { left: `${at(n)}%` } }, t)))));
    paint();
    return box;
  }

  // ── a new one ──
  const STAGES = [["plan", "時程"], ["know", "懂與不懂"], ["literature", "文獻"], ["teach", "教材"], ["experiment", "實驗"], ["paper", "論文"], ["deck", "簡報"]];
  let N = null; // { about, form, said, started }
  async function draft(ui) {
    let v;
    try { v = await call("POST", "/api/research/draft", { about: N.about, ...(N.form?.due ? { due: N.form.due } : {}) }); }
    catch (e) {
      // no model, or it answered nonsense: what can be made without it
      if (!e.data?.new) throw e;
      v = e.data;
      LoreShell.toast(e.message, { err: true });
    }
    N.form = v.new;
    N.said = v.due_said !== false;
    ui.redraw();
  }
  async function create(ui) {
    if (!N.form.name.trim()) throw new Error("先給它一個名稱");
    const v = await call("POST", "/api/research", N.form);
    N = null;
    ui.set(v);
    window.dispatchEvent(new CustomEvent("lore-research-made", { detail: v.id }));
  }
  function fresh(ui) {
    N ??= { about: new URLSearchParams(location.search).get("about") ?? "", form: null };
    if (N.about.trim() && !N.started) { N.started = true; queueMicrotask(() => ui.run("正在排時程", () => draft(ui))); }
    if (!N.form) {
      const box = h("textarea", { class: "lrs-in2", rows: 5, placeholder: "想研究什麼？想到什麼就寫什麼，有期限也寫進來", value: N.about, oninput: () => (N.about = box.value) });
      setTimeout(() => box.isConnected && !box.value && box.focus());
      return { title: "新的研究", body: box, primary: { label: "排時程", busy: "正在排時程", run: async () => { if (!N.about.trim()) throw new Error("先寫想研究什麼"); N.started = true; await draft(ui); } } };
    }
    const f = N.form, dates = Object.fromEntries((f.dates ?? []).map(([s, d]) => [s, d]));
    const rows = STAGES.map(([stage, title]) => ({ stage, title, due: dates[stage], done: false }));
    const line = (label, key) => { const i = h("input", { class: "lrs-in2", type: "text", value: f[key], "aria-label": label, oninput: () => (f[key] = i.value) }); return [h("label", null, label), i]; };
    return {
      title: "新的研究",
      due: N.said ? "" : "期限是先估的，拖最後一條就能改",
      body: [
        h("div", { class: "rf" }, line("名稱", "name"), line("要回答的問題", "question"), h("label", null, "搜尋用的字"), chips(f.keywords ?? [], (l) => (f.keywords = l), "再加一個")),
        gantt(rows, (r) => { f.dates = r.filter((x) => x.due).map((x) => [x.stage, x.due]); f.due = r.at(-1).due; }),
      ],
      primary: { label: "建立", busy: "建立中", run: () => create(ui) },
    };
  }

  // ── one he has ──
  function draw(v, ui) {
    const save = async (body) => { try { ui.set(await ui.api("PUT", "", body)); } catch (e) { LoreShell.toast(e.message, { err: true }); } };
    const q = h("input", { class: "lrs-in2", type: "text", value: v.question, "aria-label": "要回答的問題", onchange: () => save({ question: q.value }) });
    const rows = v.stages.map((s) => ({ stage: s.stage, title: s.title, due: s.due, done: s.pct >= 100 }));
    const moved = async (r, i) => {
      try { ui.set(i === r.length - 1 ? await ui.api("POST", "replan", { due: r[i].due }) : await ui.api("PUT", "stages", { stage: r[i].stage, due: r[i].due })); }
      catch (e) { LoreShell.toast(e.message, { err: true }); ui.redraw(); }
    };
    return { body: [h("div", { class: "rf" }, h("label", null, "要回答的問題"), q, h("label", null, "搜尋用的字"), chips(v.keywords, (l) => save({ keywords: l }), "再加一個")), gantt(rows, moved)] };
  }

  LoreResearch.page({ stage: "plan", fresh, draw });
})();
