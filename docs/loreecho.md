# L-Echo 設計草稿 — 2026-11-11

> 狀態：**草稿**。名稱已定（L-Echo）；§9 其餘待決事項定了之後才做到那一段。

一個個人學習助理：桌面右下角的圓形小圖示，點開後展開成一個有人物、有語音的聊天面板。
它接 Claude 或本機模型，**知道你知道什麼**（讀 L-Brain），話不多、以中文為主、偏學習討論；
討論中的想法可以用「特化按鈕」整理後存成 L-Paper 的筆記或 L-Brain 的知識卡。

icon 草圖：`docs/assets/loreecho-logo-draft.svg`（賽博龐克機器人頭的輪廓：後梳的頭髮、圓形護目鏡、
額頭裂痕、下顎護板、小鬍子、高領；風格同其他 app 的 logo：深紫底、霓虹線條、發光、紅藍錯位）。

## 1. 外觀與視窗

| 狀態 | 樣子 |
|---|---|
| 收合 | 圓形泡泡（約 64px），預設在右下角，**可拖曳**，位置記在 private；常駐時外圈有麥克風收音的光環 |
| 展開 | 從泡泡長出的透明視窗（620×620，作者 2026-11-11 改成視覺小說的構圖）：左邊站著人物的全身圖（`full/`，可以大到腳下被視窗底邊裁掉），稍微壓在右邊的對話欄上；右邊是上方列＋較早的對話、功能列表（選項列）、掛著人物名牌的對話框（目前這句話）和輸入列（麥克風） |
| 人物狀態 | `idle`／`listening`／`thinking`／`speaking` 四張圖（或一張圖＋動畫），說話時嘴型可先用簡單的開合切換 |

- Tauri 無邊框、透明、置頂的小視窗；但 App 本身是一般 App（Dock 圖示、App 選單：隱藏、結束 ⌘Q、視窗 → 最小化 ⌘M；點 Dock 圖示帶出泡泡或視窗）。展開視窗可拖曳左邊／上邊調整大小（420–1000 px，記在 state.toml）。系統匣／選單列也有圖示可以叫出來。
- 介面配色走共用主題（`commons/ui/theme.css`），按鈕與提示用 `commons/ui` 的共用元件。人物圖本身不套主題色。
- 快捷鍵叫出／收起（例如 ⌥Space，可改）。

## 2. 對話

- **只記當次對話**：對話存在記憶體，關掉面板（或按「新對話」）就清掉，不寫長期記憶。
  - 唯一會落地的是你按了特化按鈕存下來的東西。
- 回答**偏短**：人物設定的系統提示要求 1–3 句、口語、繁體中文（`lore-llm` 的 `zhtw` 會再轉一次）；你說「詳細一點」才展開。
- 走 `lore-llm`：新任務類別放在「問答」（`ask`，自動＝有本機用本機），任務例如 `le-chat`、`le-note`、`le-cards`。
  - 注意：Claude 走訂閱（`claude -p`）不能串流，一次回整段，語音會比較慢開口；走 API 或本機可以邊生邊念。

## 3. 「知道你知道什麼」— 接 L-Brain

每一輪對話前，從你的話裡找出相關的知識卡，連同**你對它的熟悉度**一起放進提示：

1. `kb-core` 的 `scan`（術語掃描：標題＋別名）＋ FTS 搜尋，找出相關卡片。
2. 讀 `progress/<目前成員>/` 的狀態：`known`（你懂）、`learning`（在學）、`stale`（很久沒碰）、沒有卡（你不知道）。
3. 提示裡寫成：「使用者已懂：A、B（不必解釋）；正在學：C（可以考考他）；沒有卡：D（要從頭講）」，附卡片摘要（有字數上限）。

只讀不寫：讀的時候直接用 `kb-core` 開 `private/KnowledgeBase`（檔案是真相，索引可重建）。
畫面上會顯示這輪參考了哪幾張卡，點了用 `lore-kb://` 在 L-Brain 打開。

## 4. 特化按鈕

討論到一半、有想法時按，**先給你預覽、你確認了才存**，絕不自動寫入。

