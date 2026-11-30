//! A picture of a document's first page through Quick Look, cached by the
//! file's stamp (package C7, docs/word-mode.md §7).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub trait QuickLook {
    /// Writes `<file name>.png` into `out_dir` and returns its path.
    fn thumbnail(&self, file: &Path, size: u32, out_dir: &Path) -> Result<PathBuf, String>;
}

/// The real one: `qlmanage -t -s <size> -o <out_dir> <file>`.
pub struct Qlmanage;

/// Longest a single qlmanage run may take before it is killed.
const QL_TIMEOUT: Duration = Duration::from_secs(15);

/// The arguments of one qlmanage run.
fn ql_args(file: &Path, size: u32, out_dir: &Path) -> Vec<std::ffi::OsString> {
    vec![
        "-t".into(),
        "-s".into(),
        size.to_string().into(),
        "-o".into(),
        out_dir.as_os_str().to_owned(),
        file.as_os_str().to_owned(),
    ]
}

/// Where qlmanage puts the picture of `file`.
fn ql_output(file: &Path, out_dir: &Path) -> Result<PathBuf, String> {
    let name = file.file_name().ok_or("file has no name")?;
    let mut png = name.to_owned();
    png.push(".png");
    Ok(out_dir.join(png))
}

impl QuickLook for Qlmanage {
    fn thumbnail(&self, file: &Path, size: u32, out_dir: &Path) -> Result<PathBuf, String> {
        let out = ql_output(file, out_dir)?;
        let mut child = Command::new("qlmanage")
            .args(ql_args(file, size, out_dir))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("qlmanage: {e}"))?;
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if start.elapsed() > QL_TIMEOUT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("qlmanage timed out".into());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(format!("qlmanage: {e}")),
            }
        }
        // qlmanage exits 0 even when it made nothing.
        if out.is_file() {
            Ok(out)
        } else {
            Err("qlmanage made no picture".into())
        }
    }
}

/// The cached picture for this stamp, made once.
pub fn cached(file: &Path, stamp: &str, cache: &Path, ql: &dyn QuickLook) -> Result<PathBuf, String> {
    let token: String = stamp
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
        .collect();
    let target = cache.join(format!("thumb-{token}.png"));
    if target.is_file() {
        return Ok(target);
    }
    std::fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = cache.join(format!(".ql-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let made = ql
        .thumbnail(file, 512, &tmp)
        .and_then(|png| std::fs::rename(&png, &target).map_err(|e| e.to_string()));
    let _ = std::fs::remove_dir_all(&tmp);
    made?;
    // Older pictures of this document are stale now.
    if let Ok(rd) = std::fs::read_dir(cache) {
        for e in rd.flatten() {
            let p = e.path();
            let n = e.file_name().to_string_lossy().into_owned();
            if p != target && n.starts_with("thumb-") && n.ends_with(".png") {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Fake(Cell<u32>);
    impl QuickLook for Fake {
        fn thumbnail(&self, file: &Path, _size: u32, out_dir: &Path) -> Result<PathBuf, String> {
            self.0.set(self.0.get() + 1);
            let p = ql_output(file, out_dir)?;
            std::fs::write(&p, b"png").map_err(|e| e.to_string())?;
            Ok(p)
        }
    }

    #[test]
    fn real_quicklook_builds_args() {
        let a = ql_args(Path::new("/x/a.docx"), 256, Path::new("/o"));
        let a: Vec<String> = a.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(a, ["-t", "-s", "256", "-o", "/o", "/x/a.docx"]);
        assert_eq!(ql_output(Path::new("/x/a.docx"), Path::new("/o")).unwrap(), Path::new("/o/a.docx.png"));
    }

    #[test]
    fn cache_hit_skips_quicklook() {
        let d = tempfile::tempdir().unwrap();
        let f = Fake(Cell::new(0));
        let p1 = cached(Path::new("/x/a.docx"), "12:34/5", d.path(), &f).unwrap();
        assert_eq!(p1.file_name().unwrap(), "thumb-12-34-5.png");
        let p2 = cached(Path::new("/x/a.docx"), "12:34/5", d.path(), &f).unwrap();
        assert_eq!(p1, p2);
        assert_eq!(f.0.get(), 1);
    }

    #[test]
    fn stale_thumb_replaced() {
        let d = tempfile::tempdir().unwrap();
        let f = Fake(Cell::new(0));
        let old = cached(Path::new("/x/a.docx"), "1", d.path(), &f).unwrap();
        let new = cached(Path::new("/x/a.docx"), "2", d.path(), &f).unwrap();
        assert!(!old.exists());
        assert!(new.is_file());
        assert_eq!(f.0.get(), 2);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn real_quicklook_does_not_hang() {
        if !Path::new("/usr/bin/qlmanage").exists() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let (name, bytes) = crate::docx::compare::fixtures::all().remove(0);
        let file = d.path().join(name);
        std::fs::write(&file, bytes).unwrap();
        let out = d.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        let t = Instant::now();
        let r = Qlmanage.thumbnail(&file, 256, &out);
        assert!(t.elapsed() < Duration::from_secs(20));
        if let Ok(p) = r {
            assert!(p.is_file());
        }
    }
}
