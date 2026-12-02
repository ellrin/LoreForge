//! Read-only access to the rest of Lore (docs/l-chron.md §12, §12A). The trait is FROZEN;
//! P3 writes [`LocalLore`]. Never reads a whole database to answer: tag-first SQL on kb-core's
//! index, `lore_learn::reader` per paper, lore-catalog records behind a stat-only cache,
//! `lore_know` `query_relevant` for suggestions. Every answer is `None` when that app's data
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
    pub finder_tags: Vec<String>,
}

/// A link proposed while writing an entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    /// `lore-kb://node/<id>`, `lore-lr://paper/<sha>`, a lore-know item ref.
    pub url: String,
    pub title: String,
    /// `kb`, `lr`, `ls`, `know`.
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
    /// Files carrying any of these tags (Finder tags or topic), at most `limit`.
    fn tagged_files(&self, tags: &[String], limit: usize) -> Option<Vec<FileRef>>;
    /// Top-`k` related things across Lore for `text` (+ `tags` as boost), no model.
    fn suggest(&self, text: &str, tags: &[String], k: usize) -> Vec<Suggestion>;
    /// The author accepted these suggestions: feed lore-know's `record_used`.
    fn record_used(&self, urls: &[String]);
}

mod brain;
mod catalog;
mod hub;
mod papers;
pub mod paths;

#[cfg(test)]
mod tests;

pub use paths::{HubSpec, LorePaths};

use crate::tags::{Aliases, key, parse};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Lore reachable from this machine (lore-home discovery). Everything is read-only; paths are
/// resolved once, a missing app answers `None`.
pub struct LocalLore {
    paths: LorePaths,
    aliases: Aliases,
    reader_cache: Mutex<papers::Cache>,
    catalog_cache: Mutex<catalog::Cache>,
    hub: hub::HubCell,
    reader_loads: AtomicUsize,
    catalog_loads: AtomicUsize,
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
        LocalLore {
            hub: hub::HubCell::new(paths.hub.clone()),
            paths,
            aliases,
            reader_cache: Mutex::default(),
            catalog_cache: Mutex::default(),
            reader_loads: AtomicUsize::new(0),
            catalog_loads: AtomicUsize::new(0),
        }
    }

    /// Replace the synonym table (e.g. with the author's `chron.toml` aliases added).
    pub fn with_aliases(mut self, a: Aliases) -> LocalLore {
        self.aliases = a;
        self
    }

    pub fn aliases(&self) -> &Aliases {
        &self.aliases
    }

    /// How many times papers / catalog records were really read (cache misses).
    #[doc(hidden)]
    pub fn load_counts(&self) -> (usize, usize) {
        (self.reader_loads.load(Ordering::Relaxed), self.catalog_loads.load(Ordering::Relaxed))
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
        Some(g.entries(dir, &self.catalog_loads))
    }
}

impl LoreRead for LocalLore {
    fn brain_ratio(&self, q: &LoreQuery) -> Option<Ratio> {
        let conn = brain::open_ro(self.paths.brain_index.as_ref()?)?;
        brain::ratio(&conn, &self.paths.member, &self.keys_of(&q.tags), &q.kinds, &q.ids)
    }

    fn reader_ratios(&self, papers: &[String]) -> Option<Vec<(String, Ratio)>> {
        let r = self.paths.reader.as_ref().filter(|r| r.papers.is_dir())?;
        let mut g = self.reader_cache.lock().ok()?;
        Some(g.ratios(r, papers, &self.reader_loads))
    }

    fn folder_files(&self, path: &str) -> Option<Vec<FileRef>> {
        Some(catalog::in_folder(&self.catalog_entries()?, path))
    }

    fn tagged_files(&self, tags: &[String], limit: usize) -> Option<Vec<FileRef>> {
        let entries = self.catalog_entries()?;
        Some(catalog::with_tags(&entries, &self.keys_of(tags), limit))
    }

    fn suggest(&self, text: &str, tags: &[String], k: usize) -> Vec<Suggestion> {
        if k == 0 {
            return vec![];
        }
        let mut all: Vec<Suggestion> = vec![];
        if let Some(conn) = self.paths.brain_index.as_deref().and_then(brain::open_ro) {
            all.extend(brain::suggest(&conn, text, &self.keys_of(tags), k));
        }
        // lore-know: tags translated to `facet:value`; urls are `lore-know://<category>:<id>`
        let boost: Vec<String> = tags.iter().flat_map(|t| self.aliases.translate(t).know).map(|(f, v)| format!("{f}:{v}")).collect();
        let boost_refs: Vec<&str> = boost.iter().map(String::as_str).collect();
        let know = self.hub.with(|h| {
            h.query_relevant(&lore_know::RelevantQuery { categories: &[], required_tags: &[], boost_tags: &boost_refs, query_text: text, only_entities: false, limit: k }).unwrap_or_default()
        });
        all.extend(know.unwrap_or_default().into_iter().map(|s| Suggestion { url: format!("lore-know://{}", s.item.id), title: s.item.title, app: "know".into(), score: s.score }));
        // each source's best counts 1.0, so neither scale drowns the other
        for app in ["kb", "know"] {
            let max = all.iter().filter(|s| s.app == app).map(|s| s.score).fold(0.0_f64, f64::max);
            if max > 0.0 {
                all.iter_mut().filter(|s| s.app == app).for_each(|s| s.score /= max);
            }
        }
        all.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.url.cmp(&b.url)));
        all.truncate(k);
        all
    }

    fn record_used(&self, urls: &[String]) {
        let refs: Vec<(String, String)> = urls.iter().filter_map(|u| u.strip_prefix("lore-know://")).filter_map(|r| r.split_once(':')).map(|(c, i)| (c.to_string(), i.to_string())).collect();
        if refs.is_empty() {
            return;
        }
        let pairs: Vec<(&str, &str)> = refs.iter().map(|(c, i)| (c.as_str(), i.as_str())).collect();
        let _ = self.hub.with(|h| h.record_used(&pairs));
    }
}

/// Lore with nothing in it (tests, or a machine without the other apps). FROZEN.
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
    fn tagged_files(&self, _: &[String], _: usize) -> Option<Vec<FileRef>> {
        None
    }
    fn suggest(&self, _: &str, _: &[String], _: usize) -> Vec<Suggestion> {
        vec![]
    }
    fn record_used(&self, _: &[String]) {}
}
