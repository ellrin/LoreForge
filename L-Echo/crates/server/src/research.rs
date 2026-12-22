//! What L-Echo knows about the author's research, for the offers in the chat ([`crate::open`]) and the
//! sentence it adds to a turn. It reads lore-chron's files; it opens nothing and changes nothing.
//!
//! **He may only want to talk.** An idea (「我有一個新的點子，想做…」), a worry or a question is a chat turn:
//! no offer. An offer is made when he asks for something to be done (a stage's verb before one of its
//! things in `open.toml`, 「下一步」, 「繼續研究」), as one question and a button; the app opens only when
//! he presses it or says yes. One he let pass is not made again in this conversation unless he names the
//! app or says 開.
//!
//! `open.toml` gains `[stage.<id>]` tables (`verbs`, `things`, as `[app.*]`), the words of
//! [`lore_chron::research::Stage`], `next = […]` (下一步, 繼續研究, …) and the app `crs`. The author's own
//! `private/LoreEcho/open.toml` adds words to them like to the others.
//!
//! The `open` event gains two fields, left out when empty: `doing` (`Stage::doing`) and `research` (the
//! id). `ask` = 「要開 L-Reader 找《街樹降溫》的文獻嗎？」 (`Stage::doing_for`), or without a research
//! 「要開 L-Reader 找文獻嗎？」. `url`:
//! - a research is meant: `lore_chron::research::url(app, pid)`;
//! - 排時程 and no research is meant, but the conversation is about an idea (研究, 點子, 題目, 論文題, idea,
//!   research in his own sentences): `lore-ch://research/new?about=<his sentences of this conversation,
//!   oldest first, the newest kept when over 400 characters, percent-encoded>`;
//! - else the app alone, as today.
//!
//! Which research is meant: the one whose name (or two words of it) is in the sentence, else in his last
//! six sentences, else the only one there is. Several and none named → `choices` (at most
//! [`crate::open::MAX_CHOICES`], one per research, each with its `url`) and `ask` 「要繼續哪一個研究？」.
//! 「下一步」 → the stage `View::next` of that research; all stages done → no offer, the chat answers.
//!
//! The chat body gains `asked: [string]`: `"<app>:<doing>"` of the offers he let pass.
//! A turn about a research tells the model where it stands: one line, name, question, next stage and its
//! date ([`line`]), when an offer about it is made, when it is named in the sentence, or when it is the only
//! one and the sentence says 研究 or research. An ordinary turn carries nothing of it.
//!
//! A sentence that means an app without any research works as before ([`crate::open`]'s own tests): the
//! stage words add `doing`, they take nothing away.

use axum::Router;

use crate::Shared;

pub fn routes() -> Router<Shared> {
    Router::new()
}

/// The line for the model, or `None` when no research is meant.
pub fn line(_s: &Shared, _said: &[String]) -> Option<String> {
    None
}
