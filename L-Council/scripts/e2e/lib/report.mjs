// `report.md`: the metrics as headings and tables, in Traditional Chinese. Times are seconds
// since the author's request was posted unless a column says otherwise.

import { sec, offset } from "./util.mjs";

const cell = (s, max = 40) => {
  const t = String(s ?? "").replace(/\s+/g, " ").replace(/\|/g, "\\|").trim();
  return Array.from(t).length > max ? Array.from(t).slice(0, max).join("") + "…" : t;
};
/** `max`: the longest a cell may be; `Infinity` for text that must stay word for word (errors). */
const table = (head, rows, max = 60) => (rows.length ? [`| ${head.join(" | ")} |`, `|${head.map(() => "---").join("|")}|`, ...rows.map((r) => `| ${r.map((c) => cell(c, max)).join(" | ")} |`)] : ["（沒有）"]);
const HOW = { said: "說完", cut: "被打斷", failed: "失敗", open: "沒結束" };
const OUTCOME = { round: "一輪結束", nobody: "沒有人舉手", first_word: "第一個字就算", timeout: "逾時", answered: "有回答", failed: "失敗", ok: "完成", "": "" };
const yes = (b) => (b ? "是" : "否");

export function renderReport(m, meta) {
  const L = [];
  const t = m.totals;
  L.push(`# L-Council 實測報告：${meta.scenario}`, "");
  L.push(`- 伺服器：${meta.base}`, `- 會議：${meta.meeting || "（沒開成）"}（${meta.meetingKind}）`, `- 開始：${meta.started}`, `- 作者：${meta.author}`);
  if (meta.stopped) L.push(`- **中途停下**：${meta.stopped}`);
  L.push("");

  L.push("## 總覽", "");
  L.push(...table(["項目", "值"], [
    ["總時間（秒）", t.wall_s],
    ["作者說話次數", t.author_turns],
    ["發言（說完）次數", t.speeches],
    ["被打斷的發言", t.speeches_cut],
    ["失敗的發言", t.speeches_failed],
    ["第一個字的時間，中位數（秒）", sec(t.ttfw_median_ms)],
    ["第一個字的時間，最慢（秒）", sec(t.ttfw_worst_ms)],
    ["點名到第一個字，中位數（秒）", sec(t.pick_to_first_delta_median_ms)],
    ["發言長度，中位數（字）", t.speech_chars_median ?? "—"],
    ["發言句數，中位數（預設 2 到 5 句）", t.speech_sentences_median ?? "—"],
    ["句數不在 1 到 6 的發言", t.speeches_outside_sentence_range],
    ["每秒字數，中位數", t.cps_median ?? "—"],
    ["背後靈更新時間，中位數（秒）", sec(t.ghost_median_ms)],
    ["背後靈更新時間，最慢（秒）", sec(t.ghost_worst_ms)],
    ["發言後背後靈沒更新（次）", t.ghost_never_updated],
    ["沒有人舉手的回合", t.rounds_without_speaker],
    ["等不到結束的回合（逾時）", t.rounds_timed_out],
    ["錯誤事件", t.errors],
    ["會議的警告", t.warnings],
  ]), "");

  if (m.job) {
    L.push("## 會前閱讀", "");
    L.push(`狀態：${m.job.state}${m.job.error ? `；錯誤：${m.job.error}` : ""}${m.job.resumed ? "；曾經按過繼續" : ""}`, "");
    L.push(...table(["步驟", "狀態", "秒（伺服器）", "看到開始（秒）", "看到完成（秒）", "數量"], m.job.stages.map((s) => [
      `${s.label}（${s.id}）`, s.state + (s.skipped ? "（略過）" : ""), s.seconds ?? "—", sec(s.seen_running_ms), sec(s.seen_done_ms), JSON.stringify(s.counts),
    ])), "");
    L.push(`總數：${JSON.stringify(m.job.counts)}`, "");
    if (m.job.lines.length) L.push("工作回報的行：", "", ...m.job.lines.map((x) => `- ${x}`), "");
  }

  L.push("## 每一輪（作者說一次話）", "");
  L.push(...table(["#", "作者說", "對", "到第一個舉手", "手都回來", "第一個字", "第一位說完", "這一輪結束", "第一位", "舉手（座位：那一行）", "沒舉手"], m.turns.map((x, i) => [
    i + 1, (x.cut_of ? "（打斷）" : "") + x.text, x.to ?? "", sec(x.first_hand_ms), sec(x.hands_back_ms), sec(x.ttfw_ms), sec(x.first_said_ms), sec(x.round_ms),
    x.first_speaker?.name ?? "（沒有人）",
    x.raised.map((r) => `${r.name}${r.spoke_first ? "（先講，那一行事件裡沒有）" : `：${r.line}`}`).join("；"),
    x.asked ? x.passed.map((p) => p.name).join("、") : "（直接對座位說）",
  ])), "");
  L.push("「到第一個舉手」是第一個 `hand` 事件；伺服器等所有座位交卷才送，所以通常和「手都回來」同時。「手都回來」是這一輪的第一個 `turn` 事件。", "");

  L.push("## 每一段發言", "");
  L.push(...table(["#", "座位", "起因", "結果", "字數", "句數", "句數合格", "從輪到到第一個字（秒）", "時長（秒）", "每秒字數", "片數"], m.speeches.map((s) => [
    s.n, s.name, s.trigger, HOW[s.how] || s.how, s.chars, s.sentences, yes(s.sentences_ok), sec(s.turn_to_first_delta_ms), sec(s.duration_ms), s.cps ?? "—", s.deltas,
  ])), "");

  if (m.picks.length) {
    L.push("## 點名", "");
    L.push(...table(["座位", "那一行", "到輪到（秒）", "到第一個字（秒）", "到說完（秒）", "結果"], m.picks.map((p) => [
      p.name, p.line ?? "", sec(p.to_turn_ms), sec(p.to_first_delta_ms), sec(p.to_said_ms), OUTCOME[p.outcome] ?? p.outcome,
    ])), "");
  }

  L.push("## 座位與背後靈", "");
  const seatRows = m.seats.filter((s) => s.status_events.length || s.ghost.length);
  L.push(...table(["座位", "發言", "狀態事件", "連線變化", "每次發言後：背後靈更新（秒）／下一個狀態事件（秒）"], seatRows.map((s) => [
    s.name, s.speeches, s.status_events.length,
    s.link_changes.map((c) => `${sec(c.ms)} 秒 ${c.from}→${c.to}`).join("；") || "沒有變",
    s.ghost.map((g) => `${sec(g.updated_change_ms)}／${sec(g.next_status_ms)}`).join("；") || "—",
  ])), "");
  L.push("`updated` 只到秒，同一秒內的更新看不出變化；那時看「下一個狀態事件」。", "");

  L.push("## 查詢", "");
  L.push("事件和 `GET /api/meetings/{id}` 都沒有各座位的查詢清單；下面是從狀態事件的 `asking` 算出來的，和作者問搜尋人員的那幾次。", "");
  const spans = m.queries.seat_asking_spans;
  L.push(...table(["座位", "查詢中（開始秒 → 結束秒，共幾秒）"], spans.map((s) => [s.name, s.spans.map((x) => `${sec(x.start_ms)} → ${x.end_ms === null ? "沒結束" : sec(x.end_ms)}（${sec(x.ms)}）`).join("；")])), "");
  if (m.queries.on_disk) {
    L.push("`queries.jsonl`（有給 `--data` 才讀）：", "");
    L.push(...table(["座位", "問題", "狀態", "回答字數", "網頁數"], m.queries.on_disk.map((q) => [q.seat, q.question, q.state, (q.answer || "").length, (q.sources || []).length])), "");
  }

  L.push("## 問搜尋人員", "");
  L.push(...table(["問題", "結果", "到回答（秒）", "回答字數", "來源數", "錯誤"], m.searches.map((s) => [s.question, OUTCOME[s.outcome] ?? s.outcome, sec(s.answer_ms), s.answer_chars ?? "—", s.sources.length, s.error ?? ""]), Infinity), "");

  if (m.cutting || m.interrupts.length) {
    L.push("## 打斷", "");
    if (m.cutting) {
      L.push(`被打斷的發言：${m.cutting.speeches_cut}；原因：${Object.entries(m.cutting.by_reason).map(([k, v]) => `${k} ${v}`).join("、") || "—"}`, "");
      L.push("每一次判斷：", "");
      L.push(...table(["時間", "座位", "聽了幾字", "要打斷", "原因", "模型花（秒）", "有照做", "備註"], m.cutting.checks.map((c) => [
        offset(c.t_ms), c.name ?? c.seat, c.chars_heard, yes(c.cut), c.reason ?? "", sec(c.model_ms), yes(c.applied), c.note ?? "",
      ])), "");
    }
    L.push("打斷之後座位多久才停：", "");
    L.push(...table(["時間", "座位", "原因", "聽了幾字", "到 turn 回到作者（秒）", "最後一個字在打斷後（秒）"], m.interrupts.map((i) => [
      offset(i.t_post_ms), i.name ?? "", i.reason ?? "", i.chars_heard ?? "", sec(i.stopped_ms), sec(i.last_delta_after_ms),
    ])), "");
  }

  if (m.author_model) {
    L.push("## 作者模型", "");
    const a = m.author_model;
    L.push(...table(["項目", "值"], [["呼叫", a.calls], ["下一步", a.moves], ["要不要打斷", a.checks], ["失敗", a.failed], ["合計（秒）", a.total_s], ["中位數（秒）", sec(a.median_ms)], ["最慢（秒）", sec(a.worst_ms)]]), "");
    L.push("作者模型的時間不算在會議的時間裡：第一個字的時間從 `say` 送出去那一刻起算。", "");
    if (meta.moves?.length) {
      L.push("作者每一步的決定：", "");
      L.push(...table(["時間", "動作", "內容", "為什麼", "模型花（秒）"], meta.moves.map((x) => [
        offset(x.t_ms), x.move + (x.to ? `（對 ${x.to}）` : ""), x.text ?? x.seat ?? "", x.why ?? "", sec(x.model_ms),
      ])), "");
    }
  }

  L.push("## 錯誤", "");
  L.push(...table(["時間", "座位", "發生什麼", "作者可以做什麼"], m.errors.map((e) => [offset(e.ms), e.name ?? "", e.message, e.action]), Infinity), "");
  L.push("## 警告（會議的，原文）", "");
  L.push(...(m.warnings.length ? m.warnings.map((w) => `- ${w}`) : ["（沒有）"]), "");
  if (m.stream_notes.length) {
    L.push("## 事件串流", "");
    L.push(...table(["時間", "狀態", "說明"], m.stream_notes.map((n) => [offset(n.ms), n.state, n.detail])), "");
  }
  if (meta.anomalies?.length) {
    L.push("## 跑的時候遇到的", "");
    L.push(...meta.anomalies.map((a) => `- ${a}`), "");
  }
  return L.join("\n");
}
