# Lore 既有問題清單（2026-12-02 盤點）

規劃 L-Chron 時順便讀過 commons 與各 app，對照 2026-12-01 的效能優化（`cabe32a`、`7001799`、`a67dcfb`、`35390b0`、`542ea4c`）後整理出來的。這裡只記錄，不修改程式。每一項都附位置、現況、影響、建議和大小（小＝一個檔、一兩個測試；中＝一個 crate；大＝跨 app）。

原則參照：為了拿一點資訊，不把整個資料庫讀一遍。最好的範本是 `lore-know` 的 `query_relevant`：先依標籤在 SQLite 裡硬篩，再評分，只讀出勝出的 Top-K。

## A. 檢索與效能

### A1. kb-core 的標籤查詢沒有索引　〔小〕
- **位置**：`commons/crates/kb-core/src/index.rs:29-30`、`:344`
- **現況**：`node_tags(id, tag)` 只建了 `node_tags_id`（依 id）的索引。`list` 依標籤篩選時，用的是 `t.tag = ? OR substr(t.tag, 1, length(?) + 1) = ? || '/'`。
- **影響**：依標籤查卡片會掃整張 `node_tags`。另外，`substr` 的寫法本身就用不到索引。
- **建議**：
  - 加 `CREATE INDEX node_tags_tag ON node_tags(tag)`。
  - 子標籤改用範圍條件 `tag >= 'a/' AND tag < 'a0'`（`/` 的下一個字元是 `0`），讓索引用得上。
- **關聯**：L-Chron 的 Brain 進度計數需要這一項（`docs/l-chron.md` 分包 B5）。

### A2. L-Paper 的 Brain RAG 會把整個卡片空間讀進記憶體　〔中〕
- **位置**：`L-Paper/crates/server/src/kb.rs`（`load_space_cached`、`relevant_cards_for_in`）
- **現況**：
  - 用資料夾的修改時間、檔案數、最新檔時間判斷快取，這部分很好。
  - 但只要有任何一張卡片變動，就會重讀整個 `nodes/` 的所有 JSON，再在記憶體裡逐張評分。
- **影響**：每改一張卡片，下一次查詢就要付出讀完整個卡片庫的代價；卡片越多越慢，記憶體裡也一直放著整個卡片庫。
- **建議**：
  - 改查 kb-core 已有的 SQLite 索引：先用 `node_tags`、`node_domains` 硬篩，再用 `fts` 評分，最後只讀出 Top-K 的卡片檔（同 `lore-know` 的做法）。
  - 一層連結的擴展用 `links` 表查。

### A3. 查 Shelf 目錄的邏輯散在兩處，目錄本身沒有查詢介面　〔中〕
- **位置**：`L-Echo/crates/server/src/find.rs`（`cached_local_entries`、`query_terms`、`score_local`）；`L-Shelf/crates/server/src/index.rs`；`commons/crates/lore-catalog`
- **現況**：
  - `lore-catalog` 只提供讀寫紀錄，沒有查詢功能。
  - L-Shelf 沒開時，L-Echo 自己寫了一份「檔案資訊快取＋切詞＋評分」來查；L-Shelf 伺服器又有另一份記憶體索引與切詞。
- **影響**：兩份邏輯對同一個問題可能給出不同結果；第三個要查目錄的 app（例如 L-Chron）會寫出第三份。
- **建議**：把 L-Echo 的快取與評分搬進 `lore-catalog`，做成共用的唯讀查詢（加上依 Finder 標籤篩選）。L-Echo、L-Chron 都改用它。
- **關聯**：`docs/l-chron.md` 分包 B7。

### A4. L-Shelf 的標籤沒有用在檢索　〔小〕
- **位置**：`L-Shelf/crates/server/src/index.rs:4`（說明）、相似度計算
- **現況**：
  - 檔案說明仍寫「No tags exist yet」。但 `3954da9` 已經加了離峰自動標籤，`FileRecord.finder_tags` 有資料了。
  - 相似度仍只用名稱、時間、種類、來源網站、資料夾五個因素；`finder_tags` 只用來判斷「個人資料」。
- **影響**：標籤做好了，找相近檔案、搜尋時卻用不上。
- **建議**：相似度加一個標籤因素（或先用標籤硬篩），並更新說明。

