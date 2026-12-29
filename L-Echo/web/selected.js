// 選取的文字 (selection mode): compact quote strip & actions inside .dock above #fxBar.
// A term → 加入知識庫 · 解釋 · 翻譯 (plus 建議改寫 for L-Paper readonly fields like title);
// a passage → 改寫 (or 建議改寫 when readonly in L-Paper) · 翻譯 · 問他 · 收進句型.
"use strict";

window.LoreEchoSel = (() => {
  const X = { req: null, panel: null, slot: null, dirs: null, watch: null, armed: null, busy: false, ended: null };
  const TERM = [["card", "cards", "加入知識庫"], ["explain", "spark", "解釋"], ["translate", "languages", "翻譯"], ["suggest", "polish", "建議改寫"]];
  const PASSAGE = [["rewrite", "polish", "改寫"], ["suggest", "polish", "建議改寫"], ["translate", "languages", "翻譯"], ["ask", "chat", "問他"], ["collect", "layers", "收進句型"]];
  const DIRS = [
    ["中 → 英", "翻譯成英文，保持原意", "en", "翻譯成英文"],
    ["英 → 中", "翻譯成繁體中文，保持原意", "zh-TW", "翻譯成中文"],
    ["中 → 日", "翻譯成日文，保持原意", "ja", "翻譯成日文"],
    ["日 → 中", "翻譯成繁體中文，保持原意", "zh-TW", "翻譯成中文"],
  ];
  const box = () => $("box");

  async function poll() {
    try {
      const v = await api("GET", "/api/selection");
      if (v.open && v.request !== X.req?.request && v.request !== X.ended) begin(v);
      else if (!v.open && X.req) finish();
    } catch { /* the server restarts */ }
    setTimeout(poll, 1200);
  }

  function begin(r) {
    finish();
    window.LoreEchoActions?.close();
    if (!$("choices").hidden) toggleChoices(false);
    X.req = r;
    if (!S.expanded && !r.quiet) show(true);
    mount();
    if (!r.quiet) $("text").focus();
  }

  function visibleActs(r) {
    const base = r.kind === "term" ? TERM : PASSAGE;
    const hasTalk = window.LoreEchoFocus?.talks(r.app);
    return base.filter(([id]) => {
      if (id === "rewrite" && r.readonly) return false;
      // "建議改寫" is offered for readonly selections in L-Paper (title / abstract / cross-para)
      if (id === "suggest" && !(r.readonly && r.app === "pc")) return false;
      // When the app in front already supplies Talk functions (e.g. L-Reader's 解釋/翻譯/問問題),
      // don't duplicate them in the selection strip — except L-Paper keeps 翻譯/解釋 for quick terms.
      if (hasTalk && r.app !== "pc" && ["explain", "translate", "ask"].includes(id)) return false;
      if (hasTalk && r.app === "pc" && id === "ask") return false;
      return true;
    });
  }

  function mount() {
    const r = X.req;
    const where = [r.scope, r.source].find((x) => x && x.trim()) ?? "";
    const acts = h(
      "div",
      { class: "sel-acts", role: "group", "aria-label": "對選取的文字" },
      visibleActs(r).map(([id, ic, label]) => {
        const b = h("button", { type: "button", class: "btn small", "data-act": id, onclick: () => act(id) }, h("span", { "data-icon": ic }), label);
        if (id === "translate") { b.append(h("span", { class: "caret", "data-icon": "chevron" })); b.setAttribute("aria-expanded", "false"); }
        if (id === "ask") b.setAttribute("aria-pressed", "false");
        return b;
      }),
    );
    X.dirs = h("div", { class: "sel-dirs", hidden: true }, h("div", { class: "seg", role: "group", "aria-label": "翻譯方向" },
      DIRS.map(([label, instruction, language, turn]) => h("button", { type: "button", onclick: () => (r.readonly ? chatTurn(turn) : rewrite({ instruction, language })) }, label))));
    X.slot = h("div", { class: "sel-work" });
    const head = h(
      "div",
      { class: "sel-head" },
      h("span", { class: "sel-scope" }, where || "選取的文字"),
      h("button", { type: "button", class: "sel-close", "aria-label": "清除選取", title: "清除選取（Esc）", onclick: () => end() }, h("span", { "data-icon": "x" })),
    );
    X.panel = h("div", { class: "sel", id: "sel" },
      head,
      h("blockquote", { class: `sel-quote${r.kind === "term" ? " term" : ""}` }, r.text),
      acts, X.dirs, X.slot);
    ($("statusLine") ?? $("fxBar") ?? $("form")).before(X.panel);
    paintIcons(X.panel);
    box().classList.add("sel-on");
    $("text").placeholder = "針對選取文字說點什麼…";
    X.watch = new MutationObserver(() => { if (!X.slot?.firstChild) box().classList.remove("sel-polish"); S.chip?.actual(""); });
    X.watch.observe(X.slot, { childList: true });
    window.LoreEchoFocus?.refresh();
  }

  function repaint() {
    if (!X.req || X.slot?.firstChild) return;
    X.watch?.disconnect(); X.watch = null;
    X.panel?.remove();
    mount();
  }

  const button = (id) => X.panel?.querySelector(`[data-act="${id}"]`);
  function dirs(on) {
    if (!X.dirs) return;
    X.dirs.hidden = !on;
    button("translate")?.setAttribute("aria-expanded", String(on));
    if (on) X.dirs.scrollIntoView({ block: "nearest" });
  }
  function arm(on) {
    X.armed = on ? "ask" : null;
    button("ask")?.setAttribute("aria-pressed", String(!!on));
    $("text").placeholder = on ? "問這段…" : "針對選取文字說點什麼…";
  }

  function act(id) {
    if (!X.req || X.busy) return;
    if (id !== "translate") dirs(false);
    if (id !== "ask") arm(false);
    if (id === "translate") dirs(X.dirs.hidden);
    else if (id === "rewrite") rewrite({});
    else if (id === "suggest") {
      const scope = X.req.scope ? `${X.req.scope}「${X.req.text.trim()}」` : `「${X.req.text.trim()}」`;
      $("text").value = `請幫我給這段${scope} 2 到 3 個更好的改寫建議`;
      send();
    }
    else if (id === "ask") { arm(true); $("text").focus(); }
    else if (id === "explain") { X.armed = "explain"; $("text").value = `解釋「${X.req.text.trim()}」`; send(); }
    else if (id === "card") card();
    else if (id === "collect") window.LoreEchoCollect?.selection();
  }

  function chatTurn(message) {
    dirs(false); arm(false);
    X.armed = "translate"; $("text").value = message; send();
  }

  function rewrite({ instruction, language }) {
    const r = X.req;
    dirs(false); arm(false);
    box().classList.add("sel-polish");
    window.LorePolish.open({
      into: X.slot, api: "/api/selection", doc: r.doc, text: r.text, prefix: r.prefix, suffix: r.suffix, context: r.context,
      keep: r.keep ?? [], scope: r.scope, language: language ?? r.language ?? undefined, instruction,
      apply: async (after) => {
        let res;
        try {
          res = await fetch("/api/selection/apply", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ after }), cache: "no-store" });
        } catch { return "L-Echo 沒有回應"; }
        const v = await res.json().catch(() => ({}));
        if (res.ok) { done(v.message); return true; }
        const why = v.error || `${res.status}`;
        if (res.status === 409 || res.status === 410) { LoreShell.toast(why, { err: true, ms: 6000 }); end(); return ""; }
        return why;
      },
    });
    if (!X.slot.firstChild) box().classList.remove("sel-polish");
  }

  function openRewrite() {
    if (!X.req) return false;
    if (X.req.readonly) { act("suggest"); return true; }
    rewrite({});
    return true;
  }

  function done(message) {
    if (message) LoreShell.toast(message);
    setTimeout(() => end(800), 0);
  }

  async function card() {
    const r = X.req;
    const title = window.LoreAddCard?.clean(r.text) ?? r.text.trim();
    if (!title) return;
    X.busy = true;
    for (const b of X.panel.querySelectorAll(".sel-acts .btn")) b.disabled = true;
    try {
      await whileState("noting", async () => {
        const body = r.readonly ? { title, source: r.source || r.doc || "", doc: r.doc, scope: r.scope ?? "", context: r.context ?? "" } : { title, source: r.doc || r.source || "" };
        const res = await fetch("/api/selection/lore/card", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) }).catch(() => null);
        const v = res ? await res.json().catch(() => ({})) : { error: "沒有回應" };
        const open = (id) => ({ label: "開啟", run: () => LoreLinks.open("kb", { node: id }) });
        if (res?.status === 409 && v.id) LoreShell.toast(v.error, { action: open(v.id), ms: 8000 });
        else if (!res?.ok) LoreShell.toast(v.error ?? `加入失敗（${res?.status ?? "—"}）`, { err: true });
        else LoreShell.toast(`已加入知識庫：${v.node.title}`, { action: open(v.node.id), ms: 6000 });
      });
    } finally {
      X.busy = false;
      if (X.req === r) for (const b of X.panel.querySelectorAll(".sel-acts .btn")) b.disabled = false;
    }
  }

  function take() {
    if (!X.req) return null;
    box().classList.add("sel-talk");
    const r = X.req;
    arm(false);
    return { text: r.text, scope: r.scope ?? "", context: [r.prefix, r.suffix, r.context].filter((x) => x && x.trim()).join("\n") };
  }

  async function end(wait = 0) {
    if (!X.req) return;
    X.ended = X.req.request;
    finish();
    if (wait > 0) await new Promise((r) => setTimeout(r, wait));
    try { await api("POST", "/api/selection/end"); } catch { /* the app stops waiting after a while */ }
  }

  function finish() {
    if (!X.req) return;
    X.req = null; X.armed = null; X.busy = false;
    X.watch?.disconnect(); X.watch = null;
    if (window.LorePolish?.isOpen() && X.slot?.firstChild) window.LorePolish.close();
    X.panel?.remove(); X.panel = null; X.slot = null; X.dirs = null;
    box().classList.remove("sel-on", "sel-polish", "sel-talk");
    window.LoreEchoFocus?.refresh();
    S.chip?.paint();
  }

  function escape() {
    if (!X.req) return false;
    if (X.slot?.firstChild) { window.LorePolish.close(); $("text").focus(); }
    else if (!X.dirs.hidden) dirs(false);
    else if (X.armed) arm(false);
    else end();
    return true;
  }

  let started = false;
  return {
    start: () => { if (!started) { started = true; poll(); } },
    take, escape, end: () => end(), clear: () => finish(),
    active: () => !!X.req,
    app: () => X.req?.app ?? null,
    repaint,
    openRewrite,
    rewriting: () => !!X.slot?.firstChild,
  };
})();
