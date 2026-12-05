# L-Echo — notes for Claude Code

Personal learning companion: a small round bubble on the desktop that opens into a
visual-novel-like window: the character's full body on the left, the conversation on the right. Rust server + Tauri shell.
Design: `../docs/loreecho.md` (L-Brain cards §3, 功能列表 §4/§4a); the app in front: `../docs/echo-focus.md`.

## Commands

```sh
cargo test -p le-server <filter> # unit + API tests, offline
cargo run -p le-server           # http://127.0.0.1:7860, data ../private/LoreEcho
cargo run -p loreecho            # desktop bubble (Tauri); not in default-members
cargo test -p loreecho           # geometry, Info.plist, capability (needs the WebView libraries)
../scripts/install-apps.sh L-Echo   # build the .app, install to /Applications, Dock
LOREECHO_VOICE=1 cargo run -p le-server --example isolated_server -- <empty dir> 7987   # UI with the real voice
LOREECHO_VOICE=paced cargo run -p le-server --example isolated_server -- <empty dir> 7987 --mock "<reply>"   # silent voice with word events (文字跟著聲音)
cargo run -p lore-voice --example check_mac -- <dir>   # (in ../commons) voices, synth → file → transcript, no mic
LOREECHO_LLM_URL=http://127.0.0.1:8080/v1 cargo run -p le-server   # a local OpenAI-compatible server
```

## Layout

- `crates/server` (`le-server`): the axum server; model tasks in `crates/server/tasks.toml`.
- `apps/desktop` (`loreecho`): Tauri shell, server in-process; one frameless, always-on-top window (bubble ⇄ open window).
- `web/`: the page, no build step. Selected text is `selected.js`, the app in front `infront.js`: not
  `selection.js` / `focus.js`, those paths are lore-shell's shared files.
- `../private-example/LoreEcho/`: one neutral character `echo`.

## Rules

- L-Echo never gets in his way: it never covers the main area of the app in front, never takes the
  keyboard focus or pops up by itself. Its window moves into the side area that app offers, at that width,
  without taking the focus. Only his own 交給 L-Echo opens the window for a selection or a page. A
  selection with `quiet` (the page handed it over by itself) never opens, raises or focuses the window.
  The bell never opens the window or speaks.
- The server never writes a conversation anywhere (only what the author confirms in a 功能列表 preview; a
  pending card keeps his first question as `from_conversation`). The conversation lives only in the page;
  collapsing or 新對話 clears it. A turn for the app in front is handed to that app, which keeps it; a
  reply the app asked for as a draft goes back only as he confirmed it.
- Saves go through the target app's API while it runs; a refusal from a running app is shown, never
  followed by a local copy. With the app closed, a note becomes a new file (design §4a), never overwriting
  one, and a drafted card only a pending card in his personal space. A note's LaTeX goes through
  lore-notation's check; an error blocks the save. A card fix never overwrites a card changed meanwhile.
- Card drafts and card fixes come only from a web search (知識建立一定要上網查): refused without a search,
  no local fallback. A drafted card's body ends with 來源 = the pages read.
- An L-Brain request (抽／複習／考我／有哪些卡／記住這個) is answered by code, which picks the cards; the
  model only phrases it.
- A `readonly` selection (a PDF from L-Reader) has no 改寫 chip and no text goes back; its 加入知識庫 is the one
  request back (L-Reader's `/api/lore/card` makes the card).
- His files: a turn whose files are all `cloud_ok` (papers, slide decks; L-Shelf decides) keeps the chosen
  engine and the names; with any other file the local model answers when one can, whatever the chip says,
  and only it gets the names; a cloud model is then only told that some were found.
- L-Chron's today summary in a chat prompt may go to cloud models too (his decision). L-Chron is read through `lore-chron`:
  no L-Chron HTTP, no inbox, no nudge. Reminders are macOS Reminders' business, not L-Echo's.
- Opening another Lore app (`crates/server/src/open.rs`, words in `crates/server/open.toml`, his own in
  `private/LoreEcho/open.toml`): code decides the app and the document, the model only phrases the question,
  and nothing opens before his 「好」 or the button. Only the six apps (not L-Echo, not L-Deck) and their own
  links. A turn for a function of the app in front, about selected text or answering a quiz offers only
  when it names the app. 「幫我打開 xxx 檔案」 (no app) looks the name up in L-Paper, L-Slide and L-Reader and
  needs the whole name or two title words; a closed app is started hidden to list its documents. A file none of
  them has is looked up in L-Shelf's catalog (`find::lookup`, read-only) and, on yes, taken in by its app
  (L-Paper opens the path; L-Reader and L-Slide import it). A Word or text file's name, and any name from
  the catalog, goes to no model (the fixed question). 「確認 xx 時程」 answers today's progress first,
  「新增 xx 時程」 only asks. Tests use a recording fake: never a real launch.
- Voices are system voices only, no Qwen3-TTS.
- The character pictures are shown as they are.
- `apps/desktop/capabilities/default.json` lets the page call `startDragging` only. The icon
  (`apps/desktop/icons/logo.svg` = `../docs/assets/loreecho-logo-draft.svg`) is approved; do not redesign.
  No lore-le:// URL scheme.
- Tests never use real Claude, the `claude` CLI, llama-server or the network.

**Not tested on real hardware:** transparency, the tray, the global shortcut, dragging from the page,
multi-monitor placement; the microphone, permission prompts, live listening, speaking aloud, word timing and
the bundled helper.
