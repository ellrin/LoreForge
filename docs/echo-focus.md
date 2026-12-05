# L-Echo 跟著前景的 App（echo-focus）

L-Echo 是所有 Lore App 跟語言模型之間的媒介。它可以單獨使用。其他 Lore App 開著時，L-Echo 會有那個 App 的專屬功能，而且跟著作者最後點的那個 App 走：開兩個 App，點哪個，專屬功能就是哪個的。大型的端到端工作（一鍵做簡報、寫 review）留在各 App 裡，小的模型工作（翻譯、聊內容、摘要、解釋）直接跟 L-Echo 說。

## 誰做什麼

| 誰 | 做什麼 |
|---|---|
| App 的頁面（`commons/ui/focus.js`，`LoreShell.mount` 自動啟動，L-Echo 自己除外） | 視窗到前景時告訴自己的伺服器：開著的文件、作者在文件的哪裡、主要區與 L-Echo 可以待的區域 |
| App 的伺服器（`lore_shell::focus`） | 加上這個 App 提供的功能，轉告已經在跑的 L-Echo（不會為此把 L-Echo 開起來） |
| L-Echo 的伺服器（`L-Echo/crates/server/src/focus.rs`） | 記住最新的回報＝前景的 App；那個 App 關了就忘掉；視窗不蓋住主要區 |
| L-Echo 的頁面（`L-Echo/web/infront.js`） | 對話框顯示 App 名稱、文件標題與每個功能一顆按鈕 |

L-Echo 自己的視窗不回報，所以點 L-Echo 不會改變前景的 App。

## 兩種功能

- **Talk**：L-Echo 呼叫模型。它向 App 要一份 brief（回答的規則、內容、App 自己先前的問答），用 L-Echo 選的模型和聲音回答，回答完把這一輪交還給 App 保存。App 的規則取代 L-Echo 平常「一到三句」的規則。
- **Mode**：App 已經有的交接方式（反白、簡報的某一頁）。L-Echo 請 App 的頁面開始它。

標成 `typed` 的 Talk 功能是「打字預設去的地方」：它的按鈕按下時，作者打的或講的每一句都是在問這個文件；按起來 L-Echo 就恢復自己聊天。

## 目前各 App

| App | 功能 |
|---|---|
| L-Reader | 問問題（預設）、翻譯、解釋、摘要。讀的是反白的文字，沒有反白就讀作者所在的段落，再沒有就讀畫面上那一頁。每一輪存在這篇論文的 `chat.json`（06 問這篇看得到）。 |
| L-Slide | 改這頁（把目前這一頁交給 L-Echo 的頁面修改）。 |
| L-Paper、L-Brain、L-Shelf | 只回報自己在前景，還沒有專屬功能。 |

## 從 L-Echo 打開其他 App

跟 L-Echo 說「我想改一下論文」，它會問要不要開 L-Paper，說「好」或按「開啟」才會開。開起來之後那個 App 到前景，L-Echo 就照上面的方式跟著它。

- 哪句話對應哪個 App 由程式判斷：講出 App 名稱，或那個 App 的動詞出現在它的東西前面（「改…論文」）。字詞表是 `L-Echo/crates/server/open.toml`，作者自己的說法加在 `private/LoreEcho/open.toml`（同格式，只加不蓋）。
- 問句由模型用角色的口氣說，App 名稱和文件標題由程式檢查，少了就換成固定的「要開 L-Paper 嗎？」。沒有模型時也是這句。
- 句子裡講到某一份文件（標題或檔名的字），直接開到那一份，好幾份就列出來選：L-Paper 的論文、L-Slide 的簡報、L-Reader 的論文。清單向那個 App 要，App 沒開時先在背景叫起來。「讀…論文」是 L-Reader，其他講論文的是 L-Paper。L-Chron 認專案名稱，直接開到那個專案，而且先照今天的進度回答再問。其他 App 開到它平常的開始畫面。
- 不講 App 也可以：「幫我打開 xxx 檔案」會拿 xxx 去對 L-Paper、L-Slide、L-Reader 三份清單，哪個 App 有就問要不要用它開。句子裡有「檔案」才會為了查清單把沒開的 App 在背景叫起來，沒有就只問正在跑的。三個 App 都沒有的檔案，去 L-Shelf 的檔案目錄找（L-Shelf 開著就問它，沒開就直接讀目錄，不會把它叫起來）：tex、Word、txt 用 L-Paper 開，pptx 由 L-Slide 匯入成一份簡報，pdf 由 L-Reader 收進書庫，都是說「好」之後才做。這些檔名不經過任何模型，問句是固定的。
- 正按著前景 App 的專屬功能時（L-Reader 的問問題），要講出 App 名稱才會問，這一輪不交給那個 App。
- 已經在前景的 App 不再問，除非句子指到某一份文件。
- 可以開的是 L-Paper、L-Slide、L-Reader、L-Brain、L-Shelf、L-Chron。不記錄開過什麼。

## 視窗不蓋住主要區

頁面回報兩個螢幕上的矩形：`clear`（作者在讀或在改的主要區）和 `room`（L-Echo 可以待的側邊區）。App 用 `LoreShell.focus({ area })` 指定；沒指定時，視窗右邊一條（最多 360 點或三成寬）是 `room`。L-Echo 打開著、或正要打開時，如果會蓋到 `clear`，就移進 `room`、縮成它的寬度（不小於 300 點）。作者自己放在主要區以外的視窗不會被移動。

頁面自己帶過去的反白（不是作者按「交給 L-Echo」）是安靜的：L-Echo 視窗開著時顯示它，但不會為它打開、浮上來或搶走鍵盤焦點。

## 接口

型別與路由表在 `commons/crates/lore-shell/src/focus.rs` 的開頭。App 掛上去只要一行：

```rust
.merge(lore_shell::focus::router(Focus::new("lr", "L-Reader").with_host(host)))
```

頁面：

```js
LoreShell.focus({
  doc: () => ({ doc, title, state }),
  area: () => ({ clear: el, room: el }),
  acts: { page: () => {…} },
  onTurn: () => {…},
});
LoreShell.focus.now();
```

## 還沒做

- 從 L-Echo 打開 App：真的把 App 開起來、匯入 pptx 和 pdf 還沒在真機上驗證。

- L-Paper、L-Brain、L-Shelf 的專屬功能。
- L-Reader 的翻譯方向（中→英、日文）：現在按「翻譯」是翻成繁體中文，其他方向要用打字說。
- L-Reader 自己的翻譯小窗（T）還在，尚未改成走 L-Echo。06 那一格已改成「問答紀錄」，沒有自己的輸入框；選取後的 A、段落的「這段我卡住了」與卡住點選單都是交給 L-Echo。
- 翻譯、解釋、摘要的問答也存進 `chat.json`，之後問問題時會一起帶進先前的問答。
- L-Brain、L-Shelf 的隔離伺服器還會找真的 L-Echo。
- 真機上還沒驗證：多螢幕時的視窗座標、視窗到前景的事件在每個 App 都會觸發。
