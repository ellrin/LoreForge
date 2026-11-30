// Word mode: the editor's selection handed to L-Echo through the shared LoreSelection
// (commons/ui/selection.js). PCDocxSelection.watch({engine, docId, sel}) → {gather, apply, undo, redo, stop}.
"use strict";

(function (root) {
  const CONTEXT_CAP = 8000;

  function watch({ engine, docId, sel = root.LoreSelection }) {
    let gathered = null;   // the text of the last payload handed out: apply() checks the selection is still it
    let stopped = false;

    /** The current selection as an L-Echo payload, or null when there is nothing usable. */
    function gather() {
      if (stopped) return null;
      let s = null;
      try { s = engine.selection(); } catch (e) { console.error(e); }
      if (!s || typeof s.text !== "string" || !s.text.trim()) return null;
      const before = s.before ?? "", after = s.after ?? "";
      // before / after carry neighbouring paragraphs ("\n" between): the last line of before and the
      // first line of after belong to the selection's own paragraph.
      const bi = before.lastIndexOf("\n"), ai = after.indexOf("\n");
      const prev = bi >= 0 ? before.slice(0, bi).split("\n").pop() : "";
      const next = ai >= 0 ? after.slice(ai + 1).split("\n")[0] : "";
      const context = [prev, s.paragraph ?? "", next].filter((x) => x).join("\n").slice(0, CONTEXT_CAP);
      gathered = s.text;
      return {
        doc: docId,
        source: (s.headings ?? []).join(" › "),
        text: s.text,
        prefix: before,
        suffix: after,
        context,
        scope: "paragraph",
        keep: [],
      };
    }

    /** Replace the selection with L-Echo's rewrite (one undo step): true, or why not (a string). */
    function apply(afterText) {
      let s = null;
      try { s = engine.selection(); } catch { /* treated as moved */ }
      if (!s || s.text !== gathered) return "選取的文字已經變了，沒有套用";
      let ok = false;
      try { ok = engine.replaceSelection(afterText); } catch (e) { console.error(e); }
      return ok ? true : "套用失敗";
    }

    // An undo / redo is not a selection to hand over.
    const quiet = (fn) => (sel?.quiet ? sel.quiet(fn) : fn());
    const undo = () => quiet(() => engine.undo());
    const redo = () => quiet(() => engine.redo());
    const stop = () => { stopped = true; gathered = null; };

    sel?.watch({ gather, apply });
    return { gather, apply, undo, redo, stop };
  }

  root.PCDocxSelection = { watch };
})(typeof window !== "undefined" ? window : globalThis);
