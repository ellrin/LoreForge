<h1 align="center">LoreForge</h1>

<p align="center"><b>Productivity tools for academics, from a loose idea to a finished talk.</b></p>

<p align="center">Eleven Mac apps that work from what you already know.<br>Your knowledge is kept as files on your Mac, in your own private git repository.</p>

## Demo

**[Open the interactive demo](https://ellrin.github.io/LoreForge/)** to see what each app does and how they work together (English / 中文).

<p align="center"><a href="https://ellrin.github.io/LoreForge/"><img src="docs/assets/readme/research-map.svg" alt="One research through the apps: L-Echo takes the idea, L-Chron plans it, your knowledge in L-Brain says what is missing, L-Reader and L-Course fill the gaps, L-Lab runs the experiments, L-Paper writes, L-Slide presents. Beside them, L-Council sends decisions to L-Chron, L-Shelf finds files, and L-Deck shows the cards that are due." width="100%"></a></p>

## Install

Your AI agent does the technical part. You do the three things only you can do.

### What you do

1. **Before:** have these ready.
   - A Mac with Apple Silicon. The apps are in Traditional Chinese.
   - A [GitHub](https://github.com/signup) account. Your knowledge is backed up there, in a repository only you can see.
   - An AI agent you subscribe to, installed on that Mac: [Claude Code](https://claude.com/claude-code), [Codex](https://openai.com/codex/) or [Antigravity](https://antigravity.google).
2. **During:** paste the text below to your agent. Answer its questions, and sign in to GitHub yourself when it asks.
3. **After:** open your `LoreForge-private` page on GitHub. It must say **Private** beside the name. If it says Public, change that under Settings before you write anything.

### What your agent does

Copy this and paste it to your agent:

```text
Install LoreForge on this Mac for me: https://github.com/ellrin/LoreForge

Talk to me in my language, one step at a time, in plain words. Ask me before you
install a program, create anything on GitHub, or sign in. I do every sign-in myself;
never ask me to paste a password, key or token into this chat.

1. Clone it to ~/LoreForge, or where I say. Not in a folder that iCloud syncs, and it
   must not be moved later. Read README.md and docs/guide.md.
2. Run `scripts/setup.sh --check` and install what it says is missing, once I agree.
   Install the GitHub CLI too, let me run `gh auth login`, then run `gh auth setup-git`.
3. Ask me for a short id, my name and my field. Then run
   `scripts/setup.sh --yes --id ID --name "NAME" --field "FIELD"`
   (add `--taiwan` if I write Traditional Chinese).
4. My data needs its own PRIVATE repository. Create it with
   `gh repo create LoreForge-private --private`. If that name is taken, stop and ask me.
5. Check it before anything is uploaded:
   `gh repo view LoreForge-private --json url,visibility`
   Show me the answer. Go on only if visibility is PRIVATE; otherwise stop.
   Then run `scripts/setup.sh --yes --remote URL` with that url.
6. Ask me which apps I want; docs/guide.md says what each one does.
   Read the README of those apps and tell me which extra tools they use, and what I
   lose without them. Then run `cargo install tauri-cli --version "^2" --locked` and
   `scripts/install-apps.sh --no-dock APP APP`.
7. Open one app and make sure it starts. Run `scripts/sync.sh --status`, and check once
   more that my repository is PRIVATE.
8. Tell me what you installed, what failed, how to back up (`scripts/sync.sh`), and how
   to update (`git pull`, then `scripts/install-apps.sh` again).

Never put anything from the `private/` folder into the public LoreForge repository.
```

## More

- [Guide](docs/guide.md): each app, installing by hand, backups, settings, models and known limits.
- [Design notes](docs/) and [shared crates](commons/), for developers.
- MIT, see [`LICENSE`](LICENSE).

## Acknowledgments

Selected interactive canvas, diagram, slide, and manuscript editing UX patterns in LoreForge (`lore-flow`, `L-Slide`, and `L-Paper`) are inspired by and adapted from:

- **[DeckCraft](https://github.com/storytold/deckcraft)** — Copyright (c) 2026 ArtCraft Team and the DeckCraft contributors, dual-licensed under `MIT OR Apache-2.0` (used under the MIT License). Informed our canvas selection, glued connector routing & deletion, smart alignment guides, step-and-repeat duplication, right-click context menus, and spreadsheet-style chart editing UX.
- **[WordCraft](https://github.com/storytold/wordcraft)** — Copyright (c) 2026 ArtCraft Team and the WordCraft contributors, dual-licensed under `MIT OR Apache-2.0` (used under the MIT License). Informed our floating selection toolbar, quick-insert command palette, hover table `+` row/column controls, context-aware right-click menus, revision tooltips, selection word counts, and distraction-free Focus Mode.

*(No brand marks, wordmarks, or proprietary trademarks from either project are used.)*

## Development notes

This project is developed together with AI: Claude (Anthropic), with the code written in claude.ai and Claude Code, and for L-Course also Astra (the first front end and the art) and Neon (architecture, lesson design and UI review).
