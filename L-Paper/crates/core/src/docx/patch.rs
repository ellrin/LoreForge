//! Saving without 跑版: the original file is the base and only the paragraphs
//! the author changed are replaced (docs/word-mode.md §4.5).
//!
//! The editor rewrites a whole package when it exports (measured: styles
//! filled in, a character style turned into direct colour, paragraphs it does
//! not understand dropped). So its export never goes to disk as it is.
//! Instead three packages are compared:
//!
//! - `original`: the file on disk;
//! - `baseline`: the editor's export right after it opened the file, before any edit;
//! - `edited`: the editor's export now.
//!
//! `baseline` and `edited` come from the same editor, so an untouched
//! paragraph is written the same way in both: a paragraph whose XML differs
//! between them is one the author changed. Paragraphs are matched by their
//! Word paragraph id (`w14:paraId`, kept by the editor), else by position
//! between matched ones. The changed, added and removed paragraphs are
//! carried into the original; every other byte of the original stays.
//!
//! What cannot be carried this way (a table's rows or cells changed, a new
//! picture, link, list or comment, a header edited, a paragraph whose place in
//! the original is unclear) is refused with the reasons; the page then asks
//! the author (save a copy, or let the editor's export replace the file).

use lore_ooxml::package::Package;
use lore_ooxml::xml::{canonical, Document, Element, Node};
use std::collections::{HashMap, HashSet};

const DOC: &str = "word/document.xml";
const STYLES: &str = "word/styles.xml";
const DOC_RELS: &str = "word/_rels/document.xml.rels";
const PARA_ID: &str = "w14:paraId";

/// Parts the editor writes for itself, compared neither between its own exports nor against the original.
const OWN_PARTS: &[&str] = &["docProps/app.xml", "docProps/core.xml", "docProps/custom.xml", "word/commentsIds.xml", "word/commentsExtended.xml", "word/commentsExtensible.xml", "word/people.xml", "word/fontTable.xml", "word/settings.xml", "word/webSettings.xml", "[Content_Types].xml", "_rels/.rels", DOC_RELS];

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
pub struct Patched {
    #[serde(skip)]
    pub bytes: Vec<u8>,
    pub changed: usize,
    pub added: usize,
    pub removed: usize,
    /// True when body page margins (`w:pgMar`) were carried into the original.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub margins_changed: bool,
    /// Styles copied from the editor's styles because a carried paragraph uses them.
    pub styles_added: Vec<String>,
}

impl Patched {
    pub fn untouched(&self) -> bool {
        self.changed + self.added + self.removed == 0 && !self.margins_changed
    }
}

/// One paragraph of a document: where it is and what it says.
#[derive(Debug, Clone)]
struct Para {
    id: Option<String>,
    /// Child indices from the root to the paragraph's parent.
    parent: Vec<usize>,
    /// Index of the paragraph among the parent's children (nodes, not only elements).
    index: usize,
    canon: String,
    /// The words (`w:t`), for matching paragraphs that carry no id.
    text: String,
}

/// Ids an editor makes up anew on every export, never part of what the document says
/// (measured 2026-12-01 on a real file: a horizontal rule's `w14:anchorId` and VML `id` changed
/// between two exports with no edit, and the paragraphs around them were carried as "changed").
const VOLATILE_ATTRS: &[&str] = &["w14:anchorId", "w14:editId", "wp14:anchorId", "wp14:editId", "o:spid"];

fn strip(el: &mut Element) {
    let vml = el.name.starts_with("v:");
    el.attrs.0.retain(|(k, _)| {
        !(k.starts_with("w:rsid") || k == "w14:paraId" || k == "w14:textId" || k.starts_with("xmlns") || k == "mc:Ignorable" || VOLATILE_ATTRS.contains(&k.as_str()) || (vml && k == "id"))
    });
    for c in el.children.iter_mut() {
        if let Node::Element(e) = c {
            strip(e);
        }
    }
}

fn canon_of(el: &Element) -> String {
    let mut e = el.clone();
    strip(&mut e);
    canonical(&e)
}

