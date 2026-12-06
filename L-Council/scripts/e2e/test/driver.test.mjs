// The driver's own tests: `node --test test/`. Offline: a small mock server on 127.0.0.1 (see
// mock-server.mjs) and synthetic text; no real model, no network beyond loopback.

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync, readFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { startMock } from "./mock-server.mjs";
import { Driver } from "../lib/driver.mjs";
import { loadScenario, plan } from "../lib/scenario.mjs";
import { SseParser } from "../lib/stream.mjs";
import { analyze, extractSpeeches } from "../lib/analyze.mjs";
import { countSentences, firstJson, median } from "../lib/util.mjs";
import { parseCut, parseMove } from "../lib/author.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const FAKE = join(here, "..", "fake-author.mjs");

/** A scenario file in a temp folder (with one tiny file to add); resolves its path. */
function scenarioFile(extra = {}) {
  const dir = mkdtempSync(join(tmpdir(), "lc-e2e-"));
  writeFileSync(join(dir, "note.md"), "# 筆記\n\n合成的測試內容。".repeat(10));
  writeFileSync(join(dir, "persona.md"), "# 作者\n\n## 我是誰\n合成的作者。\n");
  const sc = {
    name: "test",
    meeting: { topic: null, purpose: "測試用的議題", files: ["note.md"], experts: [{ name: "影像", field: "影像處理" }, { name: "計畫", field: "研究計畫撰寫" }] },
    prep: { wait: true, timeout_s: 20 },
    limits: { turn_timeout_s: 20, settle_quiet_s: 0.4, settle_max_s: 10 },
    ...extra,
  };
  const file = join(dir, "s.json");
  writeFileSync(file, JSON.stringify(sc));
  return { file, dir };
}

async function drive(mock, extra, args = {}) {
  const { file, dir } = scenarioFile(extra);
  const out = join(dir, "out");
  const driver = new Driver({ scenario: loadScenario(file), args: { base: mock.url, author: "script", authorCmd: `node ${FAKE}`, checkChars: 40, ...args }, out });
  const code = await driver.run();
  return { driver, code, out, m: driver.metrics };
}

// ── small parts ─────────────────────────────────────────────

test("firstJson takes the first object that parses, braces in strings included", () => {
  assert.deepEqual(firstJson('好的：\n```json\n{"move":"say","text":"a } b"}\n```'), { move: "say", text: "a } b" });
  assert.deepEqual(firstJson('{broken} then {"cut":false}'), { cut: false });
  assert.equal(firstJson("no json here"), null);
});

test("sentences are split on 。！？!? and newlines", () => {
  assert.equal(countSentences("一。二！三？\n四"), 4);
  assert.equal(countSentences("沒有句號"), 1);
  assert.equal(median([3, 1, 2, 10]), 2.5);
});

test("the SSE parser joins frames split across chunks and keeps comments apart", () => {
  const p = new SseParser();
  assert.deepEqual(p.push("id: 1\nevent: turn\ndata: {\"seq\":1,"), []);
  const frames = p.push("\"type\":\"turn\"}\n\n: keep-alive\n\nid: 2\r\nevent: hand\r\ndata: {}\r\n\r\n");
  assert.equal(frames.length, 3);
  assert.deepEqual([frames[0].id, frames[0].event, frames[0].data], ["1", "turn", '{"seq":1,"type":"turn"}']);
  assert.equal(frames[1].comment, true);
  assert.deepEqual([frames[2].id, frames[2].event], ["2", "hand"]);
});

test("the author model's answers are checked", () => {
  const ctx = { seatIds: ["expert-1", "expert-2"], searchesLeft: 0 };
  assert.equal(parseMove({ move: "say", text: "好" }, ctx).move, "say");
  assert.match(parseMove({ move: "say", text: "" }, ctx).error, /text/);
  assert.match(parseMove({ move: "pick", seat: "nobody" }, ctx).error, /不是座位/);
  assert.match(parseMove({ move: "search", text: "q" }, ctx).error, /用完/);
  assert.equal(parseMove({ move: "say", text: "好", to: "x" }, ctx).to, null);
  assert.equal(parseMove({ move: "end" }, ctx).move, "end");
  assert.deepEqual(parseCut({ cut: true, say: "停", reason: "too_long" }), { cut: true, say: "停", reason: "too_long" });
  assert.equal(parseCut({ cut: "maybe" }).cut, false);
});

