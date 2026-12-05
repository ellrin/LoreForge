// The author model of the persona mode: a command that gets a prompt on stdin and answers on
// stdout. Two questions are asked of it: the next move after a round, and (while a seat speaks)
// whether to cut in. Every call is timed and logged; none of it counts in the meeting's timings.
//
// The prompt has `## ` headings so that a simple rule-based stand-in (`fake-author.mjs`) can read
// it too: 「任務」 says which question this is.

import { spawn } from "node:child_process";
import { appendFileSync } from "node:fs";
import { firstJson } from "./util.mjs";
import { now } from "./room.mjs";

export const DEFAULT_CMD = "claude -p --model sonnet";
export const TASK_MOVE = "下一步";
export const TASK_CUT = "要不要打斷";
export const REASONS = ["too_long", "off_point", "misread", "none"];

const seatLines = (seats) => seats.map((s) => `- ${s.id}：${s.role.name}（${s.role.kind}${s.field ? `，領域：${s.field}` : ""}）`).join("\n");

/** The prompt for the next move. `ctx` carries everything the author may know. */
export function movePrompt(ctx) {
  const { persona, agenda, stop, seats, transcript, hands, asking, turnsLeft, searchesLeft, note } = ctx;
  return [
    "你在扮演一場會議裡的「作者」，只扮演他：不要替任何座位說話，不要寫會議記錄。",
    "",
    `## 任務：${TASK_MOVE}`,
    "看完下面的會議，決定作者的下一步。",
    "",
    "## 作者是誰、怎麼說話",
    String(persona).trim(),
    "",
    "## 議程（照順序，一次處理一項）",
    ...agenda.map((a, i) => `${i + 1}. ${a}`),
    "",
    "## 什麼時候結束",
    stop,
    "",
    "## 座位",
    seatLines(seats),
    "",
    "## 到目前為止的會議",
    transcript || "（還沒有人說話）",
    "",
    "## 現在舉著的手",
    ...(hands.length ? hands.map((h) => `- ${h.seat}（${h.name}）：${h.line}`) : ["（沒有）"]),
    "",
    "## 還在查資料的座位",
    ...(asking.length ? asking.map((a) => `- ${a.seat}（${a.name}）`) : ["（沒有）"]),
    "",
    "## 剩下",
    `回合：${turnsLeft}`,
    `搜尋：${searchesLeft}`,
    "",
    "## 回答的格式",
    "只輸出一個 JSON 物件，不要其他文字：",
    '{"move": "say" | "pick" | "search" | "end", "text": "…", "to": "<座位代號或 null>", "seat": "<pick 用的座位代號>", "why": "一行"}',
    "- say：text 是作者這一次說的話（口語，幾句話）；to 只在要對某一個座位說時填，否則 null。",
    "- pick：seat 是要點名的座位代號（通常是舉著手的）。",
    "- search：text 是要問搜尋人員的問題。",
    "- end：談完了，或沒有回合了。",
    ...(note ? ["", `## 上一次的回答不能用`, note] : []),
    "",
  ].join("\n");
}

/** The prompt for the quick question while a seat is speaking. */
export function cutPrompt({ persona, lastAsked, seat, heard }) {
  return [
    "你在扮演一場會議裡的「作者」。一位座位正在回答你，你聽到一半。",
    "",
    `## 任務：${TASK_CUT}`,
    "依照作者的個性，現在要不要打斷？",
    "",
    "## 作者是誰、怎麼說話",
    String(persona).trim(),
    "",
    "## 作者剛剛問的",
    String(lastAsked || "（沒有）").trim(),
    "",
    `## ${seat.name} 到目前為止說的（${Array.from(heard).length} 字）`,
    String(heard).trim(),
    "",
    "## 回答的格式",
    "只輸出一個 JSON 物件，不要其他文字：",
    '{"cut": true | false, "say": "打斷時作者說的話", "reason": "too_long" | "off_point" | "misread" | "none"}',
    "",
  ].join("\n");
}

/**
 * A move out of the model's JSON, or why it cannot be used. `ctx`: `{ seatIds, searchesLeft }`.
 * `to` that is not a seat is dropped (and said in `warning`); everything else that is wrong
 * makes the move unusable.
 */
