# commons — notes for Claude Code

Shared Rust crates and web components used by the author's apps (L-Paper,
L-Brain, L-Slide, L-Reader, L-Echo, L-Shelf, L-Chron, future apps). The overall
design is in `../private/shared/docs/ecosystem-design.md` (author's private notes) — if present, read the section for the crate you touch.

## Layout

- `crates/<name>/` — one crate per module (`lore-llm` (engines: Claude API / subscription, local llama-server, `agy` = Google through the Antigravity CLI, set per task: only a task with `agy = true` in its tasks.toml takes `agy:` refs, never one that searches the web; `agy:selected` = the Google model picked in 模型 settings; `agy = true` + `needs.vision` reads images; `image = true` draws pictures through `lore_llm::image::generate`, agy only), `lore-secrets`, `lore-gitsync`, `lore-store`, `kb-core`,
  `lore-notation`, `lore-notes` (L-Paper 筆記 files), `lore-voice` (also the shared `/api/voice*` router, `web`), `lore-polish` (語句潤飾: LaTeX locked placeholders, the `polish` task, app presets (`Preset`, `/api/polish/presets`), the proposal log, the tone library `private/shared/polish/liked.jsonl`, the `/api/polish*` routes over an app's `Host`; `ui/polish.js`, `../docs/long-paper.md` §A), `lore-docsrc`, `lore-canvas`, `lore-ooxml`, `lore-math`, `lore-fonts`, `lore-home`, `lore-flow` (流程圖: L1 → layout → canvas objects; the figure spec, layout templates, the shared editor `ui/flow/` and its `/flow` routes, `../docs/flow-figures.md`), `lore-upscale`, `lore-shell` (serves `ui/icons.js`, `base.css`, `shell.js`, `makedeck.js`, `choices.js` (`LoreChoices.cards` / `.mic`: the interview's candidate cards and the hold-to-talk mic), `makebook.js`, `polish.js`; `findfile` = 搜尋檔案 through L-Echo (`/api/lore/find`, `/api/lore/picked`, `Finds` + an app callback; `ui/findfile.js` = `LoreFindFile.button`), `selection` = selected text through L-Echo (`/api/lore/selection*`, `/api/lore/selected`, `Selections`; a rewrite waits for the page's done; `readonly: true` (a PDF, L-Reader) = L-Echo offers no rewrite and its 翻譯 is a chat turn; `ui/selection.js` = `LoreSelection.watch({gather, apply})` / `.send()` / `.quiet(fn)` (the app's undo / redo: nothing handed over; the browser's own undo neither), the same text again only after a gesture of the author's that changed the selection, test `ui/tests/selection.test.js`), `focus` = the app in front and its functions through L-Echo (`/api/lore/focus…`, `/api/lore/{brief,turn,act}`, the `Host` trait, `ui/focus.js` started by `LoreShell.mount`, `LoreShell.focus({doc, area, acts, onTurn})`; `../docs/echo-focus.md`), `pageedit` = one or two slides of a deck through L-Echo (`/api/lore/page*`, `/api/lore/paged {request, edit, ops | end}`, `PageEdits`, `send_paged` / `end_page`; the ops are opaque here and wait for the page's done like a selection's rewrite; one open request per deck; no shared page script in `ui/`, L-Slide's page has its own), `permissions` = the system permissions an app declares, asked once at the desktop app's first launch (`ask_at_launch`), `/api/permissions*`, 設定 → 一般 → 權限),
  `lore-engines` (the shared 模型 settings: `/api/engines` (+ `google`: the `agy models` list and `selected` / `PUT google.model`; `claude.models` = catalog + models the API lists with a key, `new`/`listed`/`error`; `POST /api/engines/refresh` refreshes both; `purposes` = 用途, the same six in every Lore app (規劃設計 寫作 對話理解 整理 看圖 上網查): the one model every step of that purpose uses, "" = each step's own order, a step's own named model and a per-call choice win, no Antigravity model for 上網查), `/api/links/open`),
  `lore-cards` (card writes from any app: L-Brain's API while it runs, else kb-core on its spaces, never both; `search` = L-Reader's 一鍵加卡 (web search required, task `lore-card`, an app's `Search` host); `/api/lore/card` for `ui/addcard.js` = `LoreAddCard.add`, the selection's 右鍵 → 加入知識庫 in L-Paper and L-Slide),
  `lore-catalog` (L-Shelf's read-only file catalog: hashes, time axes, projects, reports, local-only guard; `fulltext` = every page / slide / block of PDFs, pptx, docx, text into the cache; `terms` = the term pool of words the L-Brain lacks),
  `lore-chron` (L-Chron's data layer, shared like `kb-core`: projects, entries, series, milestones and progress `rows`, `today::summary` (the bell), `ops::{apply_preview, refresh_done, quick_ask}`, the rebuildable index, tag translation, layout specs and the LLM task contracts; L-Echo and the CLI read and write the same files without L-Chron running; no inbox, no network, no model calls; `../docs/l-chron.md`),
  `lore-know` (L-Brain's knowledge hub: categories declared by each app in `manifests/*.toml`, formats, the store; `formats::reading` = 閱讀筆記, one note per paper, L-Reader's category `lr.notes`, `../docs/reading-notes.md`),
  `lore-jobs` (long-running background jobs: stages, checkpoints, progress, stop/resume, review wait; L-Slide's 論文報告, L-Paper's 寫書),
  `lore-learn` (what the author knows and read, read-only: a paper's terms against the L-Brain, card prerequisites, L-Reader's files),
  `lore-research` (related papers on the web, open access only: OpenAlex / arXiv / Semantic Scholar, dedupe, OA PDF download, BibTeX, L-Reader import, `venue` = a journal's own OA articles and their copies for L-Paper's 期刊寫法; `../docs/book.md`, `../docs/long-paper.md` §D),
  `lore-plot` (繪圖: figure spec, data import, style presets, Chrome/poppler export, `plot-propose`, the `/plot` routes; `ui/plot/`, `../docs/plot.md`;
  `equation` = 會動的方程式: safe expression language (Rust + `ui/plot/eqcore.js`, shared cases), templates as a lore-notation layer, property checks,
  `equation-plot`, GIF (paced by change, per-frame delays, sub-rectangles, dithered heatmaps); `ui/plot/equation.js` (chart + editor blocks, exports in the figure's style) and `eqlive.js` (the in-app view, theme colours), ../docs/plot.md §10;
  `equation::sim` + `ui/plot/simcore.js` / `eqsim.js` = simulation scenes (`eq.sim`: fit / cluster, Σ wᵢLᵢ, per-term pulls, the live view, `LorePlot.animateLatex`), ../docs/plot.md §11),
  `lore-granite` (IBM Granite document models, local, under `LOCAL_LLM_HOME`: Vision 5.0 on the shared llama-server, Docling V2 (PDF pages and images → structured `DocLang`), Embedding Vision R2 with a compact visual page index),
  `lore-icons` (the open icon sets in `icons/` (Tabler, Health Icons) for figures: search by word, an icon as lore-canvas shapes; `../docs/icons.md`),
  `lore-vault` (the document library and its auto-filing: a vault on this machine, outside any git repository and any cloud-synced folder, three folder levels with automatic tags, safe names, atomic moves and an undo log; the filing task `lore-vault-organize` sends a document's title, current name and a body excerpt to a model: Claude Haiku first in the shared table, the local model first in L-Paper's, Google allowed, rules when no model answers),
  `lore-words` (the word-frequency filter for domain terms: function, academic and everyday English words (SCOWL), term-like exceptions, and the normalisers (plurals, British/American spelling, acronyms) that group and compare terms)).
  Local models: one llama-server per machine shared by every app in-process,
  `lore_llm::shared_runtime` (`../docs/local-models.md`; no broker process).
  Each crate knows nothing about any app. Apps depend on them by path
  (`../commons/crates/<name>` from an app folder).
- `ui/` — framework-free scripts and Web Components for the apps' pages (no build step); a component
  folder may have a `demo.html` that works from `python3 -m http.server`. `ui/theme.css` + `ui/theme.js`
  (20 palettes, the 外觀 picker; the theme rule is in the root CLAUDE.md):
  `cargo test -p lore-home` checks the ids and the contrast rules after any change.
- `../docs/` — per-crate design notes and data formats when they go beyond the main design doc.

## Commands

```sh
cargo test -p <crate> <filter>   # one crate, offline
```

## Rules

- Files are the source of truth; SQLite indexes can always be rebuilt from them.
  Never overwrite a user's file: new files get a free name, template copies never overwrite. This is
  about writing new files; an app that edits the document he opened (L-Paper, L-Slide) saves into it.
- All LLM calls go through `lore-llm`. Model names live in catalog/config, never in code
  (tests excepted). Tests never call real Claude, the real `claude` CLI, a real
  llama-server, the network or Apple-only engines: use mocks/fakes. Things that cannot be
  tested here are marked **not tested on real hardware**.
- Personal vs household data (design §3): personal data never flows into a household
  space automatically; learning state is per member (`progress/<member>/`).
- Public API changes in a crate: update its README and propose an update to the design doc
  section; do not edit the design doc without approval.
