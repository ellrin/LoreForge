//! New documents: built-in blank pages and the author's own templates
//! (`<app dir>/word-templates/*.docx`) (package C3, docs/word-mode.md §7).

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Page {
    A4,
    Letter,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Template {
    /// `blank-a4`, `blank-letter`, or `file:<file name>`.
    pub id: String,
    pub label: String,
    #[serde(skip)]
    pub path: Option<PathBuf>,
    pub page: Option<Page>,
}

/// A minimal valid .docx with Normal, Title, Heading 1–3, Caption and List
/// Paragraph styles; no font is named.
pub fn blank(page: Page) -> Vec<u8> {
    let _ = page;
    unimplemented!("C3")
}

/// The template with only its core properties reset (title, author cleared,
/// created and modified `now_iso`, revision 1); every other part unchanged.
pub fn from_template(bytes: &[u8], title: &str, now_iso: &str) -> Result<Vec<u8>, String> {
    let _ = (bytes, title, now_iso);
    Err("尚未實作 (C3)".into())
}

/// The built-in blanks first, then `dir`'s `*.docx` by name (lock files `~$…` skipped).
pub fn templates(dir: Option<&Path>) -> Vec<Template> {
    let _ = dir;
    unimplemented!("C3")
}
