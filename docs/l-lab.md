# L-Lab：個人化遠端實驗 IDE 與學術實驗控管平台

> 狀態：**v2 架構規劃；已有第一版程式（`L-Lab/`），本文有些設計尚未做**  
> 適用範圍：LoreForge 第 11 位成員（`L-Lab`）與 Lore v2 學術研究閉環之實驗核心

---

## 0. 一句話與核心定位

**L-Lab 是專為個人學術研究打造的遠端實驗 IDE 與統一控管平台**：在同一個簡潔介面裡，把「引導式連線與環境設定、遠端開發與 AI Agent 寫碼、Mac／Server／NAS 算力與資料集地圖、多輪實驗紀錄與確定性統計評測」串成一條可重現、可版控、可直接餵給 L-Paper 寫論文並即時回報 L-Chron 的研究閉環。

### 0.1 識別規格（與既有 10 款 App 無衝突）

| 項目 | 規格 |
|---|---|
| 資料夾與 App 名稱 | `L-Lab`（`/Applications/L-Lab.app`） |
| 資料識別碼 | `LoreLab`（`private/LoreLab/`、`~/Library/Application Support/LoreLab/`、環境變數前綴 `LORELAB_`） |
| 短代號 / 開發埠 / Scheme | `lb` / `http://127.0.0.1:7920`（桌面版綁空閒埠並登記 `ports.json`） / `lore-lb://` |
| 主視覺識別色與圖示 | 雷射紅 `#FF3358`（1024×1024 透明圓角 HUD 方塊；與既有的青、洋紅、翠綠、橘、紫羅蘭、電紫、鈷藍、冰白、萊姆綠、電黃完全區隔；圖騰為實驗燒瓶／波形探針幾何線條） |
| 技術架構 | Rust（`lb-core` / `lb-ssh` / `lb-agent` / `lb-server` Axum HTTP）＋ Tauri 2 桌面殼層 ＋ 靜態 Web UI（掛載 `commons/ui/theme.css`、`base.css`、`shell.js`） |

### 0.2 不可妥協的設計原則

1. **不動遠端檔案（Non-destructive by default）**：NAS、遠端伺服器與本機的檔案維持原路徑；L-Lab 只建立「位置地圖、完整度狀態與專案邏輯綁定」。任何同步或清理快取都必須先「預覽差異 → 作者確認」。
2. **秘密絕不進 Repo**：SSH 私鑰留 `~/.ssh/`（權限 `0600`），Passphrase、GitHub OAuth Token 與 API 金鑰存 macOS Keychain（`lore-secrets`）；遠端主機 IP、SSH 帳號與實體路徑只留本機 `~/Library/Application Support/LoreLab/`，**不進任何公開或遠端 git repo**。
3. **基礎建設全面圖形引導化**：SSH Key 建立與佈署、跳板機設定、GitHub 綁定、以及本機與遠端的 `agy`（Antigravity）、`codex`、`claude`（Claude Code）安裝與認證登入，全部改為引導式精靈與狀態燈號。
4. **確定性數據優先、AI 負責推演與協作**：所有指標彙整、Mean ± SD、信賴區間、顯著性檢定、對照表格均由程式確定性計算，**禁止模型估算、四捨五入或補填未跑完的數據**；AI 負責拆解計畫書、寫碼除錯、讀 log 診斷與提議下一輪假說。
5. **嚴守既有凍結契約**：不改寫 `lore-chron/types.rs`、`kb-core`、`lore-catalog` 與 `L-Paper` 的 `record_import.rs` 嚴格格式；L-Lab 產出的 `.lore.json` 與時間線紀錄直接合規互通。
6. **減法介面、零廢話**：大字級好讀、不放無意義英文裝飾標籤、不把所有面板一次攤在首屏；遵循 LoreForge 共用主題（20 套深／淺色）與毛玻璃 HUD 質感。

---

## 1. Lore v2 學術研究全生命週期定位

L-Lab 補齊了 Lore 從「知識輸入與思考」到「論文與簡報輸出」之間最關鍵的實作缺口；而 **L-Chron** 則是縱貫整個 Lore v2 的**統一專案管理與知識／學習進度掌控器**——不論是讀論文、系統修課、知識卡累積、圓桌會議決議、實驗迭代還是論文與簡報產出，所有知識與專案的進展都會匯流到 L-Chron：

