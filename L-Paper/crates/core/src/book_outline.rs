//! Full-book outline (`book/outline.json`) for Mode B (`publish`) books.
//!
//! A publish book separates whole-book architecture (thesis/key value, audience,
//! cross-chapter claims, chapter arc) from per-chapter paper-grade drafting
//! (`draft/chapters/<cid>/`). Every chapter lives in `chapters/<id>.tex` with a
//! `\chapter{<title>}\label{chap:<id>}` heading and is included from `main.tex`.

use crate::meta::{self, PaperMeta, BOOK_MODE_PUBLISH, KIND_BOOK};
use crate::paper;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const OUTLINE_DIR: &str = "book";
pub const OUTLINE_FILE: &str = "outline.json";
pub const CHAPTERS_DIR: &str = "chapters";

pub const STATUS_OUTLINE: &str = "outline";
pub const STATUS_DRAFTING: &str = "drafting";
pub const STATUS_PLACED: &str = "placed";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct BookOutline {
    pub title: String,
    #[serde(default)]
    pub premise: String,
    #[serde(default)]
    pub key_value: String,
    #[serde(default)]
    pub audience: String,
    #[serde(default)]
    pub cross_claims: Vec<String>,
    #[serde(default)]
    pub chapters: Vec<BookChapterSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct BookChapterSpec {
    /// Safe slug, e.g. `"ch01"`.
    pub id: String,
    pub title: String,
    /// Relative path inside the book folder, e.g. `"chapters/ch01.tex"`.
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub key_claims: Vec<String>,
    #[serde(default)]
    pub prerequisites: Vec<String>,
    #[serde(default)]
    pub planned_figures: Vec<String>,
    /// `"outline"` | `"drafting"` | `"placed"`.
    #[serde(default)]
    pub status: String,
}

/// Path to `<paper_dir>/book/outline.json`.
pub fn outline_path(dir: &Path) -> PathBuf {
    dir.join(OUTLINE_DIR).join(OUTLINE_FILE)
}

/// Safe chapter identifier: ASCII alphanumeric, `-`, `_`, non-empty, <= 64 chars.
pub fn valid_chapter_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.starts_with(['-', '.'])
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Turn a user-provided id into a safe slug, falling back to `ch01`, `ch02`, …
pub fn sanitize_chapter_id(raw: &str, index: usize) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let cleaned = cleaned.trim_matches(['-', '_']).chars().take(48).collect::<String>();
    if valid_chapter_id(&cleaned) {
        cleaned
    } else {
        format!("ch{:02}", index + 1)
    }
}

/// Three clean starter chapters when the user creates a publish book without specifying chapters.
pub fn starter_chapters() -> Vec<BookChapterSpec> {
    vec![
        BookChapterSpec {
            id: "ch01".into(),
            title: "Introduction and Motivation".into(),
            file: "chapters/ch01.tex".into(),
            goal: "Establish the central problem, core thesis, and structure of the book.".into(),
            status: STATUS_OUTLINE.into(),
            ..Default::default()
        },
        BookChapterSpec {
            id: "ch02".into(),
            title: "Foundations and Core Framework".into(),
            file: "chapters/ch02.tex".into(),
            goal: "Define shared notation, foundational principles, and key theoretical building blocks.".into(),
            status: STATUS_OUTLINE.into(),
            ..Default::default()
        },
        BookChapterSpec {
            id: "ch03".into(),
            title: "Methods, Case Studies, and Synthesis".into(),
            file: "chapters/ch03.tex".into(),
            goal: "Develop the main methods, analyze representative evidence, and synthesize takeaways.".into(),
            status: STATUS_OUTLINE.into(),
            ..Default::default()
        },
    ]
}

