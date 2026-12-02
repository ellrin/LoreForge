//! Part-by-part comparison of two .docx packages: the guard before a save
//! overwrites a file the author picked. XML parts are compared canonically
//! (`lore_ooxml::xml::canonical`, attribute order and indentation ignored)
//! after dropping what an editor rewrites without changing the document
//! (`IGNORED_ATTRS`, `IGNORED_PARTS`); other parts by their bytes.
//!
//! `fixtures` holds small synthetic documents, one feature each, for the tests
//! of the Word mode and for `examples/docx_fixtures.rs`.

use lore_ooxml::package::Package;
use lore_ooxml::xml::{canonical, Document, Element, Node};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartDiff {
    pub part: String,
    /// What the author calls it (頁首, 註腳 …).
    pub label: String,
    pub change: Change,
    /// The first differing line, for the record (not shown to the author).
    pub first: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub same: bool,
    pub parts: Vec<PartDiff>,
}

/// Attributes an editor may renumber or drop without changing the document:
/// revision-session ids and paragraph ids.
const IGNORED_ATTRS: &[&str] = &["w14:paraId", "w14:textId", "w:rsidR", "w:rsidRPr", "w:rsidRDefault", "w:rsidP", "w:rsidDel", "w:rsidSect", "w:rsidTr"];

/// Parts written by every editor for itself (application name, statistics,
/// the font list it saw, its own settings cache).
const IGNORED_PARTS: &[&str] = &["docProps/app.xml", "docProps/custom.xml"];

/// Elements of `docProps/core.xml` that change on every save.
const CORE_VOLATILE: &[&str] = &["dcterms:modified", "cp:revision", "cp:lastModifiedBy", "cp:lastPrinted"];

fn is_xml(name: &str) -> bool {
    name.ends_with(".xml") || name.ends_with(".rels")
}

fn strip(el: &mut Element, core: bool) {
    // namespace declarations and the list of ignorable prefixes say how the XML is written, not what it holds
    el.attrs.0.retain(|(k, _)| !IGNORED_ATTRS.contains(&k.as_str()) && !k.starts_with("w:rsid") && !k.starts_with("xmlns") && k != "mc:Ignorable");
    el.children.retain(|c| match c {
        Node::Element(e) => !(core && CORE_VOLATILE.contains(&e.name.as_str())) && e.name != "w:rsids",
        _ => true,
    });
    for c in el.children.iter_mut() {
        if let Node::Element(e) = c {
            strip(e, core);
        }
    }
}

fn canon(name: &str, bytes: &[u8]) -> Result<String, String> {
    let mut d = Document::parse(bytes).map_err(|e| format!("{name}: {e}"))?;
    strip(&mut d.root, name == "docProps/core.xml");
    Ok(canonical(&d.root))
}

fn first_diff(a: &str, b: &str) -> String {
    for (i, (la, lb)) in a.lines().zip(b.lines()).enumerate() {
        if la != lb {
            let cut = |s: &str| s.trim().chars().take(160).collect::<String>();
            return format!("line {}: {} → {}", i + 1, cut(la), cut(lb));
        }
    }
    format!("{} → {} lines", a.lines().count(), b.lines().count())
}

