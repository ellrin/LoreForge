// The driver: plays the author of a meeting over the HTTP API (no browser, no audio), follows the
// pushed events, and writes what it saw. `run.mjs` is its command line.
//
// Timing rules: every duration of the meeting counts from the moment a request was sent (`t_post`),
// never from when the author model finished thinking. A request is never sent while a seat is
// speaking, except an interrupt (a step with `interrupt: true`, or the persona cutting in).

import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Api, ApiError, Room, WAIT_TIMEOUT, now } from "./room.mjs";
import { followEvents } from "./stream.mjs";
import { createBody } from "./scenario.mjs";
import { analyze } from "./analyze.mjs";
import { renderReport } from "./report.mjs";
import { plainTranscript, transcriptMarkdown } from "./transcript.mjs";
import { AuthorModel, cutPrompt, movePrompt, parseCut, parseMove } from "./author.mjs";
import { Stop, sleep, countChars } from "./util.mjs";

const AUTHOR = "author";
const CUT_MIN_GAP_MS = 4000;
const CUT_TAIL_MS = 500;
const MAX_CUTS_PER_MOVE = 2;

export class Driver {
  /**
   * `args`: `{ base, out, authorCmd, checkChars, data, authorTimeoutS }`. `scenario` is
   * `loadScenario`'s answer.
   */
  constructor({ scenario, args, out }) {
    this.sc = scenario;
    this.args = args;
    this.out = out;
    mkdirSync(out, { recursive: true });
    this.file = (name) => join(out, name);
    // the logs are appended to while running: a run starts them empty
    for (const f of ["events.jsonl", "requests.jsonl", "author-calls.jsonl"]) writeFileSync(this.file(f), "");
    this.api = new Api(args.base, (entry) => appendFileSync(this.file("requests.jsonl"), JSON.stringify(entry) + "\n"));
    this.started = new Date();
    this.startedMs = now();
    this.actions = [];
    this.anomalies = [];
    this.moves = [];            // persona: each decision of the author model
    this.cutChecks = [];
    this.pendingChecks = [];
    this.jobWatch = {};
    this.job = null;
    this.lastAsked = "";
    this.stopped = null;
    this.meeting = null;
    this.room = null;
    this.follower = null;
    this.limits = scenario.limits;
    this.turnMs = scenario.limits.turn_timeout_s * 1000;
    this.persona = scenario.persona && args.author === "persona";
    this.model = this.persona ? new AuthorModel({ cmd: args.authorCmd, timeoutMs: (Number(args.authorTimeoutS) || 180) * 1000, logPath: this.file("author-calls.jsonl") }) : null;
    this.checkChars = Number(args.checkChars) || 120;
  }

  log(msg) { console.error(`[${((now() - this.startedMs) / 1000).toFixed(1).padStart(6)}s] ${msg}`); }
  anomaly(msg) { this.anomalies.push(msg); this.log(`! ${msg}`); }

  get id() { return this.meeting.id; }
  get seats() { return this.meeting.seats; }
  seatName(id) { return id === AUTHOR ? "作者" : this.seats.find((s) => s.id === id)?.role.name || id || ""; }
  seatIds() { return this.seats.map((s) => s.id); }
  get searchId() { return this.seats.find((s) => s.role.kind === "search")?.id ?? null; }

  // ── the whole run ─────────────────────────────────────

  /** Runs and writes the outputs; resolves the exit code (0 fine, 2 stopped with a message). */
  async run() {
    try {
      await this.setup();
      if (this.args.meeting) this.log("會議是接著上次的：不做會前閱讀");
      else if (this.sc.prep.wait) await this.prep();
      else this.anomaly("prep.wait 是 false：沒有等會前閱讀");
      if (this.persona) await this.personaTurns();
      else await this.steps();
      await this.closing();
    } catch (e) {
      this.stopped = e instanceof Stop ? e.message : `未預期的錯誤：${e && e.stack ? e.stack : e}`;
      this.log(`停下：${this.stopped}`);
    }
    try { await this.finish(); } catch (e) { this.log(`寫結果時出錯：${e && e.stack ? e.stack : e}`); return 1; }
    return this.stopped ? 2 : 0;
  }

  // ── setting up ────────────────────────────────────────

