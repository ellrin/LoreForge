"use strict";
// Word mode: the print page's logic. Loads a document read-only, waits for layout, then flags
// <html data-ready="1"> (or "error" + data-error) so headless Chrome knows when to print.
(function (root) {
  const frame = (doc) => new Promise((res) => {
    const raf = root.requestAnimationFrame ?? (doc.defaultView && doc.defaultView.requestAnimationFrame);
    if (typeof raf === "function") raf.call(doc.defaultView ?? root, () => res());
    else setTimeout(res, 50);
  });
  const PAGES = ".superdoc-page, [data-page-number]";
  async function settled(doc, { quietMs = 600, maxMs = 60000 } = {}) {
    const count = () => (doc.querySelectorAll ? doc.querySelectorAll(PAGES).length : 0);
    let last = count(), since = Date.now();
    const t0 = Date.now();
    while (Date.now() - t0 < maxMs) {
      await new Promise((r) => setTimeout(r, 100));
      const n = count();
      if (n !== last) { last = n; since = Date.now(); }
      else if (Date.now() - since >= quietMs) return n;
    }
    return last;
  }
  /** The PDF's paper is the document's own page (Chrome prints with preferCSSPageSize). */
  function pageSize(doc) {
    const first = doc.querySelector ? doc.querySelector(PAGES) : null;
    if (!first || !doc.createElement) return;
    const r = first.getBoundingClientRect();
    if (!r.width || !r.height) return;
    const st = doc.createElement("style");
    st.textContent = `@page { size: ${Math.round(r.width)}px ${Math.round(r.height)}px; margin: 0 }`;
    doc.head.append(st);
  }
  async function run({ engine, fetch = root.fetch, id, doc = root.document }) {
    const el = doc.documentElement;
    try {
      const r = await fetch(`/api/docs/${encodeURIComponent(id)}/file`);
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      const bytes = new Uint8Array(await r.arrayBuffer());
      await engine.load(bytes, { readOnly: true, print: true });
      if (doc.fonts && doc.fonts.ready) await doc.fonts.ready;
      await frame(doc);
      await frame(doc);
      // the layout goes on after the editor says ready: wait until the page count holds still
      await settled(doc);
      pageSize(doc);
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
