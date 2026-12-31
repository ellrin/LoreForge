<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Paper

**Write a LaTeX paper directly on the typeset page, with one registry for every symbol and equation.**

[LoreForge](../README.md) · [Full guide (繁體中文)](docs/guide.zh-TW.md)

![The example paper in the editor](../docs/assets/apps/paper-1.jpg)

<details>
<summary>More pictures</summary>

![A figure and its settings](../docs/assets/apps/paper-2.jpg)

![A table](../docs/assets/apps/paper-3.jpg)

</details>

## What you do with it

- Edit text, equations, tables, figures and citations where you see them. No source pane, no compile step while typing; the files stay plain LaTeX.
- Register symbols, equations, abbreviations and labels once (對照表) and insert them from there. A check finds undefined, unused or inconsistent entries.
- Draft from your own sentence patterns and experiment records, then polish a selection. AI text must keep your registered macros.
- Start a paper from a journal template you add, which carries its rules (`Fig.` or `Figure`, caption position, limits, double-blind).
- Review with tracked changes and comments, and run a three-step revision wizard.
- Write a book from papers, PDFs, keywords or cards, with citations.
- Open a folder with a LaTeX paper where it is, or start a paper from a folder of records.
- Open a `.docx` and edit it where it is, or export PDF, LaTeX or Word.

## From experiment records to a full draft

### Step 0: set up once

L-Paper comes with no journals and none of your writing habits. Both are yours to add, and both stay in your private workspace. Every paper after that uses them.

