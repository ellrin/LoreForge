//! The words of a .docx: paragraphs with their style and heading level, the
//! outline, the title, a word count and the number of tracked changes and
//! comments (package C2, docs/word-mode.md §7).

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Para {
    pub style: Option<String>,
    /// 1 for a top-level heading; `None` for body text.
    pub heading: Option<u8>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    /// Index into the paragraphs.
    pub index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct Marks {
    /// `w:ins` plus `w:del`.
    pub revisions: usize,
    pub comments: usize,
}

/// Every paragraph of `word/document.xml`, those in tables included.
pub fn paragraphs(bytes: &[u8]) -> Result<Vec<Para>, String> {
    let _ = bytes;
    Err("尚未實作 (C2)".into())
}

pub fn outline(paras: &[Para]) -> Vec<Heading> {
    let _ = paras;
    unimplemented!("C2")
}

/// The first Title paragraph, else the first top-level heading.
pub fn title(paras: &[Para]) -> Option<String> {
    let _ = paras;
    unimplemented!("C2")
}

/// One per CJK character, one per Latin word.
pub fn word_count(paras: &[Para]) -> usize {
    let _ = paras;
    unimplemented!("C2")
}

pub fn marks(bytes: &[u8]) -> Result<Marks, String> {
    let _ = bytes;
    Err("尚未實作 (C2)".into())
}
