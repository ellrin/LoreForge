//! A piece of research in L-Paper: its review paper from the papers the author picked in L-Reader,
//! and how far each document of it is.
//!
//! | route | body → answer |
//! |---|---|
//! | `POST /api/research/{pid}/review` | `{}` → `{ setup, url, sources, library, missing: [{ id, title }] }` |
//! | `POST /api/research/progress` | `{ key }` → `{ research: [pid], items: [{ text, done }] }` |
//!
//! `review`: a filled-in 寫書 start panel (`book::setup`), format `review1`, the research's keywords,
//! `research: pid`. Of the picked papers with a copy in L-Reader the five most cited are `sources`
//! (starting points, read in full); the rest are `library`: papers the book may cite, offered to every
//! chapter by its terms, never dropped without a note. Picked papers without a copy are `missing`.
//! None with a copy → 400. `url` = `lore-pc://booksetup/<setup>`.
//! The job made from that panel keeps `research` and `library`; when its book is written the document
//! is linked (`app: "pc"`, `key` = the document's path, stage `literature`, `url` =
//! `lore-pc://open?path=…`) and the chapters are reported.
//!
//! `progress`: `key` = the document's path. Its top sections, in order, become the checklist of its
//! stage (`Research::of`, the link's stage): a section is done when it has at least one paragraph of
//! running text (its subsections count as its own) and no placeholder in it (`TODO`, `TBD`, `\\todo{`, any
//! case, comments left out). `text` = the section's title as printed. The abstract counts (「Abstract」),
//! references, acknowledgements and the appendix do not. A document of no research →
//! `{ research: [], items: [] }`, nothing written. A file that cannot be read → 404.

use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Extension, Json, Router};
use lore_chron::research_http::{At, Fail};
use serde_json::Value;

use crate::Shared;

type R = Result<Json<Value>, Fail>;

fn later() -> R {
    Err(Fail(StatusCode::NOT_IMPLEMENTED, "還沒有".into()))
}

pub(crate) fn routes() -> Router<Shared> {
    Router::new().route("/api/research/{pid}/review", post(review)).route("/api/research/progress", post(progress))
}

async fn review(Extension(_at): Extension<At>, Path(_pid): Path<String>, Json(_b): Json<Value>) -> R {
    later()
}

async fn progress(Extension(_at): Extension<At>, Json(_b): Json<Value>) -> R {
    later()
}
