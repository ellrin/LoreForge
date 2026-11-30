"use strict";
// Word mode: the print page's logic. Loads a document read-only, waits for layout, then flags
// <html data-ready="1"> (or "error" + data-error) so headless Chrome knows when to print.
(function (root) {
  const frame = (doc) => new Promise((res) => {
    const raf = root.requestAnimationFrame ?? (doc.defaultView && doc.defaultView.requestAnimationFrame);
    if (typeof raf === "function") raf.call(doc.defaultView ?? root, () => res());
    else setTimeout(res, 50);
  });
  async function run({ engine, fetch = root.fetch, id, doc = root.document }) {
    const el = doc.documentElement;
    try {
      const r = await fetch(`/api/docs/${encodeURIComponent(id)}/file`);
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      const bytes = new Uint8Array(await r.arrayBuffer());
      await engine.load(bytes, { readOnly: true });
      if (doc.fonts && doc.fonts.ready) await doc.fonts.ready;
      await frame(doc);
      await frame(doc);
      el.dataset.ready = "1";
    } catch (e) {
      el.dataset.error = String((e && e.message) || e);
      el.dataset.ready = "error";
    }
  }
  root.PCDocxPrint = { run };
  if (typeof document !== "undefined" && root.PCDocxEngine && typeof location !== "undefined") {
    const id = new URLSearchParams(location.search).get("id");
    run({ engine: root.PCDocxEngine.create(), id });
  }
})(typeof window !== "undefined" ? window : globalThis);
