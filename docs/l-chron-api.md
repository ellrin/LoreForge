# L-Chron API 契約（凍結）

`docs/l-chron.md` §10 的每條路由。型別名稱指 `commons/crates/lore-chron/src/types.rs`（JSON 即其 serde 形式）。要改這份文件，經主模型。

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
| GET | `/api/projects` | `?overview=true`（選用） | `[ProjectCard]`：`{project: Project, top: [ProgressRow ≤3]}`（依建立日排序） |
| POST | `/api/projects` | 空白：`{project: IntakeForm, draft?: Draft}`；從起手範例：`{starter: id, form: {name, summary, description, anchors}}` | `Project` 加 `ids`（起手範例的 id → 新 id；空白專案是 `{}`）。有 `draft` 時一起寫入積木；從範例建立時在寫入鎖內由 `lore_chron::starter::create_from` 做 |
| GET | `/api/projects/{pid}` | — | `{project, series: [SeriesDef], milestones: [Milestone], sources: [SourceDef], reminders: [Reminder]}` |
| PUT | `/api/projects/{pid}` | `Project` | `Project` |
| DELETE | `/api/projects/{pid}` | — | 204（整個資料夾進 `trash/`） |
| GET | `/api/starters` | — | `[{id, title, blurb, anchors: [{name, required}]}]` |

首頁選用 `overview=true` 時，每個 ProjectCard 另帶 `overview`。原有 `top` 及預設回應不變，不改專案磁碟格式。
- `pct` 依已知的根里程碑及其權重計算，全零權重時等權。無目標或全未知為 null。根里程碑有讀取缺口時 `incomplete=true`。
- `due` 是所有未完成里程碑中最近的期限，無期限為 null。
- `through` 為本機日期，`activity` 是截至當天共 84 日的日期到紀錄筆數對照，排除自動來源，不含正文、路徑及標籤。日期未列表示當日無紀錄，整欄為 null 表示讀取失敗。

## 紀錄

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects/{pid}/entries` | `?from&to&milestone&tag&q&limit` | `[Entry]`（有 `q` 或 `tag` 時走索引，Top-`limit`，預設 50） |
| POST | `/api/projects/{pid}/entries` | `Entry`（`id` 空＝新增） | `Entry` |
| PUT | `/api/projects/{pid}/entries/{eid}` | `Entry` | `Entry` |
| DELETE | `/api/projects/{pid}/entries/{eid}` | — | 204 |
| POST | `/api/suggest` | `{text, tags: [..], k?: 8}` | `[Suggestion]`（L-Brain 的連結建議，不用模型） |

## 數值

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| PUT | `/api/projects/{pid}/series` | `[SeriesDef]`（整份；加一檔股票 = 來源 + 數值）。讀取走 `GET /api/projects/{pid}` | `[SeriesDef]` |
| POST | `/api/projects/{pid}/series/{sid}/points` | `Point` | 204 |
| GET | `/api/projects/{pid}/series/{sid}/buckets` | `?from&to&period` | `[Bucket]` |

## 里程碑

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| PUT | `/api/projects/{pid}/milestones` | `[Milestone]`（整份；讀取走 `GET /api/projects/{pid}`） | `[Milestone]` |
| GET | `/api/projects/{pid}/progress` | — | `[ProgressRow]`：`{milestone: Id, title, parent, value: ProgressValue}`，樹的先序 |
| POST | `/api/projects/{pid}/progress/preview` | `Milestone` | `ProgressValue`（改算法前先看新值） |
| PUT | `/api/projects/{pid}/anchors` | `{anchor, date, dry_run: bool}` | `[Shift]`；`dry_run=false` 時同時寫入 |

## 時間軸、摘要、動態

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects/{pid}/timeline` | `?from&to&zoom=day/week/month&milestone&tag&folder` | `[TimelineCell]`：`{start, end, digest?: string, entries: [Entry], values: [{series, value}], done: [Id], feed: [FeedItem]}` |
| GET | `/api/projects/{pid}/digests` | `?period=day/week/month&from&to` | `[Digest]` |
| POST | `/api/projects/{pid}/digests/rebuild` | `{period: DigestPeriod}` | `Digest`（輸入沒變就直接回舊的） |
| GET | `/api/projects/{pid}/feed` | `?folder&month=YYYY-MM`（預設本月） | `[FeedItem]` |
| GET | `/api/projects/{pid}/feed/folders` | — | `[{folder, months: [..]}]` |

