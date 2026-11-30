//! 輸出筆記 (`docs/reading-notes.md`): everything the author organised about one paper as one
//! reading note (`lore_know::formats::reading::ReadingNote`), shown as a draft he can change, then
//! kept in L-Brain's 閱讀筆記 (category `lr.notes`), one per paper.
//!
//! | Method | Path | |
//! |---|---|---|
//! | POST | /api/papers/{sha}/notes/draft | `{}` → [`Draft`]: the note built now, merged over the one already kept |
//! | POST | /api/papers/{sha}/notes/save | `{note}` → `{id, via: kb｜file}`: kept in L-Brain (its API while it runs, else its hub folder) |
//!
//! What goes in (author, 2026-11-30): his highlights and notes, the conclusions of what he asked
//! through L-Echo (questions only, not translations), the sentences he kept to cite, and a last
//! section 「待釐清」 (paragraphs not marked 懂了, terms he has no card for). His own words stay as
//! he wrote them; a model only files points under paragraphs and condenses an answer into a line,
//! and that line says it was not his (`Point::by`).

use axum::Router;
use lore_know::formats::reading::{MergeCount, ReadingNote};
use serde::Serialize;

use crate::Shared;

/// What 輸出筆記 shows before anything is kept.
#[derive(Debug, Clone, Serialize)]
pub struct Draft {
    pub note: ReadingNote,
    /// A note of this paper is already in L-Brain: this draft is merged over it.
    pub existing: bool,
    /// What the merge did, by point id (新 marks, 「你改過的保留」).
    pub merge: MergeCount,
    /// The model that condensed the answers ("" = none was needed or none could run; the answers are then cut, not condensed).
    pub engine: String,
}

pub fn routes() -> Router<Shared> {
    // STUB (frozen seam): the package "L-Reader notes" writes the two routes.
    Router::new()
}
