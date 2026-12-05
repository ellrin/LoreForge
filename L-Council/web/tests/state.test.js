// node --test tests/ (from L-Council/web): the state of the room and how pushed events change it.
// Every test reads the frozen fixtures (lc-core `sample` as JSON); nothing is copied from them.
"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const LC = require("../state.js");

const fixture = (name) => JSON.parse(fs.readFileSync(path.join(__dirname, "fixtures", name), "utf8"));
const view = () => fixture("view.json");
const events = () => fixture("events.json");
const ofType = (type) => events().find((e) => e.type === type);
const clone = (x) => JSON.parse(JSON.stringify(x));
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const deepFreeze = (x) => {
  if (x && typeof x === "object" && !Object.isFrozen(x)) { Object.freeze(x); Object.values(x).forEach(deepFreeze); }
  return x;
};
/** The envelope as the next one in line after `state`. */
const next = (state, env, extra = {}) => ({ ...clone(env), seq: state.lastSeq + 1, ...extra });
/** A seat id of the meeting that is not any of `not`. */
const seatOtherThan = (v, ...not) => v.meeting.seats.map((s) => s.id).find((id) => !not.includes(id));
/** A seat that spoke in the log (not the author). */
const expertOf = (v) => v.meeting.seats.find((s) => s.role.kind === "expert").id;

// What each kind of event is allowed to change, besides `lastSeq`.
const OWN = {
  turn: ["turn", "speech"], delta: ["speech"], said: ["log", "speech"], hand: ["hands"], status: ["statuses"],
  screen: ["screen"], parked: ["parked"], proposal: ["proposals"], minute: ["minutes"], error: ["notice"],
};
// A change of each kind, made from the fixture's own envelope, that really changes something.
const CHANGE = {
  turn: (e, v) => ({ ...e, seat: seatOtherThan(v, v.turn) }),
  delta: (e) => ({ ...e, text: e.text + "。" }),
  said: (e, v) => ({ ...e, utterance: { ...e.utterance, seq: Math.max(...v.log.map((u) => u.seq)) + 1 } }),
  hand: (e) => ({ ...e, hands: [] }),
  status: (e) => ({ ...e, status: { ...e.status, link: e.status.link === "off" ? "ok" : "off", asking: !e.status.asking } }),
  screen: (e) => ({ ...e, screen: { main: null, second: null } }),
  parked: (e) => ({ ...e, parked: [] }),
  proposal: (e) => ({ ...e, proposal: { ...e.proposal, state: "applied" } }),
  minute: (e) => ({ ...e, minutes: { ...e.minutes, items: [] } }),
  error: (e) => ({ ...e, message: e.message + "！" }),
};

// ── step 1: initial and apply ─────────────────────────────────

test("the initial state is the view", () => {
  const v = view();
  const s = LC.initial(v);
  for (const k of ["meeting", "log", "turn", "hands", "statuses", "screen", "parked", "proposals", "minutes", "warnings"]) {
    assert.deepEqual(s[k], v[k], k);
  }
  assert.equal(s.lastSeq, v.last_event);
  assert.equal(s.speech, null);
  assert.equal(s.notice, null);
  assert.equal(s.needsReload, false);
});