/// Every `w:p` in document order (a paragraph inside a paragraph, as in a text box, belongs to its outer one).
fn paragraphs(root: &Element) -> Vec<Para> {
    fn walk(el: &Element, path: &mut Vec<usize>, out: &mut Vec<Para>) {
        for (i, c) in el.children.iter().enumerate() {
            if let Node::Element(e) = c {
                if e.name == "w:p" {
                    let text = e.find_all("w:t").iter().map(|t| t.text()).collect::<String>();
                    out.push(Para { id: e.attr(PARA_ID).map(str::to_string), parent: path.clone(), index: i, canon: canon_of(e), text });
                } else {
                    path.push(i);
                    walk(e, path, out);
                    path.pop();
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut Vec::new(), &mut out);
    out
}

/// Canonical XML of a `w:sectPr` ignoring its `w:pgMar` child (margin edits are carried explicitly).
fn canon_sect_pr_no_pg_mar(el: &Element) -> String {
    let mut e = el.clone();
    e.children.retain(|c| !matches!(c, Node::Element(ch) if ch.name == "w:pgMar"));
    strip(&mut e);
    canonical(&e)
}

fn body_pg_mar(doc: &Document) -> Option<&Element> {
    doc.root.child("w:body")?.child("w:sectPr")?.child("w:pgMar")
}

/// Attribute-level diff of body `w:pgMar` between baseline and edited.
fn diff_pg_mar(base: Option<&Element>, edited: Option<&Element>) -> Option<Vec<(String, Option<String>)>> {
    let e = edited?;
    let mut ops = Vec::new();
    for (k, v) in e.attrs.iter() {
        if base.and_then(|b| b.attr(k)) != Some(v) {
            ops.push((k.to_string(), Some(v.to_string())));
        }
    }
    if let Some(b) = base {
        for (k, _) in b.attrs.iter() {
            if e.attr(k).is_none() {
                ops.push((k.to_string(), None));
            }
        }
    }
    if ops.is_empty() { None } else { Some(ops) }
}

fn apply_body_pg_mar(dox: &mut Document, edited_pg_mar: &Element, ops: &[(String, Option<String>)]) -> Result<(), String> {
    let Some(body) = dox.root.elements_mut().find(|e| e.name == "w:body") else {
        return Err("原檔缺少 w:body".into());
    };
    if body.child("w:sectPr").is_none() {
        body.push(Element::new("w:sectPr"));
    }
    let sect = body.elements_mut().find(|e| e.name == "w:sectPr").expect("sectPr");
    if let Some(pg_mar) = sect.elements_mut().find(|e| e.name == "w:pgMar") {
        for (k, v) in ops {
            pg_mar.attrs.set_opt(k, v.as_deref());
        }
    } else {
        let pos = sect.children.iter().position(|n| matches!(n, Node::Element(e) if e.name == "w:pgSz")).map(|i| i + 1).unwrap_or(0);
        sect.children.insert(pos, Node::Element(edited_pg_mar.clone()));
    }
    Ok(())
}

/// The document without its paragraphs: tables, rows, cells, section settings (except `w:pgMar`).
fn skeleton(el: &Element, out: &mut String) {
    if el.name == "w:p" {
        return;
    }
    if el.name == "w:sectPr" {
        out.push_str(&canon_sect_pr_no_pg_mar(el));
        return;
    }
    let props = el.name.ends_with("Pr") || el.name == "w:tblGrid";
    if props {
        out.push_str(&canon_of(el));
        return;
    }
    out.push('<');
    out.push_str(&el.name);
    out.push('>');
    for e in el.elements() {
        skeleton(e, out);
    }
    out.push_str("</>");
}

fn node_at<'a>(root: &'a Element, path: &[usize]) -> Option<&'a Element> {
    let mut cur = root;
    for &i in path {
        match cur.children.get(i)? {
            Node::Element(e) => cur = e,
            _ => return None,
        }
    }
    Some(cur)
}

fn node_at_mut<'a>(root: &'a mut Element, path: &[usize]) -> Option<&'a mut Element> {
    let mut cur = root;
    for &i in path {
        match cur.children.get_mut(i)? {
            Node::Element(e) => cur = e,
            _ => return None,
        }
    }
    Some(cur)
}

fn para_el<'a>(root: &'a Element, p: &Para) -> &'a Element {
    match node_at(root, &p.parent).and_then(|par| par.children.get(p.index)) {
        Some(Node::Element(e)) => e,
        _ => unreachable!("paragraph path from paragraphs()"),
    }
}

/// Anchors: ids present on both sides, in an order both agree on.
fn anchors(a: &[Para], b: &[Para]) -> Vec<(usize, usize)> {
    let pos_b: HashMap<&str, usize> = b.iter().enumerate().filter_map(|(i, p)| p.id.as_deref().map(|id| (id, i))).collect();
    let mut out = Vec::new();
    let mut last = None;
    for (i, p) in a.iter().enumerate() {
        if let Some(&j) = p.id.as_deref().and_then(|id| pos_b.get(id))
            && last.is_none_or(|l| j > l)
        {
            out.push((i, j));
            last = Some(j);
        }
    }
    out
}

/// The gaps between anchors: `(a range, b range)`.
fn gaps(anch: &[(usize, usize)], na: usize, nb: usize) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let (mut pa, mut pb) = (0, 0);
    for &(i, j) in anch {
        out.push((pa..i, pb..j));
        pa = i + 1;
        pb = j + 1;
    }
    out.push((pa..na, pb..nb));
    out
}

/// Baseline ↔ edited: the same editor on both sides.
struct EditMap {
    /// (baseline, edited) pairs.
    pairs: Vec<(usize, usize)>,
    added: Vec<usize>,
    removed: Vec<usize>,
}

