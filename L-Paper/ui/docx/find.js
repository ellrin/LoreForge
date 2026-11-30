// Word 模式 J7a: find and replace logic over the engine (ui/docx/contract.js). No DOM; the page draws the bar.
//   const f = PCDocxFind.bind(engine, ({hits, index, q}) => draw(...), {delayMs: 200});
//   f.search("model", {matchCase: false})   debounced; resolves after the search ran (or null if superseded)
//   f.next(); f.prev(); f.replace("text"); f.replaceAll("text"); f.stop()
// With engine.caps.find === false the whole set is off: enabled false, every method returns null,
// and nothing on the engine is touched.
"use strict";

(function (root) {
  function bind(engine, render, { delayMs = 200 } = {}) {
    if (!engine || !engine.caps || engine.caps.find === false) {
      const off = () => null;
      return { enabled: false, search: off, next: off, prev: off, replace: off, replaceAll: off, stop: off };
    }
    let q = "", matchCase = false, hits = [], index = -1;
    let timer = null, pending = null;   // pending: resolver of the waiting search promise
    const draw = () => render({ hits: hits.length, index, q });
    const cancel = () => {
      if (timer) { clearTimeout(timer); timer = null; }
      if (pending) { pending(null); pending = null; }
    };
    const goto = (i) => {
      if (!hits.length) { index = -1; draw(); return; }
      index = ((i % hits.length) + hits.length) % hits.length;
      engine.gotoHit(hits[index].id);
      draw();
    };
    const run = (at) => {
      hits = q ? engine.find(q, { matchCase }) : [];
      if (!hits.length) { index = -1; draw(); return; }
      goto(Math.min(at, hits.length - 1));
    };
    return {
      enabled: true,
      search(query, opts = {}) {
        cancel();
        q = String(query ?? ""); matchCase = !!opts.matchCase;
        return new Promise((resolve) => {
          pending = resolve;
          timer = setTimeout(() => {
            timer = null; pending = null;
            try { run(0); resolve(hits.length); } catch (e) { resolve(null); throw e; }
          }, delayMs);
        });
      },
      next() { if (!hits.length) return null; goto(index + 1); return index; },
      prev() { if (!hits.length) return null; goto(index - 1); return index; },
      replace(text) {
        if (index < 0 || !hits[index]) return null;
        const at = index;
        const ok = engine.replaceHit(hits[at].id, String(text ?? ""));
        run(at);   // search again; stay at the same index, or the last one
        return !!ok;
      },
      replaceAll(text) {
        cancel();
        if (!q) return null;
        const n = engine.replaceAll(q, String(text ?? ""));
        hits = []; index = -1; draw();
        return n;
      },
      stop() { cancel(); q = ""; hits = []; index = -1; draw(); return null; },
    };
  }
  root.PCDocxFind = { bind };
})(typeof window !== "undefined" ? window : globalThis);