```mermaid
flowchart TB
    subgraph Knowledge["知識吸收與討論層"]
        R["L-Reader\n讀論文 · 引文 · 符號"]
        Crs["L-Course\n3D 系統學習未知領域"]
        B["L-Brain\n知識卡 · 熟悉度 · 圖譜"]
        Co["L-Council\n多角色討論 · 決議 · 診斷"]
    end

    subgraph Execution["實驗與產出層"]
        Sh["L-Shelf\n本機檔案目錄"]
        Lab["L-Lab\n遠端 IDE · 算力/資料\n多輪實驗 · 統計評測"]
        P["L-Paper\nBook 寫書 · 論文撰寫\n證據走讀 · 校對"]
        S["L-Slide\n組會進度 / 對外簡報"]
    end

    subgraph Backbone["全域進度掌控與隨行 AI 層"]
        Ch["L-Chron\n全域專案管理 · 學習與知識進度\n時間軸 · 里程碑 · 錨定日"]
        D["L-Deck\n桌面 HUD · 提醒 · 訓練監控"]
        E["L-Echo\n全階段 AI 夥伴與個人微調"]
    end

    %% 學術知識與產出主流程
    R --> Crs
    R --> B
    Crs --> B
    B --> Co
    R --> Co
    Co --> Lab
    Lab -. 實驗診斷會議 .-> Co
    Sh -. 路徑參照 .-> Lab
    Lab -->|.lore.json 實驗紀錄| P
    R -. 論文寫書 / 引文 .-> P
    Lab --> S
    P --> S

    %% 全方位匯流至 L-Chron（所有知識與專案進展掌控）
    R -->|閱讀理解進度| Ch
    Crs -->|關卡與 LEAM 學習進度| Ch
    B -->|知識卡內化與熟練度進展| Ch
    Co -->|會議決議與研究轉折| Ch
    Lab -->|實驗里程碑與指標數列| Ch
    P -->|寫書 / 論文章節與投稿進度| Ch
    S -->|簡報報告節點| Ch

    %% L-Chron / L-Lab 驅動桌面與隨行夥伴
    Ch --> D
    Lab -->|GPU / 訓練即時摘要| D
    E <-->|語音快記 · 進度查詢| Ch
    E -. 全階段 AI 微調與快操 .-> Lab
    E -.-> Co
    E -.-> P
```

| 學術階段 | 主力 App | 在 Lore v2 中的協同職責 | 匯入 L-Chron 的進展訊號 |
|---|---|---|---|
| 看論文 | **L-Reader** | 讀 PDF、標註未知詞與引用句、萃取符號表，提供研究起點與文獻依據 | 已讀／已懂段落比例（`reader` 進度）、讀完論文篇數 |
| 學未知領域 | **L-Course** / **L-Paper（Book）** | 互動式課程打底、從論文集生教科書 | 課程關卡完成度、LEAM 五維精通進展、Book 章節學習紀錄 |
| 知識沉澱 | **L-Brain** | 知識卡、概念圖譜、熟悉度與複習排程 | 各領域已內化（`known`）卡片比例（`brain` 進度）、知識增長與遺忘告警 |
| 構想與診斷 | **L-Council** | 開會辯論研究方向與實驗設計；實驗失敗時召開診斷會議 | 關鍵討論結論、架構／實驗方向拍板與研究轉折紀錄（`lore-lc://`） |
| 實驗執行與控管 | **L-Lab（本計畫）** | 遠端 IDE、圖形化環境/Agent 設定、多機算力與資料地圖、實驗譜系、統計評測與 `.lore.json` 匯出 | 實驗輪次事件、核心指標曲線（`SeriesDef`）、實驗里程碑與 `.lore.json` 匯出節點 |
| 檔案目錄 | **L-Shelf** | 本機檔案目錄與受控歸位（與 L-Lab 跨機資料集地圖互補） | 資料夾內論文完成度查詢（`folder` 進度，唯讀） |
| 論文與簡報輸出 | **L-Paper** / **L-Slide** | L-Paper 直接吃 L-Lab 的 `.lore.json` 與證據反連；L-Slide 輸出無損 PPTX 組會與研討會簡報 | 論文章節進度、審稿修訂狀態、投稿與簡報報告錨定日倒數 |
| 全域進度掌控 | **L-Chron** | **專案管理與全知識／學習進度總中樞**：把所有知識累積、修課、討論決議、實驗與論文進度收斂在同一條時間軸與目標樹上 | 統整輸出到期／落後項目至 macOS 提醒事項、L-Echo 與 L-Deck |
| 各階段 AI 微調 | **L-Echo** | 常駐語音/文字夥伴，承載各研究階段（閱讀／學習／發想／寫碼／診斷／寫作）的個人化 AI 風格與提示偏好微調 | 雙向串接：一句話記進 L-Chron、即時回報今日進度與落後警示 |
| 桌面提醒與總覽 | **L-Deck** | 桌面 HUD 即時顯示遠端 GPU/訓練進度、L-Chron 到期項目與 L-Brain 複習卡 | 讀取 L-Chron 提醒與 L-Lab 訓練摘要 |

---

## 2. 解決現況痛點：把四步手動迴圈變成自動化引擎

對照使用者目前的實際研究流程，L-Lab 針對每一個斷點設計自動化銜接：

