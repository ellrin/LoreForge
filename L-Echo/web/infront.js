// The Lore app in front and its dynamic suggested functions (server: focus.rs, GET /api/focus/events).
// Updates the status bar directly under header.top ("目前在 L-XXXX · <title>" or "自由對話") and
// renders the current app's suggested action buttons in #fxBar inside .dock without resetting the
// continuous conversation stream.
"use strict";

window.LoreEchoFocus = (() => {
  const F = { cur: null, key: "", typedOn: true, pending: null, draft: null };
  const box = () => $("box");
  const fxBar = () => $("fxBar");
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
    if (next?.app !== F.cur?.app || next?.doc !== F.cur?.doc) F.typedOn = true;
    F.cur = next; F.key = key; F.pending = null;
    closeDraft();
    paint();
    window.LoreEchoSel?.repaint?.();
  }

  function follow() {
    api("GET", "/api/focus").then(apply).catch(() => {});
    const es = new EventSource("/api/focus/events");
    es.addEventListener("focus", (e) => { try { apply(JSON.parse(e.data)); } catch { /* not ours */ } });
  }

  function paint() {
    const c = F.cur;
    const ctxBar = $("ctxBar"), ctxLabel = $("ctxLabel"), ctxDoc = $("ctxDoc");
    box().classList.toggle("fx-on", !!c);
    if (ctxBar && ctxLabel && ctxDoc) {
      ctxBar.classList.toggle("on", !!c);
      if (c) {
        ctxLabel.textContent = `目前在 ${c.name}`;
        ctxDoc.textContent = c.title || "";
        ctxDoc.title = c.title || "";
      } else {
        ctxLabel.textContent = "自由對話";
        ctxDoc.textContent = "";
        ctxDoc.title = "";
      }
    }

    const bar = fxBar();
    if (bar) {
      const list = fns();
      bar.replaceChildren();
      if (c && list.length) {
        bar.setAttribute("role", "group");
        bar.setAttribute("aria-label", `${c.name} 的建議功能`);
        for (const f of list) {
          const b = h(
            "button",
            { type: "button", class: "btn small", "data-fn": f.id, disabled: !usable(f), onclick: () => press(f) },
            f.icon ? h("span", { "data-icon": f.icon }) : null,
            f.label,
          );
          if (f.kind === "talk" && f.typed) b.setAttribute("aria-pressed", String(F.typedOn));
          bar.append(b);
        }
        bar.hidden = false;
        paintIcons(bar);
      } else {
        bar.hidden = true;
      }
    }

    const t = typed();
    if (!window.LoreEchoSel?.active()) {
      $("text").placeholder = t && F.typedOn ? `${t.label}…` : "說點什麼…";
    }
  }

  function press(f) {
    if (S.busy) return;
    if (f.kind === "mode") {
      // If the app's polish mode is pressed while L-Echo already holds an editable selection
      // from this app, open the inline rewrite panel directly instead of looping back.
      if (f.id === "polish" && selHere() && window.LoreEchoSel?.openRewrite?.()) return;
      api("POST", "/api/focus/act", { function: f.id }).catch((e) => LoreShell.toast(e.message, { err: true }));
      return;
    }
    if (f.typed) {
      F.typedOn = !F.typedOn;
      paint();
      $("text").focus();
      return;
    }
    if (window.LoreEchoCollect?.on || window.LoreEchoFind?.active?.() || window.LoreEchoPage?.active?.()) return;
    const draft = $("text").value.trim();
    F.pending = { function: f.id, blank: !draft };
    if (!draft) $("text").value = f.label;
    send();
    F.pending = null;
  }

  function take() {
    const p = F.pending;
    F.pending = null;
    if (!F.cur) return null;
    if (p) return p;
    const t = typed();
    return t && F.typedOn ? { function: t.id, blank: false } : null;
  }

  function draftLabels(fn) {
    if (fn === "share") return { title: "確認分享給會議", ok: "分享給會議", done: "已分享給會議" };
    if (fn === "notes") return { title: "確認講者備註", ok: "存入講者備註", done: "已存入講者備註" };
    return { title: "確認註記草稿", ok: "存成註記", done: "已存成註記" };
  }

  function draft(text, fn) {
    closeDraft();
    const lbl = draftLabels(fn);
    const ta = h("textarea", { class: "fx-draft-text", rows: 5, "aria-label": lbl.title, spellcheck: "false" }, text);
    const save = h("button", { type: "button", class: "btn small primary" }, h("span", { "data-icon": "check" }), lbl.ok);
    const no = h("button", { type: "button", class: "btn small" }, "不要");
    const el = h(
      "div",
      { class: "fx-draft" },
      h("div", { class: "fx-draft-head" }, lbl.title),
      ta,
      h("div", { class: "fx-draft-acts" }, no, save),
    );
    save.addEventListener("click", async () => {
      if (!ta.value.trim()) { ta.focus(); return; }
      save.disabled = no.disabled = true;
      try {
        await api("POST", "/api/focus/keep", { answer: ta.value });
        closeDraft();
        LoreShell.toast(lbl.done);
      } catch (e) {
        save.disabled = no.disabled = false;
        if (e.message.includes("沒有等你確認的草稿")) closeDraft();
        LoreShell.toast(e.message, { err: true });
      }
    });
    no.addEventListener("click", () => { api("POST", "/api/focus/drop").catch(() => {}); closeDraft(); });
    F.draft = el;
    $("form").before(el);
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
    current: () => F.cur,
    draft,
    escape: () => { if (!F.draft) return false; api("POST", "/api/focus/drop").catch(() => {}); closeDraft(); return true; },
    start: () => { if (!started) { started = true; follow(); } },
    take,
    refresh: () => paint(),
    talks: (app) => !!F.cur && F.cur.app === app && fns().some((f) => f.kind === "talk"),
  };
})();
