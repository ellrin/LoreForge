//! Where the other apps keep their data, resolved once (lore-home). A missing app is `None`
//! and that capability answers `None`.

use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct LorePaths {
    /// kb-core's sqlite index file (opened read-only; may not exist).
    pub brain_index: Option<PathBuf>,
    /// Whose learning state counts.
    pub member: String,
    /// Every L-Brain space's `tags.json` (synonym labels).
    pub brain_tags: Vec<PathBuf>,
    pub reader: Option<lore_learn::reader::Reader>,
    /// lore-catalog folder (has `files/`).
    pub catalog: Option<PathBuf>,
}

impl LorePaths {
    /// Nothing found anywhere.
    pub fn none() -> LorePaths {
        LorePaths { member: "me".into(), ..Default::default() }
    }

    /// `catalog` is the catalog folder the caller wants (normally
    /// `lore_catalog::store::default_catalog_dir()`); it counts only when it has `files/`.
    pub fn resolve(home: Option<&lore_home::Home>, catalog: Option<PathBuf>) -> LorePaths {
        let mut p = LorePaths::none();
        p.catalog = catalog.filter(|d| d.join("files").is_dir());
        let Some(home) = home else { return p };
        p.member = lore_learn::terms::member(home);
        p.brain_index = std::env::var_os("KB_INDEX").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| home.app_dir("KnowledgeBase").map(|d| d.join("index.sqlite")));
        p.brain_tags = lore_learn::terms::space_dirs(home).into_iter().map(|d| d.join("tags.json")).collect();
        p.reader = lore_learn::reader::Reader::discover(home).filter(|r| r.papers.is_dir());
        p
    }
}
