//! The words of a .docx: paragraphs with their style and heading level, the
//! outline, the title, a word count and the number of tracked changes and
//! comments (package C2, docs/word-mode.md §7).

use lore_ooxml::package::Package;
use lore_ooxml::xml::Element;
use std::collections::HashMap;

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
/// Text deleted as a tracked change is left out, inserted text is in.
pub fn paragraphs(bytes: &[u8]) -> Result<Vec<Para>, String> {
    let pkg = Package::from_bytes(bytes).map_err(|e| e.to_string())?;
    let doc = pkg.xml("word/document.xml").map_err(|e| e.to_string())?;
    let styles = if pkg.has("word/styles.xml") { Styles::read(&pkg.xml("word/styles.xml").map_err(|e| e.to_string())?.root) } else { Styles::default() };
    Ok(doc
        .root
        .find_all("w:p")
        .into_iter()
        .map(|p| {
            let ppr = p.child("w:pPr");
            let style = ppr.and_then(|x| x.child("w:pStyle")).and_then(|x| x.attr("w:val")).map(str::to_string);
            let own = ppr.and_then(|x| x.child("w:outlineLvl")).and_then(|x| x.attr("w:val")).and_then(|v| v.parse::<u8>().ok());
            let heading = match own {
                Some(n) => (n < 9).then_some(n + 1),
                None => style.as_deref().and_then(|s| styles.level(s)),
            };
            let mut text = String::new();
            collect(p, &mut text);
            Para { style, heading, text }
        })
        .collect())
}

/// Text of a paragraph in order: `w:t`, a tab or a break as one space; deleted
/// runs and the paragraphs of a nested text box are not part of it.
fn collect(el: &Element, out: &mut String) {
    for c in el.elements() {
        match c.name.as_str() {
            "w:t" => out.push_str(&c.text()),
            "w:tab" | "w:br" => out.push(' '),
            "w:del" | "w:delText" | "w:txbxContent" | "w:pPr" => {}
            _ => collect(c, out),
        }
    }
}

/// What `word/styles.xml` says about heading levels.
#[derive(Default)]
struct Styles {
    /// style id -> (name, outline level 0-based, based-on)
    map: HashMap<String, (String, Option<u8>, Option<String>)>,
}

impl Styles {
    fn read(root: &Element) -> Self {
        let mut map = HashMap::new();
        for s in root.find_all("w:style") {
            let Some(id) = s.attr("w:styleId") else { continue };
            let name = s.child("w:name").and_then(|n| n.attr("w:val")).unwrap_or("").to_string();
            let lvl = s.child("w:pPr").and_then(|x| x.child("w:outlineLvl")).and_then(|x| x.attr("w:val")).and_then(|v| v.parse().ok());
            let base = s.child("w:basedOn").and_then(|b| b.attr("w:val")).map(str::to_string);
            map.insert(id.to_string(), (name, lvl, base));
        }
        Styles { map }
    }

    /// 1-based heading level of a style: by its id or name (`Heading1`,
    /// `Heading 1`, `heading 1`), else its `outlineLvl` (0 is level 1),
    /// following `basedOn`. `Title` is not a level.
    fn level(&self, id: &str) -> Option<u8> {
        if let Some(n) = name_level(id) {
            return Some(n);
        }
        let mut cur = id;
        for _ in 0..16 {
            let Some((name, lvl, base)) = self.map.get(cur) else { return None };
            if let Some(n) = name_level(name) {
                return Some(n);
            }
            if let Some(n) = lvl {
                return (*n < 9).then_some(n + 1);
            }
            cur = base.as_deref()?;
        }
        None
    }
}

/// `Heading1` / `Heading 2` / `heading 3` -> 1 / 2 / 3.
fn name_level(s: &str) -> Option<u8> {
    let l = s.to_ascii_lowercase();
    let rest = l.strip_prefix("heading")?.trim_start();
    let n: u8 = rest.parse().ok()?;
    (1..=9).contains(&n).then_some(n)
}

pub fn outline(paras: &[Para]) -> Vec<Heading> {
    paras
        .iter()
        .enumerate()
        .filter_map(|(index, p)| p.heading.map(|level| Heading { level, text: p.text.clone(), index }))
        .collect()
}

/// The first Title paragraph, else the first top-level heading.
pub fn title(paras: &[Para]) -> Option<String> {
    let t = paras.iter().find(|p| p.style.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("title")));
    let t = t.or_else(|| paras.iter().find(|p| p.heading == Some(1)));
    t.map(|p| p.text.trim().to_string())
}

/// One per CJK character, one per Latin word.
// Same rule as `PCWords.prose` in ui/wordcount.js: a CJK character (kana, Han,
// Hangul syllable) counts one; the rest is split at whitespace and CJK / full
// width punctuation, and every piece holding a letter or digit counts one.
pub fn word_count(paras: &[Para]) -> usize {
    paras.iter().map(|p| count(&p.text)).sum()
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xAC00..=0xD7AF | 0x20000..=0x2FFFF)
}

