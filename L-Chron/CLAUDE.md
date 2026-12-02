# L-Chron — notes for Claude Code

L-Chron records what was done, when, and toward which goal: projects, daily entries, series,
milestones with or without deadlines, feeds (summaries only), per-project dashboards whose
layout the model generates and the author picks. Design: `../docs/l-chron.md`; API contract:
`../docs/l-chron-api.md`. Read both before working here.

- Data id `LoreChron` (`private/LoreChron/`, keychain service, env prefix `LORECHRON_`); port
  short id `ch`; links `lore-ch://`. The commons crate `lore-flow` (figures) is unrelated.
- Crates: `crates/core` (`ch-core`: types, files, index, progress, tags, Lore readers, layout,
  LLM task contracts; no network, no model calls), `crates/crawl` (`ch-crawl`), `crates/server`
  (`ch-server`), `crates/cli` (`lorechron-cli`). `web/` is vanilla JS, one file per block in
  `web/blocks/`.
- `crates/core/src/types.rs`, `ids.rs`, `error.rs`, the `LoreRead` trait, the block list and
  the task ids are FROZEN: change them through the main model only.
- The program knows no topic. Topics live in a project's settings, proposed by the model and
  confirmed by the author. Never add topic-specific code (stocks, languages, diets…).
- Tag-first, Top-K, never read a whole database to answer (`../docs/l-chron.md` §12A).
- Feeds keep no original text: a two-or-three-sentence summary and a link, per folder per month.
- Other apps write to L-Chron only through the inbox file contract or the HTTP API.

## Commands

```sh
cargo test -p ch-core <filter>     # affected scope only (root CLAUDE.md)
cargo test -p ch-crawl <filter>
cargo run -p ch-server             # browser mode
```

Tests use temp dirs and synthetic data, never `private/`, never the network or a real model.
Replies to the author in Traditional Chinese (繁體中文).
