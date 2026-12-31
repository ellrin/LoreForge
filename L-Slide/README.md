<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Slide

**Edit PowerPoint files without damaging them, and turn a paper into a deck.**

[LoreForge](../README.md) · [Full guide (繁體中文)](docs/guide.zh-TW.md)

![Editing a deck](../docs/assets/apps/slide-1.jpg)

<details>
<summary>More pictures</summary>

![Choosing a layout](../docs/assets/apps/slide-2.jpg)

![A page of picture and text](../docs/assets/apps/slide-3.jpg)

</details>

## What you do with it

- Open a `.pptx` where it lives; edits are written back to it. Untouched slides stay byte-identical.
- Format text with style tags and palette colours from a style pack, so a deck stays consistent.
- Turn a paper into a report deck: approve the outline, then get figures, native tables and equations, and references.
- Make a deck from a folder of figures or a LaTeX paper (從資料夾匯入／建立): adjust the outline and layouts first, or build it at once.
- Change one page by telling L-Echo what to change, and polish selected text with a visible diff.
- Draw shapes, connectors, flow figures, charts and moving equations.
- Build step-by-step reveal pages from one slide.
- Present with a presenter view, slide picker and laser; export PPTX or PDF.

## With the other apps

- Papers come from L-Reader and L-Paper (read only). The symbol registry is shared with them.
- L-Echo changes the current page and polishes text, applied only when you agree.
- L-Brain's figure library can open a module here.
- In a piece of research ([how it works](../docs/research-flow.md)) L-Slide makes the deck from the paper or from L-Lab's record, in its own dialog. Numbers from a record are checked at the outline step.

## Make it yours

Tool data lives in `private/SlideComposer/`, seeded from [`private-example/SlideComposer/`](../private-example/SlideComposer/): one blank style, three layouts and a few flow-figure modules and themes.

| Change | Where in `private/SlideComposer/` |
|---|---|
| Style pack: colours, text tags, components | `styles/<id>/style.toml`, `base.json` or `template.pptx` |
| Your own slide layouts | `arrangements/` |
| Lines from your past decks, so generated text sounds like you | `voice/` |
| Flow-figure modules, templates, themes | `flow/` |

Fonts you do not have: substitutes in `private/shared/fonts.toml`, or font files in `private/shared/fonts/`. The bound `.pptx` stays where you keep it; `decks/` is a cache.

## Run it

```sh
cargo run -p sc-server                     # http://127.0.0.1:7880
../scripts/install-apps.sh L-Slide         # the Mac app
```

Editing, presenting and export need no model. Paper-to-deck and page changes need Claude by default. PDF export needs Chrome; equations need pandoc.

Keys: `⌘O` open, `⇧⌘S` save as, `⌘Enter` show from this slide, `⇧⌘Enter` from the start, `G` pick a slide, `L` laser, `B` black screen. Before the first overwrite, the original is copied to `.<name>.original.pptx` beside it.

## Limits

- Missing fonts are substituted, so some lines wrap differently than in PowerPoint.
- Picture effects, shadows and pattern fills are not drawn. Charts, SmartArt and OLE objects from a file are kept but may not be movable.
- The interface is in Traditional Chinese.

## For developers

`crates/core`, `crates/server`, `apps/desktop`, `web/` (no build step); the canvas is `commons/crates/lore-canvas`. Test: `cargo test -p sc-server <filter>` or `-p sc-core`. Docs: [notes](CLAUDE.md), [paper to deck](../docs/paper-deck.md), [plots](../docs/plot.md), [flow figures](../docs/flow-figures.md).

## Acknowledgments

Canvas, connector and diagram editing patterns are inspired by and adapted from [DeckCraft](https://github.com/storytold/deckcraft), Copyright (c) 2026 ArtCraft Team and the DeckCraft contributors, `MIT OR Apache-2.0`, used under the MIT License: drag handling, connector hit-testing, right-click menus, step-and-repeat duplication, object cycling, snap guides, inline flow and chart editing.

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
