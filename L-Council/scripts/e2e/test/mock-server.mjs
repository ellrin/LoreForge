// A small stand-in for the L-Council server, for the driver's own tests: the same routes and event
// shapes as `web/api.js` and `lc-server`, with a speech that streams slowly enough to be cut,
// a job that can fail once, an event stream that can be dropped, and a meeting without a
// document. Synthetic text only. Not the real server: the real one is `joined::walk`.

import { createServer } from "node:http";
import { statSync } from "node:fs";

const iso = () => new Date().toISOString();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function startMock(opts = {}) {
  const o = { cps: 600, speechChars: 260, pass: false, handMs: 40, searchMs: 60, stageMs: 60, failStage: null, dropStreamAfter: null, ...opts };
  const meetings = new Map();
  const jobs = new Map();
  const seen = { create: null, contents: null, requests: [] };
  let n = 0;

  const seatsOf = (experts) => [
    { id: "scribe", field: "", role: { id: "scribe", kind: "scribe", name: "書記", speaks_first: false } },
    { id: "search", field: "", role: { id: "search", kind: "search", name: "搜尋", speaks_first: false } },
    ...experts.map((e, i) => ({ id: `expert-${i + 1}`, field: e.field, role: { id: "expert", kind: "expert", name: e.name, speaks_first: true } })),
    { id: "user", field: "", role: { id: "user", kind: "user", name: "使用者", speaks_first: false } },
  ];

  function emit(m, type, payload) {
    const env = { seq: ++m.seq, at: iso(), type, ...payload };
    m.events.push(env);
    for (const c of m.clients) c.write(`id: ${env.seq}\nevent: ${type}\ndata: ${JSON.stringify(env)}\n\n`);
    if (o.dropStreamAfter && !m.dropped && m.seq >= o.dropStreamAfter) { m.dropped = true; for (const c of m.clients) c.end(); m.clients.clear(); }
    return env;
  }

  const said = (m, seat, kind, text, to) => {
    const u = { seq: ++m.logSeq, seat, at: iso(), kind, text, ...(to ? { to } : {}) };
    m.log.push(u);
    emit(m, "said", { utterance: u });
  };

  const text = (chars) => { let s = ""; for (let i = 1; s.length < chars; i++) s += `這是第${i}句話。`; return s; };

  function speak(m, seat) {
    m.turn = seat;
    emit(m, "turn", { seat });
    const full = text(o.speechChars);
    const piece = 12;
    let at = 0;
    const tick = () => {
      if (m.speaker !== token) return;
      if (at >= full.length) {
        m.speaker = null;
        said(m, seat, "say", full);
        m.turn = null;
        emit(m, "turn", { seat: null });
        const st = m.statuses.find((s) => s.seat === seat);
        if (st) setTimeout(() => { st.updated = iso(); emit(m, "status", { status: { ...st } }); }, 80);
        return;
      }
      emit(m, "delta", { seat, text: full.slice(at, at + piece) });
      at += piece;
      m.timer = setTimeout(tick, (piece / o.cps) * 1000);
    };
    const token = {};
    m.speaker = token;
    m.timer = setTimeout(tick, 20);
  }

  const startJob = (job) => {
    job.state = "running";
    const run = async () => {
      for (const s of job.stages) {
        if (s.state === "done") continue;
        s.state = "running"; s.started = Date.now(); job.seq++;
        await sleep(o.stageMs);
        if (o.failStage === s.id && !job.resumed) { s.state = "failed"; job.state = "failed"; job.error = "模擬的失敗"; job.seq++; return; }
        s.state = "done"; s.ms = Date.now() - s.started; job.seq++;
      }
      job.state = "done"; job.error = null; job.seq++;
    };
    run();
  };
  const jobView = (j) => ({
    id: j.id, state: j.state, step: Math.max(1, j.stages.findIndex((s) => s.state !== "done") + 1 || j.stages.length), total: j.stages.length,
    doneSteps: j.stages.filter((s) => s.state === "done").length, seq: j.seq, resumable: j.state === "failed", error: j.error, stages: j.stages,
    counts: { briefs: 4 }, result: { lines: ["沒有網路：背後靈只讀了論文本身。"], missing: [], waiting: [], offline: true },
  });

  const view = (m) => ({
    meeting: m.meeting, log: m.log, turn: m.turn, hands: m.hands, statuses: m.statuses, screen: { main: null, second: null },
    parked: [], proposals: [], minutes: { items: [], contradictions: [], upto: 0 }, view: null, last_event: m.seq, warnings: m.warnings,
  });

  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    const parts = url.pathname.split("/").filter(Boolean);
    let body = "";
    for await (const c of req) body += c;
    let json = {};
    try { json = body ? JSON.parse(body) : {}; } catch { /* a bad body is {} */ }
    seen.requests.push(`${req.method} ${url.pathname}${url.search}`);
    const send = (code, obj, type = "application/json") => { res.writeHead(code, { "content-type": type }); res.end(type === "application/json" ? JSON.stringify(obj) : obj); };
    const key = `${req.method} /${parts.slice(0, 2).join("/")}`;

    if (key === "GET /api/topics") return send(200, { topics: [{ app: "pc", doc: "street-trees", title: "行道樹對街道氣溫的影響" }] });
    if (key === "POST /api/contents") {
      seen.contents = json;
      return send(200, { contents: (json.paths || []).map((p, i) => { let size = 0; try { size = statSync(p).size; } catch { /* missing */ } return { id: `c${i}`, path: p, title: p.replace(/^.*\//, ""), kind: "text", pages: 0, chars: size ? Math.floor(size / 3) : 0, ...(size ? {} : { note: "找不到檔案" }) }; }) });
    }
    if (key === "POST /api/meetings" && parts.length === 2) {
      seen.create = json;
      const id = `m${++n}`;
      const job = { id: `j${n}`, state: "running", seq: 1, error: null, resumed: false, stages: ["queries", "find", "notes"].map((s) => ({ id: s, label: s, state: "pending", ms: 0, counts: {}, started: null, model: false })) };
      jobs.set(job.id, job);
      const topic = json.topic || { app: "lc", doc: "topic", title: json.purpose };
      const m = { meeting: { id, topic, purpose: json.purpose, seats: seatsOf(json.experts), created: iso(), prep: job.id, scene: json.scene || "", contents: json.contents || [] }, seq: 0, logSeq: 0, log: [], events: [], clients: new Set(), turn: null, hands: [], warnings: [], speaker: null, timer: null, dropped: false };
      m.statuses = m.meeting.seats.filter((s) => s.role.kind === "expert" || s.role.kind === "user").map((s) => ({ seat: s.id, link: "ok", updated: iso(), asking: false }));
      meetings.set(id, m);
      startJob(job);
      return send(200, { meeting: m.meeting, job: job.id });
    }
    if (parts[0] === "api" && parts[1] === "jobs") {
      const j = jobs.get(parts[2]);
      if (!j) return send(404, { error: "找不到這個工作" });
      if (req.method === "POST" && parts[3] === "resume") { j.resumed = true; startJob(j); return send(200, jobView(j)); }
      const after = url.searchParams.get("after"), wait = Number(url.searchParams.get("wait") || 0) * 1000;
      if (after != null) { const until = Date.now() + wait; while (j.state === "running" && j.seq <= Number(after) && Date.now() < until) await sleep(15); }
      return send(200, jobView(j));
    }
    if (parts[0] === "api" && parts[1] === "meetings" && parts[2]) {
      const m = meetings.get(parts[2]);
      if (!m) return send(404, { error: "找不到這場會議" });
      const act = parts[3];
      if (req.method === "GET" && !act) return send(200, view(m));
      if (req.method === "GET" && act === "minutes.md") return send(200, `# 會議記錄\n\n- 模擬的記錄\n`, "text/markdown; charset=utf-8");
      if (req.method === "GET" && act === "events") {
        res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
        const after = Number(url.searchParams.get("after") || 0);
        for (const e of m.events.filter((x) => x.seq > after)) res.write(`id: ${e.seq}\nevent: ${e.type}\ndata: ${JSON.stringify(e)}\n\n`);
        m.clients.add(res);
        res.on("close", () => m.clients.delete(res));
        return;
      }
      if (req.method === "POST" && act === "say") {
        if (m.speaker) return send(409, { error: "有人正在講" });
        said(m, "author", "say", json.text, json.to);
        res.writeHead(202, { "content-type": "application/json" }); res.end("{}");
        if (json.to) return speak(m, json.to);
        setTimeout(() => {
          if (o.pass) { emit(m, "turn", { seat: null }); return; }
          const experts = m.meeting.seats.filter((s) => s.role.speaks_first);
          const [first, ...rest] = experts;
          m.hands = rest.map((s) => ({ seat: s.id, line: `${s.role.name}想補一句` }));
          speak(m, first.id);
          if (m.hands.length) emit(m, "hand", { hands: m.hands });
        }, o.handMs);
        return;
      }
      if (req.method === "POST" && act === "hands") {
        if (m.speaker) return send(409, { error: "有人正在講" });
        m.hands = m.hands.filter((h) => h.seat !== parts[4]);
        res.writeHead(202, { "content-type": "application/json" }); res.end("{}");
        emit(m, "hand", { hands: m.hands });
        return speak(m, parts[4]);
      }
      if (req.method === "POST" && act === "interrupt") {
        res.writeHead(202, { "content-type": "application/json" }); res.end("{}");
        if (m.speaker) { m.speaker = null; clearTimeout(m.timer); m.turn = null; emit(m, "turn", { seat: null }); }
        return;
      }
      if (req.method === "POST" && act === "search") {
        res.writeHead(202, { "content-type": "application/json" }); res.end("{}");
        said(m, "author", "ask", json.question);
        setTimeout(() => {
          const answer = "模擬的答案：這是一個查到的事實。";
          said(m, "search", "answer", answer);
          emit(m, "screen", { screen: { main: null, second: { kind: "answer", text: answer, sources: [{ url: "https://example.org/a", title: "範例頁" }] } } });
        }, o.searchMs);
        return;
      }
    }
    send(404, { error: `沒有這條路：${req.method} ${url.pathname}` });
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return {
    url: `http://127.0.0.1:${server.address().port}`, seen, meetings,
    close: () => new Promise((r) => { for (const m of meetings.values()) { for (const c of m.clients) c.end(); clearTimeout(m.timer); } server.closeAllConnections?.(); server.close(r); }),
  };
}
