# L-Paper 的 Word 模式：直接開、直接寫 .docx（規劃，2026-12-01）

狀態（2026-12-01）：第 0 到 5 段都做了，進度與「寫了 / 驗證過」見 §9。執行方式照「主模型規劃檢查、小代理平行實作」：第 0 段過關後才凍結介面，代理分兩批派出，共 20 個（第一批 14 個同時、第二批 6 個同時，理由見第 2 段）。

## 1. 作者要的

- L-Paper 不只寫論文：計畫書、空白文件也要能寫。現在 .docx 一定先轉成 LaTeX，版面會跑掉。
- 首頁可以新增 Word 類的檔案；能讀進現有的 .docx（也包括舊的 .doc），存回去不跑版。
- 上方有一個左右切換鈕（LaTeX｜Word）。切換＝建立另一種格式的新檔。
- 用起來像 ONLYOFFICE，但維持 Lore 的樣子（共用外殼、共用主題；文件頁面本身用文件的顏色）。

## 2. 現況（2026-12-01 查過）

| 已經有的 | 在哪裡 | 這次怎麼用 |
|---|---|---|
| 開啟 Word：pandoc 把 .docx 轉成 LaTeX 資料夾，原檔不動 | `L-Paper/crates/server/src/word/`、`opened.rs` 的 `inspect` / `open_word` | 變成「從 Word 建 LaTeX 雙胞胎」那一步，程式不重寫 |
| Word 匯出：LaTeX → .docx（沿用 `reference.docx` 的頁面設定） | `export.rs` `build_docx` | 變成「從 LaTeX 建 Word 雙胞胎」那一步 |
| 同一份 .docx 再開一次，會找回上次轉好的論文；原檔改過才問 | `opened.rs` `earlier_conversion` | 雙胞胎的「舊了沒」直接用它（`word::source_changed`） |
| 開在工作區外的論文清單 `opened.toml` | `opened.rs` `Registry` | **不放 .docx**：讀它的地方（`lib.rs:354` 論文清單、`external_dir`、`home::cards_with`、`remove.rs` 的移除、`book/`）全部假設它是資料夾。Word 檔另開一份 `documents.toml` |
| 反白 → L-Echo（問、改寫、翻譯），一步復原 | `commons/ui/selection.js` `LoreSelection.watch({gather, apply})`、`lore_shell::selection` | Word 模式接同一個介面，不另做一條 |
| 頂端左側的 寫作｜審閱 切換 | `ui/review.js` `renderSwitch`、`#modeSwitch` | LaTeX｜Word 放在它旁邊 |
| Finder 用 L-Paper 開 .docx | `apps/desktop/tauri.conf.json` `fileAssociations`、`main.rs` `open_file` → `?open=` | 不改桌面程式，只改頁面和 `inspect` 的回答 |
| 逐部件比對 XML | `commons/crates/lore-ooxml` `xml::canonical_diff`、`package::Package` | 存回去有沒有變動，用它檢查 |
| 無頭 Chrome 列印成 PDF（避開會卡死的參數） | `L-Slide/crates/core/src/lib.rs` `run_chrome`（約 640 行起的註解） | Word 檔匯出 PDF 照同樣的規則寫 |
| 合成的 Word 論文（標題、表格、修訂、註解） | `crates/server/src/word/synth.rs` | 測試資料的起點 |
| 頁面的單元測試（node、vm、假的 document） | `commons/ui/tests/selection.test.js` | `ui/docx/tests/` 照這個寫法 |

這台電腦沒有 Word，也沒有 LibreOffice；有 pandoc、node、npm、Chrome、`textutil`、`qlmanage`（Quick Look）。

## 3. 編輯器的候選（查過授權與內容）

| | 授權 | 不用打包工具就能載入 | 備註 |
|---|---|---|---|
| **SuperDoc 2.x**（2.36.0） | 外殼 AGPL；真正讀寫 docx 的 `@superdoc/docx-engine`（124 MB）是**專有授權** | CDN 版可以，但執行時會去 jsdelivr 下載引擎 | **不用**。條款禁止轉發、禁止「驗證或基準測試」引擎、禁止用 AI 分析它；預設開著回報（`ingest.superdoc.dev`）。開源的 Lore 不能放一個關起來的核心 |
| **SuperDoc 1.47.2**（1.x 最後一版，2026-10-08） | 全部 AGPL-3.0；相依清單（`npm view superdoc@1.47.2 dependencies`）和 `dist/` 裡都沒有 `docx-engine` | `dist/superdoc.min.js` 單檔 | 有追蹤修訂、註解。1.x 已不再更新。`dist/superdoc.min.js` 裡有回報網址，要關掉並用 CSP 擋住 |
| **@docx-editor.dev/core** 2.41.1 | Apache-2.0；追蹤修訂與註解在付費的 `pro` | 要自己用 esbuild 打包成一個檔 | 還在更新，有自己的排版（harfbuzz）。沒顯示修訂時，存檔會不會保留，要實測 |
| ONLYOFFICE 本機版 | AGPL＋商標條款 | 一兩百 MB | 備案：兩個候選都過不了第 0 段時才考慮，另寫一份規劃 |

不論選哪個，**都只有一個套件（J1）碰真正的編輯器**。其他套件都寫在凍結的 `DocxEngine` 介面上，用假的編輯器測。換編輯器時只重做 J1。

## 4. 已決定（作者可否決）

1. **打開 .docx 就是 Word 模式**（直接編輯原檔），不再先轉成 LaTeX。要 LaTeX 時按切換鈕。舊的「開啟 Word」卡片改名為「開啟 Word 檔」。
2. **切換鈕**：第一次切換會在原檔旁邊建立另一種格式的檔案，原檔不動：
   - `計畫.docx` → `計畫 (LaTeX)/` 資料夾。
   - 論文資料夾 `foo/` → 旁邊的 `foo.docx`。

   之後再切換，就直接跳到那份檔案。兩份不會同步；原檔改過的話，會問要不要重建（舊的那份留著）。
3. **以前轉好的論文直接當雙胞胎**：`opened.toml` 裡 `kind = "word"`、`source` 指向那份 .docx 的條目就是它的 LaTeX 雙胞胎，不重轉。
4. **.doc**：用 macOS 內建的 `textutil` 轉成旁邊的一份新 .docx，再用 Word 模式打開；.doc 本身不動。會提醒「標題樣式、圖片可能遺失」（已實測：標題會變成直接設定的粗體大字，沒有樣式）。
5. **存回原檔的保護**（不論自動存或 ⌘S，見 §8 第 1 題）：
   - 打開時先做一次「不改任何東西就匯出」，和原檔逐部件比對。有會變動的部分（例如頁首、文字方塊），就在狀態列說明，並且第一次存檔改成「另存一份」，除非作者說存回。
   - 每次存回之前，把上一版留在 App 的快取（最近 5 版），不另外做畫面。
   - 檔案在 L-Paper 外被改過（時間與雜湊不同），就不覆蓋，改成詢問。
