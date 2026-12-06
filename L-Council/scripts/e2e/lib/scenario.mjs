// A scenario file: loading, defaults, the body of the create call, and the list of requests a run
// would make (`--dry-run`, which sends nothing).

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { Stop } from "./util.mjs";

export const LIMIT_DEFAULTS = {
  turn_timeout_s: 300,       // a round that has not settled by then stops the run
  search_timeout_s: null,    // null = turn_timeout_s
  interrupt_wait_s: 10,      // how long a seat may take to give the turn back after an interrupt
  settle_quiet_s: 20,        // at the end: no event for this long ...
  settle_max_s: 300,         // ... but never wait longer than this
};

const STEP_KEYS = ["say", "pick", "search", "pause_s", "wait_hand_s"];

export function loadScenario(path) {
  const file = resolve(path);
  let raw;
  try { raw = JSON.parse(readFileSync(file, "utf8")); } catch (e) { throw new Stop(`讀不了情境檔 ${path}：${e.message}`); }
  const dir = dirname(file);
  const m = raw.meeting || {};
  const experts = m.experts || [];
  if (experts.length < 2 || experts.length > 4) throw new Stop(`情境檔 ${path}：專家要 2 到 4 位（現在 ${experts.length} 位）`);
  if (!String(m.purpose || "").trim()) throw new Stop(`情境檔 ${path}：meeting.purpose 是空的（議題）`);
  const topic = m.topic ?? null;
  if (topic !== null && topic !== "first" && !(typeof topic === "object" && topic.doc)) throw new Stop(`情境檔 ${path}：meeting.topic 要是 null、"first" 或 {app, doc, title}`);
  const scenario = {
    file, dir,
    name: raw.name || file.replace(/^.*\//, "").replace(/\.json$/, ""),
    meeting: {
      scene: m.scene || (topic === null ? "talk" : "revise"),
      topic,
      purpose: m.purpose,
      files: (m.files || []).map((f) => resolve(dir, f)),
      experts,
      clouds: m.clouds || {},
    },
    prep: { wait: true, timeout_s: 3600, ...(raw.prep || {}) },
    limits: { ...LIMIT_DEFAULTS, ...(raw.limits || {}) },
    steps: raw.steps || [],
    persona: raw.persona ? { ...raw.persona, file: resolve(dir, raw.persona.file || "persona.md") } : null,
  };
  if (scenario.limits.search_timeout_s == null) scenario.limits.search_timeout_s = scenario.limits.turn_timeout_s;
  scenario.steps.forEach((s, i) => {
    const keys = STEP_KEYS.filter((k) => k in s);
    if (keys.length !== 1) throw new Stop(`情境檔 ${path}：第 ${i + 1} 步要有 say、pick、search、pause_s、wait_hand_s 其中一個（有 ${keys.length} 個）`);
  });
  // A say with `to` asks nobody for a hand and lowers the hands that were up (`turns.rs`
  // `author_said_to`): a `pick: "hands"` after it has nothing to point at.
  scenario.warnings = [];
  let lastSay = null;
  scenario.steps.forEach((s, i) => {
    if ("say" in s) lastSay = s;
    else if (s.pick === "hands" && lastSay === null) scenario.warnings.push(`step ${i + 1}: pick "hands" before anything was said: no hand is up`);
    else if (s.pick === "hands" && lastSay.to) scenario.warnings.push(`step ${i + 1}: pick "hands" after a say with "to": nobody was asked, so no hand is up (move it after a say to everyone)`);
  });
  if (scenario.persona) {
    const p = scenario.persona;
    if (!Array.isArray(p.agenda) || !p.agenda.length) throw new Stop(`情境檔 ${path}：persona.agenda 要有至少一項`);
    p.max_turns = p.max_turns ?? 14;
    p.searches = p.searches ?? 0;
    p.stop = p.stop || "議程都談完了";
  }
  return scenario;
}

/** The body of `POST /api/meetings` as `web/api.js` `createMeeting` builds it. */
export function createBody(sc, topic, contents) {
  const m = sc.meeting;
  return {
    scene: m.scene,
    ...(topic ? { topic } : {}),
    purpose: m.purpose,
    ...(contents && contents.length ? { contents } : {}),
    experts: m.experts,
    ...(m.clouds && Object.keys(m.clouds).length ? { clouds: m.clouds } : {}),
  };
}

/**
 * Every request a run of `sc` would make, in order, as text lines. Ids that only the server knows
 * are shown as `<…>`. Nothing is sent.
 */
export function plan(sc, base, { persona = false, authorCmd = "", meeting = null } = {}) {
  const o = String(base).replace(/\/+$/, "");
  const line = (method, path, body) => `${method} ${o}${path}${body === undefined ? "" : " " + JSON.stringify(body)}`;
  const out = [];
  const m = sc.meeting;
  let topic = null;
  if (meeting) {
    out.push(`# --meeting ${meeting}: the meeting exists; nothing is created and there is no 會前閱讀`, line("GET", `/api/meetings/${meeting}`), `GET ${o}/api/meetings/${meeting}/events?after=<last_event>   # kept open, read with fetch, reopened from the last seq`);
  } else {
    if (m.topic === "first") { out.push(line("GET", "/api/topics"), "  # the first paper of the answer becomes `topic`"); topic = { app: "<app>", doc: "<doc>", title: "<title>" }; }
    else if (m.topic) topic = m.topic;
    let contents = null;
    if (m.files.length) {
      out.push(line("POST", "/api/contents", { paths: m.files }));
      contents = ["<one Content per file: the `contents` of that answer>"];
    }
    out.push(line("POST", "/api/meetings", createBody(sc, topic, contents)));
    out.push(line("GET", "/api/meetings/<meeting>"), `GET ${o}/api/meetings/<meeting>/events?after=<last_event>   # kept open, read with fetch, reopened from the last seq`);
    if (sc.prep.wait) out.push(line("GET", "/api/jobs/<job>"), line("GET", "/api/jobs/<job>?wait=25&after=<seq>") + "   # repeated until the job is not running", line("POST", "/api/jobs/<job>/resume") + "   # only if a stage failed, once");
  }
  if (persona) {
    const p = sc.persona;
    out.push(`# persona mode: after each settled round the author model (\`${authorCmd}\`) is asked for the next move; at most ${p.max_turns} turns, ${p.searches} searches`);
    out.push(`# a move is one of: say (POST say), pick (POST hands/<seat>), search (POST search), end; while a seat speaks the speech is checked for cutting in (POST interrupt, then POST say)`);
    out.push(line("POST", "/api/meetings/<meeting>/say", { text: "<the author model's text>", to: "<seat id, optional>" }));
  } else {
    sc.steps.forEach((s, i) => {
      out.push(`# step ${i + 1}`);
      if ("say" in s) {
        if (s.interrupt) out.push(line("POST", "/api/meetings/<meeting>/interrupt", {}));
        out.push(line("POST", "/api/meetings/<meeting>/say", s.to ? { text: s.say, to: s.to } : { text: s.say }), s.until === "first_word" ? "  # wait for the first word of the first speaker" : "  # wait until the round has settled (turn back with the author)");
      } else if ("search" in s) out.push(line("POST", "/api/meetings/<meeting>/search", { question: s.search }), "  # wait for the search person's answer");
      else if ("pick" in s) out.push(s.pick === "hands" ? line("POST", "/api/meetings/<meeting>/hands/<each raised hand still shown, one after another>", {}) : line("POST", `/api/meetings/<meeting>/hands/${encodeURIComponent(s.pick)}`, {}));
      else if ("wait_hand_s" in s) out.push(`  # wait up to ${s.wait_hand_s} s for a raised hand that reports a lookup`);
      else out.push(`  # wait ${s.pause_s} s (the 背後靈 work in the background)`);
    });
  }
  out.push("# at the end: wait until no seat is asking and nothing changed for the quiet time", line("GET", "/api/meetings/<meeting>"), line("GET", "/api/meetings/<meeting>/minutes.md"), ...(meeting ? [] : [line("GET", "/api/jobs/<job>")]));
  return out;
}
