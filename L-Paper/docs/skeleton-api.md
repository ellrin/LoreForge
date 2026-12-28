# 骨架（skeleton）— 前後端合約

Design: [`docs/long-paper.md`](../../docs/long-paper.md) §G. This file is the contract between
`pc-server` and `ui/skeleton.js`. The fixture
[`crates/core/tests/fixtures/skeleton_view.json`](../crates/core/tests/fixtures/skeleton_view.json)
is one full `View`; a core test reads it into the Rust types and writes it back unchanged, and the
front-end demo (`ui/skeleton-demo.html`) draws it. Change the three together.

All routes are under `/api/papers/{name}/draft/skeleton`. Every POST answers with the new `View`
(same as GET) unless noted. Errors: 4xx/5xx with a plain-text reason in Traditional Chinese.
Field names are snake_case. Ids are stable for the life of the skeleton and never reused.

## View

```jsonc
{
  "rev": 12,                    // grows with every change; the page drops answers older than what it shows
  "exists": true,               // false: no skeleton yet (the page offers 素材清單 → 排骨架, or 改用骨架)
  "can_convert": false,         // an old session with groups/outline/drafts that /convert can turn into a skeleton
  "job": null,                  // or { "kind": "plan|save|write|convert", "label": "排骨架", "done": 3, "total": 8, "error": "" }
  "dirty": false,               // edits since the last 暫存
  "can_undo": true,
  "targets": { "figure": [4, 7], "table": [2, 4], "equation": [3, 10] },   // the journal's habit, or null
  "inventory": [ Inv ],
  "unused_results": [ UnusedResult ],   // optional: unallocated ResultTables in the evidence layer
  "sections": [ Section ],
  "threads": [ Thread ],        // in the order they are asked
  "next": "q7"                  // the open thread to show now, or null
}
```

```jsonc
// Inv — one thing the paper could present
{ "id": "v3", "kind": "finding|table|figure|flow|equation|algorithm",
  "title": "…", "note": "…",            // what it would support
  "evidence": ["E2", "T3"],             // record ids that exist
  "label": "tab:main",                  // what the text \ref's ("" for a finding)
  "keep": true, "by_author": false, "pending": false,
  "tool": "table|plot|flow|image|equation|algorithm|",
  "motive": "main_value", "readiness": "ready|partial|awaiting|conflict", "author_locked": false }

// Section
{ "id": "s3", "title": "Results", "role": "results",   // introduction|related|methods|results|discussion|conclusion|other
  "blocks": [ Block ] }

// Block — a frame around a few paragraphs
{ "id": "b4", "title": "解釋表 1", "purpose": "…",
  "of": "b2",                           // the block or paragraph it expands, or null
  "paras": [ Para ] }

// Para
{ "id": "p9", "kind": "Results key result",   // a paragraph type of the author's style, or ""
  "say": "缺漏讓誤報變多",                       // concise paragraph headline (6–14 zh-TW chars)
  "points": [ { "id": "pt1", "text": "…", "detail": "", "floats": ["tab:main"], "sources": ["E2"], "from": "q7" } ],
  "link_prev": "…", "link_next": "…",          // how it follows / hands over (kept in detail drawer)
  "jump": null,                                // or { "why": "…", "fix": "…" }: too far from the paragraph before
  "floats": ["tab:main"], "cites": ["key2024"], "sources": ["E2"], "pending": ["P1"],
  "evidence_ids": ["E2", "P1", "tab:main"],    // normalized evidence ids for incremental impact tracking
  "evidence_hash": "…",                        // FNV-1a hash of bound evidence when written
  "update_badge": "",                          // optional: "有更新" | "待核" from multi-file intake
  "text": "",                                  // LaTeX prose once written
  "state": "outline|points|text|done",
  "busy": null,                                // or "fill|write|refine|repair"
  "problems": ["…"],                           // checks on `text`
  "reason": "",                                // the author's reason for adding / moving it, until the next 暫存
  "touched": false,                            // edited since the last 暫存
  "hand": true }                               // only when the text is the author's (typed or accepted)

// Thread — one entry in the margin, anchored to a paragraph or a block
{ "id": "q7", "anchor": "p9",
  "kind": "conflict|choice|missing|note|edit|refine|verify",
  "status": "open|answered|skipped|done",       // answered = sent, being folded in; done = folded in
  "question": "…",
  "options": [ { "id": "o1", "text": "…" } ],
  "messages": [ { "who": "ai|me", "text": "…" } ],
  "conclusion": "…",                            // one line once done
  "changes": [ Change ],                        // edit / refine / verify threads
  "verify": { "ref_key": "chen2020chest", "verdict": "supported|partial|unsupported|insufficient", "source_label": "…", "quotes": [ { "text": "…", "page": 4 } ] } } // verify threads only (omitted otherwise)

// Change
{ "id": "c1", "target": "p9", "field": "say|link_prev|link_next|purpose|text|points|cites",
  "before": "…", "after": "…", "why": "…",
  "state": "proposed|applied|reverted|rejected" }   // edit: applied (revertible); refine/verify: proposed
```

