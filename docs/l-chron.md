# L-Chron：專案的歷史與進度（規劃第二版）

狀態：規劃中，尚未動工（2026-12-02）。文中的飲食、股票、日文、機器人、旅遊等**都是用來檢查設計的例子**，不是預設功能，程式裡也不會出現這些主題。

## 0. 已定案

| 項目 | 決定 |
|---|---|
| 名稱 | **L-Chron**。資料識別字 `LoreChron`（`private/LoreChron/`、keychain service、環境變數前綴 `LORECHRON_`），埠短代號 `ch`，連結 `lore-ch://`。既有的 `lore-flow`（流程圖）不改。 |
| 主題 | 程式不認識任何主題。打開只有「＋」；專案要什麼功能，是建立時由 LLM 依作者的描述提議、作者確認。 |
| 主視覺 | 由 LLM **生圖**（不是預先畫好的圖庫）。 |
| 預設模型 | Gemini（透過 Antigravity CLI `agy`）與 Claude Code 訂閱，都走 `lore-llm`。 |
| 抓來的資料 | **不留原文**。每則只留兩三句摘要＋連結，純文字，依「資料夾／月份」永久保存。 |
| 做法 | 主模型規劃與檢查、小 agent 分包實作；先把規劃補完整再分包（本文件）。 |

## 1. 定位：和 L-Brain 的分工

| | L-Brain | L-Chron |
|---|---|---|
| 存的是 | 知識：我**知道**什麼 | 歷史：我**做了**什麼、還差多少 |
| 單位 | 卡片、連結、標籤 | 專案、紀錄、數值、里程碑、動態 |
| 時間 | 次要（複習排程） | 主軸（日／週／月） |
| 串連 | 大量、網狀 | 少量，指向別處（卡片、論文、檔案、網址） |

L-Chron 不複製知識，只**指向**它；L-Brain 不存日誌。L-Chron 提供時間脈絡（這張卡在哪個專案、哪天學的），當作 L-Brain 的連結候選，作者同意才生效（`docs/brain-hub.md` §2-5）。

## 2. 設計原則

1. **積木固定，組合可變。** 後端只有 §4 的七種積木與 §10 的固定 API。一個專案就是一組積木的設定；LLM 只能選積木、填參數，不能新增功能。
2. **畫面可變，資料與 API 不變。** 儀表板是一份 JSON spec（§8），前端只畫白名單元件；換版面不影響資料。
3. **AI 的改動都先預覽。** 建立草稿、一句話新增、加里程碑、抓取規則，都是先顯示、作者確認才寫入。
4. **檔案為準。** 原子寫入、不覆蓋、刪除進 `trash/`；`private/LoreChron/` 是獨立的私人 git repo；SQLite 只是可重建的索引。
5. **抓來的東西只留摘要。** 原文只在記憶體裡處理，從不落地。
6. **其他 app 沒開也能用。** 讀別的 app 的資料用 commons 的唯讀 crate；寫入走對方的 API，不在就排隊或略過，不直接改別人的檔案（L-Brain 待審區照它既有的規則例外）。

## 3. 名詞

| 名詞 | 意思 |
|---|---|
| 專案 | 一件持續的事或一個事件。 |
| 紀錄（entry） | 某一天的一筆內容：文字、標籤、指向別處的連結、附帶的數值。 |
| 數值（series） | 隨時間記的一個量：體重、蔬菜種類、讀完的論文數、收盤價…… |
| 里程碑（milestone） | 一個目標，可以有子目標；有或沒有期限；有一種算進度的方法。 |
| 錨定日（anchor） | 專案裡的關鍵日期（出發日、考試日），期限可以寫成「錨定日前 N 天」。 |
| 來源（source） | 自動帶進資料的管道：網路、本機資料夾、其他 Lore app。 |
| 動態（feed） | 來源帶進來的訊息，每則兩三句摘要＋連結，依資料夾／月份存。 |
| 摘要（digest） | 日／週／月的總結，由 LLM 從紀錄與動態產生。 |
| 版面（layout） | 儀表板的 JSON spec；每個專案可以有很多版，選一版用。 |
| 主視覺（hero） | 版面上的大圖（LLM 生成）＋錨點；錨點連到里程碑，拉線顯示進度。 |

## 4. 積木（後端固定的能力）

### 4.1 紀錄
`{id, date, time?, text, tags[], refs[], milestone?, values{series: number}, origin}`
- `origin`：`manual | voice | echo | source | import | app`。
- `refs`：`lore-kb://node/<id>`、`lore-lr://paper/<sha>`、`lore-ch://…`、檔案（經 L-Shelf 的識別）、網址。

### 4.2 數值
`{id, name, unit, kind, period, aggregate}`
- `kind`：`number`（體重、價格）、`count`（今天背了幾個字）、`set`（今天吃了哪些蔬菜：記名稱，彙整時算不重複數）。
- `aggregate`（依 `period` 彙整成日／週／月）：`last | sum | avg | min | max | unique`。
- 例：「每週蔬菜種類」= `kind=set, period=week, aggregate=unique`。

### 4.3 里程碑與進度
`{id, parent?, title, start?, deadline?, weight (預設 1), status, progress}`

`deadline`：沒有（無期限）、絕對日期，或相對錨定日 `{anchor, offset_days}`。

`progress` 只能是下列之一，算出 0–100（上下限截斷）：

