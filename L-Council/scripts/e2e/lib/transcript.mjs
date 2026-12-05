// The conversation as text: for `transcript.md` (with `+mm:ss` offsets, the raised hands, the
// search answers with their pages, then the scribe's minutes) and, without offsets, for the
// author model of the persona mode.

import { extractSpeeches } from "./analyze.mjs";
import { offset } from "./util.mjs";

const AUTHOR = "author";
const nameOf = (seats, id) => (id === AUTHOR ? "作者" : seats.find((s) => s.id === id)?.role?.name || id || "");

/**
 * The events as lines in the order they happened: `{ t, kind, seat, name, text, to?, sources? }`
 * with kind `author` | `focus` | `ask` | `speech` | `answer` | `hand` | `cut` | `error`.
 */
export function entries(events, seats) {
  const out = [];
  let shown = new Map();
  for (const { t, env } of events) {
    if (env.type === "said" && env.utterance) {
      const u = env.utterance;
      const base = { t, seat: u.seat, name: nameOf(seats, u.seat), text: u.text };
      if (u.seat === AUTHOR) out.push({ ...base, kind: u.kind === "focus" ? "focus" : u.kind === "ask" ? "ask" : "author", to: u.to ? nameOf(seats, u.to) : null });
      else if (u.kind === "answer") {
        const screen = events.find((e) => e.env.type === "screen" && e.env.screen?.second?.kind === "answer" && e.env.screen.second.text === u.text && e.t >= t && e.t <= t + 5000);
        out.push({ ...base, kind: "answer", sources: screen ? screen.env.screen.second.sources || [] : [] });
      } else out.push({ ...base, kind: "speech" });
    } else if (env.type === "hand") {
      const next = new Map((env.hands || []).map((h) => [h.seat, h.line]));
      for (const [seat, line] of next) if (shown.get(seat) !== line) out.push({ t, kind: "hand", seat, name: nameOf(seats, seat), text: line });
      shown = next;
    } else if (env.type === "error") {
      out.push({ t, kind: "error", seat: env.seat ?? null, name: env.seat ? nameOf(seats, env.seat) : "", text: [env.message, env.action].filter(Boolean).join("　") });
    }
  }
  for (const s of extractSpeeches(events)) {
    if (s.how === "cut" && s.text) out.push({ t: s.t_end, kind: "cut", seat: s.seat, name: nameOf(seats, s.seat), text: s.text });
  }
  return out.sort((a, b) => a.t - b.t);
}

const flat = (s) => String(s ?? "").replace(/\s*\n\s*/g, " ").trim();

/** `transcript.md`. `minutes` is the text of `GET …/minutes.md` (or empty). */
export function transcriptMarkdown({ events, seats, minutes, title = "", meta = [] }) {
  const lines = [`# 會議逐字記錄${title ? "：" + title : ""}`, ""];
  for (const m of meta) lines.push(`- ${m}`);
  if (meta.length) lines.push("");
  for (const e of entries(events, seats)) {
    const at = `\`${offset(e.t)}\``;
    switch (e.kind) {
      case "author": lines.push(`- ${at} **作者**${e.to ? `（對${e.to}）` : ""}：${flat(e.text)}`); break;
      case "focus": lines.push(`- ${at} *作者看著*：${flat(e.text)}`); break;
      case "ask": lines.push(`- ${at} **作者**（問搜尋人員）：${flat(e.text)}`); break;
      case "speech": lines.push(`- ${at} **${e.name}**：${flat(e.text)}`); break;
      case "hand": lines.push(`- ${at} **${e.name}**（舉手）：${flat(e.text)}`); break;
      case "cut": lines.push(`- ${at} **${e.name}**（被打斷，只講到這裡）：${flat(e.text)}`); break;
      case "error": lines.push(`- ${at} *錯誤*${e.name ? `（${e.name}）` : ""}：${flat(e.text)}`); break;
      case "answer":
        lines.push(`- ${at} **${e.name}**（回答）：${flat(e.text)}`);
        if (e.sources?.length) for (const s of e.sources) lines.push(`  - 來源：${s.title ? `${flat(s.title)} ` : ""}${s.url}`);
        else lines.push("  - 來源：事件裡沒有附");
        break;
      default: break;
    }
  }
  lines.push("", "## 書記整理的會議記錄", "", String(minutes || "（沒有取到）").trim(), "");
  return lines.join("\n");
}

/** What the author model reads of the meeting so far (no offsets). */
export function plainTranscript(events, seats) {
  const out = [];
  for (const e of entries(events, seats)) {
    switch (e.kind) {
      case "author": out.push(`作者${e.to ? `（對${e.to}）` : ""}：${flat(e.text)}`); break;
      case "ask": out.push(`作者（問搜尋人員）：${flat(e.text)}`); break;
      case "focus": break;
      case "speech": out.push(`${e.name}：${flat(e.text)}`); break;
      case "hand": out.push(`（${e.name}舉手）${flat(e.text)}`); break;
      case "cut": out.push(`${e.name}（被作者打斷，只講到這裡）：${flat(e.text)}`); break;
      case "answer": out.push(`${e.name}（回答）：${flat(e.text)}${e.sources?.length ? `（來源：${e.sources.map((s) => s.url).join("、")}）` : ""}`); break;
      case "error": out.push(`（錯誤${e.name ? `：${e.name}` : ""}）${flat(e.text)}`); break;
      default: break;
    }
  }
  return out.join("\n");
}
