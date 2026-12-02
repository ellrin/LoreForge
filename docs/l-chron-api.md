# L-Chron API 契約（凍結）

`docs/l-chron.md` §10 的每條路由。型別名稱指 `L-Chron/crates/core/src/types.rs`（JSON 即其 serde 形式）。要改這份文件，經主模型。

## 通則

- 只綁 `127.0.0.1`，埠由系統給，登記在 `ports.json`，短代號 `ch`。
- 日期一律 `YYYY-MM-DD`；時間 `HH:MM`。
- **錯誤格式**：`{"error": "繁體中文訊息"}`。
  - 400：參數不對。
  - 404：找不到。
  - 409：檔案在外面被改過，或寫入鎖被占用。
  - 422：內容驗證沒過，另附 `{"issues": [...]}`。
  - 503：模型或另一個 app 不能用。
- 寫入都經 `Store::lock`；鎖在 2 秒內拿不到就回 409。
- 需要模型的路由一律先回**預覽**（不寫入），另有 `commit` 路由寫入。只有版面生成是背景工作（回 `{"job": id}`）。
- 背景工作：`GET /api/jobs/{id}?wait=25` 是長輪詢，最多等 25 秒，有變化就回。

## 專案

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects` | `?archived=0/1` | `[ProjectCard]`：`{project: Project, top: [ProgressRow ≤3], today: {entries, due, behind}}` |
| POST | `/api/projects` | `{project: Project 或 IntakeForm, draft?: Draft}` | `Project`（給新 id；有 `draft` 時一起寫入積木） |
| GET | `/api/projects/{pid}` | — | `{project, series: [SeriesDef], milestones: [Milestone], sources: [SourceDef], reminders: [Reminder]}` |
| PUT | `/api/projects/{pid}` | `Project` | `Project` |
| DELETE | `/api/projects/{pid}` | — | 204（整個資料夾進 `trash/`） |
| POST | `/api/projects/{pid}/archive` | `{archived: bool}` | `Project` |
| PUT | `/api/projects/order` | `[pid…]` | 204 |
| POST | `/api/projects/{pid}/starter` | `{save_as: "名稱"}` | `{starter: id}`（存成作者自己的起手範例） |
| GET | `/api/starters` | — | `[{id, title, blurb, layouts: [lid]}]` |

## 紀錄

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects/{pid}/entries` | `?from&to&milestone&tag&q&limit` | `[Entry]`（有 `q` 或 `tag` 時走索引，Top-`limit`，預設 50） |
| POST | `/api/projects/{pid}/entries` | `Entry`（`id` 空＝新增） | `Entry` |
| PUT | `/api/projects/{pid}/entries/{eid}` | `Entry` | `Entry` |
| DELETE | `/api/projects/{pid}/entries/{eid}` | — | 204 |
| POST | `/api/suggest` | `{text, tags: [..], k?: 8}` | `[Suggestion]`（不用模型） |
| POST | `/api/suggest/used` | `{urls: [..]}` | 204 |

## 數值

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects/{pid}/series` | — | `[SeriesDef]` |
| PUT | `/api/projects/{pid}/series` | `[SeriesDef]` | `[SeriesDef]` |
| GET | `/api/projects/{pid}/series/{sid}/points` | `?from&to` | `[Point]` |
| POST | `/api/projects/{pid}/series/{sid}/points` | `Point` | 204 |
| GET | `/api/projects/{pid}/series/{sid}/buckets` | `?from&to&period` | `[Bucket]` |

## 里程碑

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects/{pid}/milestones` | — | `[Milestone]` |
| PUT | `/api/projects/{pid}/milestones` | `[Milestone]`（整份） | `[Milestone]` |
| POST | `/api/projects/{pid}/milestones` | `Milestone`（新增一個） | `Milestone` |
| DELETE | `/api/projects/{pid}/milestones/{mid}` | `?children=keep/delete` | 204 |
| GET | `/api/projects/{pid}/progress` | — | `[ProgressRow]`：`{milestone: Id, title, parent, value: ProgressValue}`，樹的先序 |
| GET | `/api/projects/{pid}/progress/history` | `?mid&from&to` | `[[date, pct]]` |
| POST | `/api/projects/{pid}/progress/preview` | `Milestone` | `ProgressValue`（改算法前先看新值） |
| PUT | `/api/projects/{pid}/anchors` | `{anchor, date, dry_run: bool}` | `[Shift]`；`dry_run=false` 時同時寫入 |

