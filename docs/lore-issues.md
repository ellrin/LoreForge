# Lore 既有問題清單（2026-12-02 盤點 · 2026-12-03 結案）

本清單於規劃 L-Chron 時盤點並於 2026-12-03 逐項對照實碼與實際資料量（L-Brain 531 張卡、L-Reader 37 篇論文）評估結案：

| 編號 | 項目 | 狀態 | 處置說明 |
|---|---|---|---|
| **A1** | `kb-core` 標籤／領域查詢補索引並改範圍查詢 | **已解決** | 已於 `commons/crates/kb-core/src/index.rs` 加上 `node_tags_tag`、`node_domains_domain` 索引並改用 `>=` / `<` 範圍查詢，同時啟用 WAL 供跨 app 唯讀。 |
| **A7** | `L-Brain` SQLite 索引持久化 | **已解決** | `L-Brain` 桌面與 CLI server 改寫入 `private/KnowledgeBase/index.sqlite`（已加進 `.gitignore`），L-Chron 實機可直接唯讀卡片熟悉度與推薦。 |
| **PR #2** | `L-Deck` chron widget 依賴 L-Chron 開啟且埠號寫死 | **已解決** | 已移除 `L-Deck/desktop/widgets/chron.js`，期限與回顧直接走 macOS 原生「提醒事項」與 L-Deck 既有提醒 widget。 |
| **A2** | `L-Paper` Brain RAG 重讀卡片資料夾 | **已關閉（不處理）** | 531 張卡搭配既有的 `space_stamp` 快取重讀僅數毫秒，待卡片規模破數千張再評估。 |
| **A3** | `lore-catalog` 查詢邏輯散在兩處 | **已關閉（不處理）** | L-Echo（離線查快取）與 L-Shelf（鄰居球）使用情境不同，暫不硬抽共用以免增加耦合。 |
| **A4** | `L-Shelf` 相似度未用上 `finder_tags` | **已關閉（不急）** | 屬進階優化而非錯誤，後續有需要再獨立迭代。 |
| **A5** | 雙語切詞與 `is_cjk` 有多份 | **已關閉（不處理）** | 避免潔癖重構破壞各 app 既有的搜尋微調。 |
| **A6** | 三套標籤格式未正規化 | **已關閉（暫不處理）** | 待跨 app 同標籤連動出現明顯落差時再處理。 |
| **B1** | `L-Reader` 最近開啟紀錄在 `localStorage` | **已關閉（無關）** | 經實查 `lore-chron` 算論文進度讀的是 `reading.json` 與 `paragraphs.json`，與 `localStorage` 無關。 |
| **C1** | `L-Shelf` 未註冊 `lore-ls://` | **已關閉（暫不處理）** | 目前尚無從其他 app 直開 L-Shelf 單檔的需求。 |
| **C2** | 排程有三套做法 | **已關閉（不處理）** | launchd 與桌面 JS 輪詢各對應不同使用情境，無須強行統一。 |
| **C3** | 跨 app 活動紀錄 `lore-activity` | **已關閉（非問題）** | 屬未來新功能提案，不列入既有問題追蹤。 |
| **D1** | 共用 `robots.txt` 抓取政策 | **已關閉（不處理）** | L-Chron 的 `ch-crawl` 已實作 `robots.txt` 與速率限制，其他 app 無定期爬蟲需求。 |

---

# L-Paper 端到端管線待解問題清單（2026-12-03 10 篇驗證盤點）

本清單整理自 3 → 3 → 4 輪 L-Paper 端到端管線驗證（含 `lore-flow`、`lore-plot`、`lore-notation` 與模型分級／併發實測）。第一至三輪已修正的基礎問題（自動摘要、空章節清理、Springer `sn-jnl` 寬表縮放、`\label` 去重、裸底線 `_`／`&`／`~`／`<`／`>` 跳脫、`inventory` 自動綁定 `p.floats`、`lore-plot` 解析 `a(±b)`／`$a \pm b$`／空白圖防呆／多行圖例／隱藏重複圖例、`lore-flow` 面板標題與 `@id` 前綴匹配、無頭 Keychain 跳過及 public/private 提示邊界清理）已合入 `main`；以下為尚未實作、需開獨立分支經單元測試與重跑驗證後再合回的進階項目：