### A5. 雙語切詞有多份，而且規則不一樣　〔中〕
- **位置**：

  | 檔案 | 規則 |
  |---|---|
  | `commons/crates/lore-know/src/select.rs:42` `tokenize_bilingual` | 英文 ≥ 2 字小寫，中文兩字一組 |
  | `commons/crates/lore-flow/src/knowledge.rs:169` `tokenize` | 另外做詞形處理、`U-Net`→`unet` |
  | `L-Echo/crates/server/src/find.rs:210` `query_terms` | 自己的一套 |
  | `L-Shelf/crates/server/src/index.rs:244` `tokens` | 處理分隔符、camelCase、中文兩字一組 |
  | `commons/crates/kb-core/src/index.rs:40` | FTS5 `trigram` |
  | `commons/crates/lore-know/src/index.rs` | `fts_bi` 用 `unicode61`，再自己切成兩字一組 |

  另外，`is_cjk` 至少有 12 份（kb-core、lore-know、lore-flow、lore-llm、lore-fonts、L-Echo ×2、L-Paper ×3、L-Shelf ×2、L-Slide），判斷範圍不一定相同。
- **影響**：同一個查詢在不同 app 命中的東西不同；某一份修好了，其他幾份還是舊行為。
- **建議**：
  - 在 commons 放一份共用的切詞（可以就用 `lore-know` 的 `tokenize_bilingual`，把 lore-flow 的詞形處理併進去）與一份 `is_cjk`，各處改用它。
  - kb-core 的 FTS 要不要從 trigram 改成同一套，另外評估（要重建索引）。

### A6. 三套標籤格式，沒有共同的正規化　〔中〕
- **位置**：`commons/crates/kb-core/src/tags.rs`（L-Brain）；`commons/crates/lore-know/src/index.rs:455`（只轉小寫）；`L-Shelf/crates/server/src/filing_ai.rs:122-124`、`:197`（`clean_topic`）
- **現況**：

  | 系統 | 格式 | 例子 |
  |---|---|---|
  | L-Brain | 領域小寫加連字號，標籤用 `/` 分層，另有中文 label | `deep-learning`、`deep-learning/cnn` |
  | lore-know | `facet` 加自由文字，比對只轉小寫 | `domain: machine learning` |
  | L-Shelf | 研究主題用底線大寫（也是資料夾名稱），另有 4–8 個雙語關鍵字 | `Medical_Image_Segmentation`、`外傷` |

- **影響**：同一個概念（`machine-learning`、`machine learning`、`Machine_Learning`）在三邊互相對不上。「用標籤快速精確地使用知識」只在同一個系統內成立，跨 app 就失效。
- **建議**：
  - commons 放一個共用的標籤鍵正規化：轉小寫；空白、`_`、`-` 一律變成 `-`；保留 `/` 分層；中文不變。
  - 各索引另存正規化後的鍵（lore-know 已有 `tag_key` 欄位，只要改算法）。
  - 再加一張對照表，處理中英同義（`電腦視覺` ↔ `computer-vision`）；L-Brain 的 `tags.json` 已有中文 label，可以當作來源。
  - L-Shelf 的資料夾名稱照舊，只在比對時正規化。

### A7. L-Brain 的索引只在記憶體裡，別的 app 讀不到　〔小〕
- **位置**：`commons/crates/kb-core/src/kb.rs:32`（`KbOptions.index_path`）、`:115`；L-Brain 的伺服器沒有任何地方設定 `index_path`
- **現況**：kb-core 支援把索引存成 SQLite 檔，但 L-Brain 沒有設定，所以索引每次開啟都在記憶體裡重建，關掉就沒了。
- **影響**：
  - 其他 app 想用標籤快速查卡片（例如「這組標籤的卡片熟了幾成」）時，沒有檔案可以讀，只能自己讀完所有卡片檔。
  - L-Brain 每次啟動都要重建整個索引。
- **建議**：
  - L-Brain 把 `index_path` 設成 `private/KnowledgeBase/index.sqlite`（或放在 Application Support，比照其他 app 的快取）。
  - 同時做 A1 的標籤索引。
  - 讀取端一律用唯讀模式開啟。注意 `Index::open` 會清掉並重建結構，讀取端不能用它。
- **關聯**：L-Chron 的 Brain 進度與建議連結依賴這一項；在它修好之前，這兩個功能在真的電腦上會顯示「讀不到」。

## B. 資料放的位置

### B1. L-Reader 的「最後開啟、最近順序」只存在 WebView 的 localStorage　〔小〕
- **位置**：`L-Reader/web/app.js:249-250`、`:3131-3132`（`lr.opened`、`lr.recent`）
- **現況**：檔案層級（`papers/<sha>/`）沒有閱讀時間與讀到第幾頁。
- **影響**：
  - 別的 app（`lore-learn::reader`）看不到「最近讀了什麼」。
  - WebView 的資料一清空就沒了；多台電腦之間也不會同步。
