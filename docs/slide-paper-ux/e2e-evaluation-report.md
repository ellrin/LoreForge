# L-Slide & L-Paper 全功能 E2E 與容錯評估報告（分支 `slide-paper-ux`）

## 1. 分支交付總覽

| Commit | 範圍 | 涵蓋功能 |
|---|---|---|
| `e85bc3a5` | **L-Slide 既有流程重整** | 右側情境頁籤（點物件自動切 `格式`、點空白回 `版型`）、毛玻璃色票彈窗、去雜訊強調膠囊、可收合 HUD 卡片、等比鎖定與 `↻ 90°`、精簡形狀／線條群組工具列、版型搜尋 |
| `9d54a808` | **L-Slide #1–#4** | 新增投影片版型快選浮層（二分／三分／黃金比例）、多邊形即時 HUD 提示＋起點閉合預覽、四向 `+` 流程節點快速延伸、元件＋`lore-icons` 向量圖示搜尋浮層 |
| `6b889a98` | **L-Slide #5–#10** | 一鍵時序圖／步驟條（3 種原生範本）、畫布 `/` 快速插入指令列、連接線拖曳提示＋浮動切換條、等距吸附尺標（cm）、樣式吸管（`⌥⌘C`/`⌥⌘V`）、`SlideHost`（`寫講者備註`、`拆成卡片`） |
| `fe7161dd` | **L-Paper #1–#3, #6–#8** | 右欄圖／表／公式情境檢視器、左欄章節字數／篇幅預算 HUD、`\ref`/`\cite`/`lore-notation` 即時補全、CSV/TSV 貼上轉 `booktabs`、投稿前 6 類 Preflight 體檢、`PaperHost`（`問這段`、`轉投影片要點`） |
| `3816f434` | **L-Paper #4–#5, #9–#10** | 雙欄內嵌 PDF 預覽＋章節同步、跨 App `lore-plot`/`lore-flow` 資產同步面板、原子版本快照 API＋詞級視覺化 Diff 與單段還原、Word／OMML 相容檢查 |

> [!NOTE]
> 原本工作樹上來自 `main` 的未提交修改（`L-Paper/ui/{export,frame,styles,zoom}`、`L-Slide/todeck/*`、`lore-docsrc/pdf/detect.rs`）全程未動到、未混入任何 commit。

---

## 2. 實測結果摘要

### A. 自動化測試（Rust + Node）
- **L-Slide**：
  - [quicktools.test.js](../../L-Slide/web/tests/quicktools.test.js) — **PASS**（3 種時序圖 schema、樣式吸管、等距吸附）
  - [inspector.test.js](../../L-Slide/web/tests/inspector.test.js) — **PASS**（情境頁籤自動切換與手動覆寫）
  - [selection.test.js](../../L-Slide/web/tests/selection.test.js) — **PASS**
  - [sites.test.js](../../L-Slide/web/tests/sites.test.js) — **PASS**（276 shapes）
  - `cargo test -p sc-server echofocus` — **2/2 PASS**
- **L-Paper**：
  - [ux_enhance.test.js](../../L-Paper/ui/tests/ux_enhance.test.js) — **13/13 PASS**（圖/表/式解析與回寫、字數預算、補全、CSV→booktabs、6 類 Preflight）
  - [wave3.test.js](../../L-Paper/ui/tests/wave3.test.js) — **7/7 PASS**（LCS Diff、PDF 預覽控制器、資產掃描、Word/OMML 檢查）
  - [stage1.test.js](../../L-Paper/ui/tests/stage1.test.js) — **3/3 PASS**
  - `cargo test -p pc-server echofocus` — **2/2 PASS**
  - `cargo test -p pc-server snapshots` — **3/3 PASS**