## 時間軸、摘要、動態

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects/{pid}/timeline` | `?from&to&zoom=day/week/month&milestone&tag&folder` | `[TimelineCell]`：`{start, end, digest?: string, entries: [Entry], values: [{series, value}], done: [Id], feed: [FeedItem]}` |
| GET | `/api/projects/{pid}/digests` | `?period=day/week/month&from&to` | `[Digest]` |
| POST | `/api/projects/{pid}/digests/rebuild` | `{period: DigestPeriod}` | `Digest`（輸入沒變就直接回舊的） |
| GET | `/api/projects/{pid}/feed` | `?folder&month=YYYY-MM&q` | `[FeedItem]` |
| GET | `/api/projects/{pid}/feed/folders` | — | `[{folder, months: [..]}]` |

## 來源

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects/{pid}/sources` | — | `[{source: SourceDef, last: RunReport?, next: datetime?}]` |
| PUT | `/api/projects/{pid}/sources` | `[SourceDef]` | `[SourceDef]` |
| POST | `/api/projects/{pid}/sources/{sid}/run` | — | `RunReport` |
| POST | `/api/projects/{pid}/sources/{sid}/forget` | — | `{freed: bytes}` |
| POST | `/api/sources/extract` | `{url, want}` | `{rule: ExtractRule, value}`（作者確認後再 PUT sources） |
| GET | `/api/cache` | — | `{bytes}` |
| POST | `/api/cache/purge` | — | `{freed}` |

## 版面

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects/{pid}/layouts` | — | `[LayoutMeta]` |
| GET | `/api/projects/{pid}/layouts/{lid}` | — | `{meta: LayoutMeta, spec: Spec, anchors: [HeroAnchor], hero_url?: string}` |
| GET | `/api/projects/{pid}/layouts/{lid}/hero` | — | 圖檔（`image/png` 或 `image/svg+xml`） |
| GET | `/api/projects/{pid}/layouts/current` | — | 同上，另加 `fallback: bool`；還沒選版面時是退路版面（最接近的起手範例改寫到這個專案，否則純清單），`meta` 為 null |
| PUT | `/api/projects/{pid}/layouts/current` | `{lid}` | `Project` |
| POST | `/api/projects/{pid}/layouts/round` | `{keep: [lid], prompt}` | `{job, plan: RoundPlan}` |
| PUT | `/api/projects/{pid}/layouts/{lid}/anchors` | `[HeroAnchor]` | `[HeroAnchor]`（作者拖過的標 `manual`） |
| GET | `/api/blocks` | — | `[{kind, doc}]`（元件登記表） |

## 建立流程與一句話

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| POST | `/api/intake/questions` | `IntakeForm` | `[Question]` |
| POST | `/api/intake/draft` | `Intake` | `Draft` |
| POST | `/api/quick` | `{text, project?: Id, from?: "le"}` | `Preview`（不寫入） |
| POST | `/api/quick/commit` | `{preview: Preview, project?: Id}`（可改過） | `{entry?: Entry, milestone?: Milestone}` |
| GET | `/api/pending` | — | `[Preview]`（收件匣處理後等確認的） |
| POST | `/api/pending/{id}/commit` | `{preview?: Preview}` | 同 `quick/commit` |
| DELETE | `/api/pending/{id}` | — | 204 |

## 給其他 app

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/today` | — | `{date, entries: n, due: [ProgressRow], behind: [ProgressRow], reminders: [{project, text}], pending: n}`（L-Deck widget、L-Echo） |
| GET | `/api/jobs/{id}` | `?wait=秒` | `{state: running/done/failed, progress: 0–1, message, result?}` |
| GET | `/api/settings` | — | `Settings` |
| PUT | `/api/settings` | `Settings` | `Settings` |

**共用路由**：`/api/engines*`、`/api/voice*`、`/api/lore/focus*`（id `ch`），以及 `lore_shell::FILES`。

## 收件匣（L-Chron 沒開時，其他 app 的檔案約定）

- 寫入：`private/LoreChron/inbox/<id>.json`，內容是 `InboxItem`。
  - `id` 以 `i_` 開頭，後面只用 `[A-Za-z0-9_]`。
  - 先寫暫存檔再改名。
- 不寫其他任何檔案。
- L-Chron（或 `lorechron-cli due`）讀到後：
  - 解析成 `Preview`，放進 `pending/`。
  - 刪掉收件匣的檔案。
  - 作者在 L-Chron 確認才寫入。

## 連結

- `lore-ch://project/<pid>`
- `lore-ch://project/<pid>/timeline?milestone=<mid>`
- `lore-ch://entry/<pid>/<eid>`
