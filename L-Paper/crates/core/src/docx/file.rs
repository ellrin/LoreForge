//! The .docx on disk: its stamp (length, modification time, sha256) and a
//! save that never overwrites a file changed outside L-Paper (package C1,
//! docs/word-mode.md §7).

use std::path::Path;

/// What a file looked like when it was read: a save carries its token and is
/// refused when the file on disk no longer matches.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Stamp {
    pub len: u64,
    pub modified_ms: u64,
    pub sha256: String,
}

impl Stamp {
    /// `"<len>-<modified_ms>-<first 16 hex of sha256>"`.
    pub fn token(&self) -> String {
        format!("{}-{}-{}", self.len, self.modified_ms, &self.sha256[..self.sha256.len().min(16)])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    /// The file on disk is not the one the page read; its current stamp.
    Changed(Stamp),
    /// The bytes are not a .docx.
    NotDocx,
    Io(String),
}

/// The stamp of the file at `path`.
pub fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let _ = path;
    Err(std::io::Error::other("尚未實作 (C1)"))
}

/// A zip with `word/document.xml`.
pub fn is_docx(bytes: &[u8]) -> bool {
    let _ = bytes;
    unimplemented!("C1")
}

/// Write `bytes` to `path` atomically (a temporary file beside it, then a
/// rename). `expect` is the token the page read; a different file on disk is
/// `Changed` and nothing is written. The previous file is copied into
/// `versions` first (`<stem>-<time>.docx`, the newest five kept).
pub fn write(path: &Path, bytes: &[u8], expect: Option<&str>, versions: &Path) -> Result<Stamp, WriteError> {
    let _ = (path, bytes, expect, versions);
    Err(WriteError::Io("尚未實作 (C1)".into()))
}
