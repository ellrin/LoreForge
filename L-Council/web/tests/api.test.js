// node --test tests/ (from L-Council/web): the calls to the server and the pushed event stream.
// A fake fetch and a fake EventSource; nothing real is reached. What the calls are given comes
// from the fixtures. The route table is read from the server's own `lib.rs`, so a route added
// there without a call here fails the first test.
"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const { api, events } = require("../api.js");
const LC = require("../state.js");

const fixture = (name) => JSON.parse(fs.readFileSync(path.join(__dirname, "fixtures", name), "utf8"));
const view = () => fixture("view.json");
const envelopes = () => fixture("events.json");
const M = view().meeting.id;

/** A fetch that records each request and answers with `reply(url, init)`. */
function fakeFetch(reply = () => ({ status: 200, body: {} })) {
  const calls = [];
  const fn = async (url, init = {}) => {
    calls.push({ url, method: init.method, headers: init.headers, body: init.body === undefined ? undefined : JSON.parse(init.body), raw: init.body });
    const { status = 200, body, statusText = "", notJson = false } = reply(url, init);
    return { ok: status >= 200 && status < 300, status, statusText, json: async () => { if (notJson) throw new SyntaxError("not json"); return body; } };
  };
  fn.calls = calls;
  return fn;
}

/** What the calls are given, all taken from the fixtures. */
function inputs() {
  const v = view();
  const experts = v.meeting.seats.filter((s) => s.role.kind === "expert");
  return {
    id: v.meeting.id,
    topic: v.meeting.topic,
    purpose: v.meeting.purpose,
    experts: experts.map((s) => ({ name: s.role.name, field: s.field })),
    seat: experts[0].id,
    text: v.log.find((u) => u.kind === "say").text,
    focus: v.log.find((u) => u.kind === "focus").about,
    question: v.parked[0].context,
    term: v.parked[0].term,
    pid: v.proposals[0].id,
    job: "job-" + v.meeting.id,
  };
}

// ── step 4: the calls ─────────────────────────────────────────

