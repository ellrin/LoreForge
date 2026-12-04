# L-Paper — notes for Claude Code

LaTeX paper editor, Rust, local-first, in the browser or as a Tauri desktop app: the paper is edited on the
typeset page, the files stay plain LaTeX, symbols and equations come from the lore-notation registry. It
also edits a .docx where it is (Word 模式) and plain .txt / .md files. Guide and API table:
`docs/guide.zh-TW.md`; designs: `../docs/word-mode.md`, `../docs/long-paper.md` (論文（長）, 潤飾, 骨架 §G),
`../docs/book.md` (寫書).

## Commands

```sh
cargo test -p pc-core <filter>            # e.g. docx::patch
cargo test -p pc-server <filter>          # API tests (crates/server/tests), e.g. --test docs_api
node ui/docx/tests/session.test.js        # page logic on a fake editor; ui/txt and ui/vault tests the same
cargo run -p pc-server                    # browser mode, http://127.0.0.1:7878 (PORT)
cargo run -p pc-server --example isolated_server -- <empty folder>   # throwaway copy; --mock <file>
cargo run -p papercomposer                # desktop window; not in default-members
scripts/dev.sh [pc-server]                # debug run, the API key kept by macOS `security`
../scripts/install-apps.sh L-Paper        # build the .app, install to /Applications, Dock
sh scripts/fetch-docx-engine.sh           # the Word 模式 editor, once after a clone
sh scripts/docx-engine-check.sh           # its adapter in headless Chrome, synthetic files
```

## Layout

- `crates/core` (`pc-core`): profile, phrase retrieval, checks without a model, paper files, drafting, 寫書, docx, txt.
- `crates/server` (`pc-server`): axum on 127.0.0.1 for browser mode and the desktop app.
- `apps/desktop` (`papercomposer`): Tauri shell; Finder opens .docx .doc .tex .txt .md; `lore-pc://` links.
- `ui/`: static HTML/CSS/JS on the shared shell, no build step; `ui/docx/` (Word 模式), `ui/txt/`, `ui/vault/`.
- `example-workspace/`: a full workspace with fictional content.

## Rules

- API tests set `PAPERCOMPOSER_WORKSPACE`, `PAPERCOMPOSER_OPENED` and `PAPERCOMPOSER_ENGINES_ISOLATED` to temp paths.
- LaTeX opened where it is stays as it is; L-Paper adds only `.papercomposer`. Restructuring is an explicit choice
  that first copies every file it touches into `.papercomposer`'s `original`. Paper files are written atomically.
  Deleting a workspace paper sends it to the Trash; one opened in place only leaves the list.
- Word 模式 edits the .docx where it is and saves through `pc_core::docx::patch`: only changed, added or removed
  paragraphs are carried into the original, and the editor's export is never written as it is. What cannot be
  carried is refused with reasons (nothing written); the page then asks: a copy beside it, or the whole export.
  A file changed outside L-Paper is never overwritten. The LaTeX｜Word switch and .doc conversion make new files
  beside the original.
- The Word 模式 editor is never committed: `scripts/fetch-docx-engine.sh` pins it by sha256 into the gitignored
  `ui/vendor/docx-engine/`; its page connects only to its own origin, telemetry off.
- Generated LaTeX (drafts, 寫書, 潤飾) goes through `notation::check` in `crates/server/src/notation.rs`; its blocking
  findings are `hardcoded_reference` and `ref_undefined`. Word → LaTeX results get `word::reference_findings`.
  Word 模式 writes docx, outside lore-notation (`../docs/word-mode.md` §4).
- English prose from every path goes through `crates/server/src/guard.rs` (lore-notation `punct`; off unless the
  workspace or shared style files set it).
- Every model call is a lore-llm task (`crates/server/tasks.toml`; a `tasks.toml` in the config folder overrides
  per task). An engine the user picked is that engine or an error, never a silent fallback. Template conversion
  is not a task: it runs Claude Code sandboxed in a job folder, the uploaded files untrusted.
- 骨架: `docs/skeleton-api.md`, `crates/core/tests/fixtures/skeleton_view.json` and `ui/skeleton-demo.html` change together.