6. **編輯器放在同源的 iframe（`ui/docx/editor.html`）**，套用嚴格的 CSP：除了 127.0.0.1 什麼都連不出去，編輯器的回報功能也關掉。測試會確認沒有任何對外連線。編輯器的 CSS 不會汙染 Lore 的頁面。
7. **工具列、選單、狀態列是 Lore 的**，放在外框，透過 `DocxEngine.format()` / `state()` 操作編輯器；不用編輯器自帶的工具列。
8. **Word 模式能用的**：反白給 L-Echo（問、改寫、翻譯、潤飾）、大綱、字數、存檔、匯出 PDF（無頭 Chrome 列印，PDF 放在 .docx 旁邊）、找與取代、追蹤修訂與註解（看編輯器有沒有這個功能）。
   **只留在 LaTeX 的**：討論草稿、寫書、對照表巨集、待補記號、`\ref`。在 Word 模式這些按鈕隱藏。
9. **lore-notation**：Word 模式寫的是 docx，不寫 LaTeX，不在範圍內。Word → LaTeX 走現有的轉換，結果已經過 `word::reference_findings`（對照表的參照檢查），雙胞胎建好時把檢查結果一起回傳並顯示。LaTeX → Word 走現有的匯出。
10. **新文件的範本**：程式內建「空白 A4」「空白 Letter」；作者自己的範本放在 `private/PaperComposer/word-templates/*.docx`，丟進去就會出現。公開的 repo 不放任何範本內容，也不寫字型名稱。
11. **編輯器檔案不進 repo**：`scripts/fetch-docx-engine.sh` 依固定版本與 sha256 下載或打包到 `L-Paper/ui/vendor/docx-engine/`（gitignore），桌面 App 打包時帶上，另附授權聲明。LoreForge 本身仍是 MIT。

## 5. 執行順序（線性）

### 第 0 段：實測，過關才往下（主模型，約 3–4 小時）

1. 把兩個候選放進 scratchpad：SuperDoc 1.47.2 的 `superdoc.min.js`；`@docx-editor.dev/core` 2.41.1 用 esbuild 打包成單檔。
2. **自己寫 C4（逐部件比對＋合成測試檔），實測要用到它，所以不交給代理**：`crates/core/src/docx/compare.rs` 和兩個範例程式 `docx_fixtures`（寫出測試檔）、`docx_compare <a> <b>`（印出比對報告）。忽略清單照實測時編輯器實際會改寫、但不影響內容的部分來定（例如 rsid、段落 id），不能先寫死，否則每份檔案第一次存檔都會被擋。測試照 §7 C4 那一節，第 1 段時一起提交。
3. 準備測試檔：
   - 12 份合成檔，各測一件事：標題樣式、多層編號清單、表格（合併儲存格）、圖片、頁首頁尾、註腳、分節（直式與橫式）、OMML 公式、文字方塊、中文段落、追蹤修訂、註解。
   - 作者指定的 3 份真檔，用暫存副本，只在本機。
4. 每個候選逐項判定。a 到 d 必須全過，**而且要在 Chrome 和桌面 App 的 WKWebView 兩邊都過**（WKWebView 用 L-Paper 開發版的視窗載入測試頁，截圖確認）：
   - a. **離線**：CSP 只允許 127.0.0.1，Chrome 的網路紀錄裡沒有任何對外連線；可以關掉回報。
   - b. **不改就存**：開檔後直接匯出，和原檔逐部件比對。內文、頁首頁尾、註腳、編號、分節、圖片都要相同；變了的部件逐一列出。
   - c. **只改一個字**：只有那一段的 XML 不同。
   - d. **反白與取代**：讀得到反白的文字和它所在的段落；取代後一次 ⌘Z 就能還原。
   - e. 中文輸入法組字不會被打斷（Chrome 和桌面 App 的 WKWebView 都要試）。
   - f. 追蹤修訂與註解在改字、存檔後仍然保留（就算畫面沒顯示）。
   - g. 分頁和 Quick Look 的預覽（`qlmanage -p -o`）頁數相同；畫面由我看過，再截圖給作者。
   - h. 30 頁的檔案 3 秒內開好；記下打包後的大小。
5. 決定：a 到 d 都過、g 最好的那個就用。兩個都過不了 b 或 c 時，停下來向作者報告，選項是 ONLYOFFICE 本機版，或 Lore 自己寫「只改文字、其餘原樣保留」的編輯器，另寫規劃。
6. 寫 `scripts/fetch-docx-engine.sh`、gitignore、授權聲明。在本文件記下兩件事，作為 J1 的依據：
   - 用了編輯器的哪些函式；
   - 實測可用的 CSP 字串（編輯器需不需要 worker、wasm、blob）。

**第 0 段的結果（2026-12-01）**

- 選定 **SuperDoc 1.47.2**（`@docx-editor.dev/core` 沒有實測：SuperDoc 的必要項目都過了，而且它的追蹤修訂與註解是免費的）。
- a 離線：通過。15 份檔案載入、匯出的過程中沒有任何對外連線，CSP 沒有違規；回報功能用 `telemetry: {enabled: false}` 關掉。
- b 不改就存：**直接用編輯器的匯出不行**。它會整份重寫：補上預設樣式、把字元樣式換成直接設定的顏色、改掉引用資料的路徑；真檔 1 的 392 段只剩 380 段。
  - 對策：**存檔只換改過的段落**（`pc-core` `docx::patch`，主模型寫）。開檔後先匯出一份基準；存檔時比較「基準」和「現在」（同一個編輯器寫的，沒改的段落兩邊完全一樣），找出改過、新增、刪除的段落，用 Word 的段落 id（編輯器會保留，順序也不變）對回原檔，只替換那幾段；原檔其他部件逐位元組保留。
  - 做不到的情況會拒絕並說明原因，交給頁面問作者：表格的列或欄變了、新的圖片、連結、清單或註解、改了頁首。
- c 只改一個字：三份真檔和合成檔都只有那一段不同（`docx_patch` 再 `docx_compare`）；改了又復原，存回去就是原檔本身。
- d 反白、取代、復原：可以（`setTextSelection`、`insertContent`、`undo`，有 276 個指令）。
- e 中文輸入法、WKWebView：還沒試，第 5 段在真的 App 裡試。
- g 顯示：真的分頁、表格、頁首、中文字型都有。Quick Look 自己畫的表格欄寬也不準，所以不拿它當標準答案。
- h 速度：一般檔案約 0.4 秒開好；`superdoc.min.js` 5.9 MB。

### 第 1 段：凍結介面並提交（主模型，約 1–2 小時）

