//! New documents: built-in blank pages and the author's own templates
//! (`<app dir>/word-templates/*.docx`) (package C3, docs/word-mode.md §7).

use lore_ooxml::package::Package;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Page {
    A4,
    Letter,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Template {
    /// `blank-a4`, `blank-letter`, or `file:<file name>`.
    pub id: String,
    pub label: String,
    #[serde(skip)]
    pub path: Option<PathBuf>,
    pub page: Option<Page>,
}

const NS_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_CORE: &str = "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const CT_MAIN: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
const CT_CORE: &str = "application/vnd.openxmlformats-package.core-properties+xml";
const DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

fn is_valid_xml_char(c: char) -> bool {
    matches!(
        c as u32,
        0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
    )
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().filter(|&c| is_valid_xml_char(c)) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

fn style(kind: &str, id: &str, name: &str, extra: &str, default: bool) -> String {
    let d = if default { r#" w:default="1""# } else { "" };
    format!(r#"<w:style w:type="{kind}"{d} w:styleId="{id}"><w:name w:val="{name}"/>{extra}</w:style>"#)
}

fn styles_xml() -> String {
    let mut s = format!(r#"{DECL}<w:styles xmlns:w="{NS_W}">"#);
    // Size only: the font is left to the reader's defaults.
    s += r#"<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#;
    s += &style("paragraph", "Normal", "Normal", "<w:qFormat/>", true);
    s += &style("paragraph", "Title", "Title", r#"<w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="240"/></w:pPr><w:rPr><w:sz w:val="56"/><w:szCs w:val="56"/></w:rPr>"#, false);
    for (n, sz) in [(1, 32), (2, 26), (3, 24)] {
        s += &style(
            "paragraph",
            &format!("Heading{n}"),
            &format!("heading {n}"),
            &format!(r#"<w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="240" w:after="80"/><w:outlineLvl w:val="{}"/></w:pPr><w:rPr><w:b/><w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/></w:rPr>"#, n - 1),
            false,
        );
    }
    s += &style("paragraph", "Caption", "caption", r#"<w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="200" w:line="240" w:lineRule="auto"/></w:pPr><w:rPr><w:i/><w:sz w:val="18"/><w:szCs w:val="18"/></w:rPr>"#, false);
    s += &style("paragraph", "ListParagraph", "List Paragraph", r#"<w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:ind w:left="720"/><w:contextualSpacing/></w:pPr>"#, false);
    s += "</w:styles>";
    s
}

fn core_xml(title: &str, now_iso: &str) -> String {
    let (t, n) = (xml_escape(title), xml_escape(now_iso));
    format!(
        r#"{DECL}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{t}</dc:title><dc:creator></dc:creator><cp:lastModifiedBy></cp:lastModifiedBy><cp:revision>1</cp:revision><dcterms:created xsi:type="dcterms:W3CDTF">{n}</dcterms:created><dcterms:modified xsi:type="dcterms:W3CDTF">{n}</dcterms:modified></cp:coreProperties>"#
    )
}

fn build_package(page: Page, body_xml: &str, title: &str, now_iso: &str) -> Vec<u8> {
    let (w, h) = match page {
        Page::A4 => (11906, 16838),
        Page::Letter => (12240, 15840),
    };
    let types = format!(
        r#"{DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="{CT_MAIN}.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="{CT_MAIN}.styles+xml"/><Override PartName="/word/settings.xml" ContentType="{CT_MAIN}.settings+xml"/><Override PartName="/docProps/core.xml" ContentType="{CT_CORE}"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>"#
    );
    let root_rels = format!(
        r#"{DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL_BASE}/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="{REL_CORE}" Target="docProps/core.xml"/><Relationship Id="rId3" Type="{REL_BASE}/extended-properties" Target="docProps/app.xml"/></Relationships>"#
    );
    let doc_rels = format!(
        r#"{DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL_BASE}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{REL_BASE}/settings" Target="settings.xml"/></Relationships>"#
    );
    let document = format!(
        r#"{DECL}<w:document xmlns:w="{NS_W}" xmlns:r="{NS_R}"><w:body>{body_xml}<w:sectPr><w:pgSz w:w="{w}" w:h="{h}"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>"#
    );
    let settings = format!(
        r#"{DECL}<w:settings xmlns:w="{NS_W}"><w:defaultTabStop w:val="720"/><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#
    );
    let app = format!(
        r#"{DECL}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>L-Paper</Application></Properties>"#
    );
    let mut p = Package::default();
    p.set("[Content_Types].xml", types.into_bytes());
    p.set("_rels/.rels", root_rels.into_bytes());
    p.set("word/_rels/document.xml.rels", doc_rels.into_bytes());
    p.set("word/document.xml", document.into_bytes());
    p.set("word/styles.xml", styles_xml().into_bytes());
    p.set("word/settings.xml", settings.into_bytes());
    p.set("docProps/core.xml", core_xml(title, now_iso).into_bytes());
    p.set("docProps/app.xml", app.into_bytes());
    p.to_bytes().expect("writing a package to memory")
}

fn para_xml(style_id: Option<&str>, text: &str) -> String {
    let escaped = xml_escape(text);
    match style_id {
        Some(id) => format!(
            r#"<w:p><w:pPr><w:pStyle w:val="{id}"/></w:pPr><w:r><w:t xml:space="preserve">{escaped}</w:t></w:r></w:p>"#
        ),
        None => format!(r#"<w:p><w:r><w:t xml:space="preserve">{escaped}</w:t></w:r></w:p>"#),
    }
}

/// A minimal valid .docx with Normal, Title, Heading 1–3, Caption and List
/// Paragraph styles; no font is named.
pub fn blank(page: Page) -> Vec<u8> {
    build_package(page, "<w:p/>", "", "1970-01-01T00:00:00Z")
}

/// Build a valid `.docx` from an optional title and lightweight Markdown body
/// using the same package structure and styles as [`blank`].
pub fn from_markdown(page: Page, title: &str, body: &str, now_iso: &str) -> Vec<u8> {
    let mut body_xml = String::new();
    let doc_title = title.trim();
    if !doc_title.is_empty() {
        let escaped_title = xml_escape(doc_title);
        if !escaped_title.is_empty() {
            body_xml.push_str(&format!(
                r#"<w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t xml:space="preserve">{escaped_title}</w:t></w:r></w:p>"#
            ));
        }
    }

    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("###### ")
            .or_else(|| trimmed.strip_prefix("##### "))
            .or_else(|| trimmed.strip_prefix("#### "))
            .or_else(|| trimmed.strip_prefix("### "))
        {
            let h = rest.trim();
            if !xml_escape(h).is_empty() {
                body_xml.push_str(&para_xml(Some("Heading3"), h));
            }
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            let h = rest.trim();
            if !xml_escape(h).is_empty() {
                body_xml.push_str(&para_xml(Some("Heading2"), h));
            }
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            let h = rest.trim();
            if !xml_escape(h).is_empty() {
                body_xml.push_str(&para_xml(Some("Heading1"), h));
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            let item = rest.trim();
            if !xml_escape(item).is_empty() {
                body_xml.push_str(&para_xml(Some("ListParagraph"), &format!("• {item}")));
            }
        } else if !xml_escape(trimmed).is_empty() {
            body_xml.push_str(&para_xml(None, trimmed));
        }
    }

    if body_xml.is_empty() {
        body_xml.push_str("<w:p/>");
    }

    build_package(page, &body_xml, doc_title, now_iso)
}

/// Set the text of `<tag>` in the document, creating it when missing (an
/// empty `text` leaves an empty element). `attr` is put on a created element.
fn set_element(xml: &mut String, tag: &str, attr: &str, text: &str) {
    let text = xml_escape(text);
    let open = format!("<{tag}");
    let mut from = 0;
    while let Some(i) = xml[from..].find(&open).map(|i| i + from) {
        let after = i + open.len();
        let c = xml[after..].chars().next().unwrap_or(' ');
        if !(c == '>' || c == '/' || c.is_whitespace()) {
            from = after;
            continue;
        }
        let Some(gt) = xml[after..].find('>').map(|g| g + after) else { break };
        let start_tag = xml[i..=gt].to_string();
        if start_tag.ends_with("/>") {
            let head = start_tag.trim_end_matches("/>").trim_end();
            xml.replace_range(i..=gt, &format!("{head}>{text}</{tag}>"));
        } else {
            let close = format!("</{tag}>");
            if let Some(e) = xml[gt..].find(&close).map(|e| e + gt) {
                xml.replace_range(gt + 1..e, &text);
            }
        }
        return;
    }
    let attr = if attr.is_empty() { String::new() } else { format!(" {attr}") };
    let new = format!("<{tag}{attr}>{text}</{tag}>");
    if let Some(e) = xml.rfind("</") {
        xml.insert_str(e, &new);
    }
}

/// Make sure the root element declares `xmlns:<prefix>`.
fn declare_ns(xml: &mut String, prefix: &str, uri: &str) {
    if xml.contains(&format!("xmlns:{prefix}=")) {
        return;
    }
    // The root element is the first start tag that is not `<?…?>`.
    let mut from = 0;
    while let Some(i) = xml[from..].find('<').map(|i| i + from) {
        if xml[i..].starts_with("<?") || xml[i..].starts_with("<!") {
            from = i + 1;
            continue;
        }
        if let Some(gt) = xml[i..].find('>').map(|g| g + i) {
            let at = if xml[..gt].ends_with('/') { gt - 1 } else { gt };
            xml.insert_str(at, &format!(r#" xmlns:{prefix}="{uri}""#));
        }
        return;
    }
}

/// The template with only its core properties reset (title, author cleared,
/// created and modified `now_iso`, revision 1); every other part unchanged.
pub fn from_template(bytes: &[u8], title: &str, now_iso: &str) -> Result<Vec<u8>, String> {
    let mut p = Package::from_bytes(bytes).map_err(|e| format!("範本不是有效的 Word 檔：{e}"))?;
    if !p.has("word/document.xml") {
        return Err("範本不是有效的 Word 檔：沒有 word/document.xml".into());
    }
    if let Some(raw) = p.get("docProps/core.xml") {
        let mut xml = String::from_utf8(raw.to_vec()).map_err(|_| "範本的文件資訊不是 UTF-8".to_string())?;
        declare_ns(&mut xml, "cp", "http://schemas.openxmlformats.org/package/2006/metadata/core-properties");
        declare_ns(&mut xml, "dc", "http://purl.org/dc/elements/1.1/");
        declare_ns(&mut xml, "dcterms", "http://purl.org/dc/terms/");
        declare_ns(&mut xml, "xsi", "http://www.w3.org/2001/XMLSchema-instance");
        set_element(&mut xml, "dc:title", "", title);
        set_element(&mut xml, "dc:creator", "", "");
        set_element(&mut xml, "cp:lastModifiedBy", "", "");
        set_element(&mut xml, "dcterms:created", r#"xsi:type="dcterms:W3CDTF""#, now_iso);
        set_element(&mut xml, "dcterms:modified", r#"xsi:type="dcterms:W3CDTF""#, now_iso);
        set_element(&mut xml, "cp:revision", "", "1");
        p.set("docProps/core.xml", xml.into_bytes());
    } else {
        p.set("docProps/core.xml", core_xml(title, now_iso).into_bytes());
        // Its content type.
        if let Some(raw) = p.get("[Content_Types].xml") {
            let mut ct = String::from_utf8_lossy(raw).into_owned();
            if !ct.contains("/docProps/core.xml") {
                if let Some(e) = ct.rfind("</Types>") {
                    ct.insert_str(e, &format!(r#"<Override PartName="/docProps/core.xml" ContentType="{CT_CORE}"/>"#));
                }
            }
            p.set("[Content_Types].xml", ct.into_bytes());
        }
        // Its root relationship.
        let mut rels = match p.get("_rels/.rels") {
            Some(r) => String::from_utf8_lossy(r).into_owned(),
            None => format!(r#"{DECL}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#),
        };
        if !rels.contains(REL_CORE) {
            let mut n = 1;
            while rels.contains(&format!(r#"Id="rId{n}""#)) {
                n += 1;
            }
            if let Some(e) = rels.rfind("</Relationships>") {
                rels.insert_str(e, &format!(r#"<Relationship Id="rId{n}" Type="{REL_CORE}" Target="docProps/core.xml"/>"#));
            }
            p.set("_rels/.rels", rels.into_bytes());
        }
    }
    p.to_bytes().map_err(|e| e.to_string())
}

/// The built-in blanks first, then `dir`'s `*.docx` by name (lock files `~$…` skipped).
pub fn templates(dir: Option<&Path>) -> Vec<Template> {
    let mut out = vec![
        Template { id: "blank-a4".into(), label: "空白 A4".into(), path: None, page: Some(Page::A4) },
        Template { id: "blank-letter".into(), label: "空白 Letter".into(), path: None, page: Some(Page::Letter) },
    ];
    let Some(dir) = dir else { return out };
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    let mut files: Vec<(String, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter_map(|e| Some((e.file_name().to_str()?.to_string(), e.path())))
        .filter(|(n, _)| !n.starts_with("~$") && !n.starts_with('.') && n.to_lowercase().ends_with(".docx"))
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, path) in files {
        let label = Path::new(&name).file_stem().and_then(|s| s.to_str()).unwrap_or(&name).to_string();
        out.push(Template { id: format!("file:{name}"), label, path: Some(path), page: None });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(p: &Package, n: &str) -> String {
        String::from_utf8(p.get(n).unwrap_or_else(|| panic!("missing {n}")).to_vec()).unwrap()
    }

    #[test]
    fn blank_has_required_parts_and_page_size() {
        for (page, w, h) in [(Page::A4, "11906", "16838"), (Page::Letter, "12240", "15840")] {
            let p = Package::from_bytes(&blank(page)).unwrap();
            for n in [
                "[Content_Types].xml", "_rels/.rels", "word/_rels/document.xml.rels", "word/document.xml",
                "word/styles.xml", "word/settings.xml", "docProps/core.xml", "docProps/app.xml",
            ] {
                assert!(p.has(n), "missing {n}");
                p.xml(n).unwrap_or_else(|e| panic!("{n} not well-formed: {e}"));
            }
            let d = text(&p, "word/document.xml");
            assert!(d.contains(&format!(r#"w:w="{w}" w:h="{h}""#)), "{d}");
            assert!(d.contains(r#"w:top="1440" w:right="1440" w:bottom="1440" w:left="1440""#));
            assert_eq!(d.matches("<w:p/>").count() + d.matches("<w:p>").count(), 1);
            let s = text(&p, "word/styles.xml");
            for id in ["Normal", "Title", "Heading1", "Heading2", "Heading3", "Caption", "ListParagraph"] {
                assert!(s.contains(&format!(r#"w:styleId="{id}""#)), "style {id}");
            }
            for n in 0..3 {
                assert!(s.contains(&format!(r#"<w:outlineLvl w:val="{n}"/>"#)));
            }
            assert!(!s.contains("w:rFonts") && !s.contains("w:ascii"), "no font name allowed");
            assert!(!d.contains("w:rFonts"));
        }
    }

    #[test]
    fn blank_reads_with_pandoc() {
        if std::process::Command::new("pandoc").arg("--version").output().is_err() {
            eprintln!("note: pandoc not on PATH, skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        for (page, n) in [(Page::A4, "a4.docx"), (Page::Letter, "letter.docx")] {
            let f = dir.path().join(n);
            std::fs::write(&f, blank(page)).unwrap();
            let o = std::process::Command::new("pandoc").args(["-f", "docx", "-t", "plain"]).arg(&f).output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            assert!(String::from_utf8_lossy(&o.stdout).trim().is_empty());
        }
    }

    fn template_with_core(core: Option<&str>) -> Vec<u8> {
        let mut p = Package::from_bytes(&blank(Page::A4)).unwrap();
        p.set("word/media-note.bin", vec![1, 2, 3, 255]);
        match core {
            Some(c) => p.set("docProps/core.xml", c.as_bytes().to_vec()),
            None => {
                p.remove("docProps/core.xml");
                let ct = text(&p, "[Content_Types].xml")
                    .replace(&format!(r#"<Override PartName="/docProps/core.xml" ContentType="{CT_CORE}"/>"#), "");
                p.set("[Content_Types].xml", ct.into_bytes());
                let rl = text(&p, "_rels/.rels")
                    .replace(&format!(r#"<Relationship Id="rId2" Type="{REL_CORE}" Target="docProps/core.xml"/>"#), "");
                p.set("_rels/.rels", rl.into_bytes());
            }
        }
        p.to_bytes().unwrap()
    }

    #[test]
    fn from_template_changes_only_core_props() {
        let core = r#"<?xml version="1.0"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>Old</dc:title><dc:creator>ellrin</dc:creator><cp:lastModifiedBy>daidai</cp:lastModifiedBy><cp:revision>9</cp:revision><dcterms:created xsi:type="dcterms:W3CDTF">2020-01-01T00:00:00Z</dcterms:created></cp:coreProperties>"#;
        let src = template_with_core(Some(core));
        let out = from_template(&src, "A & B", "2026-12-01T08:00:00Z").unwrap();
        let (a, b) = (Package::from_bytes(&src).unwrap(), Package::from_bytes(&out).unwrap());
        assert_eq!(a.names().collect::<Vec<_>>(), b.names().collect::<Vec<_>>());
        for n in a.names() {
            if n != "docProps/core.xml" {
                assert_eq!(a.get(n), b.get(n), "{n} changed");
            }
        }
        let c = text(&b, "docProps/core.xml");
        b.xml("docProps/core.xml").unwrap();
        assert!(c.contains("<dc:title>A &amp; B</dc:title>"), "{c}");
        assert!(c.contains("<dc:creator></dc:creator>") && !c.contains("ellrin") && !c.contains("daidai"));
        assert!(c.contains("<cp:lastModifiedBy></cp:lastModifiedBy>"));
        assert!(c.contains("<cp:revision>1</cp:revision>"));
        assert!(c.contains(r#"<dcterms:created xsi:type="dcterms:W3CDTF">2026-12-01T08:00:00Z</dcterms:created>"#));
        assert!(c.contains(r#"<dcterms:modified xsi:type="dcterms:W3CDTF">2026-12-01T08:00:00Z</dcterms:modified>"#), "{c}");

        // A self-closing creator is emptied too.
        let sc = core.replace("<dc:creator>ellrin</dc:creator>", "<dc:creator/>");
        let out = from_template(&template_with_core(Some(&sc)), "T", "2026-12-01T08:00:00Z").unwrap();
        let c = text(&Package::from_bytes(&out).unwrap(), "docProps/core.xml");
        assert!(c.contains("<dc:creator></dc:creator>"), "{c}");

        // No core.xml at all: one is made, with its content type and relationship.
        let src = template_with_core(None);
        assert!(!Package::from_bytes(&src).unwrap().has("docProps/core.xml"));
        let b = Package::from_bytes(&from_template(&src, "T", "2026-12-01T08:00:00Z").unwrap()).unwrap();
        assert!(text(&b, "docProps/core.xml").contains("<dc:title>T</dc:title>"));
        assert!(text(&b, "[Content_Types].xml").contains("/docProps/core.xml"));
        assert!(text(&b, "_rels/.rels").contains(REL_CORE));
        b.xml("_rels/.rels").unwrap();
        b.xml("[Content_Types].xml").unwrap();

        assert!(from_template(b"not a zip", "T", "x").is_err());
    }

    #[test]
    fn templates_list_builtins_then_folder() {
        let t = templates(None);
        assert_eq!(t.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["blank-a4", "blank-letter"]);
        assert_eq!(t[0].label, "空白 A4");
        assert_eq!(t[1].label, "空白 Letter");
        let dir = tempfile::tempdir().unwrap();
        for n in ["b.docx", "a.docx", "~$a.docx", ".hidden.docx", "c.txt", "d.doc"] {
            std::fs::write(dir.path().join(n), b"x").unwrap();
        }
        let t = templates(Some(dir.path()));
        let ids: Vec<_> = t.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["blank-a4", "blank-letter", "file:a.docx", "file:b.docx"]);
        assert_eq!(t[2].label, "a");
        assert_eq!(t[2].path.as_deref(), Some(dir.path().join("a.docx").as_path()));
        assert_eq!(templates(Some(&dir.path().join("missing"))).len(), 2);
    }

    #[test]
    fn from_markdown_produces_valid_docx_with_styles_cjk_and_escaping() {
        let md = "\
# 研究背景

這是一段包含 & < > 符號與\x00\x01\x07\x08控制字元的繁體中文段落。

## 方法與步驟

### 資料前處理

- 第一項：清理 <raw> 資料
* 第二項：A & B 合併
• 第三項：驗證 > 門檻

第二段正文。
";
        let bytes = from_markdown(Page::A4, "實驗報告：A & B <初稿>", md, "2026-12-01T08:00:00Z");
        let pkg = Package::from_bytes(&bytes).unwrap();
        for part in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/_rels/document.xml.rels",
            "word/document.xml",
            "word/styles.xml",
            "word/settings.xml",
            "docProps/core.xml",
            "docProps/app.xml",
        ] {
            assert!(pkg.has(part), "missing {part}");
            pkg.xml(part).unwrap_or_else(|e| panic!("{part} not well-formed: {e}"));
        }

        let core = text(&pkg, "docProps/core.xml");
        assert!(core.contains("<dc:title>實驗報告：A &amp; B &lt;初稿&gt;</dc:title>"), "{core}");
        assert!(core.contains("2026-12-01T08:00:00Z"), "{core}");

        let paras = crate::docx::text::paragraphs(&bytes).unwrap();
        assert_eq!(
            crate::docx::text::title(&paras).as_deref(),
            Some("實驗報告：A & B <初稿>")
        );
        assert_eq!(paras[0].style.as_deref(), Some("Title"));
        assert_eq!(paras[0].heading, None);

        assert_eq!(paras[1].style.as_deref(), Some("Heading1"));
        assert_eq!(paras[1].heading, Some(1));
        assert_eq!(paras[1].text, "研究背景");

        assert_eq!(paras[2].style, None);
        assert_eq!(paras[2].heading, None);
        assert_eq!(paras[2].text, "這是一段包含 & < > 符號與控制字元的繁體中文段落。");

        assert_eq!(paras[3].style.as_deref(), Some("Heading2"));
        assert_eq!(paras[3].heading, Some(2));
        assert_eq!(paras[3].text, "方法與步驟");

        assert_eq!(paras[4].style.as_deref(), Some("Heading3"));
        assert_eq!(paras[4].heading, Some(3));
        assert_eq!(paras[4].text, "資料前處理");

        assert_eq!(paras[5].style.as_deref(), Some("ListParagraph"));
        assert_eq!(paras[5].text, "• 第一項：清理 <raw> 資料");

        assert_eq!(paras[6].style.as_deref(), Some("ListParagraph"));
        assert_eq!(paras[6].text, "• 第二項：A & B 合併");

        assert_eq!(paras[7].style.as_deref(), Some("ListParagraph"));
        assert_eq!(paras[7].text, "• 第三項：驗證 > 門檻");

        assert_eq!(paras[8].style, None);
        assert_eq!(paras[8].text, "第二段正文。");
        assert_eq!(paras.len(), 9);
    }

    #[test]
    fn from_markdown_empty_inputs_never_emit_empty_body() {
        let bytes = from_markdown(Page::Letter, "   ", "\n\n\x00\x08\n", "2026-12-01T08:00:00Z");
        let pkg = Package::from_bytes(&bytes).unwrap();
        pkg.xml("word/document.xml").unwrap();
        let doc = text(&pkg, "word/document.xml");
        assert!(doc.contains(r#"w:w="12240" w:h="15840""#));
        assert!(doc.contains("<w:body><w:p/><w:sectPr>"), "{doc}");

        let paras = crate::docx::text::paragraphs(&bytes).unwrap();
        assert_eq!(paras.len(), 1);
        assert_eq!(paras[0].text, "");
        assert_eq!(crate::docx::text::title(&paras), None);
    }

    #[test]
    fn from_markdown_without_title_uses_heading1_as_detected_title() {
        let bytes = from_markdown(Page::A4, "", "# 第一章\n\n內文", "2026-12-01T08:00:00Z");
        let paras = crate::docx::text::paragraphs(&bytes).unwrap();
        assert_eq!(paras.len(), 2);
        assert_eq!(paras[0].style.as_deref(), Some("Heading1"));
        assert_eq!(crate::docx::text::title(&paras).as_deref(), Some("第一章"));
    }
}
