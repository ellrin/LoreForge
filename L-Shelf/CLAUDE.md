# L-Shelf — notes for Claude Code

Local file catalog: finds files by content (sha256), time axes and labels; files move only through 歸位 (Rules).
Design draft: `../docs/loreshelf.md`. The scan, report, whole text and term pool are `../commons/crates/lore-catalog`.

## Commands

Commands that change anything (move, rename, tag, `--write`, `undo`) or call a model over his files run only when
the author asks; counts and `--dry` runs are free.

```sh
cargo test -p shelf-server <filter>  # offline (temp catalog, fake opener); the CLI's: -p loreshelf-cli
cargo run -p shelf-server  # http://127.0.0.1:7900
cargo run -p loreshelf  # desktop window (Tauri); not in default-members
../scripts/install-apps.sh L-Shelf  # build the .app, install to /Applications, Dock
cd ../commons && cargo test -p lore-catalog -p lore-gitsync
LORESHELF_HOME=/tmp/shelf LOREFORGE_CACHE=/tmp/cache cargo run -p loreshelf-cli -- scan <dir>   # throwaway catalog
../scripts/install-shelf-schedule.sh  # launchd job running `auto` with `--local-only` (default Sundays 03:00; `--hours HH:MM-HH:MM`, default 03:00-06:00)
cd apps/desktop && sips -s format png -Z 1024 icons/logo.svg --out icons/logo.png && cargo tauri icon icons/logo.png -o icons
#   new icon; keep only the files tauri.conf.json lists (+ icon.png, logo.*)
cargo run --release -p loreshelf-cli -- <command>  # no argument prints the usage; the commands:
# scan <dir>...: read-only scan
# report: latest report path
# extract: whole text into the cache
# terms: the term pool from that text and the L-Brain (run from inside LoreForge)
# mastered <dir>...: folders he knows all of (local only)
# known-cards [--write]: their terms → known KB cards; no file names in cards
# known-cards --refill [--write]: quote-only L-Shelf cards get card-content's words, basics go to L-Brain's trash;
#   L-Brain must be open
# study-cards [--write]: terms of the fields he is learning → 不熟 cards
# classify [N] [--cloud]: the local model sorts the pool (hours); --cloud: Haiku, paper / slide terms only
# card-titles: Haiku checks the mastered paper / slide terms and titles the cards
# card-content: Haiku writes each kept card's summary and body; a card never gets PDF quotes; no web search yet:
#   a code to-do, his rule is 知識建立一定要上網查
# kb-tags [--write]: domains and tags for every KB card, only from the vocabulary
# ignore-words [--write]: general words + names → the shared 「這不是術語」 list
# ignore-words --recheck [--write]: words marked general that are not everyday words leave it (`# LoreShelf` lines only)
# plan [<source>]: where each file / folder should go; nothing moves
# move <source> [--dry]: move the rows the rules are sure of
# guess [<source>]: rows the rules left open → the models
# move <source> --model [--dry]: the rows the model placed, only after he looked at the --dry list
# undo: move the last batch back
# labels: search labels for every document, project and dataset
# auto: off-hours scan, extract, labels, Finder tags, plan; moves rows only with `--auto-move` or `auto_move` on;
#   only 03:00–06:00 local (`--hours HH:MM-HH:MM`, no way to switch off): outside it does nothing, at its end it stops
#   (no step starts, the scan, extract and model requests are cut off; answered batches stay saved)
```

## Layout

- `crates/cli` (`loreshelf-cli`): the commands above.
- `crates/server` (`shelf-server`): axum on 127.0.0.1 only: catalog API, search, model tasks, 歸位, background inbox.
- `apps/desktop` (`loreshelf`): Tauri shell, shelf-server in-process on 7900.
- `web/`: the globe page, no build step.
- Catalog (not in this repo): `$LORESHELF_HOME` or `~/Library/Application Support/LoreForge/LoreShelf`.

## Rules

- **Files move only in a batch the author confirms** (歸位). Scans only read (no xattrs written, no Finder tags, no
  renames); placeholders and dataless iCloud files are never opened (no downloads). A move is a rename on the same
  volume (a free name beside a taken one), journaled per batch (a row that would cross volumes is skipped and
  reported); 移到垃圾桶 = a rename into `~/.Trash`, journaled the same way.
- The new tree: every folder name is English; what the rules cannot place stays (never `Archive` by default);
  personal papers go to Personal/…, never inside another folder's move; rows the model placed are never `certain`.
- Open item: in code, `auto` also moves the `filing::auto_movable` rows without a batch confirmation while
  `auto_move` is on (off by default; the drawer's 離峰自動歸位). His word is that nothing moves without his confirmation;
  whether the switch stays is his call, leave it as it is until he says.
- Open item: labels stay for L-Shelf's own search (no Finder tags, his word), but `auto` writes up to 5 of them and
  the 個人資料 tag as Finder tags while `sync_finder_tags` is on, its default (never in `keep` folders, git repos,
  projects, datasets, packages or secret files; code of 2026-12-01, after his word):
  whether it stays is his call, leave it as it is until he says.
- **The catalog is local-only.** It holds names and paths: never in a repo with a remote, never in iCloud Drive or
  this repo, never pushed (hook + `lore-gitsync` refusal). Its git versions only the author's edits; scan output is
  git-ignored, scans never commit. Records merge on rescan, unknown fields are kept, reports never overwrite each
  other.
- A cloud model may read the text of a paper or slide deck (`cloud_ok`), never a file name, path or folder name;
  every other file stays with the local model. Knowledge cards may go to the cloud (his word). `guess` / `labels`:
  the local model first, for every file; then Claude Haiku only for the papers / slide decks it cleared as not
  personal, with the text alone. Files in `personal` folders never go to the cloud. The background inbox (on by
  default) uses local models only.
- A `sensitive` item (證件) is never `cloud_ok` and never gets a search snippet; `secret` names go to
  Personal/Secrets and are never read into full text.
- L-Shelf does not read the keychain (its prompt would stop a background run): Claude through the `claude` CLI,
  else `ANTHROPIC_API_KEY` from the environment.
- Projects, macOS packages and datasets are one record each; their insides are never catalogued file by file,
  except the documents (PDF, Word, slides), which are still files of their own. `build` / `target` /
  `node_modules` are skipped only inside projects.
- A single everyday word is never a term (a basic word is one an ordinary middle schooler knows, a technical sense
  is a term; his word). The term pool never takes the ignore list's words or my-vocab's.
- Opening an `.app` reveals it, never launches it.
