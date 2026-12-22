# L-Course — 數位知識學院（LoreCourse）

LoreForge 第 10 位成員：專職知識學習系統、3D 數位學院、受限分支地端 NPC、LEAM 五維科學評測與跨領域課程擴充。

- **資料識別碼**：`LoreCourse`（`private/LoreCourse/`、`~/Library/Application Support/LoreCourse/`）
- **短代號 / 開發埠 / Scheme**：`crs` / `http://127.0.0.1:7910` / `lore-crs://`
- **主視覺色**：電光萊姆綠 `#A3FF12`（1024×1024 透明圓角數位學院 HUD 圖示位於 `apps/desktop/icons/`）

- **課程內容**：`packs/` 只放一門三關的範例（公開）；作者的完整課程在 `private/LoreCourse/packs/`，有就優先使用，絕不放進 repo。
  介面用到的課程文字也在同一處的 `campus.json`，不寫死在程式裡。

改畫面前先讀 [`docs/uiux-tuning.md`](docs/uiux-tuning.md)（細修實例與檢查清單）。
先讀 [`docs/testing.md`](docs/testing.md)（測過什麼、怎麼跑、還沒測什麼）；測了新的就更新它，不要重測已經測過的。

## 協作分工與 UX 零容忍守則

- **系統架構、200 積木引擎、UX、前後端實作與計畫書**：由主責工程 Agent 統一維護（`Cargo.toml`, `CLAUDE.md`, `UX_CONSTITUTION.md`, `l-course-master-plan.html`, `crates/**`, `contracts/**`, `packs/**`, `web/**`, `scripts/**`, `HANDOFF.md`, `private-example/LoreCourse/**`）。
- **純美術素材畫師（Art Asset Illustrator）**：僅依規格卡產出 `docs/art/assets/{textures,items,emblems,overlays,skies,outfits}/` 共 64 張永久複用獨立素材，不修改程式碼、計畫書或 Git 狀態。
- **UX 憲章強制閘門**：所有 UI 與 3D 互動交付前，必通過 `UX_CONSTITUTION.md`（UX-01–UX-10 一票否決條款）及三位獨立審查官（`ux-focus-hawk`、`ux-clarity-auditor`、`ux-flow-tester`）交叉驗收。
- **契約單一真相**：`contracts/`（OpenAPI + TypeScript 型別 + JSON Schema + Mock Fixtures）與 `crs-core::schema` / `crs-core::modular_world` 嚴格同步。

## 既有 LoreForge 凍結 Schema 守則

- `kb-core`（L-Brain）：不改寫其 `Intervals` 狀態機；用 `Node.external: [{ app: "lorecourse", key }]` 綁定並以 `via: "lorecourse"` 寫入標準 `Outcome`。
- `lore-chron`（L-Chron）：不修改凍結的 `types.rs` / `Progress` enum；經 `Store::lock` 寫入 `Entry(origin: App, refs: ["lore-crs://..."])`、`SeriesDef` 與 `Milestone`。
- `lore-know`（L-Brain Hub）：以 `Source::lore("crs")` 提交合法 `format` 至 `inbox`，未經確認不直接覆寫。
- `lore-characters`（L-Echo / L-Council）：嚴守 `character.toml` 欄位與 `Profile::clean()` 字數上限；學術論文人格設定置於同目錄側掛檔 `scholar-npc.toml`。

## 開發、測試與衛生規範

- 啟動 Mock 伺服器（解鎖前端零等待開發）：`cargo run -p crs-server -- --mock --port 7910`（資料寫在系統暫存資料夾，不碰 `private/`）
- 執行後端測試：`cargo test --offline`（全部測試限用 `tempfile::TempDir` 與合成資料 `ellrin`/`daidai`，絕不讀寫真實 `private/`）
- 日誌輪轉上限：每日輪轉、保留 ≤ 7 天、總容量 ≤ 50 MB（寫於 OS 快取目錄，絕不進 repo）
- 前端檢查：`cd web && npm run build && npm test`（在完整的 app 與暫存資料上跑；設定見 `web/scripts/app.mjs`）
- 收尾衛生檢查：`sh scripts/hygiene-check.sh`
