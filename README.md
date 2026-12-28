<h1 align="center">LoreForge</h1>

<p align="center"><b>Productivity tools for academics, from a loose idea to a finished talk.</b></p>

<p align="center">Eleven Mac apps that work from what you already know.<br>Your knowledge is kept as files on your Mac, in your own private git repository.</p>

<p align="center"><a href="https://ellrin.github.io/LoreForge/">Interactive map</a> · <a href="#quick-start">Install</a></p>

## How the apps work together

Follow the numbers 1 to 7: that is one piece of research, from the first plan to the talk. Solid lines are its path; dashed lines are help along the way.

<p align="center"><img src="docs/assets/readme/research-map.svg" alt="One research through the apps: L-Echo takes the idea, L-Chron plans it, your knowledge in L-Brain says what is missing, L-Reader and L-Course fill the gaps, L-Lab runs the experiments, L-Paper writes, L-Slide presents. Beside them, L-Council sends decisions to L-Chron, L-Shelf finds files, and L-Deck shows the cards that are due." width="100%"></p>

**L-Brain**, in the middle, holds what you know, so the reading, teaching and writing apps can tell which terms are new to you. **L-Echo** is the one you talk to: it follows the app in front (all but L-Course and L-Deck, so far) and changes something only after you agree.

## Three ways through it

A *research* is one record with seven stages: plan, what you know, literature, teaching, experiment, paper, deck. Start one in L-Chron, or by telling L-Echo your idea. Each stage has its page in the app that does the work, and the line of stages at the top of that page takes you to the next app. [How it works](docs/research-flow.md).

### A new idea to a research plan

1. Tell [L-Echo](L-Echo/README.md) the idea. It asks once, and opens an app only after you confirm.
2. [L-Chron](L-Chron/README.md) turns it into a name, a question and dates.
3. [L-Brain](L-Brain/README.md) lists the concepts it needs and which of them your cards say you know.
4. [L-Reader](L-Reader/README.md) searches for papers and fetches the ones you pick.
5. [L-Course](L-Course/README.md) drafts a course for what you do not know yet.

<p align="center">
  <img src="docs/assets/readme/l-brain.png" alt="L-Brain: the concepts a research needs, sorted into not known, learning and known" width="49%">
  <img src="docs/assets/readme/l-reader.png" alt="L-Reader: papers found for the research, picked one by one" width="49%">
</p>

### An experiment to a paper and a deck

1. In [L-Lab](L-Lab/README.md), start a run on a Mac or a Linux machine over SSH. It goes on in `tmux`; you watch it, read its log or stop it from the page.
2. L-Lab computes the comparisons in code and exports a `.lore.json` record.
3. In [L-Paper](L-Paper/README.md), load the record into a draft. The research page shows how far each section is.
4. In [L-Slide](L-Slide/README.md), make a deck from the paper or from the record. Numbers from a record are checked at the outline step.

<p align="center">
  <img src="docs/assets/readme/l-lab.png" alt="L-Lab: five experiments compared, one of them running" width="49%">
  <img src="docs/assets/readme/l-paper.png" alt="L-Paper: the example paper in the editor" width="49%">
</p>

### Settle a hard question

1. In [L-Council](L-Council/README.md), put a topic or a paper in front of several AI specialists. Formulas are typeset.
2. Open the meeting record, tick the conclusions, decisions and to-dos, and press 「帶進研究」.
3. [L-Chron](L-Chron/README.md) keeps them with the research.
4. The research panel (RES) of [L-Deck](L-Deck/README.md) shows where the research stands, on your desktop.

<p align="center">
  <img src="docs/assets/readme/l-council.jpg" alt="L-Council: specialists around a paper, with a formula" width="49%">
  <img src="docs/assets/readme/l-deck.png" alt="L-Deck: how far each research is, on the desktop" width="49%">
</p>

<a id="03-the-apps"></a>

## The apps

