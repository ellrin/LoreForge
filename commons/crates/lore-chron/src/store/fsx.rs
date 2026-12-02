//! Small file helpers shared by the store: atomic writes (also used by other crates through
//! `store::write_atomic`), plain-name checks, error helpers.

use crate::{Error, Result};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Ids and folder names become path parts: refuse anything that could leave its folder.
pub(crate) fn plain_name<'a>(what: &str, s: &'a str) -> Result<&'a str> {
    let bad = s.is_empty()
        || s == "."
        || s.contains("..")
        || s.starts_with('.')
        || s.contains(['/', '\\', '\0'])
        || s.chars().any(|c| c.is_control());
    if bad {
        return Err(Error::Invalid(format!("{what}「{s}」不是合法的名稱")));
    }
    Ok(s)
}

pub(crate) fn format_err(path: &Path, msg: impl std::fmt::Display) -> Error {
    Error::Format { file: path.display().to_string(), message: msg.to_string() }
}

/// Write `bytes` to a temp file in the same folder, then rename over `path`. A reader sees the
/// old file or the new one, never half of it; a failed write leaves no temp file behind.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let dir = path.parent().ok_or_else(|| Error::Invalid("沒有上層資料夾".into()))?;
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{name}.tmp-{}-{n}", std::process::id()));
    let res = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// `None` when the file does not exist.
pub(crate) fn read_opt(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_never_leaves_partial_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/a.txt");
        write_atomic(&p, b"old").unwrap();
        let big = "x".repeat(1 << 20);
        write_atomic(&p, big.as_bytes()).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap().len(), 1 << 20);
        // A failing write (target is a directory) keeps the folder clean and the target intact.
        let dir_target = d.path().join("sub/dir");
        std::fs::create_dir(&dir_target).unwrap();
        assert!(write_atomic(&dir_target, b"data").is_err());
        assert!(dir_target.is_dir());
        let names: Vec<String> =
            std::fs::read_dir(d.path().join("sub")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.contains(".tmp-")), "{names:?}");
    }

    #[test]
    fn bad_names_refused() {
        for bad in ["", ".", "..", "a/b", "../x", "a\\b", ".hidden", "x..y"] {
            assert!(plain_name("x", bad).is_err(), "{bad}");
        }
        for ok in ["p_01J", "news", "我的資料夾", "a b"] {
            assert!(plain_name("x", ok).is_ok(), "{ok}");
        }
    }
}
