# L-Chron：專案的歷史與進度

文中的飲食、股票、日文、機器人、旅遊等**只是起手範例與檢查設計用的例子**（資料，不是功能），程式裡不認識任何主題。API 的每條路由見 `docs/l-chron-api.md`。

## 0. 已定案

| 項目 | 決定 |
|---|---|
| 名稱 | **L-Chron**。資料識別字 `LoreChron`（`private/LoreChron/`、keychain service、環境變數前綴 `LORECHRON_`），埠短代號 `ch`，連結 `lore-ch://`。既有的 `lore-flow`（流程圖）不改。 |
| 主題 | 程式不認識任何主題。打開只有「＋」；專案要什麼功能，是建立時由起手範例或 LLM 提議、作者確認。 |
| 主視覺 | 由 LLM 生圖（`lore-llm` 的圖像輸出，只有 agy 能畫），失敗時退到 SVG。 |
| 預設模型 | Gemini（透過 Antigravity CLI `agy`）與 Claude Code 訂閱，都走 `lore-llm`。 |
| 抓來的資料 | **不留原文**。每則只留兩三句摘要＋連結，純文字，依「資料夾／月份」永久保存。 |
| 來源 | 只有 `feed`（RSS／Atom）與 `page`（單頁＋擷取規則）。 |
| 背景 | server 內沒有計時器；launchd 每 15 分鐘跑 `lorechron-cli due`。 |

## 1. 定位：和 L-Brain 的分工

| | L-Brain | L-Chron |
|---|---|---|
| 存的是 | 知識：我**知道**什麼 | 歷史：我**做了**什麼、還差多少 |
| 單位 | 卡片、連結、標籤 | 專案、紀錄、數值、里程碑、動態 |
| 時間 | 次要（複習排程） | 主軸（日／週／月） |
| 串連 | 大量、網狀 | 少量，指向別處（卡片、論文、檔案、網址） |

L-Chron 不複製知識，只**指向**它；L-Brain 不存日誌。寫紀錄時，L-Chron 用 L-Brain 的卡片當連結建議（§12A-6），作者接受才加進 `refs`。

## 2. 設計原則

1. **積木固定，組合可變。** 後端只有 §4 的積木與固定 API。一個專案就是一組積木的設定；LLM 只能選積木、填參數，不能新增功能。
2. **畫面可變，資料與 API 不變。** 儀表板是一份 JSON spec（§8），前端只畫白名單元件；換版面不影響資料。
3. **AI 的改動都先預覽。** 建立草稿、一句話新增、抓取規則，都是先顯示、作者確認才寫入。
4. **檔案為準。** 原子寫入、不覆蓋、刪除進 `trash/`；`private/LoreChron/` 是獨立的私人 git repo；SQLite 只是可重建的索引。
5. **抓來的東西只留摘要。** 原文只在記憶體裡處理，從不落地。
6. **其他 app 沒開也能用。** 資料層是共用 crate `commons/crates/lore-chron`；L-Echo 直接用它讀寫，L-Chron 開不開都一樣。讀別的 app 的資料一律唯讀。

## 3. 名詞

| 名詞 | 意思 |
|---|---|
| 專案 | 一件持續的事或一個事件。 |
| 紀錄（entry） | 某一天的一筆內容：文字、標籤、指向別處的連結、附帶的數值。 |
| 數值（series） | 隨時間記的一個量：體重、蔬菜種類、讀完的論文數、收盤價…… |
| 里程碑（milestone） | 一個目標，可以有子目標；有或沒有期限；有一種算進度的方法。 |
| 錨定日（anchor） | 專案裡的關鍵日期（出發日、考試日），期限可以寫成「錨定日前 N 天」。 |
| 來源（source） | 自動帶進資料的管道：RSS／Atom 或單一網頁。 |
| 動態（feed） | 來源帶進來的訊息，每則兩三句摘要＋連結，依資料夾／月份存。 |
| 摘要（digest） | 日／週／月的總結，由 LLM 從紀錄與動態產生。 |
| 版面（layout） | 儀表板的 JSON spec；每個專案可以有很多版，選一版用。 |
| 主視覺（hero） | 版面上的大圖＋錨點；錨點連到里程碑，拉線顯示進度。 |
| 起手範例（starter） | 一份做好的專案（里程碑、數值、來源、提醒、版面）；建立時整份複製。 |

## 4. 積木（後端固定的能力）

型別都在 `commons/crates/lore-chron/src/types.rs`（凍結，要改經主模型）。

### 4.1 紀錄
`{id, date, time?, text, tags[], refs[], milestone?, values{series: number | names[]}, origin}`
- `origin`：`manual | voice | echo | source | import | app`。
- `refs`：`lore-kb://node/<id>`、`lore-lr://paper/<sha>`、`lore-ch://…`、檔案路徑、網址。