| 種類 | 參數 | 算法 |
|---|---|---|
| `manual` | `pct` | 作者自己拉 |
| `checklist` | `items[{text, done}]` | 勾選數 ÷ 總數 |
| `counter` | `series, target, baseline?` | （目前累計 − baseline）÷（target − baseline） |
| `series_goal` | `series, target, direction (up/down), baseline` | 目前值走了多少：（目前 − baseline）÷（target − baseline） |
| `children` | — | 子項依 `weight` 加權平均 |
| `brain` | `query{tags 或 kind 或 ids}` | 符合條件的 L-Brain 卡片中，狀態為 known 的比例（kb-core `progress`，唯讀） |
| `reader` | `papers[] 或 folder` | 每篇已懂段落 ÷ 全部段落，再取平均（L-Reader 的 `reading.json`，唯讀） |
| `folder` | `path, done_rule` | 資料夾內檔案中，符合 `done_rule` 的比例（例：已在 L-Reader 讀完）；檔案數經 `lore-catalog` 唯讀取得 |

**期限狀態**（有期限才算）：
- 預期進度 = 已過天數 ÷（期限 − 開始），開始預設為建立日。
- 實際 ≥ 100 → `done`；過了期限 → `overdue`；實際 < 預期 − 10 個百分點 → `behind`；其他 → `on_track`。
- 無期限的里程碑只顯示百分比，不算狀態。

**進度快照**：每天第一次開啟或排程執行時，把每個里程碑的百分比寫進 `progress/<YYYY>.csv`，時間軸才看得到進度隨時間的變化。

### 4.4 錨定日
`{name, date}`。改日期 → 所有相對期限跟著平移；畫面先列出受影響的里程碑，作者確認。

### 4.5 來源
`{id, kind, folder, schedule, params, outputs}`
- `kind`：
  - `feed`：RSS／Atom。
  - `page`：單一網頁＋擷取規則。
  - `search`：LLM 網路搜尋，例如「今天 X 有什麼新聞」。
  - `local`：本機資料夾（經 L-Shelf）。
  - `lore`：其他 Lore app 的查詢。
  - `import`：CSV、Apple Health 匯出檔。
- `folder`：動態存放的資料夾名稱（作者可改）。
- `schedule`：`manual`、`daily@HH:MM`、`every Nh`、`weekly@DOW HH:MM`。
- `outputs`：寫動態、寫數值，或兩者都寫。

### 4.6 摘要
日／週／月。內容 = 該期間的紀錄＋動態＋數值變化＋完成的里程碑。只在內容變了（輸入的雜湊不同）時才重生。

### 4.7 提醒
`{when, text, milestone?}`。來源可以是期限、錨定日倒數，或每日回顧時間。寫進 macOS 原生「提醒事項」的清單「L-Chron」（AppleScript `osascript`，只在 macOS；別的系統安靜略過）。每一筆的內文帶標記 `[lore-ch:<專案>/<提醒或里程碑 id>]`，重跑時找到同一筆就更新，不會重複；里程碑完成或被刪掉，它的提醒就標成完成；提醒本身被刪掉也一樣。期限前 N 天、錨定日前 N 天，是當天 09:00 到期的一筆；每日回顧（`chron.toml`）是一筆每天往前挪到當天該時間的「每日」提醒，文字「今天做了什麼？記到 L-Chron」（提醒事項的 AppleScript 沒有重複規則，所以用「挪到今天」模擬）。作者自己勾掉的不會再被打開（每日那筆隔天才回來）。L-Deck 的提醒 widget（EventKit）和 iPhone 因此都看得到。程式在 `L-Chron/crates/server/src/reminders.rs`，用 `Runner` 介面隔開 `osascript`，測試用假的。

### 4.8 例子只是積木的組合（驗證用，不寫進程式）

| 例子 | 數值 | 里程碑 | 來源 | 錨定日 |
|---|---|---|---|---|
| 飲食健身 | 體重 `number`、蔬菜 `set/week/unique`、運動分鐘 `count` | 可沒有 | `import`（健康匯出） | — |
| 年度體檢 | 各指標 `number` | — | 紀錄附 PDF，LLM 抽數字（預覽確認） | 體檢日 |
| 股票 | 每檔收盤價 `number` | — | 每檔一個 `search` 或 `feed`（新聞），一個 `page`（當天股價） | — |
| 機器人研究 | 讀完論文數 | 視覺／RL…各一個，`reader` 或 `folder`，實驗用 `checklist` | `feed`（arXiv）、`local`（論文資料夾） | — |
| KubeRay／SGLang | — | 技能節點 `checklist`／`brain` | `feed`（GitHub `releases.atom`） | — |
| 日文 N1 | 單字數 `count`、模考分數 `number` | N1 → N5…N2 → 單字 2000／4000 `counter`、文法 `brain` | — | 考試日 |
| 旅遊 | 預算 `number` | 簽證、機票…（相對出發日） | `search`（目的地注意事項） | 出發日 |

## 5. 資料格式

```
private/LoreChron/                       # 私人 git repo
  chron.toml                             # 全域設定：每日回顧時間、預設模型任務覆寫
  projects/<pid>/
    project.toml                         # 名稱、描述、錨定日、選定版面、建立時的問答
    milestones.json
    series.toml                          # 數值的定義
    series/<sid>.csv                     # date,value,note（set 種類：value 為名稱）
    entries/<YYYY>/<MM>.jsonl            # 一行一筆紀錄
    feed/<folder>/<YYYY>-<MM>.md         # 動態，永久，純文字（§9.4）
    progress/<YYYY>.csv                  # date,milestone,pct
    digests/<YYYY>/<period>.md           # 2026-12-02.md、2026-W49.md、2026-12.md
    sources.toml
    reminders.toml
    layouts/<lid>/spec.json              # 版面
    layouts/<lid>/hero.png               # 主視覺（去背）
    layouts/<lid>/anchors.json           # 錨點
    layouts/<lid>/meta.json              # 第幾輪、prompt、保留自哪幾版、時間
  trash/
~/Library/Application Support/LoreChron/  # 本機、可隨時刪
  index.sqlite                           # 可重建
  seen/<pid>/<source>.txt                # 已處理過的網址雜湊（去重用，留 180 天）
  robots/<host>.json                     # robots.txt 快取（1 天）
  runs.log                               # 執行紀錄（留 30 天）
```