| App | What it does | Works with |
|---|---|---|
| [L-Brain](L-Brain/README.md) | Knowledge cards, one file each, asked again before you forget them | L-Reader, L-Echo and L-Course send it new cards; L-Paper, L-Slide and L-Deck read them |
| [L-Reader](L-Reader/README.md) | PDF reader that marks the terms you do not know yet | Marks terms from L-Brain; gives quotes to L-Paper and papers to L-Slide and L-Course |
| [L-Paper](L-Paper/README.md) | LaTeX editor on the typeset page, with one registry for symbols and equations | Takes quotes from L-Reader and records from L-Lab; L-Slide makes a deck from the paper |
| [L-Slide](L-Slide/README.md) | PowerPoint editor that keeps files intact, and decks from papers or experiment records | Takes papers from L-Paper and L-Reader, and records from L-Lab |
| [L-Echo](L-Echo/README.md) | Study partner in the corner of the desktop that knows your cards | Reads L-Brain cards, finds files through L-Shelf, saves notes to L-Paper |
| [L-Chron](L-Chron/README.md) | What you did, toward which goal, and how far you are | Keeps the research the other apps report to; takes decisions from L-Council; L-Deck shows it |
| [L-Course](L-Course/README.md) | A field taught as a small 3D academy built from its papers | Takes papers from L-Reader; sends concepts to L-Brain and book outlines to L-Paper |
| [L-Lab](L-Lab/README.md) | Experiments on your Mac or a GPU server: runs, numbers, tables | Sends results to L-Paper and L-Slide, and progress to L-Chron |
| [L-Council](L-Council/README.md) | Round table with several AI specialists about a paper or a question | Revises papers in L-Paper; sends literature to L-Reader and decisions to L-Chron |
| [L-Shelf](L-Shelf/README.md) | Catalog of the files on your Mac; on first start you pick folders and scan | Opens files in L-Reader, L-Slide and L-Paper; L-Echo searches it |
| [L-Deck](L-Deck/README.md) | Your desktop as a board of widgets, with a research panel | Shows L-Brain cards, L-Chron research, L-Course steps and L-Lab runs |

## Quick start

You do not need to write code, but you do need an AI agent: it installs LoreForge for you.

**Before you start, have these three:**

