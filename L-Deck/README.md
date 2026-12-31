<p align="center"><img src="Resources/logo.svg" width="104"></p>

# L-Deck

**Turn your macOS desktop into a board of widgets you write yourself.**

[LoreForge](../README.md)

![The clock on the desktop](../docs/assets/apps/deck-1.jpg)

<details>
<summary>More pictures</summary>

![System load](../docs/assets/apps/deck-2.jpg)

![Calendar](../docs/assets/apps/deck-3.jpg)

![Recent work in your git projects](../docs/assets/apps/deck-4.jpg)

</details>

## What you do with it

- See a clock, system load, network, processes, calendar with reminders, news and a launcher on the desktop.
- Set alarms, and tick off reminders.
- Review L-Brain cards in a rotating panel and get the due-card notification.
- Read a daily summary of recent commits in your git projects.
- Edit the layout: drag, resize, add or remove widgets; switch between three themes.
- Write a widget (a JS file) or a theme (a CSS file); save it and the desktop updates without a rebuild.

## With the other apps

- Card widgets read `private/KnowledgeBase/` directly; the knowledge widget talks to L-Brain while it is open.
- Small widgets show L-Course's next step and L-Lab's running jobs.
- The research panel (RES) shows where your research stands.

## Make it yours

L-Deck keeps its settings beside its code, not under `private/`.

| Change | File |
|---|---|
| Layout and per-widget options | `desktop/layout.json` (personal, not in git) |
| New widget | copy [`desktop/widgets/_template.js`](desktop/widgets/_template.js), without the leading `_` |
| New theme | copy a CSS file and its `.layout.json` in `desktop/themes/` |

The commit summary scans git repos in the folder that holds LoreForge, unless `scanRoots` is set on the `gitlog` widget. It sends branch names and commit subjects to a model: the running local model, else the `claude` command, else `agy`. Set `aiProvider` to `local` or `off` in the widget options to keep them on your Mac.

The launcher's default entries and the news keywords are generic; change them in the app.

## Run it

```sh
./build.sh install       # builds ~/Applications/L-Deck.app and starts it
```

Needs macOS 14 or later on Apple Silicon and the Swift compiler. The installed app reads widgets from this folder. The menu-bar icon edits the layout (`⌘E`), adds widgets, switches theme, reloads and quits. To design in a browser with fake data:

```sh
cd desktop && python3 -m http.server 18765
```

Everything except the commit summary works without a model. The log is `~/Library/Logs/NeonDeck.log`.

## Limits

- Alarms need L-Deck running and the Mac awake.
- With ad-hoc signing, macOS may ask again for calendar and reminder access after a rebuild.
- L-Chron's other projects have no widget yet.
- The interface mixes English headings and Traditional Chinese.

## For developers

`Sources/` (Swift host), `desktop/core`, `desktop/widgets`, `desktop/themes`. There is no test suite: check a change in the browser preview or with `./build.sh`. Repo rules: [`CLAUDE.md`](../CLAUDE.md).

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
