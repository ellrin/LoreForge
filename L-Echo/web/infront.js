// The Lore app in front and its dynamic suggested functions (server: focus.rs, GET /api/focus/events).
// Updates the status bar directly under header.top ("目前在 L-XXXX · <title>" or "自由對話") and
// renders the current app's suggested action buttons in #fxBar inside .dock without resetting the
// continuous conversation stream.
"use strict";

window.LoreEchoFocus = (() => {
  const F = { cur: null, key: "", typedOn: true, pickedFn: null, lastInvokeSeq: 0, draft: null, draftAt: null };
  const box = () => $("box");
  const fxBar = () => $("fxBar");
  const fns = () => F.cur?.functions ?? [];
  const typed = () => fns().find((f) => f.kind === "talk" && f.typed) ?? null;
  /** The selection shown now came from the app in front. */
  const selHere = () => !!F.cur && window.LoreEchoSel?.active() && window.LoreEchoSel.app?.() === F.cur.app;
  const usable = (f) => !S.busy && (f.needs !== "selection" || selHere());

  /** The app in front as the server says it (`{open, app, name, doc, title, functions}`). */
  function apply(v) {
    const next = v?.open ? v : null;
    const key = next ? JSON.stringify([next.app, next.doc, next.title, next.functions]) : "";
    if (key === F.key) return;
    const prev = F.cur;
    const appChanged = (prev?.app ?? "") !== (next?.app ?? "");
    const docChanged = (prev?.doc ?? "") !== (next?.doc ?? "");
    if (appChanged || docChanged) { F.typedOn = true; F.pickedFn = null; }
    F.cur = next; F.key = key;
    if (appChanged) {
      if (window.LoreEchoSel?.active() && window.LoreEchoSel.app?.() !== (next?.app ?? null)) {
        window.LoreEchoSel.clear?.();
      }
      if (window.LoreEchoPage?.active?.() && next?.app !== "sc") {
        window.LoreEchoPage.end?.();
      }
    }
    if (prev && (appChanged || docChanged)) {
      window.LoreEcho?.onFocusSwitch?.(prev, next);
    }
    draftHere();
    paint();
    renderEmptyState();
    window.LoreEchoSel?.repaint?.();
  }

  async function handleInvoke(inv) {
    if (!inv || !inv.seq || inv.seq <= F.lastInvokeSeq) return;
    F.lastInvokeSeq = inv.seq;
    api("POST", "/api/invoke/ack", { seq: inv.seq }).catch(() => {});
    try {
      const fresh = await api("GET", "/api/focus");
      apply(fresh);
    } catch { /* keep current focus */ }
    window.LoreEcho?.show?.();
    if (inv.function) {
      const matched = fns().find((f) => f.id === inv.function && f.kind === "talk");
      if (matched) {
        if (matched.typed) { F.typedOn = true; F.pickedFn = null; }
        else { F.pickedFn = matched.id; }
      }
      paint();
    }
    if (inv.prompt) {
      const box = $("text");
      if (box) {
        box.value = inv.prompt;
        box.dispatchEvent(new Event("input"));
      }
    }
    $("text")?.focus();
  }

  function follow() {
    api("GET", "/api/focus").then(apply).catch(() => {});
    api("GET", "/api/invoke").then((r) => { if (r?.pending) handleInvoke(r.pending); }).catch(() => {});
    const es = new EventSource("/api/focus/events");
    es.addEventListener("focus", (e) => { try { apply(JSON.parse(e.data)); } catch { /* not ours */ } });
    es.addEventListener("invoke", (e) => { try { handleInvoke(JSON.parse(e.data)); } catch { /* not ours */ } });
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
        const modes = list.filter((f) => f.kind === "talk" && f.typed);
        const actions = list.filter((f) => !(f.kind === "talk" && f.typed));
        const renderBtn = (f, isMode) => {
          const tip = isMode
            ? (F.typedOn ? "目前對話會帶著這份文件；再點一次切回自由對話，有輸入文字時點擊會直接送出" : "點此切回問這份文件")
            : (f.needs === "selection" && !selHere() ? "先選一段文字" : null);
          const b = h(
            "button",
            { type: "button", class: isMode ? "btn small fx-mode" : "btn small", "data-fn": f.id, disabled: !usable(f), title: tip, onclick: () => press(f) },
            isMode ? h("span", { class: "fx-dot", "aria-hidden": "true" }) : (f.icon ? h("span", { "data-icon": f.icon }) : null),
            f.label,
          );
          if (isMode) b.setAttribute("aria-pressed", String(F.typedOn));
          else if (F.pickedFn === f.id) b.setAttribute("aria-pressed", "true");
          return b;
        };
        for (const f of modes) bar.append(renderBtn(f, true));
        if (modes.length && actions.length) bar.append(h("span", { class: "fx-sep", "aria-hidden": "true" }));
        for (const f of actions) bar.append(renderBtn(f, false));
        bar.hidden = false;
        paintIcons(bar);
      } else {
        bar.hidden = true;
      }
    }

    const t = typed();
    if (!window.LoreEchoSel?.active() && !window.LoreEchoPage?.active?.()) {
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
      const draft = $("text").value.trim();
      if (draft) {
        // User already typed a question and clicked 「問這篇」: ensure mode is on and send it right away.
        if (!F.typedOn) { F.typedOn = true; paint(); }
        send();
        return;
      }
      F.typedOn = !F.typedOn;
      paint();
      $("text").focus();
      return;
    }
    if (window.LoreEchoCollect?.on || window.LoreEchoFind?.active?.() || window.LoreEchoPage?.active?.()) return;
    const draft = $("text").value.trim();
    // handed over with the call: kept here it was gone before send() came to read it, and the button became plain talk
    send(undefined, false, { function: f.id, text: draft || f.label, blank: !draft });
  }

  function take() {
    if (!F.cur) return null;
    if (F.pickedFn) {
      const fn = F.pickedFn;
      F.pickedFn = null;
      paint();
      return { function: fn, blank: false };
    }
    const t = typed();
    return t && F.typedOn ? { function: t.id, blank: false } : null;
  }

  function draftLabels(fn) {
    if (fn === "share") return { title: "確認分享給會議", ok: "分享給會議", done: "已分享給會議" };
    if (fn === "notes") return { title: "確認講者備註", ok: "存入講者備註", done: "已存入講者備註" };
    if (fn === "append-note") return { title: "確認研究筆記", ok: "加進研究筆記", done: "已加進研究筆記" };
    if (fn === "draft") return { title: "確認研究草案", ok: "用這份草案", done: "已存成研究草案" };
    return { title: "確認註記草稿", ok: "存成註記", done: "已存成註記" };
  }

  function draft(text, fn) {
    closeDraft();
    const lbl = draftLabels(fn);
    const ta = h("textarea", { class: "fx-draft-text", rows: 5, "aria-label": lbl.title, spellcheck: "false" }, text);
    const save = h("button", { type: "button", class: "btn small primary" }, h("span", { "data-icon": "check" }), lbl.ok);
    const no = h("button", { type: "button", class: "btn small" }, "不要");
    ta.addEventListener("input", () => { save.disabled = !ta.value.trim(); });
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
        LoreShell.toast(e.message, { err: true });
      }
    });
    no.addEventListener("click", () => { api("POST", "/api/focus/drop").catch(() => {}); closeDraft(); });
    F.draft = el;
    F.draftAt = F.cur && { app: F.cur.app, doc: F.cur.doc };
    $("form").before(el);
    draftHere();
    paintIcons(el);
    ta.focus();
  }

  /** Out of sight while another app or document is in front, there again when he comes back:
   *  a look at another window used to throw away what he had edited. */
  function draftHere() {
    if (!F.draft) return;
    const here = !!F.cur && F.cur.app === F.draftAt?.app && F.cur.doc === F.draftAt?.doc;
    F.draft.style.display = here ? "" : "none";
    box().classList.toggle("fx-drafting", here);
  }

  function closeDraft() {
    F.draft?.remove(); F.draft = null;
    box().classList.remove("fx-drafting");
  }

  let started = false;
  return {
    current: () => F.cur,
    draft,
    escape: () => { if (!F.draft || F.draft.style.display) return false; api("POST", "/api/focus/drop").catch(() => {}); closeDraft(); return true; },
    start: () => { if (!started) { started = true; follow(); } },
    hasTake: () => !!(F.cur && (F.pickedFn || (typed() && F.typedOn))),
    take,
    refresh: () => paint(),
    talks: (app) => !!F.cur && F.cur.app === app && fns().some((f) => f.kind === "talk"),
  };
})();