### 4.2 數值
`{id, name, unit, kind, period, aggregate, tags}`
- `kind`：`number`（體重、價格）、`count`（今天背了幾個字）、`set`（今天吃了哪些蔬菜：記名稱，彙整時算不重複數）。
- `aggregate`（依 `period` 日／週／月彙整）：`last | sum | avg | min | max | unique`。
- 例：「每週蔬菜種類」= `kind=set, period=week, aggregate=unique`。

### 4.3 里程碑與進度
`{id, parent?, title, tags, start?, created, deadline?, weight (預設 1), order, done_at?, progress}`

`deadline`：沒有（無期限）、絕對日期，或相對錨定日 `{anchor, offset_days}`。

`progress` 只能是下列八種之一，算出 0–100（上下限截斷）：

| 種類 | 參數 | 算法 |
|---|---|---|
| `manual` | `pct` | 作者自己拉 |
| `checklist` | `items[{text, done}]` | 勾選數 ÷ 總數 |
| `counter` | `series, target, baseline?` | （baseline ＋ 開始後的累計）÷ target |
| `series_goal` | `series, target, baseline` | （目前值 − baseline）÷（target − baseline），往下降的目標（體重）也成立 |
| `children` | — | 子項依 `weight` 加權平均 |
| `brain` | `query{tags}` | 符合標籤的 L-Brain 卡片中，狀態為 known 的比例（唯讀） |
| `reader` | `papers[]` 或 `folder` | 每篇已懂段落 ÷ 全部段落，再取平均（L-Reader 的 `reading.json`，唯讀） |
| `folder` | `path, done` | 資料夾內檔案中符合規則的比例；規則只有 `ReaderUnderstood{min_pct}`（PDF 已懂段落達 `min_pct`）；檔案經 `lore-catalog` 唯讀取得 |

讀不到對方 app 的資料時，`ProgressValue.known = false`，畫面顯示「讀不到」，不顯示 0 %。

**期限狀態**（有期限才算）：
- 預期進度 = 已過天數 ÷（期限 − 開始），開始預設為建立日。
- 實際 ≥ 100 → `done`；過了期限 → `overdue`；實際 < 預期 − 10 個百分點 → `behind`；其他 → `on_track`。
- 無期限的里程碑只顯示百分比，不算狀態。

進度每次現算，不存快照、不存歷史。

### 4.4 錨定日
`{name, date}`。改日期 → 所有相對期限跟著平移；畫面先列出受影響的里程碑（`dry_run`），作者確認才寫入。

### 4.5 來源
`{id, name, kind, folder, schedule, outputs, paused, tags}`
- `kind` 只有兩種：
  - `feed`：RSS／Atom，`url`。
  - `page`：單一網頁，`url` ＋擷取規則（§9.5）。
- `folder`：動態存放的資料夾名稱（作者可改）。
- `schedule`：`manual`、`daily`（`at` 時刻）、`weekly`（星期幾＋時刻）。沒有「每 N 小時」。
- `outputs`：寫動態（預設）、把擷取到的數字寫進某個數值，或兩者。
- 每個來源只有一份「上次執行」紀錄（由爬取層保管），執行時持有一把鎖；排程與「立即執行」共用，同一個來源不會同時跑兩次。

### 4.6 摘要
日／週／月。內容 = 該期間的紀錄＋動態＋數值變化＋完成的里程碑。只在內容變了（輸入的雜湊不同）時才重生。

### 4.7 提醒
`{id, when, text}`；`when` 是每日回顧、期限前 N 天、或錨定日前 N 天。寫進 macOS 原生「提醒事項」的清單「L-Chron」（AppleScript `osascript`，只在 macOS；別的系統安靜略過）。每一筆的內文帶標記 `[lore-ch:<專案>/<提醒或里程碑 id>]`，重跑時找到同一筆就更新，不會重複；里程碑完成或被刪掉、提醒本身被刪掉，它的提醒就標成完成。期限前 N 天、錨定日前 N 天，是當天 09:00 到期的一筆；每日回顧（`chron.toml`）與專案自己的每日提醒是「滾動」的一筆，每天往前挪到當天該時間（提醒事項的 AppleScript 沒有重複規則），文字「今天做了什麼？記到 L-Chron」。作者自己勾掉的不會再被打開（滾動的那筆隔天才回來）。L-Deck 的提醒 widget 和 iPhone 因此都看得到。程式在 `L-Chron/crates/server/src/reminders.rs`，用 `Runner` 介面隔開 `osascript`，測試用假的。

### 4.8 例子只是積木的組合（驗證用，不寫進程式）