1. `pc-core`（`L-Paper/crates/core`）加相依套件：`zip`、`sha2`、`lore-ooxml`（path）。新增 `src/docx/mod.rs` 和 C1–C3、C5–C7 六個子模組的空殼：型別與函式簽名照 §6，函式本體回傳「尚未實作」。C4 已經在第 0 段寫好。
2. **雙胞胎只有一個查法，我自己寫好（不是空殼）**：`pc-server` 的 `src/docs/twin.rs`。
   - `twin_of_docx(path)`：先查 `documents.toml` 的 `twin`，再查 `opened.toml` 裡 `source` 是這份 .docx 的條目（以前轉好的論文）。
   - `twin_of_paper(id)`：先查 `documents.toml` 裡 `twin` 指向這篇論文的條目，再查這篇論文在 `opened.toml` 的 `source`。
   - 兩個方向都回 `Twin {kind, id, path, stale}`，S2、S3 都只呼叫這兩個。
   - 測試 `docs::twin::tests::both_directions`：S3 建的 Word 檔切回去要找到原本的論文；以前轉好的論文要找到它的 .docx。

   因為這個查法要讀 C5 的清單，C5 的讀寫我也在這一步一起寫好。C5 不派代理，代理總數仍是 20，因為 J7 拆成兩個（找與取代、修訂與註解），見 §7。
3. `pc-server` 新增 `src/docs/mod.rs`，以及六個子模組的空殼，每個都有 `routes()`，每條路由先回 501。`lib.rs` 裡 merge 好。
3. `ui/docx/contract.js`：`DocxEngine` 的 JSDoc 型別。`ui/docx/fake-engine.js`：記憶體裡的段落、反白、復原堆疊，可以注入失敗。`ui/docx/tests/harness.js`：用 vm 載入頁面程式，寫法和 `commons/ui/tests` 一樣。
4. `.gitignore` 加 `/L-Paper/ui/vendor/docx-engine/`、`/L-Paper/target-wt/`。
5. 在乾淨的 worktree 用 `CARGO_TARGET_DIR=target-wt` 實際量一次 `pc-server` 從零編譯的時間，把數字寫回本段。第二批的 6 個代理共用這個資料夾，會排隊等 cargo 的鎖，這個數字決定第二批要多久。
6. 能編譯、空殼的測試會失敗是預期的。提交：「Word mode: the frozen seams」（含 C4、C5、`docs/twin.rs`）。

### 第 2 段：派代理，兩批，共 20 個（Sonnet，各自一個 git worktree）

為什麼不是 20 個一起出發：伺服器那 6 個套件（S1–S6）的測試要用到 C1、C2、C3、C6、C7 真的程式，空殼過不了。如果硬要一起出發，代理不是測試失敗，就是去寫別人的檔案。所以分兩批：

- **第一批 14 個，同時出發**：C1、C2、C3、C6、C7、J1、J2、J3、J4、J5、J6、J7a、J7b，再加 S6 的頁面部分（`print.html`、`print.js`，不碰 Rust）。
  - 頁面的套件都用假的編輯器測。
  - J1 用 C4 的範例程式比對，不用 S1 的路由。
- 第一批的 C 套件一收齊，我就跑測試並提交。
- **第二批 6 個，同時出發**：S1、S2、S3、S4、S5，以及 S6 的 Rust 部分（`pdf.rs`）。這時 worktree 裡已經有真的 C 程式。
- 共同做法：
  - 簡報就是 §7 該套件那一節，再加上 §7 開頭的共同規則。
  - 每個代理每 3 分鐘回報一次（做到第幾步／共幾步、哪個測試過了）。
  - 我同時做第 3 段，每個套件交回時立刻收。

### 第 3 段：畫面（主模型自己做，和第 2 段同時）

1. 用假的編輯器和假資料，每處做 2 到 3 種樣式的截圖給作者挑：
   - 首頁的「新增 Word 文件」卡片與表單（名稱、資料夾、範本）。
   - 頂端的 LaTeX｜Word 切換鈕（放在 寫作｜審閱 旁邊）。
   - Word 模式的編輯畫面與 Lore 工具列：字型、字級、粗斜底線、標題樣式、清單、對齊、表格、圖片、復原。
   - Word 模式下的 文件 ▾、匯出 ▾、狀態列（存檔狀態、字數、「存回會變動」的提示）。
2. 作者選定後再接上。只有主模型改的檔案：
   - `index.html`、`app.js`、`frame.js`、`home.js`、CSS；
   - `open.js`（打開 .docx 改走 Word 模式、.doc 的確認）；
   - `export.js`（Word 模式的匯出選單）；
   - `review.js`（寫作｜審閱 旁邊放 LaTeX｜Word，Word 模式下交給 J7b）。

### 第 4 段：收件與審查（主模型）

1. 每收到一個套件：在主工作目錄跑它自己的測試，看差異，單獨提交（一個套件一個提交，用它自己的訊息）。
2. 20 個都收完後，派一個審查代理（Opus），只給它程式碼和本文件，請它檢查：
   - 每個套件有沒有照凍結的型別與 API 走；
   - 介面接點：registry、雙胞胎兩個方向（S3 建的 Word 檔切回去，要回到原本的論文；以前轉好的論文要找到它的 .docx）、stamp 字串格式、頁面呼叫的路由和伺服器是否一致；
   - 有沒有寫到不屬於自己的檔案。

   它列出問題，由我修並接線。

### 第 5 段：整體測試與實際走一遍（主模型）

1. 跑 `cd L-Paper && cargo test`（整個 L-Paper workspace）和 `for f in ui/docx/tests/*.test.js; do node $f; done`。commons 沒有改 API，所以不跑其他 App。
2. 在真的 App 裡，用作者檔案的暫存副本實際操作一遍：
   - 從 Finder 開 .docx 和 .doc；新增一份空白文件；打中文；
   - 反白一段交給 L-Echo 改寫，再 ⌘Z；
   - ⌘S、關掉再開、確認原檔有沒有變動的比對結果；
   - 切到 LaTeX 再切回來；匯出 PDF；有沒存的變更時關閉視窗。

   用截圖確認，並說清楚哪些操作我沒辦法實際做（例如真的拖曳）。
3. 安裝。回報時分開說「寫了」和「驗證過」。
4. 清掉代理的 worktree、`target-wt/`、合併過的分支。

預估：第 0 到 1 段約半天；第 2 段代理約 1–2 小時（同時做第 3 段）；第 4 到 5 段約半天。

## 6. 凍結的介面（第 1 段寫成能編譯的空殼）

### pc-core `docx`（純邏輯，不用伺服器）

