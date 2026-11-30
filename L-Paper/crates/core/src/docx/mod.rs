//! Word 模式: a .docx edited where it is (docs/word-mode.md).
//!
//! Pure parts only (no server): the file and its stamp, the text and outline,
//! blank documents and templates, the part-by-part comparison that guards a
//! save, the list of opened Word files (`documents.toml`), .doc conversion and
//! Quick Look thumbnails. The editor itself runs in the page.

pub mod blank;
pub mod compare;
pub mod doc;
pub mod file;
pub mod patch;
pub mod registry;
pub mod text;
pub mod thumb;