  async setup() {
    const { api, sc } = this;
    const m = sc.meeting;
    let topic = null;
    if (this.args.meeting) {
      // continue a meeting that exists: no contents, no create, no 會前閱讀 (events are followed from now on)
      this.meeting = { id: String(this.args.meeting) };
      this.jobId = null;
      const view = (await api.get(`/api/meetings/${this.id}`).catch((e) => { throw new Stop(`找不到會議 ${this.id}（GET /api/meetings/${this.id}）：${e.message}`); })).body;
      this.log(`接著開會 ${this.id}（上次到事件 ${view.last_event}）`);
      return this.attach(view);
    }
    if (m.topic === "first") {
      const r = await api.get("/api/topics").catch((e) => { throw new Stop(`GET /api/topics 失敗：${e.message}`); });
      topic = r.body.topics?.[0];
      if (!topic) throw new Stop("GET /api/topics 沒有任何一篇論文：情境用了 topic \"first\"，請先在 L-Paper（或走查伺服器）準備一篇。");
      this.log(`議題用第一篇論文：${topic.title || topic.doc}`);
    } else if (m.topic) topic = m.topic;
    let contents = [];
    if (m.files.length) {
      const r = await api.post("/api/contents", { paths: m.files }).catch((e) => { throw new Stop(`POST /api/contents 失敗：${e.message}。檔案要用絕對路徑，而且伺服器要在同一台機器上。`); });
      contents = r.body.contents || [];
      for (const c of contents) if (!c.chars) this.anomaly(`檔案沒讀到文字：${c.title}（${c.note || "沒有說明"}）`);
    }
    const created = await api.post("/api/meetings", createBody(sc, topic, contents)).catch((e) => { throw new Stop(`開會失敗（POST /api/meetings）：${e.message}`); });
    this.meeting = created.body.meeting;
    this.jobId = created.body.job || this.meeting.prep || null;
    this.log(`會議 ${this.id}，會前閱讀 ${this.jobId || "（沒有）"}`);
    const view = (await api.get(`/api/meetings/${this.id}`)).body;
    this.attach(view);
  }

  /** The room and the event stream of a meeting that exists, from its view on. */
  attach(view) {
    this.meeting = view.meeting;
    this.view0 = view;
    this.room = new Room({ sinkPath: this.file("events.jsonl"), origin: this.startedMs, seats: view.meeting.seats, statuses: view.statuses, turn: view.turn, hands: view.hands });
    this.initialStatuses = JSON.parse(JSON.stringify(view.statuses || []));
    this.follower = followEvents({
      base: this.args.base, id: this.id, after: view.last_event,
      onEnvelope: (env, recv) => this.room.push(env, recv),
      onNote: (state, detail) => { this.room.note(state, detail); if (["reconnecting", "gap", "bad", "reload", "error"].includes(state)) this.log(`事件串流：${state} ${detail || ""}`); },
      reload: async () => { const v = (await this.api.get(`/api/meetings/${this.id}`)).body; this.room.resync(v); return v.last_event; },
    });
  }

  // ── 會前閱讀 ──────────────────────────────────────────

  /** One job poll; records when each stage was first seen running, done, failed. */
  watchJob(job, t) {
    for (const s of job.stages || []) {
      const w = (this.jobWatch[s.id] ||= {});
      if (s.state === "running" && w.running === undefined) w.running = t;
      if (s.state === "done" && w.done === undefined) w.done = t;
      if (s.state === "failed" && w.failed === undefined) w.failed = t;
    }
  }

  async followJob(deadline) {
    let after = null;
    for (;;) {
      const path = `/api/jobs/${this.jobId}${after == null ? "" : `?wait=25&after=${after}`}`;
      const r = await this.api.get(path).catch((e) => { throw new Stop(`GET ${path} 失敗：${e.message}`); });
      const job = r.body;
      this.job = job;
      this.watchJob(job, r.t_recv);
      after = job.seq;
      if (job.state !== "running") return job;
      if (now() > deadline) throw new Stop(`會前閱讀超過 ${this.sc.prep.timeout_s} 秒還沒做完（現在在第 ${job.step}/${job.total} 步「${job.stages?.[job.step - 1]?.label ?? ""}」）。`);
    }
  }