```rust
// docx/file.rs  (C1)
pub struct Stamp { pub len: u64, pub modified_ms: u64, pub sha256: String }
impl Stamp { pub fn token(&self) -> String /* "<len>-<modified_ms>-<sha256 前 16 字>" */; }
pub enum WriteError { Changed(Stamp), NotDocx, Io(String) }
pub fn stamp(path: &Path) -> std::io::Result<Stamp>;
pub fn is_docx(bytes: &[u8]) -> bool;                       // zip 且有 word/document.xml
pub fn write(path: &Path, bytes: &[u8], expect: Option<&str>, versions: &Path) -> Result<Stamp, WriteError>;

// docx/text.rs  (C2)
pub struct Para { pub style: Option<String>, pub heading: Option<u8>, pub text: String }
pub struct Heading { pub level: u8, pub text: String, pub index: usize }
pub fn paragraphs(bytes: &[u8]) -> Result<Vec<Para>, String>;
pub fn outline(paras: &[Para]) -> Vec<Heading>;
pub fn title(paras: &[Para]) -> Option<String>;
pub fn word_count(paras: &[Para]) -> usize;               // 中日韓字一字一個、拉丁字一詞一個
pub struct Marks { pub revisions: usize, pub comments: usize }
pub fn marks(bytes: &[u8]) -> Result<Marks, String>;       // w:ins + w:del 的數目、comments.xml 的註解數

// docx/blank.rs  (C3)
pub enum Page { A4, Letter }
pub struct Template { pub id: String, pub label: String, pub path: Option<PathBuf>, pub page: Option<Page> }
pub fn blank(page: Page) -> Vec<u8>;
pub fn from_template(bytes: &[u8], title: &str, now_iso: &str) -> Result<Vec<u8>, String>;
pub fn templates(dir: Option<&Path>) -> Vec<Template>;      // 內建在前，dir 內的 *.docx 依名稱排序

// docx/compare.rs  (C4)
pub enum Change { Added, Removed, Changed }
pub struct PartDiff { pub part: String, pub label: String, pub change: Change, pub first: String }
pub struct Report { pub same: bool, pub parts: Vec<PartDiff> }
pub fn compare(a: &[u8], b: &[u8]) -> Result<Report, String>;
pub fn label(part: &str) -> &'static str;                  // "word/header1.xml" → "頁首"
pub mod fixtures { pub fn all() -> Vec<(&'static str, Vec<u8>)>; }

// docx/registry.rs  (C5)
pub struct DocEntry { pub id: String, pub path: PathBuf, pub opened: u64, pub twin: Option<String>, pub origin: Option<PathBuf> }
pub struct Docs { pub docs: Vec<DocEntry> }                // documents.toml 的 [[doc]]
impl Docs {
    pub fn load(file: &Path) -> Docs;  pub fn save(&self, file: &Path) -> std::io::Result<()>;
    pub fn add(&mut self, path: &Path, now: u64) -> String; // 同一路徑 → 同一個 id
    pub fn get(&self, id: &str) -> Option<&DocEntry>;  pub fn by_path(&self, path: &Path) -> Option<&DocEntry>;
    pub fn forget(&mut self, id: &str) -> bool;  pub fn set_twin(&mut self, id: &str, twin: Option<String>, now: u64);
    pub fn twin_of_paper(&self, paper: &str) -> Option<&DocEntry>;
}
// DocEntry 另有 twin_made: Option<u64>（雙胞胎建立的時間，判斷「舊了」用）

// docx/patch.rs（主模型寫好，已測）
pub struct Patched { pub bytes: Vec<u8>, pub changed: usize, pub added: usize, pub removed: usize, pub styles_added: Vec<String> }
pub fn patch(original: &[u8], baseline: &[u8], edited: &[u8]) -> Result<Patched, Vec<String>>;   // Err = 做不到的原因

// pc-server src/docs/mod.rs（主模型寫好）：documents_file() docs() update_docs(f) register(path) path_of(id)
//   cache_dir(id) baseline_file(id) save_baseline(id, bytes) baseline(id) paper_folder(s, id) fail(code, msg) now_ms()
// pc-server src/docs/twin.rs（主模型寫好，已測兩個方向）：twin_of_docx(path, paper_dir) / twin_of_paper(id, dir) → Option<Twin {kind, id, path, stale}>

// docx/doc.rs  (C6)
pub trait Runner { fn textutil(&self, from: &Path, to: &Path) -> Result<(), String>; }
pub fn dest_for(doc: &Path) -> PathBuf;                     // 旁邊、不撞名
pub fn convert(doc: &Path, runner: &dyn Runner) -> Result<PathBuf, String>;

// docx/thumb.rs  (C7)
pub trait QuickLook { fn thumbnail(&self, file: &Path, size: u32, out_dir: &Path) -> Result<PathBuf, String>; }
pub fn cached(file: &Path, stamp: &str, cache: &Path, ql: &dyn QuickLook) -> Result<PathBuf, String>;
```

### pc-server 路由（`src/docs/`，每個檔案自己的 `routes()`）

| 方法 | 路徑 | 套件 | |
|---|---|---|---|
| GET | `/api/docs` | S1 | `[{id, name, path, exists, opened, twin}]` |
| GET | `/api/docs/{id}` | S1 | `{id, name, path, stamp, marks: {revisions, comments}, twin: {kind, id, stale} \| null}` |
| GET | `/api/docs/{id}/file` | S1 | 檔案本身，標頭 `X-Stamp` |
| POST | `/api/docs/{id}/baseline` | S1 | 內容是編輯器開檔後的第一次匯出 → 存成基準（`docs::save_baseline`） |
| PUT | `/api/docs/{id}/file` | S1 | 標頭 `If-Match: <stamp>`，內容是編輯器現在的匯出。伺服器用 `docx::patch(原檔, 基準, 新版)` 寫回 → `{stamp, changed, added, removed}`，並把基準換成這次的新版。409 `{error, stamp}`：外面改過。412 `{needsChoice: true, reasons}`：只換段落的存法做不到，什麼都沒寫。`?whole=1`：作者同意後，直接用編輯器的匯出覆蓋（先留一版）。422：不是 docx |
| POST | `/api/docs/{id}/copy` | S1 | 內容是編輯器的匯出 → 寫到旁邊的 `<名稱> (L-Paper).docx`（不覆蓋），登記 → `{id, path}`（412 時的「另存一份」） |
| POST | `/api/docs/new` | S1 | `{dir, name, template, page?}` → `{id, path}`；409 已存在 |
| GET | `/api/docs/templates` | S1 | `[{id, label}]` |
| POST | `/api/docs/{id}/forget` | S1 | 只從清單拿掉 |
| POST | `/api/docs/open` | S5 | `{path}` → `{kind: "docx", id}` \| `{kind: "doc", path, dest}` |
| POST | `/api/docs/convert-doc` | S5 | `{path}` → `{kind: "docx", id}` |
| POST | `/api/open/inspect` | S5 | `.docx` 改回 `{kind: "docx", id}`；`.doc` 回 `{kind: "doc", path, dest}`；其他照舊 |
| GET / POST | `/api/docs/{id}/twin` | S2 | `{exists, id, stale}` / 建立 → `{id, notation: [...]}` |
| GET / POST | `/api/papers/{name}/twin` | S3 | `{exists, id, stale}` / 建立 → `{id}` |
| GET | `/api/home/docs/{id}/thumb` | S4 | PNG；`/api/home/papers` 多了 `kind: "docx"` 的卡片 |
| POST | `/api/docs/{id}/pdf` | S6 | `{overwrite}` → `{path}`；409 已存在 |

### 頁面：`DocxEngine`（`ui/docx/contract.js`）