test("every kind of event changes only its own part", () => {
  const v = view();
  const base = LC.initial(v);
  const kinds = new Set(events().map((e) => e.type));
  assert.deepEqual([...kinds].sort(), Object.keys(OWN).sort(), "the fixture has one of every kind");
  const changedKeys = (a, b) => Object.keys(b).filter((k) => !same(a[k], b[k]));
  for (const env of events()) {
    for (const [label, e] of [["fixture", env], ["changed", CHANGE[env.type](env, v)]]) {
      const n = LC.apply(base, next(base, e));
      const own = [...OWN[env.type], "lastSeq"];
      const changed = changedKeys(base, n);
      assert.deepEqual(changed.filter((k) => !own.includes(k)), [], `${env.type} (${label}) touched ${changed}`);
      if (label === "changed") assert.ok(changed.some((k) => k !== "lastSeq"), `${env.type} changed nothing`);
    }
  }

  // and each takes in what it carries
  const apply = (type, e = ofType(type)) => LC.apply(base, next(base, e));
  assert.deepEqual(apply("hand").hands, ofType("hand").hands);
  assert.deepEqual(apply("screen").screen, ofType("screen").screen);
  assert.deepEqual(apply("parked").parked, ofType("parked").parked);
  assert.deepEqual(apply("minute").minutes, ofType("minute").minutes);
  const said = apply("said");
  assert.equal(said.log.length, base.log.length + 1);
  assert.deepEqual(said.log.at(-1), ofType("said").utterance);
  assert.deepEqual(said.log.slice(0, -1), base.log);

  // a status replaces that seat's and no other
  const st = CHANGE.status(ofType("status"), v);
  const withStatus = apply("status", st);
  assert.deepEqual(withStatus.statuses.find((x) => x.seat === st.status.seat), st.status);
  assert.deepEqual(withStatus.statuses.filter((x) => x.seat !== st.status.seat), base.statuses.filter((x) => x.seat !== st.status.seat));
  assert.equal(withStatus.statuses.length, base.statuses.length);
  const fresh = apply("status", { ...st, status: { ...st.status, seat: seatOtherThan(v, ...v.statuses.map((x) => x.seat)) } });
  assert.equal(fresh.statuses.length, base.statuses.length + 1, "a seat without a status gets one");

  // a proposal is new, or replaces the one with its id
  const p = ofType("proposal").proposal;
  const replaced = apply("proposal", CHANGE.proposal(ofType("proposal"), v));
  assert.equal(replaced.proposals.length, base.proposals.length);
  assert.equal(replaced.proposals.find((x) => x.id === p.id).state, "applied");
  const added = apply("proposal", { ...ofType("proposal"), proposal: { ...p, id: p.id + "-2" } });
  assert.deepEqual(added.proposals.map((x) => x.id), [...base.proposals.map((x) => x.id), p.id + "-2"]);

  // an error is kept as the notice until the next one, and other events leave it
  const err = ofType("error");
  const noticed = apply("error");
  assert.deepEqual(noticed.notice, { seq: base.lastSeq + 1, at: err.at, seat: err.seat, message: err.message, action: err.action });
  const after = LC.apply(noticed, next(noticed, ofType("hand")));
  assert.deepEqual(after.notice, noticed.notice);
});

test("a repeated event changes nothing and a gap asks for a reload", () => {
  const s0 = LC.initial(view());
  const e1 = next(s0, ofType("hand"));
  const s1 = LC.apply(s0, e1);
  assert.equal(s1.lastSeq, e1.seq);
  assert.equal(s1.needsReload, false);

  assert.equal(LC.apply(s1, e1), s1, "the same envelope again: the same state back");
  assert.equal(LC.apply(s1, { ...ofType("turn"), seq: e1.seq - 1 }), s1, "an older one too");
  assert.equal(LC.apply(s1, { ...ofType("turn"), seq: 0 }), s1);

  const jump = next(s1, ofType("hand"), { seq: s1.lastSeq + 3 });
  const s2 = LC.apply(s1, jump);
  assert.equal(s2.needsReload, true);
  assert.equal(s2.lastSeq, jump.seq, "the event is applied all the same");
  assert.deepEqual(s2.hands, jump.hands);
  const s3 = LC.apply(s2, next(s2, ofType("hand")));
  assert.equal(s3.needsReload, true, "it stays until the meeting is loaded again");
  assert.equal(LC.initial(view()).needsReload, false);
});

test("an event the page cannot read goes to the warnings, not nowhere", () => {
  const s0 = LC.initial(view());
  const unknown = LC.apply(s0, { seq: s0.lastSeq + 1, at: "", type: "no_such_kind" });
  assert.equal(unknown.lastSeq, s0.lastSeq + 1);
  assert.equal(unknown.warnings.length, s0.warnings.length + 1);
  assert.match(unknown.warnings.at(-1), /no_such_kind/);
  const broken = LC.apply(s0, { seq: s0.lastSeq + 1, type: "hand" });
  assert.deepEqual(broken.hands, s0.hands);
  assert.equal(broken.warnings.length, s0.warnings.length + 1);
  assert.equal(LC.apply(s0, null).warnings.length, s0.warnings.length + 1);
  assert.equal(LC.apply(s0, { type: "turn" }).warnings.length, s0.warnings.length + 1);
});