export function parseMove(json, ctx) {
  if (!json || typeof json !== "object") return { error: "沒有 JSON 物件" };
  const move = String(json.move || "").toLowerCase();
  const text = typeof json.text === "string" ? json.text.trim() : "";
  const why = typeof json.why === "string" ? json.why : "";
  if (move === "end") return { move: "end", why };
  if (move === "say") {
    if (!text) return { error: "say 要有 text" };
    let to = typeof json.to === "string" && json.to && json.to !== "null" ? json.to : null;
    let warning = "";
    if (to && !ctx.seatIds.includes(to)) { warning = `to「${to}」不是座位，改成對大家說`; to = null; }
    return { move: "say", text, to, why, warning };
  }
  if (move === "pick") {
    const seat = typeof json.seat === "string" ? json.seat : "";
    if (!ctx.seatIds.includes(seat)) return { error: `pick 的 seat「${seat}」不是座位（座位：${ctx.seatIds.join("、")}）` };
    return { move: "pick", seat, why };
  }
  if (move === "search") {
    if (!text) return { error: "search 要有 text（要問的問題）" };
    if (ctx.searchesLeft <= 0) return { error: "搜尋的次數用完了" };
    return { move: "search", text, why };
  }
  return { error: `move「${json.move}」不認得（要是 say、pick、search、end）` };
}

/** The answer to the cut question; anything else than a clear `cut: true` is not cutting. */
export function parseCut(json) {
  if (!json || typeof json !== "object") return { cut: false, say: "", reason: "none", error: "沒有 JSON 物件" };
  const cut = json.cut === true || json.cut === "true";
  const reason = REASONS.includes(json.reason) ? json.reason : cut ? "off_point" : "none";
  const say = typeof json.say === "string" ? json.say.trim() : "";
  return { cut, say, reason };
}

/** Runs the command once; resolves `{ raw, ms, error }`. The prompt is its stdin. */
export function runCommand(cmd, prompt, timeoutMs) {
  return new Promise((resolveRun) => {
    const t0 = now();
    const child = spawn(cmd, { shell: true, stdio: ["pipe", "pipe", "pipe"] });
    let out = "", err = "", done = false;
    const finish = (error) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      resolveRun({ raw: out, ms: now() - t0, error: error || null });
    };
    const timer = setTimeout(() => { try { child.kill("SIGKILL"); } catch { /* gone */ } finish(`逾時（${Math.round(timeoutMs / 1000)} 秒）`); }, timeoutMs);
    child.stdout.on("data", (d) => { out += d; });
    child.stderr.on("data", (d) => { err += d; });
    child.on("error", (e) => finish(`起不來：${e.message}`));
    child.on("close", (code) => finish(code === 0 ? null : `結束碼 ${code}：${err.trim().slice(-300)}`));
    child.stdin.on("error", () => { /* the command did not read its input */ });
    child.stdin.end(prompt);
  });
}

/** The author model: asks the command, records the call. */
export class AuthorModel {
  constructor({ cmd = DEFAULT_CMD, timeoutMs = 180000, logPath = null }) {
    this.cmd = cmd;
    this.timeoutMs = timeoutMs;
    this.logPath = logPath;
    this.calls = [];   // { kind, t_ms, ms, error }
  }

  /** `kind`: "move" or "cut". Resolves `{ json, raw, ms, error }`. */
  async ask(kind, prompt) {
    const t = now();
    const r = await runCommand(this.cmd, prompt, this.timeoutMs);
    const json = r.error ? null : firstJson(r.raw);
    const error = r.error || (json ? null : "答案裡找不到可讀的 JSON");
    this.calls.push({ kind, t_ms: Math.round(t), ms: Math.round(r.ms), error });
    if (this.logPath) appendFileSync(this.logPath, JSON.stringify({ kind, t_ms: Math.round(t), ms: Math.round(r.ms), error, prompt, reply: r.raw, parsed: json }) + "\n");
    return { json, raw: r.raw, ms: r.ms, error };
  }
}