```js
// window.PCDocxEngine.create() → engine；engine 住在 editor.html 這個 iframe 裡，外框直接呼叫
engine.caps                       // {review, find, pages}：編輯器沒有的功能 = false
engine.load(bytes, {readOnly, user}) → Promise
engine.exportDocx() → Promise<Uint8Array>
engine.dirty() / engine.markSaved()
engine.on("change" | "selection" | "ready" | "error", fn) → off()
engine.undo() / redo() / canUndo() / canRedo()
engine.selection() → {text, before, after, paragraph, headings: [string]} | null
engine.replaceSelection(text) → boolean          // 一步復原
engine.outline() → [{id, level, text}];  engine.scrollTo(id);  engine.currentHeading() → id | null
engine.text() → string
engine.format(cmd, value) → boolean              // bold italic underline style list align font size table image
engine.state() → {bold, italic, underline, style, font, size, align, list}
engine.find(q, {matchCase}) → [{id, text, context}];  gotoHit(id);  replaceHit(id, text);  replaceAll(q, text) → n   // caps.find
engine.tracking() / setTracking(on) / changes() / comments() / accept(id) / reject(id) / addComment(text)          // caps.review
engine.zoom(f);  engine.destroy()
```

## 7. 套件的簡報（20 個派給代理；C4、C5 由主模型自己寫，簡報留著當測試清單）

| 批次 | 套件（各一個代理） |
|---|---|
| 第一批，14 個同時 | C1 C2 C3 C6 C7 · J1 J2 J3 J4 J5 J6 J7a J7b · S6a |
| 第二批，6 個同時（第一批的 C 提交之後） | S1 S2 S3 S4 S5 · S6b |

**每個代理都要遵守的共同規則**（貼在每份簡報最前面）：

- 你只能改「擁有的檔案」；其他檔案只能讀。
- 凍結的型別與簽名不能改。覺得非改不可，就停下來回報，不要自己決定。
- 測試只用合成資料和暫存資料夾，絕不讀寫 `private/`。範例使用者是 `ellrin`、`daidai`。
- 只跑自己那一步的測試（指令寫在每一步）。不跑整個 workspace，不做端對端測試。不要提交。
- 有 pc-server 的套件，跑測試時加 `CARGO_TARGET_DIR=<主工作目錄>/L-Paper/target-wt`。
- 每 3 分鐘回報一次（做到第幾步／共幾步、哪個測試過了）。最後列出：改了哪些檔案、每一步的測試結果、沒做完的、需要主模型決定的。
- 程式註解與錯誤訊息照現有檔案的風格：英文註解，給作者看的字是繁體中文。

標記：**[核心]** 第一版一定要有；**[第二波]** 編輯器缺功能時可以拿掉；**[換編輯器要重做]** 只有 J1。

### C1 檔案讀寫與防覆蓋 [核心]
擁有：`crates/core/src/docx/file.rs`
1. `stamp`：長度、修改時間（毫秒）、sha256。→ `docx::file::tests::stamp_changes_when_bytes_change`
2. `is_docx`：是 zip 且有 `word/document.xml`；空檔、純文字、pptx 都是 false。→ `is_docx_rejects_others`
3. `write`：同資料夾的暫存檔寫完再 rename；`expect` 和磁碟上的 token 不同 → `Changed`，原檔不動。→ `write_refuses_when_changed_outside`、`write_is_atomic_leaves_no_temp`
4. 寫之前把原檔複製到 `versions/<名稱>-<時間>.docx`，只留最近 5 份。→ `versions_keep_last_five`
5. 不是 docx 的內容 → `NotDocx`，什麼都不寫。→ `write_refuses_non_docx`

指令：`cd L-Paper && cargo test -p pc-core docx::file`

### C2 文字、大綱、字數 [核心]
擁有：`crates/core/src/docx/text.rs`
1. `paragraphs`：讀 `word/document.xml`，每段一筆，包括表格裡的段落。→ `paragraphs_include_table_cells`
2. 標題層級：樣式 id 或名稱 `Heading1`、`Heading 1`、`heading 1`、`Title`，或樣式裡的 `outlineLvl`（讀 `styles.xml`）。→ `heading_levels_from_styles_and_outline_level`
3. `outline`、`title`（第一個 Title，否則第一個一級標題）。→ `outline_and_title`
4. `word_count`：中日韓字一字算一個，拉丁字一詞算一個。先看 `crates/core/src/text.rs` 和 `ui/wordcount.js` 有沒有現成的規則，有就照它。→ `word_count_mixed_cjk_latin`
5. 刪除的修訂文字（`w:del`）不算進去，插入的（`w:ins`）要算。→ `tracked_deletions_not_counted`
6. `marks`：修訂數（`w:ins` 加 `w:del`）與註解數。→ `marks_count_revisions_and_comments`

指令：`cd L-Paper && cargo test -p pc-core docx::text`

### C3 空白文件與範本 [核心]
擁有：`crates/core/src/docx/blank.rs`
1. `blank(A4|Letter)`：最小但合法的 docx。內容包括 `[Content_Types].xml`、rels、document、styles（Normal、Title、Heading 1–3、Caption、List Paragraph）、`settings.xml`、core 與 app props；頁面尺寸與邊界正確；不寫任何字型名稱。→ `blank_has_required_parts_and_page_size`
2. pandoc 讀得進去（系統沒有 pandoc 就略過，寫法照 `word/` 現有測試的作法）。→ `blank_reads_with_pandoc`
3. `from_template`：只重設 core props（標題、作者清空、建立與修改時間、revision 1），其他部件逐字不變。→ `from_template_changes_only_core_props`
4. `templates`：內建的兩個在前；資料夾裡的 `*.docx` 依名稱排序；略過 `~$` 開頭的鎖檔和非 docx。→ `templates_list_builtins_then_folder`

指令：`cd L-Paper && cargo test -p pc-core docx::blank`

### C4 逐部件比對與合成測試檔 [主模型在第 0 段自己寫，不派代理]
擁有：`crates/core/src/docx/compare.rs`（含 `fixtures` 子模組）、`crates/core/examples/docx_fixtures.rs`、`crates/core/examples/docx_compare.rs`。下面是它的測試清單；第 2 項的忽略清單以第 0 段實測為準。
1. `fixtures::all()`：12 份合成檔，各測一件事（見 §5 第 0 段第 2 步）。手寫最小的 XML，沒有真實內容。→ `fixtures_are_valid_docx`
2. `compare`：XML 部件用 `lore_ooxml::xml::canonical_diff` 比，其他部件比 sha256；忽略 `w:rsid*` 屬性、`w14:paraId`、`w14:textId`、`docProps/app.xml`，以及 core props 的修改時間與 revision。→ `same_package_is_same`、`ignores_rsid_and_app_props`
3. 列出新增、刪除、改變的部件，並帶第一處差異。→ `reports_added_removed_changed`
4. `label`：document → 內文、header → 頁首、footer → 頁尾、footnotes → 註腳、numbering → 編號、styles → 樣式、media → 圖片、comments → 註解，其他 → 其他。→ `labels_for_parts`
5. 範例程式把 12 份測試檔寫到指定的資料夾（給 J1 和第 0 段用）。→ `cargo run -p pc-core --example docx_fixtures -- <暫存資料夾>` 跑完有 12 個檔

