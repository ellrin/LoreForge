# L-Reader — notes for Claude Code

Local-first PDF reader for research papers, Rust, later a Mac app (Tauri). Same structure and
habits as L-Slide / L-Paper / L-Brain. Goal: learn fast what a paper needs you
to master; the KB holds only what was digested (cards only on explicit action); the main output
is citable sentences for L-Paper. Not in scope: PDF content editing, slide wizard (the top bar's 做成簡報 =
`commons/ui/makedeck.js` hands the PDF to L-Slide's 論文報告, `{kind: "lr", sha}`), writing a review
(the top bar's 寫 review = `commons/ui/makebook.js` hands it to L-Paper's 寫書, `docs/book.md`, with
`readingExtras()` = red terms, paragraphs without 懂了, 問這篇 questions). Downloaded open-access papers come
in through `POST /api/papers/import {path}` (`lore_research::import_into_reader`).

## Commands

```sh
cargo test                                         # lr-core + lr-server, offline (synthetic PDFs, fake KB, fake engine)
cargo run -p lr-server                             # http://127.0.0.1:7890, workspace ../private/LoreReader
cargo run -p lorereader                            # desktop window (Tauri); not in default-members
../scripts/install-apps.sh L-Reader              # build the .app, install to /Applications, Dock
cargo run -p lr-core --example synth_pdf -- demo out.pdf   # the synthetic demo paper
cargo run -p lr-server --example isolated_server -- <empty folder> [port] [kb url]   # UI without model, keychain or claude CLI
LOREREADER_LIBRARY=/tmp/lib LOREREADER_EXPORTS=/tmp/out LOREREADER_WORKSPACE=/tmp/ws cargo run -p lr-server
```

Before a commit, the tests of the code you changed must pass (affected scope only, see the root CLAUDE.md; L-Brain's when its web/ or API changes).

## Layout

- `crates/core` (`lr-core`): `config` (env > `<app dir>/config.toml` > defaults; app dir =
  `$LOREREADER_HOME` or `<OS config dir>/LoreReader`), `library` (PDFs outside git, sha256
  addressed, never modified; refuses a git work tree; exports with free names), `papers`
  (`private/LoreReader/papers/<sha256>/{paper,annotations,quotes,chat,export}.json`, atomic writes,
  unknown fields kept; dirty = annotations hash ≠ last export), `annotate` (notes ⇄ PDF
  annotations: `/Highlight` + `/AP`, sticky `/Text` for notes, `/FreeText` + `/AP` for `kind: "text"` boxes (web/notes.js), `/NM (lr:<id>)`, Info
  `/LoreReaderSource`; display fractions ⇄ user space via CropBox + `/Rotate`), `pdfops` (lopdf `compose(sources, picks)` = every page operation;
  title, DOI), `text` (the page's pdf.js text: items with font name, size, position; UTF-16
  offsets shared with the page; `blank_line_numbers` = a manuscript's margin line numbers
  as spaces before any analysis, ranges sent back to the page; `boilerplate_lines` =
  submission-system lines and running heads, masked out of the noun list), `nouns` (track A noun list: inventory, KB n-grams 2–4 over
  titles + aliases, normalisation, `function_words.txt` / `academic_words.txt` /
  `common_words.txt` + SCOWL ≤20 `english_common.txt` minus `TERMLIKE`, ignore list; SCOWL 35
  `english_familiar.txt` = listed only once classified (`Noun::familiar`, `Inventory::listed`);
  names / affiliations / title-case front matter, identifiers, addresses dropped (`FrontMatter`);
  batched classification prompt + schema),
  `symbols` (step 1 of variables/equations, no model: math runs from item fonts / sizes /
  baselines / accent positions, `glyphs.toml` + overrides + TeX font-encoding tables (OML /
  OMS / OT1 / CMEX), display equations, regex definition finder, `SymbolFile` with
  lore-notation `Entry` + scope / grade / resolved_by, `merge` keeps author / Claude edits),
  `paragraphs` (track B: split with sections / indents / gaps, display equations kept inside
  as ［式 (n)］, chips = red terms + symbols + equations, run order methods/results first,
  `lr-paragraph` prompt + schema; no paragraph summary or translation),
  `myvocab` (cross-app my-vocab, see Decisions), `synth` (synthetic PDFs, incl. the ≈8,000-word `long_paper`, `paper_text` = what the page
  would post for a synthetic PDF — never a real paper).
  `tests/math/`: synthetic LaTeX papers + their pdf.js items (`dump-items.js`); the PDFs are
  not kept. `examples/symbols_json.rs --tex` = precision / recall against a LaTeX source.
- `crates/server` (`lr-server`): axum on 127.0.0.1:7890; handlers are plain async fns over
  `Shared`. `kb.rs` = L-Brain client (`names()` = its `GET /api/nodes`, else its card files while it is closed; cards are written through lore-cards (`AppState::brain`: L-Brain's API, else its folder), only from
  the author's action, `initial_state` learning|known; `lexicon()` = `GET /api/nodes` titles +
  aliases), `llm.rs` = lore-llm wired like L-Paper (`tasks.toml`: `lr-translate`
  local:current → claude:selected, `lr-classify-terms` and `lr-paragraph`
  claude:haiku → local:current (`CLOUD_FIRST`: Haiku is put ahead of the shared 整理 route's local-first order; the chip's 地 still means local only),
  `lr-card` = web-searched card summary (`needs.web`, Claude only, `complete_web` refuses an answer without search sources; prompt and source picking are `lore_cards::search`, shared with L-Paper's and L-Slide's 加入知識庫);
  `complete_on` = a per-call choice or the old models.json one (`auto | local | cloud | haiku | sonnet | opus`), strict, else the shared routes / overrides;
  in auto a call that fails after its engine was picked is tried once on the other kind; errors are `LlmFail` = lore-llm's `payload` (with `alternative`); keys `SharedKeys::for_app("LoreReader")`; the local
  engine is config `[engine]`, else the shared model id of `private/shared/engine.toml` (re-read per
  call) on the machine's one llama-server (lore-llm `shared_runtime`, `../docs/local-models.md`;
  `llm::quit()` on Quit / ⌘Q / Ctrl-C)),
  `reading.rs` = the reading aids over the text the page posts once per open (memory only):
  nouns, symbols, paragraphs (background run per paper started by 分析段落, newest run wins, cached per
  paragraph id), 一鍵加卡 (`POST …/nouns/card`: `lr-card` summary from a web search + the search's pages as
  sources, then `POST /api/nodes`; `save: false` = the add-card dialog's 起草摘要), 懂了 (`reading.json`), and `chat_context` (title, section, paragraph, chip
  + its definition here, the author's KB states) for Ask Claude.
  `Printer` / `Saver` / `WindowOpener` traits = the desktop print / save-panel / multi-window (`POST /api/windows/open`, `/api/info` `multi_window`) bridges.
  Selected text to L-Echo: `lore_shell::selection::router(Selections::new("lr"))` (isolated = L-Echo never reached) and `/selection.js`; the page's `echoGather` sends `{doc: sha, source: title, text, context: pageWindow(…) ±1,200 characters, scope: 第 n 頁[：section], readonly: true}` from the last selection the bar resolved, 右鍵 → 交給 L-Echo = `LoreSelection.send()`, every rewrite is refused (「這份文件不能修改」); `web/tests/selection.test.js` (node) tests `pageWindow`. L-Echo's 加入知識庫 for such a selection comes back as `POST /api/lore/card {title, doc: sha, scope: 第 n 頁… | page, context}` (`reading::echo_card`): the page from the scope, ±350 characters around the term from the page text, then the same `noun_card` (unknown paper 404, no page 400); `echoPayload`'s scope wording is therefore read by the server.
  `notes.rs` = 輸出筆記 (`../docs/reading-notes.md`): one `lore_know::formats::reading::ReadingNote` per paper from annotations, quotes, the questions of chat.json (`kind` ask / explain / none; long answers condensed by task `lr-notes`, `{condense: false}` = the draft that opens at once) and a last 待釐清 section; merged over the kept note (`merge_counted`); saved to L-Brain's category `lr.notes` (its `/api/hub/items` while it runs, else `reading::save` on its hub folder); `NoteStore` / `Condenser` are replaced in tests (`notes::install`). The page: 匯出 → 輸出筆記… (`exportNotes`).
  `echo.rs` = L-Reader through L-Echo (`lore_shell::focus`, `../docs/echo-focus.md`): `ReaderHost` offers 問問題 (typed), 翻譯, 解釋, 摘要 and 做註記 (a draft brief: the turn comes back only when he confirmed, and becomes an annotation on the selection's own rectangles from `state.anchor`, else the paragraph's box) for an open paper; a brief reads the selection, else the paragraph in `state`, else the page in view (paragraphs built from the text the page posted, no model), with `chat_system` / `TRANSLATE_SYSTEM` as the rules and the paper's last 20 turns for 問問題; a finished turn goes into `chat.json` under `write`. The page: `LoreShell.focus({doc, onTurn, area})` in `wire()` (the PDF's own page number, the paragraph only while on that page, pages = `clear`, the right panel = `room`). L-Reader has no question box of its own any more: 06 = 問答紀錄 (the record), the selection's A, 這段我卡住了 and a stuck point's menu hand over to L-Echo (`sendToEcho`, `handToEcho`). `wireTextSelection` = pdf.js's endOfContent handling (a drag over empty space does not select the whole page).
- `apps/desktop` (`lorereader`): Tauri shell on 7890 (KB links point there); reuses an
  lr-server already on 7890, else binds it (free port if taken). Registers `NativePrinter`
  (`print-{id}` windows, `WebviewWindow::print()` on `/api/print/ready`), `NativeSaver`
  (tauri-plugin-dialog), and `NativeWindowOpener`. Multi-window modules: `windows.rs`
  (`WindowRegistry` deduplicates already-open/in-flight papers, reuses an idle Home window,
  cascades new windows linearly, syncs native titles via `on_document_title_changed`, enables
  macOS `tabbing_identifier`, handles Dock `Reopen`), `close_guard.rs` (per-window close check
  for `⌘W` / red button and sequential multi-window check for `⌘Q`), and `menu.rs` (`新增視窗 ⌘N`
  + custom `Quit L-Reader` — Dock Quit / logout still bypass the prompt).
  Registered as a PDF viewer (`fileAssociations`): `RunEvent::Opened` files go through
  `POST /api/papers/import {path}` on whichever server it uses, then open in a reader window
  (or focus the existing window without resetting its page).
- `web/`: static HTML/CSS/JS, no build step; `app.js` is an ES module over pdf.js
  (`web/vendor/pdfjs`, 5.7.284, Apache-2.0; keep LICENSE + VERSION). `print.html` renders pages
  at ~216 dpi. The shared shell (`docs/shell.md`): `/icons.js`, `/base.css`, `/shell.js` are
  `lore_shell::FILES` (no icons.js in web/), `/notation-panel.js` the shared 對照表 component;
  `LoreShell.mount` builds the top bar, gear (一般 · 外觀 · 模型 · 快捷鍵), drawers, ⌘F / ⌘S;
  the right panel is `LoreShell.block`s (01 名詞 … 06 問這篇). 翻頁 (`S.view = "flip"`, the `FL` section of
  app.js): the same page elements in a `.book` (`.bk-l`/`.bk-r`, page 1 alone on the right; one page when
  ≤1100px or portrait), the spread's neighbours in a laid-out invisible `.stash` (pre-rendered, text layers
  measure right), the rest unrendered and detached; `scrollToPage` / `jumpTo` / `flashBox` go through
  `showPage`; a turn = a `.turn` leaf of canvas copies rotating about the spine (Web Animations; reduced
  motion = a fade). `/api/engines` (the 模型 tab, the
  engine chips' `overrides`) and `/api/links/open` are `lore_engines::router` (isolated: no
  keychain / CLI / opener, process routing not installed). styles.css keeps only what base.css
  does not own.
- 動起來 (`web/eqplot.js`, `animateEquation` in app.js): lore-plot's router is mounted (`plot_routes`, `/plot/*`), its tasks merged A composite loss or a distribution objective first offers its simulation scenes (`LorePlot.animateLatex`, `/plot/api/equation/scenes`, no model; `../docs/plot.md` §11).
  (`equation-plot`; `llm::engine_tasks()` for the 模型 tab); the editor opens with the equation's LaTeX, its symbols (colour roles) and paragraph.
- `../private-example/LoreReader/`: seed of the private workspace (README, `ignore-words.txt`, `papers/`).

## Decisions

- The view is a list of page refs `{sha, page}`; page operations edit a pending list and
  "另存新檔" composes a new PDF (library + exports). Annotations, quotes and KB sources always
  name the page's own PDF and its page number there.
- Annotations anchor by page + rects (page fractions) + text quote (exact/prefix/suffix).
  "另存新檔（含筆記）" writes them into a new PDF (never the original; overwrites only files
  L-Reader saved). Pending page operations must be saved first. Importing such a PDF maps
  it to the paper in `/LoreReaderSource` when that PDF is in the library, else stores it
  without `lr:` annotations as a new paper with `source_sha`; notes merge by id.
- Knowledge colouring = the noun list (`nouns.rs`): red = a term to learn (see Classification);
  amber = learning / stale / no state; green = known. The page sends all pages' pdf.js text
  once (`POST /api/papers/{sha}/read`); the server never stores the paper's text. KB names
  come from `GET /api/nodes` (read only; no `/api/scan`, no encounters).
  `ignore-words.txt` replaced `known-words.txt` (migrated once by `reading::ignore_file`).
- Opening a paper calls no model: 分類名詞 and 分析段落 are buttons (the reader who only looks at the PDF
  never loads the local model).
- Classification: `lr-classify-terms` (Haiku first, then local) in batches of 15 (`{limit}`), each saved and
  shown as it lands; cached in `nouns.json` under `key = v<CLASSIFY_VERSION>|<field>`; `asked` keys are never
  re-sent automatically (再分類 = `again`, which forgets the unclassified ones' `asked` once). Red = SPECIALIST categories only (not 基礎科學詞 / 一般學術詞 / 人名 /
  unclassified), no card, not in my-vocab; while no field is set single words (`source: word`)
  stay quiet (`Noun.quiet`), only phrases / acronyms are red, and the nouns pane asks for the
  field once, inline. The reader's field: `private/shared/profile.toml`
  `field` (an old `private/LoreReader/reading.toml` field is moved there once), else
  `nouns::DEFAULT_FIELD`.
- 我的論文: `paper.json` `mine`; `private/shared/my-vocab.json` (lr-core `myvocab`, cross-app,
  `lore.my-vocab/1`; per-source entries — a paper sha or `import:<name>`; a flag change
  replaces only that sha's source; `AppState.shared` = lore-home shared dir, a temp folder
  in isolated tests; the old per-app file is merged once; `examples/my_vocab_import.rs`
  builds import sources from paragraph text)
  marks no-card units `used` = 記得 (a KB card's own state wins). Not the ignore list. Math runs and display equations are masked out of
  the noun list.
- Titles: `paper.json` `title_source` = author | page | pdf | file. A `file` title (the name of
  the file) is replaced by the largest-type block of page 1 when the page posts its text
  (`text::title_from_first_page`); a placeholder `/Title` counts as `file`. The author's edit wins.
- Track B never writes a Chinese summary or translation of a paragraph. Claude's answers
  reach the symbol table only through 存進符號表… (`resolved_by: claude`, evidence kept).
- Reading mode: `paper.json` `view` (`scroll` | `flip`; `PUT /api/papers/{sha}/view`, `null` forgets) wins
  over `private/LoreReader/view.json` `default` (`GET`/`PUT /api/view`, unknown fields kept); `GET
  /api/papers/{sha}` returns the resolved `view_mode`. Scroll stays the default. The PC / SC readers ignore
  the extra field.
- Readers elsewhere: L-Paper (`crates/server/src/reader.rs`, the 讀過的 tab and panel) and
  L-Slide (`crates/server/src/reader.rs`, the 論文 panel) read the library's `papers/<sha256>/*.json`
  and PDFs straight from disk, read-only; they do not call `/api/quotes`. Changing these files' schema
  means changing both readers too.
- Theme: the one all LoreForge apps share. `/theme.css` and `/theme.js` are `commons/ui/theme.{css,js}`
  (compiled in through `lore_home::theme`; the script carries the shared choice from
  `private/shared/ui.toml`), `GET`/`PUT /api/theme` read and set it; the gear's 外觀 tab is the
  picker (`LoreTheme.picker`). `data-mode` (dark / light) follows the theme. PDF pages,
  thumbnails and `print.html` never use theme tokens.
- Symbol table: `papers/<sha256>/symbols.json` (lore-notation fields + scope, grade,
  resolved_by). Grades are evidence-based: the program gives 🟢 only with the quoted sentence,
  🔴 only for two definitions in the same paper (never vs the author's notation). Keys are
  lore-notation canonical keys; ground truth in tests = lore-notation's scan of the source.
  對照表 (top bar, 03 符號): `symbols.json` in `<notation-panel>` as document scope; 加入全域 copies
  the selected row into `private/shared/notation.json` (lore-notation `Notation`, free id, paper-only
  fields dropped; an existing symbol is refused). Glyph table: default in lr-core, overrides `private/shared/glyphs.toml` then
  `private/LoreReader/glyphs.toml`. KaTeX in `web/vendor/katex` (MIT, same as L-Paper).

## Not tested on real hardware

- The Tauri app (no WebKitGTK here: `apps/desktop` does not compile on this Linux box), the
  native print dialog and a real printer; real local models / Claude; real papers.
- 翻頁 in WKWebView (the 3D turn, `backface-visibility`), a real trackpad swipe and touch; checked only
  in headless Chrome with synthetic events.

## Rules

- Never commit PDFs (other than tests' generated bytes), personal data, real user paths, keys
  or the user's e-mail. The library is outside git by construction; tests use temp dirs.
- Tests never call the real KB, a real model, the `claude` CLI or the keychain (`state(…, isolated=true)`).
- Every web/ change is reviewed with screenshots in light/dark and narrow widths; new CSS uses
  `--accent-text` for accent text, line icons and thin borders. UI text in Traditional Chinese.
- Commits: ellrin is the only author; no `Co-Authored-By` or AI attribution trailers.
- Replies to the author in Traditional Chinese (繁體中文).