| 階段 | 目前的手動做法 | 主要痛點 | L-Lab 自動化設計 |
|---|---|---|---|
| **1. 構想落地** | 跟 AI 討論想法、查資料，手動整理成 `.md` 或 `.html` 計畫書 | 討論分散、手動整理易漏變因、計畫與實作脫鉤 | 直接匯入 L-Council 結論／L-Reader 引文／L-Brain 卡片，生成結構化「實驗計畫書（`plan.md` + `plan.toml`）」，明確列出假說、控制變因、預計實驗組（E1, E2…）與必算測度 |
| **2. 同步部署** | 手動把 `.md`/`.html` 傳到 Server 或存本機 | `plan_v2_final.md` 滿天飛、本機與遠端不同步 | 計畫書內建版次與 Git 版控，選擇目標主機後自動同步至專案工作區並綁定本輪 `Run ID` |
| **3. 寫碼與訓練** | 開 VS Code Remote → 啟動 `agy`/`codex`/`claude` 寫程式與跑訓練 | 每次重講資料路徑與前輪脈絡、改完忘記 commit、斷網掉線 | 內建 IDE 啟動 Agent 時自動帶入「當輪計畫書＋該主機資料路徑表＋前輪結果摘要」；修改後先看 Diff 並自動建立實驗前 commit（鎖定 `git_sha`）；訓練一律掛 `tmux` 持久會話，斷網不中斷 |
| **4. 整理與迭代** | 訓練完把 log 貼給 AI 整理，效果不好再改、再跑 | 數據易抄錯、缺統計檢定、資料集散在 NAS/Server 易搞混、寫論文時回頭找不到表格與決策脈絡 | **確定性評測引擎**自動計算完整測度與顯著性檢定 → 更新多輪實驗譜系與比較矩陣 → 記錄反思（`thoughts`）→ 一鍵 Fork 下一輪或呼叫 L-Council 診斷 → 隨時匯出合規 `.lore.json` 給 L-Paper 並同步 L-Chron |

---

## 3. 基礎建設層：引導式圖形設定精靈

目標：讓「加一台新 GPU 伺服器、連上 NAS、綁好 GitHub、啟用三個 AI Agent」全程圖形引導完成，**不要求使用者背 SSH 指令或手改設定檔**，同時維持透明可控（所有動作可展開查看對應指令）。

### 3.1 SSH 與主機連線精靈

1. **金鑰管理（Key Wizard）**：
   - 自動掃描 `~/.ssh/` 既有公私鑰（只讀中繼資料與指紋，不複製私鑰）。
   - 引導產生新 `ed25519` 金鑰（設定標籤與可選 passphrase；勾選「存入 macOS Keychain」即自動設定 `UseKeychain yes` / `AddKeysToAgent yes`）。
   - 提供「複製公鑰」與「一鍵佈署到遠端主機」（呼叫系統 `ssh-copy-id` 或安全寫入 `~/.ssh/authorized_keys`，輸入一次密碼即銷毀，絕不落盤）。
2. **主機設定卡（Host Wizard）**：
   - 選擇節點類型：`本機 Mac`、`GPU 伺服器`、`NAS（資料倉儲）`。
   - 填寫顯示名稱、Host/IP、Port、使用者名稱、金鑰選擇、選填跳板機（`ProxyJump`）與預設工作根目錄。
   - L-Lab 將產生的區塊獨立寫入 `~/.ssh/config.d/lorelab.conf`，僅於使用者確認後在 `~/.ssh/config` 頂部補上一行 `Include config.d/lorelab.conf`（寫入前自動備份原檔），讓終端機與其他工具也能直接沿用。
3. **五關連線體檢（Connection Diagnostics）**：
   - 新增或隨時點擊「測試」時，依序回報五盞狀態燈：`網路可達` → `SSH 握手與金鑰驗證` → `SFTP 讀寫` → `持久會話（tmux）` → `硬體與工具（GPU / git / rsync / python）`。
   - 任一關失敗均給明確中文原因與「下一步動作」按鈕（例如重送公鑰、確認 host key 指紋、提示安裝 `tmux`）。

### 3.2 GitHub 綁定精靈

1. **圖形化認證（零手動貼 PAT）**：
   - **路線 A（推薦）**：透過 GitHub OAuth Device Flow 或封裝系統 `gh auth login`——畫面顯示一次性驗證碼、提供「複製並開啟瀏覽器」按鈕，授權完成後憑證存於 macOS Keychain（或 `gh` 自身憑證庫），絕不進 LoreForge 目錄。
   - **路線 B（SSH 雙重保障）**：一鍵將 L-Lab 選定的 SSH 公鑰登記至 GitHub 帳號，並即時執行 `ssh -T git@github.com` 驗燈。
2. **工作區串連**：
   - 圖形瀏覽／搜尋使用者的 GitHub Repositories（含 private repo）。
   - 一鍵選擇目標主機（Mac 或某台 GPU Server）與資料夾執行 `git clone`，並檢查遠端 `git user.name` / `user.email` 是否完整。
   - 沿用 `commons/crates/lore-gitsync` 的安全防護：禁止強制推送、提交前掃描金鑰樣式、衝突時中止並明確提示。

### 3.3 AI Agent 建置與圖形登入精靈（Antigravity / Codex / Claude Code）

統一管理本機 Mac 與每台遠端 Server 上的三大程式開發 Agent，並與 `commons/crates/lore-llm` 的模型設定對齊：

