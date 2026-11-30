//! An old .doc becomes a new .docx beside it through macOS `textutil`; the
//! .doc is never touched (package C6, docs/word-mode.md §7).

use std::path::{Path, PathBuf};

pub trait Runner {
    fn textutil(&self, from: &Path, to: &Path) -> Result<(), String>;
}

/// The real one: `textutil -convert docx <from> -output <to>`.
pub struct Textutil;

impl Runner for Textutil {
    fn textutil(&self, from: &Path, to: &Path) -> Result<(), String> {
        let _ = (from, to);
        Err("尚未實作 (C6)".into())
    }
}

/// `<stem>.docx` beside it, else `<stem> (轉).docx`, then a number: never an existing file.
pub fn dest_for(doc: &Path) -> PathBuf {
    let _ = doc;
    unimplemented!("C6")
}

/// Convert, check the result is a .docx, return its path.
pub fn convert(doc: &Path, runner: &dyn Runner) -> Result<PathBuf, String> {
    let _ = (doc, runner);
    Err("尚未實作 (C6)".into())
}