## 來源

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects/{pid}/sources` | — | `[{source: SourceDef, last: RunReport?, next: datetime?}]`（每個來源只有一份「上次執行」紀錄，由爬取層保管；`next` 由 `ch_crawl::next_due` 算，過去的時間 = 現在就該跑） |
| PUT | `/api/projects/{pid}/sources` | `[SourceDef]` | `[SourceDef]` |
| POST | `/api/projects/{pid}/sources/{sid}/run` | — | `RunReport`（立刻抓；和 `lorechron-cli due` 共用每個來源一把鎖，另一邊正在跑同一個來源時回 409） |
| POST | `/api/projects/{pid}/sources/{sid}/forget` | — | `{freed: bytes}` |
| POST | `/api/sources/extract` | `{url, want}` | `{rule: ExtractRule, value}`（作者確認後再 PUT sources）。網頁經爬取層讀取：遵守 robots.txt 與同站間隔，不允許時回 503 |
| GET | `/api/cache` | — | `{bytes}` |
| POST | `/api/cache/purge` | — | `{freed}` |

## 版面

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/projects/{pid}/layouts` | — | `[LayoutMeta]` |
| GET | `/api/projects/{pid}/layouts/{lid}` | — | `{meta: LayoutMeta, spec: Spec, anchors: [HeroAnchor], hero_url?: string}` |
| GET | `/api/projects/{pid}/layouts/{lid}/hero` | — | 圖檔（`image/png`、`image/jpeg`、`image/webp` 或 `image/svg+xml`；副檔名依生成時的 mime） |
| GET | `/api/projects/{pid}/layouts/current` | — | 同上，另加 `fallback: bool`；還沒選版面時是退路版面（純清單），`meta` 為 null |
| PUT | `/api/projects/{pid}/layouts/current` | `{lid}` | `Project` |
| POST | `/api/projects/{pid}/layouts/round` | `{keep: [lid], prompt}` | `{job, plan: RoundPlan}` |

## 建立流程與一句話

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| POST | `/api/intake/questions` | `IntakeForm` | `[Question]` |
| POST | `/api/intake/draft` | `Intake` | `Draft` |
| POST | `/api/quick` | `{text, project?: Id, from?: "le"}` | `Preview`（不寫入） |
| POST | `/api/quick/commit` | `{preview: Preview, project?: Id}`（可改過） | `{entry?: Entry, milestone?: Milestone}` |

## 給其他 app

| 方法 | 路徑 | 請求 | 回應 |
|---|---|---|---|
| GET | `/api/today` | — | `{date, entries: n, due: [ProgressRow], behind: [ProgressRow]}`（L-Deck widget、L-Echo）。到期與落後由共用的 `lore_chron::today::summary` 算，L-Echo 的鈴鐺數字用同一個函式（`Today::bell()`，到期∪落後、每個里程碑只算一次）；沒有「待確認」數 |
| GET | `/api/jobs/{id}` | `?wait=秒&after=seq` | `{state: running/done/failed, message, seq, result?}` |
| GET | `/api/settings` | — | `Settings` 加 `schedule: "installed" / "missing"`（背景排程 `~/Library/LaunchAgents/com.loreforge.lorechron.due.plist` 是否安裝；非 macOS 一律 `missing`） |
| PUT | `/api/settings` | `Settings`（每日回顧時間等） | 同 GET |

**共用路由**：`/api/engines*`、`/api/voice*`、`/api/lore/focus*`（id `ch`），以及 `lore_shell::FILES`。

## 其他 app 直接寫入（沒有收件匣、沒有待確認）

- 資料層是共用 crate `commons/crates/lore-chron`（像 L-Brain 的 kb-core）：L-Echo 等 app 直接用它的 `Store`、`ops::quick_ask`、`ops::apply_preview` 讀寫 `private/LoreChron/`，L-Chron 不必開著。
- 寫入時拿 `Store::lock`；寫完後 L-Chron 的索引在下一次讀取前同步（`Index::sync` 只重讀有變的月檔），所以搜尋、一句話、建議、依標籤列紀錄都看得到別的 app 剛寫的東西。
- 一句話流程：`/api/quick` 回 `Preview`（不寫入）→ 作者確認 → `/api/quick/commit`（或 app 自己呼叫 `ops::apply_preview`）。

## 提醒

提醒不走 API：`lorechron-cli due`（launchd 每 15 分鐘；server 自己不跑計時器）把到期的提醒寫進 macOS「提醒事項」的清單「L-Chron」（見 `docs/l-chron.md` §4.7）。

## 連結

- `lore-ch://project/<pid>`
- `lore-ch://project/<pid>/timeline?milestone=<mid>`
- `lore-ch://entry/<pid>/<eid>`
