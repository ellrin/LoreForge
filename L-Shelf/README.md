<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Shelf

**Find any file on your Mac by what you remember about it.**

[LoreForge](../README.md)

![The files around one file](../docs/assets/apps/shelf-1.jpg)

<details>
<summary>More pictures</summary>

![Search](../docs/assets/apps/shelf-2.jpg)

![Browsing by time](../docs/assets/apps/shelf-3.jpg)

</details>

## What you do with it

- On first start, pick the folders and scan them.
- Scan folders into a local catalog. A file is identified by its content (sha256), so duplicates and single copies show up.
- Search by name, first pages of text, category, download site, folder or date, and browse the 3D view and timeline.
- See every date it can find: created, modified, downloaded, last opened, dates inside the document, and the download URL.
- See a project folder (`.git`, `main.tex`, `Cargo.toml`, `package.json` and similar) or a dataset as one entry.
- Open a file in the right app: PDF in L-Reader, `.pptx` in L-Slide, `.docx` and `.tex` in L-Paper.
- Review a filing plan and move files in batches you confirm, with undo. Mark a folder to stay as it is, to be kept whole, or as personal.

## With the other apps

- L-Echo asks it which file you mean.
- It opens files in L-Reader, L-Slide and L-Paper. L-Echo can hand a file it found to one of them.
- It can write card domains and tags into L-Brain, and terms from your folders as cards, from the command line.
- It has no stage of its own in a piece of research.

## Make it yours

- The catalog is in `~/Library/Application Support/LoreForge/LoreShelf`, or `LORESHELF_HOME`. It holds names and paths, so it refuses iCloud Drive, this repo, or any git repo with a remote.
- You choose the folders on first start, or with `scan <dir>`.
- Your category choices and edits are versioned apart from scan output. Filing rules (including folders to keep in place) are set in the app's filing panel.
- The interface theme is `private/shared/ui.toml`. There is no `private/LoreShelf/` folder and no example data.

Two settings change files on disk, so check them:

- Finder tag sync is on by default: the off-hours `auto` job writes up to five labels as Finder tags (not inside projects, datasets or kept folders).
- Automatic filing is off by default. When on, `auto` moves the rows the rules are sure of without a batch confirmation.

## Run it

```sh
cargo run --release -p loreshelf-cli -- scan ~/Downloads   # read-only scan and report
cargo run -p shelf-server                                  # http://127.0.0.1:7900
../scripts/install-apps.sh L-Shelf                         # the Mac app
../scripts/install-shelf-schedule.sh                       # optional weekly off-hours job
```

Scanning, search and rule-based filing need no model. Labels, guessing where unclear files belong and visual search use local models; a cloud model only ever gets the text of papers and slide decks, never names or paths.

## Limits

- A scan never writes, renames or deletes; it does not follow symlinks or download iCloud placeholders.
- macOS may ask for permission for folders such as Downloads.
- The interface is in Traditional Chinese.

## For developers

`crates/cli`, `crates/server`, `apps/desktop`, `web/`; scanning is `commons/crates/lore-catalog`. Test: `cargo test -p shelf-server <filter>` or `-p loreshelf-cli`. Docs: [notes and command list](CLAUDE.md), [design](../docs/loreshelf.md).

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
