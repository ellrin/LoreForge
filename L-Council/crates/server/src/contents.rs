//! Package N1: the files the author adds to a meeting (「加入檔案」, docs/l-council.md §11).
//!
//! A file stays where the author keeps it: a [`Content`] is its place, what it is and how much
//! text was read of it. The text itself is kept in the cache (`<cache>/contents/<id>.txt`), which
//! may be wiped: it is then read again from the file. Nothing here calls a model or the network.
//!
//! Frozen (W0): [`EXTENSIONS`], [`add`], [`text`]. Both block (a large PDF takes seconds): call
//! them off the async threads.

use lc_core::Content;
use std::path::Path;

/// The file extensions a meeting can read (lower case, without the dot): what
/// `lore_catalog::fulltext` reads as `pdf`, `text`, `document` and `slides`.
pub const EXTENSIONS: [&str; 10] = ["pdf", "txt", "md", "markdown", "tex", "docx", "docm", "pptx", "pptm", "bib"];

/// The folder of the cached texts inside the server's cache folder.
pub const DIR: &str = "contents";

/// Reads a file the author picked: its id (from its bytes), name, kind, pages and how much text
/// it has, and keeps the text in the cache. Never fails: a file that is missing, of another kind,
/// too large or without text comes back with `chars` 0 and a `note` that says why in one short
/// line (Traditional Chinese); its id is then made from the path.
pub fn add(cache: &Path, path: &Path) -> Content {
    let _ = cache;
    let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Content { id: String::new(), path: path.to_string_lossy().into_owned(), title, kind: String::new(), pages: 0, chars: 0, note: "還沒做（N1）".into() }
}

/// The whole text of a content: from the cache, else read again from the file (and cached).
/// `Err` = why there is none, one line for the author (「檔案不在原來的位置了：…」).
pub fn text(cache: &Path, c: &Content) -> Result<String, String> {
    let _ = (cache, c);
    Err("還沒做（N1）".into())
}
