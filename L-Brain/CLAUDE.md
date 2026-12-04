# L-Brain — notes for Claude Code

Personal knowledge base, Rust, local-first, with a Mac app (Tauri). Design:
`../private/shared/docs/ecosystem-design.md` (author's private notes) §3 and §4; the hub: `../docs/brain-hub.md`.

## Commands

```sh
cargo test -p kb-server <filter>        # kb-server API tests, offline
cd ../commons && cargo test -p kb-core -p lore-store
cargo run -p kb-server                  # http://127.0.0.1:7700, mounts ../private/KnowledgeBase
cargo run -p kb-server -- --space <dir> --member ellrin --port 7700
cargo run -p kb-server --example isolated_server -- <empty folder> <port>   # for tests and screenshots
cargo run -p knowledgebase              # desktop window (Tauri); not in default-members
../scripts/install-apps.sh L-Brain      # build the .app, install to /Applications, Dock
scripts/install-launchd.sh              # start kb-server at login
```

## Layout

- `../commons/crates/kb-core` (nodes, index, term scanner, learning states) and `lore-store` (spaces, members, assets).
- `crates/server` (`kb-server`): axum on 127.0.0.1:7700; card drafts, reminders, the daily e-mail, the hub,
  閱讀筆記 (`../docs/reading-notes.md`).
- `apps/desktop` (`knowledgebase`): Tauri shell.
- `web/`: static HTML/CSS/JS on the shared shell (`../docs/shell.md` §F), no build step. The server sends it
  with `Cache-Control: no-cache` so the desktop app never shows stale files.
- `../private-example/KnowledgeBase/`: starting layout of a personal space.

## Rules

- Household spaces are only ever created in temp dirs by tests; the real one will live in the
  JELearner shared repo (`knowledge/`).
- Never overwrite a user's file (`free_path`, `copy_missing`); writes are atomic.
- Files are the source of truth: `nodes/<id>.json` (content only), `progress/<member>/<id>.json`
  (learning state). The index is rebuilt from them; L-Chron reads it.
- Renaming never renames files. Delete = move to `<space>/trash/`.
- Every write names its space. Only `share(id, to_space)` moves content between spaces (a
  copy with a new id). Household cards never link to or record personal ids; the relation is
  kept on the personal side (`copies`).
- 待審區 cards (`<space>/pending/`) are not nodes: never in list, search or review.
- Card drafts: 知識建立一定要上網查, so a web search is required and Claude only (the local model cannot
  search); a draft is never saved.
- Other apps rely on: port 7700 (L-Deck's widget `../L-Deck/desktop/widgets/knowledge.js`);
  `lore-kb://node/<id>` (L-Deck's card widget); the notification slots (L-Deck claims one, else kb-server shows it
  after `grace_minutes`); `PUT /api/tags` (L-Shelf's `kb-tags` writes the vocabulary); category `lr.notes`
  (one item per paper, written by L-Reader's 輸出筆記). A card's colour is its first domain's (`--g1…--g12`),
  so at most 12 domains.
- Tests never touch the real iCloud folder; reminders and the digest use a mock SMTP server, a fake runner
  and `Reminders::isolated` (no keychain, no env).

**Not tested on real hardware:** fetching iCloud placeholders (`brctl download`), real Gmail, real
notifications, launchd.