- A Mac. The apps are built and used on Apple Silicon; L-Deck needs macOS 14 or later. The interface is in Traditional Chinese.
- A [GitHub](https://github.com/signup) account. What you know is backed up there, in a repository only you can see.
- Any AI agent that can run commands on your Mac, signed in with your own subscription: [Claude Code](https://claude.com/claude-code), [Codex](https://openai.com/codex/) or [Antigravity](https://antigravity.google).

**Then copy this text and paste it to your agent:**

```text
Install LoreForge on this Mac for me: https://github.com/ellrin/LoreForge

Talk to me in my language, one step at a time, in plain words. Ask me before you
install a program, create anything on GitHub, or sign in. I do every sign-in myself;
never ask me to paste a password, key or token into this chat.

1. Clone it to ~/LoreForge, or where I say. Not in a folder that iCloud syncs, and it
   must not be moved later. Read README.md.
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
6. Ask me which apps I want; the table "The apps" in README.md says what each one does.
   Read the README of those apps and tell me which extra tools they use, and what I
   lose without them. Then run `cargo install tauri-cli --version "^2" --locked` and
   `scripts/install-apps.sh --no-dock APP APP`.
7. Open one app and make sure it starts. Run `scripts/sync.sh --status`, and check once
   more that my repository is PRIVATE.
8. Tell me what you installed, what failed, how to back up (`scripts/sync.sh`), and how
   to update (`git pull`, then `scripts/install-apps.sh` again).

Never put anything from the `private/` folder into the public LoreForge repository.
```

**Check it yourself at the end:** open your `LoreForge-private` page on GitHub. It must say **Private** beside the name. If it says Public, stop, and change it under Settings before you write anything.

<details>
<summary><b>Install by hand instead</b></summary>

<br>

You need Xcode command line tools, git with `user.name` and `user.email` set, python3 (commit checks), [Rust](https://rustup.rs) 1.88 or newer, and Node 20.19 or newer for L-Course only.

```sh
git clone https://github.com/ellrin/LoreForge.git && cd LoreForge
scripts/setup.sh                            # asks a few questions; Enter skips one
cd L-Brain && cargo run -p kb-server        # one app in the browser: http://127.0.0.1:7700
```

`setup.sh` installs nothing and overwrites nothing, so it is safe to run again (`--check` only reports). It:

1. says what is missing, and which of `claude`, `agy` and `codex` are signed in;
2. writes your profile (id, name, field);
3. copies the starter folders into `private/`;
4. starts your list of private words and turns the commit hooks on;
5. makes `private/` a git repository, and can connect it to a private remote.

**Install the Mac apps** (run from the repo root). This builds them, installs to `/Applications` (L-Deck to `~/Applications`) and adds them to the Dock:

```sh
cargo install tauri-cli --version "^2" --locked
scripts/install-apps.sh                     # all eleven
scripts/install-apps.sh L-Slide L-Brain     # or only some
sh scripts/set-default-apps.sh              # optional: .pdf → L-Reader, .pptx → L-Slide, .docx/.tex → L-Paper
```

</details>

Do not move the repo after installing: the apps find `private/` from the folder they were built in. If you move it, install again.

<details>
<summary><b>Keep permissions across reinstalls: a local signing certificate</b></summary>

<br>

When the keychain has a code-signing certificate named "LoreForge Local", the install script signs the apps with it (otherwise ad-hoc). With a fixed identity, macOS remembers the microphone, personal voice and keychain permissions across reinstalls. Create it once per Mac. It is self-signed, needs no developer account, and the private key stays in the keychain:

```sh
cat > /tmp/lf.cfg <<'EOF'
[req]
distinguished_name = dn
x509_extensions = ext
prompt = no
[dn]
CN = LoreForge Local
[ext]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
EOF
/usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -keyout /tmp/lf.key -out /tmp/lf.pem -days 3650 -config /tmp/lf.cfg
/usr/bin/openssl pkcs12 -export -inkey /tmp/lf.key -in /tmp/lf.pem -name "LoreForge Local" -out /tmp/lf.p12 -passout pass:tmp
security import /tmp/lf.p12 -k ~/Library/Keychains/login.keychain-db -P tmp -T /usr/bin/codesign
rm /tmp/lf.key /tmp/lf.p12 /tmp/lf.cfg /tmp/lf.pem
```

</details>

## Your own private repo

The programs are public. What you write and know is private.

- `private/` holds it: cards, notes, papers, slide styles, characters, experiment records.
- This repository ignores all of `private/`, and the commit hook rejects it. Nothing under it can be committed here.
- An app starts with a copy of [`private-example/<App>/`](private-example/README.md), made by `setup.sh` or on first run. It reads and writes only `private/`.
- `setup.sh` makes `private/` one git repository. If folders inside it are already repositories of their own, it leaves them that way.
- `scripts/sync.sh` backs up either layout: secret scan, commit, pull with rebase, push. It never forces and refuses a public remote. `--status` only shows.

```sh
scripts/sync.sh --status
scripts/sync.sh
```

Some data stays on the computer and outside this sync, such as the PDF library, the L-Shelf catalog and L-Lab's host addresses.

<details>
<summary><b>About the names</b></summary>

<br>

Folders, windows and app bundles use the `L-` names. Identifiers that existing data depends on keep the original ones: the `private/<App>/` folders, `~/Library/Application Support/<App>/`, keychain services, environment variables (`KB_*`, `LOREREADER_*`, `PAPERCOMPOSER_*`, `SLIDECOMPOSER_*`), crate names and bundle ids. Code finds these places with [`commons/crates/lore-home`](commons/crates/lore-home/), never with a hard-coded `../private`.

</details>

## Make it yours

Settings in `private/shared/` apply to every app. To change one, copy it from [`private-example/shared/`](private-example/shared/README.md) and edit the copy.

| What | Where in `private/` |
|---|---|
| Who you are, your field and level, Chinese conversion | `shared/profile.toml` |
| Colour theme (twenty), interface and document fonts | `shared/ui.toml`, `shared/fonts.toml` |
| Your wording and vocabulary | `shared/zhtw-words.txt`, `shared/my-vocab.json` |
| Words that must never be committed here | `shared/deny-words.txt` |
| Card kinds, domains and tags | `KnowledgeBase/kinds.toml`, `tags.json` |
| Sentence patterns, style, journal templates, prompts | `PaperComposer/` |
| Slide style packs and layouts | `SlideComposer/styles/`, `arrangements/` |
| Characters and specialists | `LoreEcho/characters/`, `LoreCourse/characters/`, `LoreCouncil/roles/` |
| Project starters | `LoreChron/starters/` |

L-Deck widgets and themes are files beside its code: see [its README](L-Deck/README.md).

## Models

Set in 設定 → 模型 in L-Brain, L-Reader, L-Paper, L-Slide, L-Echo, L-Chron, L-Course, L-Lab and L-Council. One switch, 主要用, moves them all to one engine; 自動 keeps each step's own order.

| Engine | Where the sign-in or key lives |
|---|---|
| Claude subscription | Claude Code's own sign-in (`claude`) |
| Claude API key | macOS keychain, service `LoreForge` |
| Codex | The Codex CLI's own sign-in |
| Antigravity | The `agy` CLI's own sign-in |
| Your own key for an OpenAI-compatible service | macOS keychain only, service `LoreForge` |
| Local model (GGUF, llama.cpp) | No key. Files under `LOCAL_LLM_HOME` |

Codex and own-key services have been tested with fakes only, never against the real services. Not every engine can do every task: some need web search or pictures.

No key, password or token is stored inside LoreForge. The local model is one `llama-server` shared by all apps ([details](docs/local-models.md)).

## Leak guard

`setup.sh` turns it on (`sh scripts/install-hooks.sh` does the same). Before each commit, the hook rejects private directories and runtime data, words from your `deny-words.txt`, files over 5 MiB and, with [gitleaks](https://github.com/gitleaks/gitleaks) installed, secrets. The exact rules are in [`check-index.py`](scripts/hooks/check-index.py). It is a safety net: read what you commit.

## Limits

- A personal project under active development. Several apps are early; each README lists its limits.
- L-Lab's runs are tested against fake hosts, never yet against a real remote one.
- Built and used on macOS. L-Paper documents a Windows build; it is not verified on real hardware.
- The interface is in Traditional Chinese.

More: [design notes](docs/), [shared crates](commons/), each app's `docs/guide.zh-TW.md` where it has one.

## License

MIT, see [`LICENSE`](LICENSE).

## Acknowledgments

Selected interactive canvas, diagram, slide, and manuscript editing UX patterns in LoreForge (`lore-flow`, `L-Slide`, and `L-Paper`) are inspired by and adapted from:

- **[DeckCraft](https://github.com/storytold/deckcraft)** — Copyright (c) 2026 ArtCraft Team and the DeckCraft contributors, dual-licensed under `MIT OR Apache-2.0` (used under the MIT License). Informed our canvas selection, glued connector routing & deletion, smart alignment guides, step-and-repeat duplication, right-click context menus, and spreadsheet-style chart editing UX.
- **[WordCraft](https://github.com/storytold/wordcraft)** — Copyright (c) 2026 ArtCraft Team and the WordCraft contributors, dual-licensed under `MIT OR Apache-2.0` (used under the MIT License). Informed our floating selection toolbar, quick-insert command palette, hover table `+` row/column controls, context-aware right-click menus, revision tooltips, selection word counts, and distraction-free Focus Mode.

*(No brand marks, wordmarks, or proprietary trademarks from either project are used.)*

## Development notes

This project is developed together with AI: Claude (Anthropic), with the code written in claude.ai and Claude Code, and for L-Course also Astra (the first front end and the art) and Neon (architecture, lesson design and UI review).
