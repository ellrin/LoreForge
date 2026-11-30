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

  function payload() {
    try {
      const d = opts.doc?.();
      if (d && typeof d === "object") return { doc: d.doc ?? "", title: d.title ?? "", state: d.state ?? null };
    } catch { /* an app whose document is not ready: report empty */ }
    return { doc: "", title: "", state: null };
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

  function set(o) {
    opts = o && typeof o === "object" ? o : {};
    openActs();
  }

  function now() {
    if (started && front()) report();   // not in front: the next focus event reports anyway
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

  return { start, set, now };
})();