test("apply never changes the state it was given", () => {
  const v = deepFreeze(view());
  let s = deepFreeze(LC.initial(v));
  const before = JSON.stringify(s);
  // a frozen state throws on any write (this file is strict); every kind, fixture and changed
  for (const env of events()) {
    for (const e of [env, CHANGE[env.type](env, v)]) {
      const n = LC.apply(s, deepFreeze(next(s, e)));
      assert.notEqual(n, s);
    }
  }
  assert.equal(JSON.stringify(s), before);
  // the whole run in order, each result frozen before the next event
  for (const env of events()) s = deepFreeze(LC.apply(s, deepFreeze(clone(env))));
  assert.equal(s.lastSeq, Math.max(...events().map((e) => e.seq)));
  assert.equal(JSON.stringify(view()), JSON.stringify(v), "the view is not changed either");
});

// ── step 2: the speech ────────────────────────────────────────

test("deltas build the speech and said completes it", () => {
  const v = view();
  const a = expertOf(v);
  const b = seatOtherThan(v, a, "author");
  let s = LC.initial(v);
  const push = (e) => (s = LC.apply(s, { ...e, seq: s.lastSeq + 1 }));

  push({ type: "turn", seat: a });
  push({ type: "delta", seat: a, text: "第一" });
  push({ type: "delta", seat: a, text: "段，" });
  assert.deepEqual(s.speech, { seat: a, text: "第一段，", complete: false });
  assert.deepEqual(LC.speech(s), { seat: a, name: v.meeting.seats.find((x) => x.id === a).role.name, text: "第一段，", complete: false, speaking: true });

  // a delta of a seat that is not the speaker starts that seat's speech
  push({ type: "delta", seat: b, text: "插話" });
  assert.deepEqual(s.speech, { seat: b, text: "插話", complete: false });
  push({ type: "delta", seat: a, text: "接著" });
  assert.deepEqual(s.speech, { seat: a, text: "接著", complete: false });

  // said: the utterance joins the log, and the speech is its text, complete
  const said = ofType("said").utterance;
  const u = { ...said, seat: a, seq: Math.max(...v.log.map((x) => x.seq)) + 1 };
  const logBefore = s.log.length;
  push({ type: "said", utterance: u });
  assert.deepEqual(s.speech, { seat: a, text: u.text, complete: true });
  assert.equal(s.log.length, logBefore + 1);
  assert.deepEqual(s.log.at(-1), u);
  assert.equal(LC.speech(s).complete, true);
  assert.equal(LC.speech(s).text, u.text);

  // the same utterance twice does not double the log
  push({ type: "said", utterance: u });
  assert.equal(s.log.length, logBefore + 1);

  // a delta after a complete speech of the same seat is a new speech
  push({ type: "delta", seat: a, text: "又" });
  assert.deepEqual(s.speech, { seat: a, text: "又", complete: false });

  // the author's utterance, or another seat's while one is speaking, does not touch it
  const mine = { ...u, seat: "author", seq: u.seq + 1 };
  push({ type: "said", utterance: mine });
  assert.deepEqual(s.speech, { seat: a, text: "又", complete: false });
  assert.deepEqual(s.log.at(-1), mine);
  push({ type: "said", utterance: { ...u, seat: b, seq: u.seq + 2 } });
  assert.deepEqual(s.speech, { seat: a, text: "又", complete: false });
});

