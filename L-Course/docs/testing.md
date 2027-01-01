# L-Course 測試紀錄

給下一個接手的人（或 agent）：先看這份，不用重測已經測過的。改了什麼就只重跑那一塊，並更新這份。

## 怎麼跑

| 指令 | 做什麼 | 時間 |
| --- | --- | --- |
| `cargo test -p crs-core <篩選>`、`-p crs-server <篩選>` | 進度、複習、論文分類、API（不連網，資料在暫存資料夾） | 秒 |
| `cd web && npx tsc --noEmit` | 型別 | 秒 |
| `npm run build && npm test` | 檔案大小上限，再用瀏覽器走完整個 app | 約 4 分鐘（沒有顯示卡時） |
| `node scripts/verify-study.mjs` | 只測下課、講給 Echo、書房筆記 | 約 1 分鐘 |
| `npm run walk -- steps.mjs` | 自己寫幾步，在完整的 app 裡試 | |

瀏覽器檢查會自己開一個 `crs-server`，資料與家目錄都在暫存資料夾，碰不到真的 `private/`、L-Brain、L-Chron。
設定寫在 `web/scripts/app.mjs` 開頭：

- 雲端環境：`LC_CHROME=/opt/pw-browsers/chromium`；伺服器已編好就給 `CRS_SERVER=<路徑>`。
- `LIVE=1` 才會連網、才會呼叫模型（用的是作者自己的額度，只在必要時跑一兩次）。
- `TIER=0|1|2` 畫質；自動檢查固定畫質，免得中途自動降級讓截圖不一致。

## 自動檢查涵蓋的範圍

`web/scripts/verify-modular.mjs`（2026-12-22 通過，`TIER=0`）：首頁 → 地圖從範本建課、位置不跑掉、刪除要打對名稱 →
街道四棟、深色與淺色、轉視角 → 講堂、動手調參數、先猜再聽、提問、課後複習不超出畫面 → 機房請教授走過來、
查原因、修好、伺服器記到關卡與概念 → 重新整理後進度還在 → 複習面板 → 機器人工廠。過程中有任何頁面錯誤或 4xx/5xx 就算失敗。

`web/scripts/verify-study.mjs`（2026-12-22）：上完一整堂課 → 筆記是短標題、不混過場句 → 測驗 → 到書房講給 Echo 聽
（模型關掉，走自己勾選那條）→ 分數存進伺服器 → 書架上有這堂課的筆記、一次只展開一則 → 換裝 → 回街上。

兩支瀏覽器檢查彼此獨立，可以同時跑；但不要再同時編譯 Rust，沒有顯示卡時會搶 CPU 而逾時。

`web/scripts/verify-budgets.mjs`：核心 ≤ 460,000 B、總計 ≤ 765,000 B（gzip，含 24 棟雕塑大學城、7 學院建築級教室美術、LangGame 3D 捏臉／捏身材角色工作坊、14 招建構式教學引擎與 Master TOC）。2027-01-01 Public/Private 分離清理後實測 406,724 / 711,575（17 張 WebP 貼圖最大 79,898 B ≤ 80,000 B）。

### 2026-12-30 L-Course v3 升級（M0–M4）自動驗證紀錄

