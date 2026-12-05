// The flaky proxy, tested offline: a plain-HTTP server on 127.0.0.1 behind the proxy with the
// local bypass switched off (a real run reaches names that are not local). `node --test test/`

import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import net from "node:net";
import { startProxy, range, rng } from "../flaky-proxy.mjs";

async function target() {
  const server = http.createServer((req, res) => {
    res.writeHead(200, { "content-type": "text/plain" });
    res.write("part1;");
    setTimeout(() => res.end("part2"), 50);
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { port: server.address().port, close: () => new Promise((r) => { server.closeAllConnections?.(); server.close(r); }) };
}

/** A GET through the proxy; resolves { ms, first, body } or rejects on a closed connection. */
function viaProxy(proxyPort, targetPort) {
  return new Promise((resolve, reject) => {
    const t0 = performance.now();
    const req = http.request({ host: "127.0.0.1", port: proxyPort, path: `http://127.0.0.1:${targetPort}/x`, headers: { host: `127.0.0.1:${targetPort}` }, agent: false }, (res) => {
      let body = "", first = null;
      res.on("data", (d) => { first ??= performance.now() - t0; body += d; });
      res.on("end", () => resolve({ ms: performance.now() - t0, first, body }));
      res.on("error", reject);
    });
    req.on("error", reject);
    req.end();
  });
}

const quiet = () => {};

test("a range is read as a range, and the generator repeats with its seed", () => {
  assert.deepEqual(range("200-3000"), [200, 3000]);
  assert.deepEqual(range("500"), [500, 500]);
  assert.deepEqual(range(undefined, [1, 2]), [1, 2]);
  const a = rng(7), b = rng(7);
  assert.deepEqual([a(), a(), a()], [b(), b(), b()]);
});

test("delay: a connection waits before it is made", async () => {
  const t = await target();
  const p = await startProxy({ delay: [300, 300], bypassLocal: false, seed: 1 }, quiet);
  try {
    const r = await viaProxy(p.port, t.port);
    assert.equal(r.body, "part1;part2");
    assert.ok(r.ms >= 290, `took ${r.ms} ms`);
    assert.equal(p.totals().delayed, 1);
  } finally { await p.close(); await t.close(); }
});

test("drop: the connection is closed right after it was made", async () => {
  const t = await target();
  const p = await startProxy({ drop: 1, bypassLocal: false, seed: 1 }, quiet);
  try {
    await assert.rejects(viaProxy(p.port, t.port));
    assert.equal(p.totals().dropped, 1);
    // a CONNECT tunnel gets its 200 and is then closed
    const got = await new Promise((resolve) => {
      const s = net.connect(p.port, "127.0.0.1", () => s.write(`CONNECT 127.0.0.1:${t.port} HTTP/1.1\r\nHost: x\r\n\r\n`));
      let data = "";
      s.on("data", (d) => { data += d; });
      s.on("close", () => resolve(data));
    });
    assert.match(got, /^HTTP\/1\.1 200/);
    assert.equal(p.totals().dropped, 2);
  } finally { await p.close(); await t.close(); }
});

test("stall: the answer starts, stops for a while, then goes on (plain HTTP and a tunnel)", async () => {
  const t = await target();
  const p = await startProxy({ stall: 1, stallMs: [700, 700], bypassLocal: false, seed: 1 }, quiet);
  try {
    const r = await viaProxy(p.port, t.port);
    assert.equal(r.body, "part1;part2");
    assert.ok(r.first < 500, `first bytes after ${r.first} ms`);
    assert.ok(r.ms >= 650, `whole answer after ${r.ms} ms`);
    // through a CONNECT tunnel: the same GET written by hand
    const t0 = performance.now();
    const body = await new Promise((resolve) => {
      const s = net.connect(p.port, "127.0.0.1", () => s.write(`CONNECT 127.0.0.1:${t.port} HTTP/1.1\r\nHost: x\r\n\r\n`));
      let data = "", sent = false;
      s.on("data", (d) => {
        data += d;
        if (!sent && data.includes("\r\n\r\n")) { sent = true; data = ""; s.write("GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n"); }
      });
      s.on("close", () => resolve(data));
    });
    assert.match(body, /part1;/);
    assert.match(body, /part2/);
    assert.ok(performance.now() - t0 >= 650, "the tunnel stopped for a while");
    assert.equal(p.totals().stalled, 2);
  } finally { await p.close(); await t.close(); }
});

test("stall-after-bytes: the stall starts inside the answer, and not at all when the answer is shorter", async () => {
  const t = await target();
  const inside = await startProxy({ stall: 1, stallMs: [600, 600], stallAfter: 7, bypassLocal: false, seed: 1 }, quiet);
  const never = await startProxy({ stall: 1, stallMs: [600, 600], stallAfter: 1000, bypassLocal: false, seed: 1 }, quiet);
  try {
    const a = await viaProxy(inside.port, t.port);
    assert.equal(a.body, "part1;part2");
    assert.ok(a.first < 300 && a.ms >= 550, `first ${a.first} ms, whole ${a.ms} ms`);
    const b = await viaProxy(never.port, t.port);
    assert.ok(b.ms < 400, `took ${b.ms} ms`);
    assert.equal(never.totals().stalled, 0);
  } finally { await inside.close(); await never.close(); await t.close(); }
});

test("a local target passes straight through unless the bypass is off", async () => {
  const t = await target();
  const p = await startProxy({ delay: [800, 800], drop: 1, stall: 1, seed: 1 }, quiet);
  try {
    const r = await viaProxy(p.port, t.port);
    assert.equal(r.body, "part1;part2");
    assert.ok(r.ms < 400, `took ${r.ms} ms`);
    assert.deepEqual([p.totals().passthrough, p.totals().delayed, p.totals().dropped, p.totals().stalled], [1, 0, 0, 0]);
  } finally { await p.close(); await t.close(); }
});

test("the same seed injects the same things in the same order", async () => {
  const lines = [];
  for (let run = 0; run < 2; run++) {
    const t = await target();
    const out = [];
    const p = await startProxy({ delay: [0, 50], drop: 0.5, stall: 0, bypassLocal: false, seed: 42 }, (l) => out.push(l.replace(/127\.0\.0\.1:\d+/, "T")));
    try {
      for (let i = 0; i < 6; i++) await viaProxy(p.port, t.port).catch(() => {});
    } finally { await p.close(); await t.close(); }
    lines.push(out.filter((l) => /^#\d+ (GET|CONNECT)/.test(l)));
    // every drop that was planned really happened (no kept-alive socket slips past it)
    assert.equal(out.filter((l) => / dropped$/.test(l)).length, out.filter((l) => l.includes("DROP")).length);
  }
  assert.deepEqual(lines[0], lines[1]);
  assert.ok(lines[0].some((l) => l.includes("DROP")) && lines[0].some((l) => !l.includes("DROP")));
});
