//! The Word files L-Paper has opened (`documents.toml`, beside `opened.toml`).
//! Kept apart from `opened.toml` on purpose: everything that reads that list
//! takes each entry for a paper folder (docs/word-mode.md §2), and removing a
//! paper may send its folder to the Trash. A Word file must never be one of them.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DocEntry {
    pub id: String,
    pub path: PathBuf,
    /// Milliseconds since 1970 of the last opening.
    #[serde(default)]
    pub opened: u64,
    /// The paper this file was made from (切換 from LaTeX), by its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twin: Option<String>,
    /// When `twin` was made (milliseconds since 1970): either side changed after it = 舊了.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twin_made: Option<u64>,
    /// The .doc it was converted from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Docs {
    #[serde(default, rename = "doc")]
    pub docs: Vec<DocEntry>,
}

/// Path words of the routes beside /api/docs/{id}: a file may not take them as its id.
const RESERVED: &[&str] = &["new", "open", "templates", "convert-doc"];

/// The same file, also through a symbolic link or another spelling of the path.
pub fn same(a: &Path, b: &Path) -> bool {
    a == b || a.canonicalize().ok().is_some_and(|x| b.canonicalize().ok().is_some_and(|y| x == y))
}

/// A file name as an id: letters, digits, space, - _ . only.
fn id_from(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let stem = match name.rfind('.') {
        Some(i) => name[..i].to_string(),
        None => name,
    };
    let s: String = stem.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') { c } else { ' ' }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_start_matches('.').trim().to_string();
    if s.is_empty() { "document".into() } else { s }
}

impl Docs {
    /// A missing or unreadable list is empty, never an error.
    pub fn load(file: &Path) -> Docs {
        std::fs::read_to_string(file).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        crate::paper::write_atomic(file, &text)
    }

    /// Add (or touch) the file at `path`; the same file again keeps its id.
    pub fn add(&mut self, path: &Path, now: u64) -> String {
        if let Some(e) = self.docs.iter_mut().find(|e| same(&e.path, path)) {
            e.opened = now;
            return e.id.clone();
        }
        let base = id_from(path);
        let id = (1..).map(|k| if k == 1 { base.clone() } else { format!("{base} {k}") }).find(|i| !RESERVED.contains(&i.as_str()) && !self.docs.iter().any(|e| &e.id == i)).expect("a free id");
        self.docs.push(DocEntry { id: id.clone(), path: path.to_path_buf(), opened: now, twin: None, twin_made: None, origin: None });
        id
    }

    pub fn get(&self, id: &str) -> Option<&DocEntry> {
        self.docs.iter().find(|e| e.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut DocEntry> {
        self.docs.iter_mut().find(|e| e.id == id)
    }

    pub fn by_path(&self, path: &Path) -> Option<&DocEntry> {
        self.docs.iter().find(|e| same(&e.path, path))
    }

    /// Only the list entry goes; the file stays.
    pub fn forget(&mut self, id: &str) -> bool {
        let n = self.docs.len();
        self.docs.retain(|e| e.id != id);
        self.docs.len() != n
    }

    /// Record (or clear) the paper this file was made from, and when.
    pub fn set_twin(&mut self, id: &str, twin: Option<String>, now: u64) {
        if let Some(e) = self.get_mut(id) {
            e.twin_made = twin.as_ref().map(|_| now);
            e.twin = twin;
        }
    }

    /// The newest Word file made from this paper.
    pub fn twin_of_paper(&self, paper: &str) -> Option<&DocEntry> {
        self.docs.iter().filter(|e| e.twin.as_deref() == Some(paper)).max_by_key(|e| e.twin_made.unwrap_or(0))
    }

    /// Newest first.
    pub fn recent(&self) -> Vec<&DocEntry> {
        let mut v: Vec<&DocEntry> = self.docs.iter().collect();
        v.sort_by(|a, b| b.opened.cmp(&a.opened).then_with(|| a.id.cmp(&b.id)));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_missing_or_broken_is_empty() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Docs::load(&d.path().join("none.toml")), Docs::default());
        std::fs::write(d.path().join("bad.toml"), "[[doc]\nid=").unwrap();
        assert_eq!(Docs::load(&d.path().join("bad.toml")), Docs::default());
    }

    #[test]
    fn add_same_path_same_id() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("plan.docx");
        std::fs::write(&f, b"x").unwrap();
        let link = d.path().join("link.docx");
        std::os::unix::fs::symlink(&f, &link).unwrap();
        let mut r = Docs::default();
        let a = r.add(&f, 1);
        assert_eq!(r.add(&f, 2), a);
        assert_eq!(r.add(&link, 3), a, "a link to the same file is the same entry");
        assert_eq!(r.docs.len(), 1);
        assert_eq!(r.get(&a).unwrap().opened, 3);
    }

    #[test]
    fn add_unique_ids() {
        let mut r = Docs::default();
        let a = r.add(Path::new("/x/ellrin plan.docx"), 1);
        let b = r.add(Path::new("/y/ellrin plan.docx"), 2);
        let c = r.add(Path::new("/z/.docx"), 3);
        assert_eq!(a, "ellrin plan");
        assert_eq!(b, "ellrin plan 2");
        assert_eq!(c, "document");
        assert_eq!(r.add(Path::new("/w/new.docx"), 4), "new 2", "a route's word is never an id");
    }

    #[test]
    fn forget_and_lookup() {
        let mut r = Docs::default();
        let a = r.add(Path::new("/x/a.docx"), 1);
        assert!(r.by_path(Path::new("/x/a.docx")).is_some());
        assert!(r.forget(&a));
        assert!(!r.forget(&a));
        assert!(r.get(&a).is_none());
    }

    #[test]
    fn twin_both_ways() {
        let mut r = Docs::default();
        let a = r.add(Path::new("/x/old.docx"), 1);
        let b = r.add(Path::new("/x/new.docx"), 2);
        r.set_twin(&a, Some("daidai study".into()), 10);
        r.set_twin(&b, Some("daidai study".into()), 20);
        assert_eq!(r.twin_of_paper("daidai study").unwrap().id, b, "the newest one made");
        assert_eq!(r.get(&a).unwrap().twin_made, Some(10));
        r.set_twin(&b, None, 30);
        assert_eq!(r.get(&b).unwrap().twin_made, None);
        assert_eq!(r.twin_of_paper("daidai study").unwrap().id, a);
    }

    #[test]
    fn save_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("sub/documents.toml");
        let mut r = Docs::default();
        let a = r.add(Path::new("/x/計畫書.docx"), 5);
        r.set_twin(&a, Some("p".into()), 6);
        r.save(&file).unwrap();
        assert_eq!(Docs::load(&file), r);
        assert!(!d.path().join("sub/.documents.toml.tmp~").exists());
    }
}