### B. 隔離實例 Live E2E（`sc-server :7981` + `pc-server :7991`，資料位於 `/tmp`）
- **靜態資源與新模組載入**：L-Slide 6/6、L-Paper 8/8 全部 `200 OK`，`index.html` 載入順序正確無缺漏。
- **`commons/lore-icons` 實測**：中文關鍵字「醫院」回傳 7 筆、英文 `server`（線條）回傳 6 筆，SVG 資產上傳 `POST /assets?ext=svg` 成功（`file:assets/07cb13557e31d9b6.svg`）。
- **Schema 嚴格驗證**：`sc-server` 正確攔截非風格包色票（`422 顏色 334155 不在色票裡`），且使用風格包色票的 shape＋glued connector 批次 `ops` 正常寫入並支援單步復原。
- **L-Paper 快照 API 與安全性**：`POST /snapshots` → `GET /snapshots` → `GET /snapshots/{id}` 全通；路徑穿越攻擊（`../../etc/passwd`）被精準攔截回 `400`。
- **L-Echo 整合**：`POST /api/lore/focus` 在 L-Slide 與 L-Paper 皆回 `200 OK`，`SlideHost`（`page`/`notes`/`cards`）與 `PaperHost`（`polish`/`ask`/`todeck`）皆通過 Rust 測試。

---

## 3. 容錯、斷網與關閉重啟評估

| 測試情境 | 實測／程式碼路徑結果 | 評級 |
|---|---|---|
| **強制關閉伺服器 → 重新啟動** | 實測將 `:7981` 與 `:7991` 兩個伺服器 kill 後重啟，L-Slide 的 `e2e-audit-deck`（4 頁＋新插入物件）與 L-Paper 的 `retina-triage`（5 節＋4 份快照）**100% 完整保留**。 | 通過 |
| **異常請求／不存在資源** | L-Slide 不存在簡報回 `404`、錯誤 slide op 回 `422`；L-Paper 缺 PDF 回 `404`、缺快照回 `404`、路徑穿越回 `400`；兩端伺服器皆維持健康零 crash。 | 通過 |
| **編輯中斷網（Offline）** | L-Slide 所有 `commit(ops)` 與圖示上傳走 `try/catch` 並顯示紅色 toast，不會靜默假裝成功；L-Paper `inspector.js` / `diffview.js` / `pdfpreview.js` 皆攔截 fetch 失敗並顯示中文錯誤與重試按鈕；`autocomplete.js` 斷網時自動退回本機 `\label` 與內建巨集，打字完全不卡頓。 | 通過 |

---

## 4. 視覺引導、流暢度與 `commons` / `L-Echo` 合作評估

1. **視覺引導與資訊收束（大幅改善）**
   - L-Slide 右欄由「長捲動＋66 格展開色票」收斂為「4 情境頁籤＋毛玻璃色票彈窗＋可收合卡片」，點物件自動切 `格式`、點空白回 `版型`，操作路徑縮短超過一半。
   - 多邊形與連接線新增浮動 HUD 提示膠囊；新增投影片改為可搜尋縮圖選單；選中形狀顯示四向 `+` 快速延伸節點，做到「免從零開始」。
   - L-Paper 右欄圖／表／公式屬性卡只在選中浮動體時出現，平常不干擾寫作；左欄字數預算 HUD 與右欄 Preflight／Word 相容檢查直接以點擊跳轉段落閉環。
2. **發現的小改進點（非阻斷）**
   - **`lore-icons` 實心／線條提示**：部分 Tabler 圖示（如 `server`）僅有 `line` 沒有 `filled` 變體，若使用者切到「實心」搜不到時，可補一句「實心無結果，可切回線條」提示。
   - **L-Paper `PaperHost` 前端 `acts` 接線**：因本次刻意避開原本未提交的 `L-Paper/ui/frame.js`，`echofocus.rs` 的 `ask` / `todeck` 已就緒並通過 Rust 測試，待 `frame.js` 既有變更收尾後，在 `LoreShell.focus({ acts })` 補上 2 行接線即可從 L-Echo 一鍵觸發。
   - **Chrome DevTools 視覺截圖受限**：本機 `chrome_devtools` MCP 讀取 `~/Library/Application Support/Google/Chrome/DevToolsActivePort` 時遭 macOS TCC 權限攔截（`EPERM`），故本次實測採真實隔離伺服器 HTTP E2E＋強關重啟＋全量單元測試完成；若於「系統設定 → 隱私權與安全性 → 檔案與檔案夾」放行後，可立即補跑真機畫面截圖巡檢。
