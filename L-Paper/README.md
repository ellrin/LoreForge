<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Paper

**Write a LaTeX paper directly on the typeset page, with one registry for every symbol and equation.**

[LoreForge](../README.md) · [Full guide (繁體中文)](docs/guide.zh-TW.md)

![The example paper in the editor](../docs/assets/readme/l-paper.png)

## What you do with it

- Edit text, equations, tables, figures and citations where you see them. No source pane, no compile step while typing; the files stay plain LaTeX.
- Register symbols, equations, abbreviations and labels once (對照表) and insert them from there. A check finds undefined, unused or inconsistent entries.
- Draft from your own sentence patterns and experiment records, then polish a selection. AI text must keep your registered macros.
- Start a paper from a journal template that carries its rules (`Fig.` or `Figure`, caption position, limits, double-blind).
- Review with tracked changes and comments, and run a three-step revision wizard.
- Write a book from papers, PDFs, keywords or cards, with citations.
- Open a `.docx` and edit it where it is, or export PDF, LaTeX or Word.

## With the other apps

- L-Reader gives quotes to cite and papers to write from.
- The symbol registry is shared with L-Slide and L-Brain. L-Brain cards decide which terms to skip or explain.
- L-Slide makes a deck from the paper. L-Lab exports a `.lore.json` record that you load into a draft.
- L-Echo sends notes here. L-Council proposes rewrites that are applied only after you agree.
- In a piece of research ([how it works](../docs/research-flow.md)) L-Paper builds a review from the picked papers and reports how far each section is.

## Make it yours

Your writing material is a private repo at `private/PaperComposer/` (or any folder you choose in the first-run setup). Start from [`private-example/PaperComposer/`](../private-example/PaperComposer/); a filled example is in [`example-workspace/`](example-workspace/README.md).

| Change | Where in the workspace |
|---|---|
| Sentence patterns, vocabulary, rules, example paragraphs, authors | `profile/` |
| Your style notes and code-check word lists | `style/` |
| What the drafting interview asks | `lens/` |
| Journal templates and their rules (the example has lecture notes and review papers) | `publishers/` |
| Prompt overrides | `prompts/` |
| Word templates | `word-templates/` |

The global symbol registry is `private/shared/notation.json`; each paper adds its own. Per-task models: `tasks.toml` beside `~/Library/Application Support/PaperComposer/config.toml`.

## Run it

```sh
cargo run -p pc-server                     # http://127.0.0.1:7878
../scripts/install-apps.sh L-Paper         # the Mac app
```

Without a workspace it opens the example data. Editing, the registry and its checks need no model. Drafting and polishing need a local model (downloaded in setup, or any OpenAI-compatible server) or Claude (subscription or API key; the key stays in the keychain). Or pick another engine in 設定 → 模型 (Codex, Antigravity or your own key; Codex and own keys are tested with fakes only).

| Feature | Also needs |
|---|---|
| PDF export | TeX: MacTeX, or BasicTeX plus the packages in the full guide |
| Word export | Pandoc |
| Editing `.docx` | `sh scripts/fetch-docx-engine.sh` once; PDF from it needs Chrome |

## Limits

- Early development. The page is a live preview; the submitted PDF is compiled by TeX.
- Word mode refuses changes it cannot carry into the original file and asks what to do.
- The Windows build and font substitution on a real TeX are not verified on real hardware.
- The interface is in Traditional Chinese.

## For developers

`crates/core`, `crates/server`, `apps/desktop`, `ui/` (no build step). Test: `cargo test -p pc-core <filter>`, `cargo test -p pc-server <filter>`, `node ui/docx/tests/session.test.js`. Docs: [notes](CLAUDE.md), [long papers](../docs/long-paper.md), [books](../docs/book.md), [Word mode](../docs/word-mode.md), [notation registry](../commons/crates/lore-notation/README.md).

## Acknowledgments

Editor patterns are inspired by and adapted from [WordCraft](https://github.com/storytold/wordcraft) (floating format bar, `/` insert and `⌘K` palette, table controls, context menus, revision tooltips, word count, Focus Mode) and [DeckCraft](https://github.com/storytold/deckcraft) (flow-diagram canvas, connectors, snap guides, chart data editing). Copyright (c) 2026 ArtCraft Team and the respective contributors, `MIT OR Apache-2.0`, used under the MIT License. The `.docx` editor is SuperDoc (AGPL-3.0), downloaded by script and not part of this repo.

## Development notes

Developed by ellrin with Claude (Anthropic); the code is written in claude.ai and Claude Code.
