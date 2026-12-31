<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Echo

**Talk to a study partner in the corner of your desktop that knows your cards.**

[LoreForge](../README.md) · [Full guide (繁體中文)](docs/guide.zh-TW.md)

<p><img src="../docs/assets/apps/echo-1.jpg" width="270" alt="Asking a question"> <img src="../docs/assets/apps/echo-2.jpg" width="270" alt="What it can do for you"></p>

## What you do with it

- Click the bubble (or press Alt+Space) and chat. Ask to be quizzed, to pick today's review, or to mark something remembered.
- Turn a conversation into a LaTeX note for L-Paper, or into candidate cards for L-Brain. You preview and confirm.
- Jot down an idea, or read sentences aloud one after another to be turned into writing patterns in L-Brain.
- Hand over a selection from another app to ask, rewrite or translate it.
- Ask for a file or an app; it asks before opening anything.
- Ask for something that takes several apps, such as filing a folder and starting a study from it. It shows the steps, runs them in order once you confirm, and can go on from a step that failed.
- Talk by voice (macOS): hold to talk or keep listening, and have replies read aloud.
- Make your own character.

## With the other apps

- Reads L-Brain cards; records "remembered" only while L-Brain is open; new cards go to its pending list.
- Saves notes to L-Paper, works on the page in front in L-Slide or L-Paper, and reads today's status from L-Chron.
- Finds files through L-Shelf. File names that are not papers or slides stay with the local model.
- In a piece of research ([how it works](../docs/research-flow.md)) it offers once to open the app for the next step.

The conversation is kept only while the window is open and is never written to a file.

## Make it yours

Everything is in `private/LoreEcho/`, seeded from [`private-example/LoreEcho/`](../private-example/LoreEcho/) with one neutral character, `echo`.

| Change | File in `private/LoreEcho/` |
|---|---|
| Personality, background, speech style, what it calls you, voice | `characters/<id>/character.toml` |
| Art per state | `characters/<id>/avatar/`, `characters/<id>/full/` |
| Theme song | `characters/<id>/theme.<ext>` |
| Current character, shortcut, voice behaviour | `settings.toml` |
| Extra words that open an app | `open.toml` |
| Model per task | `tasks.toml` |

Characters can also be edited, imported and exported from the gear.

## Run it

```sh
cargo run -p loreecho                      # the desktop bubble
cargo run -p le-server                     # browser mode: http://127.0.0.1:7860
../scripts/install-apps.sh L-Echo          # the Mac app
```

Chat needs a model: a local one, or Claude. Or pick another engine in 設定 → 模型 (Codex, Antigravity or your own key; Codex and own keys are tested with fakes only). Card drafts and card fixes need a web search, so they need a cloud model. Recording an idea needs no model. Point it at your own OpenAI-compatible server with `LOREECHO_LLM_URL`.

## Limits

- In development. Voice is macOS only.
- Through a Claude subscription replies arrive all at once.
- Transparency, tray, global shortcut, window placement, microphone and speech are not verified on real hardware.
- The interface is in Traditional Chinese.

## For developers

`crates/server`, `apps/desktop`, `web/` (no build step). Test: `cargo test -p le-server <filter>`; desktop geometry: `cargo test -p loreecho`. Docs: [notes](CLAUDE.md), [design](../docs/loreecho.md), [app in front](../docs/echo-focus.md).

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
