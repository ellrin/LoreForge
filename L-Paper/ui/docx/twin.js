// LaTeX | Word switch logic (no DOM): find a document's twin, make it, say what to open.
// window.PCDocxTwin.create({fetch, settle}) -> {status(current), switchTo(current, {recreate})}
// current = {kind: "docx" | "paper", id}
(function () {
  "use strict";

  const pathOf = (current) =>
    current.kind === "docx"
      ? "/api/docs/" + encodeURIComponent(current.id) + "/twin"
      : "/api/papers/" + encodeURIComponent(current.id) + "/twin";
  const otherKind = (kind) => (kind === "docx" ? "paper" : "docx");

  // Read a reply; a non-2xx becomes a thrown Error carrying the server's message.
  async function reply(res) {
    let body = null;
    try { body = await res.json(); } catch (_) { /* no JSON body */ }
    if (!res.ok) throw new Error((body && body.error) || "失敗（" + res.status + "）");
    return body ?? {};
  }

  function create({ fetch = window.fetch, settle = async () => {} } = {}) {
    async function status(current) {
      const b = await reply(await fetch(pathOf(current)));
      return { exists: !!b.exists, id: b.id ?? null, stale: !!b.stale };
    }

    async function make(current, recreate) {
      const init = { method: "POST", headers: { "content-type": "application/json" } };
      init.body = JSON.stringify(recreate ? { recreate: true } : {});
      const b = await reply(await fetch(pathOf(current), init));
      const out = { open: { kind: otherKind(current.kind), id: b.id }, made: true };
      if (Array.isArray(b.notation)) out.notation = b.notation;
      return out;
    }

    async function switchTo(current, { recreate } = {}) {
      try {
        await settle(); // let the current document save first
        const s = await status(current);
        if (s.exists && s.stale && !recreate) return { ask: "stale", twin: { id: s.id } };   // listed or not (review 2026-12-01)
        if (s.exists && s.id != null) {
          if (!s.stale) return { open: { kind: otherKind(current.kind), id: s.id }, made: false };
          return await make(current, true);
        }
        return await make(current, false);
      } catch (e) {
        return { error: e.message || String(e) };
      }
    }

    return { status, switchTo };
  }

  window.PCDocxTwin = { create };
})();