test("queries.jsonl: the last line of an id counts", async () => {
  const { readQueries } = await import("../lib/driver.mjs");
  const dir = mkdtempSync(join(tmpdir(), "lc-e2e-q-"));
  const file = join(dir, "queries.jsonl");
  writeFileSync(file, [{ id: "q1", seat: "expert-1", question: "甲", state: "running" }, { id: "q1", seat: "expert-1", question: "甲", state: "done", answer: "答", sources: [{ url: "u" }] }, { id: "q2", seat: "author", question: "乙", state: "failed" }].map((q) => JSON.stringify(q)).join("\n") + "\n");
  const qs = readQueries(file);
  assert.deepEqual(qs.map((q) => [q.id, q.state]), [["q1", "done"], ["q2", "failed"]]);
  assert.equal(readQueries(join(dir, "missing.jsonl"), () => {}), null);
});

// ── the numbers, from events made by hand ─────────────────────

const ev = (t, env) => ({ t, env });
const seatList = [
  { id: "search", role: { kind: "search", name: "搜尋", speaks_first: false } },
  { id: "expert-1", role: { kind: "expert", name: "影像", speaks_first: true } },
  { id: "expert-2", role: { kind: "expert", name: "計畫", speaks_first: true } },
];

test("speeches: a complete one, one cut by an interrupt, and the first word / ghost times", () => {
  const events = [
    ev(100, { seq: 1, type: "said", utterance: { seat: "author", kind: "say", text: "問" } }),
    ev(900, { seq: 2, type: "turn", seat: "expert-1" }),
    ev(900, { seq: 3, type: "hand", hands: [] }),
    ev(1500, { seq: 4, type: "delta", seat: "expert-1", text: "一。二。" }),
    ev(2500, { seq: 5, type: "delta", seat: "expert-1", text: "三。" }),
    ev(2600, { seq: 6, type: "said", utterance: { seat: "expert-1", kind: "say", text: "一。二。三。" } }),
    ev(2600, { seq: 7, type: "turn", seat: null }),
    ev(5600, { seq: 8, type: "status", status: { seat: "expert-1", link: "ok", updated: "2026-01-01T00:00:05Z", asking: false } }),
    ev(6000, { seq: 9, type: "turn", seat: "expert-2" }),
    ev(6100, { seq: 10, type: "delta", seat: "expert-2", text: "半句" }),
    ev(6400, { seq: 11, type: "turn", seat: null }),
  ];
  const sp = extractSpeeches(events);
  assert.deepEqual(sp.map((s) => [s.seat, s.how, s.chars, s.sentences]), [["expert-1", "said", 6, 3], ["expert-2", "cut", 2, 1]]);
  const m = analyze({
    events, seats: seatList, runMs: 7000, initialStatuses: [{ seat: "expert-1", link: "ok", updated: "2026-01-01T00:00:00Z", asking: false }],
    actions: [
      { type: "say", who: "script", text: "問", t_post: 90, t_resp: 99, t_settled: 2600, outcome: "round" },
      { type: "interrupt", who: "persona", reason: "too_long", seat: "expert-2", t_post: 6200, t_resp: 6210, t_settled: 6400, outcome: "ok" },
    ],
  });
  assert.equal(m.turns[0].ttfw_ms, 1410);
  assert.equal(m.turns[0].first_said_ms, 2510);
  assert.deepEqual(m.turns[0].passed.map((p) => p.name), ["計畫"]);
  assert.equal(m.seats.find((s) => s.seat === "expert-1").ghost[0].updated_change_ms, 3000);
  assert.equal(m.totals.speeches, 1);
  assert.equal(m.totals.speeches_cut, 1);
  assert.equal(m.interrupts[0].stopped_ms, 200);
  assert.equal(m.totals.speeches_outside_sentence_range, 0);
});

// ── plans without a server ────────────────────────────────────

test("a meeting without a document sends no topic, and its files first as paths", () => {
  const { file } = scenarioFile({ steps: [{ say: "好" }] });
  const sc = loadScenario(file);
  const lines = plan(sc, "http://127.0.0.1:1");
  assert.match(lines[0], /^POST http:\/\/127\.0\.0\.1:1\/api\/contents \{"paths":\["\/.*note\.md"\]\}$/);
  const create = lines.find((l) => l.includes("/api/meetings ") && l.startsWith("POST"));
  const body = JSON.parse(create.slice(create.indexOf("{")));
  assert.equal("topic" in body, false);
  assert.equal(body.scene, "talk");
  assert.equal(body.experts.length, 2);
  assert.ok(Array.isArray(body.contents));
});

// ── whole runs against the mock ─────────────────────────────────

