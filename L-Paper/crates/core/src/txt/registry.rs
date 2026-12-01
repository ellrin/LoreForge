//! Registry of plain-text files opened or created in L-Paper (`texts.toml`, beside `documents.toml`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEntry {
    pub id: String,
    pub path: PathBuf,
    /// Milliseconds since 1970 of the last opening/edit.
    #[serde(default)]
    pub opened: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Texts {
    #[serde(default, rename = "text")]
    pub texts: Vec<TextEntry>,
}

/// Path words of the routes beside `/api/texts/{id}`: a file may not take them as its id.
const RESERVED: &[&str] = &["new", "open", "list"];

/// Same path check (handles symlinks).
pub fn same(a: &Path, b: &Path) -> bool {
    a == b || a.canonicalize().ok().is_some_and(|x| b.canonicalize().ok().is_some_and(|y| x == y))
}

/// A file name as an id: letters, digits, space, `-`, `_`, `.` only.
fn id_from(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let stem = match name.rfind('.') {
        Some(i) => name[..i].to_string(),
        None => name,
    };
    let s: String = stem
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') { c } else { ' ' })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_start_matches('.').trim().to_string();
    if s.is_empty() { "text".into() } else { s }
}

impl Texts {
    /// A missing or unreadable list is empty, never an error.
    pub fn load(file: &Path) -> Texts {
        std::fs::read_to_string(file).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(d) = file.parent() {
            if !d.as_os_str().is_empty() {
                std::fs::create_dir_all(d)?;
            }
        }
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        crate::paper::write_atomic(file, &text)
    }

    /// Add (or touch) the file at `path`; the same file again keeps its id.
    pub fn add(&mut self, path: &Path, now: u64) -> String {
        if let Some(e) = self.texts.iter_mut().find(|e| same(&e.path, path)) {
            e.opened = now;
            return e.id.clone();
        }
        let base = id_from(path);
        let id = (1..)
            .map(|k| if k == 1 { base.clone() } else { format!("{base} {k}") })
            .find(|i| !RESERVED.contains(&i.as_str()) && !self.texts.iter().any(|e| &e.id == i))
            .expect("a free id");
        self.texts.push(TextEntry { id: id.clone(), path: path.to_path_buf(), opened: now });
        id
    }

    pub fn get(&self, id: &str) -> Option<&TextEntry> {
        self.texts.iter().find(|e| e.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut TextEntry> {
        self.texts.iter_mut().find(|e| e.id == id)
    }

    pub fn by_path(&self, path: &Path) -> Option<&TextEntry> {
        self.texts.iter().find(|e| same(&e.path, path))
    }

    /// Update the stored path for an existing entry (called when `lore-vault` auto-files or undoes).
    pub fn update_path(&mut self, id: &str, new_path: &Path, now: u64) -> bool {
        if let Some(e) = self.get_mut(id) {
            e.path = new_path.to_path_buf();
            e.opened = now;
            true
        } else {
            false
        }
    }

    /// Only the list entry goes; the file stays.
    pub fn forget(&mut self, id: &str) -> bool {
        let n = self.texts.len();
        self.texts.retain(|e| e.id != id);
        self.texts.len() != n
    }

    /// Newest first, tie-breaking by id ascending.
    pub fn recent(&self) -> Vec<&TextEntry> {
        let mut v: Vec<&TextEntry> = self.texts.iter().collect();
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
        assert_eq!(Texts::load(&d.path().join("missing.toml")), Texts::default());
        std::fs::write(d.path().join("broken.toml"), "[[text]\nid=").unwrap();
        assert_eq!(Texts::load(&d.path().join("broken.toml")), Texts::default());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("sub/texts.toml");
        let mut r = Texts::default();
        r.add(Path::new("/x/研究筆記.md"), 100);
        r.add(Path::new("/y/todo.txt"), 200);
        r.save(&file).unwrap();

        assert_eq!(Texts::load(&file), r);
        assert!(!d.path().join("sub/.texts.toml.tmp~").exists());
    }

    #[test]
    fn add_deduplicates_same_path_and_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("memo.txt");
        std::fs::write(&f, "hi").unwrap();
        let link = d.path().join("memo-link.txt");
        std::os::unix::fs::symlink(&f, &link).unwrap();

        let mut r = Texts::default();
        let id = r.add(&f, 10);
        assert_eq!(r.add(&f, 20), id);
        assert_eq!(r.add(&link, 30), id);
        assert_eq!(r.texts.len(), 1);
        assert_eq!(r.get(&id).unwrap().opened, 30);
    }

    #[test]
    fn add_allocates_unique_ids_and_avoids_reserved() {
        let mut r = Texts::default();
        assert_eq!(r.add(Path::new("/a/meeting notes.md"), 1), "meeting notes");
        assert_eq!(r.add(Path::new("/b/meeting notes.txt"), 2), "meeting notes 2");
        assert_eq!(r.add(Path::new("/c/.txt"), 3), "text");
        assert_eq!(r.add(Path::new("/d/new.txt"), 4), "new 2");
        assert_eq!(r.add(Path::new("/e/open.md"), 5), "open 2");
        assert_eq!(r.add(Path::new("/f/list.markdown"), 6), "list 2");
    }

    #[test]
    fn update_path_forget_and_lookup() {
        let mut r = Texts::default();
        let id = r.add(Path::new("/inbox/draft.md"), 10);
        assert!(r.by_path(Path::new("/inbox/draft.md")).is_some());

        assert!(r.update_path(&id, Path::new("/vault/2026/draft.md"), 50));
        assert!(!r.update_path("nonexistent", Path::new("/vault/x.md"), 60));

        let entry = r.get(&id).unwrap();
        assert_eq!(entry.path, Path::new("/vault/2026/draft.md"));
        assert_eq!(entry.opened, 50);
        assert!(r.by_path(Path::new("/vault/2026/draft.md")).is_some());
        assert!(r.by_path(Path::new("/inbox/draft.md")).is_none());

        assert!(r.forget(&id));
        assert!(!r.forget(&id));
        assert!(r.get(&id).is_none());
    }

    #[test]
    fn recent_orders_by_opened_desc_then_id_asc() {
        let mut r = Texts::default();
        r.add(Path::new("/a/zeta.txt"), 200);
        r.add(Path::new("/b/alpha.txt"), 200);
        r.add(Path::new("/c/newest.txt"), 300);
        r.add(Path::new("/d/oldest.txt"), 100);

        let ids: Vec<&str> = r.recent().into_iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, vec!["newest", "alpha", "zeta", "oldest"]);
    }
}
