// node L-Echo/web/tests/voice.test.js — the microphone is never left open (voice.js).
// Press and hold: listening that starts when the button is already up (the release came before the
// microphone had opened), listening the server reports when the page loads, and listening left
// after an error are all stopped; a press while it still listens only turns it off.
// A fake page, fetch and EventSource; nothing real is heard.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const src = fs.readFileSync(path.join(__dirname, "..", "voice.js"), "utf8");
const tick = () => new Promise((r) => setTimeout(r, 5));

function page({ talk = "hold", listening = false } = {}) {
  const posts = [];
  const el = () => {
    const on = {};
    const e = {
      hidden: false, value: "", style: {}, dataset: {}, classList: { add() {}, remove() {}, toggle() {} },
      addEventListener: (t, f) => (on[t] ??= []).push(f), setAttribute() {}, getAttribute: () => null, after() {}, append() {}, focus() {},
      setPointerCapture() {}, dispatchEvent() {}, querySelector: () => null, querySelectorAll: () => [],
      fire: (t, ev = {}) => (on[t] ?? []).forEach((f) => f({ button: 0, preventDefault() {}, ...ev })),
    };
    return e;
  };
  const els = {};
  const document = { getElementById: (id) => (els[id] ??= el()), createElement: () => el(), addEventListener() {}, readyState: "complete", querySelector: () => null, querySelectorAll: () => [] };
  const fetch = async (url, o = {}) => {
    if (o.method === "POST") posts.push(url);
    const body = url === "/api/voice" ? { available: true } : url === "/api/settings" ? { talk } : {};
    return { ok: true, status: o.method === "POST" ? 204 : 200, json: async () => body };
  };
  let es;
  class EventSource { constructor() { this.on = {}; es = this; } addEventListener(n, f) { this.on[n] = f; } }
  const window = { LoreEcho: { setState() {}, state: () => "idle", busy: () => false, send() {}, character: () => null } };
  const ctx = vm.createContext({ window, document, fetch, EventSource, console, setTimeout, clearTimeout, setInterval, clearInterval, Date, JSON, Promise, Event: class {}, Audio: class {}, requestAnimationFrame: (f) => setTimeout(f, 0), matchMedia: () => ({ matches: false }) });
  vm.runInContext(src, ctx);
  const ev = (name, data = {}) => es.on[name]({ data: JSON.stringify(data) });
  const stops = () => posts.filter((u) => u === "/api/voice/listen/stop").length;
  const starts = () => posts.filter((u) => u === "/api/voice/listen").length;
  return { mic: document.getElementById("mic"), ev, stops, starts, ready: async () => { await tick(); await tick(); if (listening) ev("hello", { listening: true }); await tick(); } };
}

(async () => {
  // 1. released before the microphone opened: when it does open, it is closed again
  let p = page(); await p.ready();
  p.mic.fire("pointerdown"); await tick();
  p.mic.fire("pointerup"); await tick();
  assert.equal(p.starts(), 1); const after = p.stops();
  p.ev("listen_started"); await tick();
  assert.equal(p.stops(), after + 1, "listening that started with the button up is stopped");

  // 2. held: listening is left alone until the release
  p = page(); await p.ready();
  p.mic.fire("pointerdown"); await tick();
  p.ev("listen_started"); await tick();
  assert.equal(p.stops(), 0, "held: not stopped");
  p.mic.fire("pointerup"); await tick();
  assert.equal(p.stops(), 1, "released: stopped once");

  // 3. the server was already listening when the page loaded
  p = page({ listening: true }); await p.ready();
  assert.equal(p.stops(), 1, "listening nobody holds is stopped at load");

  // 4. an error ends the hold while the microphone is open
  p = page(); await p.ready();
  p.mic.fire("pointerdown"); await tick();
  p.ev("listen_started"); await tick();
  p.ev("error", { kind: "failed", message: "x" }); await tick();
  assert.equal(p.stops(), 1, "an error during a hold stops the microphone");

  // 5. still listening with the button up: a press turns it off and does not start again
  p = page(); await p.ready();
  p.mic.fire("pointerdown"); await tick(); p.ev("listen_started"); await tick();
  p.mic.fire("pointerup"); await tick();                       // stop sent, the server has not ended yet
  const n = p.stops();
  p.mic.fire("pointerdown"); await tick();
  assert.equal(p.starts(), 1, "no second start while it still listens");
  assert.equal(p.stops(), n + 1, "the press stops it");

  // 6. 常駐: listening is wanted while it is on
  p = page({ talk: "continuous" }); await p.ready();
  p.mic.fire("click"); await tick(); p.ev("listen_started"); await tick();
  assert.equal(p.stops(), 0, "常駐 on: left open");
  p.mic.fire("click"); await tick();
  assert.equal(p.stops(), 1, "常駐 off: stopped");
  console.log("voice.test.js: ok");
})().catch((e) => { console.error(e); process.exit(1); });