| 按鈕 | 做什麼 | 存到哪 |
|---|---|---|
| 整理成筆記 | 把這段討論整理成完整筆記（問題、討論過程、結論、待查） | **L-Paper 新增的「筆記」功能**（§5） |
| 做成知識卡 | 抽出 1–N 張卡的候選（標題、內容、標籤、連結到既有卡），逐張勾選 | L-Brain 的**待審區**（作者定案），回 KB 確認後才變成正式卡（`learning`） |
| 記下靈感 | 一句話的快速記錄，不整理 | 筆記的「靈感」收件匣 |
| 記到 Chron | 一句話記進 L-Chron 的專案（句子由 L-Echo 自己的模型解析） | `lore_chron::ops::quick_ask` → 任務 `le-chron-quick` → `quick_parse` → 預覽 → 確認 → `ops::apply_preview` 直接寫 L-Chron 的檔案，L-Chron 不用開 |
| 加里程碑 | 加一個里程碑，句子裡有日期就是期限，沒有就無期限 | 同上 |

**L-Chron**（`L-Echo/crates/server/src/chronctx.rs`，資料層是共用 crate `commons/crates/lore-chron`）：App 的前端和資料分開，L-Echo 直接讀寫 L-Chron 的資料夾（`private/LoreChron`），不管 L-Chron 有沒有開；不走 L-Chron 的 HTTP，也沒有收件匣。功能列表的「記到 Chron」「加里程碑」，也可以用說的（句首「記到 Chron」「加里程碑」）。流程照 §4a：句子 → `quick_ask`（候選專案與里程碑來自索引 `Application Support/LoreChron/index.sqlite`，只讀有變的檔案）→ L-Echo 自己的模型（任務 `le-chron-quick`，JSON，預設 `agy:selected`、備援 `claude:selected`）→ `quick_parse` → 預覽卡（專案名、要寫的紀錄或里程碑標題與期限／無期限；信心低於 0.6 時其他專案列成選項）→ 你按「存下」或說「好／對」，也可以先改 → 取 `Store::lock` 後 `ops::apply_preview` 寫入 → 一行提示加「打開」（`lore-ch://project/<pid>`）。模型現在不能用：直接說「模型現在不能用，這句話沒有記下」，原話留在輸入框，不寫任何東西。
**小鈴鐺**：泡泡和標題列各有一個鈴鐺，數字 = `today::summary(...).bell()`（快到期 ∪ 落後，跨專案，同一個里程碑只算一次），每 5 分鐘和每次「記到 Chron」存下後重算（`GET /api/chron/today`，本機算）；0 就不顯示。它不會自己開視窗，也不會自己說話；點開是一份短清單（專案 · 里程碑 · 百分比 · 快到期／落後），每一列打開 `lore-ch://project/<pid>`。提醒走 macOS 內建的「提醒事項」，L-Echo 不再被 L-Chron 主動發問（沒有 nudge）。問進度、今天、期限時，Echo 會把 `today::summary` 的前 10 行放進上下文（雲端模型也可以，作者 2026-12-02 定）。

寫入的路徑：對方 app 開著時走它的 API（`ports.json` 找埠，例如 KB 的 `POST /api/nodes`），
沒開時直接用 `kb-core`（KB）或寫進 L-Paper 的筆記資料夾，下次開 app 時索引會補上。

## 5. L-Paper 新增「筆記」

- 位置：`private/PaperComposer/notes/<日期>-<標題>.tex`（作者定案：**LaTeX**，可以直接用進論文），前面一段 front matter：
  來源（學習夥伴／手寫）、建立時間、相關的 KB 卡 id、標籤。
- L-Paper 上方列加「筆記」：清單、閱讀、編輯；可以「插入到論文」（之後再做）。
- 一律照 `lore-notation`：方程式用登記過的巨集、參照用 `\ref{…}`、產生的文字跑它的檢查，存檔前檢查不過就先給作者看。

## 6. 人物（全部在 private）