| 例子 | 數值 | 里程碑 | 來源 | 錨定日 |
|---|---|---|---|---|
| 飲食健身 | 體重 `number`、蔬菜 `set/week/unique`、運動分鐘 `count` | 可沒有 | — | 體檢日（選填） |
| 股票 | 收盤價 `number` | — | `feed`（新聞）、`page`（當天股價） | — |
| 機器人研究 | 讀完論文數 | 視覺／RL…各一個，`reader` 或 `folder`，實驗用 `checklist` | `feed`（arXiv） | — |
| 日文 N1 | 單字數 `count`、模考分數 `number` | 階段、單字 `counter`、文法 `brain` | — | 考試日（必填） |
| 旅遊 | 預算 `number` | 護照、簽證、機票…（相對出發日） | — | 出發日（必填） |

## 5. 資料格式

```
private/LoreChron/                       # 私人 git repo
  chron.toml                             # 設定：每日回顧時間、標籤別名
  projects/<pid>/
    project.toml                         # 名稱、描述、標籤、錨定日、選定版面、起手範例、建立時的問答
    milestones.json
    series.toml                          # 數值的定義
    series/<sid>.csv                     # date,value,note（set 種類：value 為名稱，以 ; 相連）
    entries/<YYYY>/<MM>.jsonl            # 一行一筆紀錄
    feed/<folder>/<YYYY>-<MM>.md         # 動態，永久，純文字（§9.4）
    digests/<YYYY>/<period>.md           # 2026-12-02.md、2026-W49.md、2026-12.md
    sources.toml
    reminders.toml
    layouts/<lid>/spec.json              # 版面
    layouts/<lid>/hero.<ext>             # 主視覺；副檔名依圖的類型：png jpg webp svg
    layouts/<lid>/anchors.json           # 錨點
    layouts/<lid>/meta.json              # 第幾輪、prompt、保留／淘汰哪幾版、主視覺說明、錯誤
  starters/<id>/                         # 作者自己的起手範例（選用，格式同 §6.2）
  trash/
~/Library/Application Support/LoreChron/  # 本機、可隨時刪
  index.sqlite                           # 可重建
  seen/<pid>/<source>.txt                # 已處理過的網址雜湊（去重用，留 180 天）
  last-runs/                             # 每個來源上次執行的紀錄
  locks/                                 # 每個來源的執行鎖
```

- id：前綴＋ULID（`p_`、`e_`、`m_`、`s_`、`src_`、`r_`、`l_`、`q_`）。
- 每月一檔的 `jsonl` 與 `md`：好 diff、好 git、不會長成一個巨大檔案。
- `project.toml` 範例：

```toml
id = "p_01J…"
name = "日文 N1"
description = "……（作者的描述，含語音轉文字）"
created = 2026-12-02
layout = "l_01J…"
starter = "language"
[[anchor]]
name = "考試日"
date = 2027-07-04
[intake]                                   # 建立時的問答，留著給之後重生版面用
questions = [ … ]
answers = [ … ]
```

## 6. 畫面與流程

### 6.1 第一次打開
左欄只有「＋」，右邊是空白與一行說明。

### 6.2 建立專案
0. **起手範例**（可略過）：表單上方一排卡片＋「從空白開始」。
   - 起手範例是**資料**，放在 `private-example/LoreChron/starters/<id>/`（`starter.toml`、`milestones.json`、`series.toml`、`sources.toml`、`reminders.toml`、`layouts/<lid>/…`）；作者自己的放 `private/LoreChron/starters/`。程式不認識任何主題。
   - 目前五個：**health**（飲食健身）、**stocks**（股票）、**research**（研究／技術學習，附 SVG 機器人主視覺）、**language**（語言）、**travel**（旅遊）。`starter.toml` 宣告標題、說明、標籤與錨定日（`required` 者必填：travel 的出發日、language 的考試日；health 的體檢日選填）。
   - 選了就用 `lore_chron::starter::create_from` 整份複製：所有東西換新 id，專案內的引用（里程碑的數值、版面方塊的里程碑與數值、提醒、版面）經**同一張精確的舊 → 新對照表**改寫，找不到對照就是範例壞了、整個不建立；`created` = 今天；必填的錨定日沒給日期就回 422；全部檢查過才寫入，在寫入鎖內做；第一個複製的版面成為目前版面。回應的 `ids` 就是這張對照表。
   - 沒有「存成範例」：要新範例就把資料夾放進 `private/LoreChron/starters/`。
   - 範例同時是 `ch-layout` 附給 LLM 的版面範例。
1. **表單**：名稱（必填）、一句話說明、有沒有總期限、有沒有關鍵日期（錨定日）。
2. **描述**：打字或按住說話（`LoreChoices.mic`，`lore-voice`）。可略過。
3. **LLM 出題**（任務 `ch-intake`）：送表單＋描述，回 3–5 題選擇題，每題 2–4 個選項，介面自動加「其他（自己輸入）」。**只問一次**；作者可以整組略過。
4. **專案草稿**（任務 `ch-draft`）：回傳積木設定（數值、里程碑樹、來源、錨定日、提醒），逐項顯示，每項可以刪、改、加。來源一律標示「會連到哪些網站、多久一次」。
5. **版面三選一**（§7）：草稿確認後才開始生，背景工作，可以先離開。
6. **完成**：專案出現在左欄；沒選版面前用退路版面（純清單，§7.3）。