fn align_edit(b: &[Para], e: &[Para]) -> Result<EditMap, String> {
    let anch = anchors(b, e);
    let ids_b: HashSet<&str> = b.iter().filter_map(|p| p.id.as_deref()).collect();
    let ids_e: HashSet<&str> = e.iter().filter_map(|p| p.id.as_deref()).collect();
    let mut m = EditMap { pairs: anch.clone(), added: vec![], removed: vec![] };
    for (rb, re) in gaps(&anch, b.len(), e.len()) {
        let mut idless_b = vec![];
        let mut idless_e = vec![];
        for i in rb {
            match b[i].id.as_deref() {
                Some(id) if !ids_e.contains(id) => m.removed.push(i),
                Some(_) => return Err("段落的順序被調動過".into()),
                None => idless_b.push(i),
            }
        }
        for j in re {
            match e[j].id.as_deref() {
                Some(id) if !ids_b.contains(id) => m.added.push(j),
                Some(_) => return Err("段落的順序被調動過".into()),
                None => idless_e.push(j),
            }
        }
        if idless_b.len() != idless_e.len() {
            return Err("無法確認新增或刪除了哪幾段".into());
        }
        m.pairs.extend(idless_b.into_iter().zip(idless_e));
    }
    m.pairs.sort();
    Ok(m)
}

/// Baseline → original: the editor may have given ids to paragraphs that had none, and may have dropped some.
fn align_original(b: &[Para], o: &[Para]) -> HashMap<usize, usize> {
    let anch = anchors(b, o);
    let ids_o: HashSet<&str> = o.iter().filter_map(|p| p.id.as_deref()).collect();
    let mut map: HashMap<usize, usize> = anch.iter().copied().collect();
    for (rb, ro) in gaps(&anch, b.len(), o.len()) {
        let free_b: Vec<usize> = rb.filter(|&i| b[i].id.as_deref().is_none_or(|id| !ids_o.contains(id))).collect();
        let free_o: Vec<usize> = ro.filter(|&k| o[k].id.is_none()).collect();
        if free_b.len() == free_o.len() {
            map.extend(free_b.into_iter().zip(free_o));
        } else {
            // the editor wrote more or fewer paragraphs here (an equation, a text box): match by words, in order,
            // and only paragraphs whose words are unique on both sides of the gap
            let unique = |xs: &[usize], ps: &[Para], t: &str| xs.iter().filter(|&&i| ps[i].text == t).count() == 1;
            let mut from = 0;
            for &i in &free_b {
                let t = &b[i].text;
                if t.trim().is_empty() || !unique(&free_b, b, t) || !unique(&free_o, o, t) {
                    continue;
                }
                if let Some(pos) = free_o[from..].iter().position(|&k| &o[k].text == t) {
                    map.insert(i, free_o[from + pos]);
                    from += pos + 1;
                }
            }
        }
    }
    map
}

fn collect_attr_vals(el: &Element, names: &[&str], out: &mut Vec<(String, String)>) {
    for (k, v) in &el.attrs.0 {
        if names.contains(&k.as_str()) {
            out.push((format!("{}@{}", el.name, k), v.clone()));
        }
    }
    for c in el.elements() {
        collect_attr_vals(c, names, out);
    }
}

fn prefixes(el: &Element, out: &mut HashSet<String>) {
    if let Some((p, _)) = el.name.split_once(':') {
        out.insert(p.to_string());
    }
    for (k, _) in &el.attrs.0 {
        if let Some((p, _)) = k.split_once(':')
            && p != "xmlns"
            && p != "xml"
        {
            out.insert(p.to_string());
        }
    }
    for c in el.elements() {
        prefixes(c, out);
    }
}

fn rels(pkg: &Package) -> HashMap<String, (String, String)> {
    let Ok(d) = pkg.xml(DOC_RELS) else { return HashMap::new() };
    d.root
        .elements()
        .filter_map(|r| Some((r.attr("Id")?.to_string(), (r.attr("Type").unwrap_or("").to_string(), r.attr("Target").unwrap_or("").to_string()))))
        .collect()
}

fn ids_in(pkg: &Package, part: &str, el_name: &str, attr: &str) -> HashSet<String> {
    let Ok(d) = pkg.xml(part) else { return HashSet::new() };
    d.root.find_all(el_name).into_iter().filter_map(|e| e.attr(attr).map(str::to_string)).collect()
}

fn style_map(doc: &Document) -> HashMap<String, Element> {
    doc.root.elements().filter(|e| e.name == "w:style").filter_map(|e| Some((e.attr("w:styleId")?.to_string(), e.clone()))).collect()
}

fn part_canon(pkg: &Package, name: &str) -> Option<String> {
    let d = pkg.get(name)?;
    if name.ends_with(".xml") || name.ends_with(".rels") {
        let mut doc = Document::parse(d).ok()?;
        strip(&mut doc.root);
        Some(canonical(&doc.root))
    } else {
        None
    }
}