- id：前綴＋ULID（`p_`、`e_`、`m_`、`s_`、`src_`、`l_`）。
- 每月一檔的 `jsonl` 與 `md`：好 diff、好 git、不會長成一個巨大檔案。
- `project.toml` 範例：

```toml
id = "p_01J…"
name = "日文 N1"
description = "……（作者的描述，含語音轉文字）"
created = 2026-12-02
layout = "l_01J…"
[[anchor]]
name = "考試日"
date = 2027-07-04
[intake]                                   # 建立時的問答，留著給之後重生版面用
questions = [ … ]
answers = [ … ]
```

## 6. 畫面與流程

畫面由主模型自己做，先用假資料畫圖給作者討論（M0）。下面是每條流程的步驟與狀態。

### 6.1 第一次打開
左欄只有「＋」，右邊是空白與一行說明。

### 6.2 建立專案
0. **起手範例**（可略過）：表單上方一排卡片（例：學習目標、健康紀錄、追蹤新聞、研究主題、旅行）＋「從空白開始」。
   - 範例是**資料**：一份完成的專案草稿＋ 2–3 個做好的版面（含主視覺與錨點），放在 `private-example/LoreChron/starters/<id>/`；作者自己的放 `private/LoreChron/starters/`（任何專案都能「存成範例」）。程式不認識任何主題。
   - 選了就預填描述與草稿，之後照下面的步驟走，可以直接用，也可以讓 LLM 出題、改草稿、重生版面。
   - 範例同時是：M0 畫面草稿的假資料、單元測試的固定資料、`ch-layout` 附給 LLM 的範例，以及 LLM 失敗時的退路版面（取代純清單）。
1. **表單**：名稱（必填）、一句話說明、有沒有總期限、有沒有關鍵日期（錨定日）。不問主題、不選範本。
2. **描述**：打字或按住說話（`LoreChoices.mic`，`lore-voice`）。可略過。
3. **LLM 出題**（任務 `ch-intake`）：送表單＋描述，回 3–5 題選擇題，每題 2–4 個選項，介面自動加「其他（自己輸入）」。**只問一次**；作者可以整組略過。卡片沿用 `LoreChoices.cards`。
4. **專案草稿**（任務 `ch-draft`）：回傳積木設定（數值、里程碑樹、來源、錨定日、提醒），逐項顯示，每項可以刪、改、加。來源一律標示「會連到哪些網站、多久一次」。
5. **版面三選一**（§7）：草稿確認後才開始生，背景工作，可以先離開。
6. **完成**：專案出現在左欄；沒選版面前用預設版面（純清單）。

**失敗時**：LLM 不能用時，第 3、4 步跳過，作者手動加積木；版面從起手範例挑最接近的一個，之後再生。

### 6.3 左欄
- 一列一個專案，可拖曳排序、可封存。
- 滑到專案上，右邊展開功能：**儀表板、時間軸、里程碑、記一筆、動態、來源、設定**。時間軸收在專案名稱右方。

### 6.4 日常記錄
- 每個畫面頂端都有輸入列：打字或語音。
- 一句話（任務 `ch-quick`）→ 判斷是紀錄、數值，還是新里程碑 → 顯示預覽卡（例：「日文 N1 · 單字 +50 · 2026-12-02」）→ Enter 確認。
- 指定了專案就不用猜；沒指定時，LLM 從現有專案中挑一個，信心不足就列出來讓作者選。

### 6.5 時間軸
- 日／週／月三種縮放。每格上方是摘要，展開後依序列出：紀錄、數值變化、完成的里程碑、動態。
- 篩選：里程碑、標籤、來源資料夾。
- 從主視覺點部位進來 = 已篩選好該里程碑的同一個畫面。

### 6.6 里程碑
- 樹狀清單：百分比、期限狀態、子項。
- 就地「＋」：一句話（「加一個 N3 單字 4000，年底前」）或表單。沒說期限就是無期限。
- 修改進度算法時，先顯示新算法算出的值再確認。

### 6.7 動態與來源
- **動態**：依資料夾、月份瀏覽；可以釘到某天的紀錄、可以搜尋。
- **來源**：每個來源顯示上次執行時間、結果、下次執行時間，可「立即執行／暫停／刪除」。刪除來源不會刪掉已存的動態。

### 6.8 專案設定
名稱、描述、錨定日、提醒、模型任務覆寫、版面（進入 §7 迭代）、封存、刪除（進 `trash/`）。

## 7. 版面生成與迭代

### 7.1 一版 = spec ＋ 主視覺 ＋ 錨點
版面不只是排版：每一版都有自己的主視覺（可以沒有）和錨點。

### 7.2 一輪
1. 主模型組 prompt：專案設定、里程碑樹、作者的問答、Lore 風格說明（§8.4）、本輪 prompt、保留的版面、被淘汰的版面（當作「不要這樣」）。
2. `ch-layout` 產出 3 −（保留數）份 spec，每份附主視覺描述與部位清單。
3. 每份平行做：`ch-image` 生圖 → 去背 → `ch-anchors` 找部位座標 → 驗證 spec。
4. 三張並排顯示（縮圖用目前的真實資料畫）。

### 7.3 規則
- 作者可以：選一版用、全部不要＋prompt 重生、保留幾版＋prompt 只補其他的（A、B 留著 → 下一輪 A、B、D）。
- 每輪都存（`layouts/` 與 `meta.json`），可以回到任何一版；之後任何時候都能再進迭代。
- 一版生成失敗（圖不行、spec 驗不過）→ 自動重試一次；還是失敗就顯示錯誤，其他版照常。

## 8. 儀表板 spec 與主視覺

### 8.1 spec
做法同 Google A2UI／Vercel json-render：LLM 只輸出 JSON，前端只畫白名單元件，資料只能經固定查詢取得。

