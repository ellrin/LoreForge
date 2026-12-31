<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Brain

**Keep what you know as one card per idea, and be asked again before you forget it.**

[LoreForge](../README.md) · [Full guide (繁體中文)](docs/guide.zh-TW.md)

![The overview L-Brain opens on: how much you have of each kind of knowledge](../docs/assets/apps/brain-1.jpg)

<details>
<summary>More pictures</summary>

![How the cards connect](../docs/assets/apps/brain-2.jpg)

![Writing a card](../docs/assets/apps/brain-3.jpg)

![Review](../docs/assets/apps/brain-4.jpg)

</details>

## What you do with it

- Write cards: title, aliases, domain, summary, and a body in Markdown and LaTeX. `[[Title]]` links to another card.
- Draft a card with a model that searches the web first. The draft is saved only if you save it.
- Review due cards (remembered / forgot / unfamiliar). A new card is asked after 1 day, then 3 days, then 30 and 90.
- Explore the graph: the whole base or one card's neighbourhood, filtered by tag or domain, with playback of how it grew.
- Check the pending list: cards sent by another app wait until you confirm, edit, merge or discard them.
- Open the overview (總覽) to browse other private know-how, such as sentence patterns and figure modules, and to hand in sentences for it to turn into patterns.
- Get due-card notifications and an optional daily e-mail.

## With the other apps

- L-Reader marks the terms of a paper against your cards, and adds cards when you ask.
- L-Paper and L-Slide skip or explain terms by what you know, and share the symbol registry.
- L-Echo answers and quizzes from your cards, and sends drafted cards to the pending list.
- L-Deck shows cards on the desktop. L-Course turns lesson concepts into cards and reviews.
- In a piece of research ([how it works](../docs/research-flow.md)) L-Brain names the concepts it needs and says which you know. Open this page from the research in L-Chron, or ask L-Echo:

<details>
<summary>The concepts a research needs, sorted by what your cards say you know</summary>

![The concepts a research needs, sorted by what your cards say you know](../docs/assets/readme/l-brain.png)

</details>

## Make it yours

Your space is `private/KnowledgeBase/`, seeded from [`private-example/KnowledgeBase/`](../private-example/KnowledgeBase/). The example has no cards, only the layout.

| Change | File |
|---|---|
| Card kinds and their extra fields | `private/KnowledgeBase/kinds.toml` |
| Domains and tag tree | `private/KnowledgeBase/tags.json` |
| Link types declared by apps | `private/KnowledgeBase/apps.toml` |
| Your member id | `private/KnowledgeBase/space.toml`, `private/shared/profile.toml` |
| Colour theme (all apps) | `private/shared/ui.toml` |

Review intervals and extra spaces go in `~/Library/Application Support/KnowledgeBase/config.toml`. Notification times and e-mail are set in the app. The SMTP password goes to the keychain (or, if that fails, a file only you can read).

## Run it

```sh
cargo run -p kb-server                     # http://127.0.0.1:7700
../scripts/install-apps.sh L-Brain         # the Mac app
scripts/install-launchd.sh                 # optional: start the server at login
```

Cards, review, graph and search need no model. Card drafts need Claude (subscription or API key) with web search. Other model tasks can use a local model.

## Limits

- Household (shared) spaces are not finished.
- Candidate-term suggestions in the text scan are still a stand-in.
- At most twelve domain colours.
- iCloud image storage, Gmail delivery, notifications and start at login are not verified on real hardware.
- The interface is in Traditional Chinese.

## For developers

`crates/server` (API), `apps/desktop` (Tauri), `web/` (no build step); the card core is [`commons/crates/kb-core`](../commons/crates/kb-core/README.md). Test: `cargo test -p kb-server <filter>`. Docs: [notes](CLAUDE.md), [knowledge hub design](../docs/brain-hub.md), [reading notes](../docs/reading-notes.md).

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