test("a new speaker clears the speech", () => {
  const v = view();
  const a = expertOf(v);
  const b = seatOtherThan(v, a, "author");
  let s = LC.initial(v);
  const push = (e) => (s = LC.apply(s, { ...e, seq: s.lastSeq + 1 }));

  push({ type: "turn", seat: a });
  push({ type: "delta", seat: a, text: "說到一半" });
  push({ type: "delta", seat: a, text: "又說" });
  assert.equal(s.speech.text, "說到一半又說");
  push({ type: "turn", seat: b });
  assert.equal(s.speech, null);
  assert.equal(s.turn, b);
  assert.deepEqual(LC.speech(s), { seat: b, name: v.meeting.seats.find((x) => x.id === b).role.name, text: "", complete: false, speaking: true });

  // the author's turn keeps what was said last (to be read), and nobody is speaking
  push({ type: "delta", seat: b, text: "講完了" });
  push({ type: "said", utterance: { ...ofType("said").utterance, seat: b, text: "講完了。", seq: 9999 } });
  push({ type: "turn", seat: null });
  assert.equal(s.turn, null);
  assert.deepEqual(s.speech, { seat: b, text: "講完了。", complete: true });
  assert.equal(LC.speech(s).speaking, false);

  // the same seat speaking again after it finished is a new speech
  push({ type: "turn", seat: b });
  assert.equal(s.speech, null);

  // a speech cut off by the author (the turn goes to the author before `said`) stays as it is
  push({ type: "delta", seat: b, text: "被打斷" });
  push({ type: "turn", seat: null });
  assert.deepEqual(LC.speech(s), { seat: b, name: LC.speech(s).name, text: "被打斷", complete: false, speaking: false });

  // the author asks that seat again: its new words are not added to the cut-off ones
  push({ type: "turn", seat: b });
  assert.equal(s.speech, null);
  push({ type: "delta", seat: b, text: "重新說" });
  assert.equal(s.speech.text, "重新說");
});

test("with no speech in progress the last speech of the log is shown", () => {
  const v = view();
  const s = { ...LC.initial(v), turn: null };
  const last = [...v.log].reverse().find((u) => u.seat !== "author" && (u.kind === "say" || u.kind === "answer"));
  const sp = LC.speech(s);
  assert.equal(sp.seat, last.seat);
  assert.equal(sp.text, last.text);
  assert.equal(sp.complete, true);
  assert.equal(sp.speaking, false);
  assert.equal(LC.speech({ ...s, log: v.log.filter((u) => u.seat === "author") }), null);
  // the view of a meeting in the middle of a speech: whose turn it is, nothing said yet
  const mid = LC.speech(LC.initial(v));
  assert.equal(mid.seat, v.turn);
  assert.equal(mid.text, "");
  assert.equal(mid.complete, false);
});

test("the answer to a seat's own lookup does not take the box", () => {
  const v = view();
  const said = v.log.find((u) => u.seat !== "author" && u.kind === "say");
  const answer = (to) => ({ seq: 9001, seat: "search", at: said.at, kind: "answer", text: "查到的答案。", ...(to ? { to } : {}) });
  const base = { ...LC.initial(v), turn: null, log: [said] };
  // the author asked: the answer is what the box shows
  assert.equal(LC.speech({ ...base, log: [said, answer()] }).text, "查到的答案。");
  assert.equal(LC.speech({ ...base, log: [said, answer("author")] }).text, "查到的答案。");
  // a seat asked: the box keeps what he was reading; the seat's raised hand brings the answer
  assert.equal(LC.speech({ ...base, log: [said, answer(said.seat)] }).text, said.text);
  const s = LC.apply({ ...LC.initial(v), turn: null, speech: { seat: said.seat, text: said.text, complete: true } }, { seq: LC.initial(v).lastSeq + 1, type: "said", utterance: answer(said.seat) });
  assert.equal(s.speech.text, said.text);
});