/// Compare two packages. `a` is the file on disk, `b` what the editor would write.
pub fn compare(a: &[u8], b: &[u8]) -> Result<Report, String> {
    let pa = Package::from_bytes(a).map_err(|e| format!("原檔讀不出來：{e}"))?;
    let pb = Package::from_bytes(b).map_err(|e| format!("新檔讀不出來：{e}"))?;
    let mut parts = Vec::new();
    let names_a: Vec<&str> = pa.names().filter(|n| !IGNORED_PARTS.contains(n) && !n.ends_with('/')).collect();
    let names_b: Vec<&str> = pb.names().filter(|n| !IGNORED_PARTS.contains(n) && !n.ends_with('/')).collect();
    for n in &names_a {
        let da = pa.get(n).unwrap_or_default();
        match pb.get(n) {
            None => parts.push(PartDiff { part: n.to_string(), label: label(n).into(), change: Change::Removed, first: String::new() }),
            Some(db) if is_xml(n) => {
                let (ca, cb) = (canon(n, da)?, canon(n, db)?);
                if ca != cb {
                    parts.push(PartDiff { part: n.to_string(), label: label(n).into(), change: Change::Changed, first: first_diff(&ca, &cb) });
                }
            }
            Some(db) => {
                if da != db {
                    parts.push(PartDiff { part: n.to_string(), label: label(n).into(), change: Change::Changed, first: format!("{} → {} bytes", da.len(), db.len()) });
                }
            }
        }
    }
    for n in &names_b {
        if !names_a.contains(n) {
            parts.push(PartDiff { part: n.to_string(), label: label(n).into(), change: Change::Added, first: String::new() });
        }
    }
    Ok(Report { same: parts.is_empty(), parts })
}

/// What the author calls a part.
pub fn label(part: &str) -> &'static str {
    let file = part.rsplit('/').next().unwrap_or(part);
    if part.starts_with("word/media/") || part.starts_with("word/embeddings/") {
        return "圖片";
    }
    match file {
        "document.xml" => "內文",
        "styles.xml" | "stylesWithEffects.xml" => "樣式",
        "numbering.xml" => "編號",
        "footnotes.xml" => "註腳",
        "endnotes.xml" => "尾註",
        "settings.xml" => "文件設定",
        "fontTable.xml" => "字型清單",
        "core.xml" => "文件資訊",
        "[Content_Types].xml" => "檔案結構",
        _ if file.starts_with("header") => "頁首",
        _ if file.starts_with("footer") => "頁尾",
        _ if file.starts_with("comments") => "註解",
        _ if file.ends_with(".rels") => "檔案結構",
        _ if file.starts_with("theme") => "佈景主題",
        _ => "其他",
    }
}

/// Small synthetic documents, one feature each. Nothing in them comes from a
/// real document.
pub mod fixtures {
    use std::io::Write;

    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;
    const NS_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const CT_MAIN: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

    /// A one-pixel PNG.
    pub const PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
        0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
        0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    const STYLES: &str = r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr><w:rPr><w:sz w:val="22"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="56"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="720"/></w:pPr></w:style><w:style w:type="paragraph" w:customStyle="1" w:styleId="JournalHeading2"><w:name w:val="Heading2"/><w:basedOn w:val="Normal"/><w:rPr><w:i/></w:rPr></w:style><w:style w:type="character" w:styleId="FootnoteReference"><w:name w:val="footnote reference"/><w:rPr><w:vertAlign w:val="superscript"/></w:rPr></w:style>"#;

    pub const SECT: &str = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#;

    /// One extra part of a package: its name, content type, relationship type from document.xml (if any) and data.
    pub struct Extra {
        pub name: &'static str,
        pub ctype: &'static str,
        pub rel: Option<(&'static str, &'static str)>,
        pub data: Vec<u8>,
    }

