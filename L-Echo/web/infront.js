// The Lore app in front and its functions (server: focus.rs, GET /api/focus/events). This file is
// infront.js because /focus.js is the shared reporter every other app loads (commons/ui/focus.js).
// L-Echo has the functions of the Lore app he clicked last: the dialogue box shows that app's
// name and document, and one button per function. They follow the app in front at once (the
// server pushes every change), and go away when that app closes. L-Echo's own window never counts.
//
// A Talk function is a chat turn that carries `app: {function}`: the server asks the app for the
// rules, the context and its earlier turns, answers with L-Echo's model and voice, and hands the
// finished turn back to the app. The function marked `typed` (L-Reader's 問這篇) is on while its
// button is pressed in: every sentence he types or says is then about the app's document (and
// about the selected text while one is shown). Pressing it out makes L-Echo talk on its own again.
// A Mode function (L-Slide's 改這頁) asks the app's page to start its hand-over.
"use strict";

window.LoreEchoFocus = (() => {
  const F = { cur: null, key: "", app: null, acts: null, typedOn: true, pending: null, draft: null };
  const box = () => $("box");
  const fns = () => F.cur?.functions ?? [];
  const typed = () => fns().find((f) => f.kind === "talk" && f.typed) ?? null;
  /** The selection shown now came from the app in front. */
  const selHere = () => !!F.cur && window.LoreEchoSel?.active() && window.LoreEchoSel.app?.() === F.cur.app;
  const usable = (f) => f.needs !== "selection" || selHere();

  /** The app in front as the server says it (`{open, app, name, doc, title, functions}`). */
  function apply(v) {
    const next = v?.open ? v : null;
    const key = next ? JSON.stringify([next.app, next.doc, next.title, next.functions]) : "";
    if (key === F.key) return;
    if (next?.app !== F.cur?.app || next?.doc !== F.cur?.doc) F.typedOn = true;   // another app or document: its typed function is on again
    F.cur = next; F.key = key; F.pending = null;
    closeDraft();   // the server dropped it with the app that asked
    paint();
    window.LoreEchoSel?.repaint?.();   // its own buttons give way to the app's functions
  }

  /** Asked once, then pushed: every change arrives at once (the stream reconnects by itself). */
  function follow() {
    api("GET", "/api/focus").then(apply).catch(() => {});
    const es = new EventSource("/api/focus/events");
    es.addEventListener("focus", (e) => { try { apply(JSON.parse(e.data)); } catch { /* not ours */ } });
  }

  function paint() {
    F.app?.remove(); F.acts?.remove(); F.app = F.acts = null;
    const c = F.cur;
    box().classList.toggle("fx-on", !!c);
    if (!c) { place(); return; }
    F.app = h("div", { class: "fx-app" }, h("b", {}, c.name), c.title ? h("span", { class: "t" }, c.title) : null);
    const list = fns();
    if (list.length) {
      F.acts = h("div", { class: "fx-acts", role: "group", "aria-label": `${c.name} 的功能` }, list.map((f) => {
        const b = h("button", { type: "button", class: "btn small", "data-fn": f.id, disabled: !usable(f), onclick: () => press(f) }, f.icon ? h("span", { "data-icon": f.icon }) : null, f.label);
        if (f.kind === "talk" && f.typed) b.setAttribute("aria-pressed", String(F.typedOn));
        return b;
      }));
    }
    place();
    paintIcons(box());
  }

  /** The app's line above the selection, its functions above the line; the input says what a sentence is about. */
  function place() {
    if (F.app) ($("sel") ?? $("line")).before(F.app);
    if (F.acts) $("line").before(F.acts);
    const t = typed();
    if (!window.LoreEchoSel?.active()) $("text").placeholder = t && F.typedOn ? `${t.label}…` : "說點什麼…";
  }

  function press(f) {
    if (S.busy) return;
    if (f.kind === "mode") {
      api("POST", "/api/focus/act", { function: f.id }).catch((e) => LoreShell.toast(e.message, { err: true }));
      return;
    }
    if (f.typed) {                       // on / off: what a typed sentence is about
      F.typedOn = !F.typedOn;
      paint();
      $("text").focus();
      return;
    }
    // 收句子, 搜尋檔案 and 頁面修改 take every sentence for themselves: no function turn meanwhile
    if (window.LoreEchoCollect?.on || window.LoreEchoFind?.active?.() || window.LoreEchoPage?.active?.()) return;
    // the button alone is the request: its label is what he said and the app writes the real
    // sentence; what he had already typed goes with it as his own words
    const draft = $("text").value.trim();
    F.pending = { function: f.id, blank: !draft };
    if (!draft) $("text").value = f.label;
    send();
    F.pending = null;   // send() asked take() before its first wait; never left for a later sentence
  }

  /** send() asks: the app function this chat turn belongs to (once), or null for a turn of L-Echo's own. */
  function take() {
    const p = F.pending;
    F.pending = null;
    if (!F.cur) return null;
    if (p) return p;
    const t = typed();
    return t && F.typedOn ? { function: t.id, blank: false } : null;
  }

  // ── a draft he confirms (a note for the paper): the reply in a box he can change ──
  // The server keeps the draft until 存 (POST /api/focus/keep with his text, the app keeps it) or
  // 不要 (/drop). Nothing is kept by itself; a new turn or another app in front drops it.
  function draft(text, fn) {
    closeDraft();
    const f = fns().find((x) => x.id === fn);
    const ta = h("textarea", { class: "fx-draft-text", rows: 5, "aria-label": f?.label ?? "草稿", spellcheck: "false" }, text);
    const save = h("button", { type: "button", class: "btn small primary" }, h("span", { "data-icon": "check" }), "存成註記");
    const no = h("button", { type: "button", class: "btn small" }, "不要");
    const el = h("div", { class: "fx-draft" }, ta, h("div", { class: "fx-draft-acts" }, no, save));
    save.addEventListener("click", async () => {
      if (!ta.value.trim()) { ta.focus(); return; }
      save.disabled = no.disabled = true;
      try {
        await api("POST", "/api/focus/keep", { answer: ta.value });
        closeDraft();
        LoreShell.toast("已存成註記");
      } catch (e) {
        save.disabled = no.disabled = false;
        // 409: the draft is gone (another app came in front): nothing to try again
        if (e.message.includes("沒有等你確認的草稿")) closeDraft();
        LoreShell.toast(e.message, { err: true });
      }
    });
    no.addEventListener("click", () => { api("POST", "/api/focus/drop").catch(() => {}); closeDraft(); });
    F.draft = el;
    $("line").after(el);
    box().classList.add("fx-drafting");
    paintIcons(el);
    ta.focus();
  }
  function closeDraft() {
    F.draft?.remove(); F.draft = null;
    box().classList.remove("fx-drafting");
  }

  let started = false;
  return {
    /** app.js: the finished reply of function `fn` is a draft to confirm. */
    draft,
    /** Esc (app.js): a draft is dropped first. */
    escape: () => { if (!F.draft) return false; api("POST", "/api/focus/drop").catch(() => {}); closeDraft(); return true; },
    /** app.js, once boot() has opened or collapsed the window. */
    start: () => { if (!started) { started = true; follow(); } },
    take,
    /** selected.js: a selection came or went (buttons that need one, the order in the box). */
    refresh: () => paint(),
    /** selected.js: this app's Talk functions replace the selection's own 解釋 · 翻譯 · 問他. */
    talks: (app) => !!F.cur && F.cur.app === app && fns().some((f) => f.kind === "talk"),
  };
})();
