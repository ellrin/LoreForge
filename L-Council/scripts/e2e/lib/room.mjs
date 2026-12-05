// What the driver knows of the room: the HTTP calls, every pushed envelope with the time it was
// received, and the state the page would have (whose turn, which hands, each seat's status, the
// speech in progress). The state follows `web/state.js`; this file draws nothing.

import { appendFileSync } from "node:fs";
import { countChars } from "./util.mjs";

const T0 = performance.now();
/** Milliseconds since this process started (monotonic; all offsets in the outputs are this). */
export const now = () => performance.now() - T0;

export class ApiError extends Error {
  constructor(message, status, body) { super(message); this.status = status; this.body = body; }
}

/** The calls of `web/api.js`, with the time each took; every call goes to `log(entry)`. */
export class Api {
  constructor(base, log = () => {}) {
    this.base = String(base).replace(/\/+$/, "");
    this.log = log;
  }

  /** `want`: "json" (default) or "text". Resolves `{ status, body, t_send, t_recv }`. */
  async call(method, path, body, want = "json") {
    const init = { method, headers: {} };
    if (body !== undefined) { init.headers["content-type"] = "application/json"; init.body = JSON.stringify(body); }
    const t_send = now();
    const entry = { method, path, body: body ?? null, t_send: Math.round(t_send), recv_ms: Date.now() };
    let res;
    try {
      res = await fetch(this.base + path, init);
    } catch (cause) {
      this.log({ ...entry, status: 0, ms: Math.round(now() - t_send), error: String(cause && cause.message ? cause.message : cause) });
      throw new ApiError(`連不上 ${this.base}（${cause && cause.message ? cause.message : cause}）`, 0, null);
    }
    const raw = await res.text();
    const t_recv = now();
    let parsed = null;
    if (want === "text" && res.ok) parsed = raw;
    else { try { parsed = raw ? JSON.parse(raw) : null; } catch { parsed = raw; } }
    this.log({ ...entry, status: res.status, ms: Math.round(t_recv - t_send), error: res.ok ? undefined : (parsed && parsed.error) || raw.slice(0, 200) });
    if (!res.ok) throw new ApiError((parsed && parsed.error) || res.statusText || `HTTP ${res.status}`, res.status, parsed);
    return { status: res.status, body: parsed, t_send, t_recv };
  }

  get(path, want) { return this.call("GET", path, undefined, want); }
  post(path, body = {}) { return this.call("POST", path, body); }
}

/** The envelopes of one meeting in the order they came, and the room as they leave it. */
export class Room {
  /** `sinkPath`: events.jsonl, one line appended per envelope and per stream note. */
  constructor({ sinkPath = null, origin = 0, seats = [], statuses = [], turn = null, hands = [] } = {}) {
    this.origin = origin;       // the `t_ms` written to the sink counts from here (the start of the run)
    this.events = [];          // { t, recv, env }
    this.notes = [];           // { t, recv, state, detail } the stream's own state changes
    this.sinkPath = sinkPath;
    this.waiters = new Set();
    this.seats = seats;
    this.turn = turn;
    this.hands = hands;
    this.statuses = new Map(statuses.map((s) => [s.seat, s]));
    this.speech = null;        // { seat, text, chars, start, firstDelta, lastDelta }
    this.lastEnvelope = now();
    this.lastError = null;
  }

  /** The room as a freshly read `MeetingView` has it (after the stream asked for a reload). */
  resync(view) {
    this.turn = view.turn ?? null;
    this.hands = view.hands || [];
    this.statuses = new Map((view.statuses || []).map((s) => [s.seat, s]));
    this.speech = null;
  }

  write(line) {
    if (this.sinkPath) appendFileSync(this.sinkPath, JSON.stringify(line) + "\n");
  }

  note(state, detail) {
    const entry = { t: Math.round(now() * 10) / 10, recv: Date.now(), state, detail: detail ?? "" };
    this.notes.push(entry);
    this.write({ recv_ms: entry.recv, t_ms: Math.round((entry.t - this.origin) * 10) / 10, stream: state, detail: entry.detail });
  }

  push(env, recv = Date.now()) {
    const t = Math.round(now() * 10) / 10;
    this.events.push({ t, recv, env });
    this.write({ recv_ms: recv, t_ms: Math.round((t - this.origin) * 10) / 10, env });
    this.lastEnvelope = t;
    switch (env.type) {
      case "turn":
        this.turn = env.seat ?? null;
        this.speech = this.turn ? { seat: this.turn, text: "", chars: 0, start: t, firstDelta: null, lastDelta: null } : null;
        break;
      case "delta":
        if (!this.speech || this.speech.seat !== env.seat) this.speech = { seat: env.seat, text: "", chars: 0, start: t, firstDelta: null, lastDelta: null };
        this.speech.text += env.text || "";
        this.speech.chars = countChars(this.speech.text);
        if (this.speech.firstDelta === null) this.speech.firstDelta = t;
        this.speech.lastDelta = t;
        break;
      case "hand": this.hands = env.hands || []; break;
      case "status": if (env.status) this.statuses.set(env.status.seat, env.status); break;
      case "error": this.lastError = { t, seat: env.seat ?? null, message: env.message, action: env.action }; break;
      default: break;
    }
    for (const wake of [...this.waiters]) wake();
  }

  /** Resolves on the next envelope, or after `ms`. */
  changed(ms) {
    return new Promise((resolve) => {
      const done = () => { clearTimeout(timer); this.waiters.delete(done); resolve(); };
      const timer = setTimeout(done, ms);
      this.waiters.add(done);
    });
  }

  /** Seats whose 背後靈 has an open or running query request. */
  asking() {
    return [...this.statuses.values()].filter((s) => s.asking).map((s) => s.seat);
  }

  /**
   * Feeds every envelope from index `from` on to `step(entry, index)` until it returns something
   * other than `undefined` (that is the result); `tick()` is asked as well, about every 250 ms
   * and at each envelope, for conditions that depend on time. `WAIT_TIMEOUT` after `timeoutMs`.
   */
  async waitEvents(from, step, timeoutMs, tick = null) {
    const deadline = now() + timeoutMs;
    let i = from;
    for (;;) {
      while (i < this.events.length) {
        const r = step(this.events[i], i);
        i++;
        if (r !== undefined) return r;
      }
      if (tick) { const r = tick(); if (r !== undefined) return r; }
      const left = deadline - now();
      if (left <= 0) return WAIT_TIMEOUT;
      await this.changed(Math.min(left, 250));
    }
  }

  /** Waits until `ok()` is true (checked at each envelope and every 250 ms). */
  async until(ok, timeoutMs) {
    const r = await this.waitEvents(this.events.length, () => undefined, timeoutMs, () => (ok() ? true : undefined));
    return r === true;
  }
}

export const WAIT_TIMEOUT = Symbol("timeout");
