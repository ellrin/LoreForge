# commons

各個 App（L-Paper、JELearner、L-Brain、L-Slide、L-Deck 小工具，以及之後的新 App）共用的 Rust 模組與網頁元件。每個模組都不知道任何 App 的存在，App 以路徑依賴引用（從 App 的 `public/` 工作區：`../commons/crates/<name>`）。

整體設計見 `../private/shared/docs/ecosystem-design.md`（作者的私人筆記）。

## 模組

| crate | 用途 |
|---|---|
| `lore-upscale` | 畫質提升：Real-ESRGAN ncnn-vulkan（BSD-3）子程序、進度與取消、第一次由作者按下載（官方 release、SHA-256 釘住）、執行時佔共用執行環境的位子（本機語言模型讓位） |
| `lore-llm` | LLM 抽象：Claude API（串流、web search、看圖）、Claude Code 訂閱、llama-server／OpenAI 相容端點、Mock；模型清單、地端模型、依任務選模型（`tasks.toml`）、Keychain 金鑰 |
| `lore-secrets` | 金鑰存在系統鑰匙圈（鑰匙圈不能用時才存成只有自己可讀的檔案，且絕不寫進 git repository） |
| `lore-home` | LoreForge 的私人資料位置：`private/<App>`（從 `private-example/` 建立）、共用個人設定 `private/shared`（profile、fonts…） |
| `lore-gitsync` | git 同步：只 fast-forward、絕不 force push、commit 前掃描金鑰、家人模式（只提交指定路徑） |
| `lore-store` | 資料分層與 space（個人／家庭）、內容定址圖片（iCloud Drive 或 git） |
| `kb-core` | 知識庫核心：知識卡、連結、標籤、每人學習狀態、索引、術語掃描 |
| `lore-notation` | 對照表：符號／方程式／圖／表／縮寫的登記、巨集、插入與校對 |
| `lore-ooxml` | PPTX 無損讀寫、風格範本、進場動畫、風格包 |
| `lore-math` | LaTeX ↔ OMML（以 pandoc 為旁掛程式） |
| `lore-fonts` | 字型代替：文件指定的字型在這台電腦變成什麼（作者規則 → 字寬相同的開源字 → 分類預設），掃描系統與 `private/shared/fonts/` 的字型，產生私人字型的 `@font-face` |
| `lore-canvas` | 簡報畫布：場景模型、標籤字型規則、可復原操作、漸進揭露、PPTX ↔ 畫布 |
| `lore-docsrc` | 論文素材擷取：從 arXiv LaTeX 或 PDF 找出圖、表、方程式並裁切 |
| `lore-flow` | 流程圖與時間軸：DSL/L1 → 佈局 → 畫布物件、共用編輯器 `ui/flow/` 與 `/flow` 路由（見 `../docs/flow-figures.md`） |
| `lore-plot` | 結果圖表與動態方程式：figure spec、資料匯入、風格預設、匯出、`plot-propose`、`/plot` 路由（見 `../docs/plot.md`） |
| `lore-icons` | 開源圖示庫（`commons/icons/`：Tabler Icons + Health Icons）：整詞搜尋、轉 `lore-canvas` 形狀（見 `../docs/icons.md`） |
| `lore-know` | L-Brain 知識 Hub：各 App manifest 類別、`formats`、store、`flowknow`（見 `../docs/brain-hub.md`） |
| `lore-engines` | 共用模型設定：`/api/engines`（Claude / local / agy 清單、六大用途路由、覆寫與重連狀態） |
| `lore-shell` | 共用殼層與 UI 腳本（`base.css`、`shell.js`、`icons.js`、`focus`、`selection`、`findfile` 等） |

`ui/` 是不需建置的 Web Components（例如 `notation-panel/`），各自附 `demo.html`。

各 crate 的 API 與遷移說明在它自己的 `README.md`。

## 跨 App 依賴與契約對照（改共用模組前必看）

| 共用 crate | 直接依賴的 App / crate | 不可破壞的關鍵契約 |
|---|---|---|
| `lore-flow` | `lore-know`、`pc-server`（L-Paper）、`sc-server`（L-Slide）、`kb-server`（L-Brain） | `FlowSpec` / `TimelineSpec` / `PALETTE[0..6]`、`web::Flow`（含 `with_notation` / `with_knowledge`）、`llm::FlowPrompt` / `TextProposal` / `Shown`、`tasks.toml` 路徑（`L-Slide` 直接 `include_str!`）、`L-Slide` 一鍵生成投影片（`todeck/build.rs`）與 `L-Brain` `figmake.rs` |
| `lore-plot` | `pc-server`（L-Paper）、`sc-server`（L-Slide）、`kb-server`（L-Brain）、`lr-server`（L-Reader） | `Plot` / `Spec` / `style::list`（`styles[]` 與 `slide` 鍵）、`equation::{propose, assign_roles, spec_for}`（`L-Slide` `todeck/liveeq.rs` 直接改寫 `spec["panels"][0]["eq"]["animate"]`）、`assist::task_table()` |
| `lore-icons` | `lore-flow`（間接影響所有 `lore-flow` 下游） | 搜尋與轉 `lore-canvas` 形狀介面；`docs/icons.md` 凍結介面 |
| `lore-know` | `lore-chron`、`pc-server`、`sc-server`、`kb-server`、`lr-server`、`le-server` | `Registry` / `Store` / `hub::FlowItems`、`flowknow::{knowledge, fill_item, forget_derived}`、`formats::figure` |
| `lore-notation` | `lore-flow`、`lore-plot`、`lore-polish`、`lore-notes`、`L-Paper`、`L-Slide`、`L-Brain`、`L-Reader`、`L-Echo` | `Notation::effective`、`lore_flow::notation::{check_graph, register_new}`（**L-Paper 與 L-Slide 兩邊皆已透過 `with_notation` 接通代數符號一致化與自動登記 `vars_new`**） |

