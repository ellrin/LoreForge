<p align="center"><img src="apps/desktop/icons/logo.svg" width="104"></p>

# L-Control

**Models, AI services and backups for every app, in one place.**

[LoreForge](../README.md)

![Every app with the models its steps use](../docs/assets/apps/control-1.jpg)

<details>
<summary>More pictures</summary>

![The steps of one app](../docs/assets/apps/control-2.jpg)

![Themes](../docs/assets/apps/control-3.jpg)

</details>

## What you do with it

- Set a model for each of four levels, from quick to deepest. Every app follows.
- Open an app to see which model each of its steps uses, and give one step another model.
- Connect Claude, Codex, Antigravity, your own key or a local model, and update their command-line tools.
- See what is not backed up yet, and back it up to your private GitHub repositories.
- Choose the GitHub account and repository for each folder. A public repository is refused.
- Choose the theme all apps share.

Keys stay in the macOS keychain.

## Limits

- Changing the GitHub account or repository has been tested against a stand-in for GitHub only, never yet the real one.
- L-Deck uses no model, so it is not listed.
- The interface is in Traditional Chinese.

## Install

`scripts/install-apps.sh L-Control`

## For developers

`crates/ct-server`, `apps/desktop`, `web/`. Test: `cargo test -p ct-server <filter>`. Docs: [notes](CLAUDE.md).

## Development notes

Developed by ellrin, with help from Gemini, Claude and GPT.