A block's state is the lowest state of its paragraphs (the page works it out), and so is the number of
questions still open in it. The planner seeds `points` from the record (`from: null`): a paragraph with at
least one point starts as `points`. `rev` grows with every change, also a background one, and two GETs with
nothing changed in between carry the same `rev` (the page redraws only on a new `rev`). A removed
paragraph's open threads are dropped; its finished ones move to its block.

## Routes

| Method | Path | Body | Does |
|---|---|---|---|
| GET | `` | | the `View` |
| POST | `/inventory` | `{ "keep": ["v1"], "add": [{ "kind", "title", "note" }] }` | the author's choice of what to present (`keep` = every kept id) |
| POST | `/plan` | `{ "redo": false }` | plan the skeleton in the background (`job.kind = "plan"`); `redo` replaces an existing one after an archive copy |
| POST | `/ops` | `{ "ops": [ Op ] }` | edits, applied in order under the lock; never calls a model |
| POST | `/save` | `{}` | 暫存: repair what was touched and its neighbours (background, `job.kind = "save"`); makes `edit` threads |
| POST | `/answer` | `{ "thread", "text", "picked": ["o1"], "skip": false }` | answers at once with `next` moved on; the fold-in runs in the background (`para.busy = "fill"`) |
| POST | `/note` | `{ "anchor", "text" }` | the author says something about a paragraph or block unasked: a `note` thread (or routed to `verify` when asking to check a citation) |
| POST | `/verify` | `{ "anchor", "ref_key", "claim" }` | verify whether `ref_key` supports the paragraph/claim using local PDF, L-Reader notes, online abstract, and library notes (`para.busy = "verify"`) |
| POST | `/write` | `{ "id" }` | a paragraph id: (re)write that paragraph. A block, a section or `"all"`: write only the paragraphs whose `text` is empty; text that is there is never replaced (background, `para.busy = "write"`) |
| POST | `/why` | `{ "model"? }` | `choice` threads "why did it come out so?" on the main results worth asking about (at most 3), once per skeleton; `/plan` does this by itself |
| POST | `/pregen` | `{ "model"? }` | writes in the background the paragraphs with no open question, and redoes a text older than an answer it uses unless it is the author's, done, or has a proposed change |
| POST | `/refine` | `{ "para", "preset": "wording|style|check" }` | a `refine` thread with proposed changes |
| POST | `/change` | `{ "thread", "change", "accept": true }` | take or drop one change (`edit`: false = revert) |
| GET | `/style` | | `StyleReport` |
| POST | `/convert` | `{}` | an old session → a skeleton (archive copy first) |
| POST | `/place` | `{ "section": "s3" }` or `{}` | 放進論文 (all sections when empty); an error when nothing could be placed. The reply is the `View`, with `warnings: [string]` added only when something went wrong on the way (a table left out, a layout note) |

`/place` keeps what its `warnings` say, so they can be looked up after the reply is gone: what the card's findings
do not already hold becomes a closed `missing` thread, and what was decided for each table is in the paper's
`table-decisions.json`. `warnings` is no field of the `View`: a GET never carries it.