test("every route of the plan has its call", async () => {
  const x = inputs();
  // the routes the server registers: (method, path template)
  const lib = fs.readFileSync(path.join(__dirname, "..", "..", "crates", "server", "src", "lib.rs"), "utf8");
  const routes = [...lib.matchAll(/reg!\(r, l, (\w+), "([^"]+)"/g)].map((m) => ({ method: m[1].toUpperCase(), path: m[2] }));
  assert.ok(routes.length >= 20, "the route table was found");
  // the routes about a piece of research are mounted beside the table (its own, and lore-chron's list)
  const own = fs.readFileSync(path.join(__dirname, "..", "..", "crates", "server", "src", "routes", "research.rs"), "utf8");
  routes.push(...[...own.matchAll(/\.route\("([^"]+)", (get|post)\(/g)].map((m) => ({ method: m[2].toUpperCase(), path: m[1] })), { method: "GET", path: "/api/research" });
  const matcher = (r) => new RegExp("^" + r.path.replace(/\{[^}]+\}/g, "[^/]+").replace(/\./g, "\\.") + "$");

  const fetchFn = fakeFetch();
  const a = api(fetchFn, "");
  const given = {
    topics: [], suggest: [x.topic, x.purpose], roles: [], createMeeting: [{ scene: "revise", topic: x.topic, purpose: x.purpose, experts: x.experts }],
    pickFiles: [], pickFolder: [], scanFolder: ["/tmp/ellrin/repo"], addContents: [["/a/b.pdf"]], content: [x.id, "c0000000001"],
    meetings: [], view: [x.id], deleteMeeting: [x.id], say: [x.id, x.text], pick: [x.id, x.seat], interrupt: [x.id], paper: [x.id], look: [x.id, { file: x.focus.file, first: 0, last: 2, current: 1 }],
    search: [x.id, x.question], decideProposal: [x.id, x.pid, "agree"], parked: [x.id, x.term, "draft"],
    setSeatCloud: [x.id, x.seat, { model: "agy:gemini-2.5-pro", effort: "high" }],
    portraits: [], addPortrait: ["data:image/png;base64,iVBORw0KGgo="], removePortrait: ["a".repeat(64)],
    setSeatPicture: [x.id, x.seat, "data:image/png;base64,iVBORw0KGgo="],
    share: [x.id, { title: "Echo 整理", text: "重點", confirm: true }],
    references: [x.id],
    decisions: [x.id], research: [], toResearch: [x.id, "p_1", ["i1"]],
    aloud: [], setAloud: [false], job: [x.job], resumeJob: [x.job], echoChat: [{ messages: [{ role: "user", text: "hi" }] }],
  };
  assert.deepEqual(Object.keys(a).sort(), Object.keys(given).sort(), "one method per route, no others");
  // every call is a route of the table
  const seen = [];
  for (const [name, args] of Object.entries(given)) {
    fetchFn.calls.length = 0;
    await a[name](...args);
    assert.equal(fetchFn.calls.length, 1, name);
    const c = fetchFn.calls[0];
    const url = new URL(c.url, "http://x");
    assert.ok(routes.some((r) => r.method === c.method && matcher(r).test(url.pathname)), `${name}: ${c.method} ${url.pathname} is not a route of the server`);
    seen.push({ method: c.method, path: url.pathname });
  }
  // the stream is its own call
  const urls = [];
  events((u) => { urls.push(u); return new FakeSource(u); }, "", x.id, 0, () => {})();
  seen.push({ method: "GET", path: new URL(urls[0], "http://x").pathname });
  // every route of the table is reached, except the three the page uses as an address (two
  // <img src> and a download link), not as a call
  const asAddress = ["/api/portraits/{id}", "/api/roles/{id}/picture", "/api/meetings/{id}/seats/{seat}/picture", "/api/meetings/{id}/minutes.md", "/api/meetings/{id}/references.bib", "/api/meetings/{id}/figure"];
  for (const p of asAddress) assert.ok(routes.some((r) => r.path === p), `${p} is still a route`);
  for (const r of routes.filter((r) => !asAddress.includes(r.path))) {
    assert.ok(seen.some((s) => s.method === r.method && matcher(r).test(s.path)), `no call for ${r.method} ${r.path}`);
  }
});

test("the calls send what the routes take", async () => {
  const x = inputs();
  const fetchFn = fakeFetch((url) => ({ body: { url } }));
  const base = "http://127.0.0.1:4100";
  const a = api(fetchFn, base + "/");
  const last = () => fetchFn.calls.at(-1);
  const m = `${base}/api/meetings/${x.id}`;

  assert.deepEqual(await a.view(x.id), { url: m }, "the parsed JSON comes back; the trailing slash of the base is dropped");
  assert.equal(last().method, "GET");
  assert.equal(last().raw, undefined, "a GET has no body");
  assert.equal(last().headers, undefined);

  await a.say(x.id, x.text);
  assert.deepEqual(last().body, { text: x.text }, "no `to` unless one is given");
  assert.equal(last().url, `${m}/say`);
  assert.equal(last().headers["content-type"], "application/json");
  await a.say(x.id, x.text, x.seat);
  assert.deepEqual(last().body, { text: x.text, to: x.seat });

  await a.search(x.id, x.question);
  assert.equal(last().url, `${m}/search`);
  assert.deepEqual(last().body, { question: x.question });
  await a.decideProposal(x.id, x.pid, "undo");
  assert.equal(last().url, `${m}/proposals/${x.pid}`);
  assert.deepEqual(last().body, { action: "undo" });
  await a.pick(x.id, x.seat);
  assert.equal(last().url, `${m}/hands/${x.seat}`);
  assert.equal(last().method, "POST");
  await a.interrupt(x.id);
  assert.equal(last().url, `${m}/interrupt`);
  assert.equal(last().method, "POST");

  // a term goes into the path as one piece, whatever it holds
  for (const term of [x.term, x.term + "/ ?#"]) {
    await a.parked(x.id, term, "drop");
    const parts = new URL(last().url).pathname.split("/");
    assert.equal(parts.length, 6, term);
    assert.equal(decodeURIComponent(parts.pop()), term);
    assert.deepEqual(last().body, { action: "drop" });
  }

  await a.suggest(x.topic, x.purpose);
  assert.equal(last().url, `${base}/api/suggest`);
  assert.deepEqual(last().body, { topic: x.topic, purpose: x.purpose });
  const revise = { scene: "revise", topic: x.topic, purpose: x.purpose, experts: x.experts };
  await a.createMeeting(revise);
  assert.equal(last().url, `${base}/api/meetings`);
  assert.equal(last().method, "POST");
  assert.deepEqual(last().body, revise);
  // the cloud model of the seats every meeting has goes along when one was chosen
  const clouds = { scribe: { model: "haiku", effort: "low" } };
  await a.createMeeting({ ...revise, clouds });
  assert.deepEqual(last().body, { ...revise, clouds });
  await a.createMeeting({ ...revise, clouds: {}, contents: [] });
  assert.deepEqual(last().body, revise);
  // a meeting without a document: no topic is sent, the files go along
  const files = [{ id: "c0000000001", path: "/a/b.pdf", title: "b.pdf", kind: "pdf", pages: 3, chars: 900 }];
  await a.createMeeting({ scene: "idea", topic: null, purpose: x.purpose, contents: files, experts: x.experts });
  assert.deepEqual(last().body, { scene: "idea", purpose: x.purpose, contents: files, experts: x.experts });
  await a.suggest(null, x.purpose, files);
  assert.deepEqual(last().body, { purpose: x.purpose, contents: files });
  await a.addContents(["/a/b.pdf", "/c d/e.md"]);
  assert.equal(last().url, `${base}/api/contents`);
  assert.deepEqual(last().body, { paths: ["/a/b.pdf", "/c d/e.md"] });
  await a.pickFiles();
  assert.deepEqual([last().url, last().body], [`${base}/api/shell/dialog`, { kind: "files" }]);
  await a.content(x.id, "c0000000001");
  assert.deepEqual([last().url, last().method], [`${m}/contents/c0000000001`, "GET"]);
  for (const name of ["topics", "roles", "meetings", "aloud"]) {
    await a[name]();
    assert.equal(last().method, "GET", name);
  }

  await a.setAloud(false);
  assert.equal(last().method, "PUT");
  assert.equal(last().url, `${base}/api/aloud`);
  assert.deepEqual(last().body, { on: false });

  await a.job(x.job);
  assert.equal(last().url, `${base}/api/jobs/${x.job}`);
  await a.job(x.job, { wait: 25, after: 7 });
  assert.equal(last().url, `${base}/api/jobs/${x.job}?wait=25&after=7`);
  await a.job(x.job, { after: 0 });
  assert.equal(last().url, `${base}/api/jobs/${x.job}?after=0`, "after 0 is a value");

  assert.equal(await api(fakeFetch(() => ({ status: 204 })), "").interrupt(x.id), null, "204: nothing to parse");
});

test("a server error becomes an Error with its message", async () => {
  const x = inputs();
  const said = envelopes().find((e) => e.type === "error");   // lines the server words for the author
  const fail = (reply) => api(fakeFetch(() => reply), "");
  await assert.rejects(fail({ status: 409, body: { error: said.message } }).say(x.id, x.text), (err) => {
    assert.ok(err instanceof Error);
    assert.equal(err.message, said.message);
    assert.equal(err.status, 409);
    return true;
  });
  await assert.rejects(fail({ status: 400, body: { error: said.action } }).say(x.id, ""), { message: said.action, status: 400 });
  await assert.rejects(fail({ status: 503, body: { error: said.message } }).view(x.id), { message: said.message, status: 503 });
  // an answer without the server's own text still says what happened
  await assert.rejects(fail({ status: 502, notJson: true, statusText: "Bad Gateway" }).view(x.id), { message: "Bad Gateway", status: 502 });
  await assert.rejects(fail({ status: 500, body: {} }).view(x.id), (err) => err.status === 500 && err.message.includes("500"));
  // the server cannot be reached at all
  const down = api(async () => { throw new TypeError("Failed to fetch"); }, "");
  await assert.rejects(down.view(x.id), (err) => err.status === 0 && /L-Council/.test(err.message) && err.cause instanceof TypeError);
  // ok answers are never errors
  assert.deepEqual(await fail({ status: 202, body: {} }).say(x.id, x.text), {});
  // an aborted suggest request forwards its signal and rethrows AbortError without wrapping
  const ctrl = new AbortController();
  let seenSignal = null;
  const aborting = api(async (_url, init) => {
    seenSignal = init.signal;
    ctrl.abort();
    const e = new Error("aborted");
    e.name = "AbortError";
    throw e;
  }, "");
  await assert.rejects(aborting.suggest(null, x.purpose, [], { signal: ctrl.signal }), { name: "AbortError" });
  assert.equal(seenSignal, ctrl.signal);
});

// ── the stream ────────────────────────────────────────────────

/** An EventSource that does nothing by itself: the test fires its events. */
class FakeSource {
  constructor(url) { this.url = url; this.on = {}; this.closed = false; }
  addEventListener(type, fn) { (this.on[type] ??= []).push(fn); }
  close() { this.closed = true; }
  fire(type, init = {}) { (this.on[type] || []).forEach((fn) => fn({ type, ...init })); }
  /** The server sends an envelope as the event named after its type, `data` = the JSON. */
  send(env) { this.fire(env.type, { data: JSON.stringify(env) }); }
}

/** A stream with the fake source and a fake clock; `tick()` runs the one waiting retry. */
function stream(after = 0, opts = {}) {
  const sources = [], got = [], states = [], waits = [];
  const timers = new Map();
  let nextTimer = 1;
  const stop = events(
    (url) => { const s = new FakeSource(url); sources.push(s); return s; },
    "", M, after, (env) => got.push(env), (state, detail) => states.push(detail === undefined ? state : [state, detail]),
    { setTimeout: (f, ms) => { const t = nextTimer++; timers.set(t, f); waits.push(ms); return t; }, clearTimeout: (t) => timers.delete(t), ...opts },
  );
  const tick = () => { const [t, f] = [...timers][0]; timers.delete(t); f(); };
  return { sources, got, states, waits, timers, stop, tick, now: () => sources.at(-1) };
}
const after = (n) => `/api/meetings/${M}/events?after=${n}`;

test("a reconnect asks for what was missed", () => {
  const all = envelopes();
  const v = view();
  const s = stream(v.last_event);
  assert.equal(s.sources.length, 1);
  assert.equal(s.now().url, after(v.last_event));
  assert.deepEqual(s.states, ["connecting"]);
  s.now().fire("open");
  assert.deepEqual(s.states, ["connecting", "open"]);

  // every kind arrives under its own name
  for (const env of all.slice(0, 5)) s.now().send(env);
  assert.deepEqual(s.got, all.slice(0, 5));

  // the connection breaks (an `error` without data): closed, opened again from the last seq
  const broken = s.now();
  broken.fire("error");
  assert.equal(broken.closed, true);
  assert.equal(s.states.at(-1), "reconnecting");
  assert.equal(s.sources.length, 1, "not at once");
  assert.deepEqual(s.waits, [500]);
  s.tick();
  assert.equal(s.sources.length, 2);
  assert.equal(s.now().url, after(all[4].seq));
  // nothing more comes from the one that broke
  broken.send(all[5]);
  assert.equal(s.got.length, 5);

  // the rest, including the server's own `error` event (it has data: it is not a broken line)
  s.now().fire("open");
  for (const env of all.slice(5)) s.now().send(env);
  assert.deepEqual(s.got, all);
  assert.equal(s.sources.length, 2);
  assert.equal(s.states.at(-1), "open");

  // and again, from the new last seq; a repeated delivery counts the highest seq only
  s.now().send(all[2]);
  s.now().fire("error");
  s.tick();
  assert.equal(s.now().url, after(all.at(-1).seq));
  assert.deepEqual(s.waits, [500, 500], "a delivered event ended the run of failures");
});

test("the retry waits longer while it keeps failing, and stops when closed", () => {
  const from = view().last_event + 3;
  const s = stream(from);
  for (let i = 0; i < 7; i++) { s.now().fire("error"); s.tick(); }
  assert.deepEqual(s.waits, [500, 1000, 2000, 4000, 8000, 8000, 8000]);
  assert.ok(s.sources.every((x) => x.url === after(from)), "nothing delivered: still from where it began");
  s.now().fire("open");
  s.now().fire("error");
  assert.equal(s.waits.at(-1), 500, "an open connection ended the run");

  // closing: the source is closed, the waiting retry never runs, a late event is not delivered
  const open = s.sources.length;
  const dead = s.now();
  s.stop();
  assert.equal(dead.closed, true);
  assert.equal(s.timers.size, 0);
  assert.equal(s.states.at(-1), "closed");
  dead.send(envelopes()[0]);
  assert.equal(s.got.length, 0);
  s.stop();
  assert.equal(s.sources.length, open);
  assert.equal(s.states.filter((x) => x === "closed").length, 1, "closing twice says it once");

  // closed while a retry waits
  const t = stream(0);
  t.now().fire("error");
  assert.equal(t.timers.size, 1);
  t.stop();
  assert.equal(t.timers.size, 0);
  assert.equal(t.sources.length, 1);
});

test("a frame that cannot be read is reported, and the stream goes on", () => {
  const s = stream(0);
  const first = envelopes()[0];
  s.now().fire(first.type, { data: "not json" });
  s.now().fire(first.type, { data: JSON.stringify({ type: first.type }) });
  assert.equal(s.got.length, 0);
  assert.equal(s.states.filter((x) => Array.isArray(x) && x[0] === "bad").length, 2);
  s.now().fire("message", { data: JSON.stringify(first) });
  assert.deepEqual(s.got, [first], "an unnamed message is an envelope too");
  assert.equal(s.sources.length, 1);
});

test("the address follows the base and the meeting", () => {
  const urls = [];
  const go = (base, id, from) => events((u) => (urls.push(u), new FakeSource(u)), base, id, from, () => {})();
  go("http://127.0.0.1:4100/", M, 12);
  go("", "a b", undefined);
  assert.deepEqual(urls, [`http://127.0.0.1:4100${after(12)}`, "/api/meetings/a%20b/events?after=0"]);
});

test("the stream feeds the state from the view to the last event, break or not", () => {
  const v = view();
  const all = envelopes();
  const straight = all.reduce((st, env) => LC.apply(st, env), LC.initial(v));
  assert.equal(straight.lastSeq, all.at(-1).seq);

  const s = stream(v.last_event);
  all.slice(0, 6).forEach((env) => s.now().send(env));
  s.now().fire("error");
  s.tick();
  assert.equal(s.now().url, after(all[5].seq));
  all.slice(6).forEach((env) => s.now().send(env));
  const viaStream = s.got.reduce((st, env) => LC.apply(st, env), LC.initial(v));
  assert.deepEqual(viaStream, straight);
  assert.equal(viaStream.needsReload, false, "nothing was missed");
  assert.equal(viaStream.turn, null);
  assert.ok(viaStream.notice, "the error event reached the notice");
});

// ── both files are plain scripts too ──────────────────────────

test("api.js and state.js add to one window.LC when loaded as plain scripts", () => {
  const window = {};
  const ctx = vm.createContext({ window, setTimeout, clearTimeout });
  for (const f of ["state.js", "api.js"]) vm.runInContext(fs.readFileSync(path.join(__dirname, "..", f), "utf8"), ctx);
  for (const f of ["initial", "apply", "seats", "speech", "screens", "counts", "reveal", "api", "events"]) assert.equal(typeof window.LC[f], "function", f);
  assert.equal(typeof window.LC.api(fakeFetch(), "").view, "function");
});
