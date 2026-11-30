// Word 模式: load page modules into a vm with fakes, the way commons/ui/tests do.
//   const { load, fakeFetch, sleep } = require("./harness.js");
//   const ctx = load(["fake-engine.js", "selection.js"], { fetch: fakeFetch(routes), LoreSelection: … });
//   ctx.window.PCDocxSelection …   (every module puts itself on window, as commons/ui does)
// fakeFetch(routes): routes = { "GET /api/docs/a": (req) => ({ status: 200, json: {...} } | { status, body: Uint8Array, headers }) };
// every call is recorded in fetch.calls as {method, url, headers, body}.
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function fakeFetch(routes = {}) {
  const calls = [];
  const f = async (url, o = {}) => {
    const method = (o.method ?? "GET").toUpperCase();
    const headers = Object.fromEntries(Object.entries(o.headers ?? {}).map(([k, v]) => [k.toLowerCase(), v]));
    calls.push({ method, url, headers, body: o.body });
    const key = Object.keys(routes).find((k) => {
      const [m, p] = k.split(" ");
      if (m !== method) return false;
      const re = new RegExp("^" + p.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/\\\{[^}]+\\\}/g, "[^/?]+") + "(\\?.*)?$");
      return re.test(url);
    });
    if (!key) return { ok: false, status: 404, headers: { get: () => null }, json: async () => ({ error: "no route " + method + " " + url }), text: async () => "no route", arrayBuffer: async () => new ArrayBuffer(0) };
    const r = (await routes[key]({ method, url, headers, body: o.body })) ?? {};
    const status = r.status ?? 200;
    const hdr = Object.fromEntries(Object.entries(r.headers ?? {}).map(([k, v]) => [k.toLowerCase(), v]));
    const raw = r.body ?? new TextEncoder().encode(JSON.stringify(r.json ?? {}));
    return {
      ok: status >= 200 && status < 300, status,
      headers: { get: (k) => hdr[k.toLowerCase()] ?? null },
      json: async () => r.json ?? JSON.parse(new TextDecoder().decode(raw)),
      text: async () => (r.json ? JSON.stringify(r.json) : new TextDecoder().decode(raw)),
      arrayBuffer: async () => raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.byteLength),
    };
  };
  f.calls = calls;
  return f;
}

/** A small localStorage double. */
function fakeStorage() {
  const m = new Map();
  return { getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => m.set(k, String(v)), removeItem: (k) => m.delete(k) };
}

/** Load ui/docx/<files> (relative to ui/docx/) into one context; `extra` becomes globals and window properties. */
function load(files, extra = {}) {
  const window = { addEventListener: () => {}, removeEventListener: () => {}, ...extra };
  const ctx = vm.createContext({ window, globalThis: undefined, console, setTimeout, clearTimeout, setInterval, clearInterval, Date, JSON, Math, Promise, Map, Set, Error, TextEncoder, TextDecoder, Uint8Array, ArrayBuffer, encodeURIComponent, decodeURIComponent, URL, URLSearchParams, structuredClone, btoa, atob, localStorage: extra.localStorage ?? fakeStorage(), ...extra });
  ctx.globalThis = ctx;
  for (const f of files) vm.runInContext(fs.readFileSync(path.join(__dirname, "..", f), "utf8"), ctx, { filename: f });
  return ctx;   // modules put themselves on window: ctx.window.PCDocx…
}

module.exports = { load, fakeFetch, fakeStorage, sleep };
