// The pushed event stream of a meeting, read with `fetch` and a reader (no EventSource), kept
// open for the whole run and opened again from the last `seq` after a break, the way
// `web/api.js` (`LC.events`) does. Wire: docs/l-council.md §5.3, `crates/server/src/events.rs`.

import { sleep } from "./util.mjs";

/** Server-Sent Events frames out of text chunks. `push(text)` returns the frames it completed. */
export class SseParser {
  constructor() { this.buf = ""; }

  push(text) {
    this.buf += text.replace(/\r\n?/g, "\n");
    const frames = [];
    for (let at = this.buf.indexOf("\n\n"); at >= 0; at = this.buf.indexOf("\n\n")) {
      const raw = this.buf.slice(0, at);
      this.buf = this.buf.slice(at + 2);
      const frame = { id: null, event: "message", data: "", comment: false };
      const data = [];
      for (const line of raw.split("\n")) {
        if (line === "") continue;
        if (line.startsWith(":")) { frame.comment = true; continue; }
        const colon = line.indexOf(":");
        const field = colon < 0 ? line : line.slice(0, colon);
        const value = colon < 0 ? "" : line.slice(colon + 1).replace(/^ /, "");
        if (field === "id") frame.id = value;
        else if (field === "event") frame.event = value;
        else if (field === "data") data.push(value);
      }
      frame.data = data.join("\n");
      frames.push(frame);
    }
    return frames;
  }
}

/**
 * Follows `GET {base}/api/meetings/{id}/events?after=N`.
 *
 * - `onEnvelope(env, recvMs)` gets each envelope once, in order (a repeat after a reconnect is
 *   dropped by `seq`).
 * - `onNote(state, detail)` says what the connection does: connecting, open, reconnecting, gap
 *   (a `seq` skipped ahead), bad (a frame that could not be read), reload, closed.
 * - The server's notice with `seq` 0 (the page and the meeting no longer match) calls
 *   `reload()`, which must answer the `last_event` of the meeting read again; the stream then
 *   goes on from there.
 * - A connection that gives no byte (not even a keep-alive comment, every 15 s) for
 *   `silentMs` is closed and opened again.
 *
 * Returns `{ stop(), last() }`.
 */
export function followEvents({ base, id, after, onEnvelope, onNote, reload, delay = 500, maxDelay = 8000, silentMs = 45000, fetchImpl = fetch }) {
  const origin = String(base).replace(/\/+$/, "");
  let last = Number.isFinite(after) ? after : 0;
  let stopped = false, ctrl = null, failures = 0;

  const note = (state, detail) => { try { onNote?.(state, detail); } catch { /* a note must not stop the stream */ } };

  async function once() {
    ctrl = new AbortController();
    const mine = ctrl;
    note("connecting", `after=${last}`);
    const res = await fetchImpl(`${origin}/api/meetings/${encodeURIComponent(id)}/events?after=${last}`, { headers: { accept: "text/event-stream" }, signal: mine.signal });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    note("open");
    const reader = res.body.getReader();
    const decoder = new TextDecoder();
    const parser = new SseParser();
    let heard = Date.now();
    const watchdog = setInterval(() => { if (Date.now() - heard > silentMs) mine.abort(new Error("no bytes")); }, 5000);
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) return;
        heard = Date.now();
        for (const frame of parser.push(decoder.decode(value, { stream: true }))) {
          if (frame.comment && !frame.data) continue;
          let env = null;
          try { env = JSON.parse(frame.data); } catch { /* reported below */ }
          if (!env || typeof env !== "object" || !Number.isFinite(env.seq)) { note("bad", String(frame.data).slice(0, 200)); continue; }
          const recv = Date.now();
          if (env.seq === 0) {
            // the notice that the numbers do not fit: read the meeting again, go on from its last event
            note("reload", env.message || "");
            last = await reload();
            return;
          }
          if (env.seq <= last) continue;
          if (env.seq > last + 1) note("gap", `${last} -> ${env.seq}`);
          last = env.seq;
          failures = 0;
          onEnvelope(env, recv);
        }
      }
    } finally {
      clearInterval(watchdog);
      try { await reader.cancel(); } catch { /* already closed */ }
    }
  }

  const running = (async () => {
    while (!stopped) {
      try {
        await once();
      } catch (e) {
        if (stopped) break;
        note("error", String(e && e.message ? e.message : e));
      }
      if (stopped) break;
      note("reconnecting");
      await sleep(Math.min(maxDelay, delay * 2 ** failures));
      failures++;
    }
    note("closed");
  })();

  return {
    last: () => last,
    async stop() {
      stopped = true;
      try { ctrl?.abort(); } catch { /* already aborted */ }
      await running.catch(() => {});
    },
  };
}
