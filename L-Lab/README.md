<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Lab

**Manage experiments on your Mac or a GPU server and keep every run, number and table.**

[LoreForge](../README.md)

![A study: its data, method and experiments, with the agent below](../docs/assets/apps/lab-1.jpg)

<details>
<summary>More pictures</summary>

![Comparing experiments](../docs/assets/apps/lab-2.jpg)

![Where the data is](../docs/assets/apps/lab-3.jpg)

![All studies](../docs/assets/apps/lab-4.jpg)

</details>

## What you do with it

- Add this Mac, a GPU server or a NAS through a guided form, create SSH keys, and run a connection check.
- See a study on one page of blocks (data, method, experiments, test set, metrics, timeline, notes). Drag them, add your own, or ask the agent to fill one in; what it writes waits for you to confirm.
- Keep the reasons: the timeline holds what was done, when, by whom and why.
- Browse the project folder, open and edit code on the host, see git changes, commit and push.
- Drop files or a folder on the page to upload them to a host. Space is checked first. An upload can be scheduled, and resumed after a failure.
- Open several real terminals on a host. They run in `tmux` and survive closing the app.
- Plan experiments and fork the next one from an earlier one.
- Start a run in `tmux` on a Mac or Linux machine (over SSH for a remote one), then watch it, read its log and stop it from the page. It goes on after the app is closed.
- Have the run's status, log and `$LORELAB_OUT/metrics.json` read back without copying; a run that could not start is not recorded.
- Compare runs with numbers computed by the program (mean, SD, confidence interval, paired tests), never by a model.
- Keep a map of where each dataset lives on each machine; preview an `rsync` before copying.
- Talk with `claude`, `codex` or `agy` on a host: choose the model and depth and see what is left of the plan. Change the CLI halfway, and the next one gets the reasons and progress so far.
- Check which of these CLIs a host has, and install them at this Mac's version.
- Get the results of every finished run back on this Mac when you open the study.
- Export LaTeX or Markdown tables, training curves (SVG) and a `.lore.json` record. It is checked first, and every gap is filled with 999 and listed.

## With the other apps

- A new study can start from an L-Echo draft, an L-Council meeting, a file, a folder or an L-Chron project.
- Milestones and scores sync to L-Chron. L-Paper reads the `.lore.json`; L-Slide makes a deck from it.
- L-Deck shows running jobs.
- In a piece of research ([how it works](../docs/research-flow.md)) it holds the study, and reports to it when a run has ended.

## Make it yours

| What | Where |
|---|---|
| Studies, plans, runs, dataset names (no IP or real path) | `private/LoreLab/` (its own private repo) |
| Hosts and real dataset paths | `~/Library/Application Support/LoreLab/`, local only, never in git |
| SSH entries it writes, after you confirm | `~/.ssh/config.d/lorelab.conf` |
| Keys and passphrases | `~/.ssh/` and the keychain |

There is no example folder in `private-example/`; the mock mode has its own synthetic data.

## Run it

```sh
cargo run -p lb-server -- --mock           # synthetic hosts and agents: http://127.0.0.1:7920
cargo run -p lb-server                     # the real thing, same address
../scripts/install-apps.sh L-Lab           # the Mac app
```

No model is needed to run and compare experiments. Remote hosts need `ssh`; runs need `tmux`; copying datasets needs `rsync`. The AI helpers need their own command line tools installed and signed in on that host. Host probes use `nvidia-smi` where present.

## Limits

- The editor is a plain text box with colours, not a full IDE.
- `claude` does not report how much of the plan is used; the page opens a terminal where you can ask it.
- Runs are tested against fake hosts only, never yet against a real remote one.
- A run's state is read while the page or the L-Deck widget asks for it; with both closed nothing checks until you come back.
- Real SSH servers, NAS sync, GitHub sign-in and the agents are not verified on real hardware.
- The interface is in Traditional Chinese.

## For developers

`crates/lb-core` (types, statistics, export, fakes), `crates/lb-ssh`, `crates/lb-agent`, `crates/lb-server`, `apps/desktop`, `web/`. Test: `cargo test -p lb-core <filter>`, `-p lb-server <filter>`, `-p lb-ssh <filter>`. Docs: [notes](CLAUDE.md), [design (a plan; parts are not built)](../docs/l-lab.md), [UI rules](UX_CONSTITUTION.md).

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
