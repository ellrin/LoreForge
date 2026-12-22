//! A deck of a piece of research. The deck is made by 論文報告 (`todeck`); two things are new there:
//!
//! - `POST /api/todeck/jobs` takes `source: { "kind": "lab", "bundle": <L-Lab's lore-json export> }`:
//!   a study with no paper yet. Question, plan, each experiment (what changed, why, the result) and the
//!   result tables become the material; every number is the bundle's, nothing is invented, and an
//!   experiment without a result is said to be planned, never given one.
//! - every body may carry `research: "<pid>"`; the job keeps it, and when its deck is saved
//!   [`deck_made`] links the deck and reports.
//!
//! No route of its own yet.

use axum::Router;
use lore_chron::research_http::At;

use crate::Shared;

pub fn routes() -> Router<Shared> {
    Router::new()
}

/// The deck `name` of research `pid` was saved: link it (`app: "sc"`, `key` = the deck's name, stage
/// `deck`, `url` = `lore-sc://deck/<name>`) and report 50 % and 「簡報初稿好了」. A missing research is
/// one line in the job's warnings, never a failed job.
pub fn deck_made(_at: &At, _pid: &str, _name: &str, _title: &str) -> Result<(), String> {
    Err("還沒有".into())
}