```
private/<App>/characters/<id>/
  character.toml   名稱、個性提示（話少、語氣）、預設聲音、語言
  avatar/          idle.png listening.png thinking.png speaking.png（頭像：泡泡）
  full/            同樣四種狀態的全身圖（從頭到腳、去背：展開視窗；沒有就用頭像）
  voice/           聲音設定；自訓聲音的參考音檔或模型路徑
```

- **狀態（2026-11-11 作者要求至少 8 種）**：`idle` 待機 · `listening` 聽 · `thinking` 想 · `speaking` 說 · `happy` 開心 · `unsure` 不確定 · `surprised` 驚訝 · `waiting` 等待（長時間工作）· `searching` 查知識庫 · `noting` 記筆記。`avatar/`（縮圖、泡泡用）和 `full/`（對話人物、展開視窗用）**各自**每個狀態一張，都能換；缺的狀態依序退回 `idle`（`searching`→`thinking`→`idle`、`noting`→`speaking`→`idle`、`waiting`→`thinking`→`idle`、其他→`idle`），缺圖不會壞。
- 齒輪的 app 分頁「人物」：名稱、個性、每個狀態一格拖放區（縮圖和全身各一排，附預覽）、切換人物、匯出／匯入人物資料夾。圖存在 `private/LoreEcho/characters/<id>/`（工具資料），不進 repo。
- 可以有多個人物，在齒輪裡切換；`private-example/<App>/` 只放一個中性的範本人物（用 icon 的輪廓當 avatar）。
- 上傳幾張圖 → 裁切成四種狀態（第一版手動指定，之後可以讓模型幫忙去背／挑表情）。

## 7. 語音（macOS，Apple 內建）

作者定案（2026-11-11）：**先做 macOS，語音走 Apple 內建（Apple Intelligence 那一套）**。
共用 catalog 早就把它們列為預設：`ears = apple-speech`（`SpeechTranscriber`）、`mouth = macos-voices`，0 GB、由系統下載。

| 部分 | 做法 |
|---|---|
| 聽（STT） | Apple `SpeechAnalyzer`／`SpeechTranscriber`（裝置上辨識）；catalog 的摘要目前寫「英、日」，**中文（台灣）是否支援要在真機上確認**，不行時退回舊的 `SFSpeechRecognizer`（zh-TW） |
| 說（TTS） | `AVSpeechSynthesizer`，系統聲音（Premium／加強版中文聲音在系統設定免費下載）；每個人物可指定一個聲音 |
| 自訂聲音 | **不做**（作者 2026-11-12：「Qwen3-TTS 也不要，我不愛廣東腔」）。改用 Apple 的**個人聲音**（Personal Voice，作者自己在系統設定做的聲音）和系統聲音；每個人物可調語速、音調 |
| 常駐 | 按鈕切換：麥克風一直開，用語音辨識本身的停頓切句；收合時只亮光環。喚醒詞之後再說 |

