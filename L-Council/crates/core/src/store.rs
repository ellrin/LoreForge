//! Package B1: the files of docs/l-council.md §4 under `private/LoreCouncil/meetings/`.
//!
//! Frozen: the name [`FileStore`], [`FileStore::open`], and `impl crate::Store for FileStore`
//! (the trait says what every method does). Tests use temp dirs only.

use std::path::PathBuf;

/// [`crate::Store`] on disk. `root` is the folder that holds `meetings/` (it need not exist yet).
pub struct FileStore {
    #[allow(dead_code)]
    root: PathBuf,
}

impl FileStore {
    pub fn open(root: impl Into<PathBuf>) -> FileStore {
        FileStore { root: root.into() }
    }
}
