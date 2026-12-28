# L-Lab — 個人化遠端實驗 IDE 與學術實驗控管平台（LoreLab）

LoreForge 第 11 位成員：統一管理本機 Mac、遠端 GPU 伺服器與 NAS 資料集，提供引導式圖形設定精靈（SSH / GitHub / `agy` / `codex` / `claude`）、單頁研究（區塊、檔案樹、程式碼、Agent 與終端機）、非破壞性資料集地圖、多輪實驗譜系、確定性統計評測與 L-Paper `.lore.json`／L-Chron 原生連動。

- **資料識別碼**：`LoreLab`（`private/LoreLab/`、`~/Library/Application Support/LoreLab/`、環境變數前綴 `LORELAB_`）
- **短代號 / 開發埠 / Scheme**：`lb` / `http://127.0.0.1:7920` / `lore-lb://`
- **設計文件**：`../docs/l-lab.md`；**UX 憲章**：`UX_CONSTITUTION.md`

## Crate 分工

- `crates/lb-core`：純領域模型、三層隱私儲存（`private/LoreLab/` + 純本機 `Application Support/LoreLab/`）、確定性統計計算（Mean ± SD、95% CI、paired t-test / Wilcoxon）、嚴格 `.lore.json` 匯出與驗證器、`lore-chron` 凍結契約直寫橋接、以及 `HostBackend` / `AgentBackend` trait 與 `Fake` 實作（全離線測試）。
- `crates/lb-ssh`：零安裝純 SSH + 系統工具實作（本機 Mac 探針、遠端 `nvidia-smi`/RAM/Disk/`tmux` 探針、五關連線體檢、SSH 金鑰與 `config.d/lorelab.conf` 精靈、檔案瀏覽與搜尋、`rsync --dry-run`/sync 預覽、持久終端工作階段）。
- `crates/lb-agent`：`agy`、`codex`、`claude` 與 GitHub 偵測與圖形引導登入、情境自動注入（計畫書＋目標主機資料路徑＋前輪摘要）與 Diff 審查閘門。
- `crates/lb-server`：本地 `127.0.0.1:7920`（桌面版隨機埠登記 `ports.json`）Axum HTTP + SSE 伺服器，支援 `--mock` 模式（使用合成資料與假主機／假 Agent，不碰真實環境）。
- `apps/desktop`：Tauri 2 原生 macOS 桌面殼層（1024×1024 透明圓角雷射紅 `#FF3358` HUD 圖示）。

## 研究頁（`web/study.js`）

- `web/study.js`：總覽的區塊、左欄檔案樹、右側程式碼、下方 Agent 與終端機；其餘畫面在 `web/app.js`。
- 區塊是資料（`Block`，`blocks.json`），頁面只認得少數幾種 `kind`，其他一律當欄位畫；新增欄位放 `extra` 不會掉。
- 路由各自一檔：`chat.rs`（跨 CLI 對話、理由進時間軸）、`clis.rs`、`term.rs`、`results.rs`、`council.rs`；共用形狀在 `lb-core/src/remote.rs`。
- 終端機、安裝、對話只准 L-Lab 自己的頁面呼叫（`cors::own_page`）。
- agent 寫的區塊一律 `draft`，作者確認過的內容不得覆蓋；沒有理由就留空，不得代寫。

## 安全與測試鐵則

- **秘密絕不進 Repo**：私鑰僅存 `~/.ssh/`（權限 `0600`）；主機 IP 與實體遠端路徑只存本機 `Application Support/LoreLab/`（附 `.lore-local-only` 防護），絕不寫入 `private/LoreLab/` 或公開樹。
- **不動遠端原檔**：資料集位置地圖為唯讀紀錄；NAS 主檔預設鎖定不可刪除；同步必先 `--dry-run` 預覽並經確認。
- **全離線測試**：所有 `cargo test --offline` 一律使用 `tempfile::TempDir`、合成資料（`ellrin`、`daidai`）與 `FakeHostBackend`／`FakeAgentBackend`，絕不碰真實 `private/`、真實 SSH 或 Keychain。

## 常用指令

```sh
cargo test --offline                              # 執行全部離線單元與整合測試
cargo run --offline -p lb-server -- --mock        # 啟動合成資料模擬伺服器（http://127.0.0.1:7920）
cargo run --offline -p lb-server                  # 啟動本機正式伺服器（http://127.0.0.1:7920）
```
