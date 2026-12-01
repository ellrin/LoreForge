//! Plain-text file reading, atomic writing, stamp-based conflict detection, and backup cache.

use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::paper::write_atomic;

/// How many earlier copies of one file `write` keeps in `versions_dir`.
const KEEP_VERSIONS: usize = 5;

/// File identity stamp (`mtime_ms-size-sha256_prefix`), compatible with `If-Match`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub mtime_ms: u64,
    pub size: u64,
    pub sha256: String,
}

impl Stamp {
    /// Short HTTP header token (`<mtime_ms>-<size>-<sha16>`).
    pub fn token(&self) -> String {
        let short = &self.sha256[..self.sha256.len().min(16)];
        format!("{}-{}-{}", self.mtime_ms, self.size, short)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("檔案在 L-Paper 外被改過了")]
    Changed(Stamp),
    #[error("檔案讀寫錯誤：{0}")]
    Io(String),
}

/// Compute the stamp of a plain-text file on disk.
pub fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let meta = std::fs::metadata(path)?;
    let mtime_ms = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    let sha256 = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok(Stamp { mtime_ms, size, sha256 })
}

/// Read UTF-8 text from disk (strips optional UTF-8 BOM, normalizes `\r\n` and `\r` to `\n`).
pub fn read(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Atomically write UTF-8 text to `path`, verifying `expected_stamp` if given, and backing up the
/// previous version into `versions_dir` (keeping the newest 5 backups).
pub fn write(
    path: &Path,
    content: &str,
    expected_stamp: Option<&str>,
    versions_dir: &Path,
) -> Result<Stamp, WriteError> {
    let io = |e: std::io::Error| WriteError::Io(e.to_string());
    if path.exists() {
        if let Some(exp) = expected_stamp {
            let cur = stamp(path).map_err(io)?;
            if cur.token() != exp {
                return Err(WriteError::Changed(cur));
            }
        }
        keep_version(path, versions_dir).map_err(io)?;
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
    }
    write_atomic(path, content).map_err(io)?;
    stamp(path).map_err(io)
}

/// Copy the file at `path` into `versions_dir/<timestamp_ms>.bak` and prune oldest backups so at
/// most `KEEP_VERSIONS` remain.
fn keep_version(path: &Path, versions_dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(versions_dir)?;
    let mut ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut target = versions_dir.join(format!("{ms}.bak"));
    while target.exists() {
        ms += 1;
        target = versions_dir.join(format!("{ms}.bak"));
    }
    std::fs::copy(path, &target)?;

    let mut backups: Vec<(u64, String)> = std::fs::read_dir(versions_dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let ts = name.strip_suffix(".bak")?.parse::<u64>().ok()?;
            Some((ts, name))
        })
        .collect();
    backups.sort_by_key(|(ts, _)| *ts);
    let excess = backups.len().saturating_sub(KEEP_VERSIONS);
    for (_, name) in backups.into_iter().take(excess) {
        let _ = std::fs::remove_file(versions_dir.join(name));
    }
    Ok(())
}

/// Extract a display title (first non-empty line, stripping leading `#` markdown heading markers)
/// and plain-text body preview from a text document.
pub fn extract_title_and_body(content: &str) -> (Option<String>, String) {
    let title = content.lines().find_map(|line| {
        let cleaned = line.trim().trim_start_matches('#').trim();
        if cleaned.is_empty() {
            None
        } else {
            let truncated: String = cleaned.chars().take(80).collect();
            Some(truncated.trim_end().to_string())
        }
    });
    (title, content.trim().to_string())
}