- **建議**：寫進 `reading.json`（或新的 `recent.json`），並由 `lore-learn::reader` 提供讀取。
- **關聯**：L-Chron 的 Reader 進度（分包 B4）。

## C. 跨 app 的一致性

### C1. 連結白名單與 URL scheme 不齊　〔小〕
- **位置**：`commons/crates/lore-engines/src/lib.rs`（`link_allowed`）；各 app 的 `apps/desktop/Info.plist`
- **現況**：
  - 只有 L-Brain、L-Paper、L-Reader、L-Slide 註冊了 URL scheme，`link_allowed` 也只放行 `lore-pc/sc/lr/kb://`。
  - L-Shelf（`ls`）、L-Echo（`le`）沒有 scheme。
- **影響**：別的 app 不能用 `LoreLinks` 開到 L-Shelf 的某個檔案或資料夾。
- **建議**：L-Shelf 註冊 `lore-ls://`（例如 `lore-ls://file/<sha>`）並加進白名單；L-Echo 視需要。

### C2. 排程有三套做法　〔中，設計〕
- **位置**：`L-Brain/crates/server/src/reminders.rs:504`（`spawn_scheduler`：app 開著才跑的每分鐘排程）；`scripts/install-shelf-schedule.sh`（launchd 一次性指令）；`L-Deck/desktop/widgets/*`（JS 計時器）
- **影響**：
  - 行為不一致：L-Brain 的提醒要 app 開著才會響。
  - 插電、閒置、鎖檔、通知這些判斷，各寫一份。
  - 下一個要排程的 app 會再多一套。
- **建議**：抽一個共用的「到期就跑」機制，負責 launchd 安裝、到期判斷、鎖檔、插電與閒置判斷、通知、轉給 L-Echo。L-Shelf 的做法最完整，可以當基礎。

### C3. 沒有跨 app 的活動紀錄　〔大，設計〕
- **現況**：
  - 各 app 做了什麼（讀懂幾段、寫了多少字、做好一份投影片、卡片變熟、檔案歸檔）只留在各自的資料裡，沒有共同的格式。
  - L-Deck 的 `GitSummary.swift` 只看 git。
- **影響**：
  - 想知道「今天在 Lore 做了什麼」，只能逐一讀每個 app 的資料。
  - L-Echo 的回顧、L-Deck 的摘要，以及之後的 L-Chron，都要各自去拼湊。
- **建議**：
  - 一個共用 crate（暫名 `lore-activity`）：每個 app 在完成有意義的事時附加一行小事件，存在本機、保留期限有上限、不進 git。
  - 讀取端依標籤或來源篩選。
  - 先從 L-Reader、L-Brain 開始，逐個接上。

## D. 網路禮貌（政策，不是錯誤）

### D1. 沒有任何地方讀 robots.txt；L-Paper 抓網頁時偽裝成瀏覽器
- **位置**：`L-Paper/crates/server/src/newtemplate.rs:389`（Safari 的 User-Agent，`:1148` 的測試確認不帶 app 名稱）
- **現況**：
  - `lore-research` 有每個來源的暫停與退避。
  - `lore-docsrc` 的 arXiv 每 3 秒一次。
  - 但沒有 robots.txt 處理。
- **影響**：目前量很小，風險低。之後如果有定期抓取（例如 L-Chron 的來源），應該有共同的規則。
- **建議**：
  - 決定一份共同政策：哪些情況讀 robots、用什麼 User-Agent（通用名稱、不帶個人資訊）、每個主機的最小間隔。
  - 放進 `lore-research` 的 `Http`，讓各處共用。
  - L-Paper 用瀏覽器 User-Agent 看起來是刻意的，保留與否由作者決定。

## 建議順序

| 順序 | 項目 | 理由 |
|---|---|---|
| 1 | A1、A7、A4、B1、C1 | 都是小改動，馬上見效 |
| 2 | A3、A5、A6 | 讓檢索與標籤在各 app 一致，之後的 app 不再複製 |
| 3 | A2 | 依賴 A1、A5 |
| 4 | C2、C3、D1 | 設計層級，最好跟 L-Chron 一起定 |

A1、A3、B1 也在 L-Chron 的分包裡（B5、B7、B4）。如果先在這裡解掉，L-Chron 就直接用。
