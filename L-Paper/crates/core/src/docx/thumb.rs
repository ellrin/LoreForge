//! A picture of a document's first page through Quick Look, cached by the
//! file's stamp (package C7, docs/word-mode.md §7).

use std::path::{Path, PathBuf};

pub trait QuickLook {
    /// Writes `<file name>.png` into `out_dir` and returns its path.
    fn thumbnail(&self, file: &Path, size: u32, out_dir: &Path) -> Result<PathBuf, String>;
}

/// The real one: `qlmanage -t -s <size> -o <out_dir> <file>`.
pub struct Qlmanage;

impl QuickLook for Qlmanage {
    fn thumbnail(&self, file: &Path, size: u32, out_dir: &Path) -> Result<PathBuf, String> {
        let _ = (file, size, out_dir);
        Err("尚未實作 (C7)".into())
    }
}

/// The cached picture for this stamp, made once.
pub fn cached(file: &Path, stamp: &str, cache: &Path, ql: &dyn QuickLook) -> Result<PathBuf, String> {
    let _ = (file, stamp, cache, ql);
    Err("尚未實作 (C7)".into())
}