    pub fn p(text: &str) -> String {
        format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
    }
    pub fn h(level: u8, text: &str) -> String {
        format!(r#"<w:p><w:pPr><w:pStyle w:val="Heading{level}"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#)
    }

    /// A whole package: `body` goes inside `<w:body>` (the caller ends it with a `w:sectPr`).
    pub fn package(body: &str, extras: &[Extra]) -> Vec<u8> {
        let mut types = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>"#);
        types += &format!(r#"<Override PartName="/word/document.xml" ContentType="{CT_MAIN}.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="{CT_MAIN}.styles+xml"/><Override PartName="/word/settings.xml" ContentType="{CT_MAIN}.settings+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#);
        let mut rels = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{NS_REL}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{NS_REL}/settings" Target="settings.xml"/>"#);
        for e in extras {
            if !e.ctype.is_empty() {
                types += &format!(r#"<Override PartName="/{}" ContentType="{}"/>"#, e.name, e.ctype);
            }
            if let Some((id, ty)) = e.rel {
                let target = e.name.strip_prefix("word/").unwrap_or(e.name);
                rels += &format!(r#"<Relationship Id="{id}" Type="{NS_REL}/{ty}" Target="{target}"/>"#);
            }
        }
        types += "</Types>";
        rels += "</Relationships>";
        let doc = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W}><w:body>{body}</w:body></w:document>"#);
        let styles = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles {W}>{STYLES}</w:styles>"#);
        let settings = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings {W}><w:defaultTabStop w:val="720"/><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#);
        let root_rels = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{NS_REL}/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#);
        let core = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>Synthetic</dc:title><dc:creator>ellrin</dc:creator><cp:revision>1</cp:revision><dcterms:created xsi:type="dcterms:W3CDTF">2026-01-01T00:00:00Z</dcterms:created><dcterms:modified xsi:type="dcterms:W3CDTF">2026-01-01T00:00:00Z</dcterms:modified></cp:coreProperties>"#;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            let mut put = |n: &str, d: &[u8]| {
                z.start_file(n, o).expect("zip");
                z.write_all(d).expect("zip");
            };
            put("[Content_Types].xml", types.as_bytes());
            put("_rels/.rels", root_rels.as_bytes());
            put("word/_rels/document.xml.rels", rels.as_bytes());
            put("word/document.xml", doc.as_bytes());
            put("word/styles.xml", styles.as_bytes());
            put("word/settings.xml", settings.as_bytes());
            put("docProps/core.xml", core.as_bytes());
            for e in extras {
                put(e.name, &e.data);
            }
            z.finish().expect("zip");
        }
        buf.into_inner()
    }

    fn part(root: &str, inner: &str) -> Vec<u8> {
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><{root} {W}>{inner}</{root}>"#).into_bytes()
    }

    /// The twelve fixtures, `(file name, bytes)`.
    pub fn all() -> Vec<(&'static str, Vec<u8>)> {
        let numbering = part(
            "w:numbering",
            r#"<w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="multilevel"/><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%2)"/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#,
        );
        let li = |lvl: u8, t: &str| format!(r#"<w:p><w:pPr><w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="{lvl}"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>{t}</w:t></w:r></w:p>"#);
        let cell = |t: &str, extra: &str| format!(r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/>{extra}</w:tcPr>{}</w:tc>"#, p(t));
        let table = format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="9000" w:type="dxa"/><w:tblBorders><w:top w:val="single" w:sz="4"/><w:bottom w:val="single" w:sz="4"/><w:insideH w:val="single" w:sz="4"/><w:insideV w:val="single" w:sz="4"/></w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr>{}{}</w:tr><w:tr>{}{}{}</w:tr><w:tr>{}{}{}</w:tr></w:tbl>"#,
            cell("Merged across two", r#"<w:gridSpan w:val="2"/>"#),
            cell("Right", ""),
            cell("Down A", r#"<w:vMerge w:val="restart"/>"#),
            cell("b", ""),
            cell("c", ""),
            cell("", "<w:vMerge/>"),
            cell("e", ""),
            cell("f", ""),
        );
        let drawing = r#"<w:p><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="914400" cy="914400"/><wp:docPr id="1" name="Picture 1"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="dot.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId20"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
        let hf_sect = r#"<w:sectPr><w:headerReference w:type="default" r:id="rId30"/><w:footerReference w:type="default" r:id="rId31"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#;
        let footnotes = part(
            "w:footnotes",
            r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote><w:footnote w:id="1"><w:p><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> A synthetic footnote.</w:t></w:r></w:p></w:footnote>"#,
        );
        let landscape = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:pPr><w:r><w:t>End of the portrait section.</w:t></w:r></w:p>"#;
        let land_sect = r#"<w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#;
        let math = r#"<w:p><m:oMathPara><m:oMath><m:r><m:t>E</m:t></m:r><m:r><m:t>=</m:t></m:r><m:r><m:t>m</m:t></m:r><m:sSup><m:e><m:r><m:t>c</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:oMath></m:oMathPara></w:p>"#;
        let textbox = r##"<w:p><w:r><w:pict><v:shape id="Box1" style="width:200pt;height:60pt" type="#_x0000_t202"><v:textbox><w:txbxContent><w:p><w:r><w:t>Words in a text box.</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></w:r></w:p>"##;
        let cjk = r#"<w:p><w:r><w:rPr><w:rFonts w:hint="eastAsia"/><w:lang w:eastAsia="zh-TW"/></w:rPr><w:t>這是一段合成的中文段落，用來測試中日韓文字。</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">Mixed 中英 text, 第二段。</w:t></w:r></w:p>"#;
        // synthetic justified CJK + English paragraphs with split runs (reproducing mixed-script wrapping, kinsoku and justification)
        let cjk_justify = concat!(
            r#"<w:p><w:pPr><w:jc w:val="both"/></w:pPr>"#,
            r#"<w:r><w:t xml:space="preserve">Sample </w:t></w:r>"#,
            r#"<w:r><w:t xml:space="preserve">module（合成元件）：在啟動與初始化階段，系統先進入 </w:t></w:r>"#,
            r#"<w:r><w:t>warmup</w:t></w:r>"#,
            r#"<w:r><w:t xml:space="preserve">，內部緩衝較容易調整，節點可以彈性重新排列，因此能吸收尖峰負載並適應不同輸入。快取層（alpha beta gamma）也能在資料到達時分散部分壓力。</w:t></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:jc w:val="both"/></w:pPr>"#,
            r#"<w:r><w:t xml:space="preserve">Note: 系統在早期階段主要扮演 </w:t></w:r>"#,
            r#"<w:r><w:t xml:space="preserve">flexible </w:t></w:r>"#,
            r#"<w:r><w:t>adapter，藉由 </w:t></w:r>"#,
            r#"<w:r><w:t>warmup</w:t></w:r>"#,
            r#"<w:r><w:t xml:space="preserve">、節點重排與快取吸收尖峰並適應負載；到了穩定階段，系統轉向 </w:t></w:r>"#,
            r#"<w:r><w:t>steady</w:t></w:r>"#,
            r#"<w:r><w:t xml:space="preserve">，並透過鎖定結構提高整體吞吐，成為 </w:t></w:r>"#,
            r#"<w:r><w:t xml:space="preserve">stable </w:t></w:r>"#,
            r#"<w:r><w:t>pipeline</w:t></w:r>"#,
            r#"<w:r><w:t xml:space="preserve">，以利輸出。這種由彈性到穩定的轉換，使系統能同時完成 peak absorption 與 steady output。</w:t></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:jc w:val="both"/></w:pPr>"#,
            r#"<w:r><w:t>This purely Latin justified paragraph contains enough ordinary English words to wrap across multiple lines cleanly without any CJK characters interfering with word spacing calculations.</w:t></w:r></w:p>"#,
        );
        let tracked = r#"<w:p><w:r><w:t xml:space="preserve">The model was </w:t></w:r><w:del w:id="1" w:author="daidai" w:date="2026-01-02T10:00:00Z"><w:r><w:delText>quickly </w:delText></w:r></w:del><w:ins w:id="2" w:author="daidai" w:date="2026-01-02T10:01:00Z"><w:r><w:t xml:space="preserve">carefully </w:t></w:r></w:ins><w:r><w:t>trained.</w:t></w:r></w:p>"#;
        let commented = r#"<w:p><w:commentRangeStart w:id="0"/><w:r><w:t>This sentence has a comment.</w:t></w:r><w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r></w:p>"#;
        let comments = part("w:comments", r#"<w:comment w:id="0" w:author="daidai" w:date="2026-01-02T11:00:00Z" w:initials="D"><w:p><w:r><w:t>Please check this.</w:t></w:r></w:p></w:comment>"#);
        let ct = |s: &str| -> &'static str { Box::leak(format!("{CT_MAIN}.{s}").into_boxed_str()) };
        vec![
            ("01-headings.docx", package(&format!(r#"<w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Synthetic Title</w:t></w:r></w:p>{}{}{}{}{}{SECT}"#, h(1, "Introduction"), p("First paragraph."), h(2, "Background"), p("Second paragraph."), h(1, "Methods")), &[])),
            ("02-numbering.docx", package(&format!("{}{}{}{}{SECT}", li(0, "One"), li(1, "One a"), li(1, "One b"), li(0, "Two")), &[Extra { name: "word/numbering.xml", ctype: ct("numbering+xml"), rel: Some(("rId10", "numbering")), data: numbering }])),
            ("03-table.docx", package(&format!("{}{table}{}{SECT}", p("Before the table."), p("After the table.")), &[])),
            ("04-image.docx", package(&format!("{}{drawing}{SECT}", p("A picture follows.")), &[Extra { name: "word/media/image1.png", ctype: "", rel: Some(("rId20", "image")), data: PNG.to_vec() }])),
            (
                "05-header-footer.docx",
                package(
                    &format!("{}{hf_sect}", p("Body between a header and a footer.")),
                    &[
                        Extra { name: "word/header1.xml", ctype: ct("header+xml"), rel: Some(("rId30", "header")), data: part("w:hdr", &p("Synthetic header")) },
                        Extra { name: "word/footer1.xml", ctype: ct("footer+xml"), rel: Some(("rId31", "footer")), data: part("w:ftr", &p("Synthetic footer")) },
                    ],
                ),
            ),
            (
                "06-footnote.docx",
                package(
                    &format!(r#"<w:p><w:r><w:t>A claim.</w:t></w:r><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="1"/></w:r></w:p>{SECT}"#),
                    &[Extra { name: "word/footnotes.xml", ctype: ct("footnotes+xml"), rel: Some(("rId40", "footnotes")), data: footnotes }],
                ),
            ),
            ("07-sections.docx", package(&format!("{landscape}{}{land_sect}", p("A landscape page.")), &[])),
            ("08-equation.docx", package(&format!("{}{math}{SECT}", p("An equation:")), &[])),
            ("09-textbox.docx", package(&format!("{textbox}{SECT}"), &[])),
            ("10-cjk.docx", package(&format!("{cjk}{SECT}"), &[])),
            ("11-tracked.docx", package(&format!("{tracked}{SECT}"), &[])),
            ("12-comments.docx", package(&format!("{commented}{SECT}"), &[Extra { name: "word/comments.xml", ctype: ct("comments+xml"), rel: Some(("rId50", "comments")), data: comments }])),
            // a journal template's second-level heading: a custom style named "Heading2" with no outline level
            (
                "13-custom-heading.docx",
                package(&format!(r#"{}<w:p><w:pPr><w:pStyle w:val="JournalHeading2"/></w:pPr><w:r><w:t>1.1 Detection</w:t></w:r></w:p>{}{SECT}"#, h(1, "1. Introduction"), p("Body.")), &[]),
            ),
            ("14-cjk-justify.docx", package(&format!("{cjk_justify}{SECT}"), &[])),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{package, p, SECT};
    use super::*;

    fn rezip(bytes: &[u8], f: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>) -> Vec<u8> {
        let mut pkg = Package::from_bytes(bytes).unwrap();
        let names: Vec<String> = pkg.names().map(str::to_string).collect();
        for n in names {
            let d = pkg.get(&n).unwrap().to_vec();
            match f(&n, d) {
                Some(nd) => pkg.set(&n, nd),
                None => {
                    pkg.remove(&n);
                }
            }
        }
        pkg.to_bytes().unwrap()
    }

    #[test]
    fn fixtures_are_valid_docx() {
        let all = fixtures::all();
        assert_eq!(all.len(), 14);
        for (name, bytes) in all {
            let pkg = Package::from_bytes(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            for part in pkg.names().filter(|n| is_xml(n)) {
                Document::parse(pkg.get(part).unwrap()).unwrap_or_else(|e| panic!("{name} {part}: {e}"));
            }
            assert!(pkg.has("word/document.xml"), "{name}");
        }
    }

    #[test]
    fn same_package_is_same() {
        for (name, bytes) in fixtures::all() {
            let again = rezip(&bytes, |_, d| Some(d));
            assert!(compare(&bytes, &again).unwrap().same, "{name}");
        }
    }

    #[test]
    fn ignores_rsid_ids_and_app_props() {
        let a = package(&format!("{}{SECT}", p("Hello.")), &[]);
        let b = rezip(&a, |n, d| {
            if n == "word/document.xml" {
                let s = String::from_utf8(d).unwrap().replace("<w:p>", r#"<w:p w:rsidR="00A1B2C3" w14:paraId="1A2B3C4D">"#);
                Some(s.into_bytes())
            } else if n == "docProps/core.xml" {
                Some(String::from_utf8(d).unwrap().replace("2026-01-01T00:00:00Z</dcterms:modified>", "2026-12-01T09:00:00Z</dcterms:modified>").replace("<cp:revision>1", "<cp:revision>7").into_bytes())
            } else {
                Some(d)
            }
        });
        let mut pkg = Package::from_bytes(&b).unwrap();
        pkg.set("docProps/app.xml", b"<Properties><Application>Other</Application></Properties>".to_vec());
        let b = pkg.to_bytes().unwrap();
        let r = compare(&a, &b).unwrap();
        assert!(r.same, "{r:?}");
    }

    #[test]
    fn reports_added_removed_changed() {
        let all = fixtures::all();
        let a = &all.iter().find(|(n, _)| n.starts_with("05")).unwrap().1;
        let b = rezip(a, |n, d| match n {
            "word/footer1.xml" => None,
            "word/document.xml" => Some(String::from_utf8(d).unwrap().replace("Body between", "Text between").into_bytes()),
            _ => Some(d),
        });
        let mut pkg = Package::from_bytes(&b).unwrap();
        pkg.set("word/footnotes.xml", b"<w:footnotes/>".to_vec());
        let b = pkg.to_bytes().unwrap();
        let r = compare(a, &b).unwrap();
        assert!(!r.same);
        let find = |p: &str| r.parts.iter().find(|d| d.part == p).unwrap_or_else(|| panic!("{p} in {r:?}"));
        assert_eq!(find("word/footer1.xml").change, Change::Removed);
        assert_eq!(find("word/footer1.xml").label, "頁尾");
        assert_eq!(find("word/footnotes.xml").change, Change::Added);
        let d = find("word/document.xml");
        assert_eq!(d.change, Change::Changed);
        assert!(d.first.contains("Text between"), "{}", d.first);
        assert_eq!(r.parts.len(), 3, "{r:?}");
    }

    #[test]
    fn labels_for_parts() {
        assert_eq!(label("word/document.xml"), "內文");
        assert_eq!(label("word/header2.xml"), "頁首");
        assert_eq!(label("word/footer1.xml"), "頁尾");
        assert_eq!(label("word/footnotes.xml"), "註腳");
        assert_eq!(label("word/numbering.xml"), "編號");
        assert_eq!(label("word/styles.xml"), "樣式");
        assert_eq!(label("word/media/image3.jpeg"), "圖片");
        assert_eq!(label("word/comments.xml"), "註解");
        assert_eq!(label("word/commentsExtended.xml"), "註解");
        assert_eq!(label("customXml/item1.xml"), "其他");
    }
}
