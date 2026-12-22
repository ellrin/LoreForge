# L-Slide — 詳細說明

> 精簡版見 [README](../README.md)。這份是完整的操作、資料格式與 API 說明。

任務式簡報編輯器：選「任務版型」（例如論文報告）＋「風格版型」（從 PPTX 收集的母片、標籤字型、色票、元件），放入論文等素材，快速產生初稿，再在畫布上細修，輸出 PPTX／PDF。與個人知識庫、對照表串聯。設計見 `../private/shared/docs/ecosystem-design.md`（作者的私人筆記） §7。

目前完成 **B3：畫布編輯器 v1**（Rust 核心 `commons/crates/lore-canvas` ＋ axum 伺服器 ＋ 純 JS DOM/SVG 編輯器）。生成流程有「論文報告」（`crates/server/src/todeck/`，見 [`../docs/paper-deck.md`](../../docs/paper-deck.md)）。

## 執行

```sh
cargo run -p sc-server            # http://127.0.0.1:7880 ，workspace 預設為 ../private/SlideComposer
SLIDECOMPOSER_WORKSPACE=/path/to/SlideComposer-private \
SLIDECOMPOSER_DECKS=/tmp/decks cargo run --release -p sc-server -- --port 7880
cargo test                        # 全部離線（合成測資）
```

Mac App：在 LoreForge 根目錄執行 `scripts/install-apps.sh L-Slide`（`apps/desktop` 的 Tauri 殼，伺服器在 App 裡以任意可用的埠啟動）。圖示原始檔為 `apps/desktop/icons/logo.svg`，換圖後轉成 1024px 的 `logo.png`，再於 `apps/desktop/` 執行 `cargo tauri icon icons/logo.png -o icons` 重新產生各尺寸（只保留 `tauri.conf.json` 列出的檔案）。

- `SLIDECOMPOSER_WORKSPACE`：風格包與簡報所在的私人 repo（`styles/`、`decks/`）。
- `SLIDECOMPOSER_DECKS`：另指簡報資料夾（例如把真實簡報放在暫存區，不進任何 repo）。
- `SLIDECOMPOSER_CHROME`：PDF 與公式備用圖片用的 Chrome/Chromium 路徑（預設找 `/Applications/Google Chrome.app`）。
- `SLIDECOMPOSER_CHROME_ARGS`：額外給 Chrome 的參數（空白分隔），例如以 root 執行的容器裡要 `--no-sandbox`；預設不加，沙箱保持開啟。
- 方程式需要 pandoc（`lore-math` 旁掛；`LORE_PANDOC` 可指定路徑）。

## 架構

| 位置 | 內容 |
|---|---|
| `../commons/crates/lore-canvas` | 場景模型（投影片／物件／文字段落與 run＝標籤＋強調）、風格規則、可復原的操作、幾何（連接點、黏著、對齊）、漸進揭露產生器、元件、PPTX ↔ 畫布轉換（未改動的物件保留原 XML，未改動的投影片逐位元組相同） |
| `crates/core`（`sc-core`） | workspace、簡報資料夾（`deck.json`＋`source.pptx`＋`assets/`）、匯入、存檔、匯出 PPTX、Chrome 列印 PDF、OMML↔LaTeX 快取 |
| `crates/server`（`sc-server`） | axum，127.0.0.1:7880，JSON API（見 `crates/server/src/lib.rs` 開頭的表） |
| `apps/desktop` | Tauri 桌面殼：在 App 裡啟動伺服器並開啟視窗 |
| `web/` | 編輯器（無建置步驟）：`render.js` 投影片 → DOM/SVG（編輯畫面、縮圖、列印共用）、`app.js` 互動、`panels.js` 側欄與對話框、`print.html` PDF 路由 |

只掛載目前這一頁；縮圖依投影片物件快取。所有編輯都送到伺服器變成一筆交易（驗證標籤與色票規則 → 套用 → 自動存 `deck.json`），復原／重做在 Rust 端。