**失敗時**：LLM 不能用時，第 3、4 步跳過，作者手動加積木，或直接從起手範例開始。

### 6.3 左欄
- 一列一個專案，可排序、可封存。
- 滑到專案上，右邊展開功能：**儀表板、時間軸、里程碑、記一筆、動態、來源、設定**。

### 6.4 日常記錄
- 每個畫面頂端都有輸入列：打字或語音。
- 一句話（任務 `ch-quick`）→ 判斷是紀錄、數值，還是新里程碑 → 顯示預覽卡 → Enter 確認（`/api/quick` → `/api/quick/commit`）。
- 指定了專案就不用猜；沒指定時，LLM 從索引查出的幾個專案中挑一個，信心不足就列出來讓作者選。
- 寫紀錄時顯示 L-Brain 卡片的連結建議（不用模型）。

### 6.5 時間軸
- 日／週／月三種縮放。每格上方是摘要，展開後依序列出：紀錄、數值變化、完成的里程碑、動態。
- 篩選：里程碑、標籤、來源資料夾。
- 從主視覺點部位進來 = 已篩選好該里程碑的同一個畫面。

### 6.6 里程碑
- 樹狀清單：百分比、期限狀態、子項。
- 就地「＋」：一句話（「加一個 N3 單字 4000，年底前」）或表單。沒說期限就是無期限。

### 6.7 動態與來源
- **動態**：依資料夾、月份瀏覽。
- **來源**：每個來源顯示上次執行時間、結果、下次執行時間，可「立即執行／暫停／刪除」。新增 `page` 來源時，作者貼網址與想抓的東西，由 `ch-extract` 經爬取層讀頁面、提議規則與值（§9.5）。刪除來源不會刪掉已存的動態。

### 6.8 專案設定
名稱、描述、錨定日、提醒、版面（進入 §7 迭代）、封存、刪除（進 `trash/`）。全域設定（每日回顧時間、標籤別名）另顯示背景排程是否已安裝（`schedule: installed / missing`）。

## 7. 版面生成與迭代

### 7.1 一版 = spec ＋ 主視覺 ＋ 錨點
每一版都有自己的主視覺（可以沒有）和錨點。

### 7.2 一輪
1. 組 prompt：專案設定、里程碑樹（只有標題與 id）、作者的問答、風格說明（§8.4）、本輪 prompt、保留的版面、上一輪被淘汰的版面（當作「不要這樣」）、起手範例的版面當範例。
2. `ch-layout` 產出 3 −（保留數）份 spec（至少 1 份），每份附主視覺描述與部位清單。
3. 每份平行做：主視覺（§8.2）→ 錨點 → 驗證 spec。
4. 三張並排顯示（縮圖用目前的真實資料畫）。

### 7.3 規則
- 換版面的畫面只看**上一輪**（舊的版面仍留在資料夾，選過的可以再選；送給模型「不要這樣」的只有上一輪沒保留的）：作者可以選一版用，或全部不要＋prompt 重生，或保留幾版＋prompt → 下一輪只補其他的（A、B 留著 → 下一輪 A、B、D）。
- 一版生成失敗（圖不行、spec 驗不過）→ 自動重試一次（把驗證錯誤附給 LLM）；還是失敗就存成帶 `error` 的一版並顯示錯誤，其他版照常。
- 還沒選版面時用**退路版面**：純清單（里程碑、本週摘要、時間軸）。

## 8. 儀表板 spec 與主視覺

### 8.1 spec
做法同 Google A2UI／Vercel json-render：LLM 只輸出 JSON，前端只畫白名單元件，資料只能經固定查詢取得。

```json
{
  "version": 1,
  "columns": 12,
  "blocks": [
    {"type": "hero", "span": 8},
    {"type": "milestones", "span": 4, "show": "pct+status"},
    {"type": "timeline", "span": 12, "range": "30d"},
    {"type": "series", "span": 6, "series": "s_words", "period": "week", "chart": "bar"},
    {"type": "feed", "span": 6, "folder": "news", "limit": 10}
  ]
}
```

元件登記在 `commons/crates/lore-chron/src/layout/mod.rs` 的 `BLOCKS` 表；每個方塊的參數、必填、範圍、引用的 id 種類（里程碑、數值、資料夾、錨定日）都是表裡的一列，**驗證由這張表驅動**，新增方塊 = 表一列＋ `web/blocks/<kind>.js` 一個檔。