/// Normalize ids, chapter file paths, and statuses in-place.
pub fn normalize(outline: &mut BookOutline) {
    outline.title = outline.title.split_whitespace().collect::<Vec<_>>().join(" ");
    outline.premise = outline.premise.trim().to_string();
    outline.key_value = outline.key_value.trim().to_string();
    outline.audience = outline.audience.trim().to_string();
    outline.cross_claims = outline
        .cross_claims
        .iter()
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect();

    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (idx, ch) in outline.chapters.iter_mut().enumerate() {
        let base = sanitize_chapter_id(&ch.id, idx);
        let mut id = base.clone();
        let mut n = 2usize;
        while !seen.insert(id.clone()) {
            id = format!("{base}-{n}");
            n += 1;
        }
        ch.id = id;
        ch.title = ch.title.trim().to_string();
        if ch.title.is_empty() {
            ch.title = format!("Chapter {}", idx + 1);
        }
        // Keep chapter files strictly under `chapters/<id>.tex`.
        let expected = format!("{CHAPTERS_DIR}/{}.tex", ch.id);
        let safe_existing = ch
            .file
            .strip_prefix(&format!("{CHAPTERS_DIR}/"))
            .and_then(|rest| rest.strip_suffix(".tex"))
            .is_some_and(valid_chapter_id);
        if !safe_existing {
            ch.file = expected;
        }
        ch.goal = ch.goal.trim().to_string();
        ch.key_claims = ch.key_claims.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        ch.prerequisites = ch.prerequisites.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        ch.planned_figures = ch.planned_figures.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        if !matches!(ch.status.as_str(), STATUS_OUTLINE | STATUS_DRAFTING | STATUS_PLACED) {
            ch.status = STATUS_OUTLINE.into();
        }
    }
}

