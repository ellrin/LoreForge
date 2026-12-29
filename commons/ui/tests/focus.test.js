// node commons/ui/tests/focus.test.js — when LoreFocus (commons/ui/focus.js) tells the server that
// this window is in front. A fake window, document, fetch, EventSource, clock and interval.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const src = fs.readFileSync(path.join(__dirname, "..", "focus.js"), "utf8");

function page() {
  const on = { window: {}, document: {} };
  const add = (k) => (t, f) => (on[k][t] ??= []).push(f);
  const st = { focused: true, t: 1000, visible: "visible", sources: [], beats: [], nextRes: null };
  const document = { addEventListener: add("document"), hasFocus: () => st.focused, get visibilityState() { return st.visible; } };
  const window = { addEventListener: add("window") };
  const posts = [];
  const fetch = async (url, o) => {
    posts.push({ url, ...JSON.parse(o.body) });
    if (st.nextRes) { const r = st.nextRes; st.nextRes = null; return typeof r === "function" ? r() : r; }
    return { ok: true, status: 200, json: async () => ({ ok: true }) };
  };
  class EventSource {
    constructor(url) { this.url = url; this.on = {}; st.sources.push(this); }
    addEventListener(t, f) { this.on[t] = f; }
  }
  const ctx = vm.createContext({
    window, document, fetch, EventSource, console, JSON, Promise, Object,
    Date: { now: () => st.t },
    setInterval: (f) => { st.beats.push(f); return st.beats.length; },
  });
  vm.runInContext(src, ctx);
  const fire = (k, t, e = {}) => (on[k][t] ?? []).forEach((f) => f({ type: t, ...e }));
  return { f: window.LoreFocus, posts, st, fire, count: (k, t) => (on[k][t] ?? []).length, tick: () => st.beats.forEach((f) => f()) };
}
const flush = () => new Promise((r) => setImmediate(r));