  async prep() {
    if (!this.jobId) { this.anomaly("這場會議沒有會前閱讀"); return; }
    const deadline = now() + this.sc.prep.timeout_s * 1000;
    this.log("等會前閱讀…");
    let job = await this.followJob(deadline);
    if (job.state !== "done") {
      const bad = (job.stages || []).find((s) => s.state === "failed") || (job.stages || []).find((s) => s.state !== "done");
      this.anomaly(`會前閱讀停在「${bad?.label ?? "?"}」（${job.state}）：${job.error || "沒有說明"}；試著繼續一次`);
      this.jobWatch._resumed = true;
      await this.api.post(`/api/jobs/${this.jobId}/resume`).catch((e) => { throw new Stop(`會前閱讀停在「${bad?.label ?? "?"}」：${job.error || job.state}；按繼續也失敗：${e.message}`); });
      job = await this.followJob(deadline);
      if (job.state !== "done") {
        const bad2 = (job.stages || []).find((s) => s.state === "failed") || (job.stages || []).find((s) => s.state !== "done");
        throw new Stop(`會前閱讀繼續一次之後還是停在「${bad2?.label ?? "?"}」（${job.state}）：${job.error || "沒有說明"}。先看這一步的原因，再重跑。`);
      }
    }
    this.log(`會前閱讀完成：${(job.stages || []).map((s) => `${s.label} ${(s.ms / 1000).toFixed(1)}s`).join("、")}`);
  }

  // ── requests that belong to the author ──────────────────

  newAction(type, extra = {}) {
    const a = { id: this.actions.length + 1, type, who: this.persona ? "persona" : "script", step: this.stepNo ?? null, t_post: NaN, t_resp: NaN, t_settled: NaN, outcome: null, ...extra };
    this.actions.push(a);
    return a;
  }

  async send(a, method, path, body) {
    a.t_post = now();
    try {
      const r = await this.api.call(method, path, body);
      a.t_resp = r.t_recv;
      a.status = r.status;
    } catch (e) {
      a.t_resp = now();
      a.outcome = "failed";
      a.error = e.message;
      throw new Stop(`${method} ${path} 被拒絕${e.status ? `（${e.status}）` : ""}：${e.message}`);
    }
  }

  /** Never send while a seat speaks: waits for the turn to be the author's. */
  async waitQuiet() {
    if (this.room.turn === null) return;
    const ok = await this.room.until(() => this.room.turn === null, this.turnMs);
    if (!ok) throw new Stop(`座位「${this.seatName(this.room.turn)}」講了 ${this.limits.turn_timeout_s} 秒還沒講完，所以什麼也沒送。`);
  }

  async interruptNow({ reason = null, seat = null, chars_heard = null } = {}) {
    const a = this.newAction("interrupt", { reason, seat: seat ?? this.room.turn, chars_heard });
    await this.send(a, "POST", `/api/meetings/${this.id}/interrupt`, {});
    const ok = await this.room.until(() => this.room.turn === null, this.limits.interrupt_wait_s * 1000);
    a.t_settled = now();
    a.outcome = ok ? "ok" : "timeout";
    if (!ok) this.anomaly(`打斷之後 ${this.limits.interrupt_wait_s} 秒，「${this.seatName(this.room.turn)}」還沒把輪子還回來`);
    return a;
  }

