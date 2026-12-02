//! Progress rows over the files, for every app (moved from the server; R1 fills it in).
//! FROZEN signatures.

use crate::lore::LoreRead;
use crate::store::Store;
use crate::types::*;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// `{milestone, title, parent, value}`; the tree in pre-order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgressRow {
    pub milestone: Id,
    pub title: String,
    pub parent: Option<Id>,
    pub value: ProgressValue,
}

/// Deadlines within this many days count as 「快到期」.
pub const DUE_SOON_DAYS: i64 = 7;

/// Every milestone of a project as pre-order rows (order, then id; nodes on a cycle still listed).
pub fn rows(store: &Store, pid: &str, lore: &dyn LoreRead, today: NaiveDate) -> crate::Result<Vec<ProgressRow>> {
    let _ = (store, pid, lore, today);
    todo!("R1: move from ch-server env.rs")
}

/// Not done, and its deadline is overdue or within [`DUE_SOON_DAYS`].
pub fn is_due(r: &ProgressRow, today: NaiveDate) -> bool {
    let _ = (r, today);
    todo!("R1")
}

pub fn is_behind(r: &ProgressRow) -> bool {
    let _ = r;
    todo!("R1")
}