- **後端全套**（`cargo test --offline`）：**100/100 通過**（`crs-core` 60 + `crs-server` 24 + `e2e_reconciliation` 5 + `lore_loop` 7 + `research` 3 + `research_words` 1），全數使用暫存資料夾，不碰真實 `private/`。
- **M0 契約與精確 ID 單測**（`node web/scripts/test-m0.mjs`）：通過（`isStepDone` 精確 ID 比對證實 `1` vs `10`、`doc-k8s-01` vs `doc-k8s-10` 不互誤判；舊進度備份與冪等遷移；6×4 棋盤 24 棟 35 路口 58 路段；L-Brain `Program+Concept`／L-Chron `Program+Date` 固定寫回鍵）。
- **M1/M2 24 館 28 m 開闊大學城、發光支線與 `v01`→`v09` 美感大改版**（`node web/scripts/campus-shots.mjs --aesthetic` / `--all-24`）：通過（`buildingCount=24`、`roadEdgeCount=58`、格距 `28 m`、零穿模／零出界／零鬼影、`minimapHudRatio=2.59%` ≤ 8%、日間白＋薄荷青綠未來雕塑與夜間紫黃藍賽博雙主題、發光支線連入館門、頭頂主／次浮動全息指示、24/24 外觀與室內皆掛載 `artBuildingHooks`）。
- **M2 8 套模板＋24 館美術與幾何預篩**（`node web/scripts/campus-shots.mjs --all-24`）：通過（24/24 外觀與室內皆掛載 `artBuildingHooks`、零擋門、零出界障礙、179 位接地師生 NPC 零浮空、8 套模板與 24 館差異經 Opus 三輪審美收斂全數 PASS）。
- **M3/M4 建構式 14 招、黑板美學、Master TOC、Echo 與實戰 DAG**：
  - 瀏覽器實機驗證通過：14 招→5 原件映射、「換個方式」切備招、黑板逐步揭露＋`Noto Sans TC` 500/700、`20px`、`1.8` 行距、聚光模糊 `opacity 0.38 / blur 1.5px` 與關閉鈕、Master TOC（`/api/curriculum/v2/catalog` 含 K8s／KubeRay／Physical AI 4 子課 DAG 與 `1–3`/`k+2` 滑動視窗）、Echo 3D 黃髮紫衣外觀、`EchoInlineAsk` WASD 隔離／`Esc` 歸還／口述開課（`幫我開一門 KubeRay 課` → `主題：KubeRay`）／離線友善降級。
  - 後端對帳驗證通過：`m4_kuberay_k8s_physical_ai_full_reconciliation_and_writeback_audit`（KubeRay → Kubernetes → Physical AI 4 子課 DAG、斷點續跑、L-Chron 單日合併與子課里程碑、L-Brain 冪等防洗版與每課 ≤3 新卡）。
- **全套前端回歸與衛生檢查**（`npm run build && npm test`、`sh scripts/hygiene-check.sh`）：`verify-budgets`、`verify-study`（5 步）、`verify-modular`（7 步）與衛生檢查全數 exit 0 通過。

### 2026-12-31 `v11` 優先衝刺驗證紀錄

- **後端與課程包驗證（Public/Private 嚴格分離）**：`cargo test --offline` **102/102 通過**（含 `GET/PUT /api/theme` 與 `v2_catalog_prefers_pack_program_v2_json_over_builtin_skeletons`）；`crs-cli validate packs/k8s-campaign`（公開 3 關範例）**12 道門禁 PASS（0 訊息）**；完整十章 K8s 教科書／v2 包與 KubeRay 六章 v2 包已全數移至 `private/LoreCourse/packs/`，執行期自動優先載入，公開 repo 零私有課程內容。
- **視覺與 UX 四大閘門（Opus 兩輪審查全數 PASS）**：
  - **Home 20 套主題統一**：實測 `giftbox`、`sakuramatcha`、`ice`、`synthwave` 深淺主題皆為一體成型背景、零深淺分裂；`GET/PUT /api/theme` 全數 `200 OK`。
  - **CRS-07 地圖修復**：座標斷言驗證 Echo 鈕（`x: 22..119`）與「進入特區」（`x: 1117..1416`）完全零重疊。
  - **LangGame 3D 捏臉／捏身材工作坊與 2.8× 步速**：`CharacterStudioPanel`（6 分頁含捏臉雕塑＋12 瞳色＋20 髮型＋身材體型＋服裝配件＋3D 轉盤）相容 20 套主題且零破框遮擋；街道與 4 室內場景預設步行速度同步升級至 `2.8×`（`1.0×`–`4.0×` 可調）。
  - **七大學院教室建築哲學差異化**：實測文學院（浪漫紅木書院＋哥德拱窗）、理學院（包浩斯清水混凝土＋雙軌黑板）、電資／工學院（鋼桁架＋電纜橋架）、生農學院（雪松木構溫室＋植物標本櫃／育苗台）、醫學院（潔淨白青臨床廳＋DICOM 燈箱＋顯微鏡台）、法社管（石灰華議事廳）入口與側視皆徹底區隔、零擋門、零浮空 NPC。