  /**
   * Waits for the round that action `a` started. Resolves `'round'` (the turn is back with the
   * author after a speech), `'nobody'` (every seat passed), `'first_word'`, `'error'`, `'timeout'`,
   * or `{ cut }` when the author model wants to cut in.
   */
  async settleRound(a, { until = "round", cut = null, timeoutMs = this.turnMs } = {}) {
    const mark = this.room.events.findIndex((e) => e.t >= a.t_post);
    const from = mark < 0 ? this.room.events.length : mark;
    let started = false;
    const watch = cut ? { seat: null, lastChars: 0, lastT: -Infinity, pending: null } : null;
    const step = ({ t, env }) => {
      if (t < a.t_post) return undefined;
      if (env.type === "delta" && env.seat !== AUTHOR) { started = true; if (until === "first_word") return "first_word"; }
      else if (env.type === "turn") { if (env.seat) started = true; else return started ? "round" : "nobody"; }
      return undefined;
    };
    const tick = () => {
      const err = this.room.lastError;
      if (err && err.t >= a.t_post && !started && this.room.turn === null && now() - err.t > 15000) return "error";
      if (!watch) return undefined;
      const sp = this.room.speech;
      if (watch.pending && watch.pending.result) {
        const { entry, seat, result } = watch.pending;
        watch.pending = null;
        const live = this.room.turn === seat && this.room.speech && this.room.speech.seat === seat;
        entry.applied = !!(result.cut && live);
        if (result.cut && !live) entry.note = "回答來的時候這段發言已經結束";
        if (entry.applied) return { cut: { seat, say: result.say, reason: result.reason, chars_heard: entry.chars_heard } };
      }
      if (watch.pending || !sp || sp.seat === AUTHOR || this.room.turn !== sp.seat) return undefined;
      if (watch.seat !== sp.seat) { watch.seat = sp.seat; watch.lastChars = 0; }
      if (sp.chars < watch.lastChars + this.checkChars || now() - watch.lastT < CUT_MIN_GAP_MS) return undefined;
      watch.lastChars = sp.chars;
      watch.lastT = now();
      const entry = { t_ms: Math.round(now() * 10) / 10, seat: sp.seat, name: this.seatName(sp.seat), chars_heard: sp.chars, cut: null, reason: null, say: null, model_ms: null, applied: false, note: "" };
      this.cutChecks.push(entry);
      const pending = { entry, seat: sp.seat, result: null };
      watch.pending = pending;
      const p = cut.check({ seat: { id: sp.seat, name: this.seatName(sp.seat) }, heard: sp.text, lastAsked: this.lastAsked }).then((res) => {
        entry.model_ms = Math.round(res.ms);
        entry.cut = res.cut; entry.reason = res.reason; entry.say = res.say;
        if (res.error) entry.note = `作者模型：${res.error}`;
        pending.result = res;
        this.room.waiters.forEach((w) => w());   // wake the loop: an answer is a change
      });
      this.pendingChecks.push(p);
      return undefined;
    };
    const r = await this.room.waitEvents(from, step, timeoutMs, tick);
    a.t_settled = now();
    if (r === WAIT_TIMEOUT) { a.outcome = "timeout"; return "timeout"; }
    if (r && r.cut) { a.outcome = "cut"; return r; }
    a.outcome = r;
    return r;
  }

  /**
   * The author says something. In the persona mode a speech that starts may be cut: the author
   * model is asked now and then, and a cut ends with the interrupt and a new say (at most
   * `MAX_CUTS_PER_MOVE` in a row). Resolves the last action.
   */
  async say(text, { to = null, until = "round", interrupt = false, cut = null, cutOf = null } = {}) {
    if (to && !this.seatIds().includes(to)) throw new Stop(`情境裡 say 的 to「${to}」不是這場會議的座位（座位：${this.seatIds().join("、")}）`);
    if (interrupt) await this.interruptNow({ reason: "step" });
    else await this.waitQuiet();
    const a = this.newAction("say", { text, to, cut_of: cutOf });
    await this.send(a, "POST", `/api/meetings/${this.id}/say`, to ? { text, to } : { text });
    this.lastAsked = text;
    this.log(`作者${to ? `（對${this.seatName(to)}）` : ""}：${text.slice(0, 40)}${countChars(text) > 40 ? "…" : ""}`);
    const r = await this.settleRound(a, { until, cut });
    this.noteOutcome(a, r);
    return { action: a, result: r };
  }

  noteOutcome(a, r) {
    // A round that did not settle is recorded and the run goes on; the next request still waits for
    // the turn to be the author's (`waitQuiet`), and stops the run if it never is.
    if (r === "timeout") this.anomaly(`${a.type === "say" ? "作者說完話" : "點名"}之後 ${this.limits.turn_timeout_s} 秒，這一輪還沒結束（${this.room.turn ? `「${this.seatName(this.room.turn)}」還在講` : "沒有人在講，但沒有收到結束的事件"}）`);
    if (r === "error") this.anomaly(`這一輪出了錯誤，之後沒有座位接手：${this.room.lastError?.message ?? ""}`);
    if (r === "nobody") this.anomaly(`作者說「${String(a.text || "").slice(0, 20)}」之後沒有人舉手`);
  }

  async pick(seat, { until = "round", cut = null } = {}) {
    if (!this.seatIds().includes(seat)) throw new Stop(`pick 的座位「${seat}」不是這場會議的座位（座位：${this.seatIds().join("、")}）`);
    await this.waitQuiet();
    const line = this.room.hands.find((h) => h.seat === seat)?.line ?? null;
    const a = this.newAction("pick", { seat, line });
    await this.send(a, "POST", `/api/meetings/${this.id}/hands/${encodeURIComponent(seat)}`, {});
    this.log(`點名 ${this.seatName(seat)}`);
    const r = await this.settleRound(a, { until, cut });
    this.noteOutcome(a, r);
    return { action: a, result: r };
  }