/// Carry the author's edits into the original. `Err` lists why it cannot be done this way.
pub fn patch(original: &[u8], baseline: &[u8], edited: &[u8]) -> Result<Patched, Vec<String>> {
    let open = |b: &[u8], what: &str| Package::from_bytes(b).map_err(|e| vec![format!("{what}讀不出來：{e}")]);
    let (po, pb, pe) = (open(original, "原檔")?, open(baseline, "基準")?, open(edited, "新版")?);
    let mut reasons: Vec<String> = Vec::new();

    // 1. every part but the body and the styles must be as the editor first wrote it
    let mut names: Vec<&str> = pb.names().chain(pe.names()).filter(|n| !n.ends_with('/')).collect();
    names.sort();
    names.dedup();
    for n in names {
        if n == DOC || n == STYLES || OWN_PARTS.contains(&n) {
            continue;
        }
        // pictures and other binary parts by their bytes; XML by its canonical form
        let differs = if n.ends_with(".xml") || n.ends_with(".rels") { part_canon(&pb, n) != part_canon(&pe, n) } else { pb.get(n) != pe.get(n) };
        if differs {
            let what = super::compare::label(n);
            let r = if what == "圖片" { "加了或換了圖片".to_string() } else { format!("改到了{what}（{n}）") };
            if !reasons.contains(&r) {
                reasons.push(r);
            }
        }
    }

    let xml = |p: &Package, what: &str| p.xml(DOC).map_err(|e| vec![format!("{what}的內文讀不出來：{e}")]);
    let (mut dox, dbx, dex) = (xml(&po, "原檔")?, xml(&pb, "基準")?, xml(&pe, "新版")?);

    // 2. tables, rows, cells and non-margin page settings unchanged
    let (mut sb, mut se) = (String::new(), String::new());
    skeleton(&dbx.root, &mut sb);
    skeleton(&dex.root, &mut se);
    if sb != se {
        reasons.push("改了表格的列、欄或頁面設定".into());
    }
    let (pg_mar_b, pg_mar_e) = (body_pg_mar(&dbx), body_pg_mar(&dex));
    let pg_mar_differs = pg_mar_b.map(canon_of) != pg_mar_e.map(canon_of);
    let margin_ops = if pg_mar_differs {
        match diff_pg_mar(pg_mar_b, pg_mar_e) {
            Some(ops) => Some(ops),
            None => {
                reasons.push("改了表格的列、欄或頁面設定".into());
                None
            }
        }
    } else {
        None
    };

    let (paras_o, paras_b, paras_e) = (paragraphs(&dox.root), paragraphs(&dbx.root), paragraphs(&dex.root));
    let edit = match align_edit(&paras_b, &paras_e) {
        Ok(m) => m,
        Err(r) => {
            reasons.push(r);
            return Err(reasons);
        }
    };
    let to_o = align_original(&paras_b, &paras_o);
    let changed: Vec<(usize, usize)> = edit.pairs.iter().copied().filter(|&(i, j)| paras_b[i].canon != paras_e[j].canon).collect();
    if changed.is_empty() && edit.added.is_empty() && edit.removed.is_empty() && margin_ops.is_none() {
        return if reasons.is_empty() { Ok(Patched { bytes: original.to_vec(), ..Default::default() }) } else { Err(reasons) };
    }

    // 3. where each change lands in the original
    enum Op {
        Replace(usize, usize), // original paragraph, edited paragraph
        Remove(usize),
        After(usize, usize), // original paragraph, edited paragraph to insert after it
        Before(usize, usize),
    }
    let mut ops = Vec::new();
    let e_to_b: HashMap<usize, usize> = edit.pairs.iter().map(|&(i, j)| (j, i)).collect();
    let added: HashSet<usize> = edit.added.iter().copied().collect();
    let place = |i: usize| -> String { format!("第 {} 段", i + 1) };
    for &(i, j) in &changed {
        match to_o.get(&i) {
            Some(&k) => ops.push(Op::Replace(k, j)),
            None => reasons.push(format!("改過的{}在原檔裡找不到對應的段落", place(j))),
        }
    }
    for &i in &edit.removed {
        match to_o.get(&i) {
            Some(&k) => ops.push(Op::Remove(k)),
            None => reasons.push(format!("刪掉的{}在原檔裡找不到", place(i))),
        }
    }
    // an added paragraph goes after the nearest earlier sibling paragraph that exists in the original
    // (other added ones in between go with it), else before the nearest later one
    let siblings = |j: usize| -> (Vec<usize>, Vec<usize>) {
        let p = &paras_e[j];
        let parent = node_at(&dex.root, &p.parent).expect("parent");
        let at = |idx: usize| paras_e.iter().position(|q| q.parent == p.parent && q.index == idx);
        let mut before = vec![];
        for idx in (0..p.index).rev() {
            match &parent.children[idx] {
                Node::Element(e) if e.name == "w:p" => before.push(at(idx).expect("listed")),
                Node::Element(_) => break,
                _ => continue,
            }
        }
        let mut after = vec![];
        for idx in p.index + 1..parent.children.len() {
            match &parent.children[idx] {
                Node::Element(e) if e.name == "w:p" => after.push(at(idx).expect("listed")),
                Node::Element(_) => break,
                _ => continue,
            }
        }
        (before, after)
    };
    for &j in &edit.added {
        let (before, after) = siblings(j);
        let anchor_of = |q: usize| e_to_b.get(&q).and_then(|i| to_o.get(i)).copied();
        let prev = before.iter().find(|q| !added.contains(q)).and_then(|&q| anchor_of(q));
        let prev_ok = prev.is_some() && before.iter().take_while(|q| added.contains(q)).count() == before.iter().position(|q| !added.contains(q)).unwrap_or(usize::MAX);
        if let (true, Some(k)) = (prev_ok, prev) {
            ops.push(Op::After(k, j));
            continue;
        }
        let next = after.iter().find(|q| !added.contains(q)).and_then(|&q| anchor_of(q));
        match next {
            Some(k) => ops.push(Op::Before(k, j)),
            None => reasons.push(format!("新增的{}在原檔裡放不進去", place(j))),
        }
    }

    // 4. what the carried paragraphs refer to must exist in the original
    let carried: Vec<usize> = ops
        .iter()
        .filter_map(|o| match o {
            Op::Replace(_, j) | Op::After(_, j) | Op::Before(_, j) => Some(*j),
            Op::Remove(_) => None,
        })
        .collect();
    let mut refs = Vec::new();
    for &j in &carried {
        collect_attr_vals(para_el(&dex.root, &paras_e[j]), &["w:val", "r:id", "r:embed", "r:link", "w:id"], &mut refs);
    }
    let (rels_o, rels_e) = (rels(&po), rels(&pe));
    let nums_o = ids_in(&po, "word/numbering.xml", "w:num", "w:numId");
    let comments_o = ids_in(&po, "word/comments.xml", "w:comment", "w:id");
    let notes_o = ids_in(&po, "word/footnotes.xml", "w:footnote", "w:id");
    let ends_o = ids_in(&po, "word/endnotes.xml", "w:endnote", "w:id");
    let mut need_styles: Vec<String> = Vec::new();
    for (k, v) in &refs {
        let (el, attr) = k.split_once('@').unwrap_or((k, ""));
        match (el, attr) {
            ("w:pStyle" | "w:rStyle" | "w:tblStyle", "w:val") => need_styles.push(v.clone()),
            ("w:numId", "w:val") if v != "0" && !nums_o.contains(v) => reasons.push("用了新的清單編號".into()),
            (_, "r:id" | "r:embed" | "r:link") if rels_o.get(v) != rels_e.get(v) => reasons.push("加了新的圖片或連結".into()),
            ("w:commentReference" | "w:commentRangeStart" | "w:commentRangeEnd", "w:id") if !comments_o.contains(v) => reasons.push("加了註解".into()),
            ("w:footnoteReference", "w:id") if !notes_o.contains(v) => reasons.push("加了註腳".into()),
            ("w:endnoteReference", "w:id") if !ends_o.contains(v) => reasons.push("加了尾註".into()),
            _ => {}
        }
    }
    reasons.dedup();
    if !reasons.is_empty() {
        return Err(reasons);
    }

    // 5. styles the carried paragraphs use but the original lacks: copy them (with what they are based on)
    let mut styles_added = Vec::new();
    let mut new_styles: Option<Document> = None;
    if !need_styles.is_empty() {
        let so = po.xml(STYLES).ok();
        let have: HashSet<String> = so.as_ref().map(|d| style_map(d).into_keys().collect()).unwrap_or_default();
        let theirs = pe.xml(STYLES).ok().map(|d| style_map(&d)).unwrap_or_default();
        let mut todo: Vec<String> = need_styles.into_iter().filter(|s| !have.contains(s)).collect();
        let mut seen = HashSet::new();
        let mut copy = Vec::new();
        while let Some(s) = todo.pop() {
            if !seen.insert(s.clone()) || have.contains(&s) {
                continue;
            }
            match theirs.get(&s) {
                Some(el) => {
                    for link in ["w:basedOn", "w:next", "w:link"] {
                        if let Some(v) = el.child(link).and_then(|c| c.attr("w:val")) {
                            todo.push(v.to_string());
                        }
                    }
                    copy.push(el.clone());
                    styles_added.push(s);
                }
                None => return Err(vec![format!("用了原檔沒有的樣式 {s}")]),
            }
        }
        if !copy.is_empty() {
            let Some(mut so) = so else { return Err(vec!["原檔沒有樣式表".into()]) };
            for el in copy {
                so.root.children.push(Node::Element(el));
            }
            new_styles = Some(so);
        }
    }

    // 6. namespaces the carried paragraphs use must be declared on the original's root
    let mut used = HashSet::new();
    for &j in &carried {
        prefixes(para_el(&dex.root, &paras_e[j]), &mut used);
    }
    for p in used {
        let key = format!("xmlns:{p}");
        if dox.root.attr(&key).is_none() {
            match dex.root.attr(&key) {
                Some(uri) => dox.root.attrs.0.push((key, uri.to_string())),
                None => return Err(vec![format!("新版用了沒有宣告的前綴 {p}")]),
            }
        }
    }

    // 7. apply, last position first within each parent so earlier indices stay valid
    struct Step {
        parent: Vec<usize>,
        at: usize,
        order: usize,
        kind: u8, // 0 replace, 1 remove, 2 insert
        el: Option<Element>,
    }
    let mut steps: Vec<Step> = Vec::new();
    let (mut n_changed, mut n_added, mut n_removed) = (0, 0, 0);
    for op in &ops {
        match *op {
            Op::Replace(k, j) => {
                n_changed += 1;
                steps.push(Step { parent: paras_o[k].parent.clone(), at: paras_o[k].index, order: j, kind: 0, el: Some(para_el(&dex.root, &paras_e[j]).clone()) });
            }
            Op::Remove(k) => {
                n_removed += 1;
                steps.push(Step { parent: paras_o[k].parent.clone(), at: paras_o[k].index, order: 0, kind: 1, el: None });
            }
            Op::After(k, j) => {
                n_added += 1;
                steps.push(Step { parent: paras_o[k].parent.clone(), at: paras_o[k].index + 1, order: j, kind: 2, el: Some(para_el(&dex.root, &paras_e[j]).clone()) });
            }
            Op::Before(k, j) => {
                n_added += 1;
                steps.push(Step { parent: paras_o[k].parent.clone(), at: paras_o[k].index, order: j, kind: 2, el: Some(para_el(&dex.root, &paras_e[j]).clone()) });
            }
        }
    }
    // within a parent: higher positions first; at one position replace/remove before inserts, inserts in reverse document order
    steps.sort_by(|a, b| a.parent.cmp(&b.parent).then(b.at.cmp(&a.at)).then(a.kind.cmp(&b.kind)).then(b.order.cmp(&a.order)));
    for s in steps {
        let parent = node_at_mut(&mut dox.root, &s.parent).ok_or_else(|| vec!["原檔的位置找不到".to_string()])?;
        match s.kind {
            0 => parent.children[s.at] = Node::Element(s.el.expect("element")),
            1 => {
                parent.children.remove(s.at);
            }
            _ => parent.children.insert(s.at, Node::Element(s.el.expect("element"))),
        }
    }

    let margins_changed = if let (Some(ops), Some(ed_pg_mar)) = (&margin_ops, pg_mar_e) {
        apply_body_pg_mar(&mut dox, ed_pg_mar, ops).map_err(|e| vec![e])?;
        true
    } else {
        false
    };

    let mut out = po.clone();
    out.set(DOC, dox.to_bytes());
    if let Some(s) = new_styles {
        out.set(STYLES, s.to_bytes());
    }
    let bytes = out.to_bytes().map_err(|e| vec![format!("寫不出來：{e}")])?;
    Ok(Patched { bytes, changed: n_changed, added: n_added, removed: n_removed, margins_changed, styles_added })
}