## 共用串接 Schema 契約

### 1. `lore-plot`：`propose::schema`（`commons/crates/lore-plot/src/propose.rs`）

```json
{
  "panels": {
    "items": {
      "properties": {
        "series": {
          "type": "array",
          "items": {
            "type": "object",
            "properties": {
              "y":     { "type": ["string", "null"], "enum": ["<cols...>", null] },
              "err":   { "type": ["string", "null"], "enum": ["<cols...>", null] },
              "y2":    { "type": ["string", "null"], "enum": ["<cols...>", null] },
              "score": { "type": ["string", "null"], "enum": ["<cols...>", null] },
              "truth": { "type": ["string", "null"], "enum": ["<cols...>", null] },
              "x":     { "type": ["string", "null"], "enum": ["<cols...>", null] },
              "label": { "type": "string" },
              "ours":  { "type": "boolean" }
            }
          }
        }
      }
    }
  }
}
```
- `series[].ours == true` → 前端 `charts.js` 套用 `style.colors.emphasis`（`mine.toml` 為 `#5E2A6E`）。

### 2. `lore-plot`：`Plot::with_venue` 與 `POST /plot/api/assist`

```rust
// commons/crates/lore-plot/src/lib.rs
pub type VenueFn = dyn Fn(&str) -> Option<String> + Send + Sync;
impl Plot {
    pub fn with_venue(self, f: Arc<VenueFn>) -> Self;
}

// commons/crates/lore-plot/src/assist.rs
// preferences(&Home) 依序讀取並串接：
//   1. private/shared/plot/assist.md
//   2. private/shared/plot/survey.md
//   3. private/shared/plot/settings.toml (default_style, slide_style)
```

```json
{
  "mode": "alternatives | adjust",
  "doc": "paper-20261203",
  "spec": {},
  "tables": {},
  "request": "string",
  "style": "mine",
  "svg": "string | null",
  "look": false
}
```
- 期刊規格決議順序：`doc` → `Plot::venue_fn(&doc)`（`L-Paper` 讀 `PaperComposer/venues/<template>/profile.toml`）→ `None` 時 fallback `venue_of(&style)`。

#### Result 圖表硬性流程限制（Guardrails）