```json
{
  "version": 1,
  "columns": 12,
  "blocks": [
    {"type": "hero", "span": 8, "anchors": "anchors.json"},
    {"type": "milestones", "span": 4, "root": null, "show": "pct+status"},
    {"type": "timeline", "span": 12, "range": "30d"},
    {"type": "series", "span": 6, "series": "s_words", "period": "week", "chart": "bar"},
    {"type": "feed", "span": 6, "folder": "news", "limit": 10}
  ]
}
```

元件白名單與參數（第一版）：

| type | 參數 |
|---|---|
| `hero` | `anchors` |
| `milestones` | `root`、`depth`、`show` |
| `ring` | `milestone` |
| `timeline` | `range`、`filter` |
| `heatmap` | `series` 或 `entries`、`range` |
| `series` | `series`、`period`、`chart`（line/bar/area）——用 `lore-plot` |
| `feed` | `folder`、`limit` |
| `digest` | `period` |
| `countdown` | `anchor` 或 `milestone` |
| `checklist` | `milestone` |
| `sources` | — |
| `note` | `text`（純文字） |

驗證：型別、參數範圍、引用的 id 都存在、版面總寬不超過；驗不過不顯示，錯誤附給 LLM 重試一次。

### 8.2 主視覺管線
1. **生圖**（`ch-image`，Gemini 圖像模型，經 `agy`）：prompt 含主題、Lore 風格、部位清單，並要求構圖讓每個部位清楚可辨、背景單純。
2. **去背**：Apple Vision（`docs/img2img.md` 已規劃），讓圖在淺色／深色主題都能用。
3. **找錨點**（`ch-anchors`，視覺模型）：給圖＋部位清單，回每個部位的方框（0–1000 正規化座標，Gemini 原生支援），取方框中心當錨點。Claude Code 訂閱也能看圖，可當替代。
4. **作者微調**：錨點可以拖曳；拖過的不會被重算覆蓋。
5. **疊圖**：拉線、名稱、百分比由前端用 SVG 即時畫，**數字不畫進圖**。進度變了不用重生圖，只有部位或主題改了才重生。

`anchors.json`：`[{part, milestone, x, y, box, label_side, manual}]`，座標 0–1000。

### 8.3 失敗時
生圖失敗 → 退到 Claude 生 SVG（經消毒：只允許 `svg g path rect circle ellipse line polyline polygon text`，不允許 script、外部連結、事件屬性）→ 再失敗 → 這一版沒有主視覺。

### 8.4 Lore 風格
- 風格說明放在 `private/shared/chron/style.md`，可附參考圖。
- 公開的 `private-example/shared/chron/style.md` 放中性預設。
- 主視覺屬於 app 介面，周邊配色用共用主題（`commons/ui/theme.css`）；圖本身去背，不綁主題色。

## 9. 來源與抓取

### 9.1 執行
- **排程**：一個 LaunchAgent（`StartInterval` 15 分鐘）執行一次性指令 `lorechron-cli due`：找出到期的來源，並同步「提醒事項」，執行後結束。照 L-Shelf 的做法：可選「插電才跑」，寫執行紀錄，安裝腳本是 `scripts/install-chron-schedule.sh`。
- **手動**：app 的「立即執行」呼叫同一段程式。
- **互斥**：用鎖檔，同一個來源同時只跑一個。

### 9.2 禮貌
- 讀 robots.txt（快取 1 天）、遵守 crawl-delay；沒寫就每個主機至少間隔 10 秒，加亂數。
- 同一主機一次一個請求；用 ETag／If-Modified-Since。
- 429／503 退避；連續失敗 3 次 → 這個來源暫停到下一個排程，並在來源頁標紅。
- User-Agent 用通用名稱，不帶作者的任何資訊。
- 每個來源每次執行有請求上限（預設 20）。
- 優先順序：`feed` ＞ `page` ＞ `search`。建立草稿時 LLM 也照這個順序提議。

### 9.3 處理流程（原文不落地）
1. 抓取（記憶體）→ 解析出項目（標題、網址、時間、內文）。
2. 用 `seen/` 的網址雜湊去重。
3. 新項目整批送 `ch-feed`：每則產生兩三句繁體中文摘要；同一次執行的項目合在一次呼叫，省用量。
4. 附加到 `feed/<folder>/<YYYY-MM>.md`；有數值的寫進 `series/`。
5. 原文從記憶體丟掉。磁碟上只有 §5 列出的那些檔案。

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
- **規則失效**（抓不到或格式不對）：用 LLM 重試一次，並標記「規則可能壞了」，請作者確認新規則。

### 9.6 保存與清除

| 東西 | 位置 | 保存 |
|---|---|---|
| 原文 | 不落地 | — |
| 動態（摘要＋連結） | `private/LoreChron/…/feed/` | 永久 |
| 數值 | `private/LoreChron/…/series/` | 永久 |
| 已處理網址雜湊 | Application Support | 180 天 |
| robots 快取 | 同上 | 1 天 |
| 執行紀錄 | 同上 | 30 天 |

清除在每次 `due` 結束時自動做；來源頁另有「清除本機快取」按鈕。

### 9.7 放哪
先放在 L-Chron 自己的 crate（`crates/crawl`），HTTP 用 `lore-research` 的 `Http` trait（已有暫停與退避）。第二個 app 要用時再搬到 commons。

## 10. 後端 API（固定）

