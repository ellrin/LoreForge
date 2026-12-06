// Measurements from what the run recorded. A pure function of the envelopes (each with the time it
// was received, ms since the run started), the author's actions (when each request was posted)
// and the first and last view of the meeting; no clock, no network. Every duration is in ms.

import { countChars, countSentences, median, worst, round } from "./util.mjs";

const AUTHOR = "author";
/** `lc-core` `SENTENCES_MIN` / `SENTENCES_MAX`: a seat says 2 to 5 sentences by default (`prompt::Length`: 1 to 2 when asked for the point, up to 10 when asked for detail); the checked range is the one the server lets through for a normal or short answer. */
export const SENTENCES = [1, 6];
/** A search answer's pages arrive in a `screen` event right after it; this long is waited for. */
const ANSWER_SCREEN_MS = 5000;

/**
 * Speeches in the order they happened. A speech opens at `turn {seat}` (or at its first `delta`)
 * and ends at the seat's `said`; one that is closed by another `turn` first was cut (by the
 * author's interrupt or a new say) and one with an `error` of its seat failed.
 */
export function extractSpeeches(events) {
  const out = [];
  let open = null;
  const blank = (seat, t_turn) => ({ seat, t_turn, t_first_delta: null, t_last_delta: null, deltas: 0, partial: "", error: null });
  const close = (t, how, text) => {
    if (!open) return;
    const finished = how === "said";
    const final = finished ? text : open.partial;
    const from = open.t_first_delta;
    const duration = from === null ? null : Math.max(0, (finished ? t : open.t_last_delta) - from);
    out.push({
      seat: open.seat, t_turn: open.t_turn, t_first_delta: from, t_last_delta: open.t_last_delta, t_end: t,
      how: open.error && !finished ? "failed" : how, error: open.error, deltas: open.deltas, text: final,
      chars: countChars(final), sentences: countSentences(final),
      duration_ms: duration, cps: duration !== null && duration >= 50 ? countChars(final) / (duration / 1000) : null,
    });
    open = null;
  };
  let lastT = 0;
  for (const { t, env } of events) {
    lastT = t;
    if (env.type === "turn") {
      if (open) close(t, "cut");
      if (env.seat) open = blank(env.seat, t);
    } else if (env.type === "delta" && env.seat && env.seat !== AUTHOR) {
      if (open && open.seat !== env.seat) close(t, "cut");
      if (!open) open = blank(env.seat, null);
      if (open.t_first_delta === null) open.t_first_delta = t;
      open.t_last_delta = t;
      open.deltas++;
      open.partial += env.text || "";
    } else if (env.type === "said" && env.utterance && env.utterance.seat !== AUTHOR && env.utterance.kind === "say") {
      if (open && open.seat !== env.utterance.seat) close(t, "cut");
      if (!open) open = blank(env.utterance.seat, null);
      close(t, "said", env.utterance.text || "");
    } else if (env.type === "error" && open && env.seat === open.seat) {
      open.error = env.message;
    }
  }
  if (open) close(lastT, "open");
  return out;
}

const nameOf = (seats, id) => (id === AUTHOR ? "作者" : seats.find((s) => s.id === id)?.role?.name || id || "");

/** Which actions' windows an event time falls in: `[t_post, next t_post)` of the posted actions. */
function windows(actions, end) {
  const posted = actions.filter((a) => Number.isFinite(a.t_post)).sort((a, b) => a.t_post - b.t_post);
  return posted.map((a, i) => ({ action: a, from: a.t_post, to: i + 1 < posted.length ? posted[i + 1].t_post : end }));
}

/** The envelopes of one kind inside a window. */
const within = (events, w, type) => events.filter((e) => e.env.type === type && e.t >= w.from && e.t < w.to);

