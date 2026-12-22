// 研究頁: an app's part of one piece of research (docs/research-flow.md), the same frame in every
// app. It opens with `/?research=<id>` (L-Brain `#/research/<id>`) as a layer under the app's top
// bar: the name, the seven stages as a line, one solid button, and the app's own content.
// Served as `/research.js` by `lore_shell::FILES`; load it after icons.js and shell.js.
//
//   LoreResearch.page({
//     stage: "literature",                 // the stage this app is (or a function of the view)
//     draw(view, ui) {                     // called again after every change
//       return { body: Node | [Node], primary: { label, busy, run: async () => {} } };
//     },
//     fresh(ui) { },                       // `research=new` (L-Chron); returns the same as draw
//   })
//
// `primary` left out: 「下一步：…」 once the stage is finished, else nothing. `ui`: `{ id, view, api(method,
// path, body), set(view), redraw(), go(stage), close() }`; `api` paths starting with `/` are the app's own,
// others are below `/api/research/<id>/`. An error of `run` is a toast; the page stays.
// `LoreResearch.h` is the small element maker its pages use. Colours: theme tokens only.
"use strict";

window.LoreResearch = (() => {
  const CSS = `
.lrs { position: fixed; inset: var(--lrs-top, 0px) 0 0 0; z-index: 40; display: flex; flex-direction: column; background: var(--bg); color: var(--text); font: 14px/1.55 var(--sans); }
.lrs-head { flex: none; padding: 20px 40px 16px; border-bottom: 1px solid var(--line); background: linear-gradient(180deg, color-mix(in srgb, var(--panel) 70%, transparent), transparent); }
.lrs-in { max-width: 1120px; margin: 0 auto; }
.lrs-title { display: flex; align-items: center; gap: 14px; min-height: 34px; }
.lrs-title h1 { margin: 0; font: 700 20px/1.3 var(--sans); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.lrs-title .due { color: var(--muted); font-size: 13px; white-space: nowrap; }
.lrs-title .r { margin-left: auto; display: flex; gap: 8px; align-items: center; flex: none; }
.lrs-title .btn.primary { height: 34px; padding: 0 16px; font-size: 14px; }
.lrs-stops { display: grid; grid-template-columns: repeat(7, 1fr); position: relative; margin-top: 18px; }
.lrs-stops::before, .lrs-stops::after { content: ""; position: absolute; top: 9px; left: calc(100% / 14); height: 3px; border-radius: 2px; }
.lrs-stops::before { right: calc(100% / 14); background: var(--line-strong); }
.lrs-stops::after { width: calc(100% / 7 * var(--at, 0)); background: linear-gradient(90deg, var(--accent-2), var(--accent)); }
.lrs-stop { position: relative; z-index: 1; background: none; border: 0; color: var(--muted); display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 0; font: 500 13px var(--sans); cursor: pointer; }
.lrs-stop i { width: 21px; height: 21px; box-sizing: border-box; border-radius: 50%; border: 3px solid var(--line-strong); background: var(--bg); display: grid; place-items: center; }
.lrs-stop i svg { width: 12px; height: 12px; }
.lrs-stop:hover { color: var(--text); }
.lrs-stop:hover i { border-color: var(--accent-text); }
.lrs-stop.done i { background: var(--accent); border-color: var(--accent); color: var(--accent-ink); }
.lrs-stop.here { color: var(--text); font-weight: 700; cursor: default; }
.lrs-stop.here i { box-shadow: 0 0 0 6px var(--accent-soft); }
.lrs-stop.here:not(.done) i { border-color: var(--accent); }
.lrs-stop .d { font: 500 11.5px var(--mono); color: var(--faint); margin-top: -6px; min-height: 17px; }
.lrs-stop.here .d { color: var(--accent-text); }
.lrs-stop .d.late { color: var(--err); }
.lrs-stop:focus-visible { outline: 2px solid var(--accent-text); outline-offset: 6px; border-radius: 6px; }
.lrs-body { flex: 1; min-height: 0; overflow: auto; padding: 26px 40px 56px; }
.lrs-sec { display: flex; align-items: center; gap: 14px; min-height: 32px; margin: 0 0 16px; }
.lrs-sec h2 { font: 700 17px var(--sans); margin: 0; }
.lrs-sec .m { color: var(--muted); font-size: 13px; }
.lrs-sec .r { margin-left: auto; display: flex; gap: 8px; align-items: center; }
.lrs-empty { display: grid; justify-items: center; gap: 18px; padding: 14vh 20px 0; text-align: center; color: var(--muted); font-size: 15px; }
.lrs-empty .btn.primary { height: 42px; padding: 0 22px; font-size: 15px; }
.lrs-in2 { box-sizing: border-box; width: 100%; background: var(--surface); border: 1px solid var(--line-strong); border-radius: 8px; color: var(--text); font: 15px/1.6 var(--sans); padding: 9px 12px; }
.lrs-in2:focus { outline: 2px solid var(--accent-text); outline-offset: -1px; }
.lrs .spin { width: 14px; height: 14px; border-radius: 50%; border: 2px solid currentColor; border-right-color: transparent; animation: lrs-spin .9s linear infinite; }
@keyframes lrs-spin { to { transform: rotate(1turn); } }
@media (prefers-reduced-motion: reduce) { .lrs .spin { animation-duration: 4s; } }
@media (max-width: 760px) { .lrs-head { padding: 14px 16px 12px; } .lrs-body { padding: 18px 16px 40px; } .lrs-stop { font-size: 11.5px; } .lrs-title { flex-wrap: wrap; } }
`;
  const CHECK = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3.4"><path d="M5 13l4 4L19 7"/></svg>';

  /** `h("div", { class, onclick, … }, "text", node, [nodes], null)`; `icon: name` puts a shared icon in front. */
  function h(tag, attrs, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs ?? {})) {
      if (v === undefined || v === null || v === false) continue;
      if (k === "icon") { const s = document.createElement("span"); s.dataset.icon = v; e.append(s); }
      else if (k === "html") e.innerHTML = v;
      else if (k === "style" && typeof v === "object") for (const [p, x] of Object.entries(v)) e.style.setProperty(p, x);
      else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
      else if (k in e && typeof v === "boolean") e[k] = v;
      else if (k === "value") e.value = v;
      else e.setAttribute(k, v);
    }
    e.append(...kids.flat(3).filter((x) => x !== null && x !== undefined && x !== false));
    return e;
  }
  const md = (d) => (d ? `${Number(d.slice(5, 7))}/${Number(d.slice(8, 10))}` : "");
  const today = () => { const d = new Date(); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`; };

  /** The id in the address, `new`, or null. */
  function asked() {
    const q = new URLSearchParams(location.search).get("research") || decodeURIComponent(/^#\/research\/([^/?]+)/.exec(location.hash)?.[1] ?? "");
    return q === "new" || /^[\w-]{3,64}$/.test(q) ? q : null;
  }
  async function call(method, path, body) {
    const r = await fetch(path, { method, headers: body === undefined ? {} : { "content-type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body), cache: "no-store" });
    const v = await r.json().catch(() => ({}));
    if (!r.ok) throw Object.assign(new Error(v.error || `沒有完成（${r.status}）`), { status: r.status, data: v });
    return v;
  }

  let P = null; // the open page: { opts, id, view, root, busy }

  function page(opts) {
    if (!document.getElementById("lrs-css")) document.head.append(h("style", { id: "lrs-css" }, CSS));
    const look = () => { const id = asked(); if (id && id !== P?.id) open(opts, id); else if (!id && P) close(true); };
    window.addEventListener("hashchange", look);
    window.addEventListener("popstate", look);
    // another app may have moved it on meanwhile
    window.addEventListener("focus", () => { if (P?.view && !P.busy && !P.root.contains(document.activeElement?.closest?.("input, textarea"))) reload(); });
    // the brand goes home, as everywhere
    document.addEventListener("click", (e) => { if (P && e.target.closest?.(".brand")) close(); }, true);
    look();
  }
  async function open(opts, id) {
    P?.root.remove();
    const root = h("section", { class: "lrs", "aria-label": "研究" });
    const top = document.querySelector("header.top, .top");
    root.style.setProperty("--lrs-top", `${Math.max(0, Math.round(top?.getBoundingClientRect().bottom ?? 0))}px`);
    document.body.append(root);
    P = { opts, id, view: null, root, busy: null };
    if (id === "new") return draw();
    await reload(true);
  }
  function close(quiet) {
    if (!P) return;
    P.root.remove();
    P = null;
    if (quiet) return;
    const q = new URLSearchParams(location.search);
    q.delete("research"); q.delete("about");
    history.replaceState(null, "", `${location.pathname}${q.size ? `?${q}` : ""}${location.hash.startsWith("#/research/") ? "" : location.hash}`);
    window.dispatchEvent(new Event("lore-research-closed"));
  }
  async function reload(first) {
    const p = P;
    try {
      const v = await call("GET", `/api/research/${p.id}`);
      if (P !== p) return;
      p.view = v;
      draw();
    } catch (e) {
      if (P !== p || !first) return;
      p.root.replaceChildren(h("div", { class: "lrs-body" }, h("div", { class: "lrs-empty" }, e.message, h("button", { type: "button", class: "btn", onclick: () => close() }, "回首頁"))));
    }
  }

  const ui = {
    get id() { return P?.id; },
    get view() { return P?.view; },
    api: (method, path, body) => call(method, path.startsWith("/") ? path : `/api/research/${P.id}/${path}`, body),
    set(v) { if (!P || !v?.stages) return; P.view = v; if (P.id !== v.id) { P.id = v.id; address(v.id); } draw(); },
    redraw: () => P && draw(),
    go: (stage) => { const s = P?.view?.stages.find((x) => x.stage === stage); if (s) LoreLinks.open(s.app, { research: P.id }); },
    /** Run `f` with the main button showing `label` and a spinner; its error is a toast. */
    async run(label, f) {
      const p = P;
      if (!p || p.busy) return;
      p.busy = label || "處理中";
      draw();
      try { await f(); } catch (e) { LoreShell.toast(e.message, { err: true }); }
      p.busy = null;
      if (P === p) draw();
    },
    close: () => close(),
  };
  function address(id) {
    if (location.hash.startsWith("#/research/")) return history.replaceState(null, "", `#/research/${encodeURIComponent(id)}`);
    const q = new URLSearchParams(location.search);
    q.set("research", id); q.delete("about");
    history.replaceState(null, "", `${location.pathname}?${q}${location.hash}`);
  }

  function stops(v, here) {
    const at = v.stages.findIndex((s) => s.stage === here), now = today();
    const first = v.stages.findIndex((s) => s.pct < 100);
    const line = h("nav", { class: "lrs-stops", "aria-label": "階段", style: { "--at": first < 0 ? v.stages.length - 1 : first } });
    v.stages.forEach((s, i) => {
      const done = s.pct >= 100, late = !done && s.due && s.due < now;
      line.append(h("button", {
        type: "button", class: `lrs-stop${done ? " done" : ""}${i === at ? " here" : ""}`, "aria-current": i === at ? "step" : undefined,
        title: i === at ? undefined : `開 ${LoreShell.appLabel?.(s.app) || s.app} ${s.doing}`, onclick: () => i !== at && ui.go(s.stage),
      }, h("i", { html: done ? CHECK : "" }), s.title, h("span", { class: `d${late ? " late" : ""}` }, late ? `${md(s.due)} 過了` : md(s.due))));
    });
    return line;
  }
  function draw() {
    const p = P, v = p.view;
    const here = v && (typeof p.opts.stage === "function" ? p.opts.stage(v) : p.opts.stage);
    const out = (p.id === "new" ? p.opts.fresh?.(ui) : p.opts.draw(v, ui)) || {};
    const st = v?.stages.find((s) => s.stage === here);
    let main = out.primary;
    if (!main && st && st.pct >= 100 && v.next) {
      const n = v.stages.find((s) => s.stage === v.next);
      main = { label: `下一步：${n.doing}`, run: () => ui.go(v.next) };
    }
    const button = main && h("button", { type: "button", class: "btn primary", disabled: !!p.busy || !!main.off, onclick: () => (main.plain ? main.run() : ui.run(main.busy, main.run)) }, p.busy ? [h("span", { class: "spin" }), p.busy] : main.label);
    const mark = st && !p.busy && (st.pct < 100
      ? st.pct > 0 && h("button", { type: "button", class: "ghost", icon: "check", onclick: () => close_(here, true) }, "這一站完成")
      : h("button", { type: "button", class: "ghost", icon: "undo", onclick: () => close_(here, false) }, "還沒完成"));
    const scroll = p.root.querySelector(".lrs-body")?.scrollTop ?? 0;
    const due = v?.due ? `${Number(v.due.slice(5, 7))} 月 ${Number(v.due.slice(8, 10))} 日前完成` : "";
    const empty = out.empty && h("div", { class: "lrs-empty" }, out.empty, button);
    p.root.replaceChildren(
      h("div", { class: "lrs-head" }, h("div", { class: "lrs-in" },
        h("div", { class: "lrs-title" }, h("h1", null, v ? v.name : out.title || "新的研究"), h("span", { class: "due" }, out.due ?? due), h("div", { class: "r" }, mark, empty ? null : button)),
        v && stops(v, here))),
      h("div", { class: "lrs-body" }, h("div", { class: "lrs-in" }, empty || out.body || null)));
    p.root.querySelector(".lrs-body").scrollTop = scroll;
    paintIcons(p.root);
  }
  async function close_(stage, done) {
    try { ui.set(await ui.api("PUT", "stages", { stage, done })); } catch (e) { LoreShell.toast(e.message, { err: true }); }
  }

  /** A section head: `sec("文獻", "說明", [buttons])`. */
  const sec = (title, m, right) => h("div", { class: "lrs-sec" }, h("h2", null, title), m && h("span", { class: "m" }, m), right && h("div", { class: "r" }, right));

  return { page, h, sec, md, asked, call };
})();