```jsonc
// Op
{ "op": "add_para",  "block": "b4", "at": 2, "say": "", "reason": "" }      // → new id in the View
{ "op": "add_block", "section": "s3", "at": 1, "title": "", "of": null }
{ "op": "remove",    "id": "p9" }                                            // a paragraph, or a block with its paragraphs
{ "op": "move",      "id": "p9", "to": "b5", "at": 0, "reason": "" }         // a paragraph into a block; a block into a section
{ "op": "edit",      "id": "p9", "fields": { "say": "…" } }                  // para: say kind text points cites; block: title purpose of
{ "op": "reason",    "id": "p9", "reason": "…" }
{ "op": "done",      "id": "p9", "done": true }                              // 細修 finished (state text ⇄ done)
{ "op": "undo" }
```

The page polls GET every 800 ms while `job` is set or any paragraph is `busy` or any thread is `answered`.

```jsonc
// StyleReport
{ "sections": [ { "id": "s3", "title": "Results",
    "rows": [ { "id": "sentence_words", "label": "每句字數", "mine": [17, 25], "draft": 31.5, "ok": false } ],
    "paras": [ { "id": "p9", "issues": ["句長變化太小"] } ] } ] }
```

## As built (differences worth knowing)

- 結果段 (with a confirmed card) is written from the rule leaves (`L-Paper/rules/`, replaced file by file by the
  workspace's `rules/`): the root leaf, `results/main|secondary` and the inputs that leaf names. `/write` takes
  `"results": "each"` (default) or `"section"` (one call for the section); the page sends neither.
- Conclusion first: `/plan` on a confirmed card with no take-home message stored (research paper) does not plan.
  A job `takeaway` asks one `choice` thread on the anchor `takeaway` (no paragraph; the page shows it on top,
  alone before a plan): its first line says which study, then three options, `sentence（建議）\n根據：…\n風險：…`. Answering or skipping it starts the plan.
  The sentence is stored in the session (`takeaway`, never `key_value`), and goes to the planner, the why
  questions and the Discussion, Conclusion and Abstract writers; Results writers get it as unstated context.
  While it is open, `/plan` changes nothing.
- Only a result that carries the take-home message, or surprises, is asked about; an empty list is fine. Open why
  questions come before the planner's in `next`. A `data` mark needs a comparison in the record that tests that
  very reason, or it becomes a conjecture. A changed answer marks (`problems`) the result paragraph and the
  Discussion, Conclusion and Abstract paragraphs sharing a record, table or figure with it, or naming none
  (limitations aside); those are redone after the last open why question.
- A plan's `left_out` (record facts given no paragraph) become closed `missing` threads. A Discussion
  paragraph's `explains` (ids of the Results paragraphs it interprets; absent when empty) picks its claims and reasons.
- A why question states its premise in lines (主要比較／次要分析／探索性分析, 資料, 模型, 結果, the question). A second
  call (`pc-draft-why-check`) takes out options that contradict the take-home message or another main finding, or
  call the study worthless, reasons that could not move the number, and weaknesses of the study; under 2 left,
  one redraft. A real weakness stays as a closed `missing` thread on its paragraph (可考慮寫成限制). The first option is marked 建議.
- A why thread's options end with their mark (數據撐得住／推測) and 只描述，不解釋. Picking one sets
  `para.result_reason` `{ "text", "basis": "data|conjecture|none" }` at once, without a model call.
- Words typed on either kind (`/answer` `text`): `pc-draft-reply` says whether they answer. An answer is stored as
  typed; anything else (an objection, a question back, pasted material) redrafts the question with them and leaves
  it open. They stay in the thread's messages.

- A `job` that failed stays in the view with `error` set until the next action clears it; the page stops polling on it.
- `/convert` of a session that has no outline yet is a background job (`job.kind = "convert"`, `exists` still false
  in the answer). The interview's answers come over as `note` threads with status `done`.
- `/refine` works in the background: the answer has `busy = "refine"` on the paragraph, the `refine` thread comes later.
  When its last change is taken or dropped the thread is `done` with a one-line conclusion.
- Removing a whole block moves its finished threads to the section id.
- An answer folded into a paragraph that already has text adds the problem `有新的回答還沒寫進文字` to it
  (gone when the paragraph is written again).
- Numbers in `StyleReport` are floats; `mine` is null when the author's side is not known, and `[x, x]` for one typical value.
