//! Package S4 (docs/word-mode.md §7): Word files among the start screen's cards; Quick Look pictures.
//! The cards themselves are merged in `crate::home`; this file serves each file's picture.

use super::*;
use pc_core::docx::{file, thumb::{self, QuickLook}};

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/home/docs/{id}/thumb", get(thumbnail))
}

/// The cached picture of a Word file, made through `ql` once per file stamp.
/// None when the file is gone or Quick Look made nothing.
pub(crate) fn thumb_for(path: &Path, cache: &Path, ql: &dyn QuickLook) -> Option<Vec<u8>> {
    let stamp = file::stamp(path).ok()?.token();
    let png = thumb::cached(path, &stamp, cache, ql).ok()?;
    std::fs::read(png).ok()
}

async fn thumbnail(AxPath(id): AxPath<String>) -> axum::response::Response {
    let none = || (StatusCode::NOT_FOUND, "no picture").into_response();
    let Some(path) = path_of(&id) else { return none() };
    let cache = cache_dir(&id);
    // qlmanage can block for seconds: keep it off the async threads
    let made = tokio::task::spawn_blocking(move || thumb_for(&path, &cache, &thumb::Qlmanage)).await.ok().flatten();
    match made {
        Some(bytes) => ([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "no-cache")], bytes).into_response(),
        None => none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Fake {
        calls: Cell<u32>,
        fail: bool,
    }
    impl QuickLook for Fake {
        fn thumbnail(&self, file: &Path, _size: u32, out_dir: &Path) -> Result<PathBuf, String> {
            self.calls.set(self.calls.get() + 1);
            if self.fail {
                return Err("no quick look".into());
            }
            let out = out_dir.join(format!("{}.png", file.file_name().unwrap().to_string_lossy()));
            std::fs::write(&out, b"PNGDATA").map_err(|e| e.to_string())?;
            Ok(out)
        }
    }

    #[test]
    fn thumb_served_and_cached() {
        let root = std::env::temp_dir().join(format!("pc-docs-thumb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let doc = root.join("ellrin.docx");
        std::fs::write(&doc, b"bytes").unwrap();
        let cache = root.join("cache");
        let ql = Fake { calls: Cell::new(0), fail: false };
        assert_eq!(thumb_for(&doc, &cache, &ql).as_deref(), Some(&b"PNGDATA"[..]));
        assert_eq!(thumb_for(&doc, &cache, &ql).as_deref(), Some(&b"PNGDATA"[..]));
        assert_eq!(ql.calls.get(), 1, "second request comes from the cache");
        // a changed file is drawn again
        std::fs::write(&doc, b"other bytes").unwrap();
        assert!(thumb_for(&doc, &cache, &ql).is_some());
        assert_eq!(ql.calls.get(), 2);
        // missing file and Quick Look failure give nothing
        assert!(thumb_for(&root.join("gone.docx"), &cache, &ql).is_none());
        let bad = Fake { calls: Cell::new(0), fail: true };
        std::fs::write(&doc, b"third").unwrap();
        assert!(thumb_for(&doc, &root.join("cache2"), &bad).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
