<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Course

**Learn a field as a small 3D academy built from its reviews and newest papers.**

[LoreForge](../README.md)

![The street of a course by day](../docs/assets/apps/course-1.jpg)

<details>
<summary>More pictures</summary>

![A lecture hall](../docs/assets/apps/course-2.jpg)

![A lesson](../docs/assets/apps/course-3.jpg)

![The campus at night](../docs/assets/apps/course-4.jpg)

![The street at night](../docs/assets/apps/course-5.jpg)

</details>

## What you do with it

- Name a field or pick review papers, approve the syllabus it drafts, and get a street of lessons on a map.
- Take lessons that show how an idea came about, what it changed and what is open. Claims link to a page of the source; anything without one is marked as the teacher's addition.
- Guess before the answer is told, find the cause of a fault yourself, and explain back what you learned.
- Review what is due: a hall goes dark and lights up again when you still know it.
- Add a paper by link, PDF or topic, make a course from a folder of papers, or let a course look for new ones.
- Keep a study room with the notes of every lesson.
- Switch between day and night (切換淺色／切換深色).

## With the other apps

- Concepts become L-Brain cards, and L-Brain alone decides when they are reviewed.
- L-Reader sends a paper here (「送到 L-Course」), and sources open there at the page.
- L-Chron gets a study plan. L-Deck shows today's step. L-Paper can turn a course into a book outline. L-Council can look at a syllabus before you approve it.
- In a piece of research ([how it works](../docs/research-flow.md)) it drafts a course for the concepts you do not know. Open this page from the research in L-Chron, or ask L-Echo:

<details>
<summary>What a course for a research would teach</summary>

![What a course for a research would teach](../docs/assets/readme/l-course.png)

</details>

## Make it yours

Your data is `private/LoreCourse/`, seeded from [`private-example/LoreCourse/`](../private-example/LoreCourse/) (a sample world, one demo mentor, a sample player).

| Change | Where |
|---|---|
| Your own courses | `private/LoreCourse/packs/` with an `index.json`; used instead of the bundled packs |
| A new course by hand | copy [`packs/_template`](packs/_template) there |
| Characters who teach | `private/LoreCourse/characters/<id>/` |
| Progress and margin notes | `private/LoreCourse/players/<id>/` |
| Your member id | `private/shared/profile.toml` |

The repo ships one short example course and the template in [`packs/`](packs/).

## Run it

```sh
cd web && npm install && npm run build && cd ..
cargo run -p crs-server                    # http://127.0.0.1:7910
cargo run -p crs-server -- --mock          # try it without touching your data or the other apps
../scripts/install-apps.sh L-Course        # the Mac app
```

Needs Node for the web build. Finding papers and writing lessons need the network and a model; lessons already on a street work without them.

## Limits

- Search for reviews can rank loosely related papers high, and a topic line can come out short.
- When full text cannot be fetched, a lesson says it read only the abstract.
- The Mac app, spoken lectures and dictation, a real L-Chron, and smoothness on a machine with a GPU are not verified on real hardware.
- The interface is in Traditional Chinese.

## For developers

`crates/crs-core`, `crates/crs-server`, `crates/crs-cli`, `web/` (Vite, TypeScript), `contracts/`, `packs/`. Test: `cargo test -p crs-core <filter>`, `-p crs-server <filter>`; `cd web && npm run build && npm test`. Docs: [what was tested](docs/testing.md), [UI tuning](docs/uiux-tuning.md), [notes](CLAUDE.md).

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