```
GET    /api/projects                                   列表
POST   /api/projects                                   建立（表單或確認後的草稿）
GET    /api/projects/{pid}            PUT  DELETE(→trash)
POST   /api/projects/{pid}/archive
GET    /api/projects/{pid}/entries?from&to&milestone&tag&q
POST   /api/projects/{pid}/entries    PUT/DELETE  /entries/{eid}
GET    /api/projects/{pid}/series     POST(定義)  GET/POST /series/{sid}/points
GET    /api/projects/{pid}/milestones POST  PUT/DELETE /milestones/{mid}
GET    /api/projects/{pid}/progress                    整棵樹的百分比與狀態
GET    /api/projects/{pid}/progress/history?mid&from&to
PUT    /api/projects/{pid}/anchors                      回傳受影響的里程碑（dry_run=true 先預覽）
GET    /api/projects/{pid}/feed?folder&month&q
GET    /api/projects/{pid}/digests?period&from&to   POST /digests/rebuild
GET    /api/projects/{pid}/sources    POST  PUT/DELETE /sources/{sid}
POST   /api/projects/{pid}/sources/{sid}/run           立即執行
GET    /api/projects/{pid}/layouts    PUT /layouts/current
POST   /api/projects/{pid}/layouts/round               {keep:[lid], prompt} → 背景工作
PUT    /api/projects/{pid}/layouts/{lid}/anchors        作者拖曳後
POST   /api/quick                                       一句話 → 預覽（不寫入）
POST   /api/quick/commit                                確認預覽
POST   /api/intake/questions                            建立第 3 步
POST   /api/intake/draft                                建立第 4 步
GET    /api/today                                       今日：到期、落後、提醒、今天的紀錄數
GET    /api/jobs/{id}                                   背景工作（lore-jobs）
```

另外掛上共用的 `/api/engines`、`/api/voice*`、focus router（`docs/echo-focus.md`）。

## 11. LLM 任務（`crates/server/tasks.toml`）

| 任務 | 做什麼 | 預設 | 需要 |
|---|---|---|---|
| `ch-intake` | 出 3–5 題選擇題 | Claude Code 訂閱 | json |
| `ch-draft` | 專案草稿（積木設定） | Claude Code 訂閱 | json |
| `ch-layout` | 版面 spec ＋主視覺描述與部位 | Claude Code 訂閱 | json |
| `ch-image` | 生主視覺 | Gemini（agy） | **圖像輸出（新能力）** |
| `ch-anchors` | 找部位方框 | Gemini（agy），替代 Claude Code | **視覺（agy 目前不行）** |
| `ch-svg` | 主視覺失敗時的 SVG | Claude Code 訂閱 | — |
| `ch-quick` | 一句話 → 紀錄／數值／里程碑 | Gemini（agy） | json |
| `ch-digest` | 日／週／月摘要 | Gemini（agy） | — |
| `ch-feed` | 每則兩三句摘要 | Gemini（agy） | json |
| `ch-search` | `search` 來源 | Claude Code 訂閱 | web |
| `ch-extract` | `page` 擷取規則 | Claude Code 訂閱 | json |

作者照其他 app 的方式在「模型」設定裡改。分配原則：要網路或要穩定 JSON 結構的給 Claude Code；量大、單純的文字給 Gemini。

**需要先改 `lore-llm` 的地方：**
- 現在的 `agy` 只做文字：每次呼叫都用 `--mode plan` 擋掉工具、不收圖、不上網，而且只開放給 `agy = true` 的任務。
- 新增「圖像輸出」能力：在暫存資料夾裡允許 agy 的生圖工具，收回產出的檔案。
- 新增「agy 看圖」：同樣要驗證。
- 兩者都只開放給有宣告的任務，其他任務照舊。
- 這要先在作者的 Mac 上驗證（§13 的 S1、S2）。

## 12. 和其他 Lore 的介面約定

| 對象 | 方向 | 做法 | 要改哪裡 |
|---|---|---|---|
| **L-Echo** | Echo → Chron | 語音記一筆、加里程碑：Echo 直接用 `lore-chron`（`ops::quick_ask` → 模型 → 唸出預覽 → 作者說「好」→ `ops::apply_preview`），Chron 開不開都一樣，沒有收件匣、沒有待確認（§12A-9）。 | L-Echo：`chronctx.rs` 改用 `lore-chron` |
| | Chron → Echo | 鈴鐺：L-Echo 用 `lore_chron::today::summary` 的 `Today::bell()`（到期∪落後，每個里程碑一次）顯示數字。提醒不再推給 Echo，改寫進原生「提醒事項」（§4.7）。 | L-Echo：鈴鐺 |
| | Chron → Echo | focus：Chron 回報目前的專案，Echo 才知道「這個」指誰。 | Chron：掛 focus router |
| **L-Brain** | Chron 讀 | `brain` 進度：用 `lore-learn` 唯讀讀 kb-core 的卡片狀態（依標籤／種類／id）。 | `lore-learn`：加一個依條件算熟悉比例的函式 |
| | Chron 寫 | 專案收尾或月摘要裡的「學到什麼」→ L-Brain 待審區（`POST /api/pending`，沒開就寫 `pending/`），作者在 L-Brain 確認。 | `lore-know/manifests/ch.toml`（宣告類別） |
| | 雙向連結 | 紀錄引用卡片 `lore-kb://node/<id>`；卡片的 `external` 記 `{app:"ch", key:<eid>}`。 | 無 |
| **L-Reader** | Chron 讀 | `reader` 進度：`lore_learn::reader` 讀已懂段落。 | L-Reader：把「最後開啟時間、讀到第幾頁」從瀏覽器 localStorage 移進 `reading.json`（小改動） |
| **L-Shelf** | Chron 讀 | `local` 來源與 `folder` 進度：`lore-catalog` 唯讀。 | 無 |
| **L-Deck** | Deck 讀 | 新 widget `chron.js`：`fetch` Chron 的 `/api/today`。 | L-Deck：一個 widget 檔 |
| **L-Paper／L-Slide** | 之後 | 月報、專案總結做成投影片（`makedeck.js`）。產生 LaTeX 時照 lore-notation 規則。 | 第一版不做 |
| **commons** | — | `ports::app_name` 加 `"ch"`；`link_allowed` 加 `lore-ch://`；`scripts/install-apps.sh` 加 L-Chron；`lore-llm` 圖像與 agy 看圖；README。 | 見分包 |

