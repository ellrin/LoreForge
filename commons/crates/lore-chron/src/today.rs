//! 「今天」 across projects: what L-Echo's bell, L-Deck and the server's /api/today show.
//! FROZEN signatures (R1 fills it in from the server's misc.rs).

use crate::lore::LoreRead;
use crate::rows::ProgressRow;
use crate::store::Store;
use crate::types::Id;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TodayRow {
    pub project: Id,
    pub project_name: String,
    #[serde(flatten)]
    pub row: ProgressRow,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Today {
    pub date: NaiveDate,
    /// Entries written today, all projects.
    pub entries: usize,
    /// Not done, overdue or due within `rows::DUE_SOON_DAYS`; nearest first.
    pub due: Vec<TodayRow>,
    /// Behind their expected progress.
    pub behind: Vec<TodayRow>,
}

impl Today {
    /// What a bell shows: due ∪ behind, each milestone once.
    pub fn bell(&self) -> usize {
        let mut ids: Vec<&str> = self.due.iter().chain(&self.behind).map(|r| r.row.milestone.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    }
}

/// Over every project that is not archived.
pub fn summary(store: &Store, lore: &dyn LoreRead, today: NaiveDate) -> crate::Result<Today> {
    let _ = (store, lore, today);
    todo!("R1")
}

/// `Application Support/LoreChron` (index, crawl cache): the same folder for every app.
pub fn cache_dir() -> Option<std::path::PathBuf> {
    dirs::data_dir().map(|d| d.join("LoreChron"))
}
