// 做成簡報: the open paper as a paper-report deck in L-Slide, in one action — the same
// button and card in every app that has papers (L-Paper, L-Reader). Served as
// `/makedeck.js` by `lore_shell::FILES`; loaded after shell.js. An app mounts it once:
//
//   LoreMakeDeck.mount({
//     before: "#actAsk",                   // the top-bar button it sits before (the AI button)
//     source: async () => ({ kind: "lr", sha }),   // L-Slide's /api/todeck source; null = no paper open
//     key: "lr.todeck",                    // localStorage key for length / language / base
//   });
//
// The card picks the length, the language and L-Slide's base; 先看大綱 (primary) or
// 直接產生 asks L-Slide (POST /api/todeck) to make the deck — the paper is only read —
// then opens L-Slide's job view. L-Slide not running: it is opened and waited for.
"use strict";

window.LoreMakeDeck = (() => {
  const LEN = [["short", "短 5–10"], ["standard", "標準 10–15"], ["long", "長 16+"]];
  const LANG = [["zh", "中文"], ["en", "English"]];
  const WAIT_MS = 30000;
  const sc = () => `http://127.0.0.1:${LoreLinks.ports.sc}`;
  let opening = false;
  let lastNotice;
  let openedDocument; // Ephemeral identity only. Never sent with a job or saved in preferences.
  let opts = null, pref = null, btn = null, card = null, job = null;

  function h(tag, attrs = {}, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) {
      if (v == null || v === false) continue;
      if (k === "class") e.className = v;
      else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
      else e.setAttribute(k, v === true ? "" : v);
    }
    for (const c of kids.flat()) if (c != null && c !== false) e.append(c);
    return e;
  }

  function store(key) {
    let v = {};
    try { v = JSON.parse(localStorage.getItem(key) ?? "{}") ?? {}; } catch {}
    return { get: (k, d) => v[k] ?? d, set: (k, x) => { v[k] = x; try { localStorage.setItem(key, JSON.stringify(v)); } catch {} } };
  }

  const CSS = `
#actDeck { position: relative; color: var(--accent-2-text); }
#actDeck svg.i path, #actDeck svg.i rect { transition: transform .22s cubic-bezier(.3,.7,.3,1.3), fill .22s; }
#actDeck:hover:not(:disabled) { color: var(--accent-2-text); background: var(--accent-2-soft); border-color: color-mix(in srgb, var(--accent-2) 55%, transparent); }
#actDeck:hover:not(:disabled) .deck-3 { transform: translate(1.2px, -1.2px); }
#actDeck:hover:not(:disabled) .deck-2 { transform: translate(.6px, -.6px); }
#actDeck:hover:not(:disabled) .deck-1 { fill: var(--accent-2-soft); }
#actDeck[aria-expanded="true"] { color: var(--accent-2-text); background: var(--accent-2-soft); border-color: var(--accent-2); }
#actDeck.busy .deck-1 { animation: tdk-pulse 1.1s ease-in-out infinite; }
@keyframes tdk-pulse { 50% { fill: var(--accent-2-soft); } }
@media (prefers-reduced-motion: reduce) {
  #actDeck svg.i path, #actDeck svg.i rect { transition: none; }
  #actDeck:hover:not(:disabled) .deck-3, #actDeck:hover:not(:disabled) .deck-2 { transform: none; }
  #actDeck.busy .deck-1 { animation: none; fill: var(--accent-2-soft); }
}
.tdk-card { position: fixed; z-index: 60; width: 300px; max-width: calc(100vw - 16px); box-sizing: border-box; overflow-y: auto; overscroll-behavior: contain; background: var(--panel); color: var(--text); border: 1px solid var(--line-strong); border-top: 2px solid var(--accent-2); border-radius: var(--r); box-shadow: 0 10px 30px rgba(0,0,0,.18); padding: 12px 14px 12px; display: grid; grid-auto-rows: max-content; grid-template-columns: minmax(0, 1fr); gap: 10px; font-size: 13px; }
.tdk-card .tdk-head { display: flex; align-items: center; gap: 8px; font-weight: 600; }
.tdk-card .tdk-head svg.i { color: var(--accent-2-text); }
.tdk-card .tdk-row { min-width: 0; display: grid; gap: 5px; }
.tdk-card .tdk-label { font: 500 11px var(--mono); color: var(--muted); letter-spacing: .04em; }
.tdk-card .tdk-model .engine-chip { justify-self: start; }
.tdk-card .seg { width: 100%; }
.tdk-card .seg button { flex: 1; padding: 5px 6px; }
.tdk-card .tdk-bases { display: flex; flex-wrap: wrap; gap: 6px; max-height: 180px; overflow-y: auto; align-content: start; }
.tdk-card .tdk-search { width: 100%; min-width: 0; height: 26px; box-sizing: border-box; border: 1px solid var(--line-strong); border-radius: var(--r); background: var(--surface); color: var(--text); font: inherit; font-size: 12.5px; padding: 0 8px; }
.tdk-card .tdk-search:focus { border-color: var(--accent-text); outline: none; }
.tdk-card .tdk-search::placeholder { color: var(--muted); }
.tdk-card .tdk-bases button { font-size: 12.5px; padding: 4px 9px; border: 1px solid var(--line-strong); border-radius: var(--r); background: var(--surface); color: var(--muted); }
.tdk-card .tdk-bases button:hover:not([aria-pressed="true"]) { color: var(--text); background: var(--surface-hover); }
.tdk-card .tdk-bases button[aria-pressed="true"] { color: var(--text); border-color: var(--accent-text); background: var(--accent-soft); font-weight: 600; }
.tdk-card .tdk-note { color: var(--muted); font-size: 12px; }
.tdk-card .tdk-who { display: grid; min-width: 0; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
.tdk-card .tdk-who select { width: 100%; min-width: 0; height: 26px; border: 1px solid var(--line-strong); border-radius: var(--r); background: var(--surface); color: var(--text); font: inherit; padding: 0 6px; }
.tdk-card .tdk-foot { display: flex; align-items: center; gap: 8px; justify-content: flex-end; }
.tdk-card .tdk-bar { flex: 1; height: 3px; border-radius: 2px; background: var(--accent-2-soft); overflow: hidden; }
.tdk-card .tdk-bar::before { content: ""; display: block; width: 35%; height: 100%; background: var(--accent-2); animation: tdk-run 1.4s ease-in-out infinite; }
@keyframes tdk-run { from { transform: translateX(-100%); } to { transform: translateX(290%); } }
@media (prefers-reduced-motion: reduce) { .tdk-card .tdk-bar::before { animation: none; width: 100%; opacity: .5; } }
`;

  function place() {
    if (!card || !btn) return;
    const r = btn.getBoundingClientRect();
    const top = r.bottom + 6;
    card.style.top = `${top}px`;
    card.style.maxHeight = `${Math.max(0, innerHeight - top - 8)}px`;
    card.style.left = `${Math.max(8, Math.min(r.left + r.width / 2 - card.offsetWidth / 2, innerWidth - card.offsetWidth - 8))}px`;
  }

  function close() {
    if (!card) return;
    card.remove();
    card = null;
    openedDocument = undefined;
    who = null;
    btn?.setAttribute("aria-expanded", "false");
    document.removeEventListener("pointerdown", away, true);
    document.removeEventListener("keydown", esc, true);
    removeEventListener("resize", place);
  }
  // the model chip's menu is drawn on the page, outside the card: a click or Esc in it is not "away"
  const inMenu = (t) => !!t?.closest?.(".menu");
  const away = (e) => { if (card && !card.contains(e.target) && !btn.contains(e.target) && !inMenu(e.target)) close(); };
  const esc = (e) => { if (e.key === "Escape" && card && !document.querySelector(".menu.model")) { e.stopPropagation(); close(); btn.focus(); } };

  async function toggle() {
    if (card) return close();
    if (opening) return;
    opening = true;
    const documentId = opts.documentId?.();
    try {
      if (!job && !(await opts.source({ check: true }).catch(() => null))) { LoreShell.toast("先開一篇論文"); return; }
    } finally {
      opening = false;
    }
    // On small windows the previous handoff banner can cover the next
    // style picker. Retire only our completed or superseded notice.
    lastNotice?.close?.();
    lastNotice = null;
    openedDocument = documentId;
    card = h("div", { class: "tdk-card", role: "dialog", "aria-label": "做成簡報" });
    document.body.append(card);
    btn.setAttribute("aria-expanded", "true");
    document.addEventListener("pointerdown", away, true);
    document.addEventListener("keydown", esc, true);
    addEventListener("resize", place);
    draw();
  }

  function seg(list, key, def) {
    const cur = pref.get(key, def);
    const s = h("div", { class: "seg", role: "radiogroup" });
    for (const [v, label] of list) {
      s.append(h("button", { type: "button", "aria-pressed": String(v === cur), onclick: (e) => {
        pref.set(key, v);
        s.querySelectorAll("button").forEach((b) => b.setAttribute("aria-pressed", String(b === e.currentTarget)));
      } }, label));
    }
    return s;
  }

  /** L-Slide answers: returns parsed `/api/info` JSON when reachable, else null. */
  async function alive() {
    await LoreLinks.refresh();
    try {
      const r = await fetch(`${sc()}/api/info`, { cache: "no-store" });
      return r.ok ? await r.json() : null;
    } catch { return null; }
  }

  /** Running already, else started behind this window (`open -g -a L-Slide`: the panel stays
   *  in front while the author picks) and waited for. Returns parsed `/api/info`. */
  async function reach(onWait) {
    let info = await alive();
    if (info) return info;
    if (onWait?.() === false) return null;
    await LoreLinks.open("sc", {}, { background: true });
    const end = Date.now() + WAIT_MS;
    while (Date.now() < end) {
      await new Promise((ok) => setTimeout(ok, 600));
      info = await alive();
      if (info) return info;
    }
    throw Object.assign(new Error("L-Slide 沒有開啟"), { open: true });
  }

  async function bases(info) {
    if (!info) {
      const r = await fetch(`${sc()}/api/info`);
      if (!r.ok) throw new Error(String(r.status));
      info = await r.json();
    }
    return info.style_list ?? (info.styles ?? []).map((id) => ({ id, name: id }));
  }

  /** L-Paper's people for 報告者／指導教授 (id + name) and the last choice; none: no row. */
  async function people() {
    try {
      const r = await fetch(`${sc()}/api/todeck/people`, { cache: "no-store" });
      return r.ok ? await r.json() : null;
    } catch { return null; }
  }
  let who = null;

  async function draw() {
    if (!card) return;
    card.textContent = "";
    card.append(h("div", { class: "tdk-head" }, icon("deckOutline"), "做成簡報"));
    if (job) {
      const foot = h("div", { class: "tdk-foot" });
      if (job.id) {
        foot.append(h("button", { type: "button", class: "btn small", onclick: () => openLink("sc", { job: job.id }) }, "前往 L-Slide"));
      }
      foot.append(h("button", { type: "button", class: "btn small", onclick: cancelJob }, "取消"));
      card.append(
        h("div", { class: "tdk-row" }, h("div", { class: "tdk-foot" }, h("div", { class: "tdk-bar" })), h("span", { class: "tdk-note", role: "status" }, job.note ?? "產生中…")),
        foot,
      );
      place();
      return;
    }
    card.append(
      h("div", { class: "tdk-row" }, h("span", { class: "tdk-label" }, "長度"), seg(LEN, "length", "standard")),
      h("div", { class: "tdk-row" }, h("span", { class: "tdk-label" }, "語言"), seg(LANG, "lang", "zh")),
      h("div", { class: "tdk-row" }, h("span", { class: "tdk-label" }, "備忘稿"), seg(LANG, "notes", "zh")),
    );
    // which model writes the deck: 自動 (Opus, then Sonnet), a Claude model, or an Antigravity one
    // (it writes the outline and the text; the steps that look at pictures stay with Claude)
    if (LoreShell.modelMenu) {
      const chip = LoreShell.modelMenu({ label: "寫簡報的模型", value: () => pref.get("model", ""), onChange: (ref) => { pref.set("model", ref || ""); chip.paint?.(); }, google: () => true, kinds: () => ["claude", "agy"] });
      card.append(h("div", { class: "tdk-row tdk-model" }, h("span", { class: "tdk-label" }, "模型"), chip));
      chip.refresh?.();
    }
    const row = h("div", { class: "tdk-row" }, h("span", { class: "tdk-label" }, "底版"));
    const list = h("div", { class: "tdk-bases", role: "radiogroup" }, h("span", { class: "tdk-note" }, "…"));
    row.append(list);
    who = null;
    const whoRow = h("div", { class: "tdk-who", hidden: true });
    const go = h("button", { type: "button", class: "btn primary small", disabled: true, onclick: () => create(undefined, "review") }, "先看大綱");
    const direct = h("button", { type: "button", class: "btn small", disabled: true, onclick: () => create(undefined, "direct") }, "直接產生");
    card.append(whoRow, row, h("div", { class: "tdk-foot" }, direct, go));
    place();
    let styles, ppl;
    try {
      // A reopened card can outlive this request. Only the current list owns the choices.
      const info = await reach(() => {
        if (!list.isConnected) return false;
        list.textContent = "";
        list.append(h("span", { class: "tdk-note" }, "正在開啟 L-Slide…"));
        place();
      });
      if (!list.isConnected) return;
      [styles, ppl] = await Promise.all([bases(info), people()]);
    } catch {
      if (!list.isConnected) return;
      list.textContent = "";
      list.append(h("span", { class: "tdk-note" }, "L-Slide 沒有開啟"));
      direct.remove();
      go.replaceWith(
        h("button", { type: "button", class: "btn small", onclick: () => LoreLinks.open("sc") }, "開啟 L-Slide"),
        h("button", { type: "button", class: "btn small primary", onclick: draw }, "重試"),
      );
      place();
      return;
    }
    if (!list.isConnected) return;
    if (ppl?.people?.length) {
      const pick = (label, cur) => {
        const s = h("select", { "aria-label": label }, h("option", { value: "" }, "—"), ...ppl.people.map((p) => h("option", { value: p.id, selected: p.id === cur }, p.name)));
        return [h("div", { class: "tdk-row" }, h("span", { class: "tdk-label" }, label), s), s];
      };
      const [a, sa] = pick("報告者", ppl.presenter), [b, sb] = pick("指導教授", ppl.supervisor);
      whoRow.append(a, b);
      whoRow.hidden = false;
      who = { presenter: sa, supervisor: sb };
    }
    list.textContent = "";
    const want = styles.some((s) => s.id === pref.get("style")) ? pref.get("style") : styles[0]?.id;
    const styleBtns = [];
    for (const st of styles) {
      const b = h("button", { type: "button", title: st.id, "aria-pressed": String(st.id === want), onclick: (e) => {
        pref.set("style", st.id);
        styleBtns.forEach((x) => x.setAttribute("aria-pressed", String(x === e.currentTarget)));
      } }, st.name || st.id);
      b.dataset.q = `${st.name || ""} ${st.id}`.toLowerCase();
      styleBtns.push(b);
      list.append(b);
    }
    if (styles.length > 6) {
      const empty = h("span", { class: "tdk-note", hidden: true }, "找不到相符底版");
      list.append(empty);
      const search = h("input", {
        type: "search",
        class: "tdk-search",
        placeholder: "搜尋底版…",
        "aria-label": "搜尋底版",
        autocomplete: "off",
        oninput: (e) => {
          const q = e.target.value.trim().toLowerCase();
          let shown = 0;
          for (const b of styleBtns) {
            const ok = !q || b.dataset.q.includes(q);
            b.hidden = !ok;
            if (ok) shown++;
          }
          empty.hidden = shown > 0;
        },
      });
      list.before(search);
    }
    if (want) pref.set("style", want);
    go.disabled = direct.disabled = !styles.length;
    place();
    if (document.activeElement === btn || document.activeElement === document.body) go.focus();
  }

  /** Ask L-Slide for the deck; `engine` = 改用本機／改用 Claude after a route failed. */
  let attempt = 0;
  function create(engine, mode = "review") {
    return submit(engine, mode);
  }

  function setBusy(on, note = "") {
    if (!btn) return;
    btn.classList.toggle("busy", on);
    btn.title = on && note ? `做成簡報：${note}` : "做成簡報";
  }

  function finishJob() {
    if (job?.timer) clearTimeout(job.timer);
    job = null;
    setBusy(false);
    if (card) draw();
  }

  function openLink(app, params) {
    return Promise.resolve(LoreLinks.open(app, params)).catch((e) => {
      LoreShell.toast(`打不開 L-Slide：${e?.message ?? e}`, { err: true, ms: 7000 });
    });
  }

  async function cancelJob() {
    const cur = job;
    if (!cur) return;
    cur.cancelled = true;
    cur.ctrl?.abort();
    const id = cur.id;
    finishJob();
    if (id) {
      try { await fetch(`${sc()}/api/todeck/jobs/${encodeURIComponent(id)}/cancel`, { method: "POST" }); } catch {}
    }
    LoreShell.toast("已取消做成簡報");
  }

  function trackJob(cur) {
    let misses = 0;
    const poll = async () => {
      if (job !== cur || cur.cancelled) return;
      try {
        const r = await fetch(`${sc()}/api/todeck/jobs/${encodeURIComponent(cur.id)}`, { cache: "no-store" });
        if (!r.ok) throw new Error(String(r.status));
        const st = await r.json();
        misses = 0;
        if (job !== cur || cur.cancelled) return;
        const state = st.state ?? st.status;
        if (state === "done") {
          finishJob();
          const res = st.result ?? {};
          const msg = res.slides ? `簡報已建立（${res.slides} 頁）` : "簡報已建立";
          lastNotice = LoreShell.toast(msg, { action: res.name ? { label: "開啟", run: () => openLink("sc", { deck: res.name }) } : undefined, ms: 8000 });
          return;
        }
        if (state === "review") {
          finishJob();
          lastNotice = LoreShell.toast("簡報大綱已就緒，請在 L-Slide 確認", { action: { label: "前往", run: () => openLink("sc", { job: cur.id }) }, ms: 8000 });
          return;
        }
        if (state === "failed") {
          const fail = st.failure ?? {};
          const msg = fail.error ?? st.error ?? "簡報產生失敗";
          const alt = fail.alternative;
          finishJob();
          const action = alt?.engine && cur.body?.source
            ? { label: alt.label || "改用另一個", run: () => { if (attempt === cur.attemptId) return submit(alt.engine, cur.mode, cur.body); } }
            : { label: "查看", run: () => openLink("sc", { job: cur.id }) };
          LoreShell.toast(`做成簡報失敗：${msg}`, { err: true, action, ms: 9000 });
          return;
        }
        if (state === "stopped" || state === "interrupted") {
          finishJob();
          LoreShell.toast(state === "stopped" ? "已取消做成簡報" : "做成簡報已中斷", { err: state !== "stopped", ms: 7000 });
          return;
        }
        const label = st.stage_label || st.message || st.stage || "產生中…";
        cur.note = `L-Slide 處理中：${label}`;
        setBusy(true, cur.note);
        if (card) draw();
      } catch {
        misses++;
        if (misses >= 3) {
          finishJob();
          LoreShell.toast("無法取得 L-Slide 的簡報進度，請打開 L-Slide 確認", { err: true, action: { label: "開啟 L-Slide", run: () => openLink("sc", { job: cur.id }) }, ms: 9000 });
          return;
        }
      }
      if (job === cur && !cur.cancelled) cur.timer = setTimeout(poll, 1500);
    };
    cur.timer = setTimeout(poll, 1200);
  }

  async function submit(engine, mode, previous) {
    if (job) return;
    // A previously opened panel must not submit a newly selected paper.
    // After submission the resolved source stays fixed while L-Slide starts.
    if (card && opts.documentId && openedDocument !== opts.documentId()) {
      ++attempt;
      close();
      btn.focus();
      lastNotice = LoreShell.toast("已切換論文，請重新選擇「做成簡報」", { err: true });
      return;
    }
    // read before the card is redrawn as the progress line
    const chosen = who ? { presenter: who.presenter.value, supervisor: who.supervisor.value } : {};
    const id = ++attempt;
    const body = previous ? { ...previous, engine } : {
      length: pref.get("length", "standard"), lang: pref.get("lang", "zh"), notes: pref.get("notes", "zh"),
      style: pref.get("style"), engine: engine ?? (pref.get("model", "") || undefined), mode, ...chosen,
    };
    const ctrl = new AbortController();
    const cur = { id: null, note: "正在準備簡報…", ctrl, timer: 0, cancelled: false, mode, body, attemptId: id };
    job = cur;
    setBusy(true, cur.note);
    draw();
    let tracking = false;
    try {
      const source = await opts.source({});
      if (cur.cancelled || job !== cur) return;
      if (!source) throw new Error("先開一篇論文");
      // Retrying changes only the engine. Never apply an earlier request to another document.
      if (previous) {
        const old = previous.source;
        if (source.kind !== old.kind || source.sha !== old.sha || source.path !== old.path) {
          throw new Error("已切換論文，請重新選擇「做成簡報」");
        }
      }
      body.source = source;
      await reach(() => { if (cur.cancelled) return false; cur.note = "正在開啟 L-Slide…"; setBusy(true, cur.note); draw(); });
      if (cur.cancelled || job !== cur) return;
      cur.note = "正在送往 L-Slide…";
      setBusy(true, cur.note);
      draw();
      let r;
      try {
        r = await fetch(`${sc()}/api/todeck`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body), signal: ctrl.signal });
      } catch (err) {
        if (cur.cancelled || err?.name === "AbortError") return;
        throw Object.assign(new Error("L-Slide 沒有開啟"), { open: true });
      }
      const v = await r.json().catch(() => ({}));
      if (!r.ok) throw Object.assign(new Error(v.error ?? `L-Slide：${r.status}`), { alt: v.alternative });
      if (cur.cancelled || job !== cur) return;
      if (v.job) {
        // the work runs in L-Slide as a job; keep tracking progress and surface any failure here
        cur.id = v.job;
        cur.note = "在 L-Slide 進行中…";
        setBusy(true, cur.note);
        tracking = true;
        close();
        openLink("sc", { job: v.job });
        lastNotice = LoreShell.toast("簡報產生中（點上方「做成簡報」可看進度或取消）", { action: { label: "前往", run: () => openLink("sc", { job: v.job }) }, ms: 8000 });
        trackJob(cur);
        return;
      }
      close();
      lastNotice = LoreShell.toast(`簡報已建立（${v.slides} 頁）`, { action: { label: "開啟", run: () => openLink("sc", { deck: v.name }) }, ms: 8000 });
      openLink("sc", { deck: v.name });
    } catch (e) {
      if (cur.cancelled || e?.name === "AbortError") return;
      const action = e.alt && body.source ? {
        label: e.alt.label,
        run: () => { if (attempt === id) return submit(e.alt.engine, mode, body); },
      } : e.open ? { label: "開啟 L-Slide", run: () => openLink("sc") } : null;
      LoreShell.toast(e.message, { err: true, action, ms: 9000 });
    } finally {
      if (!tracking && job === cur) finishJob();
    }
  }

  function attach() {
    const anchor = document.querySelector(opts.before);
    if (!anchor) return false;
    if (document.getElementById("actDeck")) return true;
    if (!document.getElementById("makedeckCss")) document.head.append(h("style", { id: "makedeckCss" }, CSS));
    btn = h("button", { type: "button", class: "ico", id: "actDeck", "aria-label": "做成簡報", title: "做成簡報", "aria-haspopup": "dialog", "aria-expanded": "false", onclick: toggle });
    btn.append(icon("deckOutline"));
    anchor.before(btn);
    return true;
  }

  /** Put the button before `before` (now, or once the shell has built the top bar). */
  function mount(o) {
    opts = o;
    pref = store(o.key ?? "lore.todeck");
    if (!attach()) {
      const mo = new MutationObserver(() => { if (attach()) mo.disconnect(); });
      mo.observe(document.documentElement, { childList: true, subtree: true });
    }
  }

  return { mount, open: () => toggle(), create };
})();