| Agent | 偵測執行檔 | 圖形化引導流程 | 遠端無瀏覽器主機的特別處理 |
|---|---|---|---|
| **Antigravity (`agy`)** | `LORE_AGY_BIN` → `PATH` → `~/.local/bin/agy` | 偵測安裝與版本 → 一鍵開啟認證登入流程 → 讀取 `agy models` 更新模型清單與登入狀態燈號 | 自動偵測 OAuth callback 埠並透過暫時 `ssh -L` 轉發回本機 Mac 瀏覽器，或顯示 Device Code 讓本機完成登入 |
| **Codex (`codex`)** | `PATH` → 常見 npm/homebrew 路徑 | 偵測安裝與版本 → 引導 CLI 登入（OAuth / API Key 存 Keychain）→ 驗證可用模型與沙箱權限 | 同上，自動轉發 callback 埠或引導 device code |
| **Claude Code (`claude`)** | 沿用 `lore_llm::claude_code::binary()` | 偵測安裝與版本 → 呼叫 `start_login` 引導訂閱登入 → 檢查登入狀態與可用額度模式 | 同上；絕不搬運或複製本機 `~/.claude` 憑證檔至遠端，而是讓遠端官方 CLI 走正規授權 |

- **權限預設檔（Agent Safety Profile）**：每個 Agent 可設預設模式：`唯讀分析（Plan）`、`工作區寫入（Workspace Edit）`、`完整執行（需指令白名單或逐次確認）`，確保 Agent 不會誤刪資料集或誤觸非專案路徑。
- **本機模型協同**：短文字整理、日誌摘要、離線情境直接走 `lore-llm` 的 `shared_runtime`（全機共用單一 `llama-server`），不另起重複推論程序。

### 3.4 實驗執行環境偵測（Runtime Env）

連線後自動盤點該主機的 Python 環境（`uv`、`conda`、`venv`）、CUDA／PyTorch 版本、Apple Silicon MLX／MPS、以及容器工具（Docker / Apptainer），讓每個研究專案能直接點選「執行環境」，省去每次手動 `conda activate`。

---

> **2026-12 起**：「工作台」已併入研究頁。左為研究與檔案樹、中為可拖拉的區塊、下為 Agent 與終端機、右為程式碼；
> 分頁剩總覽、實驗、資料。以下第 4 節是最初的設計，畫面以 `L-Lab/README.md` 為準。

## 4. 個人化遠端 IDE 工作台

以「像 VS Code 一樣順手，但專為學術實驗減法瘦身」為準則，不引入整套 Electron，保留 LoreForge 原生 Tauri 的輕量與一致主題。

### 4.1 介面結構（四區可收合，保留最大閱讀與寫碼空間）

- **頂部共用列（`shell.js`，高 48px）**：品牌 `L/LAB` · 專案選單 `專案名稱 ▾` · 目前主機切換膠囊（如 `GPU-01 · 連線中`）· 狀態標籤（儲存／Git 同步）· 主要按鈕（`執行實驗`、`新計畫`、`AI Agent`）· 右側（`匯出 ▾`、`齒輪`）。
- **最左極細模式軌**：僅 4 個直覺視圖——`總覽`、`工作台`、`實驗室`、`資料集`（設定收在齒輪）。
- **工作台三欄布局（`shell.resize` 記憶寬度）**：
  1. **左側欄（可切換）**：檔案總管（本機／遠端樹狀目錄＋檔名與 `rg` 全文搜尋）、Git 變更與分支、以及本專案綁定的資料集路徑捷徑。
  2. **中央主區**：
     - 上半：分頁編輯器（CodeMirror 6：程式碼語法高亮、多遊標、Git inline diff、Markdown + KaTeX 即時預覽、HTML 計畫書預覽、CSV/JSON 表格檢視、實驗結果圖並排檢視）。尚未做：目前是純文字框。
     - 下半（可收合）：**多頁籤整合終端機**（`xterm.js` + WebSocket PTY），本機走 `portable-pty`，遠端走 SSH 並預設附掛 `tmux` 會話（支援「重連現有 tmux」、「開新頁籤」、「分割視窗」）。尚未用 `xterm.js`／PTY：目前一次送一個指令、顯示輸出。
  3. **右側欄（可收合）**：**AI Agent 協作面板**——選擇主機、Agent（`agy` / `codex` / `claude`）、模型與權限；頂部可一鍵勾選要注入的情境卡片（`本輪計畫書`、`資料集路徑表`、`上輪指標與錯誤日誌`）；Agent 完成修改後自動呈現 **Diff 審查區**（逐檔預覽、接受、還原、一鍵建立實驗前 Commit）。

---

## 5. 核心功能設計：算力、資料、實驗三大控管

### 5.1 算力與資源控管（Compute & Job Hub）

- **多機資源總覽（Fleet HUD）**：
  - **本機 Mac**：Apple Silicon GPU/MPS 使用率、統一記憶體、CPU、磁碟剩餘空間、共用 `llama-server` 狀態。
  - **遠端 GPU 伺服器**：逐卡列出 GPU 型號、VRAM 已用／總量、算力利用率、溫度、功耗、磁碟空間（特別標示訓練快取磁區）與正在執行的訓練進程。
  - **NAS**：連線狀態、可用容量、近期同步任務。
  - 採低頻探針（前景 3–5 秒、背景或收合即暫停輪詢），不額外吃伺服器或筆電資源。
