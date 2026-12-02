# L-Deck 的 chron widget：L-Chron 沒開就沒有資料（待處理）

記錄日期：2026-12-02。建在 L-Chron 分支之上；這裡只記問題與選項，不改程式。

## 問題

`L-Deck/desktop/widgets/chron.js` 向 L-Chron 的伺服器要 `GET /api/today`。所以 L-Chron 沒開的時候，widget 只能顯示「L-Chron 未開啟」。

這違反 LoreForge 的原則：app 的前端和資料分離，任何 app 不必等另一個 app 開著，就能讀它的資料。L-Chron 的資料層已經搬到 `commons/crates/lore-chron`（和 L-Brain 的 `kb-core` 同一個角色），但 L-Deck 是 Swift，不能直接用 Rust crate。

連帶的小問題：

- widget 找不到 L-Chron 的埠：L-Deck 的 Swift 端沒有讀 `ports.json` 的介面，目前退回寫死的 `http://127.0.0.1:7710`（佔位值）。
- 要跨來源請求時，伺服器還得允許 L-Deck 的 WKWebView 來源（CORS）。

改成直接讀資料後，這兩點都不需要了。

## 選項

1. **L-Deck 執行 CLI 讀資料**：新增 `lorechron-cli today --json`。它直接用 `lore_chron::today::summary` 讀資料，不需要 L-Chron 開著。
   - L-Deck 的 Swift 端多一個橋接呼叫來執行它，比照 `GitSummary.swift` 執行外部程式的做法。
   - widget 改呼叫這個橋接，不再用 HTTP。
   - 好處：資料一致、即時；L-Chron 開不開都一樣。
2. **拿掉這個 widget**：期限與回顧已經寫進 macOS「提醒事項」的「L-Chron」清單，L-Deck 原有的提醒 widget（EventKit 雙向同步）本來就會顯示。
   - 好處：少一套程式。
   - 代價：看不到「落後」這類進度狀態，只看得到提醒。
3. **兩者並用**：提醒交給「提醒事項」；widget 改用選項 1，只顯示進度（落後、快到期、今天記了幾筆）。

## 相關檔案

- `L-Deck/desktop/widgets/chron.js`
- `L-Deck/Sources/DeckController.swift`（橋接呼叫的位置）
- `L-Deck/Sources/GitSummary.swift`（執行外部程式的範例）
- `L-Chron/crates/cli/src/main.rs`
- `commons/crates/lore-chron/src/today.rs`