## 編輯器功能（v1）

- 投影片排序（拖曳）、新增／複製／刪除／隱藏（備用頁）、講者備註、版面配置切換。
- 畫布：16:9、縮放、格線、吸附（物件邊緣／中心、投影片邊緣／中心；按住 Alt 暫停）、單選／多選（Shift、框選；框選可從投影片外的灰色區開始，⌘ 拖曳在物件上也框選）、移動、縮放（旋轉後也正確）、旋轉（Shift 15°）、對齊／均分、圖層順序、群組／取消群組、複製／貼上／再製、方向鍵微調（連按合併成一步復原）、移動時黏著的連接線即時跟隨、⌘Z／⇧⌘Z；視窗 ≤1024px 時投影片清單與側欄收成抽屜。
- 文字：雙擊進入 contenteditable（只有編輯時才接受輸入法）；**只能選標籤**（不能自由設字型字級，標籤有範圍時可在範圍內調字級）；強調標籤（key／note／concept-n／strong，⌘B＝strong）；項目符號、編號、兩層階層（Tab）、對齊含左右對齊、行距、段前、垂直對齊。
- 插入：矩形、圓角矩形、橢圓、三角形、梯形、多邊形、直線、箭頭、連接線（直線／肘形／曲線，可黏在圖形上的任何位置，圖形移動時自動跟著走）、風格元件（編號圓圈、模型梯形、標籤卡、重點框、語意遮罩、各種箭頭樣式）、圖片（裁切把手、透明度、外框、白色遮罩）、表格（編輯儲存格、插入／刪除列欄、底色）、方程式（LaTeX → KaTeX 預覽 → pandoc 轉原生 OMML）。
- 漸進揭露：選步驟（每步一組物件，步驟可以命名）→ 產生 N 頁，其他步驟依風格包變淡（圖片透明、文字灰、線條淡、方程式灰）；或議程模式（每個第一層項目一頁、當前項目加粗）；設定面板停靠在側欄，設定時仍可點選投影片上的物件。
- 動畫：5 種進場（出現、淡入、飛入、擦去、縮放），順序、觸發、時間。
- 檔案留在原處：從 Finder 開啟、或按簡報名稱旁選單的「開啟…」（⌘O）選的 .pptx，編輯後約一秒自動寫回同一個檔案（無損匯出：沒改的投影片逐位元組不變）。名稱旁的小圓點表示 儲存中／已儲存。第一次覆蓋前，原檔會複製一份到同資料夾的隱藏檔 `.<檔名>.original.pptx`（不會被刪）。寫入先寫暫存檔再改名，失敗時原檔不動。寫回時保留 Finder 標籤與擴充屬性。檔案若在別處被改過：簡報沒有未存的修改時自動重新載入，有修改時不會直接覆蓋，而是詢問：重新載入／保留我的版本，覆蓋／另存新檔…。檔案不見了也是詢問。「另存新檔…」（⇧⌘S）把簡報綁到新的 .pptx（瀏覽器模式改為下載）。版型、欄位（含空欄位）、預設版型等 PowerPoint 沒有的編輯資訊存在檔案裡的自訂 XML 部分，所以 `decks/` 快取被清掉後再開同一個檔案也會還原。
- 匯出：PPTX（`exports/`，不覆蓋）、PDF（headless Chrome 列印 `print.html`）。匯出卡片可以開啟檔案或在 Finder 中顯示。Chrome 每次最多等 30 秒（截圖）／3 分鐘（PDF），卡住就整組程序結束並回報，不會讓匯出一直等。
- 公式備用圖片：新增或改過文字的方程式框，匯出 PPTX 時用 headless Chrome 把該框單獨畫成 PNG（`object.html`，透明背景、兩倍解析度），寫成 `mc:Fallback` 的圖片，Keynote、Google 簡報、LibreOffice 這些不認得 Office Math 的軟體就看得到。沒改過的 PowerPoint 公式保留原本的備用內容（逐位元組不變）。找不到 Chrome 或截圖失敗時照樣匯出，並在提示裡說明哪些公式沒有備用圖片。
- 字型代替（`lore-fonts`）：簡報用到、這台電腦沒有的字型，畫面與 PDF 依序改用作者規則（`private/shared/fonts.toml` 的 `[fallback]`）、字寬相同的開源字（Calibri → Carlito）、同類字型（不認得的無襯線字先試較窄的 Carlito、PT Sans）。上方列出現「字型代替 N」時，點開看每個字型變成什麼；紅色表示這台電腦連代替字都沒有。字型檔放在 `private/shared/fonts/` 就能直接用，不必安裝；公司字型或授權字型的名稱只寫在 private。
- 方程式與文字同樣大小（PowerPoint 的原生公式不放大），避免一行混著文字與公式時溢出換行。
- 論文：右側「論文」面板從 L-Reader 讀過的論文取材（唯讀，不需要 L-Reader 開著）：整頁截圖成圖片、可以之後再裁切；公式與符號以 OMML 寫進這份簡報自己的 `notation.json`；螢光筆與筆記變成文字框；底部有 `Ref:` 行。L-Reader 的資料夾由 `LOREREADER_WORKSPACE` 或 L-Reader 的設定決定（`reader.rs`）。
- 潤飾：在文字框裡選取一段（同一個段落），按工具列的潤飾圖示或右鍵「潤飾」，說（按住麥克風）或打要怎麼改；改寫以差異顯示，**套用**換掉選取的文字（一步復原），**再改**接著說，**👍** 存進語調庫（`private/shared/polish/liked.jsonl`，和 L-Paper 共用）。方程式與換行鎖住不讓模型動，回來少了就不給套用。每次改寫記在 `decks/<名稱>/polish-log.jsonl`；你自己簡報的語氣（`voice/examples.json`）一起帶給模型。任務 `polish`（預設 Claude）。沒有語音時只用打字。和「排版用字」（`polish.json`）是兩件事。
- 外觀：設定裡的「外觀」選配色，所有 App 共用（存在 `private/shared/ui.toml`）。投影片、縮圖、列印與物件頁不套用配色。

