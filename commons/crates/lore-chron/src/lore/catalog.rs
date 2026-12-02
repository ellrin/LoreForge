//! L-Shelf's catalog through lore-catalog records, behind a stat-only stamp: the record
//! folders' mtime, file count and newest file mtime. The records are re-read only when the
//! stamp changes (the idea of L-Echo's `find.rs`).

use super::FileRef;
use crate::tags::{key, parse, under};
use lore_catalog::record::FileRecord;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

#[derive(Clone, Debug, Default, PartialEq)]
struct DirStamp {
    mtime: Option<SystemTime>,
    count: usize,
    newest: Option<SystemTime>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stamp {
    files: DirStamp,
    edits: DirStamp,
}

fn dir_stamp(p: &Path) -> DirStamp {
    let mut s = DirStamp { mtime: std::fs::metadata(p).ok().and_then(|m| m.modified().ok()), ..Default::default() };
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            s.count += 1;
            if let Some(t) = e.metadata().ok().and_then(|m| m.modified().ok()) {
                s.newest = Some(s.newest.map_or(t, |n| n.max(t)));
            }
        }
    }
    s
}

pub fn stamp(dir: &Path) -> Stamp {
    Stamp { files: dir_stamp(&dir.join("files")), edits: dir_stamp(&dir.join("edits")) }
}

pub struct Entry {
    pub sha256: String,
    pub name: String,
    pub finder_tags: Vec<String>,
    pub paths: Vec<String>,
    /// Keys of Finder tags, topic, labels and the parent folder names.
    pub keys: Vec<String>,
}

#[derive(Default)]
pub struct Cache {
    dir: PathBuf,
    stamp: Stamp,
    entries: Option<Arc<Vec<Entry>>>,
}

fn strings(v: Option<&serde_json::Value>) -> Vec<String> {
    match v {
        Some(serde_json::Value::String(s)) => vec![s.clone()],
        Some(serde_json::Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => vec![],
    }
}

const TAG_FIELDS: [&str; 4] = ["topic", "labels", "tags", "categories"];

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
        if name.is_empty() {
            continue;
        }
        let mut raw: Vec<String> = rec.finder_tags.clone();
        for f in TAG_FIELDS {
            raw.extend(strings(rec.extra.get(f)));
        }
        if let Some(ev) = std::fs::read(dir.join("edits").join(format!("{}.json", rec.sha256))).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) {
            for f in TAG_FIELDS {
                raw.extend(strings(ev.get(f)));
            }
        }
        // the topic folder the file sits in (`Medical_Image_Segmentation`)
        for x in &paths {
            if let Some(n) = Path::new(x).parent().and_then(|d| d.file_name()) {
                raw.push(n.to_string_lossy().to_string());
            }
        }
        let mut keys: Vec<String> = vec![];
        for r in raw {
            let k = key(parse(&r).1);
            if !k.is_empty() && !keys.contains(&k) {
                keys.push(k);
            }
        }
        out.push(Entry { sha256: rec.sha256.clone(), name, finder_tags: rec.finder_tags.clone(), paths, keys });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.sha256.cmp(&b.sha256)));
    out
}

impl Cache {
    /// The entries, re-read only when the stamp changed. `loads` counts real reads.
    pub fn entries(&mut self, dir: &Path, loads: &AtomicUsize) -> Arc<Vec<Entry>> {
        let s = stamp(dir);
        if let Some(e) = &self.entries
            && self.dir == dir
            && self.stamp == s
        {
            return e.clone();
        }
        loads.fetch_add(1, Ordering::Relaxed);
        let e = Arc::new(load(dir));
        *self = Cache { dir: dir.to_path_buf(), stamp: s, entries: Some(e.clone()) };
        e
    }
}

fn file_ref(e: &Entry, path: &str) -> FileRef {
    FileRef { sha256: e.sha256.clone(), path: path.to_string(), name: e.name.clone(), finder_tags: e.finder_tags.clone() }
}

pub fn in_folder(entries: &[Entry], folder: &str) -> Vec<FileRef> {
    let f = Path::new(folder);
    let mut out: Vec<FileRef> = entries.iter().filter_map(|e| e.paths.iter().find(|p| Path::new(p).starts_with(f)).map(|p| file_ref(e, p))).collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

pub fn with_tags(entries: &[Entry], keys: &[String], limit: usize) -> Vec<FileRef> {
    let hit = |e: &Entry| e.keys.iter().any(|ek| keys.iter().any(|qk| under(ek, qk) || *ek == qk.replace('/', "-")));
    entries.iter().filter(|e| hit(e)).take(limit).map(|e| file_ref(e, e.paths.first().map(String::as_str).unwrap_or(""))).collect()
}