- **Your journal.** In 模板 (Templates), upload the journal's LaTeX template or copy an existing one under a new name. Fill in 投稿規則 (submission rules) from its author guidelines. If you like, let L-Paper read a few of the journal's articles to learn how they are usually built (期刊寫法).
- **Your writing.** Add your sentence patterns, your rules and how long your paragraphs usually are in each section ([Make it yours](#make-it-yours)).

To try the steps first, use the generic templates in the example data (lecture notes, and a review paper in one or two columns).

**Start → Records → Record card → Skeleton → Text → Figures & Tables → Check → Export**

<details>
<summary>Steps 1 to 8, for each paper</summary>

| Step | You | L-Paper (automated) |
|---|---|---|
| 1. Start | Pick a journal template you added and write the paper's core thesis (**Key value**) | Loads that venue's format rules, section word targets, citation density, and figure/table ranges |
| 2. Records | Add experiment notes, tables, and logs (`.md` / files) | Organises them into experiments, structured tables, and a timeline |
| 3. Record card (`公版紀錄`) | Review, correct lab terms, and confirm | Extracts verified numbers into one card per table/figure and maps lab jargon to paper wording |
| 4. Skeleton (`骨架`) | Answer key "why" questions; reorder, split, or drop paragraphs | Allocates per-section paragraph counts from *venue section words ÷ your paragraph length*, applies fixed rhetorical moves, reserves `[Ref. 999]` only when `.bib` references are short, and places qualitative case figures strictly after quantitative Results |
| 5. Text | Press `寫文字` | Writes Results first to lock numbers, then drafts remaining sections paragraph-by-paragraph under punctuation, sentence-length, rhythm, and banned-word guards |
| 6. Figures & Tables | Confirm the 5-step workflow plan (ratio, modules, layout, focus, objects) before drawing | Builds upright-first LaTeX tables (no `\resizebox`, `999` for pending cells), deduplicated data plots (never fabricating values), and editable multi-module `2:1` workflow diagrams |
| 7. Check & Polish | Review marked sentences; optionally run `用字` / `我的風格` per paragraph | Compares prose against the record card for overclaims, odd compounds, and missing citations |
| 8. Export & Update | Export PDF / LaTeX / Word, or upload new `.md` result records later | Writes the abstract last, lists every open mark/placeholder/issue without hiding anything; new `.md` records go through incremental conflict review and rewrite only affected paragraphs |

Key design principles:

- **Fixed rules vs. variable inputs:** Core structure (rhetorical moves, qualitative cases after quantitative Results, no fabricated numbers, no `\resizebox`, 5-step workflow contracts) is enforced in code; section counts, word budgets, figure/table targets, and voice habits adapt automatically when you switch journal templates or update your private style library.
- **5-step workflow diagrams:** Every workflow figure follows **aspect ratio (default `2:1`) → 2–3 semantic modules → arrangement (side-by-side or stacked) → module focus → typed objects & noun-block / verb-line rules**, saved as an editable `FlowSpec` so every arrow, dash style, fill, tint, and label can be fine-tuned in the visual editor.
- **Tables & Result plots:** Tables obey configurable row/column/cell limits and stay upright unless rotation is unavoidable; Result plots (bar, line, forest/CI, scatter, box/violin, heatmap) never fabricate missing data, keep asymmetric intervals intact, skip exact table duplicates, and keep captions free of result numbers.
- **Two gates decide draft quality:** The confirmed **record card** decides what is true; the confirmed **skeleton** decides what goes where before prose is generated.

</details>

What is sent to a model depends on the engine you choose; a local model keeps everything on your computer.

## With the other apps

- L-Reader gives quotes to cite and papers to write from.
- The symbol registry is shared with L-Slide and L-Brain. L-Brain cards decide which terms to skip or explain.
- L-Slide makes a deck from the paper. L-Lab exports a `.lore.json` record that you load into a draft.
- L-Echo sends notes here. L-Council proposes rewrites that are applied only after you agree.
- In a piece of research ([how it works](../docs/research-flow.md)) L-Paper builds a review from the picked papers and reports how far each section is.

## Make it yours (Public defaults vs. Private workspace)

This public repository ships only **minimal, neutral prompts and generic example templates** (no publisher templates, no private journal profiles, and no personal style banks). Everything that tailors the pipeline to your target journal and personal writing voice lives in your own `private/` workspace (starting from [`private-example/PaperComposer/`](../private-example/PaperComposer/); see also [`example-workspace/`](example-workspace/README.md)):

| Layer | What changes when you edit it | Where to add in `private/` |
|---|---|---|
| **Journal templates & rules** | LaTeX class, single/two-column widths, caption placement, word limits, reference format | `private/PaperComposer/publishers/<id>/` |
| **Venue writing profiles** | Target section word counts, citation density, figure/table count ranges, optional per-section `paragraph_words` | `private/PaperComposer/venues/<id>/profile.toml` |
| **Personal voice & L-Brain** | Preferred sentence structures, connectives, exemplars, vocabulary (`prefer`/`avoid`), and sentence limits | `private/PaperComposer/profile/` (plus synced L-Brain categories `pc.patterns`, `pc.expressions`, `pc.wording`, `pc.exemplars`) |
| **Style guards & writing notes** | Allowed punctuation, hyphen whitelist, banned/lab word lists, paragraph word/sentence ranges, table size limits | `private/PaperComposer/style/checks.toml`, `style/*.md`, `rules/root.json` |
| **Flowchart rules & themes** | Panel/colour preferences, object type contracts, typography fit trials, and worked diagram examples | `private/shared/flow/{assist.md, object-types.toml, fit.toml}` (and L-Brain `sc.flowspecs`) |
| **Interview & prompts** | Drafting interview questions, optional prompt overrides, Word export templates | `private/PaperComposer/{lens, prompts, word-templates}/` |

The global symbol registry lives at `private/shared/notation.json` (each paper adds its own). Per-task model routing can be overridden in `tasks.toml` beside `~/Library/Application Support/PaperComposer/config.toml`.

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
- A generated draft is a draft. Section lengths guide the skeleton but are not enforced yet, so check lengths, citations and every marked sentence before you submit.
- Word mode refuses changes it cannot carry into the original file and asks what to do.
- The Windows build and font substitution on a real TeX are not verified on real hardware.
- The interface is in Traditional Chinese.

## For developers

`crates/core`, `crates/server`, `apps/desktop`, `ui/` (no build step). Test: `cargo test -p pc-core <filter>`, `cargo test -p pc-server <filter>`, `node ui/docx/tests/session.test.js`. Docs: [notes](CLAUDE.md), [long papers](../docs/long-paper.md), [books](../docs/book.md), [Word mode](../docs/word-mode.md), [notation registry](../commons/crates/lore-notation/README.md).

## Acknowledgments

Editor patterns are inspired by and adapted from [WordCraft](https://github.com/storytold/wordcraft) (floating format bar, `/` insert and `⌘K` palette, table controls, context menus, revision tooltips, word count, Focus Mode) and [DeckCraft](https://github.com/storytold/deckcraft) (flow-diagram canvas, connectors, snap guides, chart data editing). Copyright (c) 2026 ArtCraft Team and the respective contributors, `MIT OR Apache-2.0`, used under the MIT License. The `.docx` editor is SuperDoc (AGPL-3.0), downloaded by script and not part of this repo.

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