export function analyze({ events, actions, seats, initialStatuses = [], finalView = null, job = null, jobWatch = null, notes = [], runMs = 0, queriesOnDisk = null, authorCalls = [], cutChecks = [] }) {
  const speeches = extractSpeeches(events);
  const end = Math.max(runMs, events.at(-1)?.t ?? 0) + 1;
  const wins = windows(actions, end);
  const asked = seats.filter((s) => s.role?.speaks_first).map((s) => s.id);

  // ── per author turn ────────────────────────────────────
  const turns = [];
  for (const w of wins.filter((x) => x.action.type === "say")) {
    const a = w.action;
    const mine = speeches.filter((s) => (s.t_turn ?? s.t_first_delta ?? Infinity) >= w.from && (s.t_turn ?? s.t_first_delta ?? Infinity) < w.to);
    const first = mine[0] ?? null;
    const handEvents = within(events, w, "hand").map((e) => ({ ms: e.t - a.t_post, hands: (e.env.hands || []).map((h) => ({ seat: h.seat, line: h.line })) }));
    const firstHand = handEvents.find((h) => h.hands.length);
    const firstTurn = within(events, w, "turn")[0];
    const waiting = firstHand ? firstHand.hands : [];
    let raised = [], passed = [];
    if (!a.to) {
      if (first && asked.includes(first.seat)) raised.push({ seat: first.seat, name: nameOf(seats, first.seat), line: null, spoke_first: true });
      for (const h of waiting) if (asked.includes(h.seat)) raised.push({ seat: h.seat, name: nameOf(seats, h.seat), line: h.line, spoke_first: false });
      passed = asked.filter((id) => !raised.some((r) => r.seat === id)).map((id) => ({ seat: id, name: nameOf(seats, id) }));
    }
    turns.push({
      step: a.step, who: a.who, text: a.text, to: a.to ?? null, cut_of: a.cut_of ?? null, outcome: a.outcome ?? null,
      t_post_ms: round(a.t_post, 1), post_ms: Number.isFinite(a.t_resp) ? round(a.t_resp - a.t_post, 1) : null,
      first_hand_ms: firstHand ? round(firstHand.ms, 1) : null,
      hands_back_ms: firstTurn ? round(firstTurn.t - a.t_post, 1) : null,
      hand_events: handEvents.map((h) => ({ ms: round(h.ms, 1), hands: h.hands })),
      asked: !a.to, raised, passed,
      first_speaker: first ? { seat: first.seat, name: nameOf(seats, first.seat) } : null,
      ttfw_ms: first && first.t_first_delta !== null ? round(first.t_first_delta - a.t_post, 1) : null,
      first_said_ms: first && first.how === "said" ? round(first.t_end - a.t_post, 1) : null,
      round_ms: Number.isFinite(a.t_settled) ? round(a.t_settled - a.t_post, 1) : null,
      speeches: mine.length,
    });
  }

  // ── per speech ────────────────────────────────────────
  const picks = wins.filter((x) => x.action.type === "pick").map((w) => {
    const a = w.action;
    const sp = speeches.find((s) => s.seat === a.seat && (s.t_turn ?? s.t_first_delta ?? Infinity) >= w.from && (s.t_turn ?? s.t_first_delta ?? Infinity) < w.to) ?? null;
    return {
      step: a.step, who: a.who, seat: a.seat, name: nameOf(seats, a.seat), line: a.line ?? null, outcome: a.outcome ?? null,
      t_post_ms: round(a.t_post, 1), post_ms: Number.isFinite(a.t_resp) ? round(a.t_resp - a.t_post, 1) : null,
      to_turn_ms: sp && sp.t_turn !== null ? round(sp.t_turn - a.t_post, 1) : null,
      to_first_delta_ms: sp && sp.t_first_delta !== null ? round(sp.t_first_delta - a.t_post, 1) : null,
      to_said_ms: sp && sp.how === "said" ? round(sp.t_end - a.t_post, 1) : null,
    };
  });

  const speechRows = speeches.map((s, i) => {
    const w = wins.filter((x) => s.t_turn !== null ? s.t_turn >= x.from : (s.t_first_delta ?? s.t_end) >= x.from).at(-1);
    const a = w?.action;
    const trigger = !a ? "?" : a.type === "pick" ? "點名" : a.type === "say" ? (a.to ? "對座位說" : "第一位") : a.type;
    return {
      n: i + 1, seat: s.seat, name: nameOf(seats, s.seat), trigger, how: s.how,
      t_start_ms: round(s.t_turn ?? s.t_first_delta, 1),
      turn_to_first_delta_ms: s.t_turn !== null && s.t_first_delta !== null ? round(s.t_first_delta - s.t_turn, 1) : null,
      chars: s.chars, sentences: s.sentences,
      sentences_ok: s.sentences >= SENTENCES[0] && s.sentences <= SENTENCES[1],
      deltas: s.deltas, duration_ms: round(s.duration_ms, 1), cps: round(s.cps, 1),
      text: s.text, error: s.error,
    };
  });

  // ── per seat: status changes and the 背後靈's time ────────
  const seatIds = [...new Set([...initialStatuses.map((s) => s.seat), ...events.filter((e) => e.env.type === "status").map((e) => e.env.status?.seat), ...speeches.map((s) => s.seat)])].filter(Boolean);
  const perSeat = seatIds.map((id) => {
    const initial = initialStatuses.find((s) => s.seat === id) ?? null;
    const st = events.filter((e) => e.env.type === "status" && e.env.status?.seat === id).map((e) => ({ t: e.t, ...e.env.status }));
    const timeline = st.map((s) => ({ ms: round(s.t, 1), link: s.link, updated: s.updated ?? null, asking: !!s.asking }));
    const linkChanges = [];
    let link = initial?.link ?? "ok";
    for (const s of st) if (s.link !== link) { linkChanges.push({ ms: round(s.t, 1), from: link, to: s.link }); link = s.link; }
    const spans = [];
    let askStart = initial?.asking ? 0 : null;
    for (const s of st) {
      if (s.asking && askStart === null) askStart = s.t;
      else if (!s.asking && askStart !== null) { spans.push({ start_ms: round(askStart, 1), end_ms: round(s.t, 1), ms: round(s.t - askStart, 1) }); askStart = null; }
    }
    if (askStart !== null) spans.push({ start_ms: round(askStart, 1), end_ms: null, ms: null });
    const mine = speeches.filter((s) => s.seat === id && s.how === "said");
    const ghost = mine.map((s, k) => {
      const until = mine[k + 1]?.t_turn ?? mine[k + 1]?.t_first_delta ?? Infinity;
      const before = st.filter((x) => x.t <= s.t_end).at(-1)?.updated ?? initial?.updated ?? null;
      const after = st.filter((x) => x.t > s.t_end && x.t < until);
      const changed = after.find((x) => x.updated && x.updated !== before);
      return {
        speech_end_ms: round(s.t_end, 1),
        updated_change_ms: changed ? round(changed.t - s.t_end, 1) : null,
        next_status_ms: after[0] ? round(after[0].t - s.t_end, 1) : null,
        status_events_before_next_speech: after.length,
      };
    });
    return {
      seat: id, name: nameOf(seats, id), speeches: speeches.filter((s) => s.seat === id).length,
      status_events: timeline, link_changes: linkChanges, asking_spans: spans, ghost,
    };
  });

  // ── the author's searches ────────────────────────────
  const searchId = seats.find((s) => s.role?.kind === "search")?.id ?? "search";
  const searches = wins.filter((x) => x.action.type === "search").map((w) => {
    const a = w.action;
    const answer = within(events, w, "said").find((e) => e.env.utterance?.kind === "answer");
    const screen = answer && events.find((e) => e.env.type === "screen" && e.env.screen?.second?.kind === "answer" && e.t >= answer.t && e.t <= answer.t + ANSWER_SCREEN_MS && e.env.screen.second.text === answer.env.utterance.text);
    const failure = within(events, w, "error").find((e) => e.env.seat === searchId);
    return {
      step: a.step, who: a.who, question: a.text, outcome: a.outcome ?? null,
      t_post_ms: round(a.t_post, 1), post_ms: Number.isFinite(a.t_resp) ? round(a.t_resp - a.t_post, 1) : null,
      answer_ms: answer ? round(answer.t - a.t_post, 1) : null,
      answer_chars: answer ? countChars(answer.env.utterance.text) : null,
      answer: answer ? answer.env.utterance.text : null,
      sources: screen ? (screen.env.screen.second.sources || []) : [],
      error: failure ? failure.env.message : null,
    };
  });

  // ── interrupts: how long a seat takes to stop ───────────
  const interrupts = wins.filter((x) => x.action.type === "interrupt").map((w) => {
    const a = w.action;
    const turnNull = events.find((e) => e.env.type === "turn" && !e.env.seat && e.t >= a.t_post);
    const seat = a.seat ?? null;
    // the seat's last piece after the interrupt was posted, before anybody else (or it again) has the turn
    const nextTurn = events.find((e) => e.env.type === "turn" && e.env.seat && e.t > a.t_post);
    const limit = Math.min(w.to, nextTurn ? nextTurn.t : Infinity);
    const lastDelta = events.filter((e) => e.env.type === "delta" && (!seat || e.env.seat === seat) && e.t >= a.t_post && e.t < limit).at(-1);
    return {
      step: a.step, who: a.who, seat, name: seat ? nameOf(seats, seat) : null, reason: a.reason ?? null, chars_heard: a.chars_heard ?? null,
      t_post_ms: round(a.t_post, 1), post_ms: Number.isFinite(a.t_resp) ? round(a.t_resp - a.t_post, 1) : null,
      stopped_ms: turnNull ? round(turnNull.t - a.t_post, 1) : null,
      last_delta_after_ms: lastDelta ? round(lastDelta.t - a.t_post, 1) : 0,
    };
  });

  // ── errors and warnings, word for word ───────────────────
  const errors = events.filter((e) => e.env.type === "error").map((e) => ({
    ms: round(e.t, 1), seq: e.env.seq, seat: e.env.seat ?? null, name: e.env.seat ? nameOf(seats, e.env.seat) : null, message: e.env.message, action: e.env.action,
  }));
  const streamNotes = notes.filter((n) => ["gap", "bad", "reload", "reconnecting", "error"].includes(n.state)).map((n) => ({ ms: round(n.t, 1), state: n.state, detail: n.detail }));

  // ── the job ───────────────────────────────────────
  const jobOut = job ? {
    state: job.state, error: job.error ?? null, steps: job.total ?? null, done_steps: job.doneSteps ?? null,
    counts: job.counts ?? {}, lines: job.result?.lines ?? [], result: job.result ?? null,
    stages: (job.stages || []).map((s) => ({
      id: s.id, label: s.label, state: s.state, seconds: Number.isFinite(s.ms) ? round(s.ms / 1000, 2) : null, counts: s.counts ?? {}, skipped: !!s.skipped,
      started_epoch_ms: s.started ?? null,
      seen_running_ms: jobWatch?.[s.id]?.running ?? null, seen_done_ms: jobWatch?.[s.id]?.done ?? null, seen_failed_ms: jobWatch?.[s.id]?.failed ?? null,
    })),
    resumed: !!jobWatch?._resumed,
  } : null;

  // ── the author model (persona mode) ────────────────────
  const modelMs = authorCalls.map((c) => c.ms);
  const authorModel = authorCalls.length ? {
    calls: authorCalls.length, failed: authorCalls.filter((c) => c.error).length,
    total_s: round(modelMs.reduce((x, y) => x + y, 0) / 1000, 1), median_ms: round(median(modelMs)), worst_ms: round(worst(modelMs)),
    moves: authorCalls.filter((c) => c.kind === "move").length, checks: authorCalls.filter((c) => c.kind === "cut").length,
  } : null;
  const cutting = cutChecks.length || interrupts.some((i) => i.who === "persona") ? {
    checks: cutChecks, cuts: interrupts.filter((i) => i.who === "persona" || i.reason),
    speeches_cut: speechRows.filter((s) => s.how === "cut").length,
    by_reason: Object.fromEntries([...new Set(interrupts.map((i) => i.reason).filter(Boolean))].map((r) => [r, interrupts.filter((i) => i.reason === r).length])),
  } : null;

  // ── totals ─────────────────────────────────────────
  const said = speechRows.filter((s) => s.how === "said");
  const totals = {
    wall_s: round(runMs / 1000, 1),
    author_turns: turns.length,
    speeches: said.length,
    speeches_cut: speechRows.filter((s) => s.how === "cut").length,
    speeches_failed: speechRows.filter((s) => s.how === "failed").length,
    ttfw_median_ms: round(median(turns.map((t) => t.ttfw_ms))),
    ttfw_worst_ms: round(worst(turns.map((t) => t.ttfw_ms))),
    pick_to_first_delta_median_ms: round(median(picks.map((p) => p.to_first_delta_ms))),
    speech_chars_median: round(median(said.map((s) => s.chars))),
    speech_sentences_median: round(median(said.map((s) => s.sentences)), 1),
    speeches_outside_sentence_range: said.filter((s) => !s.sentences_ok).length,
    cps_median: round(median(said.map((s) => s.cps)), 1),
    rounds_without_speaker: turns.filter((t) => !t.first_speaker && !t.to).length,
    rounds_timed_out: actions.filter((a) => a.outcome === "timeout").length,
    errors: errors.length,
    warnings: (finalView?.warnings || []).length,
    ghost_median_ms: round(median(perSeat.flatMap((s) => s.ghost.map((g) => g.updated_change_ms)))),
    ghost_worst_ms: round(worst(perSeat.flatMap((s) => s.ghost.map((g) => g.updated_change_ms)))),
    ghost_never_updated: perSeat.reduce((n, s) => n + s.ghost.filter((g) => g.updated_change_ms === null).length, 0),
  };

  return {
    totals, turns, speeches: speechRows, picks, seats: perSeat, searches, interrupts,
    queries: { author_searches: searches, seat_asking_spans: perSeat.filter((s) => s.asking_spans.length).map((s) => ({ seat: s.seat, name: s.name, spans: s.asking_spans })), on_disk: queriesOnDisk },
    errors, stream_notes: streamNotes, warnings: finalView?.warnings || [], job: jobOut, author_model: authorModel, cutting,
  };
}
