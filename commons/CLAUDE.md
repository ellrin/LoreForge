# commons — notes for Claude Code

Shared Rust crates and web components used by the author's apps. The overall design is in
`../private/shared/docs/ecosystem-design.md` (author's private notes); if present, read the section for the
crate you touch. Per-crate design notes and data formats: `../docs/`.

## Commands

```sh
cargo test -p <crate> <filter>   # one crate, offline
cargo test -p lore-home          # after any change to ui/theme.css or ui/theme.js: ids and contrast rules
```

## Layout

- `crates/<name>/`, one crate per module; those that need a note: `lore-llm` (engines: Claude API /
  subscription, local llama-server, `agy` = Google through the Antigravity CLI), `lore-notes` (L-Paper 筆記
  files), `lore-polish` (語句潤飾, `../docs/long-paper.md` §A), `lore-flow` (流程圖, `../docs/flow-figures.md`),
  `lore-shell` (the shared shell; 搜尋檔案, selected text, the app in front and slides of a deck through
  L-Echo, `../docs/echo-focus.md`), `lore-engines` (the shared 模型 settings, 用途), `lore-cards` (card writes from any app: L-Brain's API while
  it runs, else kb-core, never both), `lore-catalog` (L-Shelf's read-only file catalog), `lore-chron` (L-Chron's
  data layer: no network, no model calls; L-Echo and the CLI read and write the same files without L-Chron
  running; `../docs/l-chron.md`), `lore-know` (L-Brain's knowledge hub; 閱讀筆記: `../docs/reading-notes.md`),
  `lore-jobs` (long-running background jobs), `lore-learn` (what the author knows and read, read-only),
  `lore-research` (related papers on the web, open access only; `../docs/book.md`, `../docs/long-paper.md` §D),
  `lore-plot` (繪圖, 會動的方程式, `../docs/plot.md`), `lore-granite` (IBM Granite document models, local),
  `lore-icons` (open icon sets for figures, `../docs/icons.md`), `lore-vault` (the document library and its
  auto-filing; the filing task `lore-vault-organize` sends a document's title, current name and a body excerpt
  to a model: Claude Haiku first in the shared table, the local model first in L-Paper's, Google allowed),
  `lore-words` (the word-frequency filter for domain terms).
- `ui/`: framework-free scripts and Web Components for the apps' pages (no build step).

## Rules

- Each crate knows nothing about any app.
- Files are the source of truth; SQLite indexes can always be rebuilt from them.
  Never overwrite a user's file: new files get a free name, template copies never overwrite. This is
  about writing new files; an app that edits the document he opened (L-Paper, L-Slide) saves into it.
- All LLM calls go through `lore-llm`. Model names live in catalog/config, never in code (tests excepted).
  Local models: one llama-server per machine shared by every app in-process, `lore_llm::shared_runtime`
  (`../docs/local-models.md`; no broker process).
- Chinese replies of local models are rewritten in Traditional characters and Taiwan's words by
  `lore_llm::zhtw` (in-process: OpenCC's tables, jieba's word borders, no model, no network). It is the
  user's own habit: an app sets `zh_tw: lore_llm::zhtw::from_home(home)`, on only when
  `private/shared/profile.toml` says `chinese = "taiwan"`; the user's own wording is
  `private/shared/zhtw-words.txt`, never a list in code. A stream is converted clause by clause
  (`zhtw::Clauses`), never piece by piece.
- Tests never call real Claude, the real `claude` CLI, a real llama-server, the network or Apple-only
  engines: use mocks/fakes. Things that cannot be tested here are marked **not tested on real hardware**.
- Personal vs household data (design §3): personal data never flows into a household
  space automatically; learning state is per member (`progress/<member>/`).
- Public API changes in a crate: update its README and propose an update to the design doc
  section; do not edit the design doc without approval.