  async search(question) {
    await this.waitQuiet();
    const a = this.newAction("search", { text: question });
    const id = this.searchId;
    if (!id) throw new Stop("這場會議沒有搜尋人員，不能問。");
    await this.send(a, "POST", `/api/meetings/${this.id}/search`, { question });
    this.log(`問搜尋人員：${question.slice(0, 40)}`);
    const from = this.room.events.findIndex((e) => e.t >= a.t_post);
    const r = await this.room.waitEvents(from < 0 ? this.room.events.length : from, ({ t, env }) => {
      if (t < a.t_post) return undefined;
      if (env.type === "said" && env.utterance?.kind === "answer" && env.utterance.seat === id) return "answered";
      if (env.type === "error" && env.seat === id) return "failed";
      return undefined;
    }, this.limits.search_timeout_s * 1000);
    a.t_settled = now();
    a.outcome = r === WAIT_TIMEOUT ? "timeout" : r;
    if (a.outcome === "answered") {
      // the pages come in the screen event right after the answer
      const i = this.room.events.length - 1;
      await this.room.waitEvents(Math.max(0, i - 6), ({ t, env }) => (t >= a.t_post && env.type === "screen" && env.screen?.second?.kind === "answer" ? "screen" : undefined), 1500);
    } else this.anomaly(`問搜尋人員「${question.slice(0, 20)}」：${a.outcome === "failed" ? `失敗：${this.room.lastError?.message ?? ""}` : `${this.limits.search_timeout_s} 秒沒有回答`}`);
    return { action: a, result: a.outcome };
  }

  // ── the fixed script ──────────────────────────────────

  async steps() {
    const steps = this.sc.steps;
    for (let i = 0; i < steps.length; i++) {
      const s = steps[i];
      this.stepNo = i + 1;
      if ("say" in s) await this.say(s.say, { to: s.to ?? null, until: s.until ?? "round", interrupt: !!s.interrupt });
      else if ("search" in s) await this.search(s.search);
      else if ("wait_hand_s" in s) {
        // wait (at most this long) until a raised hand reports a lookup: 查到了 / 沒查到 / 還沒查完
        this.log(`等查資料的手（最多 ${s.wait_hand_s} 秒）`);
        const ok = await this.room.until(() => this.room.hands.some((h) => /查到了|沒查到|還沒查完/.test(h.line ?? "")), s.wait_hand_s * 1000);
        if (!ok) this.anomaly(`第 ${i + 1} 步：${s.wait_hand_s} 秒內沒有查資料的手舉起來`);
      }
      else if ("pause_s" in s) { this.log(`等 ${s.pause_s} 秒`); await sleep(s.pause_s * 1000); }
      else if (s.pick === "hands") {
        const seats = this.room.hands.map((h) => h.seat);
        if (!seats.length) this.anomaly(`第 ${i + 1} 步 pick hands：現在沒有舉著的手`);
        for (const seat of seats) {
          if (!this.room.hands.some((h) => h.seat === seat)) { this.anomaly(`第 ${i + 1} 步：${this.seatName(seat)} 的手已經放下，略過`); continue; }
          await this.pick(seat);
        }
      } else await this.pick(s.pick);
    }
    this.stepNo = null;
  }

  // ── the persona ───────────────────────────────────────

  /** The model's answer to “what does the author do next”, or `end` after two unusable answers. */
  async decide(turnsLeft, searchesLeft) {
    const P = this.sc.persona;
    const personaText = this.personaText ??= readFileSync(P.file, "utf8");
    const ctx = { seatIds: this.seatIds(), searchesLeft };
    let note = "";
    for (let attempt = 0; attempt < 2; attempt++) {
      const prompt = movePrompt({
        persona: personaText, agenda: P.agenda, stop: P.stop, seats: this.seats,
        transcript: plainTranscript(this.room.events, this.seats),
        hands: this.room.hands.map((h) => ({ ...h, name: this.seatName(h.seat) })),
        asking: this.room.asking().map((s) => ({ seat: s, name: this.seatName(s) })),
        turnsLeft, searchesLeft, note,
      });
      this.log("問作者模型：下一步…");
      const r = await this.model.ask("move", prompt);
      const parsed = r.error ? { error: r.error } : parseMove(r.json, ctx);
      if (!parsed.error) {
        if (parsed.warning) this.anomaly(`作者模型：${parsed.warning}`);
        this.moves.push({ t_ms: Math.round(now()), model_ms: Math.round(r.ms), ...parsed });
        return parsed;
      }
      note = parsed.error;
      this.anomaly(`作者模型的答案不能用（第 ${attempt + 1} 次）：${parsed.error}`);
    }
    this.anomaly("作者模型兩次都答不出能用的下一步，這場在這裡結束");
    this.moves.push({ t_ms: Math.round(now()), move: "end", why: "作者模型沒有可用的答案", error: true });
    return { move: "end", why: "error" };
  }

