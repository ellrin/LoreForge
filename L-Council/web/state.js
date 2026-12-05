// L-Council: the state of the room and how each pushed event changes it. No pixels: this file
// draws nothing and touches no DOM. It works as a plain <script> (adds to `window.LC`) and in node
// (`require("./state.js")`, for the tests). The shapes are lc-core `types.rs` (MeetingView,
// Envelope, Event, Screen, Shown, SeatStatus, Hand, Parked, Proposal, Minutes).
//
//   LC.initial(view)           → state: { meeting, log, turn, hands, statuses, screen, view, parked,
//                                 proposals, minutes, warnings, lastSeq, speech, notice,
//                                 needsReload }
//   LC.apply(state, envelope)  → the next state (a new object; the input is never changed)
//   LC.seats(state, now)       → [{ id, name, kind, field, speaking, line, link, asking, updated }]
//   LC.speech(state)           → { seat, name, text, complete, speaking } | null
//   LC.screens(state)          → { main, second }: what each screen shows, resolved (null = none)
//   LC.counts(state)           → { parked, minutes, proposals }
//   LC.reveal(text, spoken)    → the part of a speech to show when the voice has said `spoken`
//   LC.ago(iso, now)           → 「剛剛」 · 「3 分」 · 「2 時」 · 「1 天」 · "" (never)
"use strict";
(function (root) {
  const EMPTY_MINUTES = { items: [], contradictions: [], upto: 0 };
  const AUTHOR = "author";

  // ── the state ──────────────────────────────────────────────────

  /** The state of the room from a `MeetingView` (`GET /api/meetings/{id}`). */
  function initial(view) {
    return {
      meeting: view.meeting,
      log: view.log || [],
      turn: view.turn ?? null,
      hands: view.hands || [],
      statuses: view.statuses || [],
      screen: view.screen || { main: null, second: null },
      // What the author was looking at when the meeting was last open (`View`), or null: where the
      // projection opens. The page does not follow it afterwards (it is the one that reports it).
      view: view.view || null,
      parked: view.parked || [],
      proposals: view.proposals || [],
      minutes: view.minutes || EMPTY_MINUTES,
      warnings: view.warnings || [],
      lastSeq: view.last_event ?? 0,
      // The speech in progress: { seat, text, complete } or null.
      speech: null,
      // The last `error` event: { seq, at, seat, message, action } or null.
      notice: null,
      // Set when an event was missed (a gap in `seq`): the page loads the meeting again.
      needsReload: false,
    };
  }

  // What the box shows as a speech. A search answer is one only when the author asked for it: the
  // answer to a seat's own lookup (`to` = that seat) comes back as the seat's raised hand, and must
  // not take the box from what he is reading.
  const isSpeech = (u) => u && u.seat !== AUTHOR && (u.kind === "say" || (u.kind === "answer" && (!u.to || u.to === AUTHOR)));

  // A kind of event → what it needs to be readable, and the part of the state it returns.
  // A handler gets (state, envelope) and returns only the fields it changes.
  const KINDS = {
    turn: {
      ok: () => true,
      // A seat that starts to speak clears the speech shown, its own cut-off one too (its new
      // words must not be added to the old ones); the author's turn keeps it to be read.
      run(s, e) {
        const seat = e.seat ?? null;
        return seat === null ? { turn: seat } : { turn: seat, speech: null };
      },
    },
    delta: {
      ok: (e) => typeof e.seat === "string" && typeof e.text === "string",
      // The speech grows; a delta of another seat (or after a complete speech) starts a new one.
      run(s, e) {
        const cur = s.speech;
        if (cur && cur.seat === e.seat && !cur.complete) return { speech: { seat: cur.seat, text: cur.text + e.text, complete: false } };
        return { speech: { seat: e.seat, text: e.text, complete: false } };
      },
    },
    said: {
      ok: (e) => e.utterance && typeof e.utterance === "object" && typeof e.utterance.seat === "string",
      run(s, e) {
        const u = e.utterance;
        const out = {};
        if (!(u.seq > 0 && s.log.some((x) => x.seq === u.seq))) out.log = [...s.log, u];
        // The speech of that seat becomes the whole text, marked complete. Another seat's speech
        // that is still going on is not cut by it.
        const cur = s.speech;
        if (isSpeech(u) && (!cur || cur.complete || cur.seat === u.seat)) out.speech = { seat: u.seat, text: u.text, complete: true };
        return out;
      },
    },
    hand: { ok: (e) => Array.isArray(e.hands), run: (s, e) => ({ hands: e.hands }) },
    status: {
      ok: (e) => e.status && typeof e.status.seat === "string",
      run(s, e) {
        const at = s.statuses.findIndex((x) => x.seat === e.status.seat);
        const statuses = s.statuses.slice();
        if (at < 0) statuses.push(e.status); else statuses[at] = e.status;
        return { statuses };
      },
    },
    screen: { ok: (e) => e.screen && typeof e.screen === "object", run: (s, e) => ({ screen: e.screen }) },
    parked: { ok: (e) => Array.isArray(e.parked), run: (s, e) => ({ parked: e.parked }) },
    proposal: {
      ok: (e) => e.proposal && typeof e.proposal.id === "string",
      run(s, e) {
        const at = s.proposals.findIndex((x) => x.id === e.proposal.id);
        const proposals = s.proposals.slice();
        if (at < 0) proposals.push(e.proposal); else proposals[at] = e.proposal;
        return { proposals };
      },
    },
    minute: { ok: (e) => e.minutes && typeof e.minutes === "object", run: (s, e) => ({ minutes: e.minutes }) },
    error: {
      ok: (e) => typeof e.message === "string",
      run: (s, e) => ({ notice: { seq: e.seq, at: e.at ?? "", seat: e.seat ?? null, message: e.message, action: e.action ?? "" } }),
    },
  };

  /** The state with one more line in its warnings (the same line is not added twice). */
  function warn(s, text) {
    return s.warnings.includes(text) ? s : { ...s, warnings: [...s.warnings, text] };
  }

  /**
   * The next state after one pushed envelope. A `seq` that was already seen changes nothing (the
   * same state comes back); a `seq` that skips ahead is applied and sets `needsReload`. An event
   * the page cannot read is not dropped silently: it goes to `warnings`.
   */
  function apply(state, env) {
    if (!env || typeof env !== "object" || !Number.isFinite(env.seq)) return warn(state, "收到格式不對的事件");
    if (env.seq <= state.lastSeq) return state;
    let next = { ...state, lastSeq: env.seq };
    if (env.seq > state.lastSeq + 1) next.needsReload = true;
    const kind = KINDS[env.type];
    if (!kind) return warn(next, `不認得的事件：${env.type}`);
    if (!kind.ok(env)) return warn(next, `格式不對的事件：${env.type}`);
    return { ...next, ...kind.run(state, env) };
  }

  // ── selectors ──────────────────────────────────────────────────

  const nowMs = (now) => (now === undefined || now === null ? Date.now() : typeof now === "number" ? now : now instanceof Date ? now.getTime() : Date.parse(now));

  /** How long ago (`iso`, RFC 3339) as a short label: 剛剛 under a minute, 3 分, 2 時, 1 天; "" for never. */
  function ago(iso, now) {
    if (!iso) return "";
    const t = Date.parse(iso);
    const n = nowMs(now);
    if (!Number.isFinite(t) || !Number.isFinite(n)) return "";
    const s = Math.max(0, (n - t) / 1000);
    if (s < 60) return "剛剛";
    const m = Math.floor(s / 60);
    if (m < 60) return `${m} 分`;
    const h = Math.floor(m / 60);
    if (h < 24) return `${h} 時`;
    return `${Math.floor(h / 24)} 天`;
  }

  /** The name shown for a seat id (the author is 作者). */
  function nameOf(state, id) {
    if (id === AUTHOR) return "作者";
    const seat = state.meeting.seats.find((x) => x.id === id);
    return seat ? seat.role.name : id;
  }

  /**
   * One entry per seat in table order. `line` is the raised hand's line (null = not raised);
   * `link` / `asking` / `updated` only for a seat that has a status (`link` null otherwise;
   * `updated` is "" when its knowledge never grew).
   */
  function seats(state, now) {
    return state.meeting.seats.map((seat) => {
      const hand = state.hands.find((h) => h.seat === seat.id);
      const st = state.statuses.find((x) => x.seat === seat.id);
      return {
        id: seat.id,
        name: seat.role.name,
        kind: seat.role.kind,
        field: seat.field || "",
        speaking: state.turn === seat.id,
        line: hand ? hand.line : null,
        link: st ? st.link : null,
        asking: st ? !!st.asking : false,
        updated: st ? ago(st.updated, now) : "",
      };
    });
  }

  /**
   * Who is speaking and what they have said so far. The speech in progress when there is one;
   * else the seat whose turn it is (nothing said yet); else the last speech of the log.
   * `complete` is false while it grows; `speaking` is true while it is that seat's turn.
   */
  function speech(state) {
    const sp = state.speech;
    if (sp) return { seat: sp.seat, name: nameOf(state, sp.seat), text: sp.text, complete: sp.complete, speaking: state.turn === sp.seat };
    if (state.turn) return { seat: state.turn, name: nameOf(state, state.turn), text: "", complete: false, speaking: true };
    for (let i = state.log.length - 1; i >= 0; i--) {
      const u = state.log[i];
      if (isSpeech(u)) return { seat: u.seat, name: nameOf(state, u.seat), text: u.text, complete: true, speaking: false };
    }
    return null;
  }

  /** What one screen shows, with the proposal or the term it names looked up (null when it is not there). */
  function resolve(state, shown) {
    if (!shown) return null;
    if (shown.kind === "proposal") return { ...shown, proposal: state.proposals.find((p) => p.id === shown.id) || null };
    if (shown.kind === "card") {
      const parked = state.parked.find((p) => p.term === shown.term) || null;
      return { ...shown, parked, draft: parked && parked.draft ? parked.draft : null };
    }
    return { ...shown };
  }

  /** The main screen and the second one, resolved; either is null when absent. */
  function screens(state) {
    return { main: resolve(state, state.screen.main), second: resolve(state, state.screen.second) };
  }

  /** Parked terms waiting for the author, minute items, proposals waiting for 同意／不要. */
  function counts(state) {
    return {
      parked: state.parked.filter((p) => p.state === "waiting").length,
      minutes: state.minutes.items.length,
      proposals: state.proposals.filter((p) => p.state === "open").length,
    };
  }

  // ── words in step with the voice ───────────────────────────────

  const graphemes = typeof Intl !== "undefined" && Intl.Segmenter ? new Intl.Segmenter(undefined, { granularity: "grapheme" }) : null;

  /**
   * The part of `text` to show when the voice has said `spoken` units of it (UTF-16 units, what a
   * JS string counts and what the voice's word events give). It never ends inside a character
   * (a surrogate pair, or a letter with its marks): the cut moves forward to the end of that
   * character. `spoken` null or not a number (the switch is off, there is no voice): all of it.
   */
  function reveal(text, spoken) {
    text = text ?? "";
    if (typeof spoken !== "number" || Number.isNaN(spoken)) return text;
    let n = Math.floor(spoken);
    if (n <= 0) return "";
    if (n >= text.length) return text;
    if (/[\ud800-\udbff]/.test(text[n - 1]) && /[\udc00-\udfff]/.test(text[n])) n++;
    if (graphemes) {
      for (const g of graphemes.segment(text)) {
        const end = g.index + g.segment.length;
        if (end >= n) { n = end; break; }
      }
    }
    return text.slice(0, n);
  }

  const exported = { initial, apply, seats, speech, screens, counts, reveal, ago };
  if (typeof module !== "undefined" && module.exports) module.exports = exported;
  else root.LC = Object.assign(root.LC || {}, exported);
})(typeof window !== "undefined" ? window : globalThis);