## 12A. 檢索與效能（照 2026-12-01 的優化做法）

原則：為了拿一點資訊，不把整個資料庫讀一遍。照 `lore-know` 的 `query_relevant`：先依標籤在索引裡硬篩，再評分，只讀出勝出的 Top-K。

1. **標籤優先、同一套標籤。**
   - 專案、里程碑、紀錄、來源都帶 `facet:tag` 標籤，用和 L-Brain、L-Shelf 相同的詞彙。
   - 綁定優先用標籤：里程碑「強化學習」帶 `domain:reinforcement-learning`，就直接對到同標籤的 Brain 卡片、Shelf 檔案與 Reader 論文。
   - 建立草稿時，`ch-draft` 從既有標籤裡挑（先給它 Top-K 既有標籤），不隨意造新詞；必須造新詞時，標出來讓作者確認。
   - **三邊的標籤格式目前不同**（`docs/lore-issues.md` A6）：

     | 系統 | 格式 | 例子 |
     |---|---|---|
     | L-Brain | 小寫連字號、`/` 分層 | `deep-learning/cnn` |
     | lore-know | 自由文字，只轉小寫 | `domain: machine learning` |
     | L-Shelf | 底線大寫主題＋雙語關鍵字 | `Medical_Image_Segmentation`、`外傷` |

     Chron 自己存一份正規化的鍵：轉小寫；空白、`_`、`-` 一律變成 `-`；保留 `/`；中文不變。
   - **綁定時先翻譯**：`core/src/tags.rs` 依 Chron 的鍵，產出每個系統各自的查詢：
     - L-Brain：領域或分層標籤，含子標籤。
     - L-Shelf：主題與雙語關鍵字。
     - lore-know：facet 值。
     - 中英同義（`電腦視覺` ↔ `computer-vision`）用 L-Brain `tags.json` 的中文 label 當對照，加上作者在 Chron 手動補的別名。
   - A6 在 commons 修好之後，`tags.rs` 改用共用的正規化，對外的行為不變。
2. **Chron 自己的索引**（`Application Support/LoreChron/index.sqlite`，可重建）：
   - 結構照 lore-know：`item_tags(id, facet, tag, facet_key, tag_key)`，加上 `(facet_key, tag_key)` 與 `tag_key` 兩個索引；`fts_bi` 雙語全文。
   - 另外有 `entries(date, project, milestone)`，日期範圍查詢不必讀檔。
   - 每個月檔記下檔案資訊（修改時間、大小）；只有變了的月檔重新索引。
3. **雙語切詞**：直接用 `lore-know` 的 `tokenize_bilingual`，不寫第五份。
4. **Brain 進度**：在 kb-core 索引上一次 SQL 計數（`node_tags` JOIN `progress`，依 state 分組），不讀卡片檔。需要先在 kb-core 補 `node_tags(tag)` 索引（commons 小改動）。
5. **Reader／資料夾進度**：
   - 用檔案資訊判斷快取：論文的 `reading.json`、資料夾目錄有變才重算。
   - 算好的百分比寫進當天快照；儀表板讀快照，不現場重算。
6. **Shelf 目錄**：把 L-Echo `find.rs` 裡的「檔案資訊快取＋評分」搬進 `lore-catalog`，成為共用的唯讀查詢（加上依 Finder 標籤查）。L-Echo 和 L-Chron 共用，不再各寫一份。
7. **送給 LLM 的內容有上限**：
   - `ch-quick` 判斷專案：只送索引查出的 Top-5 專案與 Top-8 里程碑，不送全部。
   - 摘要分層：日摘要只讀當天；週摘要只讀 7 篇日摘要；月摘要只讀週摘要。永遠不重讀全部紀錄。
   - `ch-layout`、`ch-draft`：只送里程碑樹與統計數字，不送紀錄內容。
8. **自動建議連結**（不用 LLM）：
   - 寫紀錄時用 `query_relevant`／kb-core 的全文索引取 Top-8，有界地多走一層連結。
   - 作者接受後呼叫 `record_used`，讓 Brain 的排序學到。
9. **對方沒開就直接處理**：
   - 沒有收件匣：資料層是共用 crate `commons/crates/lore-chron`，L-Echo 等 app 直接透過它讀寫同一批檔案（`Store`、`ops::apply_preview`、`ops::quick_ask`），不必叫起 L-Chron。
   - 別的 app 在 server 執行時寫月檔，所以每次讀索引（搜尋、一句話、建議、依標籤列紀錄）前先 `Index::sync`，它只重讀有變的檔案；`ops::quick_ask` 自己也會先同步。
   - L-Chron 讀別的 app 一律走唯讀讀取器。
10. **畫面**：儀表板 API 回的是算好的彙整，背景工作用長輪詢（L-Slide 的做法）。
11. **量測**：在 `scripts/check-real-scale.sh` 加入 L-Chron 項目（唯讀、只印數量與耗時）。
    - 開專案儀表板 < 200 ms（一年份紀錄）。
    - 一句話預覽中，檢索部分 < 50 ms。
    - 任一 Top-K ≤ 12。

## 13. 分包

### 13.0 和 Lore 既有問題的關係
`docs/lore-issues.md`（PR #1）列出的問題中，有幾項 L-Chron 會碰到：

| 問題 | 在 L-Chron 的分包 | 若 PR #1 那邊先修好 |
|---|---|---|
| A1 kb-core 標籤索引 | B5 | B5 只剩類別宣告 |
| A3 Shelf 共用查詢 | B7 | 刪掉 B7 |
| A6 標籤正規化 | A8 先在 Chron 內做 | A8 改用共用的，介面不變 |
| B1 L-Reader 最近紀錄 | B4 | 刪掉 B4 |
| C2 共用排程 | B2 先照 L-Shelf 的做法寫 | B2 改用共用的 |
| C3 活動紀錄 | 不在第一版 | 接上後，時間軸自動出現其他 app 的活動 |