test("words follow the voice", () => {
  const text = ofType("said").utterance.text;
  assert.ok(text.length > 20);
  assert.equal(LC.reveal(text, null), text, "no voice: everything");
  assert.equal(LC.reveal(text, undefined), text);
  assert.equal(LC.reveal(text, "x"), text);
  assert.equal(LC.reveal(text, NaN), text);
  assert.equal(LC.reveal(text, 0), "");
  assert.equal(LC.reveal(text, -3), "");
  assert.equal(LC.reveal(text, 7), text.slice(0, 7));
  assert.equal(LC.reveal(text, 7.9), text.slice(0, 7));
  assert.equal(LC.reveal(text, text.length), text);
  assert.equal(LC.reveal(text, text.length + 50), text);
  assert.equal(LC.reveal("", 5), "");
  let prev = "";
  for (let n = 0; n <= text.length + 1; n++) {
    const r = LC.reveal(text, n);
    assert.ok(text.startsWith(r) && r.startsWith(prev) && r.length >= prev.length, `n=${n}`);
    prev = r;
  }
  // never inside a character: a pair of surrogates, a letter with its mark, an emoji sequence
  const rare = text.slice(0, 3) + "\u{20BB7}" + text.slice(3);
  assert.equal(LC.reveal(rare, 4), text.slice(0, 3) + "\u{20BB7}");
  assert.equal(LC.reveal(rare, 3), text.slice(0, 3));
  assert.equal(LC.reveal(rare, 5), text.slice(0, 3) + "\u{20BB7}");
  assert.equal(LC.reveal(rare, 6), text.slice(0, 3) + "\u{20BB7}" + text.slice(3, 4));
  assert.equal(LC.reveal("xéy", 2), "xé");
  assert.equal(LC.reveal("a\u{1F468}‍\u{1F469}b", 2), "a\u{1F468}‍\u{1F469}");
  for (const n of [1, 2, 3]) assert.ok(!/[\ud800-\udbff]$/.test(LC.reveal("\u{20BB7}\u{20BB7}", n)));
});

// ── step 3: the selectors ─────────────────────────────────────

test("seats come in table order with their hand and status", () => {
  const v = view();
  const s = LC.initial(v);
  const now = Date.parse(v.statuses[0].updated) + 3 * 60 * 1000;
  const list = LC.seats(s, now);
  assert.deepEqual(list.map((x) => x.id), v.meeting.seats.map((x) => x.id), "table order");
  for (const [i, e] of list.entries()) {
    const seat = v.meeting.seats[i];
    const hand = v.hands.find((h) => h.seat === seat.id);
    const st = v.statuses.find((x) => x.seat === seat.id);
    assert.equal(e.name, seat.role.name);
    assert.equal(e.kind, seat.role.kind);
    assert.equal(e.field, seat.field);
    assert.equal(e.speaking, v.turn === seat.id);
    assert.equal(e.line, hand ? hand.line : null);
    assert.equal(e.link, st ? st.link : null);
    assert.equal(e.asking, st ? st.asking : false);
    assert.equal(e.updated, st && st.updated ? LC.ago(st.updated, now) : "");
  }
  assert.equal(list.filter((x) => x.speaking).length, 1);
  assert.ok(list.some((x) => x.line !== null) && list.some((x) => x.line === null));
  assert.ok(list.some((x) => x.link === null) && list.some((x) => x.link === "off") && list.some((x) => x.asking));
  // an event moves the hand and the turn along
  const n = LC.apply(LC.apply(s, next(s, { type: "hand", hands: [] })), { type: "turn", seat: null, seq: s.lastSeq + 2 });
  assert.ok(LC.seats(n, now).every((x) => x.line === null && !x.speaking));
});

test("time labels are short", () => {
  const t0 = Date.parse(view().statuses[0].updated);
  const at = (secs) => LC.ago(new Date(t0).toISOString(), t0 + secs * 1000);
  assert.equal(at(0), "剛剛");
  assert.equal(at(59), "剛剛");
  assert.equal(at(60), "1 分");
  assert.equal(at(3 * 60 + 10), "3 分");
  assert.equal(at(59 * 60 + 59), "59 分");
  assert.equal(at(60 * 60), "1 時");
  assert.equal(at(2 * 3600 + 1800), "2 時");
  assert.equal(at(23 * 3600 + 3599), "23 時");
  assert.equal(at(24 * 3600), "1 天");
  assert.equal(at(-30), "剛剛", "a clock a little ahead");
  assert.equal(LC.ago(null, t0), "");
  assert.equal(LC.ago(undefined, t0), "");
  assert.equal(LC.ago("not a time", t0), "");
  assert.equal(LC.ago(new Date(t0).toISOString(), new Date(t0 + 120000)), "2 分", "a Date as now");
  assert.equal(LC.ago(new Date(t0).toISOString(), new Date(t0 + 120000).toISOString()), "2 分", "an ISO string as now");
  assert.match(LC.ago(new Date(Date.now() - 5 * 60000).toISOString()), /^[45] 分$/, "now by default");
  // through the seats: a seat that never updated shows nothing, its link still shows
  const v = view();
  const never = v.statuses.find((x) => !x.updated);
  assert.ok(never, "the fixture has a seat that never updated");
  const e = LC.seats(LC.initial(v), t0).find((x) => x.id === never.seat);
  assert.equal(e.updated, "");
  assert.equal(e.link, never.link);
});

