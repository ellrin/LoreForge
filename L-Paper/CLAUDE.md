# L-Paper — notes for Claude Code

LaTeX paper editor, Rust, local-first, in the browser or as a Tauri desktop app: the paper is edited on the
typeset page, the files stay plain LaTeX, symbols and equations come from the lore-notation registry. It
also edits a .docx where it is (Word 模式) and plain .txt / .md files. Guide and API table:
`docs/guide.zh-TW.md`; designs: `../docs/word-mode.md`, `../docs/long-paper.md` (論文（長）, 潤飾, 骨架 §G),
`../docs/book.md` (寫書).

Data id `PaperComposer` (private folder, the OS config and cache folders, keychain service, env prefix
`PAPERCOMPOSER_`); links `lore-pc://`.

## Commands

```sh
cargo test -p pc-core <filter>            # e.g. docx::patch
cargo test -p pc-server <filter>          # API tests: --test docs_api (files in crates/server/tests)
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

- `crates/core` (`pc-core`): profile, phrase retrieval, checks without a model, paper files; `pc_core::open`
  (LaTeX in place), `pc_core::draft` (drafting, 骨架), `pc_core::book` (寫書), `pc_core::docx`, `pc_core::txt`.
- `crates/server` (`pc-server`): axum on 127.0.0.1 for browser mode and the desktop app; `pc_server::docs`
  (Word 模式 routes), `pc_server::word` (Word → LaTeX, pandoc), `pc_server::book` (the 寫書 job).
- `apps/desktop` (`papercomposer`): Tauri shell; Finder opens .docx .doc .tex .txt .md; `lore-pc://` links.
- `ui/`: static HTML/CSS/JS on the shared shell, no build step; `ui/docx/`
  (Word 模式: the editor in the `editor.html` iframe, `engine.js` adapter, `fake-engine.js` for tests),
  `ui/txt/`, `ui/vault/`.
- `scripts/`: `dev.sh`; fetch, patch and check of the Word 模式 editor.
- `docs/`: the guide, `skeleton-api.md` (骨架 contract), progress notes.
- `example-workspace/`: a full workspace with fictional content.
- `../private-example/PaperComposer/`: the minimal workspace; demo data when none is set.

## Rules

- Workspace: `PAPERCOMPOSER_WORKSPACE`, `PAPERCOMPOSER_PROFILE`, the config folder's `config.toml`, the private
  folder, then a demo copy (`locate` in `crates/server/src/lib.rs`). API tests set `PAPERCOMPOSER_WORKSPACE`,
  `PAPERCOMPOSER_OPENED` and `PAPERCOMPOSER_ENGINES_ISOLATED` to temp paths (e.g. `crates/server/tests/docs_api.rs`).
- LaTeX opened where it is stays as it is; L-Paper adds only `.papercomposer`. Restructuring is an explicit choice
  that first copies every file it touches into `.papercomposer`'s `original` (`pc_core::open`). Paper files are
  written atomically (`pc_core::paper::write_atomic`). Deleting a workspace paper sends it to the Trash; one opened
  in place only leaves the list (`crates/server/src/remove.rs`).
- Word 模式 edits the .docx where it is and saves through `pc_core::docx::patch`: the original, the editor's export
  right after opening (baseline) and its export now are compared; only changed, added or removed paragraphs are
  carried into the original, and the editor's export is never written as it is. What cannot be carried is refused
  with reasons (412, nothing written); the page then asks: a copy beside it, or the whole export (`?whole=1`). A file
  changed outside L-Paper is never overwritten (409); 5 earlier versions stay in the cache (`pc_core::docx::file`).
  Autosave after 3 s idle (`ui/docx/session.js`), ⌘S at once. The LaTeX｜Word switch and .doc conversion make new
  files beside the original.
- The Word 模式 editor is never committed: `scripts/fetch-docx-engine.sh` pins it by sha256 into the gitignored
  `ui/vendor/docx-engine/`; its page connects only to its own origin, telemetry off.
- Generated LaTeX (drafts, 寫書, 潤飾) goes through `notation::check` in `crates/server/src/notation.rs` (the root
  CLAUDE.md's lore-notation rule); its blocking findings are `hardcoded_reference` and `ref_undefined`. Word → LaTeX
  results get `word::reference_findings`. Word 模式 writes docx, outside lore-notation (`../docs/word-mode.md` §4).
- English prose from every path goes through `crates/server/src/guard.rs` (lore-notation `punct`; off unless the
  workspace or shared style files set it).
- Every model call is a lore-llm task: L-Paper's in `crates/server/tasks.toml`, merged with the shared crates' tables
  in `Llm::task_table` (`crates/server/src/llm.rs`); a `tasks.toml` in the config folder overrides per task. An
  engine the user picked is that engine or an error, never a silent fallback. Template conversion is not a task: it
  runs Claude Code sandboxed in a job folder, the uploaded files untrusted (`crates/server/src/convert.rs`).
- 骨架: `docs/skeleton-api.md`, `crates/core/tests/fixtures/skeleton_view.json` and `ui/skeleton-demo.html` change together.
