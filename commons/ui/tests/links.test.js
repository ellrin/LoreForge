// node commons/ui/tests/links.test.js — verifies LoreLinks.FORMS covers all 11 Rust apps
// (including le, ls, ct) and LoreShell.focus.invoke delegates cleanly to LoreFocus.invoke.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const shellSrc = fs.readFileSync(path.join(__dirname, "..", "shell.js"), "utf8");

function loadShell() {
  const fetchCalls = [];
  const doc = {
    readyState: "complete",
    head: { appendChild() {} },
    body: {},
    addEventListener() {},
    querySelector() { return null; },
    querySelectorAll() { return []; },
    dispatchEvent() {},
    createElement(tag) { return { tagName: tag.toUpperCase(), dataset: {}, style: {}, setAttribute() {}, append() {} }; },
  };
  const win = {
    addEventListener() {},
    open() {},
  };
  const fetch = async (url, opts) => {
    fetchCalls.push({ url, opts });
    if (url === "/api/links/ports") return { ok: true, json: async () => ({ le: 7899, ls: 7900, ct: 7930 }) };
    if (url === "/api/links/open") return { ok: true, status: 204 };
    return { ok: true, json: async () => ({}) };
  };
  const ctx = vm.createContext({
    window: win,
    document: doc,
    fetch,
    console,
    JSON,
    Promise,
    Object,
    Date,
    Number,
    Set,
    Map,
    Error,
    CustomEvent: class { constructor(t, o) { this.type = t; this.detail = o?.detail; } },
    Element: class {},
    encodeURIComponent,
    setTimeout,
    clearTimeout,
    performance: { now: () => 0 },
  });
  vm.runInContext(shellSrc, ctx);
  return { window: win, LoreLinks: win.LoreLinks, LoreShell: win.LoreShell, fetchCalls };
}

(async () => {
  const { window, LoreLinks, LoreShell, fetchCalls } = loadShell();
  await LoreLinks.ready;

  // All 11 Rust apps must resolve via LoreLinks.url without throwing
  for (const app of ["pc", "sc", "lr", "kb", "ch", "lc", "crs", "lb", "le", "ls", "ct"]) {
    const u = LoreLinks.url(app);
    assert.equal(u.scheme, `lore-${app}://`, `${app} scheme`);
  }

  // Specific le / ls / ct forms
  assert.deepEqual({ ...LoreLinks.url("le") }, { scheme: "lore-le://", http: "http://127.0.0.1:7899/" });
  assert.deepEqual({ ...LoreLinks.url("ls") }, { scheme: "lore-ls://", http: "http://127.0.0.1:7900/" });
  assert.deepEqual({ ...LoreLinks.url("ls", { path: "/tmp/a b.pdf" }) }, {
    scheme: "lore-ls://open?path=%2Ftmp%2Fa%20b.pdf",
    http: "http://127.0.0.1:7900/?path=%2Ftmp%2Fa%20b.pdf",
  });
  assert.deepEqual({ ...LoreLinks.url("ls", { q: "報告" }) }, {
    scheme: "lore-ls://search?q=%E5%A0%B1%E5%91%8A",
    http: "http://127.0.0.1:7900/?q=%E5%A0%B1%E5%91%8A",
  });
  assert.deepEqual({ ...LoreLinks.url("ct") }, { scheme: "lore-ct://", http: "http://127.0.0.1:7930/" });

  // open(app, {}, { background: true }) posts lore-<app>:// with background: true
  await LoreLinks.open("le", {}, { background: true });
  await LoreLinks.open("ls", {}, { background: true });
  await LoreLinks.open("ct", {}, { background: true });
  const opens = fetchCalls.filter((c) => c.url === "/api/links/open").map((c) => JSON.parse(c.opts.body));
  assert.deepEqual(opens, [
    { url: "lore-le://", background: true },
    { url: "lore-ls://", background: true },
    { url: "lore-ct://", background: true },
  ]);

  // ensure resolves live ports for le / ls / ct
  assert.equal(await LoreLinks.ensure("le"), 7899);
  assert.equal(await LoreLinks.ensure("ls"), 7900);
  assert.equal(await LoreLinks.ensure("ct"), 7930);

  // unknown app still throws
  assert.throws(() => LoreLinks.url("unknown"), /unknown app/);

  // LoreShell.focus.invoke delegates to LoreFocus.invoke
  let invokedWith = null;
  window.LoreFocus = {
    set() {},
    now() {},
    async invoke(o) { invokedWith = o; return { ok: true, forwarded: true }; },
  };
  const res = await LoreShell.focus.invoke({ function: "ask", prompt: "hi" });
  assert.deepEqual(invokedWith, { function: "ask", prompt: "hi" });
  assert.deepEqual(res, { ok: true, forwarded: true });

  console.log("links.test.js: ok");
})().catch((e) => { console.error(e); process.exit(1); });
