//! Writes every app may make on L-Chron's data, without L-Chron running (R1 fills them in from
//! the server's code; L-Echo uses them). FROZEN signatures. The caller holds `Store::lock`.

use crate::index::Index;
use crate::llm::QuickAsk;
use crate::lore::LoreRead;
use crate::store::Store;
use crate::types::*;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// What a confirmed preview wrote.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Applied {
    pub project: Id,
    pub entry: Option<Entry>,
    pub milestone: Option<Milestone>,
    /// Points written for the values (one per value of a series the project has).
    pub points: usize,
}

/// Write a preview the author confirmed into `project` (default `preview.project`): an entry
/// (fresh id if empty; plus one point per value of a known series), values only (points), or a
/// new milestone (fresh id if empty; ordered last among its siblings). Then [`refresh_done`].
pub fn apply_preview(store: &Store, project: Option<&str>, preview: &Preview, lore: &dyn LoreRead, today: NaiveDate) -> crate::Result<Applied> {
    let _ = (store, project, preview, lore, today);
    todo!("R1: move from ch-server routes/intake.rs + entries.rs")
}

/// Milestones that reached 100 get `done_at = today` (kept when the value drops again).
/// Returns whether anything changed.
pub fn refresh_done(store: &Store, pid: &str, lore: &dyn LoreRead, today: NaiveDate) -> crate::Result<bool> {
    let _ = (store, pid, lore, today);
    todo!("R1")
}

/// The `ch-quick` ask for one sentence: the forced project if given (by id or exact name), else
/// the Top-5 projects from the index (synced first; only changed files are read), Top-8
/// milestones and the candidates' series. `index` = None: the first five projects by order.
pub fn quick_ask(store: &Store, index: Option<&Index>, text: &str, project: Option<&str>, today: NaiveDate) -> crate::Result<QuickAsk> {
    let _ = (store, index, text, project, today);
    todo!("R1: move from ch-server work.rs process_inbox")
}