指令：`cd L-Paper && cargo test -p pc-core docx::compare`

### C5 Word 檔清單 `documents.toml` [主模型在第 1 段自己寫，和 `docs/twin.rs` 一起，不派代理]
擁有：`crates/core/src/docx/registry.rs`。下面是它的測試清單。
1. 讀寫 `[[doc]]`；檔案不存在或壞掉 → 空清單，不報錯。→ `load_missing_or_broken_is_empty`
2. `add`：id 取檔名（不含副檔名），撞名就加「 2」；同一路徑（含符號連結、大小寫）再加一次 → 同一個 id。→ `add_same_path_same_id`、`add_unique_ids`
3. `forget`、`get`、`by_path`。→ `forget_and_lookup`
4. `set_twin` / `twin_of_paper`。→ `twin_both_ways`
5. 存檔要原子寫入。→ `save_round_trip`

指令：`cd L-Paper && cargo test -p pc-core docx::registry`

### C6 .doc 轉 .docx [核心]
擁有：`crates/core/src/docx/doc.rs`
1. `dest_for`：放在旁邊，叫 `<名稱>.docx`；已經有同名檔就叫 `<名稱> (轉).docx`，再撞就加數字。→ `dest_never_overwrites`
2. `convert`：呼叫 `Runner`，確認產出的是 docx；.doc 本身不動（測試比對雜湊）。→ `convert_keeps_source`、`convert_fails_when_output_not_docx`
3. 真的 `textutil` 實作（`textutil -convert docx <from> -output <to>`），測試用假的 Runner。→ `real_runner_builds_args`

指令：`cd L-Paper && cargo test -p pc-core docx::doc`

### C7 縮圖 [核心]
擁有：`crates/core/src/docx/thumb.rs`
1. 真的 Quick Look 實作：`qlmanage -t -s <size> -o <dir> <file>`，產出 `<檔名>.png`。→ `real_quicklook_builds_args`
2. `cached`：快取的檔名用 stamp token，同一份就不重做。→ `cache_hit_skips_quicklook`
3. stamp 變了就重做，舊的刪掉。→ `stale_thumb_replaced`

指令：`cd L-Paper && cargo test -p pc-core docx::thumb`

### S1 Word 檔的 API [核心]
擁有：`crates/server/src/docs/api.rs`、`crates/server/tests/docs_api.rs`
依賴：C1、C3 的簽名；`docx::patch`、`docx::registry`、`docs/mod.rs` 的共用函式（已寫好）。版本放在 `docs::cache_dir(id)/versions`。
1. `GET /api/docs`、`GET /api/docs/{id}`。→ `list_and_meta`
2. `GET /api/docs/{id}/file` 帶 `X-Stamp`。→ `get_file_with_stamp`
3. `POST /api/docs/{id}/baseline`（`docs::save_baseline`）。`PUT /api/docs/{id}/file`：沒帶 `If-Match` → 428；token 不對 → 409；不是 docx → 422；沒有基準 → 409「請重新開啟」。正常時 `docx::patch(原檔, 基準, 新版)` → C1 `write` → 基準換成新版 → `{stamp, changed, added, removed}`。patch 拒絕 → 412 `{needsChoice, reasons}`，沒帶 `?whole=1` 就什麼都不寫。→ `put_requires_matching_stamp`、`put_refuses_non_docx`、`put_carries_only_changed_paragraphs`（用 C4 的測試檔自己做出「基準」與「新版」）、`put_refused_patch_is_412_until_whole`
4. `POST /api/docs/{id}/copy`：寫到旁邊不撞名的 `<名稱> (L-Paper).docx`，登記並回 id。→ `copy_writes_beside`
5. `POST /api/docs/new`、`GET /api/docs/templates`；資料夾不存在 → 400；已經有同名檔 → 409。→ `new_from_blank_and_template`、`new_refuses_existing`
6. `POST /api/docs/{id}/forget`：只拿掉清單，檔案還在。→ `forget_keeps_file`

指令：`cd L-Paper && CARGO_TARGET_DIR=… cargo test -p pc-server --test docs_api`

### S2 Word → LaTeX 雙胞胎 [核心]
擁有：`crates/server/src/docs/twin_in.rs`、`crates/server/tests/docs_twin_in.rs`
依賴：
- `docs::twin::twin_of_docx`（已凍結，唯一的查法，不可自己另查）；
- 現有的 `word::` 轉換（只呼叫，不改）；
- 新增論文條目走現有的 `opened::register`。

步驟：
1. 雙胞胎的狀態：只用 `twin_of_docx` 查；`stale` 用 `word::source_changed`。→ `status_finds_earlier_conversion`
2. 建立：轉到 `<名稱> (LaTeX)/`（撞名就加數字），登記後回 `{id, notation}`。→ `create_converts_beside`（沒有 pandoc 就略過）
3. 已經有又沒舊 → 直接回原本那份，不重轉。→ `create_twice_returns_same`
4. 舊了又要求重建 → 建在新資料夾，舊的留著。→ `stale_recreate_keeps_old`

指令：`cd L-Paper && CARGO_TARGET_DIR=… cargo test -p pc-server --test docs_twin_in`

### S3 LaTeX → Word 雙胞胎 [核心]
擁有：`crates/server/src/docs/twin_out.rs`、`crates/server/tests/docs_twin_out.rs`
依賴：
- `docs::twin::twin_of_paper`（已凍結，唯一的查法）；
- `export::build_docx`（只呼叫）；
- C5 的 `set_twin`。

步驟：
1. 狀態：只用 `twin_of_paper` 查；`stale` 是論文資料夾在建立之後改過（比最新的修改時間）。→ `status_none_then_some`
2. 建立：`build_docx`，複製到論文資料夾旁邊的 `<名稱>.docx`（不覆蓋，撞名就加數字），登記並設定雙胞胎。→ `create_writes_beside_folder`（沒有 pandoc 就略過）
3. 再按一次：沒舊 → 同一份；舊了 → 新檔，舊的留著。→ `create_twice_and_stale`

指令：`cd L-Paper && CARGO_TARGET_DIR=… cargo test -p pc-server --test docs_twin_out`

### S4 首頁卡片與縮圖 [核心]
擁有：`crates/server/src/docs/home.rs`；`crates/server/src/home.rs`（只加 Word 卡片的合併，論文卡片的邏輯不動）
1. `/api/home/papers` 加入 `kind: "docx"` 的卡片：標題用 C2，時間用檔案的修改時間，`path`、`thumb` 照論文卡片的欄位，和論文混在一起依時間排序。→ `home::tests::docx_cards_mixed_by_time`
2. 檔案不見了 → 不列出。→ `missing_docx_not_listed`
3. `/api/home/docs/{id}/thumb` 用 C7（測試換成假的 QuickLook）。→ `docs::home::tests::thumb_served_and_cached`

指令：`cd L-Paper && CARGO_TARGET_DIR=… cargo test -p pc-server home::`