/// True if `path` has a supported plain-text extension (`.txt`, `.md`, `.markdown`).
pub fn is_text_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "txt" | "md" | "markdown"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_stability_and_change_detection() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("note.txt");
        std::fs::write(&p, "hello world").unwrap();

        let s1 = stamp(&p).unwrap();
        assert_eq!(s1.size, 11);
        assert_eq!(s1.sha256.len(), 64);
        assert_eq!(s1, stamp(&p).unwrap());
        assert_eq!(s1.token(), format!("{}-{}-{}", s1.mtime_ms, s1.size, &s1.sha256[..16]));

        std::fs::write(&p, "hello loreforge").unwrap();
        let s2 = stamp(&p).unwrap();
        assert_ne!(s1.sha256, s2.sha256);
        assert_ne!(s1.token(), s2.token());

        assert!(stamp(&d.path().join("missing.txt")).is_err());
    }

    #[test]
    fn read_strips_bom_and_normalizes_line_endings() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("mixed.txt");
        let mut raw = Vec::new();
        raw.extend_from_slice(b"\xEF\xBB\xBF");
        raw.extend_from_slice(b"line 1\r\nline 2\rline 3\nline 4");
        std::fs::write(&p, raw).unwrap();

        let text = read(&p).unwrap();
        assert_eq!(text, "line 1\nline 2\nline 3\nline 4");

        // Lossy UTF-8 fallback does not panic or error on invalid bytes.
        let bad = d.path().join("lossy.txt");
        std::fs::write(&bad, [b'a', 0xff, b'b']).unwrap();
        let lossy = read(&bad).unwrap();
        assert_eq!(lossy, "a\u{fffd}b");
    }

    #[test]
    fn write_atomic_creates_parents_and_leaves_no_temp() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("nested/dir/memo.md");
        let v = d.path().join("versions");

        let s1 = write(&p, "first draft", None, &v).unwrap();
        assert_eq!(read(&p).unwrap(), "first draft");
        assert!(!v.exists(), "creating a brand new file should not create a backup");

        let s2 = write(&p, "second draft", Some(&s1.token()), &v).unwrap();
        assert_eq!(s2, stamp(&p).unwrap());
        assert_eq!(read(&p).unwrap(), "second draft");

        let entries: Vec<String> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert!(entries.iter().all(|n| !n.contains("tmp")), "{entries:?}");
    }

    #[test]
    fn write_refuses_when_changed_outside() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("draft.txt");
        let v = d.path().join("versions");

        let s1 = write(&p, "v1", None, &v).unwrap();
        let s2 = write(&p, "v2", Some(&s1.token()), &v).unwrap();

        // External edit invalidates s2 token.
        std::fs::write(&p, "external edit").unwrap();
        let external = stamp(&p).unwrap();
        let err = write(&p, "v3", Some(&s2.token()), &v).unwrap_err();
        assert_eq!(err, WriteError::Changed(external));
        assert_eq!(read(&p).unwrap(), "external edit");
    }

    #[test]
    fn write_prunes_backups_keeping_newest_five() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("journal.txt");
        let v = d.path().join("versions");

        // Unrelated files in versions_dir should be untouched.
        std::fs::create_dir_all(&v).unwrap();
        std::fs::write(v.join("keep.txt"), "unrelated").unwrap();

        write(&p, "v0", None, &v).unwrap();
        for i in 1..=8 {
            write(&p, &format!("v{i}"), None, &v).unwrap();
        }

        let mut baks: Vec<(u64, String)> = std::fs::read_dir(&v)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let ts = name.strip_suffix(".bak")?.parse::<u64>().ok()?;
                Some((ts, name))
            })
            .collect();
        baks.sort_by_key(|(ts, _)| *ts);
        assert_eq!(baks.len(), 5, "{baks:?}");

        let contents: Vec<String> = baks
            .iter()
            .map(|(_, name)| std::fs::read_to_string(v.join(name)).unwrap())
            .collect();
        assert_eq!(contents, vec!["v3", "v4", "v5", "v6", "v7"]);
        assert!(v.join("keep.txt").exists());
    }

    #[test]
    fn extract_title_and_body_handles_plain_markdown_and_empty() {
        let (t, b) = extract_title_and_body("\n  Plain title line  \nSecond line\n");
        assert_eq!(t.as_deref(), Some("Plain title line"));
        assert_eq!(b, "Plain title line  \nSecond line");

        let (t, b) = extract_title_and_body("\n###   Markdown Heading  \n\nBody paragraph.\n");
        assert_eq!(t.as_deref(), Some("Markdown Heading"));
        assert_eq!(b, "###   Markdown Heading  \n\nBody paragraph.");

        let (t, b) = extract_title_and_body("   \n\t\n  ");
        assert_eq!(t, None);
        assert_eq!(b, "");

        let long = format!("# {}", "漢".repeat(100));
        let (t, _) = extract_title_and_body(&long);
        assert_eq!(t.as_ref().unwrap().chars().count(), 80);
    }

    #[test]
    fn is_text_path_matches_extensions_case_insensitively() {
        assert!(is_text_path(Path::new("notes.txt")));
        assert!(is_text_path(Path::new("/a/b/NOTES.TXT")));
        assert!(is_text_path(Path::new("readme.md")));
        assert!(is_text_path(Path::new("README.MD")));
        assert!(is_text_path(Path::new("doc.markdown")));
        assert!(is_text_path(Path::new("doc.MarkDown")));

        assert!(!is_text_path(Path::new("paper.docx")));
        assert!(!is_text_path(Path::new("main.tex")));
        assert!(!is_text_path(Path::new("Makefile")));
        assert!(!is_text_path(Path::new(".txt")));
    }
}
