"use strict";
// Word 模式: tracked changes and comments (logic only; the panel is drawn by the page).
//   const r = PCDocxReview.bind(engine, {marks: {revisions, comments}, render})
//   render({tracking, changes, comments}) is called after every state change.
// When engine.caps.review === false the binding is read-only: nothing is called on the engine and
// note() says how many marks the file carries (kept on save).
(function (root) {
  const DEBOUNCE_MS = 300;
  const stamp = (d) => { const t = Date.parse(d); return Number.isNaN(t) ? 0 : t; };
  const newestFirst = (a, b) => stamp(b.date) - stamp(a.date);

  function bind(engine, opts = {}) {
    const marks = { revisions: 0, comments: 0, ...(opts.marks ?? {}) };
    const render = typeof opts.render === "function" ? opts.render : () => {};
    const enabled = engine.caps?.review !== false;
    let timer = null;
    let off = null;
    let stopped = false;

    const note = () => {
      if (!marks.revisions && !marks.comments) return "";
      return `這份檔案有 ${marks.revisions} 個修訂、${marks.comments} 個註解（存檔時保留）`;
    };

    if (!enabled) {
      const none = () => {};
      return { enabled: false, note, tracking: () => false, setTracking: none, list: () => ({ changes: [], comments: [] }), accept: none, reject: none, comment: none, refresh: none, stop: none };
    }

    const list = () => ({
      changes: engine.changes().slice().sort(newestFirst),
      comments: engine.comments().slice().sort(newestFirst),
    });
    const tracking = () => !!engine.tracking();
    const refresh = () => { if (!stopped) render({ tracking: tracking(), ...list() }); };

    off = engine.on("change", () => {
      if (stopped) return;
      clearTimeout(timer);
      timer = setTimeout(() => { timer = null; refresh(); }, DEBOUNCE_MS);
    });

    return {
      enabled: true,
      note,
      tracking,
      setTracking(on) { engine.setTracking(!!on); refresh(); },
      list,
      accept(id) { const ok = engine.accept(id); refresh(); return ok; },
      reject(id) { const ok = engine.reject(id); refresh(); return ok; },
      comment(text) {
        if (typeof text !== "string" || !text.trim()) return false;
        const ok = engine.addComment(text.trim());
        refresh();
        return ok;
      },
      refresh,
      stop() { stopped = true; clearTimeout(timer); timer = null; if (off) off(); },
    };
  }

  root.PCDocxReview = { bind };
})(typeof window !== "undefined" ? window : globalThis);