- **受管理的實驗執行（Managed Runs）**：
  - 執行一個實驗時，L-Lab 幫你包在持久 `tmux` 會話（選配 Slurm 佇列提交），並自動記錄：執行指令、目標 GPU（`CUDA_VISIBLE_DEVICES`）、環境變數、啟動時間、`git_sha`、工作目錄與輸出目錄。
  - 支援啟動、安全中止（SIGINT → SIGTERM）、重跑、查看即時 stdout/stderr、以及異常規則偵測（OOM、NaN/Inf loss、進程異常退出、磁碟空間低於門檻）。
  - 執行完成或發生異常時，發送 macOS 通知並更新 L-Deck 桌面 HUD。

### 5.2 資料集與跨機路徑地圖（Data Registry — L-Shelf 哲學延伸）

針對「NAS 容量大但慢、Server 快但只放部分快取、檔案很亂、但不想在本機端改動遠端路徑」的需求：

1. **唯讀路徑地圖（Location Catalog）**：
   - 每個資料集建立一筆語意紀錄（`Dataset`），包含邏輯名稱、用途說明、版本標籤、結構摘要（檔案數、總容量、主要副檔名、標註檔位置），以及多主機位置清單 `locations[]`：
     - 每條位置紀錄包含：`host_id`、`remote_path`（原樣記錄，絕不改動）、`role`（`archive` 主檔 / `hot_cache` 訓練快取 / `dev_subset` 除錯子集）、`file_count`、`bytes`、`manifest_fingerprint`（以檔名＋大小＋mtime 抽樣計算，免重讀數百 GB 全檔）、`verified_at`、`status`（`verified` / `stale` / `missing`）。
   - **視覺一眼看懂**：每個資料集列呈現各主機存在狀態（例如 `NAS 主檔 ✓ · GPU-01 快取 ✓ · GPU-02 未快取`）。
2. **專案邏輯綁定（Project Data Map）**：
   - 研究專案只綁定「邏輯別名 → Dataset ID」（例如 `train_data -> ds_01`）。
   - 當你在 GPU-01 啟動 Agent 或訓練腳本時，L-Lab 自動把該專案在 GPU-01 對應的實體路徑提供給 Agent 上下文，並可選擇寫出專案內的 `.lorelab.paths.env`（自動加入 `.gitignore`），程式碼讀環境變數即可跨 Mac／Server 無痛切換。
3. **受控同步精靈（NAS → Server Staging）**：
   - 若某台 Server 缺少專案所需資料集，點擊「從 NAS 快取至此主機」：
     1. 先在背景跑 `rsync --dry-run --stats`，顯示待傳輸檔案數、容量與目標磁碟剩餘空間。
     2. 作者確認後才啟動背景傳輸（支援斷點續傳與速率限制），完成後自動更新 `locations[]`。
   - **安全快取回收**：當 Server 空間吃緊，可篩出「NAS 主檔已驗證完整、且超過 N 天未使用的 Server 快取」，由作者手動逐筆確認清理（**NAS 主檔永遠標記唯讀鎖定，不可於 L-Lab 刪除**）。
4. **與 L-Shelf 的分工**：
   - L-Shelf 維持只索引本機 Mac 檔案（`lore-catalog`）；L-Lab 專管跨主機實驗資料集與模型產物地圖。若資料集有本機副本，僅以唯讀參考連結互通，不互相汙染資料庫。

### 5.3 實驗紀錄、譜系與確定性評測（Experiment Tracking & Eval）

#### A. 資料階層與譜系（Lineage DAG）

```text
Study（研究專案，對應一篇論文或一個研究主題）
 ├── Plans（實驗計畫書 v1, v2...：假說、控制變因、預期對照組）
 ├── Datasets（專案邏輯資料集綁定）
 ├── Experiments（對應 L-Paper 的 E1, E2, E3...，具 parent_id 形成實驗譜系）
 │    └── Runs（實際執行輪次：可含多個 seed 或 K-fold）
 │         ├── Snapshot：git_sha、dirty_diff、config.json、env.json、dataset_fingerprint、host/GPU
 │         ├── Telemetry：metrics.jsonl（epoch/step 曲線）、resource_peak（VRAM/耗時）
 │         ├── Artifacts：checkpoint 路徑、預測結果路徑、圖檔路徑（只記位置，不複製大檔）
 │         └── Eval：確定性評測腳本輸出的標準化 JSON
 ├── Tables（論文用多維比較表：主表、Ablation 表、效率表）
 └── Thoughts & Timeline（每輪觀察、異常、決策理由與變更脈絡）
```

#### B. 零侵入與選配輕量回報（雙軌收集指標）

- **免改碼模式（預設）**：提供可設定的 Log Parser（正規表達式／JSONL 行／CSV 檔監看），現有訓練腳本只要照平常印出或存 CSV/JSONL，L-Lab 就能即時繪製曲線（沿用 `lore-plot` 視覺風格）。
- **選配輕量 Hook（10 行純標準庫 Python）**：專案可選用零第三方依賴的 `lorelab_log.py`（只寫標準 JSONL 到實驗輸出目錄），精準記錄 step metrics、超參數、最終評測與系統時間，不綁定任何雲端服務。