## 會動的方程式

工具列「會動的方程式」：共用編輯器 → 投影片上一張會動的 GIF（規格在 GIF 裡，選取時「編輯圖表」重新打開；`.pptx` 照樣播）。
論文報告會在方法／損失頁的主要損失式下面放一張（一份簡報一張；只在模板相符、論文說了調哪個參數、性質全過時），微調視窗「會動的方程式」可以關掉。
說明：`docs/plot.md` §10。

## 簡報

- 放映：⌘Enter 從這頁、⇧⌘Enter 從頭；簡報者檢視（延伸螢幕）：筆電是簡報者畫面，外接螢幕是觀眾畫面。→ 空白鍵 點一下＝下一步，← 上一步，數字＋Enter 跳頁，L 雷射，B 黑畫面，捏合／⌘± 放大，Esc 結束。
- 選頁（簡報者畫面的四格圖示或 G）：所有頁的縮圖＋頁碼，目前頁有主色框；方向鍵移動、Enter 或點一下跳過去、打頁碼＋Enter、Esc 關閉。觀眾畫面在選定前不變。隱藏頁變淡，也能選（選了就加進這次放映）。
- 權限：第一次打開會一次詢問麥克風、語音辨識、個人聲音；之後到 設定 → 一般 → 權限。被拒絕時（潤飾的麥克風）提示帶「開啟系統設定」，不會再問。

## 已知限制

見 `CLAUDE.md` 的「Gaps」。

## 開發說明

本專案與 Claude（Anthropic）協作開發，程式碼在 claude.ai 與 Claude Code 中共同撰寫。