- 這些都是 Swift／Apple 框架，Rust 這邊透過一個小的 Swift 輔助程式（或 Tauri 外掛）呼叫；共用的介面放在 `commons/crates/lore-voice`（`commons/CLAUDE.md` 早就留了名字），L-Deck 是現成的 Swift 專案可參考。
- 預設是按住說話；常駐要你自己打開。
- **2026-11-11 已做（作者：「語音為啥是之後的階段？一起補吧」）**：`commons/crates/lore-voice`（Swift 輔助程式 `lore-voice-helper`，由 build.rs 用 swiftc 編；聽 = `SpeechTranscriber`，這台 macOS 27 支援且已安裝中文（台灣），不支援或沒下載時退回 `SFSpeechRecognizer`；說 = `AVSpeechSynthesizer`），L-Echo 的麥克風（按住說話／常駐、說完就送出）、朗讀回覆（串流一句一句念、Esc 或點人物停止、人物在念完前都是 speaking）、人物的聲音與語速。在這台 Mac 上確認過：列出聲音、合成到檔案、再用 SpeechTranscriber 辨識回文字；麥克風、權限提示與實際音質要作者自己試。
- 同一輪也加了人物的**主題曲**（`theme.<ext>`，播放鈕、說話／聆聽時調小聲、收起或換人物淡出、不自動播放）和**角色設定**（身分與背景、說話風格、口頭禪、稱呼、關係、喜歡／不喜歡、範例對話；組進系統提示，範例當成前幾輪對話）。
- 測試只用假的 STT／TTS；Apple 引擎一律標 **not tested on real hardware**（雲端是 Linux，跑不了）。
- **2026-11-12 改版（作者試用後：「字出來很快，聲音很慢，而且一堆廣東腔我恨」）**：
  - Qwen3-TTS（描述／台灣口音／我的錄音、下載、候選）整個拿掉；人物資料夾裡舊的 `voice/` 不再讀、不匯出，那個人物改用它的系統聲音，不報錯。
  - 「文字跟著聲音」（一般 → 語音，預設開，朗讀回覆關掉時不作用）：對話框像視覺小說一樣，一句開始念時才出現，句子裡跟著系統聲音的逐字事件；
    停止、取消、或第一句送出 4 秒後還沒聲音時整段一次顯示；完整回覆照樣進對話紀錄。
  - 快一點開口：第一句在第一個逗號（前面至少 6 個字）就先念；打開視窗時先把人物的聲音載入（不出聲）。這台 Mac 上合成一句的時間：冷的 0.35 s、載入後 0.18 s。
  - 人物 → 聲音：個人聲音一組排最上面，系統聲音（人物語言優先、加強版／高品質標出），Eloquence 機械音放最後「其他（機械音）」；一行「更多聲音」提示＋開啟系統設定；
    語速、音調（pitchMultiplier 0.5–2）各自存在 character.toml。
  - 個人聲音：只在按「使用個人聲音」時才請求權限（`requestPersonalVoiceAuthorization`）；拒絕過／還沒做聲音各一行提示＋開啟系統設定。
    權限算在跑輔助程式的 App 頭上（打包後是 L-Echo.app；從終端機跑時是終端機，這台上直接回「拒絕」）。真機上的提示與播放**沒有測過**。
- 之後可以評估：Apple 裝置上的 Foundation Models 當成另一個「本機腦」，不佔 llama-server 的記憶體（要確認中文品質）。

## 8. 本機模型共用與優先權（對所有 app 都有用）

> **2026-11-11 作者改定，本節被 `docs/local-models.md` 取代**：不做獨立管家程式，改成每個 app 內建同一套共用規則（`lore-llm` 的 `shared_runtime`），一次只留一個模型。以下保留作為歷史。

現況：`LocalRuntime` 在**一個程序內**保證只開一個 llama-server，由 L-Paper 開；其他 app 讀
`private/shared/engine.toml` 的 url 連過去。沒有人管「誰先」，L-Paper 關了模型也跟著停。

提案：**一個共用的模型管家**（小背景程序，暫名 `lore-modeld`，放 commons）

- 整台電腦只有它能開 llama-server（以及之後的 STT／TTS 模型）；任何 app 需要時把它叫起來（鎖檔在 `ports.json` 同一個快取資料夾），沒人用時依 `idle_minutes` 釋放。
- app 不再直接連 llama-server，而是透過管家送請求（同樣是 OpenAI 相容介面，`lore-llm` 只換 url，其他不變）。
- **優先權佇列**：
  1. 你**正在操作的 app**（視窗在前景；Tauri 的 focus 事件回報給管家）
  2. 互動式請求（對話、語音）高於背景批次（整理、翻譯、批次審稿）
  3. 同等級先來先服務
- 一次只跑一兩個請求（llama-server 的 slot 數）；背景工作在**兩個請求之間**讓位，不中途砍掉（要砍也只砍串流中的背景請求，之後重送）。
- 換模型的規則：目前載入的模型夠用就不換；前景有請求在等時不為背景工作換模型；需要看圖而目前模型不能看時才換。
- 記憶體不夠同時放 LLM＋TTS 時：LLM 優先，TTS 退回系統聲音（第一版就是這樣，不用額外管）。

這一塊獨立於學習夥伴，可以先做，L-Paper／L-Slide／L-Reader 都會受益。

## 9. 待作者決定

