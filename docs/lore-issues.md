# Lore 既有問題清單（2026-12-02 盤點 · 2026-12-03 結案）

本清單於規劃 L-Chron 時盤點並於 2026-12-03 逐項對照實碼與實際資料量（L-Brain 531 張卡、L-Reader 37 篇論文）評估結案：

| 編號 | 項目 | 狀態 | 處置說明 |
|---|---|---|---|
| **A1** | `kb-core` 標籤／領域查詢補索引並改範圍查詢 | **已解決** | 已於 `commons/crates/kb-core/src/index.rs` 加上 `node_tags_tag`、`node_domains_domain` 索引並改用 `>=` / `<` 範圍查詢，同時啟用 WAL 供跨 app 唯讀。 |
| **A7** | `L-Brain` SQLite 索引持久化 | **已解決** | `L-Brain` 桌面與 CLI server 改寫入 `private/KnowledgeBase/index.sqlite`（已加進 `.gitignore`），L-Chron 實機可直接唯讀卡片熟悉度與推薦。 |
| **PR #2** | `L-Deck` chron widget 依賴 L-Chron 開啟且埠號寫死 | **已解決** | 已移除 `L-Deck/desktop/widgets/chron.js`，期限與回顧直接走 macOS 原生「提醒事項」與 L-Deck 既有提醒 widget。 |
| **A2** | `L-Paper` Brain RAG 重讀卡片資料夾 | **已關閉（不處理）** | 531 張卡搭配既有的 `space_stamp` 快取重讀僅數毫秒，待卡片規模破數千張再評估。 |
| **A3** | `lore-catalog` 查詢邏輯散在兩處 | **已關閉（不處理）** | L-Echo（離線查快取）與 L-Shelf（鄰居球）使用情境不同，暫不硬抽共用以免增加耦合。 |
| **A4** | `L-Shelf` 相似度未用上 `finder_tags` | **已關閉（不急）** | 屬進階優化而非錯誤，後續有需要再獨立迭代。 |
| **A5** | 雙語切詞與 `is_cjk` 有多份 | **已關閉（不處理）** | 避免潔癖重構破壞各 app 既有的搜尋微調。 |
| **A6** | 三套標籤格式未正規化 | **已關閉（暫不處理）** | 待跨 app 同標籤連動出現明顯落差時再處理。 |
| **B1** | `L-Reader` 最近開啟紀錄在 `localStorage` | **已關閉（無關）** | 經實查 `lore-chron` 算論文進度讀的是 `reading.json` 與 `paragraphs.json`，與 `localStorage` 無關。 |
| **C1** | `L-Shelf` 未註冊 `lore-ls://` | **已關閉（暫不處理）** | 目前尚無從其他 app 直開 L-Shelf 單檔的需求。 |
| **C2** | 排程有三套做法 | **已關閉（不處理）** | launchd 與桌面 JS 輪詢各對應不同使用情境，無須強行統一。 |
| **C3** | 跨 app 活動紀錄 `lore-activity` | **已關閉（非問題）** | 屬未來新功能提案，不列入既有問題追蹤。 |
| **D1** | 共用 `robots.txt` 抓取政策 | **已關閉（不處理）** | L-Chron 的 `ch-crawl` 已實作 `robots.txt` 與速率限制，其他 app 無定期爬蟲需求。 |