### 13.1 先驗證（在作者的 Mac 上，雲端做不到）
- **S1 agy 生圖**：非互動地叫 agy 生一張圖並存到指定資料夾——指令、輸出位置、耗時、額度訊息、失敗的樣子。
- **S2 找錨點**：同一張圖，比較 agy（若能看圖）與 Claude Code 找部位方框的準度。
- **S3 去背**：Apple Vision 對生成圖的效果。

我寫好驗證腳本，作者在 Mac 上跑（或把 Mac 透過 Remote Control 接到 session）。結果決定 §11 的 `ch-image`／`ch-anchors` 怎麼做；S1 不行的話，主視覺先走 SVG。

### 13.2 主模型先凍結（提交成 stub）
1. `L-Chron/` 骨架：workspace、`crates/{crawl,server,cli}`（資料層在 `commons/crates/lore-chron`）、`apps/desktop`、`web/`、`CLAUDE.md`。
2. `commons/crates/lore-chron/src/types.rs`：§4、§5 的全部型別（serde），含 `Progress`、`Deadline`、`SourceKind`、`Schedule`。
3. `docs/l-chron-api.md`：§10 每條路由的請求與回應 JSON。
4. `commons/crates/lore-chron/layout.schema.json`：§8.1。
5. `tasks.toml`：§11 每個任務的輸入與輸出 JSON 形狀。
6. `private-example/LoreChron/`：空的 `chron.toml`＋ `starters/` 裡 5 個起手範例（合成資料，每個 2–3 個版面；主視覺在 S1 通過後生一次，存成檔案）。
7. commons 的小改動：`ports`、`link_allowed`、`install-apps.sh`。

### 13.3 第一波（平行，各自一個 worktree，預設 Sonnet）

| 包 | 擁有的檔案 | 內容 | 單元測試 |
|---|---|---|---|
| A1 儲存與索引 | `core/src/store/*`、`core/src/index.rs` | 讀寫、id、原子寫入、trash、月檔分割；§12A-2 的索引（標籤硬篩＋雙語全文＋只重索引變動的月檔） | 往返讀寫、不覆蓋、刪除進 trash、索引重建一致、只改一個月檔只重索引那一檔、標籤查詢不讀檔 |
| A2 進度 | `core/src/progress/*`、`anchors.rs` | §4.3 的八種算法、期限狀態、快照、錨定日平移 | 每種算法的邊界值、加權、overdue／behind、平移預覽 |
| A3 彙整 | `core/src/aggregate.rs` | 數值依日／週／月彙整（含 `set/unique`）、時間軸查詢 | ISO 週邊界、跨月、unique 計數 |
| A8 標籤對照 | `core/src/tags.rs` | 正規化的鍵；翻譯成 L-Brain／L-Shelf／lore-know 各自的查詢；中英別名 | `Machine_Learning`＝`machine learning`＝`machine-learning`；分層子標籤；中英別名；未知標籤原樣保留 |
| A4 抓取 | `crawl/*` | 五種來源、robots、禮貌、去重、動態檔寫入、擷取規則、保存清除（用假 Http） | robots 解析、間隔、退避、去重、格式、180 天清除、規則失效判斷 |
| A5 LLM 介面 | `server/src/llm/*` | §11 每個任務的 prompt 組裝與回應解析（mock LLM） | 每個任務：合法回應、壞 JSON、超出範圍的值 |
| A6 版面 | `core/src/layout/*` | spec 驗證、迭代（保留與淘汰）、SVG 消毒、錨點格式 | 驗證錯誤訊息、A／B 保留生出 D、消毒擋 script |
| A7 lore-llm | `commons/crates/lore-llm/src/{agy,image}.rs` | 圖像輸出能力、agy 看圖（依 S1／S2 結果，用假 agy 測） | 任務沒宣告就拒絕、檔案收回、逾時 |

### 13.4 第二波（第一波收齊後）

| 包 | 擁有的檔案 | 內容 |
|---|---|---|
| B1 伺服器 | `server/src/{lib,routes}.rs` | §10 路由接上 A1–A6；背景工作用 `lore-jobs` |
| B2 CLI 與排程 | `cli/*`、`scripts/install-chron-schedule.sh` | `due`、鎖檔、通知、LaunchAgent |
| B3 L-Echo | `L-Echo/crates/server/src/chronctx.rs`、actions、nudge | §12 Echo 三列 |
| B4 L-Reader | `L-Reader` 的 reading 相關檔 | 最後開啟與頁數寫進 `reading.json` |
| B5 L-Brain 相關 | `kb-core/src/index.rs`、`lore-learn`、`lore-know/manifests/ch.toml` | `node_tags(tag)` 索引、依標籤的熟悉比例 SQL 計數、類別宣告 |
| B7 Shelf 共用查詢 | `lore-catalog`、`L-Echo/crates/server/src/find.rs` | 把 L-Echo 的快取與評分搬進 lore-catalog（加依標籤查），L-Echo 改用它 |
| B6 L-Deck | `L-Deck/desktop/widgets/chron.js` | widget |

- **主模型自己做**：全部畫面（`web/`，先和作者看圖討論）、每包收回後的測試與提交、找審查 agent 讀過並接線，最後做整體測試、走一遍真實功能、跑一次真模型。
- 每包的完整說明（目標、擁有的檔案、凍結的輸入、編號步驟、各步驟的單元測試名稱、不能碰的檔案、遇到要決定的事就回報）在開工時寫。

## 14. 交付方式：凍結介面，全部平行

不分 v0／v1 依序做。能同時做的就同時做，直接做到目標，再開始真正的測試與版本迭代。