| 編號 | 優先級 | 影響模組 | 問題與現況 | 建議解法與驗收標準 | 狀態 |
|---|:---:|---|---|---|:---:|
| **LP-1** | **P0** | `L-Paper/crates/server/src/draft.rs` | `draft/audit` 每篇都能精準抓出 20–32 條實質問題（跨段矛盾、過度宣稱、缺少依據、未引用圖表），但目前僅產出報告、未與既有的 `draft/revisions` 串接修補，導致問題 100% 殘留至匯出。 | 提供高嚴重度審稿發現一鍵／批次轉入 `draft/revisions` 的修訂閉環（支援使用者勾選確認 diff 後套用）；驗收：高嚴重度 audit finding 解決率 ≥80%，且不引入新 LaTeX／標點錯誤。 | **待處理** |
| **LP-2** | **P0** | `L-Paper/crates/core/src/draft/skeleton/plan.rs`、`topaper.rs` | 移除與主章節同名的重複標題後，長章節（Methods / Results / Discussion，單章達 10–18 段）全為扁平單層段落；主因是 `skeleton.blocks` 的 `title` 為給作者看的使用者語言，無法直接輸出為英文 LaTeX `\subsection{}`。 | 在 `Block` schema 增設選用英文短標題欄位 `heading`（僅當該章節 ≥2 個 block 且非空時於 `topaper.rs` 輸出 `\subsection{}`）；驗收：長章節具備語意子節階層且 `pdflatex` 零錯誤。 | **待處理** |
| **LP-3** | **P0** | `L-Paper/crates/server/src/draft.rs`、`pc-core/src/textable.rs` | 當從純實驗筆記起稿且論文未預先匯入 `.bib` 時，防捏造機制會使全文為 0 `\cite{}`，同時資料表中來自筆記的純文字 `[N]` 參照編號會變成無文獻對應的懸空字串。 | 支援從筆記參考區塊自動整理候選 BibTeX／文獻清單供作者確認掛載，並於無對應 `.bib` 時清理或標註表格中的懸空 `[N]`；驗收：匯出前檢查不再出現「0 `\cite` 卻含懸空 `[N]`」。 | **待處理** |
| **LP-4** | **P1** | `L-Paper/crates/server/src/draft.rs`、`pc-core/src/draft/skeleton/plan.rs` | Intro、Methods、Results、Discussion 之間容易重複完整敘述同一組核心機制、參數或數據（cross-section repetition）。 | 維護一份輕量「已完整陳述事實／數字帳本」隨章節順序傳遞給 `compose_one`，指示後續章節僅作簡短回扣而不重覆定義；驗收：跨章節同數據完整重述次數 ≤2。 | **待處理** |
| **LP-5** | **P1** | `L-Paper/crates/core/src/draft/skeleton/plan.rs`、`commons/crates/lore-flow`、`lore-notation` | Methods 段落偶爾遺漏實驗筆記中的核心數學方程式，或 `lore-flow` 流程圖引入的符號（如 $\hat{y}$、$L_s$、超參數）未在 Methods 正文定義，且偶有架構語意省略（例如條件輸入未同時連到判別器）。 | 在 `draft/record` 增設結構化 `equations[]` 與符號表欄位，貫穿 Methods 寫作與 `lore-flow` 共享同一份 `notation.json`，並補上流程圖語意檢核（無懸空 loss、條件輸入完整）；驗收：圖中符號 100% 於正文或圖說定義。 | **待處理** |
| **LP-6** | **P1** | `L-Paper/crates/server/src/lib.rs`、`pc-core/src/textable.rs` | 多張表格集中附於 Results 尾端且順序偶爾與正文敘述次序不一致；未自動以 `\textbf{}` 標示同組最佳數值；超過 8 欄的多指標寬表缺少 `\multicolumn` 群組表頭。 | 插入表格時依正文首次 `\ref` 順序排列（或插在對應段落後），提供可選的「數值欄最佳值自動加粗」與雙層表頭支援；驗收：表序與正文引用順序 100% 一致，無 overfull hbox。 | **待處理** |
| **LP-7** | **P1** | `L-Paper/crates/server/src/draft/skeleton.rs` | `POST /draft/skeleton/place` 補寫摘要目前同步卡在 HTTP handler 內，高併發或使用高思考模型時容易觸發請求超時，進而導致 `\abstract{}` 留空。 | 將自動補寫摘要拆為與 `write` 相同的背景 job（含狀態輪詢與失敗提示），點擊「放進論文」立刻完成章節寫入、摘要完成後自動寫回 `main.tex`；驗收：HTTP 回應 <1 秒，高併發零空白摘要。 | **待處理** |
| **LP-8** | **P2** | `L-Paper/crates/server/src/draft/engine.rs`、`tasks.toml` | 全程綁定單一高思考模型導致單篇耗時過長；且 `draft/audit` 目前逐章串行執行（5–10 分鐘）。實測已確認：`lore-plot` 改輕量雲端快 3–4× 且 3/3 滿分通過；`skeleton/write` 改中階模型快 3–5×；地端 12B 僅適用短檢核，不適合長筆記萃取、審稿或主要英文正文。 | 於獨立分支實作：① `draft/audit` 改 `buffer_unordered(5)` 跨章平行化；② 依任務分級預設模型路由（Tier 1 高思考：`skeleton/plan`、`lore-flow`；Tier 2 中階快速：`write`、`record`、`audit`、`abstract`；Tier 3 輕量：`lore-plot`、`answer`、格式微修；Tier 4 地端：短檢核與離線備援）。驗收：單元測試通過且重跑評分不低於全高思考基準。 | **待處理** |
| **LP-9** | **P2** | `L-Paper` 前端與尾段排程 | 寫作與產圖等待期間目前僅能看進度條乾等。實測後端在 `skeleton/write` 執行中所有查詢端點皆於 2–15 ms 內回應 HTTP 200，已具備即時互動基礎。 | 於獨立分支規劃並驗證漸進式互動 UX：① `skeleton/write` 期間開放逐章完稿即時檢視／微調與同步核對萃取表格；② 尾段 `lore-flow`、`lore-plot` 與平行 `draft/audit` 同步執行。驗收：不影響寫作鎖安全與最終審稿分數，體感等待時間顯著縮短。 | **待處理** |
