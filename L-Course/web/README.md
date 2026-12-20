# L-Course 前端審閱版

從[主計劃書的畫面總覽](../l-course-master-plan.html#sec-inv-2)開始。以瀏覽器開啟本機 HTML 即可查閱 16 組畫面、60 種操作狀態，每種都有深淺截圖。截圖和初版選圖留在 docs，遊戲只打包 [9 張貼圖](../docs/art/sources.md)。

## 在瀏覽器操作

需要含 `commons/ui/theme.css` 的 LoreForge 工作樹、Node.js 22.12 以上和 npm。從倉庫根目錄執行以下指令。

```sh
cd L-Course/web
npm ci
npm run dev -- --host 127.0.0.1
```

開啟[數位學院](http://127.0.0.1:5180/)。預設離線示範，不需啟動其他服務。外觀設定可切換共用的 20 套主題。可用瀏覽器的上一頁返回，也可以直接開啟下表的網址片段。

| 模組 | 畫面 | 建議操作 |
|---|---|---|
| M01–02 | `#home`、`#district` | 從首頁查看特區，在公理樹旁開啟教案門禁，切換通過與失敗示例。 |
| M03 | `#map`、`#buildings`、`#street` | 切換時段、供電狀態。塔前點入口或按 E。點「街區漫步」後，點地或用 WASD 移動，走近塔門再按 E。 |
| M04–05 | `#room`、`#console`、`#dialogue` | 依序點讀兩台設備，在操作台檢視工作負載，再和 Echo 核對誰負責排程。試答錯一次，再領取藍圖。 |
| M06 | `#inventory`、`#cabinet`、`#quests`、`#manual`、`#rumor` | 裝備道具，切換大師模式，投入精力骰，查看週月目標。儲存邊註後，嘗試連出三組因果。 |
| M07 | `#analytics` | 查看最弱維度、門檻、練習建議與三軸分布。 |
| M08 | `#drawer`、`#widget` | 切換九種工具預覽，從 380 × 240 小工具查看待修項目。 |
| M09 | `#scholar`、`#inbox`、`#medical` | 回應論點、核對引文、合併與復原修訂。影像練習可切換 ROI 並調整遮罩。 |

## 資料與分工

- 進度、主題、目錄偏好與手冊邊註使用瀏覽器的 localStorage。換瀏覽器或來源不會同步。若想從頭體驗，可用新的無痕視窗。教材自我檢核的答案只保留到關閉閱讀器。
- 以已選定的塔前插畫開場。3D 漫步會另外載入 Three.js 程式化幾何模型，無 WebGL 時仍可從平面入口進入。角色是低多邊形模型。VRM、原生桌面包裝及實機效能驗收仍待處理。
- 教案門禁、終端輸出、Echo 分支和語音逐字稿、進度數值、LEAM、應用程式抽屜、學者文獻、合併與影像評分屬本機示範。沒有執行 shell、開啟麥克風或呼叫模型。詞條及電台可選擇使用瀏覽器的朗讀功能。合成影像只供介面練習。
- 對接 Neon 的入口是「外觀設定 → 使用本機課程目錄 → 讀取本機課程目錄」。Vite 開發伺服器僅將下表中符合白名單的 GET 轉送到 `127.0.0.1:7910`。靜態部署需要同源的服務路由。目錄連線失敗可重試或返回離線學院。
- 前端不送出進度寫入。後端可能在讀取世界時自行更新摘要。隨附測試會攔截 API 並使用合成資料，不會連到後端。正式模型、持久化、SSE、跨應用操作與 M10 數值對帳需要另行整合驗收。

| GET 路徑 | 前端使用範圍 |
|---|---|
| `/api/health`、`/api/world` | 確認服務可用及世界版本，讀取樞紐和特區。 |
| `/api/districts/{id}` | 讀取關卡目錄、建築與 stageId。 |
| `/api/packs/{id}/pack.json`、`stages/{name}.json`、`cards.json` | 在同一課程目錄內讀取清單、課文與手牌，供學習目標、課程對話、概念關聯、程式範例與自我檢核使用。 |

## 重現審閱

在 web 目錄內執行。瀏覽器測試預設使用本機 Google Chrome。已安裝 Playwright Chromium 時可設定 `LC_BROWSER=chromium`。

```sh
npm run build
npm test
npm run test:manual
```

- `npm test` 檢查 dist 內全部 JS 和 CSS 的 gzip 總量、貼圖與單檔上限，再走過兩套主題的瀏覽器流程。設定 `LC_WEBGL=1` 可一併測試進入 3D 漫步。
- `npm run capture` 需要 WebGL 和 cwebp。會從目前的 dist 重製兩套截圖，覆寫 `../docs/art/review/` 的同名圖片。請先建置，重製後再跑 `npm run test:manual`。
- 說明書測試逐張解碼、核對狀態按鈕和縮圖跳轉，並抽查 390 px 窄版。桌面是遊戲主要驗收尺寸，尚未完成全套手機與真人可用性測試。
- [執行階段第三方授權](public/THIRD-PARTY-NOTICES.txt)隨建置一同發佈。首版圖示與美術來源另見[初稿紀錄](../docs/design/art-v1.md)。
