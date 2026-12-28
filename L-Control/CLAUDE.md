# L-Control

The settings of every Lore app in one place. `cargo run --offline -p ct-server` → http://127.0.0.1:7950.

- It has no settings file of its own: `shared/engine.toml` through `lore-engines`, `shared/ui.toml` through `lore-home`.
  An app of an older version must keep reading what is written here; never add a key only L-Control understands.
- The steps come from each app's `tasks.toml` at build time (`crates/ct-server/src/steps.rs`). `group` and `order` there
  are read by L-Control only. A new app is one line in `APPS` and an icon in `web/icons/`.
- `OWN` in `steps.rs`: steps whose model is kept in the app and wins; the page sends the user there.
- The tools several apps carry (`TOOLS`) are no app of their own: each step is shown once, in the app where the user meets it.
- 備份 pushes only to a GitHub repository that `gh` says is private. L-Echo's folder is never offered (voices, music).
  The account is each folder's own git setting (`lore.backup-account`); the account `gh` uses for the whole computer is never switched.
  Walk through it with a stand-in: `LOREFORGE_TEST_GH` (a script answering as `gh`) and `LOREFORGE_TEST_HUB` (the folder that is GitHub).
- Look: the author chose rings and light over text. Few words, no frames, one set of columns per page.
- Tests use temp folders; never the real `private/`.