| type | 參數 |
|---|---|
| `hero` | —（要求專案有主視覺） |
| `milestones` | `root`、`depth`、`show`（pct／pct+status） |
| `ring` | `milestone` |
| `timeline` | `range`（7d／30d／90d／1y）、`filter{milestone, tag, folder}` |
| `heatmap` | `series` 或 `entries`（二擇一）、`range` |
| `series` | `series`、`period`、`chart`（line/bar/area）——用 `lore-plot` |
| `feed` | `folder`、`limit` |
| `digest` | `period` |
| `countdown` | `anchor` 或 `milestone`（二擇一） |
| `checklist` | `milestone` |
| `sources` | — |
| `note` | `text`（純文字，≤ 500 字） |

驗證：型別、參數範圍、引用的 id 都存在、版面總寬不超過；驗不過不顯示，錯誤附給 LLM 重試一次。

### 8.2 主視覺管線
1. **生圖**（任務 `ch-image`，`image = true`，只有 agy 的 Gemini 圖像模型能接）：經 `lore-llm` 的圖片輸出取回圖與它的 mime；prompt 為英文一段，含主題、風格、部位清單，並要求構圖讓每個部位清楚可辨、背景單純。檔案副檔名依圖的類型（png／jpg／webp）。
2. **失敗退到 SVG**（`ch-svg`，Claude）：經消毒（只允許 `svg g path rect circle ellipse line polyline polygon text tspan defs linearGradient radialGradient stop title` 與呈現屬性，不允許 script、外部連結、事件屬性、`foreignObject`）。SVG 自己用 `<g id="part-<名稱>">` 標出部位，部位 → 里程碑的連結直接取自它，不必找錨點。再失敗 → 這一版沒有主視覺。
3. **找錨點**（`ch-anchors`，視覺模型，只針對點陣圖）：給圖＋部位清單，回每個部位的方框（0–1000 正規化座標），取方框中心當錨點；模型說不出來時錨點為空。
4. **作者微調**：錨點可以拖曳；`manual` 的錨點不會被重新偵測覆蓋。
5. **疊圖**：拉線、名稱、百分比由前端用 SVG 即時畫，**數字不畫進圖**。進度變了不用重生圖。

`anchors.json`：`[{part, milestone, x, y, bbox, side, manual}]`，座標 0–1000。

### 8.3 失敗時
生圖失敗 → SVG → 沒有主視覺（版面照樣可用，`hero` 方塊不出現）。

### 8.4 風格
- 風格說明放在 `private/shared/chron/style.md`；公開的 `private-example/shared/chron/style.md` 放中性預設。
- 主視覺屬於 app 介面，周邊配色用共用主題（`commons/ui/theme.css`）；圖本身不綁主題色。

## 9. 來源與抓取

爬取層是 `L-Chron/crates/crawl`（`ch-crawl`），HTTP 用 `lore-research` 的 `Http` trait。

### 9.1 執行
- **排程**：LaunchAgent（`StartInterval` 15 分鐘，安裝腳本 `scripts/install-chron-schedule.sh`）執行一次性指令 `lorechron-cli due`；**CLI 只有 `due` 這一個子命令**。`due` 找出到期的來源（`next_due`：依上次執行與排程）、同步「提醒事項」、重生過期的摘要、清除過期的本機快取，然後結束。可重複執行。server **不跑任何計時器**；設定頁用 `schedule` 欄位報告排程有沒有安裝。
- **手動**：app 的「立即執行」呼叫同一段程式。
- **互斥**：每個來源一把鎖檔，排程與手動共用；另一邊正在跑同一個來源時回 409。

### 9.2 禮貌
- 讀 robots.txt（每次執行讀一次）、遵守 crawl-delay；每個主機至少間隔一段時間，加亂數。
- 同一主機一次一個請求；用 ETag／If-Modified-Since。
- 429／503 退避；連續失敗 3 次 → 這個來源暫停到下一個排程，並在來源頁標紅。
- User-Agent 用通用名稱，不帶作者的任何資訊。
- 每個來源每次執行有請求上限。
- **所有網頁讀取都走這一層**，包括 `POST /api/sources/extract`（為 `page` 來源提議規則）：遵守 robots.txt 與同站間隔，不允許時回 503。

### 9.3 處理流程（原文不落地）
1. 抓取（記憶體）→ 解析出項目（標題、網址、時間、內文）。
2. 用 `seen/` 的網址雜湊去重。
3. 新項目整批送 `ch-feed`：每則產生兩三句繁體中文摘要；同一次執行的項目合在一次呼叫，省用量。
4. 附加到 `feed/<folder>/<YYYY-MM>.md`；有數值的寫進 `series/`。
5. 原文從記憶體丟掉。磁碟上只有 §5 列出的那些檔案。
6. 這次執行的結果寫成該來源唯一的「上次執行」紀錄。

