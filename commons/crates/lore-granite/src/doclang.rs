//! Pure-Rust parser for IBM Granite Docling V2 **DocLang** XML output.
//!
//! DocLang records each element's type, normalized bounding box on a `512 × 512` grid
//! (`<loc_x0><loc_y0><loc_x1><loc_y1>`), reading order, LaTeX formulas, picture captions, and
//! OTSL tables (`<ched/>`, `<fcel/>`, `<ecel/>`, `<lcel/>`, `<ucel/>`, `<xcel/>`, `<nl/>`).
//!
//! Keeping this parser in pure Rust lets `L-Shelf`, `L-Reader`, and `L-Slide` inspect Docling V2
//! output with zero Python post-processing overhead and full offline unit-test coverage.

use serde::{Deserialize, Serialize};

/// Normalized bounding box `[x0, y0, x1, y1]` in `0.0..=1.0` page coordinates (top-left origin).
pub type BBox = [f64; 4];

/// One parsed element on a page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageElement {
    /// Element kind: `title`, `section_header`, `text`, `list_item`, `formula`, `picture`, `table`,
    /// `caption`, `code`, `footnote`, `page_header`, `page_footer`.
    pub kind: String,
    /// Bounding box in normalized `[0, 1]` page coordinates, when location tokens were present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbox: Option<BBox>,
    /// Extracted text or LaTeX content (captions stripped from figures/tables and kept in `caption`).
    pub content: String,
    /// Associated caption text (for `picture`, `table`, `formula`, `code`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// Parsed table rows (for `table` / `otsl` elements).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table_rows: Vec<Vec<String>>,
}

/// Structured representation of one page converted by Granite Docling V2.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PageDoc {
    pub page: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paragraphs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formulas: Vec<PageElement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub figures: Vec<PageElement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<PageElement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<PageElement>,
    /// Plain reading-order text suitable for indexing, metadata extraction, and downstream prompts.
    #[serde(default)]
    pub plain_text: String,
    /// Raw DocLang string emitted by the model.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub raw_doclang: String,
}

/// All top-level block tags DocLang 0.9 / DocTags can emit.
const BLOCK_TAGS: &[(&str, &str)] = &[
    ("title", "title"),
    ("doctitle", "title"),
    ("heading", "section_header"),
    ("section_header_level_1", "section_header"),
    ("section_header_level_2", "section_header"),
    ("section_header_level_3", "section_header"),
    ("section_header", "section_header"),
    ("text", "text"),
    ("paragraph", "text"),
    ("list_item", "list_item"),
    ("formula", "formula"),
    ("picture", "picture"),
    ("figure", "picture"),
    ("otsl", "table"),
    ("table", "table"),
    ("caption", "caption"),
    ("code", "code"),
    ("footnote", "footnote"),
    ("page_header", "page_header"),
    ("page_footer", "page_footer"),
];

/// Extract the first 4 location tokens (0..=512 grid) from a slice and return `(bbox, remainder)`.
/// Supports both DocLang 0.9 (`<location value="99"/>`) and legacy DocTags (`<loc_99>`).
pub fn extract_loc_bbox(s: &str) -> (Option<BBox>, String) {
    let mut coords: Vec<f64> = Vec::with_capacity(4);
    let mut rest = String::with_capacity(s.len());
    let mut cursor = 0;
    let bytes = s.as_bytes();
    while cursor < bytes.len() {
        if bytes[cursor] == b'<' {
            // DocLang 0.9: `<location value="99"/>`
            if s[cursor..].starts_with("<location ") {
                if let Some(end_rel) = s[cursor..].find('>') {
                    let tag_str = &s[cursor..cursor + end_rel + 1];
                    if let Some(vpos) = tag_str.find("value=\"") {
                        let after = &tag_str[vpos + 7..];
                        if let Some(qend) = after.find('"')
                            && let Ok(v) = after[..qend].parse::<f64>()
                        {
                            if coords.len() < 4 {
                                coords.push((v / 512.0).clamp(0.0, 1.0));
                            }
                            cursor += end_rel + 1;
                            continue;
                        }
                    }
                }
            }
            // Legacy DocTags: `<loc_99>`
            if s[cursor..].starts_with("<loc_") {
                if let Some(end_rel) = s[cursor + 5..].find('>') {
                    let num_str = &s[cursor + 5..cursor + 5 + end_rel];
                    if let Ok(v) = num_str.parse::<f64>() {
                        if coords.len() < 4 {
                            coords.push((v / 512.0).clamp(0.0, 1.0));
                        }
                        cursor += 5 + end_rel + 1;
                        continue;
                    }
                }
            }
        }
        let ch = s[cursor..].chars().next().unwrap();
        rest.push(ch);
        cursor += ch.len_utf8();
    }
    let bbox = if coords.len() == 4 {
        let x0 = coords[0].min(coords[2]);
        let y0 = coords[1].min(coords[3]);
        let x1 = coords[0].max(coords[2]);
        let y1 = coords[1].max(coords[3]);
        Some([x0, y0, x1, y1])
    } else {
        None
    };
    (bbox, rest)
}