(async () => {
  // reports_on_window_focus
  {
    const p = page();
    p.f.set({ doc: () => ({ doc: "a.tex", title: "A", state: { s: 1 } }) });
    p.f.start("lp");
    assert.equal(p.posts.length, 1, "start while focused");
    assert.deepEqual({ ...p.posts[0] }, { url: "/api/lore/focus", doc: "a.tex", title: "A", state: { s: 1 } });
    p.st.focused = false; p.fire("window", "blur");
    p.f.now();
    assert.equal(p.posts.length, 1, "not in front: now() waits");
    p.st.focused = true; p.fire("window", "focus");
    assert.equal(p.posts.length, 2);
    p.st.t += 10; p.fire("document", "visibilitychange");
    assert.equal(p.posts.length, 3);
    p.st.visible = "hidden"; p.fire("document", "visibilitychange");
    assert.equal(p.posts.length, 3);
  }
  // presses_are_throttled
  {
    const p = page();
    p.f.start("lp");
    const n = p.posts.length;
    p.st.t += 100; p.fire("document", "pointerdown"); p.fire("document", "keydown");
    assert.equal(p.posts.length, n, "same payload within a second");
    p.st.t += 1000; p.fire("document", "keydown");
    assert.equal(p.posts.length, n + 1);
  }
  // a_changed_document_reports_at_once
  {
    const p = page();
    let title = "one";
    p.f.set({ doc: () => ({ doc: "d", title, state: null }) });
    p.f.start("lp");
    const n = p.posts.length;
    title = "two";
    p.st.t += 10; p.fire("document", "keydown");
    assert.equal(p.posts.length, n + 1, "a press with a changed payload");
    title = "three";
    p.f.now(); await flush();
    assert.equal(p.posts.length, n + 2);
    assert.equal(p.posts.at(-1).title, "three");
  }
  // heartbeat_only_while_in_front
  {
    const p = page();
    p.f.start("lp");
    const n = p.posts.length;
    p.tick(); assert.equal(p.posts.length, n + 1);
    p.st.focused = false; p.tick(); p.tick();
    assert.equal(p.posts.length, n + 1);
  }
  // doc_that_throws_reports_empty
  {
    const p = page();
    p.f.set({ doc: () => { throw new Error("not ready"); } });
    p.f.start("lp");
    assert.deepEqual({ ...p.posts[0] }, { url: "/api/lore/focus", doc: "", title: "", state: null });
    const q = page();
    q.f.start("lp");
    assert.equal(q.posts[0].doc, "");
  }
  // never_for_le
  {
    const p = page();
    p.f.start("le");
    p.f.now(); p.fire("window", "focus"); p.tick();
    assert.equal(p.posts.length, 0);
    assert.equal(p.count("window", "focus"), 0);
    p.f.set({ acts: { page() {} } });
    assert.equal(p.st.sources.length, 0);
  }
  // start_is_idempotent
  {
    const p = page();
    p.f.start("lp"); p.f.start("lp");
    assert.equal(p.count("window", "focus"), 1);
    assert.equal(p.count("document", "keydown"), 1);
    assert.equal(p.st.beats.length, 1);
    assert.equal(p.posts.length, 1);
  }
  // onTurn_after_coming_back
  {
    const p = page();
    let turns = 0;
    p.f.set({ onTurn: () => { turns++; throw new Error("swallowed"); } });
    p.f.start("lp");
    p.fire("window", "focus");
    assert.equal(turns, 0, "no blur yet");
    p.fire("window", "blur"); p.fire("window", "focus");
    assert.equal(turns, 1);
    p.fire("window", "focus");
    assert.equal(turns, 1);
  }
  // act_runs_the_handler (set after start; newest wins)
  {
    const p = page();
    p.f.start("lp");
    assert.equal(p.st.sources.length, 0);
    let a = 0, b = 0;
    p.f.set({ acts: { page: () => a++ } });
    assert.equal(p.st.sources.length, 1);
    assert.equal(p.st.sources[0].url, "/api/lore/focus/events");
    p.f.set({ acts: { page: () => b++ } });
    assert.equal(p.st.sources.length, 1);
    p.st.sources[0].on.act({ data: JSON.stringify({ function: "page" }) });
    p.st.sources[0].on.act({ data: JSON.stringify({ function: "other" }) });
    p.st.sources[0].on.act({ data: "not json" });
    assert.deepEqual([a, b], [0, 1]);
    const q = page();   // set before start
    q.f.set({ acts: { page: () => {} } });
    assert.equal(q.st.sources.length, 0);
    q.f.start("lp");
    assert.equal(q.st.sources.length, 1);
  }
  // no_event_source_without_acts
  {
    const p = page();
    p.f.set({ acts: {} }); p.f.start("lp"); p.f.set({ doc: () => null });
    assert.equal(p.st.sources.length, 0);
  }
  // invoke_sends_doc_area_and_options
  {
    const p = page();
    p.f.set({
      doc: () => ({ doc: "paper-1", title: "Title", state: { page: 4 } }),
      area: () => ({ clear: { left: 0, top: 0, width: 700, height: 500 }, room: { left: 700, top: 0, width: 300, height: 500 } }),
    });
    p.st.nextRes = { ok: true, status: 200, json: async () => ({ ok: true, accepted: true }) };
    const r = await p.f.invoke({ function: "ask", prompt: "解釋這段" });
    assert.deepEqual({ ...r }, { ok: true, accepted: true });
    assert.deepEqual(JSON.parse(JSON.stringify(p.posts.at(-1))), {
      url: "/api/lore/invoke",
      doc: "paper-1",
      title: "Title",
      state: { page: 4 },
      launch: true,
      clear: { x: 0, y: 0, w: 700, h: 500 },
      room: { x: 700, y: 0, w: 300, h: 500 },
      function: "ask",
      prompt: "解釋這段",
    });
    // launch: false and 503 error response
    p.st.nextRes = { ok: false, status: 503, json: async () => ({ error: "L-Echo 沒有開" }) };
    const err = await p.f.invoke({ launch: false, quiet: true });
    assert.equal(p.posts.at(-1).launch, false);
    assert.deepEqual({ ...err }, { ok: false, status: 503, error: "L-Echo 沒有開" });
  }
  console.log("focus.test.js: ok");
})().catch((e) => { console.error(e); process.exit(1); });
