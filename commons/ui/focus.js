// The app in front, told to L-Echo: L-Echo shows the functions of the Lore app the author clicked
// last, so every page says "my window is in front" quickly and reliably (POST /api/lore/focus
// {doc, title, state}) and may be asked to start a Mode function (GET /api/lore/focus/events, event
// `act`). Served as `/focus.js` by `lore_shell::FILES`; `LoreShell.mount` loads it and starts it for
// every app except L-Echo (`le`). The server side is `lore_shell::focus`.
//
//   LoreFocus.start(app);             // from LoreShell.mount; "le" does nothing; twice wires once
//   LoreFocus.set({
//     doc: () => ({ doc, title, state }),   // optional: what is open and where in it
//     acts: { page: () => {…} },            // optional: Mode functions L-Echo may ask the page to start
//     onTurn: () => {…},                    // optional: the window is in front again
//   });                                     // before or after start, again later: the newest wins
//   LoreFocus.now();                  // the document or the place in it changed: tell L-Echo now
//   LoreFocus.invoke({ function?, prompt?, launch? }); // reverse-invoke L-Echo (POST /api/lore/invoke)
// Reports go out on: start while focused, the window's focus, becoming visible while focused, a press
// or key (at most one per second unless the payload changed), now(), and a 5 s heartbeat while in
// front (so an L-Echo opened later learns it). Silent: errors are swallowed, nothing is shown.
"use strict";

window.LoreFocus = (() => {
  let opts = {};            // { doc, acts, onTurn }
  let started = false;
  let blurred = false;      // the window lost focus since the last focus event
  let last = "";            // the last payload sent, as JSON
  let lastAt = 0;           // when a press last reported
  let source = null;        // the EventSource for acts

  const front = () => { try { return !!document.hasFocus(); } catch { return false; } };

  /** An element (or a client rectangle) as a rectangle on the screen, or null when it has no size. */
  function onScreen(x) {
    const r = x?.getBoundingClientRect ? x.getBoundingClientRect() : x;
    if (!r || !(r.width > 0 && r.height > 0)) return null;
    const ox = window.screenX ?? 0, oy = (window.screenY ?? 0) + Math.max(0, (window.outerHeight ?? 0) - (window.innerHeight ?? 0));
    return { x: Math.round(ox + r.left), y: Math.round(oy + r.top), w: Math.round(r.width), h: Math.round(r.height) };
  }

  /** L-Echo never covers the main area: `clear` = what he reads or edits, `room` = where L-Echo may
   *  sit (`opts.area`: the app's own elements; else the right strip of the window is the room). */
  function areas() {
    let a = null;
    try { a = opts.area?.() ?? null; } catch { /* not ready */ }
    let clear = onScreen(a?.clear), room = onScreen(a?.room);
    if (!clear || !room) {
      const W = window.innerWidth, H = window.innerHeight, s = Math.min(360, Math.round(W * 0.3));
      clear = onScreen({ left: 0, top: 0, width: W - s, height: H });
      room = onScreen({ left: W - s, top: 0, width: s, height: H });
    }
    return clear && room ? { clear, room } : {};
  }

  function payload() {
    let p = { doc: "", title: "", state: null };
    try {
      const d = opts.doc?.();
      if (d && typeof d === "object") p = { doc: d.doc ?? "", title: d.title ?? "", state: d.state ?? null };
    } catch { /* an app whose document is not ready: report empty */ }
    return { ...p, ...areas() };
  }

  function report() {
    const p = payload();
    last = JSON.stringify(p);
    lastAt = Date.now();
    try {
      Promise.resolve(fetch("/api/lore/focus", { method: "POST", headers: { "content-type": "application/json" }, body: last })).catch(() => {});
    } catch { /* the server restarts: the heartbeat tells it again */ }
  }

  function openActs() {
    if (!started || source || !opts.acts || !Object.keys(opts.acts).length) return;
    if (typeof EventSource === "undefined") return;
    try {
      source = new EventSource("/api/lore/focus/events");
      source.addEventListener("act", (e) => {
        try {
          const name = JSON.parse(e.data)?.function;
          const f = opts.acts?.[name];
          if (typeof f === "function") f();
        } catch (err) { console.warn(err); }
      });
    } catch { source = null; }
  }

  function get() {
    return { ...opts };
  }

  function set(o) {
    opts = o && typeof o === "object" ? o : {};
    openActs();
  }

  function now() {
    if (started && front()) report();   // not in front: the next focus event reports anyway
  }

  /** Explicitly invoke L-Echo from this app (POST /api/lore/invoke) with current doc/title/state/area
   *  plus optional { function, prompt, launch } (launch defaults to true). */
  async function invoke(o = {}) {
    const req = o && typeof o === "object" ? o : {};
    const base = payload();
    const body = {
      doc: req.doc !== undefined ? req.doc : base.doc,
      title: req.title !== undefined ? req.title : base.title,
      state: req.state !== undefined ? req.state : base.state,
      launch: req.launch ?? true,
    };
    const clear = req.clear !== undefined ? req.clear : base.clear;
    const room = req.room !== undefined ? req.room : base.room;
    if (clear) body.clear = clear;
    if (room) body.room = room;
    if (req.function != null && String(req.function).trim()) body.function = String(req.function).trim();
    if (req.prompt != null && String(req.prompt).trim()) body.prompt = String(req.prompt).trim();
    try {
      const r = await fetch("/api/lore/invoke", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
      });
      const v = typeof r?.json === "function" ? await r.json().catch(() => ({})) : {};
      if (!r?.ok) {
        const error = v?.error ?? `HTTP ${r?.status ?? 0}`;
        if (!req.quiet) window.LoreShell?.toast?.(error, { err: true });
        return { ok: false, status: r?.status ?? 0, error };
      }
      return v && typeof v === "object" ? { ok: true, ...v } : { ok: true };
    } catch (e) {
      const error = String(e?.message || e || "無法連線");
      if (!req.quiet) window.LoreShell?.toast?.(error, { err: true });
      return { ok: false, status: 0, error };
    }
  }

  function start(app) {
    if (app === "le" || started) return;
    started = true;
    window.addEventListener("focus", () => {
      if (blurred) { blurred = false; try { opts.onTurn?.(); } catch (e) { console.warn(e); } }
      report();
    });
    window.addEventListener("blur", () => { blurred = true; });
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible" && front()) report();
    });
    const press = () => {
      if (!front()) return;
      if (Date.now() - lastAt < 1000 && JSON.stringify(payload()) === last) return;
      report();
    };
    document.addEventListener("pointerdown", press, true);
    document.addEventListener("keydown", press, true);
    setInterval(() => { if (front()) report(); }, 5000);
    openActs();
    if (front()) report();
  }

  return { start, set, get, now, invoke };
})();