fn count(s: &str) -> usize {
    let cjk = s.chars().filter(|&c| is_cjk(c)).count();
    let sep = |c: char| c.is_whitespace() || is_cjk(c) || matches!(c as u32, 0x3000..=0x303F | 0xFF00..=0xFFEF);
    cjk + s.split(sep).filter(|t| t.chars().any(char::is_alphanumeric)).count()
}

pub fn marks(bytes: &[u8]) -> Result<Marks, String> {
    let pkg = Package::from_bytes(bytes).map_err(|e| e.to_string())?;
    let doc = pkg.xml("word/document.xml").map_err(|e| e.to_string())?;
    let revisions = doc.root.find_all("w:ins").len() + doc.root.find_all("w:del").len();
    let comments = if pkg.has("word/comments.xml") { pkg.xml("word/comments.xml").map_err(|e| e.to_string())?.root.find_all("w:comment").len() } else { 0 };
    Ok(Marks { revisions, comments })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::compare::fixtures::{all, h, p, package, SECT};

    fn fx(name: &str) -> Vec<u8> {
        all().into_iter().find(|(n, _)| n.starts_with(name)).unwrap().1
    }

    #[test]
    fn paragraphs_include_table_cells() {
        let ps = paragraphs(&fx("03")).unwrap();
        let t: Vec<&str> = ps.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(t, ["Before the table.", "Merged across two", "Right", "Down A", "b", "c", "", "e", "f", "After the table."]);
        let tab = paragraphs(&package(&format!(r#"<w:p><w:r><w:t>a</w:t><w:tab/><w:t>b</w:t><w:br/><w:t>c</w:t></w:r></w:p>{SECT}"#), &[])).unwrap();
        assert_eq!(tab[0].text, "a b c");
    }

    #[test]
    fn heading_levels_from_styles_and_outline_level() {
        let ps = paragraphs(&fx("01")).unwrap();
        let lv: Vec<Option<u8>> = ps.iter().map(|p| p.heading).collect();
        assert_eq!(lv, [None, Some(1), None, Some(2), None, Some(1)]);
        assert_eq!(ps[0].style.as_deref(), Some("Title"));
        // outlineLvl on the paragraph itself, and a style named "Heading 3" under another id
        let body = format!(
            r#"<w:p><w:pPr><w:pStyle w:val="Normal"/><w:outlineLvl w:val="0"/></w:pPr><w:r><w:t>A</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading 3"/></w:pPr><w:r><w:t>B</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Normal"/><w:outlineLvl w:val="9"/></w:pPr><w:r><w:t>C</w:t></w:r></w:p>{SECT}"#
        );
        let ps = paragraphs(&package(&body, &[])).unwrap();
        assert_eq!(ps.iter().map(|p| p.heading).collect::<Vec<_>>(), [Some(1), Some(3), None]);
        assert_eq!(name_level("Title"), None);
        assert_eq!(name_level("heading 2"), Some(2));
    }

    #[test]
    fn outline_and_title() {
        let ps = paragraphs(&fx("01")).unwrap();
        let o = outline(&ps);
        assert_eq!(o.iter().map(|h| (h.level, h.text.as_str(), h.index)).collect::<Vec<_>>(), [(1, "Introduction", 1), (2, "Background", 3), (1, "Methods", 5)]);
        assert_eq!(title(&ps).as_deref(), Some("Synthetic Title"));
        let no_title = paragraphs(&package(&format!("{}{}{SECT}", p("x"), h(1, "First")), &[])).unwrap();
        assert_eq!(title(&no_title).as_deref(), Some("First"));
        assert_eq!(title(&[]), None);
    }

    #[test]
    fn word_count_mixed_cjk_latin() {
        let ps = paragraphs(&fx("10")).unwrap();
        // 20 CJK characters in the first paragraph (punctuation does not count), then Mixed + text + 中英 + 第二段
        assert_eq!(count(&ps[0].text), 20);
        assert_eq!(count(&ps[1].text), 2 + 2 + 3);
        assert_eq!(word_count(&ps), count(&ps[0].text) + 7);
        assert_eq!(count("Hello, world 42 \u{3042}\u{30A2}\u{D55C}"), 6);
    }

    #[test]
    fn tracked_deletions_not_counted() {
        let ps = paragraphs(&fx("11")).unwrap();
        assert_eq!(ps[0].text, "The model was carefully trained.");
        assert_eq!(word_count(&ps), 5);
    }

    #[test]
    fn marks_count_revisions_and_comments() {
        assert_eq!(marks(&fx("11")).unwrap(), Marks { revisions: 2, comments: 0 });
        assert_eq!(marks(&fx("12")).unwrap(), Marks { revisions: 0, comments: 1 });
        assert_eq!(marks(&fx("01")).unwrap(), Marks::default());
        assert!(marks(b"not a zip").is_err());
    }
}