```rust
// 套用於 lore-plot propose/validate 與 L-Paper 放進論文前檢核：
// 1. ours Emphasis Gate:
//    多系列比較（bar / line / roc / pr 且 series.len() >= 2）須明確標記 `ours: true`（或 `no_ours: true`），
//    確保 `mine.toml` 的深梅紫 `#5E2A6E` 落在主角方法上。
// 2. Data-Caption Gate:
//    資料表含 `err` / `ci_low` / `ci_high` 時，對應 series 必帶 `err` 繪製誤差線；
//    反之所有 series 皆無 `err` 時，驗證器禁止 caption 宣稱 "95% CI" / "± SD"。
// 3. Style + survey.md Gate:
//    論文固定預設 `style = settings.default_style`（"mine"），投影片固定 `settings.slide_style`（"mine-slide"），
//    禁止硬寫 fallback `"clean"`；ROC/PR 圖例必含 `AUROC/AUPRC = 0.xxx`，混淆矩陣固定 `cmap = "purples"`。
// 4. No Stand-in Gate（L-Paper）:
//    編譯／審稿前掃描 `sections/*.tex` 是否殘留 `Planned figure F*` 佔位框，有則列出缺圖清單提醒補畫。
```

### 3. `lore-know::flowknow` ↔ `lore-flow::knowledge`（凍結型別）

```rust
// 凍結型別（commons/crates/lore-flow/src/knowledge.rs），不可破壞：
pub struct Var        { pub id: String, pub kind: String, pub meaning: String }
pub struct ModuleNote { pub kind: String, pub style: String, pub title: String, pub prompt: String, pub inputs: Vec<Var>, pub outputs: Vec<Var>, pub tags: Vec<String> }
pub struct Example    { pub id: String, pub title: String, pub description: String, pub dsl: String, pub inputs: Vec<Var>, pub outputs: Vec<Var>, pub tags: Vec<String> }
pub struct Knowledge  { pub modules: Vec<ModuleNote>, pub examples: Vec<Example> }
```

- `flowknow::example(&Item)` 規則：
  - `what == "spec"`：若 `params.timeline` 非空且 `params.dsl` 為空 → `None`（不混入一般流程圖）；`dsl` 固定取 `params.dsl`（不被 `commands` 覆蓋）。
  - `what == "reference"`（`sc.flowrefs`）：`description = prompt.if_empty(description)`、`dsl = params.dsl`（若有）；含作者標記者加 tag `"author"`。
- `L-Paper` / `L-Slide` `flow.rs` 類別過濾：`c.format == format::FIGURE && matches!(c.native.kind.as_str(), "" | "flow" | "dir")`，快取指紋含 `hub/meta/sc.flowspecs` 與 `hub/meta/sc.flowrefs`。

### 4. `lore-flow` — 找素材步驟（`Gather Assets`）與 `lore-icons` / `lore-notation` 串接契約

流程順序：`source` → **`gather_assets()`（找素材：多撈候選）** → `propose_text_with()` → `notation::check_graph()` → `resolve_icons()` → `settle()`

```rust
// 獨立可選步驟，不動既有 FlowPrompt / Knowledge 凍結型別；
// 讓流程圖起草前先像「分區塊」一樣集中蒐集所有可用素材（多找候選再給模型／使用者挑）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FlowAssets {
    /// 1) 圖示候選（lore-icons：Tabler + Health Icons，每組關鍵詞多撈 6–8 個）
    pub icons: Vec<IconGroup>,
    /// 2) 變數候選（lore-notation 已登記符號 + 文中出現的代數符號）
    pub variables: Vec<AssetVar>,
    /// 3) 方程式候選（lore-notation 已登記方程式 + lore-plot::equation 可繪製公式）
    pub equations: Vec<AssetEq>,
    /// 4) 模塊與範例候選（Knowledge.modules + Knowledge.examples，含 sc.flowrefs 如 f44）
    pub modules: Vec<String>,
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IconGroup {
    pub query: String,           // 模型／關鍵詞抽取出的概念詞（如 "doctor", "radiograph", "lock"）
    pub hits: Vec<IconCandidate>, // lore_icons::search(query, look, 8)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetVar {
    pub id: String,              // notation @id（如 "x", "h_hat"）
    pub latex: String,           // LaTeX 寫法（如 "\\hat{h}_c"）
    pub meaning: String,         // 語意說明
    pub source: String,          // "notation" | "extracted"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetEq {
    pub id: String,              // notation 方程式 id（如 "eq:loss"）
    pub latex: String,           // 完整 LaTeX 方程式
    pub role: String,            // "loss" | "transform" | "calibration" | "metric" | "other"
    pub animatable: bool,        // 是否可銜接 lore-plot::equation 動態方程式工具
}
```

#### `lore-icons` 挑圖示契約（獨立可選步驟）

```rust
// 嚴格正交於 lore-notation：不改動 @var、node.var、vars_new。
pub struct IconCandidate {
    pub id: String,      // "<set>:<name>", e.g. "healthicons:doctor-outline"
    pub set: String,     // "healthicons" | "tabler"
    pub title: String,
    pub look: String,    // "line" | "filled"
}

pub struct IconResolveResult {
    pub dsl: String,
    pub resolved: Vec<(String, String)>, // (keyword, "<set>:<name>")
    pub unresolved: Vec<String>,
}

pub async fn resolve_icons(
    dsl: &str,
    look: lore_icons::Look,
    llm: &dyn crate::llm::Llm,
) -> Result<IconResolveResult, String>;
```

`flow-icons` LLM 回覆 JSON Schema：
```json
{
  "type": "object",
  "required": ["picks"],
  "properties": {
    "picks": {
      "type": "object",
      "additionalProperties": { "type": ["string", "null"] }
    }
  }
}
```
- 每個回傳 id 必須通過 `lore_icons::exists(&id)`，否則視為 `null`（保留虛線框與警告）。

### 5. `lore-flow` 預設主題與 `FlowPrompt` 相容規則

- 主題決議順序：`spec.theme` → `catalogue.themes` 存在 `"lore-macaron"` 時採用 → 否則沿用原預設。
- `FlowPrompt` 不新增必填欄位，維持 `L-Slide` 與 `L-Brain` 呼叫端編譯相容。

## 指令

```sh
cargo test                 # commons 全部，離線
cargo test -p <crate>      # 單一模組
sh ../scripts/install-hooks.sh   # 安裝 LoreForge 的 commit 前檢查（見根目錄 README）
```

改動 `lore-flow` / `lore-plot` / `lore-know` / `lore-icons` 後的跨專案回歸測試矩陣：

```sh
cargo test --manifest-path commons/Cargo.toml
cargo test --manifest-path L-Paper/Cargo.toml
cargo test --manifest-path L-Slide/Cargo.toml
cargo test --manifest-path L-Brain/Cargo.toml
# 若動到 lore-know / lore-notation 公開簽名，再加跑：
cargo test --manifest-path L-Reader/Cargo.toml
cargo test --manifest-path L-Echo/Cargo.toml
cargo test --manifest-path L-Chron/Cargo.toml
```

## 開發說明

本專案與 Claude（Anthropic）協作開發，程式碼在 claude.ai 與 Claude Code 中共同撰寫。