- **全套自動化回歸**：`npm run build` 0 錯誤、`node web/scripts/test-m0.mjs` PASS、`npm test`（`verify-budgets` 406.7 kB / 711.6 kB ＋ `verify-study` 5/5 ＋ `verify-modular` 7/7）exit 0 全綠、`sh scripts/hygiene-check.sh` PASS。

### 2027-01-02 角色設定實機逐項檢查與全場景統一修復

- **根因修復**：
  - `web/src/arrival/cast.ts` 原先優先載入 12/20 舊版 `src/character/index.tsx` 軟連結（只認 8 髮型／6 上衣／4 下身／4 帽子、無圍巾），導致新版工作坊任選 12 款新髮型或 `Hoodie`/`TShirt`/`Shorts`/`LongSkirt`/`FlatCap` 走出設定頁即被 `restore()` 整張打回預設男角；已改為統一呼叫 `modular/character/{model,styles}`（並移除重複 bundle，核心 gzip 降至 `380.0 kB`）。
  - 補齊 4 個原本忽略自訂造型的室內 3D 場景（`TemplateFacilityScene`、`LectureHallScene`、`DataCenterScene`、`RoboticsFoundryScene`），全部改由 `loadSavedAppearance()` 初始化並即時監聽 `lcourse-appearance`。
  - `HomeBaseView` 補上頂欄「設定」與衣櫃內「3D 角色捏臉與造型工作坊」入口，4 套快換職業服裝改為保留臉型／髮型／身材只換衣裝。
  - `CharacterStudio.tsx`＋`studio.css` 修正首次渲染 `renderer.setSize` 同步、移除內嵌雙重標題列、修正 `:hover:not(:disabled)` 優先度蓋掉 `[aria-pressed="true"]` 選中狀態的 CSS Bug、並依規範於未戴手套時隱藏「手套顏色」色票。
- **實機 6 分頁＋跨場景截圖驗證**：驗證全部 6 張預設縮圖與 `portrait.bin`/`portrait.webp` 零 404，捏出女性＋心形臉＋眨眼＋柔順長直霓虹粉髮＋連帽衛衣＋垂墜長裙＋學院圍巾＋貝雷帽＋貓眼框，確認於學院大道與文學院哲學館教室 3D 主角 100% 同步；`cargo test --offline` 102/102 與 `npm test` 全綠。

## 手動測過的（連網、真的模型，暫存資料）

