//! The .docx on disk: its stamp (length, modification time, sha256) and a
//! save that never overwrites a file changed outside L-Paper (package C1,
//! docs/word-mode.md §7).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::paper::write_atomic_bytes;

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

/// How many earlier copies of one file `write` keeps.
const KEEP_VERSIONS: usize = 5;

/// The stamp of the file at `path`.
pub fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let meta = std::fs::metadata(path)?;
    let modified_ms = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut len = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        len += n as u64;
    }
    let sha256 = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok(Stamp { len, modified_ms, sha256 })
}

/// A zip with `word/document.xml`.
pub fn is_docx(bytes: &[u8]) -> bool {
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else {
        return false;
    };
    zip.by_name("word/document.xml").is_ok()
}

/// Write `bytes` to `path` atomically (a temporary file beside it, then a
/// rename). `expect` is the token the page read; a different file on disk is
/// `Changed` and nothing is written. The previous file is copied into
/// `versions` first (`<stem>-<time>.docx`, the newest five kept).
pub fn write(path: &Path, bytes: &[u8], expect: Option<&str>, versions: &Path) -> Result<Stamp, WriteError> {
    if !is_docx(bytes) {
        return Err(WriteError::NotDocx);
    }
    let io = |e: std::io::Error| WriteError::Io(e.to_string());
    if path.exists() {
        let current = stamp(path).map_err(io)?;
        if let Some(token) = expect {
            if token != current.token() {
                return Err(WriteError::Changed(current));
            }
        }
        keep_version(path, versions).map_err(io)?;
    }
    write_atomic_bytes(path, bytes).map_err(io)?;
    stamp(path).map_err(io)
}

/// Copy the file at `path` into `versions` and prune that stem's older copies.
fn keep_version(path: &Path, versions: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(versions)?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "document".into());
    let mut ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let mut target: PathBuf = versions.join(format!("{stem}-{}.docx", time_label(ms)));
    while target.exists() {
        ms += 1;
        target = versions.join(format!("{stem}-{}.docx", time_label(ms)));
    }
    std::fs::copy(path, &target)?;
    // Only names of the form `<stem>-YYYYMMDD-HHMMSS-mmm.docx` belong to this stem.
    let prefix = format!("{stem}-");
    let mut mine: Vec<String> = std::fs::read_dir(versions)?
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| {
            n.strip_prefix(&prefix)
                .and_then(|r| r.strip_suffix(".docx"))
                .is_some_and(is_time_label)
        })
        .collect();
    mine.sort();
    let excess = mine.len().saturating_sub(KEEP_VERSIONS);
    for name in mine.into_iter().take(excess) {
        let _ = std::fs::remove_file(versions.join(name));
    }
    Ok(())
}

fn is_time_label(s: &str) -> bool {
    let p: Vec<&str> = s.split('-').collect();
    p.len() == 3 && [8, 6, 3].iter().zip(&p).all(|(n, x)| x.len() == *n && x.bytes().all(|b| b.is_ascii_digit()))
}

/// `YYYYMMDD-HHMMSS-mmm` in UTC for a Unix time in milliseconds.
fn time_label(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    // Civil-from-days (proleptic Gregorian).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}-{:03}", rem / 3600, rem % 3600 / 60, rem % 60, ms % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::compare::fixtures;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pc-docx-file-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn two_docx() -> (Vec<u8>, Vec<u8>) {
        let all = fixtures::all();
        (all[0].1.clone(), all[1].1.clone())
    }

    #[test]
    fn stamp_changes_when_bytes_change() {
        let d = tmp("stamp");
        let (a, b) = two_docx();
        let p = d.join("ellrin.docx");
        std::fs::write(&p, &a).unwrap();
        let s1 = stamp(&p).unwrap();
        assert_eq!(s1.len, a.len() as u64);
        assert_eq!(s1.sha256.len(), 64);
        assert_eq!(s1, stamp(&p).unwrap());
        std::fs::write(&p, &b).unwrap();
        let s2 = stamp(&p).unwrap();
        assert_ne!(s1.sha256, s2.sha256);
        assert_ne!(s1.token(), s2.token());
        assert!(stamp(&d.join("missing.docx")).is_err());
    }

    #[test]
    fn is_docx_rejects_others() {
        let (a, _) = two_docx();
        assert!(is_docx(&a));
        assert!(!is_docx(b""));
        assert!(!is_docx(b"plain text, not a zip"));
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            use std::io::Write;
            let mut w = zip::ZipWriter::new(&mut buf);
            w.start_file("ppt/presentation.xml", zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b"<p/>").unwrap();
            w.finish().unwrap();
        }
        assert!(!is_docx(&buf.into_inner()));
    }

    #[test]
    fn write_refuses_when_changed_outside() {
        let d = tmp("changed");
        let (a, b) = two_docx();
        let c = fixtures::all()[2].1.clone();
        let p = d.join("daidai.docx");
        let v = d.join("versions");
        // A missing file with no expectation is created.
        let s = write(&p, &a, None, &v).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), a);
        assert!(!v.exists());
        // The right token passes.
        let s2 = write(&p, &c, Some(&s.token()), &v).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), c);
        // Someone else changes the file; the old token is refused.
        std::fs::write(&p, &b).unwrap();
        let err = write(&p, &a, Some(&s2.token()), &v).unwrap_err();
        assert_eq!(err, WriteError::Changed(stamp(&p).unwrap()));
        assert_eq!(std::fs::read(&p).unwrap(), b);
    }

    #[test]
    fn write_is_atomic_leaves_no_temp() {
        let d = tmp("atomic");
        let (a, b) = two_docx();
        let p = d.join("ellrin.docx");
        write(&p, &a, None, &d.join("versions")).unwrap();
        let s = write(&p, &b, None, &d.join("versions")).unwrap();
        assert_eq!(s, stamp(&p).unwrap());
        let names: Vec<String> =
            std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        assert!(names.iter().all(|n| !n.contains("tmp")), "{names:?}");
    }

    #[test]
    fn versions_keep_last_five() {
        let d = tmp("versions");
        let (a, b) = two_docx();
        let p = d.join("ellrin.docx");
        let v = d.join("versions");
        // A neighbour stem must not be pruned by another's count.
        std::fs::create_dir_all(&v).unwrap();
        std::fs::write(v.join("ellrin-extra-20200101-000000-000.docx"), &a).unwrap();
        write(&p, &a, None, &v).unwrap();
        for i in 0..8 {
            write(&p, if i % 2 == 0 { &b } else { &a }, None, &v).unwrap();
        }
        let mut names: Vec<String> = std::fs::read_dir(&v)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with("ellrin-2"))
            .collect();
        names.sort();
        assert_eq!(names.len(), 5, "{names:?}");
        assert!(names.iter().all(|n| n.len() == "ellrin-20260101-000000-000.docx".len()));
        assert!(v.join("ellrin-extra-20200101-000000-000.docx").exists());
    }

    #[test]
    fn write_refuses_non_docx() {
        let d = tmp("nondocx");
        let (a, _) = two_docx();
        let p = d.join("ellrin.docx");
        let v = d.join("versions");
        write(&p, &a, None, &v).unwrap();
        let err = write(&p, b"not a docx", None, &v).unwrap_err();
        assert_eq!(err, WriteError::NotDocx);
        assert_eq!(std::fs::read(&p).unwrap(), a);
        assert!(!v.exists());
    }

    #[test]
    fn time_label_known_value() {
        assert_eq!(time_label(1_700_000_000_123), "20231114-221320-123");
    }
}