/// Strip inline DocLang/XML tags while keeping clean readable text.
pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = out
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Extract an inner `<caption>...</caption>` block if present, returning `(caption, outer_without_caption)`.
fn extract_caption(inner: &str) -> (Option<String>, String) {
    if let Some(start) = inner.find("<caption") {
        if let Some(open_end) = inner[start..].find('>') {
            let content_start = start + open_end + 1;
            if let Some(close_rel) = inner[content_start..].find("</caption>") {
                let cap_raw = &inner[content_start..content_start + close_rel];
                let (_, cap_noloc) = extract_loc_bbox(cap_raw);
                let cap = strip_tags(&cap_noloc);
                let mut without = String::with_capacity(inner.len());
                without.push_str(&inner[..start]);
                without.push_str(&inner[content_start + close_rel + "</caption>".len()..]);
                let caption = if cap.is_empty() { None } else { Some(cap) };
                return (caption, without);
            }
        }
    }
    (None, inner.to_string())
}

/// Parse OTSL cell markup (`<ched/>`, `<fcel/>`, `<ecel/>`, `<lcel/>`, `<ucel/>`, `<xcel/>`, `<nl/>`)
/// into a 2D table of cell strings.
pub fn parse_otsl(s: &str) -> Vec<Vec<String>> {
    let (_, clean) = extract_loc_bbox(s);
    // Normalize both `<ched/>` and `<ched>` forms.
    let norm = clean
        .replace("<ched/>", "\x1fC")
        .replace("<ched>", "\x1fC")
        .replace("<rhed/>", "\x1fC")
        .replace("<rhed>", "\x1fC")
        .replace("<srow/>", "\x1fC")
        .replace("<srow>", "\x1fC")
        .replace("<fcel/>", "\x1fC")
        .replace("<fcel>", "\x1fC")
        .replace("<ecel/>", "\x1fE")
        .replace("<ecel>", "\x1fE")
        .replace("<lcel/>", "\x1fL")
        .replace("<lcel>", "\x1fL")
        .replace("<ucel/>", "\x1fU")
        .replace("<ucel>", "\x1fU")
        .replace("<xcel/>", "\x1fX")
        .replace("<xcel>", "\x1fX")
        .replace("<nl/>", "\x1e")
        .replace("<nl>", "\x1e");

    let mut rows: Vec<Vec<String>> = Vec::new();
    for raw_row in norm.split('\x1e') {
        let mut row: Vec<String> = Vec::new();
        for tok in raw_row.split('\x1f').skip(1) {
            let mut chars = tok.chars();
            let marker = chars.next().unwrap_or('C');
            let body = strip_tags(chars.as_str());
            match marker {
                'E' | 'L' | 'U' | 'X' => row.push(body),
                _ => row.push(body),
            }
        }
        if !row.is_empty() && row.iter().any(|c| !c.is_empty()) {
            rows.push(row);
        }
    }
    rows
}