| 日期 | 測了什麼 | 結果 |
| --- | --- | --- |
| 2026-12-22 | 主題「JEPA」→ 演進線 → 一課看懂 | 五篇、順序正確；寫課約 44 秒；五個問題都有答、有引文；因為抓不到全文，課上標「只讀到摘要」 |
| 2026-12-22 | 主題「Diffusion Policy」 | 會議版與期刊版被當成兩篇 → 已改成同一步，重測確認只剩一篇。這條線只找到兩步，偏短：**找論文的範圍還可以加強** |
| 2026-12-22 | 上完整堂課 → 測驗 → 講給 Echo 聽 | 會指出講到與漏掉的重點，並追問一題 |
| 2026-12-22 | 找綜述「self-supervised learning」 | 有真的綜述，但前幾名混了不太相關的（LLM、小物件偵測）：**排序還可以更準** |
| 2026-12-22 | 「換個樣子」：雨後的黃昏 | 有前後對照，套用後街道真的換了 |
| 2026-12-22 | L-Reader 按「送到 L-Course」（合成 PDF） | 論文站到街上；課由全文寫成，出處標到頁碼 |
| 2026-12-22 | L-Deck 小工具（只在 Chromium 裡） | 有資料、沒開 L-Course 兩種樣子都對，三個連結都對 |
| 2026-12-22 | 巡修：真的 L-Brain（暫存知識庫，兩張到期卡） | 「繼續今天的學習」→ 機房變暗、跳出兩題 → 答完 L-Brain 排了下次日期、建築重新亮起。變暗原本太不明顯，已加強 |
| 2026-12-22 | 書房（3D）：深色、淺色、`TIER` 0／1／2 | 便條數＝到期數，筆記本數＝上過的課；窗外是目前課程的街景 |
| 2026-12-22 | 自動降畫質（沒有顯示卡，等於很慢的電腦） | 高 → 中 12 秒 → 低 19 秒，畫面正常。修了兩個錯：每格超過 0.5 秒的電腦原本永遠不會降；開著面板時場景刻意放慢，原本會被誤判成太慢 |
| 2026-12-22 | 範本課程（心理學、日語）的街道與建築，淺色 | 淺色地板太亮、整間發白 → 已修；第五棟被畫面右緣切掉 → 有第五棟時街道置中、鏡頭拉遠 |
| 2026-12-22 | 淺色：首頁、地圖、講堂、機房、機器人工廠 | 正常 |
| 2026-12-22 | 下課講給 Echo 途中改去地圖，再回書房 | 回到書房本身，不再跳回那堂課的講解（已修） |
| 2026-12-22 | 頁邊筆記改存 `private/LoreCourse/players/<id>/margin-notes.json` | 舊版瀏覽器裡的會自動搬過去；清掉瀏覽器資料還在；離線寫的下次補存；檔案壞掉時不覆蓋 |
| 2026-12-22 | 直接跑 `crs-server --mock` | 資料寫在系統暫存資料夾，沒有產生 `private/`（設了 `LOREFORGE_PRIVATE` 就照設定） |
| 2026-12-22 | 沒有 `private/LoreCourse/packs/`（只有公開範例） | 一門課、三關、三堂課；沒有 KubeRay |
| 2026-12-22 | `private/LoreCourse/packs/` 放作者的完整課程 | 自動改用完整版：兩門課、24 關、24 堂課，A、B、E 區都有內容 |

`cargo test`（L-Course 全部；改用範例課程後重跑，全部通過）與兩支瀏覽器檢查：最後一輪全部通過。

`cargo test -p lore-shell`（改到共用的 `shell.js`、`icons.js`）：44 項通過。

## 沒測過的

- Mac app（Tauri 外殼、`lore-crs://` 真的從別的 app 點過來）、L-Deck 本體、語音講課與聽寫。
- Mac app 找不到 LoreForge 資料夾時改用 `~/Library/Application Support/LoreCourse`：只改了一行，這裡編不了 Mac app。
- 真的 L-Chron：排程只用測試資料測過（`crates/crs-server/tests/lore_loop.rs`）。兩門課共用一張 L-Brain 卡時地圖上的路，也只在測試裡測過。
- 從 arXiv 抓全文：測試環境連不到 arxiv.org。
- 有顯示卡的電腦上的實際流暢度，以及自動降畫質的時機。

## 踩過的坑

- 真正上課的內容來自伺服器的課程包（`/api/lecture/pack-lessons`），`lectureSeminars.ts` 裡的課只是連不上時的備用。
  兩邊的段落編號不同：改課堂功能要接著伺服器測，不能只看備用課。
- `packs/` 只有三關範例：測試不要假設有第 4 關以後或 KubeRay；要測完整課程，用 `DATA=<資料夾>` 並放進 `private/LoreCourse/packs/`。
- 完成一關會依序送出好幾筆紀錄；檢查要等資料出現，不能只等固定秒數。
- 沒有顯示卡時一個畫面要幾秒才穩定，換場景後要等 `castReady`。
- `scripts/check-street.mjs`、`scripts/review.mjs`、`scripts/course-sample.mjs` 測的是舊介面（`src/main.tsx`、`Shell.tsx`、
  `Street.tsx` 等，已沒有頁面載入），一定會失敗，不用修；可以和舊介面一起刪，等作者決定。
