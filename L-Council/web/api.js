// L-Council: the calls to the server and the pushed event stream. No DOM, no state of its own
// beyond the position in the stream. A plain <script> (adds to `window.LC`) and loadable in node
// (`require("./api.js")`, for the tests). Routes: docs/l-council.md §5.3, lc-server `lib.rs`.
//
//   const api = LC.api(fetch, base)       base: "" (same origin) or "http://127.0.0.1:1234"
//   api.topics()                          GET  /api/topics
//   api.suggest(topic, purpose, contents?)   POST /api/suggest     topic: a paper of L-Paper, or null (no document)
//   api.roles()                           GET  /api/roles
//   api.pickFiles()                       POST /api/shell/dialog   the native dialog: { paths } (501 without the desktop)
//   api.addContents(paths)                POST /api/contents       { contents: [Content] }, one per path
//   api.content(id, cid)                  GET  …/contents/{cid}    { content, text }
//   api.createMeeting({ scene, topic?, purpose, contents?, experts, clouds? })   POST /api/meetings
//                                         experts: [{ name, field, cloud? }], clouds: { <seat id>: { model, effort } };
//                                         no topic = a meeting without a document (its 議題 is `purpose`)
//   api.meetings()                        GET  /api/meetings
//   api.view(id)                          GET  /api/meetings/{id}
//   api.say(id, text, to?)                POST …/say
//   api.pick(id, seat)                    POST …/hands/{seat}
//   api.interrupt(id)                     POST …/interrupt
//   api.paper(id)                         GET  …/paper             the whole paper, a list of blocks per section
//   api.look(id, view)                    POST …/view              what the author sees: { file, first, last, current }
//   api.search(id, question)              POST …/search
//   api.decideProposal(id, pid, action)   POST …/proposals/{pid}   agree | reject | undo
//   api.parked(id, term, action)          POST …/parked/{term}     draft | save | drop
//   api.aloud() / api.setAloud(on)        GET / PUT /api/aloud
//   api.job(id, { wait, after }?)         GET  /api/jobs/{id}
//   api.resumeJob(id)                     POST /api/jobs/{id}/resume
// Each call returns the parsed JSON (null for a 204). A request that is not ok throws an `Error`
// whose `message` is the server's `error` text and whose `status` is the HTTP status (0 when the
// server could not be reached at all).
//
//   const stop = LC.events(makeSource, base, id, after, onEnvelope, onState, opts?)
//     makeSource(url) → an EventSource (or a fake one in tests); `after` = the `last_event` of the
//     view. Every envelope goes to onEnvelope(envelope) in the order it came; the page's `apply`
//     drops repeats. After a broken connection the stream is opened again from the last `seq`
//     delivered (`?after=`). onState(state, detail): "connecting" | "open" | "reconnecting" |
//     "bad" (a frame that could not be read; detail says so) | "closed". `stop()` closes it.
//     opts: { delay: 500, maxDelay: 8000, setTimeout, clearTimeout } (a retry waits `delay`,
//     twice as long after each failure in a row, up to `maxDelay`).
"use strict";
(function (root) {
  const clean = (base) => String(base || "").replace(/\/+$/, "");
  const e = encodeURIComponent;

  function api(fetchFn, base) {
    const origin = clean(base);

    async function call(method, path, body, opts) {
      const init = { method };
      if (body !== undefined) { init.headers = { "content-type": "application/json" }; init.body = JSON.stringify(body); }
      if (opts?.signal) init.signal = opts.signal;
      let res;
      try {
        res = await fetchFn(origin + path, init);
      } catch (cause) {
        if (cause && (cause.name === "AbortError" || opts?.signal?.aborted)) throw cause;
        const err = new Error("連不上 L-Council，請確認它還開著");
        err.status = 0;
        err.cause = cause;
        throw err;
      }
      if (!res.ok) {
        let message = "";
        try { message = (await res.json()).error; } catch { /* not JSON */ }
        const err = new Error(typeof message === "string" && message ? message : res.statusText || `伺服器回了 ${res.status}`);
        err.status = res.status;
        throw err;
      }
      return res.status === 204 ? null : res.json();
    }
    const get = (path, opts) => call("GET", path, undefined, opts);
    const post = (path, body = {}, opts) => call("POST", path, body, opts);
    const meeting = (id) => `/api/meetings/${e(id)}`;

    return {
      // setting up
      topics: () => get("/api/topics"),
      suggest: (topic, purpose, contents, opts) => post("/api/suggest", {
        ...(topic ? { topic } : {}),
        purpose,
        ...(contents && contents.length ? { contents } : {}),
        ...(opts?.readContents ? { read_contents: true } : {}),
        ...(opts?.project ? { project: opts.project } : {}),
      }, opts?.signal ? { signal: opts.signal } : undefined),
      portraits: () => get("/api/portraits"),
      addPortrait: (data_url) => post("/api/portraits", { data_url }),
      removePortrait: (id) => call("DELETE", "/api/portraits/" + e(id)),
      roles: () => get("/api/roles"),
      pickFiles: () => post("/api/shell/dialog", { kind: "files" }),
      pickFolder: () => post("/api/shell/dialog", { kind: "folder" }),
      scanFolder: (path) => post("/api/folder", { path }),
      addContents: (paths) => post("/api/contents", { paths }),
      content: (id, cid) => get(`${meeting(id)}/contents/${e(cid)}`),
      createMeeting: ({ scene, topic, purpose, contents, experts, clouds }) => post("/api/meetings", {
        scene, ...(topic ? { topic } : {}), purpose, ...(contents && contents.length ? { contents } : {}), experts,
        ...(clouds && Object.keys(clouds).length ? { clouds } : {}),
      }),
      // the meeting
      meetings: () => get("/api/meetings"),
      view: (id) => get(meeting(id)),
      deleteMeeting: (id) => call("DELETE", meeting(id)),
      say: (id, text, to) => post(`${meeting(id)}/say`, to ? { text, to } : { text }),
      pick: (id, seat) => post(`${meeting(id)}/hands/${e(seat)}`),
      interrupt: (id) => post(`${meeting(id)}/interrupt`),
      paper: (id) => get(`${meeting(id)}/paper`),
      /** The author scrolled the projected paper: `{file, first, last, current}` (places in the section). */
      look: (id, v) => post(`${meeting(id)}/view`, { file: v.file, first: v.first, last: v.last, current: v.current }),
      search: (id, question) => post(`${meeting(id)}/search`, { question }),
      decideProposal: (id, pid, action) => post(`${meeting(id)}/proposals/${e(pid)}`, { action }),
      parked: (id, term, action) => post(`${meeting(id)}/parked/${e(term)}`, { action }),
      setSeatCloud: (id, seat, cloud) => call("PUT", `${meeting(id)}/seats/${e(seat)}/cloud`, cloud),
      setSeatPicture: (id, seat, data_url) => post(`${meeting(id)}/seats/${e(seat)}/picture`, { data_url }),
      share: (id, body) => post(`${meeting(id)}/share`, body),
      references: (id) => get(`${meeting(id)}/references`),
      // what the meeting settled, and writing it into a piece of research
      decisions: (id) => get(`${meeting(id)}/decisions`),
      research: () => get("/api/research"),
      toResearch: (id, pid, items) => post(`${meeting(id)}/research`, { pid, items }),
      // the 「出聲」 switch
      aloud: () => get("/api/aloud"),
      setAloud: (on) => call("PUT", "/api/aloud", { on: !!on }),
      // 會前閱讀's progress; a long poll when `wait` (seconds) is given
      job(id, { wait, after } = {}) {
        const q = [];
        if (wait != null) q.push(`wait=${e(wait)}`);
        if (after != null) q.push(`after=${e(after)}`);
        return get(`/api/jobs/${e(id)}${q.length ? "?" + q.join("&") : ""}`);
      },
      // 繼續 a reading that stopped or failed
      resumeJob: (id) => post(`/api/jobs/${e(id)}/resume`),
      // inline Echo companion popover
      echoChat: (body) => post("/api/echo/chat", body),
    };
  }

  // The names of the events the server sends (`event:` = the type of the envelope).
  const TYPES = ["turn", "delta", "said", "hand", "status", "screen", "parked", "proposal", "minute", "error"];

  function events(makeSource, base, id, after, onEnvelope, onState, opts = {}) {
    const url = (from) => `${clean(base)}/api/meetings/${e(id)}/events?after=${from}`;
    const wait = opts.setTimeout || ((f, ms) => setTimeout(f, ms));
    const unwait = opts.clearTimeout || ((t) => clearTimeout(t));
    const first = opts.delay ?? 500;
    const longest = opts.maxDelay ?? 8000;
    const note = (state, detail) => { if (onState) onState(state, detail); };

    let last = Number.isFinite(after) ? after : 0;   // the highest seq handed over
    let src = null, timer = null, closed = false, failures = 0;

    function open() {
      const mine = makeSource(url(last));
      src = mine;
      const live = () => !closed && src === mine;
      const take = (ev) => {
        if (!live()) return;
        let env = null;
        try { env = JSON.parse(ev.data); } catch { /* reported below */ }
        if (!env || typeof env !== "object" || !Number.isFinite(env.seq)) return note("bad", "收到讀不懂的事件");
        failures = 0;
        if (env.seq > last) last = env.seq;
        onEnvelope(env);
      };
      mine.addEventListener("open", () => { if (live()) { failures = 0; note("open"); } });
      for (const type of TYPES) {
        // `error` is both an event of the server (with data) and the connection's own failure
        mine.addEventListener(type, type === "error" ? (ev) => (ev && typeof ev.data === "string" ? take(ev) : broke(mine)) : take);
      }
      mine.addEventListener("message", take);
    }

    /** The connection broke: close it and open it again from the last seq delivered. */
    function broke(which) {
      if (closed || src !== which) return;
      src = null;
      try { which.close(); } catch { /* already closed */ }
      note("reconnecting");
      retry();
    }

    function retry() {
      const ms = Math.min(longest, first * 2 ** failures);
      failures++;
      timer = wait(() => {
        timer = null;
        if (closed) return;
        try { open(); } catch (err) { note("reconnecting", String(err && err.message ? err.message : err)); retry(); }
      }, ms);
    }

    note("connecting");
    open();
    return function stop() {
      if (closed) return;
      closed = true;
      if (timer !== null) { unwait(timer); timer = null; }
      const s = src; src = null;
      if (s) { try { s.close(); } catch { /* already closed */ } }
      note("closed");
    };
  }

  const exported = { api, events };
  if (typeof module !== "undefined" && module.exports) module.exports = exported;
  else root.LC = Object.assign(root.LC || {}, exported);
})(typeof window !== "undefined" ? window : globalThis);
