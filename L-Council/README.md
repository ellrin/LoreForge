<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Council

**Discuss a document or a question at a round table with several AI specialists.**

[LoreForge](../README.md)

![The meeting room](../docs/assets/apps/council-1.jpg)

<details>
<summary>More pictures</summary>

![Revising a paper](../docs/assets/apps/council-2.jpg)

![Starting a meeting](../docs/assets/apps/council-3.jpg)

</details>

## What you do with it

- Start a meeting from a case: a topic with minutes, research ideas from several PDFs, a project folder, or revising an L-Paper paper.
- Add files (PDF, text, Word, slides) and write the topic; seat two to four domain experts.
- Scroll the projected document: the part on screen is what the experts discuss.
- Type or hold the microphone to talk; click a seat to make that expert answer, and have answers read aloud.
- Let a search seat look things up on the web and ask before writing a card to L-Brain.
- Read formulas typeset in the meeting.
- Have the scribe sort out conclusions, decisions, to-dos and open questions; export the minutes (Markdown) and references (`.bib`).
- With a paper, agree to a rewrite of one paragraph at a time.

## With the other apps

- Reads a paper from L-Paper and writes it only through L-Paper's own routes, after you agree.
- Reads what you know from L-Brain, and sends downloaded literature to L-Reader.
- Uses the echo character of L-Echo.
- L-Course can send a syllabus for review.
- In a piece of research ([how it works](../docs/research-flow.md)) 「帶進研究」 in the meeting record adds the conclusions, decisions and to-dos you tick.

<details>
<summary>What a meeting settled goes to a research</summary>

![What a meeting settled goes to a research](../docs/assets/readme/l-council-research.jpg)

</details>

## Make it yours

Data is `private/LoreCouncil/`, seeded from [`private-example/LoreCouncil/`](../private-example/LoreCouncil/) with five neutral roles: scribe, search, expert, user, echo.

| Change | File in `private/LoreCouncil/` |
|---|---|
| A role: name, traits, voice, may it search the web or edit | `roles/<id>/role.toml` |
| A role's picture | `roles/<id>/picture.<ext>` |
| Model per task | `tasks.toml` |
| Meetings (written by the app) | `meetings/<id>/` |

Each role's cloud model and effort are chosen when you set up the meeting.

## Run it

```sh
cargo run -p lc-server                     # prints its address; --port N picks one
../scripts/install-apps.sh L-Council       # the Mac app
```

A real meeting needs both a cloud model (Claude) for preparation and notes and a local model for speaking (default Qwen3.5 4B, shared with the other apps). It uses your quota. Open the printed address with `?mock` to see the room on sample data without any model.

## Limits

- First version. Creating a new LaTeX or Word document and writing a proposal are not built.
- Writing into a real L-Paper paper, the installed app, the microphone and speech output are not verified on real hardware.
- The interface is in Traditional Chinese.

## For developers

`crates/core` (types, seams, fakes), `crates/server`, `apps/desktop`, `web/`. Test: `cargo test -p lc-core <filter>`, `-p lc-server <filter>`; offline with scripted models. Docs: [notes](CLAUDE.md), [design](../docs/l-council.md).

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