/// Parse one page's DocLang markup into a structured [`PageDoc`].
pub fn parse_doclang(page: u32, raw: &str) -> PageDoc {
    let mut doc = PageDoc {
        page,
        raw_doclang: raw.to_string(),
        ..Default::default()
    };

    // Strip outer `<doctag>` / `<doclang>` wrappers if present.
    let mut body = raw.trim();
    for wrap in ["<doclang>", "<doctag>"] {
        if let Some(rest) = body.strip_prefix(wrap) {
            body = rest;
        }
    }
    for wrap in ["</doclang>", "</doctag>"] {
        if let Some(rest) = body.strip_suffix(wrap) {
            body = rest;
        }
    }

    let mut pos = 0;
    while pos < body.len() {
        let Some(rel_lt) = body[pos..].find('<') else { break };
        pos += rel_lt;
        let rem = &body[pos..];
        let mut matched: Option<(&str, &str, usize, usize)> = None;
        for &(tag, kind) in BLOCK_TAGS {
            let open_prefix = format!("<{tag}");
            if let Some(after_name) = rem.strip_prefix(&open_prefix) {
                let first = after_name.chars().next();
                if matches!(first, Some('>') | Some(' ')) {
                    if let Some(open_end) = rem.find('>') {
                        let close_tag = format!("</{tag}>");
                        if let Some(close_rel) = rem[open_end + 1..].find(&close_tag) {
                            matched = Some((
                                tag,
                                kind,
                                pos + open_end + 1,
                                pos + open_end + 1 + close_rel,
                            ));
                            break;
                        }
                    }
                }
            }
        }
        if let Some((tag, kind, inner_start, inner_end)) = matched {
            let inner = &body[inner_start..inner_end];
            let (caption, without_cap) = extract_caption(inner);
            let (bbox, after_loc) = extract_loc_bbox(&without_cap);

            let (content, table_rows) = if kind == "table" {
                let rows = parse_otsl(&after_loc);
                let flat = rows
                    .iter()
                    .map(|r| r.join(" | "))
                    .collect::<Vec<_>>()
                    .join("\n");
                let text = if flat.is_empty() { strip_tags(&after_loc) } else { flat };
                (text, rows)
            } else if kind == "formula" {
                // Preserve LaTeX spacing/symbols without collapsing backslashes.
                let mut f = strip_tags(&after_loc);
                if let Some(stripped) = f.strip_prefix("$$").and_then(|x| x.strip_suffix("$$")) {
                    f = stripped.trim().to_string();
                }
                (f, Vec::new())
            } else {
                (strip_tags(&after_loc), Vec::new())
            };

            let elem = PageElement {
                kind: kind.to_string(),
                bbox,
                content: content.clone(),
                caption: caption.clone(),
                table_rows,
            };

            match kind {
                "title" => {
                    if doc.title.is_none() && !content.is_empty() {
                        doc.title = Some(content.clone());
                    }
                }
                "section_header" => {
                    if !content.is_empty() {
                        doc.headings.push(content.clone());
                    }
                }
                "text" | "list_item" => {
                    if !content.is_empty() {
                        doc.paragraphs.push(content.clone());
                    }
                }
                "formula" => {
                    if !content.is_empty() || bbox.is_some() {
                        doc.formulas.push(elem.clone());
                    }
                }
                "picture" => {
                    doc.figures.push(elem.clone());
                }
                "table" => {
                    doc.tables.push(elem.clone());
                }
                _ => {}
            }
            doc.elements.push(elem);
            pos = inner_end + tag.len() + 3; // skip `</tag>`
        } else {
            pos += 1;
        }
    }

    // Attach standalone `<caption>` elements immediately adjacent to a figure/table without one.
    let mut cap_attach: Vec<(usize, String)> = Vec::new();
    for i in 0..doc.elements.len() {
        if doc.elements[i].kind == "caption" && !doc.elements[i].content.is_empty() {
            if i > 0 && matches!(doc.elements[i - 1].kind.as_str(), "picture" | "table") && doc.elements[i - 1].caption.is_none() {
                cap_attach.push((i - 1, doc.elements[i].content.clone()));
            } else if i + 1 < doc.elements.len() && matches!(doc.elements[i + 1].kind.as_str(), "picture" | "table") && doc.elements[i + 1].caption.is_none() {
                cap_attach.push((i + 1, doc.elements[i].content.clone()));
            }
        }
    }
    for (idx, cap) in cap_attach {
        doc.elements[idx].caption = Some(cap.clone());
        let target_bbox = doc.elements[idx].bbox;
        let target_kind = doc.elements[idx].kind.as_str();
        let list = if target_kind == "picture" { &mut doc.figures } else { &mut doc.tables };
        if let Some(found) = list.iter_mut().find(|e| e.bbox == target_bbox && e.caption.is_none()) {
            found.caption = Some(cap);
        }
    }

    // Fallback title: first section header if no explicit `<title>` tag appeared.
    if doc.title.is_none() {
        doc.title = doc.headings.first().cloned();
    }

    // Build reading-order plain text.
    let mut parts: Vec<String> = Vec::new();
    for el in &doc.elements {
        if matches!(el.kind.as_str(), "page_header" | "page_footer") {
            continue;
        }
        if !el.content.is_empty() {
            parts.push(el.content.clone());
        }
        if let Some(cap) = &el.caption {
            if !cap.is_empty() {
                parts.push(cap.clone());
            }
        }
    }
    if parts.is_empty() {
        let (_, noloc) = extract_loc_bbox(body);
        let fallback = strip_tags(&noloc);
        if !fallback.is_empty() {
            parts.push(fallback);
        }
    }
    doc.plain_text = parts.join("\n\n");
    doc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_doclang_page_with_bbox_formula_picture_and_otsl_table() {
        let sample = r#"<doclang>
<title><loc_64><loc_32><loc_448><loc_64>Adaptive Visual Document Parsing</title>
<section_header_level_1><loc_64><loc_80><loc_256><loc_96>1. Introduction</section_header_level_1>
<text><loc_64><loc_104><loc_448><loc_160>We propose a unified parser for two-column papers.</text>
<formula><loc_96><loc_176><loc_416><loc_208>\mathcal{L} = \sum_{i=1}^{N} \|y_i - \hat{y}_i\|_2^2</formula>
<picture><loc_64><loc_224><loc_448><loc_352><caption><loc_64><loc_356><loc_448><loc_376>Figure 1: Overall pipeline architecture.</caption></picture>
<otsl><loc_64><loc_384><loc_448><loc_480><caption>Table 1: Ablation results.</caption><ched/>Model<ched/>Dice<nl/><fcel/>Baseline<fcel/>0.842<nl/><fcel/>Ours<fcel/>0.915<nl/></otsl>
</doclang>"#;

        let doc = parse_doclang(1, sample);
        assert_eq!(doc.page, 1);
        assert_eq!(doc.title.as_deref(), Some("Adaptive Visual Document Parsing"));
        assert_eq!(doc.headings, vec!["1. Introduction"]);
        assert_eq!(doc.paragraphs, vec!["We propose a unified parser for two-column papers."]);
        assert_eq!(doc.formulas.len(), 1);
        assert_eq!(doc.formulas[0].content, r"\mathcal{L} = \sum_{i=1}^{N} \|y_i - \hat{y}_i\|_2^2");
        assert_eq!(doc.formulas[0].bbox, Some([96.0 / 512.0, 176.0 / 512.0, 416.0 / 512.0, 208.0 / 512.0]));
        assert_eq!(doc.figures.len(), 1);
        assert_eq!(doc.figures[0].caption.as_deref(), Some("Figure 1: Overall pipeline architecture."));
        assert_eq!(doc.tables.len(), 1);
        assert_eq!(doc.tables[0].caption.as_deref(), Some("Table 1: Ablation results."));
        assert_eq!(doc.tables[0].table_rows, vec![
            vec!["Model", "Dice"],
            vec!["Baseline", "0.842"],
            vec!["Ours", "0.915"],
        ]);
        assert!(doc.plain_text.contains("Adaptive Visual Document Parsing"));
        assert!(doc.plain_text.contains("Ours | 0.915"));
    }

    #[test]
    fn attaches_adjacent_caption_to_picture() {
        let sample = r#"<picture><loc_50><loc_100><loc_450><loc_300></picture><caption ><loc_50><loc_305><loc_450><loc_330>Fig. 2: Loss curve.</caption>"#;
        let doc = parse_doclang(2, sample);
        assert_eq!(doc.figures.len(), 1);
        assert_eq!(doc.figures[0].caption.as_deref(), Some("Fig. 2: Loss curve."));
    }

    #[test]
    fn parses_real_doclang_0_9_location_and_heading_format() {
        let real = r#"<doclang><heading level="2"><location value="99"/><location value="82"/><location value="391"/><location value="106"/>Hard Frame Detection for Automated Clipping</heading><text><location value="116"/><location value="118"/><location value="373"/><location value="126"/>Jane Smith and Alex Chen</text></doclang>"#;
        let doc = parse_doclang(1, real);
        assert_eq!(doc.title.as_deref(), Some("Hard Frame Detection for Automated Clipping"));
        assert_eq!(doc.headings, vec!["Hard Frame Detection for Automated Clipping"]);
        assert_eq!(doc.paragraphs, vec!["Jane Smith and Alex Chen"]);
        let b = doc.elements[0].bbox.expect("bbox from <location value=.../>");
        assert!((b[0] - 99.0 / 512.0).abs() < 1e-6);
        assert!((b[3] - 106.0 / 512.0).abs() < 1e-6);
    }
}