test("the second screen resolves its proposal", () => {
  const v = view();
  const s = LC.initial(v);
  const sc = LC.screens(s);
  // the main screen is the paper at the author's view
  assert.equal(sc.main.kind, "paper");
  assert.deepEqual(sc.main.view, v.view);
  assert.deepEqual({ ...sc.main }, v.screen.main);
  assert.equal(v.screen.second.kind, "proposal");
  assert.equal(sc.second.kind, "proposal");
  assert.equal(sc.second.id, v.screen.second.id);
  assert.deepEqual(sc.second.proposal, v.proposals.find((p) => p.id === v.screen.second.id));
  // the resolved one follows the proposal when it changes
  const applied = LC.apply(s, next(s, CHANGE.proposal(ofType("proposal"), v)));
  assert.equal(LC.screens(applied).second.proposal.state, "applied");
  // the second screen absent
  const none = LC.apply(s, next(s, { type: "screen", screen: { main: v.screen.main, second: null } }));
  assert.equal(LC.screens(none).second, null);
  assert.deepEqual({ ...LC.screens(none).main }, v.screen.main);
  assert.deepEqual(LC.screens({ ...s, screen: { main: null, second: null } }), { main: null, second: null });
  // a proposal that is not (yet) there is null, not a crash
  assert.equal(LC.screens({ ...s, proposals: [] }).second.proposal, null);
  // a drafted card resolves to its parked term and draft; an answer is shown as it is
  const drafted = v.parked.find((p) => p.draft);
  assert.ok(drafted, "the fixture has a parked term with a draft");
  const card = LC.screens({ ...s, screen: { main: { kind: "card", term: drafted.term }, second: { kind: "answer", text: "答", sources: [{ url: "u", title: "t" }] } } });
  assert.deepEqual(card.main.parked, drafted);
  assert.deepEqual(card.main.draft, drafted.draft);
  assert.equal(card.second.text, "答");
  assert.equal(LC.screens({ ...s, screen: { main: { kind: "card", term: "沒有這個詞" }, second: null } }).main.draft, null);
  // the state is not changed by looking
  assert.deepEqual(s.screen, v.screen);
});

test("the counts are what waits for the author", () => {
  const v = view();
  const s = LC.initial(v);
  const c = LC.counts(s);
  assert.deepEqual(c, {
    parked: v.parked.filter((p) => p.state === "waiting").length,
    minutes: v.minutes.items.length,
    proposals: v.proposals.filter((p) => p.state === "open").length,
  });
  assert.ok(c.parked > 0 && c.minutes > 0 && c.proposals > 0 && c.parked < v.parked.length);
  const decided = LC.apply(s, next(s, CHANGE.proposal(ofType("proposal"), v)));
  assert.equal(LC.counts(decided).proposals, c.proposals - 1);
  const more = LC.apply(s, next(s, { type: "parked", parked: [...v.parked, { term: "新名詞", context: "", seq: 1, state: "waiting" }] }));
  assert.equal(LC.counts(more).parked, c.parked + 1);
});

// ── the file is a plain script too ────────────────────────────

test("state.js also works as a plain script that adds to window.LC", () => {
  const window = {};
  const ctx = vm.createContext({ window });
  vm.runInContext(fs.readFileSync(path.join(__dirname, "..", "state.js"), "utf8"), ctx);
  for (const f of ["initial", "apply", "seats", "speech", "screens", "counts", "reveal", "ago"]) assert.equal(typeof window.LC[f], "function", f);
  const s = window.LC.initial(view());
  assert.equal(window.LC.apply(s, next(s, ofType("hand"))).lastSeq, s.lastSeq + 1);
});
