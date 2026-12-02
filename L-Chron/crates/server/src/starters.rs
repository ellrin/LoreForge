//! Starters are data: `starters/<id>/{starter.toml, milestones.json, series.toml, sources.toml,
//! layouts/<lid>/…}`. The author's own live in `private/LoreChron/starters/`, the public ones in
//! `private-example/LoreChron/starters/` (read only). "存成範例" writes the first kind.

use crate::api::{ApiError, Res};
use lore_chron::store::{Starter, Store};
use lore_chron::types::Project;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Folders that hold a `starters/` folder, the author's first (what `Store::starters` takes).
pub fn dirs(data: &Path, home: Option<&lore_home::Home>) -> Vec<PathBuf> {
    let mut v = vec![data.to_path_buf()];
    if let Some(ex) = home.and_then(|h| h.example_dir("LoreChron")) {
        v.push(ex);
    }
    v
}

#[derive(Serialize)]
pub struct StarterCard {
    pub id: String,
    pub title: String,
    pub blurb: String,
    pub layouts: Vec<String>,
}

pub fn card(s: &Starter) -> StarterCard {
    let mut layouts: Vec<String> = std::fs::read_dir(s.dir.join("layouts"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    layouts.sort();
    StarterCard { id: s.id.clone(), title: s.title.clone(), blurb: s.blurb.clone(), layouts }
}

/// A folder-safe id from the author's name; names without ASCII letters get a short hash.
pub fn slug(name: &str) -> String {
    let s: String = name.trim().chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.len() >= 2 {
        return s.chars().take(40).collect();
    }
    let h = name.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("s-{:08x}", h as u32)
}

fn toml_of<T: Serialize>(key: &str, items: &[T]) -> Res<String> {
    let mut m = toml::map::Map::new();
    m.insert(key.to_string(), toml::Value::try_from(items).map_err(|e| ApiError::internal(e.to_string()))?);
    toml::to_string_pretty(&m).map_err(|e| ApiError::internal(e.to_string()))
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let t = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &t)?;
        } else {
            std::fs::copy(e.path(), t)?;
        }
    }
    Ok(())
}

/// Save project `pid` as a starter named `name` under `data/starters/<id>/`: its building
/// blocks (no entries, no feed) and the layout in use (every layout when none is chosen).
/// Never overwrites an existing starter. Call with the write lock held.
pub fn save(store: &Store, data: &Path, pid: &str, name: &str) -> Res<String> {
    if name.trim().is_empty() {
        return Err(ApiError::bad("範例要有名稱"));
    }
    let p: Project = store.project(pid)?;
    let base = slug(name);
    let root = data.join("starters");
    let (mut id, mut n) = (base.clone(), 1);
    while root.join(&id).exists() {
        n += 1;
        id = format!("{base}-{n}");
    }
    let dir = root.join(&id);
    let io = |e: std::io::Error| ApiError::internal(format!("存不了範例：{e}"));
    std::fs::create_dir_all(&dir).map_err(io)?;
    let mut head = toml::map::Map::new();
    head.insert("id".into(), toml::Value::String(id.clone()));
    head.insert("title".into(), toml::Value::String(name.trim().to_string()));
    head.insert("blurb".into(), toml::Value::String(p.description.clone()));
    head.insert("tags".into(), toml::Value::Array(p.tags.iter().cloned().map(toml::Value::String).collect()));
    let mut text = toml::to_string_pretty(&head).map_err(|e| ApiError::internal(e.to_string()))?;
    if !p.anchors.is_empty() {
        text.push('\n');
        text.push_str(&toml_of("anchor", &p.anchors)?);
    }
    std::fs::write(dir.join("starter.toml"), text).map_err(io)?;
    std::fs::write(dir.join("milestones.json"), serde_json::to_vec_pretty(&store.milestones(pid)?).map_err(|e| ApiError::internal(e.to_string()))?).map_err(io)?;
    std::fs::write(dir.join("series.toml"), toml_of("series", &store.series_defs(pid)?)?).map_err(io)?;
    std::fs::write(dir.join("sources.toml"), toml_of("source", &store.sources(pid)?)?).map_err(io)?;
    let layouts = store.layouts(pid)?;
    let chosen: Vec<&str> = match &p.layout {
        Some(l) => vec![l.as_str()],
        None => layouts.iter().map(|m| m.id.as_str()).collect(),
    };
    let from = data.join("projects").join(pid).join("layouts");
    for lid in chosen {
        if lore_chron::ids::valid(lid) && from.join(lid).is_dir() {
            copy_dir(&from.join(lid), &dir.join("layouts").join(lid)).map_err(io)?;
        }
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_folder_safe() {
        assert_eq!(slug("My Learning Plan!"), "my-learning-plan");
        assert!(slug("日文").starts_with("s-"));
        assert!(!slug("../x").contains('.'));
    }

    #[test]
    fn toml_of_wraps_a_list_under_its_key() {
        let a = vec![lore_chron::types::Anchor { name: "目標日".into(), date: chrono::NaiveDate::from_ymd_opt(2027, 6, 30).unwrap() }];
        let t = toml_of("anchor", &a).unwrap();
        assert!(t.contains("[[anchor]]") && t.contains("2027-06-30"), "{t}");
    }
}
