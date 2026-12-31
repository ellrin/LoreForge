<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Reader

**Read a paper and see which of its terms you do not know yet.**

[LoreForge](../README.md) · [Full guide (繁體中文)](docs/guide.zh-TW.md)

![An open paper: terms you are learning are marked, and listed on the right](../docs/assets/apps/reader-1.jpg)

<details>
<summary>More pictures</summary>

![The library L-Reader opens on](../docs/assets/apps/reader-3.jpg)

![Following one term through the paper](../docs/assets/apps/reader-2.jpg)

</details>

## What you do with it

- Open a PDF (button, drag in, path, or Finder), or import a whole folder. See terms with no card in red and terms you are learning or remember marked differently.
- Press a button to sort the unknown terms (method, metric, dataset, basic science and so on) and to build reading aids for each paragraph.
- Get a table of the paper's symbols and equations without a model, and see an equation move under sliders.
- Highlight, add notes and text boxes, and save sentences as quotes to cite later.
- Translate a selection, or hand it to L-Echo to ask about it.
- Delete, duplicate, reorder, insert or merge pages. Each result is a new PDF; the original is never changed.
- Export reading notes to L-Brain, or save a copy of the PDF with your annotations.

## With the other apps

- L-Brain supplies your familiarity marks and receives new cards and reading notes.
- L-Paper cites your saved quotes and can write a review from the paper.
- L-Slide makes a paper-report deck from it. L-Course can put it in a course as a lesson.
- L-Echo takes your questions about the selection or the page; the answers are kept with the paper.
- In a piece of research ([how it works](../docs/research-flow.md)) L-Reader searches for papers and fetches the ones you pick. Open this page from the research in L-Chron, or ask L-Echo:

<details>
<summary>Papers found for a research</summary>

![Papers found for a research](../docs/assets/readme/l-reader.png)

</details>

## Make it yours

Notes live in `private/LoreReader/`, seeded from [`private-example/LoreReader/`](../private-example/LoreReader/) (an empty paper folder and an ignore list).

| Change | File |
|---|---|
| Your field and level, which decide what counts as basic | `field` in `private/shared/profile.toml` |
| Words never to mark | `private/LoreReader/ignore-words.txt` |
| Your own vocabulary, counted as known | `private/shared/my-vocab.json` |
| Odd font glyphs to LaTeX | `private/shared/glyphs.toml`, `private/LoreReader/glyphs.toml` |
| Model for each task | the engine tag beside each feature (`private/shared/engine.toml`) |

PDFs are copied to `~/Documents/LoreReader/library`, named by their sha256, and never inside a git repo. Library and export folders can be changed in `~/Library/Application Support/LoreReader/config.toml`.

## Run it

```sh
cargo run -p lr-server                     # http://127.0.0.1:7890
../scripts/install-apps.sh L-Reader        # the Mac app (also a PDF viewer for Finder)
```

Without a model you can still read, annotate, edit pages and build the symbol table. Term sorting, paragraph analysis and translation need a model (local, Claude, or another engine from 設定 → 模型; Codex and own keys are tested with fakes only); card drafts need Claude with web search. Knowledge marks and adding cards need L-Brain running; without it the reader says so and still marks likely terms red.

## Limits

- Prototype. It does not edit PDF content.
- The Mac app, printing, real models and papers, page turning in the app window and trackpad swipes are not verified on real hardware.
- The interface is in Traditional Chinese.

## For developers

`crates/core` (library, PDF work), `crates/server` (API, model tasks), `apps/desktop`, `web/` over pdf.js. Test: `cargo test -p lr-server <filter>` or `-p lr-core`; offline with synthetic PDFs. Docs: [notes](CLAUDE.md), [reading notes](../docs/reading-notes.md).

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