test("a script run: no-document create, picks, a direct turn, a search, and the outputs", async () => {
  const mock = await startMock({ cps: 2000, speechChars: 80 });
  try {
    const r = await drive(mock, { steps: [{ say: "第一句" }, { pick: "hands" }, { say: "對影像說", to: "expert-1" }, { search: "查一個事實" }, { say: "用答案" }] });
    assert.equal(r.code, 0, r.driver.stopped);
    assert.equal("topic" in mock.seen.create, false);
    assert.equal(mock.seen.create.contents.length, 1);
    assert.match(mock.seen.contents.paths[0], /note\.md$/);
    assert.equal(r.m.totals.author_turns, 3);
    assert.equal(r.m.picks.length, 1);
    assert.equal(r.m.searches[0].outcome, "answered");
    assert.equal(r.m.searches[0].sources.length, 1);
    assert.equal(r.m.totals.speeches, 4, "first speaker, the picked hand, the direct turn, the last turn");
    assert.ok(r.m.totals.ttfw_median_ms > 0);
    assert.equal(r.m.job.state, "done");
    for (const f of ["metrics.json", "report.md", "transcript.md", "events.jsonl", "minutes.md", "view.json", "job.json", "requests.jsonl"]) assert.ok(existsSync(join(r.out, f)), f);
    const seqs = readFileSync(join(r.out, "events.jsonl"), "utf8").trim().split("\n").map((l) => JSON.parse(l)).filter((l) => l.env).map((l) => l.env.seq);
    assert.deepEqual(seqs, seqs.map((_, i) => i + 1), "every envelope once, in order");
    assert.match(readFileSync(join(r.out, "transcript.md"), "utf8"), /來源：範例頁 https:\/\/example\.org\/a/);
  } finally { await mock.close(); }
});

test("--meeting continues a meeting that exists: no create, no contents, no 會前閱讀", async () => {
  const mock = await startMock({ cps: 2000, speechChars: 80 });
  try {
    const first = await drive(mock, { steps: [{ say: "第一句" }] });
    assert.equal(first.code, 0, first.driver.stopped);
    const id = first.m.meta.meeting;
    const creates = mock.seen.requests.filter((x) => x.startsWith("POST /api/meetings") && !x.includes("/", 20)).length;
    const before = mock.seen.requests.length;
    const second = await drive(mock, { steps: [{ say: "接著說" }, { pick: "hands" }] }, { meeting: id });
    assert.equal(second.code, 0, second.driver.stopped);
    assert.equal(second.m.meta.meeting, id);
    const after = mock.seen.requests.slice(before);
    assert.ok(!after.some((x) => x === "POST /api/meetings" || x.startsWith("POST /api/contents") || x.includes("/api/jobs/")), after.join("\n"));
    assert.equal(mock.seen.requests.filter((x) => x === "POST /api/meetings").length, creates || 1);
    assert.ok(after.some((x) => x === `POST /api/meetings/${id}/say`));
    assert.ok(second.m.totals.speeches >= 2, "the new speeches only");
    // the dry run says so too
    const lines = plan(loadScenario(scenarioFile({ steps: [{ say: "x" }] }).file), "http://127.0.0.1:1", { meeting: id });
    assert.ok(!lines.some((l) => l.includes("POST http://127.0.0.1:1/api/meetings ") || l.includes("/api/contents") || l.includes("/api/jobs")), lines.join("\n"));
    assert.ok(lines.some((l) => l.includes(`GET http://127.0.0.1:1/api/meetings/${id}`)));
  } finally { await mock.close(); }
});

test("the stream is opened again from the last seq after a break", async () => {
  const mock = await startMock({ cps: 2000, speechChars: 80, dropStreamAfter: 4 });
  try {
    const r = await drive(mock, { steps: [{ say: "第一句" }, { say: "第二句" }] });
    assert.equal(r.code, 0, r.driver.stopped);
    assert.equal(r.m.totals.speeches, 2);
    assert.ok(r.m.stream_notes.some((n) => n.state === "reconnecting"));
    assert.ok(mock.seen.requests.filter((x) => x.includes("/events")).length >= 2);
  } finally { await mock.close(); }
});

test("a failed stage is resumed once; the run goes on", async () => {
  const mock = await startMock({ cps: 2000, speechChars: 40, failStage: "find" });
  try {
    const r = await drive(mock, { steps: [{ say: "一句" }] });
    assert.equal(r.code, 0, r.driver.stopped);
    assert.equal(r.m.job.resumed, true);
    assert.ok(mock.seen.requests.includes("POST /api/jobs/j1/resume"));
  } finally { await mock.close(); }
});

test("an interrupt step cuts a speech that is still going", async () => {
  const mock = await startMock({ cps: 300, speechChars: 300 });
  try {
    const r = await drive(mock, { steps: [{ say: "第一句", until: "first_word" }, { say: "等一下", interrupt: true }] });
    assert.equal(r.code, 0, r.driver.stopped);
    assert.equal(r.m.interrupts.length, 1);
    assert.equal(r.m.totals.speeches_cut, 1);
    assert.ok(r.m.interrupts[0].stopped_ms < 500, JSON.stringify(r.m.interrupts[0]));
  } finally { await mock.close(); }
});

