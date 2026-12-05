#!/usr/bin/env node
// A stand-in for the author model, for offline runs: it reads the prompt of `lib/author.mjs` on
// stdin and answers from simple rules (no model, no network).
//
//   node run.mjs … --author persona --author-cmd "node fake-author.mjs"
//
// Next move: pick a raised hand when there is one; else say the next agenda item (one the author
// has not said yet; an item that starts with `@expert-1 ` is said to that seat); an item that
// asks the search person is asked as a search while there are searches left; `end` after the
// agenda. Cut in: when the heard text is longer than FAKE_AUTHOR_CUT_CHARS (default 200).

import { readFileSync } from "node:fs";

const prompt = readFileSync(0, "utf8");

/** The text under a `## ` heading whose title starts with `title`. */
function section(title) {
  const lines = prompt.split("\n");
  const at = lines.findIndex((l) => l.startsWith("## ") && l.slice(3).startsWith(title));
  if (at < 0) return "";
  const out = [];
  for (let i = at + 1; i < lines.length && !lines[i].startsWith("## "); i++) out.push(lines[i]);
  return out.join("\n").trim();
}

const out = (o) => process.stdout.write(JSON.stringify(o) + "\n");

if (prompt.includes("## 任務：要不要打斷")) {
  const limit = Number(process.env.FAKE_AUTHOR_CUT_CHARS) || 200;
  const lines = prompt.split("\n");
  const at = lines.findIndex((l) => l.startsWith("## ") && l.includes("到目前為止說的"));
  const text = at < 0 ? "" : lines.slice(at + 1).join("\n").split("\n## ")[0].trim();
  const n = Array.from(text).length;
  if (n > limit) out({ cut: true, say: "請講短一點，直接說重點。", reason: "too_long" });
  else out({ cut: false, say: "", reason: "none" });
} else {
  const agenda = section("議程").split("\n").map((l) => l.replace(/^\d+\.\s*/, "").trim()).filter(Boolean);
  const said = section("到目前為止的會議").split("\n")
    .filter((l) => l.startsWith("作者"))
    .map((l) => l.replace(/^作者(（[^）]*）)?：/, "").trim());
  const hands = section("現在舉著的手").split("\n").map((l) => /^- ([a-z0-9-]+)（/.exec(l)?.[1]).filter(Boolean);
  const left = section("剩下");
  const searches = Number(/搜尋：(\d+)/.exec(left)?.[1] ?? 0);
  const next = agenda.find((a) => !said.includes(a.replace(/^@\S+\s+/, "")));
  if (hands.length) out({ move: "pick", seat: hands[0], why: "有人舉手，點他講完" });
  else if (!next) out({ move: "end", why: "議程都談完了" });
  else {
    const to = /^@(\S+)\s+/.exec(next)?.[1] ?? null;
    const text = next.replace(/^@\S+\s+/, "");
    if (searches > 0 && text.includes("搜尋人員")) out({ move: "search", text, why: "議程要查資料" });
    else out({ move: "say", text, to, why: "下一個議程" });
  }
}