#### C. 確定性統計與測度計算引擎（寫論文的核心輸入）

使用者強調需要「足夠多的表格、夠完整的測度計算，才能作為寫論文的輸入」。L-Lab 將評測計算拆為純程式管線（Rust 核心計算 + 可插拔遠端評測腳本）：

- **自動多輪彙整**：同一個 `Experiment` 底下的多個 seed 或 K-fold `Run`，由程式自動算出 `Mean ± SD`、`Median [IQR]`、`95% CI`、最佳／最差值，並鎖定精確小數位數與單位（保留尾隨零，絕不由 LLM 重寫數字）。
- **自動統計檢定與對照差值**：指定 Baseline（例如 `E1`）後，自動計算各組 `Δ` 變化量與成對統計檢定（如 paired t-test、Wilcoxon signed-rank、bootstrap CI），標註 `p-value` 與樣本數 `n`。
- **完整表格建構器（Table Composer）**：
  - 支援建立多張不同角度的表格：主效能比較表、Ablation 消融表、跨資料集泛化表、參數量／FLOPs／推論延遲效率表。
  - 尚未跑完或排隊中的實驗組，儲存格強制標記 `?`（待補）；刻意未測試的組合強制標記 `—`（對齊 L-Paper 規則，絕不留空或亂猜）。
  - 支援單鍵複製 LaTeX 表格預覽（預留 `lore-notation` 符號對照檢查）。

#### D. AI 診斷與下一輪迭代

- 實驗完成後，點擊「分析本輪結果」或「交給 L-Council 診斷」：
  - 自動整理「本輪計畫書 ＋ 與 Baseline / 上一輪的 Metrics Delta ＋ 失敗樣本或異常日誌摘要」。
  - 作者確認後的洞見自動寫入 `thoughts[]`（標註對應的 `E#` / `T#`），並可一鍵 **Fork 下一輪實驗**：自動繼承父實驗參數、建立新編號 `E(n+1)`、填入「本輪預計變因（`change`）」、選擇開新 git branch 或 tag，形成完整可回溯的研究樹。

---

## 6. 跨 App 整合契約（嚴守凍結 Schema）

### 6.1 對接 L-Paper（原生 `.lore.json` 與雙向證據反連）

L-Lab 內建的 `.lore.json` 匯出器直接通過 `L-Paper/crates/server/src/record_import.rs` 的全部嚴格檢查：

| 欄位 | L-Lab 對應來源 | 嚴格檢核保證 |
|---|---|---|
| `summary` | Study 研究摘要（匯出前由作者確認） | 非空、2–4 句 |
| `experiments[]` | 勾選納入試論的實驗組，重新依序編號 `E1, E2, ...` | 嚴格連號、標題與結果非空、未完成填 `?`、原數值含正負號與單位、`mode` 驗證合法或 `null` |
| `timeline[]` | 從實驗譜系依時序自動產生 `step: 1, 2, ...`（含失敗嘗試與修正原因） | 連號遞增、`what` 非空，保留真實研究思考軌跡 |
| `thoughts[]` | 作者確認過的每輪反思與診斷決策 | `about` 僅指向有效 `E#` 或 `T#` |
| `tables[]` | Table Composer 產出的多張英文表頭比較表 | `caption` 不重複、每列欄數一致、`from` 均指向合法 `E#` |
| `conflicts[]` | 若 Study 已綁定 L-Paper 論文，匯出前自動比對現有表格數值差異 | 有衝突即明列雙方數值供作者裁決 |

- **前瞻對齊 LP-5（`docs/lore-issues.md`）**：L-Lab 內部同步維護研究使用的公式與符號表（`notation_refs`），當 L-Paper 實作 LP-5 的 `equations[]` 與共享 `notation.json` 時直接無痛輸出。
- **證據直達原始碼**：匯出側掛 metadata 保留 `lore-lb://study/<sid>/exp/<eid>`，讓 L-Paper 的「證據走讀」能一鍵跳回 L-Lab 查看該數字對應的 `git_sha`、完整超參數、原始 log 與統計檢定明細。

### 6.2 對接 L-Chron（全專案與全知識進度掌控中樞）

L-Chron 在 Lore v2 扮演整個研究與學習體系的總進度掌控器（不限實驗，涵蓋 `L-Brain` 知識熟練度、`L-Course` 課程學習、`L-Reader` 文獻進度、`L-Council` 決議轉折、`L-Lab` 實驗推進與 `L-Paper`/`L-Slide` 產出）。L-Lab 直接使用 `commons/crates/lore-chron`（`Store::lock`，L-Chron 不必開著即可寫入，絕不修改凍結的 `types.rs`）：

