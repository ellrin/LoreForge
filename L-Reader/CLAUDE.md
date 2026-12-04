# L-Reader — notes for Claude Code

Local-first PDF reader for research papers, Rust, a Mac app (Tauri). Goal: learn fast what a paper needs
you to master; the main output is citable sentences for L-Paper. Not in scope: editing PDF content, slides
(做成簡報 hands the PDF to L-Slide's 論文報告), writing a review (寫 review hands it to L-Paper's 寫書, `../docs/book.md`).

## Commands

```sh
cargo test -p lr-server <filter>                   # or -p lr-core; offline (synthetic PDFs, fake KB, fake engine)
# when work here changes L-Brain's web/ or API, run L-Brain's tests too
cargo run -p lr-server                             # http://127.0.0.1:7890, uses the real ../private/LoreReader
cargo run -p lorereader                            # desktop window (Tauri); not in default-members
../scripts/install-apps.sh L-Reader                # build the .app, install to /Applications, Dock
cargo run -p lr-core --example synth_pdf -- demo out.pdf   # the synthetic demo paper
cargo run -p lr-server --example isolated_server -- <empty folder> [port] [kb url]   # UI without model, keychain or claude CLI
LOREREADER_LIBRARY=/tmp/lib LOREREADER_EXPORTS=/tmp/out LOREREADER_WORKSPACE=/tmp/ws cargo run -p lr-server
```

## Layout

- `crates/core` (`lr-core`): library, paper files, PDF annotations and page operations, page text, nouns,
  symbols, paragraphs.
- `crates/server` (`lr-server`): axum on 127.0.0.1:7890; L-Brain client, model tasks (`tasks.toml`), reading
  aids, 輸出筆記 (`../docs/reading-notes.md`), L-Echo (`../docs/echo-focus.md`).
- `apps/desktop` (`lorereader`): Tauri shell, windows, PDF viewer registration.
- `web/`: static page over pdf.js on the shared shell (`../docs/shell.md`); `styles.css` holds only what
  `base.css` does not. `web/vendor/pdfjs` and `web/vendor/katex` keep their LICENSE and VERSION.

## Rules

- Library PDFs live outside git (a git work tree is refused) and are never modified. 另存新檔（含筆記）
  writes a new PDF, never the original, and overwrites only files L-Reader saved; pending page operations
  must be saved first.
- Annotations, quotes and KB sources always name the page's own PDF and its page number there.
- The server never stores the paper's text; the page posts it once per open.
- Opening a paper calls no model: 分類名詞 and 分析段落 are buttons.
- KB names are read only. Cards are written only from the author's action (一鍵加卡).
- Red terms are specialist categories only (not 基礎科學詞 / 一般學術詞 / 人名 / unclassified): no card, not in
  my-vocab. While no field is set, single words stay quiet and the nouns pane asks for the field once.
  Terms already asked are never re-sent automatically.
- 分析段落 never writes a Chinese summary or translation of a paragraph. Claude's answers reach the symbol
  table only through 存進符號表….
- Symbol grades need evidence: 🟢 only with the quoted sentence, 🔴 only for two definitions in the same
  paper (never against the author's notation). 加入全域 refuses an existing symbol.
- Questions go through L-Echo (no question box here). A selection handed over is read only: every rewrite is
  refused. 做註記 becomes an annotation only after he confirms.
- L-Paper and L-Slide read `papers/<sha256>/*.json` and the PDFs straight from disk: a schema change here
  changes both readers.
- L-Echo's 加入知識庫 on a selection from here reads the page number back from the scope the page sent
  (第 n 頁…): keep that wording.
- `private/shared/my-vocab.json` (`lore.my-vocab/1`) is shared with other apps: a format change breaks
  them. A KB card's own state wins over it; it is not the ignore list.
- Tests never call the real KB, a real model, the `claude` CLI or the keychain (`state(…, isolated=true)`).

**Not tested on real hardware:** the Tauri app, printing, real models and papers, 翻頁 in WKWebView, a real
trackpad swipe.
