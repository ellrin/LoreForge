# L-Course 前後端交接日誌（HANDOFF）

> 本檔案為後端（Rust `L-Course/crates/**`）與前端＋美術（Astra 6.3 `L-Course/web/**` & `L-Course/docs/art/**`）唯一狀態同步介面。
> 雙方完全物理隔離，不互踩檔案；如需新增 API 欄位，請登記於 `L-Course/contracts/CONTRACT_REQUEST.md`。

## 目前狀態（2026-12-22）

先看這三份，下面的舊紀錄只當歷史：
- [`docs/testing.md`](docs/testing.md)：測過什麼、怎麼跑、還沒測什麼、踩過的坑。**改之前先看，不要重測已經測過的。**
- `contracts/openapi.yaml`、`contracts/types.ts`：和伺服器現在的路由、指令一致。
- `README.md`：功能與資料放在哪裡。

原則：複習日期只由 L-Brain 決定；畫面上的數字只從 `PlayerState.learning` 算，沒有資料就留白；
所有 3D 場景共用 `web/src/modular/stage.ts`（光、反射、自動降畫質）、`skins.ts`（材質）、`look.ts`（每門課的外觀）。

## 物理隔離邊界（已嚴格遵守）
- **後端獨家領地**：`Cargo.toml`, `CLAUDE.md`, `crates/**`, `contracts/**`, `packs/**`, `scripts/**`, `HANDOFF.md`, `private-example/LoreCourse/**`, `commons/crates/{lore-engines,lore-research}`, `L-Deck/desktop/widgets/course.js`
- **前端＋美術獨家領地（後端零觸碰）**：`l-course-master-plan.html`, `docs/art/**`, `web/**`

## 給 Astra 6.3 的即時就緒資訊
- **後端啟動（Mock 模式，免任何外部相依）**：
  ```sh
  cd L-Course && cargo run --offline -p crs-server -- --mock --port 7910
  ```
- **後端啟動（Live 模式，讀 `private/LoreCourse/packs/`，沒有才用 `L-Course/packs/` 的三關範例＋白名單 CLI＋本地存檔）**：
  ```sh
  cd L-Course && cargo run --offline -p crs-server -- --port 7910
  ```
- **凍結契約路徑（唯讀引用）**：
  - `L-Course/contracts/types.ts`（完整 TypeScript 型別，與 Rust `crs-core::schema` 100% 同步）
  - `L-Course/contracts/openapi.yaml`（全部 REST + SSE 端點）
  - `L-Course/contracts/fixtures/`（`world-response.json`、`scholar-reply.json` 離線樣本）
- **真實課程包供應**：`GET /api/districts/k8s-campaign`（範例：3 棟建築 / 35 詞條）、`GET /api/packs/*`（`Cache-Control: no-cache`）。

## 已完成後端里程碑與實測驗收紀錄（2026-12-20）

1. **M1–M3 基礎骨架、凍結契約、原子儲存與衛生腳本**
   - 建立 `L-Course/` Cargo Workspace（`crs-core`, `crs-server`, `crs-cli`）、`private-example/LoreCourse/`、`scripts/hygiene-check.sh`、`LogRotator`（50 MiB / 7 天上限）、`<4KB` `summary.json` 生成器與樂觀鎖原子寫檔。
2. **M4 12 道公理 DAG 門禁、KubeRay 24 關無痛移植與白名單 CLI**
   - `L-Course/packs/` 只放一門三關的範例課；作者自己的完整課程在 `private/LoreCourse/packs/`（有就優先使用）。
   - `crs-cli validate` 實測結果：
     - `k8s-campaign`（14 建築、107 詞條）：**12 道門禁 PASS（0 訊息）**
     - `kuberay-campaign`（10 建築、51 詞條）：**12 道門禁 PASS（0 訊息）**
     - `_template`（1 建築、11 詞條）：**12 道門禁 PASS（0 訊息）**
   - `exec_whitelist` 靜態白名單執行器驗證拒絕所有 shell 注入字元（403）並成功安全執行 `rustc-version`。
3. **M5 受限分支地端 NPC 對話引擎＋防幻覺引文守門員**
   - 實作確定性有限分支分類器、固定教材／道具真相鎖定、2.5s 硬逾時降級靜態台詞、`[[cite:chunk_id]]` 白名單驗證與 `L-Reader` 精準跳頁連結（`http://127.0.0.1:7890/open?sha=&page=`）、論文辯論 Actor/Judge 護盾計算。
4. **M6 LEAM 五維科學評測與 FSRS-5 側掛**
   - 實作 FSRS-5 DSR、防刷水題遞減曲線（`R > 0.95 ⇒ 0 XP`）、CGC 概念圖計分、4 參數 BKT、雙軌 Skill Elo 與五維短板木桶門檻（AND 邏輯），通過 **5,000 次極端對抗輸入轟炸（0 NaN / 0 越界）**。
5. **M7 LoreForge 全生態系 Tier-1 橋接與 L-Deck 小工具**
   - `bridge.rs` 實作 `lore-chron` 凍結契約直寫（`Store::lock` + `Origin::App`）、`kb-core` 雙向 `external` 綁定＋`via: "lorecourse"` 複習回寫、`L-Paper` 雙向寫書預填 API。
   - 於 `commons/crates/lore-engines` 註冊 `lore-crs://`；於 `L-Deck/desktop/widgets/course.js` 新增桌面提醒小工具。
6. **M8 `lore-research` 2026 升級、雙語混合 RAG 與 Pending Inbox Undo**
   - `commons/crates/lore-research` 新增 OpenAlex 2026 Bearer API Key、`/authors` 消歧、Top-10 Cited/Recent 查詢、S2 兩階段 Batch、`unpaywall.rs` 與 `europe_pmc.rs`（21/21 測試通過）。
   - `scholar_rag.rs` 實作 `rusqlite` WAL + 雙 FTS5（`porter unicode61` + CJK `trigram`）+ `i8` 量化餘弦向量 RRF 檢索；`evolution.rs` 實作 Pending Inbox 12 門禁驗收、原子合併與位元級 Undo。
7. **M10 跨模組 5 條 E2E 數值守恆對帳**
   - `crs-server/tests/e2e_reconciliation.rs` 驗證 5 條跨模組端對端數值守恆全部 PASS。

## 待使用者回來執行事項
- 因沙盒保護 `.git/index.lock` 與外網權限，已備妥 6 筆獨立小步提交腳本：
  - 檢查 `L-Course/scripts/commit-milestones.sh` 後執行即可依里程碑分成 6 筆乾淨 commit，再執行 `git push`（**完全不動 Astra 6.3 檔案及其他 App 既有異動**）。
- 後續可填入 OpenAlex / Semantic Scholar API Keys 至 macOS Keychain 並測試連網抓真實論文與 MedGemma GGUF 權重。
