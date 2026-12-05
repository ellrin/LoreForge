# L-Council — notes for Claude Code

A meeting at a round table with specialised agents (書記, 搜尋人員, 領域專家, 使用者專家, echo) about
one document; v1 = revising a paper of L-Paper. Rust server + Tauri shell.
Design, seams and who builds what: `../docs/l-council.md`.

## Commands

```sh
cargo test -p lc-core <filter>     # types, seams, fakes, store, turns, buffer; offline
cargo test -p lc-server <filter>   # routes and the seats' model sides, scripted models; offline
cargo run -p lc-server             # a free port, data ../private/LoreCouncil
LC_WRITE_FIXTURES=1 cargo test -p lc-core fixtures   # rewrite web/tests/fixtures after a shape changed
LC_WALK_PORT=18932 cargo test -p lc-server joined::walk -- --ignored --nocapture
                                   # the whole page on scripted models and a fake paper, to walk or take pictures
```

## Layout

- `crates/core` (`lc-core`): no model engine, no web server. `types.rs` (data shapes), `traits.rs`
  (the seams), `fake.rs` (a fake per seam), `sample.rs` (a generated meeting of real size),
  `text.rs` + `prompt.rs` (the shared small rules: paragraph hash, ids, token estimate, what a seat
  reads); then one file per package: `store.rs`, `turns.rs`, `buffer.rs`, `roles.rs`, `export.rs`.
- `crates/server` (`lc-server`): `lib.rs` (state, route table), `llm.rs` (`Models`, `Ask`),
  `testkit.rs` (the isolated state tests start from), `tasks.toml`; then one file per package:
  `routes/`, `events.rs`, `conductor.rs`, `desk.rs`, `roles/`, `paper/`, `prep/`, `voice.rs`.
- `web/`: the page, no build step. `web/tests/fixtures/*.json` is `lc-core::sample` as JSON.

## Rules

- A seat reads its buffer and the meeting so far as one stream that only grows at its end
  (`lc_core::prompt`); nothing may reorder or rewrite it except 整理 while the seat is idle.
- An expert never searches: what its buffer lacks becomes a query request for the search person.
  A search answer or a card draft without a page read is refused, never made up locally.
- The paper is changed only through L-Paper's own routes, one paragraph at a time, after the author
  agrees; a refusal of L-Paper is shown and nothing is saved elsewhere instead.
- No model setting of this app: engines come from `tasks.toml` and 設定 → 模型.
- Nothing is skipped silently: a broken line, a term that did not fit, a paper not found go to the
  meeting's warnings or the job's.
- Screens are drawn by the main line only (docs/l-council.md §6.3); packages write no HTML, CSS or canvas.
- A page picture or a walk never runs on `cargo run`: that server reaches real models, L-Paper and
  L-Brain. Use `?mock` or the `joined::walk` server.
- Tests never use real Claude, the `claude` CLI, llama-server, the network, another app or the
  real `private/`: `lc_core::fake`, `Models::scripted`, `lore_research::MockHttp`, temp dirs.
- The sample meeting is generated text about street trees. Never put a real paper, name or path in
  a test or an example.
