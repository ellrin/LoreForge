// Word 模式 J4: the document's outline (left navigator) and word count (status bar), logic only.
//   const o = PCDocxOutline.bind(engine, (items, currentId) => draw(...), { debounceMs: 300 });
//   o.refresh()  re-read the outline now      o.click(id)  scroll there, mark it current
//   o.count()    words of engine.text()       o.stop()     detach listeners and timers
"use strict";

(function (root) {
  // Same rule as ui/wordcount.js `prose`: one per CJK character, one per Latin word.
  // (wordcount.js needs a DOM and the paper state at load, so the rule is repeated here, identically.)
  const CJK = /[぀-ヿ㐀-䶿一-鿿豈-﫿가-힯]|[\ud840-\ud87e][\udc00-\udfff]/g;
  function words(s) {
    s = String(s ?? "");
    const c = (s.match(CJK) ?? []).length;
    const w = s.replace(CJK, " ").split(/[\s　-〿＀-￯]+/).filter((t) => /[\p{L}\p{N}]/u.test(t)).length;
    return c + w;
  }

  function bind(engine, render, { debounceMs = 300 } = {}) {
    let cur = engine.currentHeading();
    let timer = null;
    let stopped = false;
    const draw = () => { if (!stopped) render(engine.outline(), cur); };

    const offChange = engine.on("change", () => {
      if (stopped) return;
      clearTimeout(timer);
      timer = setTimeout(() => { timer = null; draw(); }, debounceMs);
    });
    const offSel = engine.on("selection", () => {
      if (stopped) return;
      const h = engine.currentHeading();
      if (h !== cur) { cur = h; draw(); }
    });

    draw();
    return {
      refresh() { cur = engine.currentHeading(); draw(); },
      click(id) { if (stopped) return; engine.scrollTo(id); cur = id; draw(); },
      count: () => words(engine.text()),
      stop() {
        stopped = true;
        clearTimeout(timer); timer = null;
        offChange?.(); offSel?.();
      },
    };
  }

  root.PCDocxOutline = { bind, words };
})(typeof window !== "undefined" ? window : globalThis);