/// Load `<dir>/book/outline.json` if it exists.
pub fn load(dir: &Path) -> Result<Option<BookOutline>, String> {
    let path = outline_path(dir);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("book/outline.json: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Atomically persist `<dir>/book/outline.json`.
pub fn save(dir: &Path, outline: &BookOutline) -> Result<(), String> {
    let path = outline_path(dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(outline).map_err(|e| e.to_string())?;
    paper::write_atomic(&path, &(json + "\n")).map_err(|e| e.to_string())
}

/// Render an empty stub chapter file compatible with XeLaTeX and `lore-notation`.
pub fn render_chapter_stub(ch: &BookChapterSpec) -> String {
    format!("\\chapter{{{}}}\\label{{chap:{}}}\n", meta::tex_text(&ch.title), ch.id)
}

/// Render `main.tex` for a publish book.
pub fn render_main_tex(outline: &BookOutline) -> String {
    let inputs: String = outline
        .chapters
        .iter()
        .map(|c| format!("\\input{{{}}}\n", c.file))
        .collect();
    format!(
        "% !TEX program = xelatex\n\
\\documentclass[11pt,twoside]{{book}}\n\
\\usepackage{{amsmath,amssymb}}\n\
\\usepackage{{graphicx}}\n\
\\usepackage{{booktabs}}\n\
\\usepackage[numbers,square,sort&compress]{{natbib}}\n\
\\usepackage[colorlinks]{{hyperref}}\n\
\\input{{notation}}\n\
\n\
\\title{{{title}}}\n\
\\author{{}}\n\
\\date{{}}\n\
\n\
\\begin{{document}}\n\
\\frontmatter\n\
\\maketitle\n\
\\tableofcontents\n\
\n\
\\mainmatter\n\
{inputs}\
\n\
\\backmatter\n\
\\bibliographystyle{{plainnat}}\n\
\\bibliography{{refs}}\n\
\\end{{document}}\n",
        title = meta::tex_text(&outline.title),
    )
}

/// Ensure every chapter in `outline` has its `chapters/<id>.tex` stub (never overwriting
/// existing chapter text) and synchronize `\input{chapters/...}` lines in `main.tex`.
pub fn sync_chapter_files(dir: &Path, outline: &BookOutline) -> Result<(), String> {
    let ch_dir = dir.join(CHAPTERS_DIR);
    std::fs::create_dir_all(&ch_dir).map_err(|e| e.to_string())?;
    for ch in &outline.chapters {
        let p = dir.join(&ch.file);
        if !p.exists() {
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            paper::write_atomic(&p, &render_chapter_stub(ch)).map_err(|e| e.to_string())?;
        }
    }
    let main_path = crate::open::main_file(dir);
    let main = std::fs::read_to_string(&main_path).map_err(|e| e.to_string())?;
    let synced = sync_main_inputs(&main, outline);
    if synced != main {
        paper::write_atomic(&main_path, &synced).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Replace/append `\input{chapters/...}` entries in `main.tex` to match `outline.chapters`
/// order while preserving all surrounding frontmatter, backmatter, and preamble verbatim.
pub fn sync_main_inputs(main: &str, outline: &BookOutline) -> String {
    let desired: Vec<String> = outline
        .chapters
        .iter()
        .map(|c| format!("\\input{{{}}}", c.file))
        .collect();

    let is_chapter_input = |line: &str| {
        let t = line.trim();
        t.starts_with("\\input{chapters/") || t.starts_with("\\include{chapters/")
    };

    let mut out: Vec<String> = Vec::new();
    let mut inserted = false;
    let lines: Vec<&str> = main.lines().collect();
    for line in &lines {
        if is_chapter_input(line) {
            if !inserted {
                out.extend(desired.iter().cloned());
                inserted = true;
            }
            continue;
        }
        out.push((*line).to_string());
    }

    if !inserted && !desired.is_empty() {
        // Insert before \backmatter, \bibliographystyle, \bibliography, or \end{document}.
        let pos = out
            .iter()
            .position(|l| {
                let t = l.trim();
                t.starts_with("\\backmatter")
                    || t.starts_with("\\bibliographystyle")
                    || t.starts_with("\\bibliography")
                    || t.starts_with("\\end{document}")
            })
            .unwrap_or(out.len());
        let mut rebuilt = Vec::with_capacity(out.len() + desired.len());
        rebuilt.extend_from_slice(&out[..pos]);
        rebuilt.extend(desired);
        rebuilt.extend_from_slice(&out[pos..]);
        out = rebuilt;
    }

    let mut text = out.join("\n");
    if main.ends_with('\n') || !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// Create a brand-new Mode B (`publish`) book folder under `parent`.
/// Writes `paper.toml`, `notation.json`, `notation.tex`, `refs.bib`, `main.tex`,
/// `book/outline.json`, and `chapters/<id>.tex` stubs. Returns `(dir, normalized_outline)`.
pub fn create_publish_book(parent: &Path, mut outline: BookOutline) -> Result<(PathBuf, BookOutline), String> {
    outline.title = outline.title.split_whitespace().collect::<Vec<_>>().join(" ");
    if outline.title.is_empty() {
        return Err("請填寫書名".into());
    }
    if !parent.is_dir() {
        return Err(format!("找不到資料夾 {}", parent.display()));
    }
    if outline.chapters.is_empty() {
        outline.chapters = starter_chapters();
    }
    normalize(&mut outline);

    let base = crate::book::folder_name(&outline.title);
    let name = (1..)
        .map(|k| if k == 1 { base.clone() } else { format!("{base} {k}") })
        .find(|n| !parent.join(n).exists())
        .expect("a free name");
    let dir = parent.join(&name);

    let res = (|| -> Result<(), String> {
        std::fs::create_dir_all(dir.join(CHAPTERS_DIR)).map_err(|e| e.to_string())?;
        let pm = PaperMeta {
            key_value: outline.key_value.clone(),
            kind: KIND_BOOK.into(),
            book_mode: Some(BOOK_MODE_PUBLISH.into()),
            ..Default::default()
        };
        meta::write_meta(&dir, &pm)?;

        let notation = lore_notation::Notation::default();
        notation.save(&dir.join("notation.json")).map_err(|e| e.to_string())?;
        lore_notation::write_notation_tex(&dir, &notation, &Default::default()).map_err(|e| e.to_string())?;
        paper::write_atomic(&dir.join("refs.bib"), "% References\n").map_err(|e| e.to_string())?;
        paper::write_atomic(&dir.join("main.tex"), &render_main_tex(&outline)).map_err(|e| e.to_string())?;

        for ch in &outline.chapters {
            let p = dir.join(&ch.file);
            paper::write_atomic(&p, &render_chapter_stub(ch)).map_err(|e| e.to_string())?;
        }
        save(&dir, &outline)?;
        Ok(())
    })();

    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok((dir, outline))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pc-book-outline-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn create_and_update_publish_book_preserves_chapters_and_passes_notation() {
        let root = tmp("create");
        let input = BookOutline {
            title: "Structured Signal Models & Systems".into(),
            premise: "A unified treatment of signal models from foundations to deployment.".into(),
            key_value: "Bridge signal theory and practical evaluation".into(),
            audience: "Graduate researchers and engineers".into(),
            cross_claims: vec!["Calibration matters across all stages".into()],
            chapters: vec![],
        };
        let (dir, mut outline) = create_publish_book(&root, input).unwrap();
        assert_eq!(outline.chapters.len(), 3);
        assert_eq!(outline.chapters[0].id, "ch01");
        assert_eq!(outline.chapters[0].file, "chapters/ch01.tex");

        let pm = meta::read_meta(&dir);
        assert!(pm.is_book());
        assert!(pm.is_publish_book());
        assert!(!pm.is_study_book());
        assert_eq!(pm.key_value, "Bridge signal theory and practical evaluation");
        assert!(dir.join("notation.json").is_file());
        assert!(dir.join("notation.tex").is_file());
        assert!(dir.join("book/outline.json").is_file());

        // Write custom prose into ch01 and ensure sync does NOT overwrite it when adding ch04.
        let ch01_body = "\\chapter{Introduction and Motivation}\\label{chap:ch01}\n\nAs previewed in Chapter~\\ref{chap:ch02}, calibration is central.\n";
        std::fs::write(dir.join("chapters/ch01.tex"), ch01_body).unwrap();

        outline.chapters.push(BookChapterSpec {
            id: "ch04".into(),
            title: "Future Directions".into(),
            file: "chapters/ch04.tex".into(),
            goal: "Outline open problems.".into(),
            status: STATUS_OUTLINE.into(),
            ..Default::default()
        });
        normalize(&mut outline);
        save(&dir, &outline).unwrap();
        sync_chapter_files(&dir, &outline).unwrap();

        assert_eq!(std::fs::read_to_string(dir.join("chapters/ch01.tex")).unwrap(), ch01_body);
        assert!(dir.join("chapters/ch04.tex").is_file());
        let main = std::fs::read_to_string(dir.join("main.tex")).unwrap();
        assert!(main.contains("\\input{chapters/ch04.tex}"), "{main}");

        // open::sections and open::source_files see all 4 chapters cleanly.
        let secs = crate::open::sections(&dir);
        assert_eq!(secs.len(), 4);
        assert_eq!(secs[0].file, "chapters/ch01.tex");
        assert_eq!(secs[3].title, "Future Directions");

        // lore-notation checks pass with zero ref/label errors.
        let files: Vec<(String, String)> = crate::open::source_files(&dir)
            .into_iter()
            .map(|p| {
                let rel = p.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/");
                (rel, std::fs::read_to_string(&p).unwrap())
            })
            .collect();
        let issues = lore_notation::check_document(
            lore_notation::Document::from_files(&files),
            &lore_notation::Notation::default(),
            &lore_notation::CheckOptions::default(),
        )
        .issues;
        assert!(
            !issues.iter().any(|i| i.code.starts_with("ref_") || i.code.starts_with("label_") || i.code.starts_with("hardcoded_")),
            "unexpected notation issues: {:?}",
            issues.iter().map(|i| (&i.code, &i.message)).collect::<Vec<_>>()
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