### 9.4 動態檔格式

```markdown
## 2026-12-02
- 14:05 · 標題 · 兩三句摘要。 · https://example.com/a
- 18:31 · 收盤 123.5（+1.2%） · https://example.com/q
```

純文字、每則一行、依月份分檔、永久保留。

### 9.5 `page` 的擷取規則（當天股價這類）
- **第一次**：`ch-extract` 讀頁面文字，提議擷取規則（CSS 選擇器或正規式）＋它抓到的值；作者確認值是對的才存。
- **之後**：照規則抓，不再用 LLM。
- **規則失效**（抓不到或格式不對）：用 LLM 重試一次，並標記 `broken`，請作者確認新規則。

### 9.6 保存與清除

| 東西 | 位置 | 保存 |
|---|---|---|
| 原文 | 不落地 | — |
| 動態（摘要＋連結） | `private/LoreChron/…/feed/` | 永久 |
| 數值 | `private/LoreChron/…/series/` | 永久 |
| 已處理網址雜湊 | Application Support | 180 天 |
| 上次執行紀錄、鎖 | 同上 | 每個來源一份 |

清除在每次 `due` 結束時自動做；來源頁另有「清除本機快取」按鈕。

## 10. 後端 API（固定）

完整契約（請求、回應、錯誤碼）在 `docs/l-chron-api.md`，這裡只列分組：

- 專案：列表、建立（空白或從起手範例）、讀寫、刪除（進 `trash/`）；`/api/starters`。
- 紀錄、數值、里程碑：增刪改查；`/progress`（整棵樹的百分比與狀態）；`PUT /anchors`（`dry_run` 先預覽平移）；`/api/suggest`（L-Brain 連結建議）。
- 時間軸、摘要、動態：`/timeline`、`/digests`（含 `rebuild`）、`/feed`。
- 來源：讀寫、立即執行、`/api/sources/extract`、快取。
- 版面：列表、讀取、`/layouts/current`、`/layouts/round`（背景工作）。
- 建立流程與一句話：`/api/intake/*`、`/api/quick`、`/api/quick/commit`。
- 給其他 app：`/api/today`、`/api/jobs/{id}`（長輪詢）、`/api/settings`。

另掛上共用的 `/api/engines*`、`/api/voice*`、focus router（id `ch`）。

## 11. LLM 任務（`L-Chron/crates/server/tasks.toml`）

| 任務 | 做什麼 | 預設 | 需要 |
|---|---|---|---|
| `ch-intake` | 出 3–5 題選擇題 | Claude Code 訂閱 | json |
| `ch-draft` | 專案草稿（積木設定） | Claude Code 訂閱 | json |
| `ch-layout` | 版面 spec ＋主視覺描述與部位 | Claude Code 訂閱 | json |
| `ch-image` | 生主視覺 | Gemini（agy） | 圖像輸出（`image = true`，只有 agy） |
| `ch-anchors` | 找部位方框 | Gemini（agy），Claude Code 備援 | json、視覺 |
| `ch-svg` | 主視覺失敗時的 SVG | Claude Code 訂閱 | — |
| `ch-quick` | 一句話 → 紀錄／數值／里程碑 | Gemini（agy） | json |
| `ch-digest` | 日／週／月摘要 | Gemini（agy） | — |
| `ch-feed` | 每則兩三句摘要 | Gemini（agy） | json |
| `ch-extract` | `page` 擷取規則 | Gemini（agy） | json |

作者照其他 app 的方式在「模型」設定裡改。分配原則：要穩定 JSON 結構的給 Claude Code；量大、單純的文字給 Gemini。圖像輸出是 `lore-llm` 只開放給宣告 `image = true` 的任務的能力，其他任務照舊。

## 12. 和其他 Lore 的介面約定

| 對象 | 方向 | 做法 |
|---|---|---|
| **L-Echo** | Echo → Chron | 語音記一筆、加里程碑：Echo 直接用 `lore-chron`（`ops::quick_ask` → 模型 → 唸出預覽 → 作者說「好」→ `ops::apply_preview`），Chron 開不開都一樣；沒有收件匣、沒有待確認、沒有提醒推送（nudge）。 |
| | Chron → Echo | 鈴鐺：L-Echo 顯示 `lore_chron::today::summary` 的 `Today::bell()`（到期∪落後，每個里程碑一次）。 |
| | Chron → Echo | focus：Chron 回報目前的專案，Echo 才知道「這個」指誰。 |
| **L-Brain** | Chron 讀 | `brain` 進度與連結建議：唯讀讀 kb-core 的索引（依標籤）。 |
| | 雙向連結 | 紀錄引用卡片 `lore-kb://node/<id>`。 |
| **L-Reader** | Chron 讀 | `reader`、`folder` 進度：`lore_learn::reader` 讀每篇的已懂段落。 |
| **L-Shelf** | Chron 讀 | `reader`（資料夾）與 `folder` 進度的檔案清單：`lore-catalog` 唯讀。 |
| **L-Deck** | Deck 讀 | Chron 提供 `/api/today`；L-Deck 的 widget（`chron.js`）尚未做（研究面板 RES 只看研究）。 |
| **提醒事項** | Chron 寫 | §4.7。 |