#[cfg(test)]
mod tests {
    use super::super::compare::{compare, fixtures::*};
    use super::*;

    /// A paragraph with a Word paragraph id.
    fn pid(id: &str, text: &str) -> String {
        format!(r#"<w:p w14:paraId="{id}"><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
    }
    /// The editor's way of writing the same paragraph: other run properties, no xml:space.
    fn pid_editor(id: &str, text: &str) -> String {
        format!(r#"<w:p w14:paraId="{id}" w:rsidR="00112233"><w:pPr><w:spacing w:after="160"/></w:pPr><w:r><w:rPr><w:color w:val="auto"/></w:rPr><w:t>{text}</w:t></w:r></w:p>"#)
    }
    fn doc_text(bytes: &[u8]) -> String {
        String::from_utf8(Package::from_bytes(bytes).unwrap().get(DOC).unwrap().to_vec()).unwrap()
    }
    fn others_identical(a: &[u8], b: &[u8]) {
        let (pa, pb) = (Package::from_bytes(a).unwrap(), Package::from_bytes(b).unwrap());
        for n in pa.names() {
            if n != DOC && n != STYLES {
                assert_eq!(pa.get(n), pb.get(n), "{n} must be byte-identical");
            }
        }
    }

    fn three(o: &[&str], b: &[&str], e: &[&str]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let mk = |ps: &[&str]| package(&format!("{}{SECT}", ps.concat()), &[]);
        (mk(o), mk(b), mk(e))
    }

    #[test]
    fn untouched_returns_the_original_bytes() {
        let (o, b, _) = three(&[&pid("A1", "One."), &pid("A2", "Two.")], &[&pid_editor("A1", "One."), &pid_editor("A2", "Two.")], &[]);
        let r = patch(&o, &b, &b).unwrap();
        assert!(r.untouched());
        assert_eq!(r.bytes, o);
    }

    #[test]
    fn one_changed_paragraph_replaces_only_that_one() {
        let o1 = pid("A1", "One.");
        let o3 = pid("A3", "Three.");
        let (o, b, e) = three(
            &[&o1, &pid("A2", "Two."), &o3],
            &[&pid_editor("A1", "One."), &pid_editor("A2", "Two."), &pid_editor("A3", "Three.")],
            &[&pid_editor("A1", "One."), &pid_editor("A2", "Two, changed."), &pid_editor("A3", "Three.")],
        );
        let r = patch(&o, &b, &e).unwrap();
        assert_eq!((r.changed, r.added, r.removed), (1, 0, 0));
        let d = doc_text(&r.bytes);
        assert!(d.contains("Two, changed."));
        assert!(d.contains(&o1) && d.contains(&o3), "untouched paragraphs keep the original's XML: {d}");
        others_identical(&o, &r.bytes);
        let rep = compare(&o, &r.bytes).unwrap();
        assert_eq!(rep.parts.len(), 1, "{rep:?}");
    }

    #[test]
    fn added_and_removed_paragraphs() {
        let (o, b, e) = three(
            &[&pid("A1", "One."), &pid("A2", "Two."), &pid("A3", "Three.")],
            &[&pid_editor("A1", "One."), &pid_editor("A2", "Two."), &pid_editor("A3", "Three.")],
            &[&pid_editor("A1", "One."), &pid_editor("B1", "New a."), &pid_editor("B2", "New b."), &pid_editor("A3", "Three.")],
        );
        let r = patch(&o, &b, &e).unwrap();
        assert_eq!((r.changed, r.added, r.removed), (0, 2, 1));
        let d = doc_text(&r.bytes);
        let (i1, ia, ib, i3) = (d.find("One.").unwrap(), d.find("New a.").unwrap(), d.find("New b.").unwrap(), d.find("Three.").unwrap());
        assert!(i1 < ia && ia < ib && ib < i3, "order kept: {d}");
        assert!(!d.contains("Two."));
    }

    #[test]
    fn a_paragraph_added_at_the_start_goes_before_the_first() {
        let (o, b, e) = three(&[&pid("A1", "One.")], &[&pid_editor("A1", "One.")], &[&pid_editor("B0", "Zero."), &pid_editor("A1", "One.")]);
        let r = patch(&o, &b, &e).unwrap();
        let d = doc_text(&r.bytes);
        assert!(d.find("Zero.").unwrap() < d.find("One.").unwrap());
    }

    #[test]
    fn paragraphs_without_ids_match_by_position() {
        // a file without Word ids (made elsewhere): the editor gives ids, positions still match
        let (o, b, e) = three(&[&p("One."), &p("Two.")], &[&pid_editor("E1", "One."), &pid_editor("E2", "Two.")], &[&pid_editor("E1", "One."), &pid_editor("E2", "Two!")]);
        let r = patch(&o, &b, &e).unwrap();
        assert_eq!(r.changed, 1);
        let d = doc_text(&r.bytes);
        assert!(d.contains("Two!") && d.contains(&p("One.")), "{d}");
    }

    #[test]
    fn paragraphs_the_editor_dropped_stay_in_the_original() {
        // the editor did not keep A2 (as with paragraphs it does not understand); an edit elsewhere must not lose it
        let (o, b, e) = three(
            &[&pid("A1", "One."), &pid("A2", "Kept by Word only."), &pid("A3", "Three.")],
            &[&pid_editor("A1", "One."), &pid_editor("A3", "Three.")],
            &[&pid_editor("A1", "One!"), &pid_editor("A3", "Three.")],
        );
        let r = patch(&o, &b, &e).unwrap();
        let d = doc_text(&r.bytes);
        assert!(d.contains("Kept by Word only.") && d.contains("One!"), "{d}");
    }

    #[test]
    fn without_ids_and_with_a_different_count_paragraphs_match_by_words() {
        // the editor split the equation paragraph in two: positions no longer line up, words still do
        let (o, b, e) = three(
            &[&p("An equation:"), "<w:p><m:oMathPara><m:oMath><m:r><m:t>E</m:t></m:r></m:oMath></m:oMathPara></w:p>", &p("After it.")],
            &[&pid_editor("E1", "An equation:"), &pid_editor("E2", ""), &pid_editor("E3", ""), &pid_editor("E4", "After it.")],
            &[&pid_editor("E1", "An equation, edited:"), &pid_editor("E2", ""), &pid_editor("E3", ""), &pid_editor("E4", "After it.")],
        );
        let r = patch(&o, &b, &e).unwrap();
        assert_eq!(r.changed, 1);
        let d = doc_text(&r.bytes);
        assert!(d.contains("An equation, edited:") && d.contains("m:oMathPara"), "{d}");
    }

    #[test]
    fn ids_the_editor_makes_up_anew_are_not_changes() {
        // a horizontal rule (VML) whose ids differ between two exports with no edit
        let rule = |anchor: &str, vid: &str| format!(r#"<w:p w14:paraId="A2"><w:r><w:pict w14:anchorId="{anchor}"><v:rect id="_x0000_i{vid}" style="width:0pt;height:1.5pt" o:hr="t"/></w:pict></w:r></w:p>"#);
        let (o, b, e) = three(
            &[&pid("A1", "One."), &rule("1", "1")],
            &[&pid_editor("A1", "One."), &rule("481112386", "6320")],
            &[&pid_editor("A1", "One, edited."), &rule("943850905", "3769")],
        );
        let r = patch(&o, &b, &e).unwrap();
        assert_eq!((r.changed, r.added, r.removed), (1, 0, 0), "only the edited paragraph");
        assert!(doc_text(&r.bytes).contains(&rule("1", "1")), "the rule keeps the original's XML");
    }

    #[test]
    fn a_changed_table_structure_is_refused() {
        let cell = |t: &str| format!("<w:tc>{}</w:tc>", pid_editor(&format!("C{t}"), t));
        let tbl = |cells: &[&str]| format!("<w:tbl><w:tblPr/><w:tr>{}</w:tr></w:tbl>", cells.iter().map(|c| cell(c)).collect::<String>());
        let o = package(&format!("{}{SECT}", tbl(&["a", "b"])), &[]);
        let b = o.clone();
        let e = package(&format!("{}{SECT}", tbl(&["a", "b", "c"])), &[]);
        let r = patch(&o, &b, &e).unwrap_err();
        assert!(r.iter().any(|x| x.contains("表格")), "{r:?}");
    }

    #[test]
    fn a_changed_header_is_refused_with_its_name() {
        let mk = |h: &str| {
            package(
                &format!("{}{SECT}", pid("A1", "Body.")),
                &[Extra { name: "word/header1.xml", ctype: "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml", rel: Some(("rId30", "header")), data: format!(r#"<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{}</w:hdr>"#, p(h)).into_bytes() }],
            )
        };
        let (o, e) = (mk("Header"), mk("Header changed"));
        let r = patch(&o, &o, &e).unwrap_err();
        assert!(r.iter().any(|x| x.contains("頁首")), "{r:?}");
    }

    #[test]
    fn a_new_style_is_copied_from_the_editor() {
        let styled = r#"<w:p w14:paraId="A1"><w:pPr><w:pStyle w:val="Quote"/></w:pPr><w:r><w:t>Quoted.</w:t></w:r></w:p>"#;
        let o = package(&format!("{}{SECT}", pid("A1", "Plain.")), &[]);
        let b = package(&format!("{}{SECT}", pid_editor("A1", "Plain.")), &[]);
        let mut pe = Package::from_bytes(&package(&format!("{styled}{SECT}"), &[])).unwrap();
        let st = String::from_utf8(pe.get(STYLES).unwrap().to_vec()).unwrap().replace("</w:styles>", r#"<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/></w:style></w:styles>"#);
        pe.set(STYLES, st.into_bytes());
        let e = pe.to_bytes().unwrap();
        let r = patch(&o, &b, &e).unwrap();
        assert_eq!(r.styles_added, vec!["Quote".to_string()]);
        let s = String::from_utf8(Package::from_bytes(&r.bytes).unwrap().get(STYLES).unwrap().to_vec()).unwrap();
        assert!(s.contains(r#"w:styleId="Quote""#));
    }

    #[test]
    fn a_new_list_or_comment_is_refused() {
        let listed = r#"<w:p w14:paraId="A1"><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>Item.</w:t></w:r></w:p>"#;
        let (o, b, e) = three(&[&pid("A1", "Item.")], &[&pid_editor("A1", "Item.")], &[listed]);
        assert!(patch(&o, &b, &e).unwrap_err().iter().any(|x| x.contains("清單")));
        let commented = r#"<w:p w14:paraId="A1"><w:commentRangeStart w:id="9"/><w:r><w:t>Item.</w:t></w:r><w:commentRangeEnd w:id="9"/></w:p>"#;
        let (o, b, e) = three(&[&pid("A1", "Item.")], &[&pid_editor("A1", "Item.")], &[commented]);
        assert!(patch(&o, &b, &e).unwrap_err().iter().any(|x| x.contains("註解")));
    }

    #[test]
    fn edits_inside_a_table_cell_are_carried() {
        let tbl = |a: &str, ed: bool| {
            let f = if ed { pid_editor } else { pid };
            format!("<w:tbl><w:tblPr/><w:tr><w:tc>{}</w:tc><w:tc>{}</w:tc></w:tr></w:tbl>", f("C1", a), f("C2", "b"))
        };
        let o = package(&format!("{}{SECT}", tbl("a", false)), &[]);
        let b = package(&format!("{}{SECT}", tbl("a", true)), &[]);
        let e = package(&format!("{}{SECT}", tbl("a changed", true)), &[]);
        let r = patch(&o, &b, &e).unwrap();
        assert_eq!(r.changed, 1);
        assert!(doc_text(&r.bytes).contains("a changed"));
        assert!(doc_text(&r.bytes).contains(&pid("C2", "b")));
    }

    #[test]
    fn changed_page_margins_are_carried_preserving_other_attrs_and_paragraphs() {
        let sect_o = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="851" w:footer="992" w:gutter="0"/></w:sectPr>"#;
        let sect_b = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>"#;
        let sect_e = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="720" w:right="720" w:bottom="720" w:left="720" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>"#;
        let o1 = pid("A1", "Keep me verbatim.");
        let o = package(&format!("{o1}{sect_o}"), &[]);
        let b = package(&format!("{}{sect_b}", pid_editor("A1", "Keep me verbatim.")), &[]);
        let e = package(&format!("{}{sect_e}", pid_editor("A1", "Keep me verbatim.")), &[]);
        let r = patch(&o, &b, &e).unwrap();
        assert!(r.margins_changed && !r.untouched());
        assert_eq!((r.changed, r.added, r.removed), (0, 0, 0));
        let d = doc_text(&r.bytes);
        assert!(d.contains(&o1), "untouched paragraph keeps original XML: {d}");
        assert!(d.contains(r#"w:top="720""#) && d.contains(r#"w:left="720""#), "new margins applied: {d}");
        assert!(d.contains(r#"w:header="851""#) && d.contains(r#"w:footer="992""#), "untouched pgMar attrs preserved: {d}");
        others_identical(&o, &r.bytes);
    }

    #[test]
    fn changed_page_size_is_still_refused() {
        let sect_e = r#"<w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>"#;
        let o = package(&format!("{}{SECT}", pid("A1", "One.")), &[]);
        let e = package(&format!("{}{sect_e}", pid("A1", "One.")), &[]);
        let r = patch(&o, &o, &e).unwrap_err();
        assert!(r.iter().any(|x| x.contains("頁面設定")), "{r:?}");
    }
}