test("persona mode: the fake author cuts in on a long speech, then says its words", async () => {
  process.env.FAKE_AUTHOR_CUT_CHARS = "30";
  const mock = await startMock({ cps: 300, speechChars: 300 });
  try {
    const r = await drive(mock, {
      persona: { file: "persona.md", agenda: ["第一件事", "第二件事"], stop: "談完", max_turns: 6, searches: 0 },
      limits: { turn_timeout_s: 20, settle_quiet_s: 0.4, settle_max_s: 10 },
    }, { author: "persona" });
    assert.equal(r.code, 0, r.driver.stopped);
    assert.ok(r.m.cutting.speeches_cut >= 1, JSON.stringify(r.m.cutting));
    assert.equal(r.m.cutting.by_reason.too_long >= 1, true);
    assert.ok(r.m.cutting.checks.some((c) => c.applied));
    assert.ok(r.m.interrupts.every((i) => i.reason === "too_long" && i.stopped_ms < 500));
    // how long a cut seat kept sending is bounded: the cut-in answers that follow are not counted into it
    assert.ok(r.m.interrupts.every((i) => i.last_delta_after_ms < 400), JSON.stringify(r.m.interrupts));
    assert.ok(r.m.turns.some((t) => t.cut_of), "the cut-in words are their own turn");
    assert.ok(r.m.author_model.calls >= 3);
    assert.match(readFileSync(join(r.out, "report.md"), "utf8"), /## 打斷/);
  } finally { delete process.env.FAKE_AUTHOR_CUT_CHARS; await mock.close(); }
});

test("a round that does not settle is recorded; the run stops only if the seat never gives the turn back", async () => {
  const mock = await startMock({ cps: 10, speechChars: 300 });
  try {
    const one = await drive(mock, { steps: [{ say: "一句" }], limits: { turn_timeout_s: 1, settle_quiet_s: 0.2, settle_max_s: 1 } });
    assert.equal(one.code, 0, "a timed-out round alone does not end the run");
    assert.equal(one.m.totals.rounds_timed_out, 1);
    assert.ok(one.driver.anomalies.some((a) => /這一輪還沒結束/.test(a)));
    // nothing is sent while the seat still speaks: the next step finds the turn is not the author's and stops
    const two = await drive(mock, { steps: [{ say: "一句" }, { say: "兩句" }], limits: { turn_timeout_s: 1, settle_quiet_s: 0.2, settle_max_s: 1 } });
    assert.equal(two.code, 2);
    assert.match(two.driver.stopped, /還沒講完，所以什麼也沒送/);
    assert.ok(existsSync(join(two.out, "report.md")));
    assert.equal(two.m.actions.filter((a) => a.type === "say").length, 1, "the second say was never sent");
  } finally { await mock.close(); }
});

test("the shipped scenarios load, and every pick of hands follows a say to everyone", () => {
  const dir = join(here, "..", "scenarios");
  for (const f of ["nstc-method", "nstc-search", "nstc-baseline", "nstc-method-persona", "nstc-search-persona", "walk", "walk-persona"]) {
    const sc = loadScenario(join(dir, `${f}.json`));
    assert.deepEqual(sc.warnings, [], f);
  }
  const m = loadScenario(join(dir, "nstc-method.json"));
  const says = m.steps.filter((s) => "say" in s);
  assert.ok(says.length >= 8 && says.length <= 10, `${says.length} author turns`);
  assert.ok(m.steps.filter((s) => s.pick === "hands").length >= 2);
  assert.ok(says.some((s) => s.to));
  assert.match(says.at(-1).say, /定下來/);
  assert.equal(m.meeting.topic, null);
  assert.equal(m.meeting.files.length, 2);
  assert.equal(loadScenario(join(dir, "nstc-search.json")).steps.filter((s) => "search" in s).length, 3);
  const b = loadScenario(join(dir, "nstc-baseline.json"));
  assert.equal(b.steps.length, 7);
  assert.equal(b.steps.filter((s) => s.pick === "hands").length, 1);
  assert.equal(b.steps.filter((s) => s.to).length, 1);
  assert.equal(b.prep.wait, true);
  assert.match(b.steps.at(-1).say, /整理出來/);
  const bad = scenarioFile({ steps: [{ say: "對座位說", to: "expert-1" }, { pick: "hands" }] });
  assert.equal(loadScenario(bad.file).warnings.length, 1);
});
