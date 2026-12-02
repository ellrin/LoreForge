// Word 模式: an editor double for the page modules' tests (node, no DOM). Same contract as
// engine.js (ui/docx/contract.js): paragraphs in memory, one selection, an undo stack.
//   const eng = PCDocxFake.create({ paragraphs: [{style: "Heading 1", text: "Intro"}, {text: "Body."}], caps: {review: true} })
//   eng.select(paragraphIndex, from, to)   — test helper: set the selection (fires "selection")
//   eng.type(paragraphIndex, text)         — test helper: an edit by the author (fires "change")
//   eng.fail.export = new Error("…")       — test helper: make a method fail
//   eng.calls                              — every contract call, [name, ...args]
"use strict";

(function (root) {
  const HEAD = /^(?:heading|標題)\s*(\d)$/i;
  function create(init = {}) {
    let paras = (init.paragraphs ?? [{ text: "" }]).map((p, i) => ({ id: `p${i + 1}`, style: p.style ?? "Normal", text: p.text ?? "" }));
    const caps = { review: false, find: true, pages: true, ...(init.caps ?? {}) };
    const undo = [], redo = [];
    const on = {};
    let sel = null;          // {i, from, to}
    let margins = { top: 2.54, right: 2.54, bottom: 2.54, left: 2.54, ...(init.margins ?? {}) };
    let saved = JSON.stringify({ paras, margins });
    let tracking = false;
    let changes = init.changes ?? [];
    let comments = init.comments ?? [];
    let current = null;
    let nextId = paras.length + 1;
    let findLen = 0;         // length of the last query, for replaceHit
    const calls = [];
    const fail = {};
    const emit = (t, d) => (on[t] ?? []).slice().forEach((f) => f(d));
    const snap = () => JSON.stringify({ paras, margins });
    const edit = (fn) => { undo.push(snap()); redo.length = 0; fn(); emit("change"); };
    const need = (c) => { if (!caps[c]) throw new Error("不支援"); };
    const rec = (name, args, fn) => { calls.push([name, ...args]); if (fail[name]) throw fail[name]; return fn(); };
    const headings = (i) => {
      const out = [];
      let lvl = 99;
      for (let k = i - 1; k >= 0; k--) {
        const m = HEAD.exec(paras[k].style);
        if (m && +m[1] < lvl) { out.unshift(paras[k].text); lvl = +m[1]; }
      }
      return out;
    };
    const eng = {
      caps,
      calls, fail,
      load: (bytes, o = {}) => rec("load", [bytes, o], async () => { emit("ready"); }),
      exportDocx: () => rec("exportDocx", [], async () => new TextEncoder().encode(JSON.stringify(paras))),
      dirty: () => snap() !== saved,
      markSaved: () => rec("markSaved", [], () => { saved = snap(); }),
      on: (t, f) => { (on[t] ??= []).push(f); return () => { on[t] = on[t].filter((g) => g !== f); }; },
      undo: () => rec("undo", [], () => { if (!undo.length) return false; redo.push(snap()); const s = JSON.parse(undo.pop()); paras = s.paras; margins = s.margins; emit("change"); return true; }),
      redo: () => rec("redo", [], () => { if (!redo.length) return false; undo.push(snap()); const s = JSON.parse(redo.pop()); paras = s.paras; margins = s.margins; emit("change"); return true; }),
      canUndo: () => undo.length > 0,
      canRedo: () => redo.length > 0,
      selection: () => rec("selection", [], () => {
        if (!sel || sel.from === sel.to) return null;
        const p = paras[sel.i];
        const before = (paras.slice(0, sel.i).map((x) => x.text).join("\n") + (sel.i ? "\n" : "") + p.text.slice(0, sel.from)).slice(-400);
        const after = (p.text.slice(sel.to) + (sel.i < paras.length - 1 ? "\n" : "") + paras.slice(sel.i + 1).map((x) => x.text).join("\n")).slice(0, 400);
        return { text: p.text.slice(sel.from, sel.to), before, after, paragraph: p.text, headings: headings(sel.i) };
      }),
      replaceSelection: (text) => rec("replaceSelection", [text], () => {
        if (!sel || sel.from === sel.to) return false;
        edit(() => { const p = paras[sel.i]; p.text = p.text.slice(0, sel.from) + text + p.text.slice(sel.to); sel = { i: sel.i, from: sel.from, to: sel.from + text.length }; });
        return true;
      }),
      outline: () => paras.map((p) => [p, HEAD.exec(p.style)]).filter(([, m]) => m).map(([p, m]) => ({ id: p.id, level: +m[1], text: p.text })),
      scrollTo: (id) => rec("scrollTo", [id], () => { current = id; }),
      currentHeading: () => current,
      text: () => paras.map((p) => p.text).join("\n"),
      format: (cmd, value) => rec("format", [cmd, value], () => {
        if (cmd === "style" && sel) { edit(() => { paras[sel.i].style = value; }); return true; }
        if (cmd === "margins" && value && typeof value === "object") {
          edit(() => {
            for (const k of ["top", "right", "bottom", "left"]) {
              if (value[k] != null && Number.isFinite(Number(value[k]))) margins[k] = Math.max(0, Math.min(10, Number(value[k])));
            }
          });
          return true;
        }
        return true;
      }),
      margins: () => ({ ...margins }),
      state: () => ({ bold: false, italic: false, underline: false, style: sel ? paras[sel.i].style : "Normal", font: "", size: 11, align: "left", list: "" }),
      find: (q, o = {}) => rec("find", [q, o], () => {
        need("find");
        findLen = q.length;
        const hits = [];
        paras.forEach((p, i) => {
          const hay = o.matchCase ? p.text : p.text.toLowerCase();
          const needle = o.matchCase ? q : q.toLowerCase();
          let at = q ? hay.indexOf(needle) : -1;
          while (at >= 0) { hits.push({ id: `${i}:${at}`, text: p.text.slice(at, at + q.length), context: p.text }); at = hay.indexOf(needle, at + q.length); }
        });
        return hits;
      }),
      gotoHit: (id) => rec("gotoHit", [id], () => { need("find"); const [i, at] = id.split(":").map(Number); sel = { i, from: at, to: at + (paras[i] ? 0 : 0) }; }),
      replaceHit: (id, text) => rec("replaceHit", [id, text], () => {
        need("find");
        const [i, at] = id.split(":").map(Number);
        if (!paras[i]) return false;
        edit(() => { const p = paras[i]; p.text = p.text.slice(0, at) + text + p.text.slice(at + findLen); });
        return true;
      }),
      replaceAll: (q, text) => rec("replaceAll", [q, text], () => {
        need("find");
        let n = 0;
        edit(() => { paras.forEach((p) => { const parts = p.text.split(q); n += parts.length - 1; p.text = parts.join(text); }); });
        return n;
      }),
      tracking: () => { need("review"); return tracking; },
      setTracking: (v) => rec("setTracking", [v], () => { need("review"); tracking = !!v; }),
      changes: () => { need("review"); return changes.slice(); },
      comments: () => { need("review"); return comments.slice(); },
      accept: (id) => rec("accept", [id], () => { need("review"); const n = changes.length; changes = changes.filter((c) => c.id !== id); return changes.length < n; }),
      reject: (id) => rec("reject", [id], () => { need("review"); const n = changes.length; changes = changes.filter((c) => c.id !== id); return changes.length < n; }),
      addComment: (text) => rec("addComment", [text], () => { need("review"); if (!sel) return false; comments.push({ id: `c${nextId++}`, author: "ellrin", date: "2026-01-01T00:00:00Z", text, quote: paras[sel.i].text.slice(sel.from, sel.to) }); return true; }),
      zoom: (f) => rec("zoom", [f], () => {}),
      lock: (on) => rec("lock", [on], () => {}),
      destroy: () => rec("destroy", [], () => {}),
      // ── test helpers ──
      select(i, from, to) { sel = { i, from, to }; emit("selection"); },
      type(i, text) { edit(() => { paras[i].text += text; }); },
      paragraphs: () => paras.map((p) => ({ ...p })),
    };
    return eng;
  }
  root.PCDocxFake = { create };
})(typeof window !== "undefined" ? window : globalThis);
