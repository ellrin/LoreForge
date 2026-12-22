//! The literature of a piece of research: search, the author picks, the PDFs of the picked ones
//! join the library. The list itself is lore-chron's (`research_http`, `PUT …/papers` = his choice).
//!
//! | route | body → answer |
//! |---|---|
//! | `POST /api/research/{pid}/find` | `{ queries?, per_query? }` → `{ view, queries, found, added, notes }` |
//! | `POST /api/research/{pid}/fetch` | `{ ids? }` → `{ view, added: [{ id, sha }], failed: [{ id, title, error, url }] }` |
//!
//! `find`: every query (default: the research's keywords, at most 8) through [`AppState::finder`],
//! `per_query` papers each (default 25, at most 50); same papers merged; written with
//! `Research::add_papers`, `query` = the words that found it. `found` = papers before the merge with
//! the list, `added` = new in the list. A source that failed is one line in `notes`; every source
//! failing for every query → 502. No queries and no keywords → 400.
//!
//! `fetch`: the picked papers (or `ids` among them) without a copy in L-Reader. One that is in the
//! library already (same DOI, else the same title without case and marks) is taken from there, no
//! download. The others: their open-access PDF, imported like `POST /api/papers/import`; the copy is
//! kept with `Research::set_paper(.., reader)`. A paper without an open copy, a dead link or a file
//! that is no PDF is in `failed` with one line and its page's address; the others go on.
//!
//! Both end with `Research::report(Stage::Literature)`: `items` = the picked papers, done = has a
//! copy here; `text` 「找到 N 篇文獻」 / 「N 篇文獻進了 L-Reader」 when N > 0.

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

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/research/{pid}/find", post(find)).route("/api/research/{pid}/fetch", post(fetch))
}

async fn find(Extension(_at): Extension<At>, Path(_pid): Path<String>, Json(_b): Json<Value>) -> R {
    later()
}

async fn fetch(Extension(_at): Extension<At>, Path(_pid): Path<String>, Json(_b): Json<Value>) -> R {
    later()
}
