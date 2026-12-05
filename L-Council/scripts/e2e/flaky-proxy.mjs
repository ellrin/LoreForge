#!/usr/bin/env node
// An HTTP proxy that makes a network unstable but not dead, for `HTTPS_PROXY` / `HTTP_PROXY` of a
// server under test (the cloud calls, the web search, the paper downloads).
//
//   node flaky-proxy.mjs --port 18080 --delay-ms 200-3000 --drop 0.15 --stall 0.1 --stall-ms 5000-20000 --seed 7
//
//   --port P           where to listen (default 18080), on --host (default 127.0.0.1)
//   --delay-ms A-B     a random wait before each new connection is made (default 0)
//   --drop X           this share of new connections is closed right after it was made (default 0)
//   --stall X          this share of connections stops passing bytes once, when the first answer
//   --stall-ms A-B     bytes arrive, for a random time in this range, then goes on (default 5000-20000)
//   --stall-after-bytes N   the stall starts once N answer bytes have passed (default 0 = at the first
//                      answer byte; for a TLS tunnel that is the handshake, a few thousand bytes
//                      later (say 8192) is inside the response)
//   --seed N           the same seed and the same order of connections inject the same things
//   --no-local-bypass  also treat 127.0.0.1 / localhost as a target (to test the proxy offline)
//
// Handles CONNECT tunnels (https) and plain HTTP requests with an absolute URL. A connection to
// 127.0.0.1, localhost or ::1 is passed straight through unless --no-local-bypass is given.
// One line per connection on stdout; the totals when it is stopped (SIGINT, SIGTERM).

import http from "node:http";
import net from "node:net";
import { pathToFileURL } from "node:url";
import { parseArgs, sleep } from "./lib/util.mjs";

/** A small seeded generator (mulberry32). */
export function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** `"200-3000"` or `"500"` into `[min, max]`. */
export function range(text, fallback = [0, 0]) {
  if (text === undefined || text === true) return fallback;
  const m = /^(\d+(?:\.\d+)?)(?:-(\d+(?:\.\d+)?))?$/.exec(String(text).trim());
  if (!m) throw new Error(`not a number or a range: ${text}`);
  const a = Number(m[1]), b = m[2] === undefined ? a : Number(m[2]);
  return [Math.min(a, b), Math.max(a, b)];
}

const isLocal = (host) => ["127.0.0.1", "localhost", "::1", "[::1]"].includes(String(host).toLowerCase());

/**
 * Starts the proxy; resolves `{ port, close(), totals() }`. `log(line)` gets one line per
 * connection (default: stdout).
 */
