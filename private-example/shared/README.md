# shared（所有 App 共用的私人設定，起始範本）

`scripts/setup.sh` 會寫好 `private/shared/` 的 `profile.toml` 和 `deny-words.txt`；其他要改哪個，就複製過去再改。

```
profile.toml     你是誰（id、name），field = 你的領域與程度（名詞分類判斷「基礎」用），
                 chinese = 模型回覆的中文要不要轉成繁體與台灣用詞
fonts.toml       介面字型、[deck] 論文報告簡報的字型
deny-words.txt   commit 前擋下的字
zhtw-words.txt   我的用詞對照：模型回覆轉繁體、台灣用詞時自己的詞（profile.toml 的
                 chinese = "taiwan" 開啟；轉換在本機做）
my-vocab.json    我的詞彙：自己論文裡的詞與詞組（L-Reader 標「我的論文」時建立；
                 每個詞記下來源：論文 sha256，或 import:<名稱> 的匯入清單），之後
                 L-Slide、L-Paper 也會讀；這些詞在 L-Reader 算「記得」
polish/liked.jsonl  語調庫：潤飾時按 👍 的改寫，一行一筆 {before, after, instruction, app, time}；
                 App 自己建立，之後潤飾拿最像的幾筆當範例（這裡不放範例）
```