1. ~~名稱~~ → **L-Echo**：資料夾 `L-Echo/`、`private/LoreEcho/`，短名 `le`（`ports.json` 的 `le`；**沒有** `lore-le://`，其他 app 不需要打開它），任務前綴 `le-`。
2. ~~筆記格式~~ → **LaTeX**（`.tex`，過 `lore-notation`）。
3. ~~新知識卡~~ → **先進待審區**，在 KB 確認後才成為正式卡。KB 需要新增待審區（清單＋確認／修改／丟掉）。
4. ~~模型管家~~ → ~~先採獨立的小背景程序 `lore-modeld`~~ → **2026-11-11 改定**：每個 app 內建共用規則，見 `docs/local-models.md`。
5. ~~平台~~ → **先做 macOS**；語音配 Apple 內建（§7）。

## 10. 建議的施工順序

| 階段 | 內容 |
|---|---|
| 0 | 本稿＋icon 定案（icon 已減線條，表情照作者的參考圖：八字眉、半垂眼皮、下垂嘴角） |
| 1 | **已完成（改定）**：本機模型共用規則（`lore-llm` 的 `shared_runtime`，見 `docs/local-models.md`）；L-Paper 不再擁有模型，所有 app 經 `acquire` 用同一個 llama-server |
| 2 | **進行中**：新 app 骨架：泡泡／展開視窗、拖曳、文字對話、範本人物、齒輪（共用分頁） |
| 3 | 接 KB：相關卡＋熟悉度放進提示，顯示參考了哪些卡 |
| 4 | 特化按鈕：知識卡 → KB；L-Paper 筆記功能 → 整理成筆記、記下靈感 |
| 5 | **已完成（2026-11-11，和階段 2 一起）**：語音：`lore-voice`（STT＋系統 TTS）、按住說話、常駐模式 |
| 6 | 自訂聲音、多人物、avatar 動畫 |

## 4a. 特化按鈕的介面約定（2026-11-12，三個 app 同時做）

**L-Paper 筆記**（§5）
- 檔案：`private/PaperComposer/notes/<YYYY-MM-DD>-<slug>.tex`，開頭 `% ---` front matter 區塊（`% source: loreecho`、`% created: <ISO>`、`% kind: note|idea`、`% kb: id1, id2`、`% tags: a, b`、`% title: …`），之後是 LaTeX 內文（過 lore-notation 檢查）。靈感（`kind: idea`）收在同一個資料夾，清單裡分開顯示。
- API（L-Paper 開著時）：`GET /api/notes`、`GET /api/notes/{id}`、`POST /api/notes {title, body, kind, tags, kb, source}` → `{id, path, findings}`（lore-notation 檢查結果；有阻擋性問題時回 422 和問題清單，不寫入）、`PUT /api/notes/{id}`、`DELETE`（移到 `notes/.trash/`）。
- L-Paper 沒開時：L-Echo 直接照上面的格式寫檔（同樣先跑 lore-notation 檢查、不覆蓋：撞名加 `-2`），L-Paper 下次開啟時列出。

**L-Brain 待審區**（§4 作者定案）
- 檔案：每個空間的 `pending/<id>.json`（kb-core 的卡片欄位＋`source`、`created`、`from_conversation`）。待審卡不出現在一般清單、複習、搜尋。
- API（L-Brain 開著時）：`GET /api/pending`、`POST /api/pending {cards:[{title, summary, body, tags, links, kind, source}]}` → `{ids}`、`POST /api/pending/{id}/accept`（可帶修改）→ 成為正式卡（狀態 learning）、`DELETE /api/pending/{id}`。
- L-Brain 沒開時：L-Echo 用 kb-core 直接寫進 `pending/`（只寫這個資料夾），KB 下次開啟時看得到。
- KB 介面：左側導覽「待審 N」，清單＋逐張 確認／修改／丟掉。

**L-Echo 按鈕**：整理成筆記、做成知識卡、記下靈感。都是「先預覽、作者確認才存」；預覽可以直接改；存好後一行提示附「打開」（`LoreLinks.open("pc"|"kb", …)`）。用的模型照任務類別（`le-note`、`le-cards` = 整理與格式；`le-idea` 不用模型）。
