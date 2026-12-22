# private-example

`private/` 的公開範本。`private/` 放你自己的一切，不進公開 repo。

```sh
scripts/setup.sh           # 一次設定好（可重跑，不覆蓋任何檔案）
scripts/sync.sh            # 備份 private/ 到你的私人 repo
scripts/sync.sh --status   # 只看狀態
```

| 資料夾 | 是什麼 | 你會改的 |
|---|---|---|
| `shared/` | 所有 App 共用 | `profile.toml`、`deny-words.txt`、`fonts.toml`、`zhtw-words.txt` |
| `KnowledgeBase/` | L-Brain 知識卡與學習狀態 | `space.toml`、`kinds.toml`、`tags.json`、卡片 |
| `PaperComposer/` | L-Paper 寫作資料庫與論文 | `profile/`、`publishers/`、`papers/`、`style/` |
| `SlideComposer/` | L-Slide 簡報 | `styles/`、版面、`decks/` |
| `LoreReader/` | L-Reader 筆記與引用句（PDF 不放這裡） | `ignore-words.txt` |
| `LoreEcho/` | L-Echo 人物與設定 | `characters/` |
| `LoreCouncil/` | L-Council 角色與會議 | `roles/` |
| `LoreCourse/` | L-Course 課程與進度 | `world.json`、`characters/` |
| `LoreChron/` | L-Chron 紀錄設定 | `chron.toml` |

- App 第一次啟動時，沒有的 `private/<App>/` 會從這裡複製一份，之後只讀寫 `private/`。沒有程式會寫進 `private-example/`。
- `shared/` 不整個複製：沒改過的檔案直接讀這裡的。要改哪個，就複製到 `private/shared/` 再改。
- `private/` 可以是一個私人 repo（`setup.sh` 建的），也可以每個資料夾各自一個；`sync.sh` 兩種都認得。
- 換電腦：先 `git clone <你的私人 repo> private`，再跑 `scripts/setup.sh`。
- 這裡絕對不放：金鑰、密碼、token、地端模型、真實的論文、簡報、知識卡、個人字詞。

範例使用者只有 `ellrin` 和 `daidai`。
