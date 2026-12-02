//! Starters are data: `starters/<id>/{starter.toml, milestones.json, series.toml, sources.toml,
//! layouts/<lid>/…}`. The author's own live in `private/LoreChron/starters/`, the public ones in
//! `private-example/LoreChron/starters/` (read only).

use crate::api::{ApiError, Res};
use lore_chron::store::Store;
use std::path::{Path, PathBuf};

/// Folders that hold a `starters/` folder, the author's first (what `Store::starters` takes).
pub fn dirs(data: &Path, home: Option<&lore_home::Home>) -> Vec<PathBuf> {
    let mut v = vec![data.to_path_buf()];
    if let Some(ex) = home.and_then(|h| h.example_dir("LoreChron")) {
        v.push(ex);
    }
    v
}

/// The folder of the starter `id` (the author's own before the public ones).
pub fn find(data: &Path, home: Option<&lore_home::Home>, id: &str) -> Res<PathBuf> {
    Store::starters(&dirs(data, home))?.into_iter().find(|s| s.id == id).map(|s| s.dir).ok_or_else(|| ApiError::not_found(format!("找不到這個起手範例：{id}")))
}