  cutter() {
    const personaText = this.personaText ??= readFileSync(this.sc.persona.file, "utf8");
    return {
      check: async ({ seat, heard, lastAsked }) => {
        const r = await this.model.ask("cut", cutPrompt({ persona: personaText, lastAsked, seat, heard }));
        const parsed = parseCut(r.json);
        return { ...parsed, ms: r.ms, error: r.error };
      },
    };
  }

  /** After a cut: the interrupt, then (when the model gave words) the author's new say. */
  async afterCut(cut, depth) {
    await this.interruptNow({ reason: cut.reason, seat: cut.seat, chars_heard: cut.chars_heard });
    await sleep(CUT_TAIL_MS);   // late pieces of the cut speech still come in; they are measured
    if (!cut.say) { this.anomaly("作者模型說要打斷，但沒有給要說的話：只打斷，沒有再說"); return; }
    const second = await this.say(cut.say, { cut: depth + 1 < MAX_CUTS_PER_MOVE ? this.cutter() : null, cutOf: cut.seat });
    if (second.result && second.result.cut) await this.afterCut(second.result.cut, depth + 1);
  }

  async personaTurns() {
    const P = this.sc.persona;
    let turnsLeft = P.max_turns, searchesLeft = P.searches;
    const used = () => this.actions.filter((a) => ["say", "pick", "search"].includes(a.type)).length;
    while (turnsLeft > 0) {
      const before = used();
      const move = await this.decide(turnsLeft, searchesLeft);
      if (move.move === "end") break;
      this.stepNo = this.moves.length;
      if (move.move === "say") {
        const r = await this.say(move.text, { to: move.to, cut: this.cutter() });
        if (r.result && r.result.cut) await this.afterCut(r.result.cut, 0);
      } else if (move.move === "pick") {
        const r = await this.pick(move.seat, { cut: this.cutter() });
        if (r.result && r.result.cut) await this.afterCut(r.result.cut, 0);
      } else if (move.move === "search") {
        searchesLeft--;
        await this.search(move.text);
      }
      turnsLeft -= Math.max(1, used() - before);
    }
    this.stepNo = null;
    if (turnsLeft <= 0) this.anomaly(`回合用完（${P.max_turns}），沒有等到作者說結束`);
  }

  // ── the end ───────────────────────────────────────────

  /** No seat asking and no event for the quiet time (at most `settle_max_s`). */
  async closing() {
    const quiet = this.limits.settle_quiet_s * 1000;
    const max = this.limits.settle_max_s * 1000;
    this.log(`等背後靈做完（沒有座位在查、${this.limits.settle_quiet_s} 秒沒有新事件，最多 ${this.limits.settle_max_s} 秒）`);
    const ok = await this.room.until(() => this.room.asking().length === 0 && this.room.turn === null && now() - this.room.lastEnvelope >= quiet, max);
    if (!ok) this.anomaly(`收尾等了 ${this.limits.settle_max_s} 秒還沒安靜下來（還在查：${this.room.asking().map((s) => this.seatName(s)).join("、") || "沒有"}；輪到：${this.room.turn ? this.seatName(this.room.turn) : "作者"}）`);
  }