| 觸發事件 | 寫入 L-Chron 內容 | 說明 |
|---|---|---|
| 建立研究專案 | 選擇綁定既有 L-Chron 專案或建立新專案（可設「投稿截止日」「報告日」錨定日） | 讓前置學習（L-Course／L-Brain／L-Reader）、會議決議（L-Council）、實驗（L-Lab）與論文（L-Paper）共享同一棵進度樹 |
| 實驗完成／破紀錄／重要轉折 | `Entry(origin: App, refs: ["lore-lb://study/<sid>/run/<rid>"], values: { <series_id>: <metric> })` | 支援「自動寫入關鍵節點」或「預覽確認」設定 |
| 主評測指標變化 | 寫入對應 `SeriesDef`（`kind: Number`）與 `Point` | 在 L-Chron 時間軸直接繪出整個研究週期的分數推進趨勢 |
| 跨階段里程碑連動 | 在同一專案整合「知識打底（`brain`/`reader`/L-Course）→ 構想拍板（L-Council）→ 基準與消融實驗（L-Lab）→ 論文撰寫與簡報（L-Paper/L-Slide）」 | 單一儀表板就能看清「知識還缺哪塊、實驗跑完沒、論文趕不趕得上截止日」，並同步進 macOS 提醒事項與 L-Deck |

### 6.3 對接其他 Lore v2 App

| 對象 | 方向 | 整合方式 |
|---|---|---|
| **L-Council** | 雙向 | L-Council 會議決議可一鍵「轉成 L-Lab 計畫書」；L-Lab 實驗結果可一鍵「召開診斷會議」（僅傳送去識別後的計畫、指標摘要與允許上雲的程式碼片段） |
| **L-Echo** | 雙向 | L-Lab 回報前景焦點（`LoreShell.focus`）與目前專案／實驗摘要；作者可對 L-Echo 語音查進度、口述反思寫入當前實驗；並由 L-Echo 管理作者在不同階段對 AI 的語氣與協作偏好微調 |
| **L-Brain** | L-Lab → L-Brain | 實驗中採用的新方法／Loss／指標透過 `lore-cards` 提議進待審區（內容嚴格過濾，不含任何本機/遠端路徑與主機名） |
| **L-Shelf** | 唯讀參照 | 本機資料集或報告檔案可唯讀對應 L-Shelf 紀錄，不重複掃描也不搬移原檔 |
| **L-Slide** | L-Lab → L-Slide | 實驗曲線圖（`lore-plot` 產出）與比較表匯出為素材包，供 L-Slide 快速生成組會週報或論文簡報 |
| **L-Deck** | L-Deck 讀 L-Lab | L-Lab 暴露輕量唯讀端點 `GET /api/deck/summary`（進行中訓練數、GPU 負載摘要、異常告警），供 L-Deck 桌面小工具顯示（L-Lab 未開時安靜隱藏） |

---

## 7. 資料存放、安全邊界與軟體模組架構

### 7.1 三層資料存放（嚴格隔離敏感資訊）

| 存放位置 | 內容 | 版控與同步策略 |
|---|---|---|
| `private/LoreLab/` | 研究專案定義（`studies/<sid>/study.toml`）、計畫書（`plans/`）、實驗紀錄（`experiments.json`、`runs/<rid>.json`）、統計彙整、表格定義、資料集邏輯目錄（`datasets.toml`，**不含真實 IP 與實體路徑**） | 獨立私人 git repo（結構純文字、輕量，方便跨機同步研究脈絡） |
| `~/Library/Application Support/LoreLab/` | 遠端主機連線清單（`hosts.toml`）、資料集各主機實體路徑表（`locations.toml`）、Agent 偵測快取、SQLite 可重建索引、終端與監控日誌（每日輪轉 ≤ 7 天、總容量 ≤ 50 MB） | **純本機，禁止進入任何 git repo**（放置 `.lore-local-only` 防護） |
| `~/.ssh/` 與 macOS Keychain | SSH 私鑰、Passphrase、GitHub OAuth Token、API 金鑰 | 由系統與官方 CLI 保管；程式碼拒絕在任何 git 工作樹內寫入金鑰檔 |

### 7.2 雲端與地端隱私界線（對齊 `docs/paper-lab/README.md`）

- 遠端主機 IP、SSH 帳號、私密資料集原始樣本與本機檔案路徑，**預設不送任何雲端模型**。
- 啟動 AI Agent 或呼叫 LLM 診斷時，明確區分三類資料範圍：`公開規則與程式碼`、`作者核准送出的統計摘要與計畫書`、`僅限本機的實體路徑與環境資訊`（實體路徑僅在本機或受控遠端工作區內展開，診斷送雲時自動改寫為邏輯別名如 `$DATA_TRAIN`）。

### 7.3 Crate 拆分與系統登記清單

```text
L-Lab/
  Cargo.toml
  CLAUDE.md
  crates/
    lb-core/       # 純領域模型：Study/Plan/Dataset/Experiment/Run/Eval、譜系 DAG、統計引擎、.lore.json 驗證與匯出、Host/Agent traits + Fakes
    lb-ssh/        # SSH 連線管理、SFTP、PTY+tmux、硬體探針、rsync --dry-run/sync、SSH Key/Config 精靈
    lb-agent/      # agy / codex / claude 本機與遠端偵測、圖形化認證引導、上下文注入與會話管理
    lb-server/     # Axum HTTP 伺服器（127.0.0.1:7920，桌面隨機埠登記 ports.json）
  apps/desktop/    # Tauri 2 原生 macOS App（多視窗支援、1024×1024 雷射紅 HUD 圖示）
  web/             # 共用外殼 + 總覽/工作台/實驗室/資料集四視圖（CodeMirror 6、xterm.js 尚未加入）
```

