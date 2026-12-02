//! Read-only access to the rest of Lore (docs/l-chron.md §12, §12A). Never reads a whole
//! database to answer: tag-first SQL on kb-core's index, `lore_learn::reader` per paper,
//! lore-catalog records behind a stat-only cache. Every answer is `None` when that app's data
//! is not there (the caller shows 「讀不到」, never 0 %).

use crate::types::LoreQuery;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ratio {
    pub done: u64,
    pub total: u64,
}

/// A PDF or other file found through L-Shelf's catalog.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileRef {
    pub sha256: String,
    pub path: String,
    pub name: String,
}

/// A link proposed while writing an entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    /// `lore-kb://node/<id>`.
    pub url: String,
    pub title: String,
    /// `kb`.
    pub app: String,
    pub score: f64,
}

pub trait LoreRead: Send + Sync {
    /// Matching L-Brain cards: known / all (the member's progress).
    fn brain_ratio(&self, q: &LoreQuery) -> Option<Ratio>;
    /// Understood paragraphs / all paragraphs, per paper sha (missing papers left out).
    fn reader_ratios(&self, papers: &[String]) -> Option<Vec<(String, Ratio)>>;
    /// Files under a folder (recursively), from the catalog.
    fn folder_files(&self, path: &str) -> Option<Vec<FileRef>>;
    /// Top-`k` related L-Brain cards for `text` (+ `tags` as boost), no model.
    fn suggest(&self, text: &str, tags: &[String], k: usize) -> Vec<Suggestion>;
}

mod brain;
mod catalog;
mod papers;
pub mod paths;

#[cfg(test)]
mod tests;

pub use paths::LorePaths;

use crate::tags::{Aliases, key, parse};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Lore reachable from this machine (lore-home discovery). Everything is read-only; paths are
/// resolved once, a missing app answers `None`.
pub struct LocalLore {
    paths: LorePaths,
    aliases: Aliases,
    reader_cache: Mutex<papers::Cache>,
    catalog_cache: Mutex<catalog::Cache>,
}

impl LocalLore {
    /// Resolve every app's data through lore-home (`None` = no LoreForge folder found); the
    /// catalog is lore-catalog's default folder. L-Brain's index file: `KB_INDEX`, else
    /// `private/KnowledgeBase/index.sqlite`.
    pub fn discover(home: Option<lore_home::Home>) -> LocalLore {
        let paths = LorePaths::resolve(home.as_ref(), lore_catalog::store::default_catalog_dir());
        LocalLore::from_paths(paths)
    }

    /// From explicit places (tests, or a caller with its own settings).
    pub fn from_paths(paths: LorePaths) -> LocalLore {
        let aliases = Aliases::load(&paths.brain_tags, &BTreeMap::new());
        LocalLore { paths, aliases, reader_cache: Mutex::default(), catalog_cache: Mutex::default() }
    }

    /// Replace the synonym table (e.g. with the author's `chron.toml` aliases added).
    pub fn with_aliases(mut self, a: Aliases) -> LocalLore {
        self.aliases = a;
        self
    }

    pub fn aliases(&self) -> &Aliases {
        &self.aliases
    }

    /// Normalized keys of these tags with their synonyms, deduped, stable order.
    fn keys_of(&self, tags: &[String]) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for t in tags {
            let k = key(parse(t).1);
            if k.is_empty() {
                continue;
            }
            for e in self.aliases.expand(&k) {
                if !out.contains(&e) {
                    out.push(e);
                }
            }
        }
        out
    }

    fn catalog_entries(&self) -> Option<std::sync::Arc<Vec<catalog::Entry>>> {
        let dir = self.paths.catalog.as_ref()?;
        if !dir.join("files").is_dir() {
            return None;
        }
        let mut g = self.catalog_cache.lock().ok()?;
        Some(g.entries(dir))
    }
}

impl LoreRead for LocalLore {
    fn brain_ratio(&self, q: &LoreQuery) -> Option<Ratio> {
        let conn = brain::open_ro(self.paths.brain_index.as_ref()?)?;
        brain::ratio(&conn, &self.paths.member, &self.keys_of(&q.tags))
    }

    fn reader_ratios(&self, papers: &[String]) -> Option<Vec<(String, Ratio)>> {
        let r = self.paths.reader.as_ref().filter(|r| r.papers.is_dir())?;
        let mut g = self.reader_cache.lock().ok()?;
        Some(g.ratios(r, papers))
    }

    fn folder_files(&self, path: &str) -> Option<Vec<FileRef>> {
        Some(catalog::in_folder(&self.catalog_entries()?, path))
    }

    fn suggest(&self, text: &str, tags: &[String], k: usize) -> Vec<Suggestion> {
        let Some(conn) = self.paths.brain_index.as_deref().and_then(brain::open_ro) else { return vec![] };
        brain::suggest(&conn, text, &self.keys_of(tags), k)
    }
}

/// Lore with nothing in it (tests, or a machine without the other apps).
pub struct NoLore;

impl LoreRead for NoLore {
    fn brain_ratio(&self, _: &LoreQuery) -> Option<Ratio> {
        None
    }
    fn reader_ratios(&self, _: &[String]) -> Option<Vec<(String, Ratio)>> {
        None
    }
    fn folder_files(&self, _: &str) -> Option<Vec<FileRef>> {
        None
    }
    fn suggest(&self, _: &str, _: &[String], _: usize) -> Vec<Suggestion> {
        vec![]
    }
}