### S5 打開檔案的路徑 [核心]
擁有：`crates/server/src/opened.rs`（只改 `.docx` 與 `.doc` 的分支和瀏覽器模式的上傳）、`crates/server/src/docs/open.rs`、`crates/server/tests/open_api.rs`
1. `inspect`：`.docx` → 登記到 C5，回 `{kind: "docx", id}`；以前轉過的論文不再自動打開（改由 S2 的雙胞胎處理）。→ `inspect_docx_opens_as_word`
2. `.doc` → `{kind: "doc", path, dest}`；`/api/docs/convert-doc` 用 C6 → `{kind: "docx", id}`。→ `doc_converts_beside`（假的 Runner）
3. `/api/docs/open {path}` 和 `inspect` 的結果一致。→ `open_route_matches_inspect`
4. `/api/open/word`（舊的轉換路由）保留，給 S2 呼叫，行為不變。原本這個檔案裡的測試照樣要過，只改那些期待「.docx 會被轉換」的測試。→ `cargo test --test open_api` 全部通過
5. 瀏覽器模式的 `word-upload`：存到工作區的 `documents/<名稱>.docx`，登記後回 `{kind: "docx", id}`。→ `upload_stores_in_workspace_documents`

指令：`cd L-Paper && CARGO_TARGET_DIR=… cargo test -p pc-server --test open_api`

### S6 匯出 PDF [第二波]（頁面在第一批，Rust 在第二批，各是一個代理）
擁有：
- S6a 頁面（第一批）：`ui/docx/print.html`、`ui/docx/print.js`、`ui/docx/tests/print.test.js`
- S6b Rust（第二批）：`crates/server/src/docs/pdf.rs`

步驟：
1. （S6a）`print.html`：用 `PCDocxEngine` 唯讀載入 `?id=` 的檔案，分頁完成後在 `<html>` 設 `data-ready`。CSP 和 editor.html 一樣。→ `node ui/docx/tests/print.test.js`（假的編輯器：ready 才設）
2. （S6b）`pdf.rs`：Chrome 的參數與「殺掉整組程序」的規則照 `L-Slide/crates/core/src/lib.rs` 的 `run_chrome`（不要用 `--user-data-dir`）；先用 `--dump-dom` 確認頁面已經 ready，再 `--print-to-pdf`。輸出到 .docx 旁邊的 `<名稱>.pdf`。→ `docs::pdf::tests::args_and_ready_check`（假的 runner）
3. 已經有 PDF 又沒帶 `overwrite` → 409。→ `refuses_existing_without_overwrite`

指令：`cd L-Paper && CARGO_TARGET_DIR=… cargo test -p pc-server docs::pdf`、`node ui/docx/tests/print.test.js`

### J1 編輯器轉接 [核心][換編輯器要重做]
擁有：`ui/docx/engine.js`、`ui/docx/editor.html`、`ui/docx/tests/engine.html`、`scripts/docx-engine-check.sh`
依賴：
- 第 0 段選定的編輯器（放在 `ui/vendor/docx-engine/`；worktree 裡沒有，第 1 步自己跑 `scripts/fetch-docx-engine.sh`）；
- 第 0 段寫在本文件的函式清單與 CSP 字串；
- `pc-core` 的範例程式 `docx_fixtures`、`docx_compare`、`docx_patch`（已提交）；
- 實測過的用法（scratch 的 `sd.html`，已抄進本節）：全域 `SuperDoc` 本身就是類別，`new SuperDoc({selector, documentMode: "editing", telemetry: {enabled: false}, user, documents: [{id, type: "docx", data: File}], onReady, onException})`；`sd.export({triggerDownload: false})` 回 Blob；`sd.activeEditor.commands`（`setTextSelection({from, to})`、`insertContent`、`undo`、`redo`、`toggleBold`、`setHeading`、`toggleBulletList`、`setTextAlign`、`setFontSize`、`insertTable`、`toggleTrackChanges`、`acceptTrackedChangeById` …）、`sd.activeEditor.state`（ProseMirror；段落的 `attrs.paraId`）、`sd.search(text)`、`sd.goToSearchResult(m)`、`sd.setDocumentMode("suggesting")`、`sd.setZoom(percent)`；
- 實測可用的 CSP：`default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; connect-src 'self'; img-src 'self' data: blob:; font-src 'self' data:; style-src 'self' 'unsafe-inline'; worker-src 'self' blob:`。

步驟：
1. `editor.html`：用上面的 CSP。載入編輯器與 `engine.js`，關掉回報功能。→ `engine.html` 檢查「沒有對外連線」（用 PerformanceObserver 收集所有資源網址，全部要在本機的 origin）
2. `load` / `exportDocx` / `dirty` / `markSaved` / `on`。→ 檢查程式先用 `docx_fixtures` 寫出測試檔；`engine.html` 逐份載入，匯出兩次（中間不改），再改一個字匯出一次，用 base64 寫進 DOM；`docx-engine-check.sh` 取出後跑 `docx_patch 原檔 第一次 第二次` 要回 `changed 0`，`docx_patch 原檔 第一次 改過` 要回 `changed 1`
3. `selection` / `replaceSelection`（一步復原）/ `undo` / `redo`。→ `engine.html`：反白、取代、復原，文字回到原樣
4. `outline` / `scrollTo` / `currentHeading` / `text`。→ `engine.html`：標題測試檔的大綱正確
5. `format` / `state`（粗體、標題樣式、清單、對齊、字級）。→ `engine.html`：套用後 `state()` 反映出來，匯出的 XML 有對應的屬性
6. `caps`，以及編輯器有的 `find` 與 review 方法；沒有的就是 `caps.x = false`，呼叫時丟出「不支援」。→ `engine.html`：caps 和實際能做的一致

指令：`sh scripts/docx-engine-check.sh`（起一個只提供 `ui/` 的伺服器，用無頭 Chrome `--dump-dom` 讀出結果，全部 PASS 才 0）

### J2 反白 → L-Echo [核心]
擁有：`ui/docx/selection.js`、`ui/docx/tests/selection.test.js`
依賴：`commons/ui/selection.js` 的 `LoreSelection.watch({gather, apply})`（只讀；用法照 `ui/write.js:531`）、假的編輯器。
1. `gather`：`{doc: id, source: 標題路徑用「 › 」接起來, text, prefix, suffix, context: 所在段落＋前後各一段, scope: "paragraph", keep: []}`。→ `gather_payload_shape`
2. 沒有反白、或反白跨越表格 → 不送。→ `no_selection_no_send`
3. `apply`：`replaceSelection`，一步復原；反白在等待時已經變了 → 拒絕並說原因。→ `apply_one_undo_step`、`apply_refuses_when_selection_moved`
4. 復原或重做時呼叫 `LoreSelection.quiet`（同 `write.js:466`）。→ `undo_is_quiet`

指令：`node ui/docx/tests/selection.test.js`