L-Chron 不輸出到 L-Slide、L-Paper。

## 12A. 檢索與效能

原則：為了拿一點資訊，不把整個資料庫讀一遍。先依標籤在索引裡硬篩，再評分，只讀出勝出的 Top-K。

1. **標籤優先。**
   - 專案、里程碑、紀錄、數值、來源都可帶 `facet:tag` 或單純文字的標籤。
   - `ch-draft` 只收到既有標籤的 Top-K，不隨意造新詞。
   - 比對用 Chron 自己存的**正規化的鍵**（`tags.rs`）：轉小寫；空白、`_`、`-` 一律變成 `-`；保留 `/` 階層；中文不變；facet 分開。`Machine_Learning` = `machine learning` = `machine-learning`。
   - **別名**：L-Brain `tags.json` 的中文 label，加上作者在 `chron.toml` 的 `[aliases]` 手動補的（`電腦視覺` ↔ `computer-vision`）。只對 L-Brain，沒有 L-Shelf 或 lore-know 的標籤翻譯。
2. **Chron 自己的索引**（`Application Support/LoreChron/index.sqlite`，可重建）：
   - 只索引**專案、里程碑、紀錄**（文字與標籤）。
   - 結構照 lore-know：`item_tags(id, facet, tag, facet_key, tag_key)`，加上 `(facet_key, tag_key)` 與 `tag_key` 兩個索引；`fts_bi` 雙語全文；日期範圍查詢不必讀檔。
   - 每個月檔記下檔案資訊（修改時間、大小）；`Index::sync` 只重讀有變的月檔。
3. **雙語切詞**：用 `lore-know` 的 `tokenize_bilingual`。
4. **進度**：`brain` 在 kb-core 索引上一次 SQL 計數，不讀卡片檔；`reader`／`folder` 用檔案資訊判斷快取，有變才重算；儀表板現算，不存快照。
5. **送給 LLM 的內容有上限**：
   - `ch-quick` 判斷專案：只送索引查出的少數專案與里程碑，不送全部。
   - 摘要分層：日摘要只讀當天；週摘要只讀日摘要；月摘要只讀週摘要。
   - `ch-layout`、`ch-draft`：只送里程碑樹與統計數字，不送紀錄內容。
6. **自動建議連結**（不用 LLM）：寫紀錄時只用 **L-Brain 卡片**，以文字與標籤取 Top-K（預設 8）。
7. **對方沒開就直接處理**：
   - 資料層是共用 crate `commons/crates/lore-chron`，L-Echo 等 app 直接透過它讀寫同一批檔案（`Store`、`ops::apply_preview`、`ops::quick_ask`），不必叫起 L-Chron；沒有收件匣。
   - 別的 app 在 server 執行時寫月檔，所以每次讀索引（搜尋、一句話、建議、依標籤列紀錄）前先 `Index::sync`；`ops::quick_ask` 自己也會先同步。
   - L-Chron 讀別的 app 一律走唯讀讀取器。
8. **畫面**：儀表板 API 回的是算好的彙整，背景工作用長輪詢。
9. **量測**：`scripts/check-real-scale.sh` 有 L-Chron 項目（唯讀、只印數量與耗時）。目標：開專案儀表板 < 200 ms（一年份紀錄）；一句話預覽中的檢索 < 50 ms；任一 Top-K ≤ 12。

## 13. 測試

- 只測改到的範圍：資料層 `cargo test -p lore-chron <filter>`（在 `commons/`），server 與爬取層 `cargo test -p ch-server <filter>`、`-p ch-crawl <filter>`（在 `L-Chron/`）。用合成資料與暫存資料夾，不碰真的 `private/`。
- 不連網、不叫真的模型；`agy`、`claude`、HTTP、`osascript` 都用假的。
- **起手範例驗收**（`L-Chron/crates/server/tests/starters.rs`）：`private-example/LoreChron/starters/` 的每個範例都要有一份一週的假資料 `tests/fixtures/week-<id>.json`；測試經路由建立專案（錨定日由 fixture 給）→ 套用這一週（紀錄與數值、勾選項目）→ 檢查各里程碑的百分比落在預期範圍，以及時間軸有紀錄的天數。範例的 id 經建立回應的 `ids` 對到新 id。沒有 fixture 的範例讓測試失敗。
- 動到 commons 的共用 crate 的 API 或行為時，才跑受影響的 workspace。
- 真模型與真網站只在驗收時由主模型跑一次。