export async function startProxy(opts = {}, log = (l) => console.log(l)) {
  const o = {
    host: "127.0.0.1", port: 0, delay: [0, 0], drop: 0, stall: 0, stallMs: [5000, 20000], stallAfter: 0, seed: Date.now() % 1e9, bypassLocal: true, ...opts,
  };
  const rand = rng(o.seed);
  const between = ([a, b]) => a + rand() * (b - a);
  const totals = { connections: 0, passthrough: 0, delayed: 0, delay_ms: 0, dropped: 0, stalled: 0, stall_ms: 0, errors: 0, bytes_up: 0, bytes_down: 0 };
  const open = new Set();
  let n = 0;

  /** What is injected into one new connection, decided up front so a seed repeats. */
  function plan(host) {
    const id = ++n;
    totals.connections++;
    if (o.bypassLocal && isLocal(host)) { totals.passthrough++; return { id, local: true }; }
    const delay = Math.round(between(o.delay));
    const drop = rand() < o.drop;
    const stall = !drop && rand() < o.stall;
    return { id, local: false, delay, drop, stall, stallMs: stall ? Math.round(between(o.stallMs)) : 0 };
  }
  const describe = (p) => (p.local ? "passed straight through (local)" : [p.delay ? `delay ${p.delay} ms` : "no delay", p.drop ? "DROP" : "", p.stall ? `stall ${p.stallMs} ms planned` : ""].filter(Boolean).join(", "));

  function account(p) {
    if (p.delay) { totals.delayed++; totals.delay_ms += p.delay; }
  }

  /** Copies bytes both ways; a planned stall pauses both directions once, when the first answer byte arrives. */
  function tunnel(client, upstream, p) {
    let stalled = false, paused = false, down = 0;
    const flow = (from, to, up) => {
      from.on("data", (d) => {
        totals[up ? "bytes_up" : "bytes_down"] += d.length;
        if (!up) down += d.length;
        if (!to.write(d)) { from.pause(); to.once("drain", () => { if (!paused) from.resume(); }); }
        if (!up && p.stall && !stalled && down >= o.stallAfter) {
          stalled = paused = true;
          totals.stalled++;
          totals.stall_ms += p.stallMs;
          log(`#${p.id} stall ${p.stallMs} ms started`);
          client.pause(); upstream.pause();
          setTimeout(() => { paused = false; log(`#${p.id} stall over`); client.resume(); upstream.resume(); }, p.stallMs);
        }
      });
      from.on("end", () => to.end());
      from.on("error", () => to.destroy());
    };
    flow(client, upstream, true);
    flow(upstream, client, false);
    client.on("close", () => upstream.destroy());
    upstream.on("close", () => client.destroy());
  }

  const server = http.createServer(async (req, res) => {
    // a plain HTTP request through the proxy has the whole URL
    let url;
    try { url = new URL(req.url); } catch { res.writeHead(400); res.end("flaky-proxy: this is a proxy, send a full URL"); return; }
    const p = plan(url.hostname);
    log(`#${p.id} ${req.method} ${url.host} ${describe(p)}`);
    if (!p.local) { account(p); await sleep(p.delay); }
    // `agent: false`: every request is a new connection (a kept-alive one has no moment of connecting to drop)
    const up = http.request({ host: url.hostname, port: url.port || 80, path: url.pathname + url.search, method: req.method, headers: req.headers, agent: false }, (pres) => {
      res.writeHead(pres.statusCode, pres.headers);
      let first = true, down = 0;
      pres.on("data", (d) => {
        totals.bytes_down += d.length;
        down += d.length;
        res.write(d);
        if (first && p.stall && down >= o.stallAfter) {
          first = false;
          totals.stalled++; totals.stall_ms += p.stallMs;
          log(`#${p.id} stall ${p.stallMs} ms started`);
          pres.pause();
          setTimeout(() => { log(`#${p.id} stall over`); pres.resume(); }, p.stallMs);
        }
      });
      pres.on("end", () => res.end());
    });
    up.on("socket", (s) => s.once("connect", () => { if (p.drop) { totals.dropped++; log(`#${p.id} dropped`); up.destroy(); req.socket.destroy(); } }));
    up.on("error", (e) => { totals.errors++; log(`#${p.id} error ${e.message}`); if (!res.headersSent) res.writeHead(502); res.end(); });
    req.on("data", (d) => { totals.bytes_up += d.length; });
    req.pipe(up);
  });

  server.on("connect", async (req, client, head) => {
    open.add(client);
    client.on("close", () => open.delete(client));
    client.on("error", () => {});
    const [host, port] = splitHostPort(req.url);
    const p = plan(host);
    log(`#${p.id} CONNECT ${host}:${port} ${describe(p)}`);
    if (!p.local) { account(p); await sleep(p.delay); }
    const upstream = net.connect(Number(port), host);
    upstream.on("error", (e) => { totals.errors++; log(`#${p.id} error ${e.message}`); if (client.writable) client.end("HTTP/1.1 502 Bad Gateway\r\n\r\n"); else client.destroy(); });
    upstream.on("connect", () => {
      client.write("HTTP/1.1 200 Connection Established\r\n\r\n");
      if (p.drop) { totals.dropped++; log(`#${p.id} dropped`); upstream.destroy(); client.destroy(); return; }
      if (head && head.length) upstream.write(head);
      tunnel(client, upstream, p);
    });
  });

  await new Promise((r) => server.listen(o.port, o.host, r));
  return {
    port: server.address().port,
    totals: () => ({ ...totals }),
    close: () => new Promise((r) => { for (const s of open) s.destroy(); server.closeAllConnections?.(); server.close(r); }),
  };
}

function splitHostPort(target) {
  const m = /^\[([^\]]+)\]:(\d+)$/.exec(target) || /^([^:]+):(\d+)$/.exec(target);
  return m ? [m[1], m[2]] : [target, "443"];
}

export function summary(t, seed) {
  return [
    `flaky-proxy totals (seed ${seed}):`,
    `  connections ${t.connections}, passed straight through (local) ${t.passthrough}`,
    `  delayed ${t.delayed} (${t.delayed ? Math.round(t.delay_ms / t.delayed) : 0} ms on average)`,
    `  dropped ${t.dropped}`,
    `  stalled ${t.stalled} (${t.stall_ms} ms in all)`,
    `  upstream errors ${t.errors}`,
    `  bytes up ${t.bytes_up}, down ${t.bytes_down}`,
  ].join("\n");
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = parseArgs(process.argv.slice(2), ["noLocalBypass", "help"]);
  if (args.help) {
    console.log("usage: node flaky-proxy.mjs --port 18080 [--delay-ms 200-3000] [--drop 0.15] [--stall 0.1 --stall-ms 5000-20000] [--seed N] [--no-local-bypass]");
    process.exit(0);
  }
  const seed = args.seed === undefined ? Date.now() % 1e9 : Number(args.seed);
  const proxy = await startProxy({
    host: args.host || "127.0.0.1", port: Number(args.port ?? 18080), delay: range(args.delayMs), drop: Number(args.drop ?? 0), stall: Number(args.stall ?? 0),
    stallMs: range(args.stallMs, [5000, 20000]), stallAfter: Number(args.stallAfterBytes ?? 0), seed, bypassLocal: !args.noLocalBypass,
  });
  console.log(`flaky-proxy on http://${args.host || "127.0.0.1"}:${proxy.port} (seed ${seed})`);
  const stop = async () => { console.log(summary(proxy.totals(), seed)); await proxy.close(); process.exit(0); };
  process.on("SIGINT", stop);
  process.on("SIGTERM", stop);
}
