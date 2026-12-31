<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Chron

**Record what you did, toward which goal, and see how far you are.**

[LoreForge](../README.md)

![The overview L-Chron opens on: progress, daily entries, and a city that grows with them](../docs/assets/apps/chron-1.jpg)

<details>
<summary>More pictures</summary>

![The dashboard of a project](../docs/assets/apps/chron-2.jpg)

![The timeline](../docs/assets/apps/chron-3.jpg)

![A trip as a project](../docs/assets/apps/chron-4.jpg)

</details>

## What you do with it

- Start a project from scratch or from a starter (research, language, health, travel, stocks), or answer a few questions and let a model draft it.
- Type or say one line, check the preview card, and save it as an entry, a number or a milestone.
- Track milestones with or without deadlines, including ones counted from a key date such as an exam.
- Read a timeline by day, week or month with summaries.
- Bind git repositories to a project, and their progress goes into it.
- Follow feeds and pages: only a two or three sentence summary and a link are kept.
- Choose a dashboard layout out of three generated ones, each with its own picture.

## With the other apps

- Reads L-Brain cards, L-Reader reading progress and the L-Shelf catalog to count progress.
- L-Echo records entries and shows what is due. L-Course writes study plans and L-Lab experiment milestones.
- Writes reminders to the macOS Reminders app, list 「L-Chron」.
- In a piece of research ([how it works](../docs/research-flow.md)) it turns an idea into a name, a question and dates; the stages are milestones. Open this page with the 「研究」 tab of the project:

<details>
<summary>A research with its seven stages and dates</summary>

![A research with its seven stages and dates](../docs/assets/readme/l-chron.png)

</details>

## Make it yours

Data is `private/LoreChron/`, seeded from [`private-example/LoreChron/`](../private-example/LoreChron/). The program knows no topic: topics are project data.

| Change | Where in `private/LoreChron/` |
|---|---|
| Daily review time, tag aliases | `chron.toml` |
| Your own starters (same layout as the examples) | `starters/<id>/` |
| Project settings, dates, layouts, sources | in the app |

Models are chosen in the app's model settings. By default they use Claude and Google models through the `agy` command line tool.

## Run it

```sh
cargo run -p ch-server                     # prints its address; --port N picks one
../scripts/install-apps.sh L-Chron         # the Mac app
../scripts/install-chron-schedule.sh       # optional: every 15 minutes, fetch sources, sync reminders, redo summaries
```

The server has no timers of its own: without the schedule, sources run only when you press run. Without a model you can still use starters and add entries, numbers and milestones by hand. Generated pictures need `agy`; a drawn SVG is the fallback.

## Limits

- L-Deck has no widget for your other projects; its research panel (RES) covers research only.
- The Mac app, the background schedule, real Reminders and real models are not verified on real hardware.
- The interface is in Traditional Chinese.

## For developers

`crates/server`, `crates/crawl`, `crates/cli`, `web/`; the data layer is `commons/crates/lore-chron`. Test here: `cargo test -p ch-server <filter>`, `-p ch-crawl <filter>`; data layer: `cargo test -p lore-chron <filter>` in `commons/`. Docs: [notes](CLAUDE.md), [design](../docs/l-chron.md), [API](../docs/l-chron-api.md).

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