## 14. 風險

| 風險 | 對策 |
|---|---|
| agy 生圖不穩定或額度不夠 | 退到 SVG；圖生一次就用很久（進度不重生圖） |
| 錨點找不準 | 作者可拖曳，拖過的不覆蓋 |
| 網頁改版讓擷取規則壞掉 | 自動偵測、LLM 重試一次、標記 `broken` 請作者確認 |
| 網站條款不允許抓取 | 遵守 robots；來源由作者確認；優先用 RSS；量很小 |
| 每則摘要的模型用量 | 同一次執行合併成一次呼叫；量大的任務預設給 Gemini |
| 一句話判斷錯專案 | 一律先預覽；信心不足就讓作者選 |

## 15. 參考來源

每個例子至少搜尋了 3 種類似做法（完整清單在本文件第一版 `docs/l-flow.md` 的 git 紀錄）；摘錄：

- 飲食與健康：[Plant Points](https://apps.apple.com/us/app/-/id6736978153)、[Eating30](https://apps.apple.com/us/app/-/id6743567954)、[Plant Counter](https://apps.apple.com/gb/app/plant-counter/id6642670343)、[MacroFactor vs Cronometer](https://macrofactor.com/macrofactor-vs-cronometer/)、[Strong vs Hevy](https://repreturn.com/strong-app-vs-hevy/)、[BioMap](https://apps.apple.com/app/6780337778)
- 股票：[Seeking Alpha 筆記](https://seekingalpha.com/article/4805108-how-to-use-seeking-alphas-new-portfolio-notes-feature)、[Stock Events](https://stockevents.app/help)、[stonks](https://github.com/itskovacs/stonks)、[Stockxy](https://alternativeto.net/software/stockxy/about)
- 研究與技術：[roadmap.sh](https://github.com/nilbuild/developer-roadmap)、[Progress Dashboard](https://community.obsidian.md/plugins/progress-dashboard)、[Build Your Own Radar](https://www.thoughtworks.com/insights/blog/build-your-own-technology-radar)、[newreleases.io](https://newreleases.io)
- 語言：[JLPT N1 100 Days](https://apps.apple.com/us/app/id6754262247)、[JPmate](https://apps.apple.com/app/id6779082205)、[Kotodama](https://forums.ankiweb.net/t/add-on-kotodama-jlpt-n5-n1-progress-in-vocab-kanji-and-grammar-from-the-deck-you-already-have/74597)、[Duolingo Score](https://blog.duolingo.com/duolingo-score/)
- 旅遊：[Wanderlog](https://wanderlog.com/plan-a-trip)、[TripIt 與 AI 規劃比較](https://www.techpp.com/2026/09/22/best-ai-travel-planners-that-sync-with-your-confirmation-emails/)、[Stippl](https://docs.stippl.io/blog/best-travel-planning-apps-2026)
- 生成式介面：[A2UI](https://developers.googleblog.com/en/introducing-a2ui-an-open-project-for-agent-driven-interfaces/)、[json-render](https://www.infoq.com/news/2026/03/vercel-json-render)、[LangChain declarative generative UI](https://docs.langchain.com/oss/langchain/frontend/declarative-generative-ui)
- 生圖與找座標：[agy 生圖（社群專案）](https://github.com/nutfull123/claude-image-gen)、[Nano Banana 經 agy](https://github.com/Nurshot/nano-banana-2-asset-skill)、[Gemini 方框偵測（0–1000）](https://ai.google.dev/gemini-api/docs/vision?hl=en)、[Vertex 方框偵測](https://docs.cloud.google.com/vertex-ai/generative-ai/docs/bounding-box-detection?hl=zh-tw)
- 爬蟲：[AWS 爬蟲最佳實務](https://docs.aws.amazon.com/prescriptive-guidance/latest/web-crawling-system-esg-data/best-practices.html)、[robots.txt 指南](https://www.scrapingbee.com/blog/robots-txt-web-scraping/)

## 從獨立工作區建置桌面版

本機測試版如果在暫時的 Git worktree 編譯，可在建置程序設定 `LOREFORGE_BUILD_HOME` 為長期使用的 LoreForge 根目錄。只適用本機版，路徑會編入執行檔。一般建置不設這個值。執行時的 `LOREFORGE_HOME`、`LOREFORGE_PRIVATE` 和 `LORECHRON_DATA` 仍各自優先。請勿提交本機建置產物。

進度總覽沿用 Project.tags。專案設定的「列為學習計畫」使用 `kind:learning`。已有「學習」或「學習計畫」標籤時預設列為學習，取消時保留原標籤並用 `kind:project` 覆寫分類。無目標的線框塔以近七天有紀錄的天數呈現，不推算完成率。