  async finish() {
    await Promise.allSettled(this.pendingChecks);
    let view = null, minutes = "";
    if (this.meeting) {
      try { view = (await this.api.get(`/api/meetings/${this.id}`)).body; } catch (e) { this.anomaly(`最後讀不到會議：${e.message}`); }
      try { minutes = (await this.api.get(`/api/meetings/${this.id}/minutes.md`, "text")).body; } catch (e) { this.anomaly(`讀不到會議記錄：${e.message}`); }
      if (this.jobId) {
        try { this.job = (await this.api.get(`/api/jobs/${this.jobId}`)).body; this.watchJob(this.job, now()); } catch (e) { this.anomaly(`讀不到會前閱讀的工作：${e.message}`); }
      }
    }
    await sleep(200);
    if (this.follower) await this.follower.stop();
    const runMs = now() - this.startedMs;
    let onDisk = null;
    if (this.args.data && this.meeting) onDisk = readQueries(join(this.args.data, "meetings", this.id, "queries.jsonl"), (m) => this.anomaly(m));

    const events = this.room ? this.room.events : [];
    // times in the outputs are ms since the run started
    const metrics = analyze({
      events: events.map((e) => ({ ...e, t: e.t - this.startedMs })),
      actions: this.actions.map((a) => ({ ...a, t_post: a.t_post - this.startedMs, t_resp: a.t_resp - this.startedMs, t_settled: a.t_settled - this.startedMs })),
      seats: this.meeting?.seats ?? [], initialStatuses: this.initialStatuses ?? [], finalView: view, job: this.job, jobWatch: relative(this.jobWatch, this.startedMs),
      notes: (this.room?.notes ?? []).map((n) => ({ ...n, t: n.t - this.startedMs })), runMs, queriesOnDisk: onDisk,
      authorCalls: this.model ? this.model.calls : [], cutChecks: this.cutChecks.map((c) => ({ ...c, t_ms: c.t_ms - this.startedMs })),
    });
    const meta = {
      scenario: this.sc.name, base: this.args.base, meeting: this.meeting?.id ?? null,
      meetingKind: !this.meeting ? "—" : this.meeting.topic?.app === "lc" ? "沒有文件" : `論文 ${this.meeting.topic?.doc ?? ""}`,
      started: this.started.toISOString(), author: this.persona ? `persona（作者模型：${this.args.authorCmd}）` : "script（固定的步驟）",
      stopped: this.stopped, anomalies: this.anomalies,
    };
    metrics.meta = { ...meta, files: this.sc.meeting.files.map((f) => f.replace(/^.*\//, "")), exit: this.stopped ? 2 : 0 };
    metrics.actions = this.actions.map((a) => ({ ...a, t_post: round1(a.t_post - this.startedMs), t_resp: round1(a.t_resp - this.startedMs), t_settled: round1(a.t_settled - this.startedMs) }));
    metrics.persona_moves = this.moves.map((m) => ({ ...m, t_ms: m.t_ms - Math.round(this.startedMs) }));
    metrics.request_log = "requests.jsonl";
    const rel = events.map((e) => ({ ...e, t: e.t - this.startedMs }));
    writeFileSync(this.file("metrics.json"), JSON.stringify(metrics, null, 2));
    writeFileSync(this.file("report.md"), renderReport(metrics, { ...meta, moves: metrics.persona_moves }) + "\n");
    writeFileSync(this.file("transcript.md"), transcriptMarkdown({ events: rel, seats: this.meeting?.seats ?? [], minutes, title: this.sc.name, meta: [`情境：${this.sc.name}`, `開始：${this.started.toISOString()}`, `時間是從跑起來算的，+mm:ss`] }));
    writeFileSync(this.file("minutes.md"), minutes || "");
    if (view) writeFileSync(this.file("view.json"), JSON.stringify(view, null, 2));
    if (this.job) writeFileSync(this.file("job.json"), JSON.stringify(this.job, null, 2));
    this.metrics = metrics;
    this.log(`結果寫在 ${this.out}`);
  }
}

const round1 = (x) => (Number.isFinite(x) ? Math.round(x * 10) / 10 : null);

function relative(watch, t0) {
  const out = {};
  for (const [k, v] of Object.entries(watch)) {
    if (k === "_resumed") { out[k] = v; continue; }
    out[k] = Object.fromEntries(Object.entries(v).map(([s, t]) => [s, round1(t - t0)]));
  }
  return out;
}

/** `queries.jsonl` of the meeting folder: the last line of an id counts. */
export function readQueries(path, warn = () => {}) {
  let text;
  try { text = readFileSync(path, "utf8"); } catch { warn(`讀不到 ${path}（--data 要指到伺服器的資料夾）`); return null; }
  const by = new Map();
  for (const line of text.split("\n")) {
    if (!line.trim()) continue;
    try { const q = JSON.parse(line); by.set(q.id, q); } catch { warn(`queries.jsonl 有一行讀不懂`); }
  }
  return [...by.values()];
}
