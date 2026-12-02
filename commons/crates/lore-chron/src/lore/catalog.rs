//! L-Shelf's catalog through lore-catalog records, behind a stat-only stamp: the record
//! folder's mtime, file count and newest file mtime. The records are re-read only when the
//! stamp changes (the idea of L-Echo's `find.rs`).

use super::FileRef;
use lore_catalog::record::FileRecord;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Clone, Debug, Default, PartialEq)]
struct Stamp {
    mtime: Option<SystemTime>,
    count: usize,
    newest: Option<SystemTime>,
}

fn stamp(dir: &Path) -> Stamp {
    let p = dir.join("files");
    let mut s = Stamp { mtime: std::fs::metadata(&p).ok().and_then(|m| m.modified().ok()), ..Default::default() };
    if let Ok(rd) = std::fs::read_dir(&p) {
        for e in rd.flatten() {
            s.count += 1;
            if let Some(t) = e.metadata().ok().and_then(|m| m.modified().ok()) {
                s.newest = Some(s.newest.map_or(t, |n| n.max(t)));
            }
        }
    }
    s
}

pub struct Entry {
    pub sha256: String,
    pub name: String,
    pub paths: Vec<String>,
}

#[derive(Default)]
pub struct Cache {
    dir: PathBuf,
    stamp: Stamp,
    entries: Option<Arc<Vec<Entry>>>,
}

fn load(dir: &Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir.join("files")) else { return vec![] };
    let mut out = vec![];
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Some(rec) = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<FileRecord>(&b).ok()) else { continue };
        if matches!(rec.kind.as_str(), "project" | "package" | "dataset") {
            continue;
        }
        let paths: Vec<String> = rec.seen_at.iter().map(|s| s.path.clone()).collect();
        let name = rec.names.first().cloned().or_else(|| paths.first().and_then(|x| Path::new(x).file_name().map(|n| n.to_string_lossy().to_string()))).unwrap_or_default();
        if !name.is_empty() {
            out.push(Entry { sha256: rec.sha256.clone(), name, paths });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.sha256.cmp(&b.sha256)));
    out
}

impl Cache {
    /// The entries, re-read only when the stamp changed.
    pub fn entries(&mut self, dir: &Path) -> Arc<Vec<Entry>> {
        let s = stamp(dir);
        if let Some(e) = &self.entries
            && self.dir == dir
            && self.stamp == s
        {
            return e.clone();
        }
        let e = Arc::new(load(dir));
        *self = Cache { dir: dir.to_path_buf(), stamp: s, entries: Some(e.clone()) };
        e
    }
}

pub fn in_folder(entries: &[Entry], folder: &str) -> Vec<FileRef> {
    let f = Path::new(folder);
    let mut out: Vec<FileRef> = entries
        .iter()
        .filter_map(|e| e.paths.iter().find(|p| Path::new(p).starts_with(f)).map(|p| FileRef { sha256: e.sha256.clone(), path: p.clone(), name: e.name.clone() }))
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}