1. **凍結**（主模型）：型別、trait、API 格式、版面元件登記、LLM 任務的輸入輸出，提交成可以編譯的 stub。每一包只依賴這些介面，不依賴別包的實作。
2. **全部平行**：§13 的每一包同時開工，各自一個 worktree。只有「需要作者的 Mac 才能驗證」的部分（agy 生圖、看圖、去背）先對著假的寫，留到真實測試時確認。
3. **同時**：主模型做畫面（先和作者看圖討論）。
4. **收齊**：主模型逐包測試、提交；審查 agent 讀過並接線；整個 workspace 測試。
5. **真實測試與迭代**：在作者的資料上走一遍真實功能、跑一次真模型、在 Mac 上驗證生圖。之後依作者的回饋迭代。

**不在這一輪做的**：`docs/lore-issues.md`（PR #1）的項目留給作者處理。Chron 在那些問題修好之前也要能用：
- Brain 計數沒有標籤索引，只是比較慢。
- Shelf 查詢先在 Chron 的轉接器裡用檔案資訊快取。
- Reader 進度只用已懂段落。

## 15. 測試

- 只測改到的範圍（`cargo test -p lorechron-core <filter>` 之類），用合成資料與暫存資料夾，不碰真的 `private/`。
- 不連網、不叫真的模型；`agy`、`claude`、HTTP 都用假的。
- 動到 commons（`lore-llm`、`lore-learn`、`lore-home`、`lore-engines`）時，最後由主模型跑受影響的 workspace。
- 真模型與真網站只在 M3、M4 驗收時由主模型跑一次。

## 16. 風險

| 風險 | 對策 |
|---|---|
| agy 生圖不穩定或額度不夠 | S1 先驗證；失敗退到 SVG；圖生一次就用很久（進度不重生圖） |
| 錨點找不準 | 作者可拖曳，拖過的不覆蓋 |
| 網頁改版讓擷取規則壞掉 | 自動偵測、LLM 重試一次、提醒作者確認 |
| 網站條款不允許抓取 | 遵守 robots；來源由作者確認；優先用 RSS；量很小 |
| 每則摘要的模型用量 | 同一次執行合併成一次呼叫；量大的任務預設給 Gemini |
| 一句話判斷錯專案 | 一律先預覽；信心不足就讓作者選 |

## 17. 還需要作者的

1. **Lore 風格的參考圖**：主視覺要長得像什麼？給幾張參考圖或描述，放進 `private/shared/chron/style.md`。
2. **每日回顧**的預設時間（之後可改）。
3. **S1–S3 驗證方式**：在你的 Mac 上跑我寫的腳本，還是把 Mac 接到 session 由我直接跑？

## 18. 參考來源

每個例子至少搜尋了 3 種類似做法（完整清單在本文件第一版 `docs/l-flow.md` 的 git 紀錄）；摘錄：

- 飲食與健康：[Plant Points](https://apps.apple.com/us/app/-/id6736978153)、[Eating30](https://apps.apple.com/us/app/-/id6743567954)、[Plant Counter](https://apps.apple.com/gb/app/plant-counter/id6642670343)、[MacroFactor vs Cronometer](https://macrofactor.com/macrofactor-vs-cronometer/)、[Strong vs Hevy](https://repreturn.com/strong-app-vs-hevy/)、[BioMap](https://apps.apple.com/app/6780337778)
- 股票：[Seeking Alpha 筆記](https://seekingalpha.com/article/4805108-how-to-use-seeking-alphas-new-portfolio-notes-feature)、[Stock Events](https://stockevents.app/help)、[stonks](https://github.com/itskovacs/stonks)、[Stockxy](https://alternativeto.net/software/stockxy/about)
- 研究與技術：[roadmap.sh](https://github.com/nilbuild/developer-roadmap)、[Progress Dashboard](https://community.obsidian.md/plugins/progress-dashboard)、[Build Your Own Radar](https://www.thoughtworks.com/insights/blog/build-your-own-technology-radar)、[newreleases.io](https://newreleases.io)
- 語言：[JLPT N1 100 Days](https://apps.apple.com/us/app/id6754262247)、[JPmate](https://apps.apple.com/app/id6779082205)、[Kotodama](https://forums.ankiweb.net/t/add-on-kotodama-jlpt-n5-n1-progress-in-vocab-kanji-and-grammar-from-the-deck-you-already-have/74597)、[Duolingo Score](https://blog.duolingo.com/duolingo-score/)
- 旅遊：[Wanderlog](https://wanderlog.com/plan-a-trip)、[TripIt 與 AI 規劃比較](https://www.techpp.com/2026/09/22/best-ai-travel-planners-that-sync-with-your-confirmation-emails/)、[Stippl](https://docs.stippl.io/blog/best-travel-planning-apps-2026)
- 生成式介面：[A2UI](https://developers.googleblog.com/en/introducing-a2ui-an-open-project-for-agent-driven-interfaces/)、[json-render](https://www.infoq.com/news/2026/03/vercel-json-render)、[LangChain declarative generative UI](https://docs.langchain.com/oss/langchain/frontend/declarative-generative-ui)
- 生圖與找座標：[agy 生圖（社群專案）](https://github.com/nutfull123/claude-image-gen)、[Nano Banana 經 agy](https://github.com/Nurshot/nano-banana-2-asset-skill)、[Gemini 方框偵測（0–1000）](https://ai.google.dev/gemini-api/docs/vision?hl=en)、[Vertex 方框偵測](https://docs.cloud.google.com/vertex-ai/generative-ai/docs/bounding-box-detection?hl=zh-tw)
- 爬蟲：[AWS 爬蟲最佳實務](https://docs.aws.amazon.com/prescriptive-guidance/latest/web-crawling-system-esg-data/best-practices.html)、[robots.txt 指南](https://www.scrapingbee.com/blog/robots-txt-web-scraping/)