### J3 開檔、存檔、衝突 [核心]
擁有：`ui/docx/session.js`、`ui/docx/tests/session.test.js`
依賴：S1 的路由、假的編輯器、假的 fetch。
1. `open(id)`：拿檔案和 stamp，載入；接著匯出一次，送 `POST /baseline`。→ `open_posts_baseline`
2. `save()`：匯出 → `PUT`（`If-Match`）→ 成功就 `markSaved` 並記下新的 stamp。預設自動存（停 3 秒就存，作者 2026-12-01 沒回答前的決定），`autosave: false` 時只有 ⌘S 存。→ `save_puts_with_stamp`、`autosave_after_idle`
3. 412 `{needsChoice, reasons}` → 回 `{needsChoice: true, reasons}`，不重試；`choose("copy")` 呼叫 `/copy`，`choose("whole")` 用 `?whole=1` 再存一次；作者選過「整份覆蓋」之後，這份文件在這次開啟期間不再問。→ `needs_choice_copy_or_whole`
4. 409 → 回 `{conflict: true}`，不重試。→ `conflict_not_retried`
5. `beforeClose()`：有沒存的變更 → true。→ `before_close_reports_dirty`

指令：`node ui/docx/tests/session.test.js`

### J4 大綱與字數 [核心]
擁有：`ui/docx/outline.js`、`ui/docx/tests/outline.test.js`
1. `bind(engine, render)`：變更後 300 ms 重算大綱，交給 `render(items, current)`。→ `outline_debounced`
2. 點一項 → `scrollTo`；捲動時目前的標題跟著變。→ `click_scrolls_current_follows`
3. 字數：中日韓字一字一個、拉丁字一詞一個，規則和 C2 一樣（照 `ui/wordcount.js`）。→ `count_matches_rule`

指令：`node ui/docx/tests/outline.test.js`

### J5 切換鈕的邏輯 [核心]
擁有：`ui/docx/twin.js`、`ui/docx/tests/twin.test.js`
1. `status(current)`：current 是 `{kind: "docx" | "paper", id}`，呼叫 S2 或 S3 的 GET。→ `status_both_kinds`
2. `switchTo()`：沒有雙胞胎 → 建立（回傳進度狀態）→ 打開；有、沒舊 → 直接打開；舊了 → 回 `{ask: "stale"}`，作者選了才重建。→ `create_then_open`、`stale_asks`
3. 切換之前，先讓目前的文件存檔（呼叫傳進來的 `settle()`）。→ `settles_before_switch`
4. 建立失敗（例如沒有 pandoc）→ 回錯誤訊息，留在原處。→ `failure_stays`

指令：`node ui/docx/tests/twin.test.js`

### J6 新增文件與開 .doc 的流程 [核心]
擁有：`ui/docx/newdoc.js`、`ui/docx/tests/newdoc.test.js`
1. 拿範本清單；名稱檢查（不可空白、不可有 `/ : \`）。→ `name_rules`
2. 預設資料夾：上次用的那個（存在頁面的偏好，用 try/catch 包起來），沒有就問。→ `remembers_last_folder`
3. 送出 → `/api/docs/new` → 回 id；409 → 「已經有同名的檔案」。→ `create_and_conflict`
4. `.doc` 流程：`inspect` 回 `doc` → 回 `{ask: "convert", dest}`，作者確認後呼叫 `convert-doc`。→ `doc_flow_asks_then_converts`

指令：`node ui/docx/tests/newdoc.test.js`

### J7a 找與取代 [第二波]
擁有：`ui/docx/find.js`、`ui/docx/tests/find.test.js`
1. 輸入後 200 ms 搜尋；上一個、下一個。→ `find_next_prev`
2. 取代一個；全部取代算一步復原。→ `replace_one_and_all_one_undo`
3. `caps.find` 是 false 時整組不啟用。→ `disabled_without_caps`

指令：`node ui/docx/tests/find.test.js`

### J7b 修訂與註解 [第二波]
擁有：`ui/docx/review.js`、`ui/docx/tests/review.test.js`
1. 追蹤修訂的開關。→ `tracking_toggle`
2. 列出修訂與註解（作者、時間、文字）；接受或拒絕一項。→ `review_list_accept_reject`
3. `caps.review` 是 false 時，寫作｜審閱 只顯示「這份檔案有 N 個修訂、M 個註解（存檔時保留）」，N 與 M 來自 `GET /api/docs/{id}` 的 `marks`。→ `review_readonly_note_without_caps`

指令：`node ui/docx/tests/review.test.js`

## 8. 要作者決定的

1. **Word 檔怎麼存回原檔？**
   - (a) 跟 LaTeX 一樣，停手幾秒就自動存；
   - (b) 只有按 ⌘S 才存回原檔。

   兩種都會留最近 5 版，並且有 §4 第 5 項的保護。
2. **第 0 段要用哪 3 份真的檔案？** 建議各一份：自己寫的計畫書、別人改過（有追蹤修訂或註解）的檔案、表格很多的表單。我只用暫存副本，只在本機。


## 9. 進度（2026-12-01）

**做了的**：§7 的 20 個套件全部收件、各自測試並單獨提交；C4、C5、`docx::patch`、`docs/twin.rs` 是主模型寫的；畫面與接線（`ui/docx/view.js`、`view.css`，app.js、frame.js、home.js、open.js、write.js）是主模型做的。審查代理讀過所有接點，找到 9 個確定的問題（關閉時會丟掉卡住的修改、重新開啟一定失敗、論文與它的 Word 版本同名時刪錯、沒改也寫檔、兩個方向共用一個雙胞胎欄位、id 撞到路由的字、未登記又舊了的雙胞胎不問、審閱者名字寫死、PDF 用請求的 Host），全部修了並各加測試。PDF 改成一次載入：用 Chrome 的 DevTools 管線等頁面真的好了才印，列印時編輯器畫出所有頁面。

**驗證過的**（無頭 Chrome、隔離的伺服器、暫存副本）：
- 打字 → 3 秒自動存 → 磁碟上只有改過的兩段不同，其他部件逐位元組相同；反白交給 L-Echo 的內容正確，改寫回來後自動存；
- Word → LaTeX（pandoc 轉出、打開論文）→ Word（回到同一份）；檔案改過時會問；
- 新增空白文件並打開；首頁「Word 文件」的卡片與縮圖；
- 審閱模式列出真檔的 14 則註解；
- PDF：29 頁的真檔印成 29 頁 A4，圖與頁首都在，沒有殘留的 Chrome；
- 整個 L-Paper workspace 的測試與 `ui/docx/tests/*.test.js`、`scripts/docx-engine-check.sh`。

**沒有驗證的**：
- 桌面 App（WKWebView）裡的實際操作與中文輸入法組字；
- 用 Word 打開 L-Paper 存回去的檔案（這台電腦沒有 Word）；
- 真的拖曳、真的麥克風；
- 字型：文件指定、這台電腦沒有的字型會用替代字型顯示（存檔不受影響）。

**已知的限制**：表格加列或欄、插入新的圖片、清單或註解、改頁首，存檔時會問你（另存或整份覆蓋）；`@docx-editor.dev/core` 沒有實測。
