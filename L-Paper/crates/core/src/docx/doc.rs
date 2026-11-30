//! An old .doc becomes a new .docx beside it through macOS `textutil`; the
//! .doc is never touched (package C6, docs/word-mode.md §7).

use lore_ooxml::package::Package;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

pub trait Runner {
    fn textutil(&self, from: &Path, to: &Path) -> Result<(), String>;
}

/// The real one: `textutil -convert docx <from> -output <to>`.
pub struct Textutil;

/// The arguments of one `textutil` call (kept apart so a test can check them without running it).
fn textutil_args(from: &Path, to: &Path) -> Vec<OsString> {
    vec!["-convert".into(), "docx".into(), from.as_os_str().to_owned(), "-output".into(), to.as_os_str().to_owned()]
}

impl Runner for Textutil {
    fn textutil(&self, from: &Path, to: &Path) -> Result<(), String> {
        let out = Command::new("textutil")
            .args(textutil_args(from, to))
            .output()
            .map_err(|e| format!("無法執行 textutil：{e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!("textutil 轉換失敗：{}", String::from_utf8_lossy(&out.stderr).trim()))
        }
    }
}

/// `<stem>.docx` beside it, else `<stem> (轉).docx`, then a number: never an existing file.
pub fn dest_for(doc: &Path) -> PathBuf {
    let dir = doc.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = doc.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "document".into());
    let plain = dir.join(format!("{stem}.docx"));
    if !plain.exists() {
        return plain;
    }
    let mut n = 1u32;
    loop {
        let name = if n == 1 { format!("{stem} (轉).docx") } else { format!("{stem} (轉 {n}).docx") };
        let p = dir.join(name);
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// A zip that holds `word/document.xml`.
fn looks_like_docx(path: &Path) -> bool {
    std::fs::read(path)
        .ok()
        .and_then(|b| Package::from_bytes(&b).ok())
        .map(|p| p.has("word/document.xml"))
        .unwrap_or(false)
}

/// Convert, check the result is a .docx, return its path.
pub fn convert(doc: &Path, runner: &dyn Runner) -> Result<PathBuf, String> {
    let is_doc = doc.extension().map(|e| e.eq_ignore_ascii_case("doc")).unwrap_or(false);
    if !is_doc || !doc.is_file() {
        return Err("這不是 .doc 檔，無法轉換".into());
    }
    let dest = dest_for(doc);
    if let Err(e) = runner.textutil(doc, &dest) {
        let _ = std::fs::remove_file(&dest);
        return Err(e);
    }
    if !dest.is_file() || !looks_like_docx(&dest) {
        let _ = std::fs::remove_file(&dest);
        return Err("轉換後的檔案不是有效的 .docx，已移除".into());
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::compare::fixtures;
    use sha2::{Digest, Sha256};

    struct Fake(Option<Vec<u8>>);
    impl Runner for Fake {
        fn textutil(&self, _from: &Path, to: &Path) -> Result<(), String> {
            if let Some(b) = &self.0 {
                std::fs::write(to, b).map_err(|e| e.to_string())?;
            }
            Ok(())
        }
    }

    fn hash(p: &Path) -> Vec<u8> {
        Sha256::digest(std::fs::read(p).unwrap()).to_vec()
    }

    #[test]
    fn dest_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let doc = d.path().join("ellrin.doc");
        std::fs::write(&doc, b"x").unwrap();
        assert_eq!(dest_for(&doc), d.path().join("ellrin.docx"));
        std::fs::write(d.path().join("ellrin.docx"), b"y").unwrap();
        assert_eq!(dest_for(&doc), d.path().join("ellrin (轉).docx"));
        std::fs::write(d.path().join("ellrin (轉).docx"), b"y").unwrap();
        assert_eq!(dest_for(&doc), d.path().join("ellrin (轉 2).docx"));
        std::fs::write(d.path().join("ellrin (轉 2).docx"), b"y").unwrap();
        assert_eq!(dest_for(&doc), d.path().join("ellrin (轉 3).docx"));
    }

    #[test]
    fn convert_keeps_source() {
        let d = tempfile::tempdir().unwrap();
        let doc = d.path().join("daidai.DOC");
        std::fs::write(&doc, b"old binary").unwrap();
        let before = hash(&doc);
        let out = convert(&doc, &Fake(Some(fixtures::all()[0].1.clone()))).unwrap();
        assert_eq!(out, d.path().join("daidai.docx"));
        assert!(out.is_file());
        assert_eq!(hash(&doc), before);
        // not a .doc: refused
        let txt = d.path().join("a.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert!(convert(&txt, &Fake(None)).is_err());
    }

    #[test]
    fn convert_fails_when_output_not_docx() {
        let d = tempfile::tempdir().unwrap();
        let doc = d.path().join("a.doc");
        std::fs::write(&doc, b"old").unwrap();
        assert!(convert(&doc, &Fake(Some(b"not a zip".to_vec()))).is_err());
        assert!(!d.path().join("a.docx").exists());
        assert!(convert(&doc, &Fake(None)).is_err());
        assert!(!d.path().join("a.docx").exists());
        assert_eq!(std::fs::read(&doc).unwrap(), b"old");
    }

    #[test]
    fn real_runner_builds_args() {
        let a = textutil_args(Path::new("/t/a.doc"), Path::new("/t/a.docx"));
        let a: Vec<_> = a.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(a, ["-convert", "docx", "/t/a.doc", "-output", "/t/a.docx"]);
    }

    #[test]
    fn real_textutil_round_trip() {
        if !Path::new("/usr/bin/textutil").exists() {
            eprintln!("skipped: textutil is missing");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let html = d.path().join("t.html");
        std::fs::write(&html, "<html><body><p>Hello ellrin</p></body></html>").unwrap();
        let doc = d.path().join("t.doc");
        let st = Command::new("textutil").args(["-convert", "doc"]).arg(&html).arg("-output").arg(&doc).status().unwrap();
        assert!(st.success());
        let before = hash(&doc);
        let out = convert(&doc, &Textutil).unwrap();
        assert_eq!(out, d.path().join("t.docx"));
        assert_eq!(hash(&doc), before);
    }
}
