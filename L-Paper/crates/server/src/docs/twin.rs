//! The one way to find a file's twin (切換 LaTeX｜Word), both directions.
//! S2 and S3 only call these; they never look on their own (docs/word-mode.md §5, 第 1 段).
//!
//! - A Word file's paper: the paper it was made from (`documents.toml` `twin`),
//!   else a paper converted from it earlier (`opened.toml` `source`, through
//!   `opened::earlier_conversion`, which also knows conversions made before
//!   any record existed).
//! - A paper's Word file: the newest made from it (`documents.toml`), else the
//!   .docx it was converted from (`opened.toml` `source` of this paper).
//!
//! `stale`: the file you are on changed after the twin was made.

use super::*;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Twin {
    /// `paper` or `docx`: what the twin is.
    pub kind: &'static str,
    /// Its id (a paper id, or a documents.toml id); none when it is not listed yet.
    pub id: Option<String>,
    pub path: PathBuf,
    pub stale: bool,
}

/// Slack for "changed after": file systems round times, and making a twin writes files.
const SLACK_MS: u64 = 3000;

fn mtime_ms(p: &Path) -> u64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Newest modification of what a paper is written in (.tex, .bib, figures) under its folder;
/// L-Paper's own files (review, notes, the draft session) and exports do not count.
fn newest_in(dir: &Path, depth: u32) -> u64 {
    let mut best = 0;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "export" {
                continue;
            }
            if p.is_dir() {
                if depth > 0 && !matches!(name.as_str(), "draft" | "notes" | "book") {
                    best = best.max(newest_in(&p, depth - 1));
                }
            } else if p.extension().is_some_and(|x| matches!(x.to_string_lossy().to_ascii_lowercase().as_str(), "tex" | "bib" | "png" | "jpg" | "jpeg" | "pdf" | "eps" | "svg")) && !name.starts_with("main.") || name == "main.tex" {
                best = best.max(mtime_ms(&p));
            }
        }
    }
    best
}

/// The paper twin of the Word file at `docx`: the paper it was made from, or a paper converted
/// from it, whichever is the newer link (a LaTeX version made again after an edit wins over the
/// paper the file once came from).
pub fn twin_of_docx(docx: &Path, paper_dir: impl Fn(&str) -> Option<PathBuf>) -> Option<Twin> {
    let d = docs();
    let made = d.by_path(docx).and_then(|e| {
        let pid = e.twin.as_deref()?;
        let dir = paper_dir(pid)?;
        let stale = mtime_ms(docx) > e.twin_made.unwrap_or(0) + SLACK_MS;
        Some((e.twin_made.unwrap_or(0), Twin { kind: "paper", id: Some(pid.to_string()), path: dir, stale }))
    });
    let reg = opened::registry();
    let converted = opened::earlier_conversion(&reg, docx).map(|(dir, changed)| {
        let entry = reg.by_path(&dir);
        (entry.map(|e| e.opened).unwrap_or(0), Twin { kind: "paper", id: entry.map(|e| e.id.clone()), path: dir, stale: changed })
    });
    match (made, converted) {
        (Some((tm, m)), Some((tc, c))) => Some(if tc > tm { c } else { m }),
        (m, c) => m.or(c).map(|(_, t)| t),
    }
}

/// The Word twin of the paper `paper` (its id) in `dir`.
pub fn twin_of_paper(paper: &str, dir: &Path) -> Option<Twin> {
    let d = docs();
    if let Some(e) = d.twin_of_paper(paper).filter(|e| e.path.is_file()) {
        let stale = newest_in(dir, 3) > e.twin_made.unwrap_or(0) + SLACK_MS;
        return Some(Twin { kind: "docx", id: Some(e.id.clone()), path: e.path.clone(), stale });
    }
    let reg = opened::registry();
    let src = reg.get(paper).filter(|e| opened::Registry::same_path(&e.path, dir)).and_then(|e| e.source.clone()).filter(|s| s.is_file() && s.extension().is_some_and(|x| x.eq_ignore_ascii_case("docx")))?;
    let id = d.by_path(&src).map(|e| e.id.clone());
    Some(Twin { kind: "docx", id, path: src, stale: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test touching the process-wide list files: the two directions together.
    #[test]
    fn both_directions() {
        let root = std::env::temp_dir().join(format!("pc-twin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).unwrap();
        // SAFETY: only this test in this module reads these variables.
        unsafe { std::env::set_var("PAPERCOMPOSER_OPENED", root.join("home/opened.toml")) };

        // a paper and the Word file made from it (S3's direction)
        let paper_dir = root.join("daidai study");
        std::fs::create_dir_all(&paper_dir).unwrap();
        std::fs::write(paper_dir.join("main.tex"), "\\documentclass{article}").unwrap();
        let made = root.join("daidai study.docx");
        std::fs::write(&made, b"docx").unwrap();
        let id = register(&made).unwrap();
        update_docs(|d| d.set_twin(&id, Some("daidai study".into()), now_ms())).unwrap();
        let lookup = |pid: &str| (pid == "daidai study").then(|| paper_dir.clone());

        let back = twin_of_docx(&made, lookup).expect("the Word file made from a paper finds that paper");
        assert_eq!((back.kind, back.id.as_deref(), back.stale), ("paper", Some("daidai study"), false));
        let fwd = twin_of_paper("daidai study", &paper_dir).expect("the paper finds its Word file");
        assert_eq!((fwd.kind, fwd.id.as_deref()), ("docx", Some(id.as_str())));

        // a paper converted earlier from a .docx (opened.toml source)
        let src = root.join("ellrin plan.docx");
        std::fs::write(&src, b"docx").unwrap();
        let conv = root.join("ellrin plan (LaTeX)");
        std::fs::create_dir_all(&conv).unwrap();
        std::fs::write(conv.join("main.tex"), "\\documentclass{article}").unwrap();
        let pid = opened::update(|r| r.add(&conv, "word", Some(&src), &[])).unwrap();
        let t = twin_of_paper(&pid, &conv).expect("a converted paper finds its .docx");
        assert_eq!(t.kind, "docx");
        assert!(opened::Registry::same_path(&t.path, &src));
        assert_eq!(t.id, None, "not listed as a Word file until it is opened");
        let back = twin_of_docx(&src, |_| None).expect("the .docx finds the paper converted from it");
        assert_eq!(back.id.as_deref(), Some(pid.as_str()));

        // review 2026-12-01: a Word file made from a paper, then a LaTeX version made from it again,
        // switches to the newer LaTeX version; the paper still finds the Word file made from it
        std::thread::sleep(std::time::Duration::from_millis(5));
        let again = root.join("daidai study (LaTeX)");
        std::fs::create_dir_all(&again).unwrap();
        std::fs::write(again.join("main.tex"), "\\documentclass{article}").unwrap();
        let pid2 = opened::update(|r| r.add(&again, "word", Some(&made), &[])).unwrap();
        let back = twin_of_docx(&made, lookup).expect("a twin");
        assert_eq!(back.id.as_deref(), Some(pid2.as_str()), "the newer link wins");
        let fwd = twin_of_paper("daidai study", &paper_dir).expect("the paper still finds its Word file");
        assert_eq!(fwd.id.as_deref(), Some(id.as_str()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
