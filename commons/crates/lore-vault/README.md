# lore-vault

LoreForge 的本機文件庫與三層自動歸檔引擎，由 L-Paper（LaTeX／Word／TXT）、L-Slide（簡報 `.pptx`）與後續 App 共用。

文件庫預設位在 `~/Documents/Lore`（可由 `LORE_VAULT_HOME` 或 `private/shared/vault.toml` 覆寫），且必須位在 LoreForge 專案、已綁定遠端的 Git 儲存庫與雲端同步目錄（iCloud／CloudStorage）之外，根目錄放置 `.lore-local-only` 標記以防誤同步。

```
~/Documents/Lore/
  .lore-local-only              本機專用標記（禁止 git 同步）
  .lore-vault/
    taxonomy.toml               受控的第一層分類（L1）與別名對照表
    index.json                  中央文件索引（標題、三層分類、標籤、釘選、sha256）
    moves.jsonl                 搬移與歸檔紀錄（支援一鍵復原）
  _drafts/<format>/             新文件的草稿暫存區（首次歸檔前）
  _inbox/                       離線且規則無法判斷時的收件匣
  <L1>/<L2>/<L3>/               三層收斂資料夾樹（單檔或 LaTeX 專案資料夾）
```

## 設定與安全檢查（`lore_vault::config`）

設定檔在 `private/shared/vault.toml`：

```toml
root = "~/Documents/Lore"       # 可省略，預設 <文件>/Lore
date_prefix = true              # 檔名自動加上 YYYY-MM-DD_ 前綴
auto_organize_min_chars = 20    # 草稿字數達門檻才在存檔時自動歸檔
```

| API | 用途 |
|---|---|
| `config::resolve_root(home)` | 依 `LORE_VAULT_HOME` → `vault.toml` → `<文件>/Lore` 決定根目錄 |
| `config::load_config(home)` | 讀取 `private/shared/vault.toml`（缺檔或格式錯誤時回傳預設值） |
| `config::expand_tilde(raw)` | 展開開頭的 `~` 與 `~/` |
| `config::validate_root(root, loreforge)` | 拒絕設在 LoreForge 內、iCloud／CloudStorage 內、或有 `[remote "` 的 Git repo 內 |
| `config::is_in_drafts(root, path)`、`is_in_vault(root, path)` | 判斷路徑是否位於 `_drafts/` 或整個文件庫內 |

## 分類樹與掃描（`lore_vault::taxonomy`）

預設 L1 分類：`論文`、`閱讀筆記`、`簡報`、`寫書`、`計畫書`、`工作文件`、`隨筆筆記`。

| API | 用途 |
|---|---|
| `Taxonomy::load(root)`、`save(root)` | 讀寫 `.lore-vault/taxonomy.toml`（原子寫入） |
| `Taxonomy::resolve_l1(raw)` | 依精確比對、不分大小寫與別名表正規化第一層分類 |
| `taxonomy::scan_tree(root, index)` | 掃描三層資料夾（略過 `.` 與 `_` 開頭目錄），計算檔案數與前 8 個常用標籤 |

## 索引與搬移紀錄（`lore_vault::index`）

| API | 用途 |
|---|---|
| `VaultIndex::load(root)`、`save(root)` | 讀寫 `.lore-vault/index.json`（原子寫入） |
| `find_by_path`、`find_by_id`、`upsert`、`remove_by_path` | 依路徑或 id 查詢、新增／更新、移除文件條目 |
| `VaultIndex::known_tags(limit)` | 依出現次數由高到低（同次按字典序）列出已知標籤 |
| `append_move`、`read_moves`、`mark_move_undone` | 讀寫 `.lore-vault/moves.jsonl` |

## 檔案操作與復原（`lore_vault::ops`）

| API | 用途 |
|---|---|
| `ops::ensure_vault(root, loreforge)` | 驗證安全並建立根目錄、`.lore-vault/`、`_drafts/`、`.lore-local-only` 與預設 `taxonomy.toml` |
| `ops::draft_path(root, format, ext)` | 在 `_drafts/<format>/` 配置不撞名的草稿路徑（LaTeX 為資料夾，其餘為單檔） |
| `ops::apply_plan(root, src, format, title, plan, date_prefix)` | 建立缺少的三層目錄、避撞名搬移（支援單檔與 LaTeX 資料夾、跨裝置複製驗證）、更新索引並寫入搬移紀錄 |
| `ops::update_metadata(root, path, format, title, tags, pinned)` | 不搬移檔案，直接更新或補登 `index.json` 中繼資料 |
| `ops::undo_move(root, move_id)` | 將檔案或資料夾搬回原位、清除該次新建的空資料夾、還原索引並標記紀錄已復原 |

## 自動歸檔規劃（`lore_vault::organize`）

負責產生 LLM 提示詞（`build_prompt`）、解析回覆（`parse_llm_plan`）、離線規則備援（`fallback_plan`）、收斂至既有三層目錄（`converge_plan`）與安全命名（`sanitize_segment`、`resolve_free_target`）。
