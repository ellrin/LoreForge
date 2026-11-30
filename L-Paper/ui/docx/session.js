"use strict";
// Word 模式 J3: opening, saving and conflicts of one Word document in the page (docs/word-mode.md §6, §7).
//   const s = PCDocxSession.create({ engine, id, user });  await s.open();
// state: loading | preparing (shown, baseline being taken, editing locked) | saved | dirty | saving | conflict | needsChoice | error
// events: "state" (new state), "saved" ({changed, added, removed}), "error" (message)

(function (root) {
  function create({ engine, id, fetch = root.fetch && root.fetch.bind(root), autosave = true, idleMs = 3000, user } = {}) {
    const base = `/api/docs/${encodeURIComponent(id)}`;
    const handlers = {};
    let state = "loading";
    let stamp = null;
    let reasons = [];
    let message = "";
    let whole = false;       // the author agreed to whole-file overwrite: later saves add ?whole=1
    let timer = null;
    let inflight = null;     // the running save's promise
    let queued = null;       // the one save waiting behind it
    let seq = 0;             // bumps on every change, to see edits made during a save

    const emit = (t, d) => (handlers[t] ?? []).slice().forEach((f) => f(d));
    const setState = (s) => { if (state !== s) { state = s; emit("state", s); } };
    const fail = (msg) => { message = msg; setState("error"); emit("error", msg); };
    const blocked = () => state === "conflict" || state === "needsChoice";
    const opening = () => state === "loading" || state === "preparing";
    const errText = async (r) => { try { const j = await r.json(); return j.error || j.message || `HTTP ${r.status}`; } catch { return `HTTP ${r.status}`; } };
    const msgOf = (e) => String((e && e.message) || e);

    async function open() {
      clearTimeout(timer);
      setState("loading");
      reasons = [];
      try {
        const r = await fetch(`${base}/file`);
        if (!r.ok) { fail(await errText(r)); return false; }
        stamp = r.headers.get("X-Stamp");
        const bytes = new Uint8Array(await r.arrayBuffer());
        await engine.load(bytes, { user });
        // the document shows now; editing waits until the baseline is taken (a long file takes seconds,
        // and an edit made meanwhile must not end up in the baseline)
        const lock = (on) => { try { engine.lock?.(on); } catch { /* an editor that cannot lock still opens */ } };
        lock(true);
        setState("preparing");
        let first;
        try { first = await engine.exportDocx(); } finally { lock(false); }
        const b = await fetch(`${base}/baseline`, { method: "POST", body: first });
        if (!b.ok) { fail(await errText(b)); return false; }
        engine.markSaved();
        seq = 0;
        setState("saved");
        return true;
      } catch (e) { fail(msgOf(e)); return false; }
    }

    async function doSave(forceWhole) {
      clearTimeout(timer);
      setState("saving");
      const at = seq;
      try {
        const bytes = await engine.exportDocx();
        const q = whole || forceWhole ? "?whole=1" : "";
        const r = await fetch(`${base}/file${q}`, { method: "PUT", headers: { "If-Match": stamp }, body: bytes });
        if (r.ok) {
          const j = await r.json();
          stamp = j.stamp;
          if (forceWhole) whole = true;
          const clean = seq === at;
          if (clean) engine.markSaved();
          setState(clean ? "saved" : "dirty");
          emit("saved", { changed: j.changed, added: j.added, removed: j.removed });
          if (!clean) arm();
          return { ok: true };
        }
        if (r.status === 412) {
          const j = await r.json();
          reasons = j.reasons ?? [];
          setState("needsChoice");
          return { ok: false };
        }
        if (r.status === 409) { message = await errText(r); setState("conflict"); emit("error", message); return { ok: false }; }
        fail(await errText(r));
        return { ok: false };
      } catch (e) { fail(msgOf(e)); return { ok: false }; }
    }

    function startSave(forceWhole) {
      const p = doSave(forceWhole).finally(() => { if (inflight === p) inflight = null; });
      inflight = p;
      return p;
    }
    function run(forceWhole) {
      if (inflight) {
        // a save asked during one runs once after it
        if (!queued) queued = inflight.then(() => { queued = null; return blocked() ? { ok: false } : startSave(forceWhole); });
        return queued;
      }
      return startSave(forceWhole);
    }
    function save() { return blocked() || opening() ? Promise.resolve({ ok: false }) : run(false); }

    function arm() {
      if (!autosave) return;
      clearTimeout(timer);
      timer = setTimeout(() => { if (!blocked() && !opening()) save(); }, idleMs);
    }

    engine.on("change", () => {
      seq++;
      if (blocked() || opening()) return;
      // the editor also reports changes of its own (layout, undo back to the saved text): not an edit
      if (state !== "saving" && !engine.dirty()) { clearTimeout(timer); setState("saved"); return; }
      if (state !== "saving") setState("dirty");
      arm();
    });

    async function choose(kind) {
      if (kind === "copy") {
        try {
          const bytes = await engine.exportDocx();
          const r = await fetch(`${base}/copy`, { method: "POST", body: bytes });
          if (!r.ok) { fail(await errText(r)); return null; }
          const j = await r.json();
          return { id: j.id, path: j.path };
        } catch (e) { fail(msgOf(e)); return null; }
      }
      if (kind === "whole") { if (inflight) await inflight; return run(true); }
      if (kind === "reload") return open();
      throw new Error("choose: unknown " + kind);
    }

    return {
      open, save, choose,
      // review 2026-12-01: a save stopped for a choice or a conflict still holds the author's edits
      beforeClose: () => state === "dirty" || state === "saving" || ((blocked() || state === "error") && engine.dirty()),
      get state() { return state; },
      get stamp() { return stamp; },
      get reasons() { return reasons; },
      get message() { return message; },
      on(t, f) { (handlers[t] ??= []).push(f); return () => { handlers[t] = handlers[t].filter((g) => g !== f); }; },
    };
  }
  root.PCDocxSession = { create };
})(typeof window !== "undefined" ? window : globalThis);