**新 App 系統登記清單（實作 Wave 0 時同步更新）**：
1. `commons/crates/lore-home/src/ports.rs`：`app_name("lb") => "L-Lab"`
2. `commons/crates/lore-engines/src/lib.rs`：`link_allowed` 加入 `lore-lb://`
3. `commons/ui/shell.js`：`LoreLinks` 加入 `lb: 7920` 與 URL 對應規則
4. `commons/crates/lore-shell/src/lib.rs`：`APPS` 加入 L-Lab 圖示檢查
5. `L-Echo/crates/server/src/open.rs` 與 `open.toml`：加入可由 L-Echo 開啟的 L-Lab
6. `scripts/install-apps.sh`：加入 `L-Lab` 與 `old_name` 對應 `LoreLab`
7. 根目錄 `CLAUDE.md`、`README.md`、`docs/shell.md` 與 `private-example/LoreLab/`（僅含中性合成範例，例如 `ellrin` 的假資料集與模擬實驗）

---

## 8. 分波實作路線與驗收標準

所有單元測試一律全離線，使用 `lb-core` 的 `FakeHost`、`FakeAgent`、`tempfile::TempDir` 與合成資料，絕不觸碰真實 `private/`、真實 SSH 主機或真實 Keychain。

| 波次 | 範圍 | 完成定義與驗收標準 |
|---|---|---|
| **Wave 0 · 契約與骨架** | `lb-core` 資料模型、實驗譜系、統計計算、`.lore.json` 匯出器、`FakeHost`/`FakeAgent`、App 系統登記與 `private-example/LoreLab/` | 離線單元測試 100% 通過；產出的 `.lore.json` 直接通過 `L-Paper` 的 `record_import::parse` 嚴格驗證 |
| **Wave 1 · 引導精靈與資源總覽** | `lb-ssh` + `lb-agent` 精靈（SSH Key/Config、連線五關體檢、GitHub OAuth/SSH、`agy`/`codex`/`claude` 偵測與登入）＋ Fleet 資源 HUD | 真機完成 1 台 Mac ＋ 1 台遠端 Server ＋ NAS 連線設定（零手改設定檔），GPU/RAM/磁碟讀數正確，無敏感資訊寫入 repo |
| **Wave 2 · 遠端 IDE 工作台** | SFTP 檔案樹、CodeMirror 6 編輯與預覽、SSH+`tmux` 整合終端、Git 側欄、AI Agent 面板（含上下文注入與 Diff 審查） | 遠端開檔編輯、斷網重連 `tmux` 畫面不遺失、Agent 帶入計畫書改碼並於審查後 commit 鎖定 `git_sha` |
| **Wave 3 · 資料集地圖與受控同步** | 跨主機資料集位置登記、專案邏輯路徑綁定、`rsync --dry-run` 預覽同步、快取安全回收 | 驗證遠端原路徑零改動；NAS → Server 同步前正確估算空間與檔案數；未備份於 NAS 的資料禁止一鍵清理 |
| **Wave 4 · 實驗閉環與生態匯流** | 計畫書版控、訓練監控曲線（`lore-plot`）、確定性統計與表格建構器、`.lore.json` 一鍵送 L-Paper、`lore-chron` 時間線／數列／里程碑寫入 | 完整跑完 3 輪以上迭代（含 1 輪失敗與 1 組待補 `?`），L-Paper 零錯誤匯入，L-Chron 自動呈現實驗與論文進度 |
| **Wave 5 · v2 深度連動與視覺驗收** | L-Council 診斷會議、L-Echo 語音與階段微調、L-Deck 桌面 HUD、L-Slide 簡報素材匯出、Tauri 多視窗與 20 套主題驗收 | 通過全家族 UX 減法審查、20 套深淺主題無破版、背景閒置資源佔用趨近於零 |

---

## 9. 動工前需作者確認的設計分岔

1. **遠端輕量偵測方式**：遠端主機探測（GPU、檔案樹、搜尋、log 串流）預設採「純 SSH 指令＋現有系統工具（`nvidia-smi` / `rg` / `tmux` / `rsync` / `python3`）零安裝落地」，還是允許 L-Lab 自動部署一個小型單檔 Rust `lorelab-agent` 到遠端 `~/.local/bin/` 以換取更低延遲？（建議：**Wave 1–2 採零安裝純 SSH，Wave 3+ 視延遲實測決定是否選配單檔 `lorelab-agent`**。）
2. **訓練環境排程器**：遠端伺服器目前主要是獨佔／直接跑 `tmux`，還是部分機器有 Slurm／Docker 容器？是否需要在 Wave 4 內建 Slurm `sbatch`/`squeue` 轉接？
3. **實驗紀錄進 L-Chron 的預設寫入節奏**：偏向「關鍵事件（完成／破新高／匯出論文）自動寫入 `L-Chron`，可隨時在時間軸修改」，還是「每次都先彈預覽卡確認後再寫入」？
