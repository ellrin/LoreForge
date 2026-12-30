//! `slides`: the deck from a plan — page kinds from the base, slot geometry from the
//! author's academic arrangements, text in the style's tags, native tables and OMML
//! equations, `Ref:` lines, the walk-through of the main figure part by part.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lore_canvas::StyleSystem;
use lore_canvas::{Bullet, Cell, Crop, Frame, Geom, Kind, Look, Object, Para, Paint, PicObj, Row, Run, Slide, SpObj, Stroke, TableObj, TextBody};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::plan::{Plan, clip, strip_typed_refs};
use super::source::{Img, Material};

pub(crate) const EMU_IN: i64 = 914_400;
/// "No Style, Table Grid" — the author's table look (design §7.1).
const TABLE_GRID: &str = "{5940675A-B579-460E-94D1-54222C63F5DA}";

/// A block of an arrangement (fractions of the slide).
#[derive(Debug, Clone)]
pub struct Block {
    pub role: String,
    pub rect: [f64; 4],
}

#[derive(Debug, Clone)]
pub struct Arrangement {
    pub id: String,
    pub name: String,
    pub class: String,
    pub blocks: Vec<Block>,
}

impl Arrangement {
    pub fn roles(&self) -> Vec<String> {
        self.blocks.iter().map(|b| b.role.clone()).collect()
    }
}

/// Built-in public arrangements from `private-example/SlideComposer/arrangements/*.json`
/// so presentation & academic layouts are always available even when `private/SlideComposer/arrangements/`
/// has not yet seeded the newer presentation templates.
const BUILTIN_ARRANGEMENT_JSON: [&str; 9] = [
    include_str!("../../../../../private-example/SlideComposer/arrangements/01-title-only.json"),
    include_str!("../../../../../private-example/SlideComposer/arrangements/02-title-text.json"),
    include_str!("../../../../../private-example/SlideComposer/arrangements/03-image-text.json"),
    include_str!("../../../../../private-example/SlideComposer/arrangements/04-hero-media.json"),
    include_str!("../../../../../private-example/SlideComposer/arrangements/05-wide-media-text.json"),
    include_str!("../../../../../private-example/SlideComposer/arrangements/06-text-wide-media.json"),
    include_str!("../../../../../private-example/SlideComposer/arrangements/07-three-tier.json"),
    include_str!("../../../../../private-example/SlideComposer/arrangements/08-section-divider.json"),
    include_str!("../../../../../private-example/SlideComposer/arrangements/09-three-cards.json"),
];

fn parse_arrangement(a: &Value) -> Option<Arrangement> {
    let id = a["id"].as_str()?.to_string();
    let name = a.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
    let class = a.get("class").and_then(Value::as_str).unwrap_or("academic").to_string();
    let blocks: Vec<Block> = a["blocks"]
        .as_array()?
        .iter()
        .filter_map(|b| {
            let r = &b["rect"];
            let rect = if let Some(v) = r.as_array() {
                [v.first()?.as_f64()?, v.get(1)?.as_f64()?, v.get(2)?.as_f64()?, v.get(3)?.as_f64()?]
            } else {
                [r["x"].as_f64()?, r["y"].as_f64()?, r["w"].as_f64()?, r["h"].as_f64()?]
            };
            Some(Block { role: b["role"].as_str().unwrap_or("").to_string(), rect })
        })
        .collect();
    Some(Arrangement { id, name, class, blocks })
}

/// All available arrangements (both `academic` and `presentation`): workspace `arrangements/*.json`
/// first (preserving user customizations), merged with built-in public templates for any missing IDs.
pub fn all_arrangements(ws: &sc_core::Workspace) -> Vec<Arrangement> {
    let mut out: Vec<Arrangement> = ws.arrangements().iter().filter_map(parse_arrangement).collect();
    let mut seen: BTreeSet<String> = out.iter().map(|a| a.id.clone()).collect();
    for raw in BUILTIN_ARRANGEMENT_JSON {
        if let Ok(v) = serde_json::from_str::<Value>(raw)
            && let Some(arr) = parse_arrangement(&v)
            && seen.insert(arr.id.clone())
        {
            out.push(arr);
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// The author's academic arrangements (`arrangements/*.json`, plus built-in academic defaults).
pub fn academic(ws: &sc_core::Workspace) -> Vec<Arrangement> {
    let mut out: Vec<Arrangement> = ws
        .arrangements()
        .iter()
        .filter_map(parse_arrangement)
        .filter(|a| a.class == "academic")
        .collect();
    if out.is_empty() {
        for raw in BUILTIN_ARRANGEMENT_JSON {
            if let Ok(v) = serde_json::from_str::<Value>(raw)
                && let Some(arr) = parse_arrangement(&v)
                && arr.class == "academic"
            {
                out.push(arr);
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, Default)]
struct Need {
    image: bool,
    table: bool,
    text: bool,
}

/// The arrangement whose blocks fit what the slide shows best (none: the base's content area).
fn pick<'a>(arrs: &'a [Arrangement], n: Need) -> Option<&'a Arrangement> {
    let score = |a: &Arrangement| {
        let has = |r: &str| a.blocks.iter().any(|b| b.role == r);
        let mut s = 0i32;
        let visual = n.image || n.table;
        if n.image {
            s += if has("image") { 4 } else { -4 };
        }
        if n.table {
            s += if has("table") { 4 } else if has("image") && !n.image { 2 } else { -3 };
        }
        if n.text {
            s += if has("text") { 3 } else { -3 };
        } else if has("text") && !visual {
            s -= 1;
        }
        if !visual && has("image") {
            s -= 3;
        }
        if !n.text && has("text") {
            s -= 1;
        }
        s += if has("title") { 1 } else { 0 };
        s
    };
    arrs.iter().filter(|a| a.blocks.iter().any(|b| b.role != "title")).max_by_key(|a| (score(a), -(a.blocks.len() as i32)))
}

struct Ctx<'a> {
    st: &'a StyleSystem,
    pandoc: &'a lore_math::Pandoc,
    macros: BTreeMap<String, String>,
    warnings: Vec<String>,
    deck_dir: PathBuf,
    /// LaTeX → OMML already converted (the same equation on several slides).
    omml: BTreeMap<(String, bool), Option<String>>,
}

impl Ctx<'_> {
    fn tag(&self, want: &[&str]) -> String {
        want.iter().find(|t| self.st.tag(t).is_some()).map(|t| t.to_string()).or_else(|| self.st.tag("body").map(|_| "body".to_string())).or_else(|| self.st.pack.tags.keys().next().cloned()).unwrap_or_else(|| "body".into())
    }
    fn look(&self, tag: &str, em: Option<&str>) -> Look {
        self.st.look(tag, em).unwrap_or_default()
    }
    fn color(&self, names: &[&str]) -> String {
        names.iter().find_map(|n| self.st.color(n)).unwrap_or_else(|| "000000".into())
    }
    fn run(&self, text: &str, tag: &str, em: Option<&str>) -> Run {
        let mut r = Run::text(text, tag, self.look(tag, em));
        r.em = em.map(String::from);
        r
    }
    fn para(&self, runs: Vec<Run>, tag: &str) -> Para {
        let mut p = Para::new(runs);
        p.end = Some(self.look(tag, None));
        p
    }

    fn expand(&self, latex: &str) -> String {
        expand_macros(latex, &self.macros)
    }

    fn omml(&mut self, latex: &str, display: bool, size: f64) -> Option<String> {
        let key = (latex.to_string(), display);
        if let Some(v) = self.omml.get(&key) {
            return v.clone();
        }
        let v = if self.pandoc.available() {
            match sc_core::latex_to_omml(self.pandoc, latex, display, size) {
                Ok(x) => Some(x),
                Err(e) => {
                    self.warnings.push(format!("方程式無法轉換（{}）：{e}", clip(latex, 40)));
                    None
                }
            }
        } else {
            None
        };
        self.omml.insert(key, v.clone());
        v
    }

    /// Text with `$…$` as native math runs (plain text when pandoc is missing).
    fn rich(&mut self, text: &str, tag: &str, em: Option<&str>) -> Vec<Run> {
        let mut out = vec![];
        let parts: Vec<&str> = text.split('$').collect();
        for (i, part) in parts.iter().enumerate() {
            if part.is_empty() {
                continue;
            }
            let math = i % 2 == 1 && i + 1 < parts.len();
            if !math {
                out.push(self.run(part, tag, em));
                continue;
            }
            let latex = self.expand(part);
            let size = self.look(tag, None).size;
            match self.omml(&latex, false, size) {
                Some(omml) => {
                    let mut look = self.look(tag, em);
                    look.font = "Cambria Math".into();
                    look.ea_font = "Cambria Math".into();
                    out.push(Run { kind: "math".into(), text: latex.clone(), tag: None, em: None, look, field: None, omml: Some(omml), latex: Some(latex), src: None, k: 0 });
                }
                // no OMML (pandoc missing): readable text, not LaTeX source
                None => out.push(self.run(&math_plain(part), tag, em)),
            }
        }
        out
    }
}

/// Inline LaTeX as plain text when it cannot become OMML: font and accent commands and
/// braces dropped, Greek letters and a few operators as characters, scripts as `_` / `^`
/// (`C_{\mathrm{enc}}` → `C_enc`).
pub fn math_plain(latex: &str) -> String {
    const SYM: &[(&str, &str)] = &[
        ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ε"), ("varepsilon", "ε"), ("theta", "θ"), ("lambda", "λ"), ("mu", "μ"),
        ("sigma", "σ"), ("phi", "φ"), ("varphi", "φ"), ("psi", "ψ"), ("omega", "ω"), ("pi", "π"), ("rho", "ρ"), ("tau", "τ"), ("eta", "η"), ("kappa", "κ"),
        ("Gamma", "Γ"), ("Delta", "Δ"), ("Theta", "Θ"), ("Lambda", "Λ"), ("Sigma", "Σ"), ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"), ("sim", "∼"),
        ("in", "∈"), ("leq", "≤"), ("geq", "≥"), ("neq", "≠"), ("approx", "≈"), ("times", "×"), ("cdot", "·"), ("sum", "Σ"), ("infty", "∞"), ("to", "→"),
        ("ell", "ℓ"), ("partial", "∂"), ("nabla", "∇"), ("prime", "′"), ("|", "‖"),
    ];
    let cs: Vec<char> = latex.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        i += 1;
        match c {
            '\\' => {
                let start = i;
                while i < cs.len() && cs[i].is_ascii_alphabetic() {
                    i += 1;
                }
                if i == start && i < cs.len() {
                    i += 1;
                }
                let name: String = cs[start..i].iter().collect();
                if let Some((_, u)) = SYM.iter().find(|(n, _)| *n == name) {
                    out.push_str(u);
                } else if matches!(name.as_str(), "quad" | "qquad" | "," | ";" | " ") {
                    out.push(' ');
                }
            }
            '{' | '}' => {}
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A caption for the slide: whole sentences up to `n` characters (the first sentence when
/// it alone is longer, cut at a word with `…`), never inside `$…$`.
pub fn caption_clip(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n {
        return s.to_string();
    }
    // sentence ends outside math
    let mut ends = vec![];
    let mut math = false;
    let cs: Vec<char> = s.chars().collect();
    for (i, &c) in cs.iter().enumerate() {
        if c == '$' {
            math = !math;
        } else if !math && c == '.' && cs.get(i + 1).is_none_or(|x| x.is_whitespace()) {
            ends.push(i + 1);
        }
    }
    if let Some(&e) = ends.iter().rev().find(|&&e| e <= n) {
        return cs[..e].iter().collect();
    }
    let mut cut: String = cs[..n].iter().collect();
    if let Some(sp) = cut.rfind(' ') {
        cut.truncate(sp);
    }
    if cut.matches('$').count() % 2 == 1 {
        let open = cut.rfind('$').unwrap_or(0);
        cut.truncate(open);
    }
    cut.trim_end().to_string() + "…"
}

/// Symbol keys (lore-notation canonical) an equation uses: its symbols and those in its
/// index scripts (`x` and `P` of `\mathbb{E}_{x\sim P}`), not the letters of a name
/// subscript (`r` of `\mathcal{L}_{rec}` is no symbol of the equation).
pub fn equation_keys(latex: &str) -> BTreeSet<String> {
    use lore_notation::math;
    fn walk(s: &math::Sym, out: &mut BTreeSet<String>) {
        out.insert(s.key());
        for u in &s.script_uses {
            walk(u, out);
        }
    }
    let idx: Vec<String> = math::DEFAULT_INDEX.iter().map(|s| s.to_string()).collect();
    let atoms = math::parse(&math::tokenize(latex, 0), &math::Options { index_letters: &idx });
    let mut syms = vec![];
    math::collect_syms(&atoms, &mut syms);
    let mut out = BTreeSet::new();
    for s in &syms {
        walk(s, &mut out);
    }
    out
}

/// The note lines under a slide's equations: each registry symbol the equations use, once,
/// in the deck's language — the author's meaning (`meaning`, the registry language) for a
/// Chinese deck, the English one for an English deck; a meaning only in the other language
/// is written `$x$：meaning`.
pub fn symbol_notes(symbols: &[super::source::SymbolNote], used: &BTreeSet<String>, lang: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    let zh = |t: &str| t.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
    for n in symbols {
        let key = lore_notation::math::canonical(&n.latex);
        if !used.contains(&key) || !seen.insert(key) {
            continue;
        }
        let (mine, en) = (n.meaning.as_deref().map(str::trim).filter(|m| !m.is_empty()), n.meaning_en.as_deref().map(str::trim).filter(|m| !m.is_empty()));
        let sym = n.latex.trim();
        let line = if lang == "en" {
            match en.or(mine.filter(|m| !zh(m))) {
                Some(m) => format!("where ${sym}$ denotes {m}"),
                None => format!("${sym}$: {}", mine.unwrap_or_default()),
            }
        } else {
            match mine.filter(|m| zh(m)) {
                Some(m) => format!("${sym}$ 為{m}"),
                None => format!("${sym}$：{}", mine.or(en).unwrap_or_default()),
            }
        };
        out.push(line);
    }
    out
}

/// The speaker notes with the slide's symbol lines ([`symbol_notes`]) as one more numbered
/// item at the end, one sentence a symbol (`where` dropped). Empty notes get an opening
/// sentence first, so the notes keep their shape (`plan::notes_shape_ok`).
pub fn notes_with_symbols(notes: &str, lines: &[String], lang: &str) -> String {
    if lines.is_empty() {
        return notes.to_string();
    }
    let en = lang == "en";
    let item: Vec<String> = lines
        .iter()
        .map(|l| {
            let l = l.trim();
            let l = if en { l.strip_prefix("where ").unwrap_or(l) } else { l };
            let ends = l.ends_with(['.', '。', '!', '?', '！', '？']);
            if ends { l.to_string() } else if en { format!("{l}.") } else { format!("{l}。") }
        })
        .collect();
    let item = item.join(if en { " " } else { "" });
    let num = regex::Regex::new(r"^\(?(\d{1,2})[.)、．]").unwrap();
    let last = notes.lines().filter_map(|l| num.captures(l.trim()).and_then(|c| c[1].parse::<u32>().ok())).max().unwrap_or(0);
    let notes = notes.trim_end();
    if notes.trim().is_empty() {
        let open = if en { "The symbols of the equation on this slide." } else { "這頁式子用到的符號。" };
        format!("{open}\n1. {item}")
    } else {
        format!("{notes}\n{}. {item}", last + 1)
    }
}

/// Registry macros (`\vx` → `\mathbf{x}`) expanded so pandoc and KaTeX read the equation;
/// the registry still recognises the expanded form (lore-notation matches LaTeX and macros).
pub fn expand_macros(latex: &str, macros: &BTreeMap<String, String>) -> String {
    let mut s = latex.to_string();
    for _ in 0..3 {
        let mut changed = false;
        let mut out = String::with_capacity(s.len());
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'\\' {
                let mut j = i + 1;
                while j < b.len() && b[j].is_ascii_alphabetic() {
                    j += 1;
                }
                if j > i + 1
                    && let Some(rep) = macros.get(&s[i..j]).or_else(|| macros.get(&s[i + 1..j]))
                {
                    out.push_str(rep);
                    changed = true;
                    i = j;
                    continue;
                }
                out.push_str(&s[i..j.max(i + 1)]);
                i = j.max(i + 1);
                continue;
            }
            let c = s[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
        s = out;
        if !changed {
            break;
        }
    }
    s
}

pub(crate) fn text_obj(name: &str, frame: Frame, body: TextBody, slot: Option<&str>) -> Object {
    Object {
        id: 0,
        name: name.into(),
        frame,
        hidden: false,
        ph: None,
        slot: slot.map(String::from),
        kind: Kind::Text(SpObj { geom: Geom::preset("rect"), fill: Paint::None, line: None, text: Some(body), equation: false }),
        src: None,
    }
}

fn body(paras: Vec<Para>, anchor: &str) -> TextBody {
    TextBody { insets: [0, 0, 0, 0], anchor: anchor.into(), wrap: true, autofit: "none".into(), paras, ..Default::default() }
}

/// The neutral timeline style a chain of years is drawn in. The author's own styles in
/// `<workspace>/flow/timelines/` or the shared private folder replace it when one has this id.
const TIMELINE_STYLE: &str = "line-below";

const MONTHS: [(&str, &str); 12] = [("jan", "january"), ("feb", "february"), ("mar", "march"), ("apr", "april"), ("may", "may"), ("jun", "june"), ("jul", "july"), ("aug", "august"), ("sep", "september"), ("oct", "october"), ("nov", "november"), ("dec", "december")];

/// `s` starts with a year of four digits 1900..=2100 that no digit follows.
fn year_at(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    if b.len() < 4 || !b[..4].iter().all(u8::is_ascii_digit) || b.get(4).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let y: u32 = s[..4].parse().ok()?;
    (1900..=2100).contains(&y).then_some(4)
}

/// `/NN` or `-NN` (a number 1..=max) at the start of `t`, no digit after it.
fn two_digits_after_slash(t: &str, max: u32) -> bool {
    let tb = t.as_bytes();
    tb.len() >= 3
        && (tb[0] == b'/' || tb[0] == b'-')
        && tb[1].is_ascii_digit()
        && tb[2].is_ascii_digit()
        && !tb.get(3).is_some_and(u8::is_ascii_digit)
        && (1..=max).contains(&t[1..3].parse::<u32>().unwrap_or(0))
}

/// The length of the time/stage prefix at the start of `s`, or None.
/// Matches years (`[Mon[.] ]YYYY[s][ ?[-–] ?YYYY[s]]`), quarters (`Q1`–`Q4`), timepoints (`T1`–`T9`),
/// phases (`Phase 1`, `Stage 1`, `Step 1`, `M1–M3`), and Chinese phases (`第一階段`, `第1階段`, `階段一`).
fn time_len(s: &str) -> Option<usize> {
    for pfx in ["第一階段", "第二階段", "第三階段", "第四階段", "第五階段", "第六階段", "階段一", "階段二", "階段三", "階段四", "階段五", "階段六"] {
        if s.starts_with(pfx) {
            return boundary(s, pfx.len());
        }
    }
    if let Some(rest) = s.strip_prefix('第') {
        let digits: usize = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits >= 1 && rest[digits..].starts_with("階段") {
            let end = '第'.len_utf8() + digits + "階段".len();
            return boundary(s, end);
        }
    }
    let b = s.as_bytes();
    if b.len() >= 2 && matches!(b[0], b'Q' | b'q' | b'T' | b't' | b'M' | b'm') && b[1].is_ascii_digit() {
        let mut end = 2;
        while b.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        let tail = &s[end..];
        for sep in ["-", "–", "—", "→", "~"] {
            if let Some(after) = tail.strip_prefix(sep) {
                let ab = after.as_bytes();
                let mut k = 0;
                if ab.first().is_some_and(|c| matches!(c, b'Q' | b'q' | b'T' | b't' | b'M' | b'm')) {
                    k += 1;
                }
                let d0 = k;
                while ab.get(k).is_some_and(u8::is_ascii_digit) {
                    k += 1;
                }
                if k > d0 {
                    end += sep.len() + k;
                    break;
                }
            }
        }
        if let Some(ok) = boundary(s, end) {
            return Some(ok);
        }
    }
    for kw in ["Phase ", "Stage ", "Step ", "Month ", "Week ", "Year ", "phase ", "stage ", "step ", "month ", "week ", "year "] {
        if let Some(rest) = s.strip_prefix(kw) {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits >= 1 {
                if let Some(ok) = boundary(s, kw.len() + digits) {
                    return Some(ok);
                }
            }
        }
    }
    let mut at = 0;
    // a month name before the year: "Mar 2021", "Sept. 2021"
    let word: String = s.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    if !word.is_empty() {
        let w = word.to_ascii_lowercase();
        if !MONTHS.iter().any(|(a, full)| w == *a || w == *full) && w != "sept" {
            return None;
        }
        let rest = &s[word.len()..];
        let rest2 = rest.strip_prefix('.').unwrap_or(rest);
        let sp = rest2.len() - rest2.trim_start().len();
        if sp == 0 {
            return None;
        }
        at = word.len() + (rest.len() - rest2.len()) + sp;
    }
    let mut end = at + year_at(&s[at..])?;
    if word.is_empty() && two_digits_after_slash(&s[end..], 12) {
        end += 3;
        if two_digits_after_slash(&s[end..], 31) {
            end += 3;
        }
        return boundary(s, end);
    }
    if s[end..].starts_with('s') {
        end += 1;
    }
    // a range 2019–2021 (spaces around the dash allowed when a year follows)
    let t = s[end..].trim_start();
    if let Some(r) = t.strip_prefix(['-', '–']) {
        let r2 = r.trim_start();
        if let Some(n) = year_at(r2) {
            let mut stop = s.len() - r2.len() + n;
            if s[stop..].starts_with('s') {
                stop += 1;
            }
            return boundary(s, stop);
        }
    }
    boundary(s, end)
}

fn boundary(s: &str, end: usize) -> Option<usize> {
    match s[end..].chars().next() {
        None => Some(end),
        Some(c) if c.is_whitespace() || ":：-–—,，".contains(c) => Some(end),
        _ => None,
    }
}

/// The chain as a timeline: every label starts with a time and at least two do. (time, title)
/// per label in order; the separators after the time are dropped. Anything else is None.
fn as_timeline(labels: &[String]) -> Option<Vec<(String, String)>> {
    if labels.len() < 2 {
        return None;
    }
    labels
        .iter()
        .map(|l| {
            let l = l.trim();
            let n = time_len(l)?;
            let title = l[n..].trim_start_matches(|c: char| c.is_whitespace() || ":：-–—,，".contains(c)).trim();
            Some((l[..n].to_string(), title.to_string()))
        })
        .collect()
}

/// Render a planner-supplied `lore-flow` DSL flowchart with harmonious auto-assigned colors.
fn diagram_picture(cx: &mut Ctx, ws: &sc_core::Workspace, dsl: &str) -> Result<Object, String> {
    let graph = lore_flow::dsl::parse(dsl).map_err(|e| e.to_string())?;
    let pal = lore_flow::figure::PALETTE;
    let mut types = Vec::new();
    let mut nodes = serde_json::Map::new();
    let multi = graph.panels.len() > 1;
    let panel_idx = |pid: &str| graph.panels.iter().position(|p| p.id == pid).unwrap_or(0);
    for (i, n) in graph.nodes.iter().enumerate() {
        let ci = if multi { panel_idx(&n.panel) % pal.len() } else { (i + 1) % pal.len() };
        let tid = format!("t{}", i + 1);
        types.push(serde_json::json!({ "id": tid, "label": "", "fill": pal[ci].1, "line": pal[ci].2 }));
        nodes.insert(n.id.clone(), serde_json::Value::String(tid));
    }
    let spec = lore_flow::figure::FlowSpec::from_value(serde_json::json!({
        "lore_flow": 1,
        "dsl": dsl,
        "types": types,
        "nodes": nodes,
        "legend": { "show": "off" }
    }))?;
    let mut pic = render_spec(cx, ws, &spec)?;
    if graph.panels.len() == 1 && graph.panels[0].title.trim().is_empty() {
        strip_outer_panel_border(&mut pic);
    }
    Ok(pic)
}

/// Remove the heavy outer black border on an untitled single-panel chain/diagram.
fn strip_outer_panel_border(o: &mut Object) {
    if let Kind::Group(g) = &mut o.kind {
        for c in &mut g.children {
            if c.name.contains("/panel:")
                && let Kind::Shape(sp) = &mut c.kind
                && sp.text.is_none()
            {
                sp.line = None;
            }
        }
    }
}

/// A chain drawn by lore-flow as one picture: a timeline when every label starts with a time/stage,
/// else boxes joined by arrows. A group of native shapes that keeps its spec, so 編輯流程圖
/// reopens it in the flow editor.
fn flow_picture(cx: &mut Ctx, ws: &sc_core::Workspace, labels: &[String]) -> Result<Object, String> {
    if let Some(points) = as_timeline(labels) {
        let points = points.into_iter().map(|(time, title)| lore_flow::timeline::Point { time, title, ..Default::default() }).collect();
        let spec = lore_flow::figure::FlowSpec { timeline: Some(lore_flow::timeline::TimelineSpec { style: TIMELINE_STYLE.into(), points, ..Default::default() }), ..Default::default() };
        match render_spec(cx, ws, &spec) {
            Ok(p) => return Ok(p),
            Err(e) => cx.warnings.push(format!("時間軸畫不出來（{e}），改畫方框與箭頭")),
        }
    }
    let esc = |s: &str| s.replace('"', "'").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut dsl = String::from("fig chain\npanel a \"\" dir=right\n");
    for (i, l) in labels.iter().enumerate() {
        dsl += &format!("  n{}: box \"{}\"\n", i + 1, esc(l));
    }
    dsl += &format!("  {}\nend\n", (1..=labels.len()).map(|i| format!("n{i}")).collect::<Vec<_>>().join(" -> "));
    let pal = lore_flow::figure::PALETTE;
    let n = labels.len();
    let pick = |i: usize| if i + 1 == n { 0 } else { 1 + i % 6 };
    let types: Vec<serde_json::Value> = (0..n).map(|i| serde_json::json!({ "id": format!("t{}", i + 1), "label": "", "fill": pal[pick(i)].1, "line": pal[pick(i)].2 })).collect();
    let nodes: serde_json::Map<String, serde_json::Value> = (0..n).map(|i| (format!("n{}", i + 1), serde_json::Value::String(format!("t{}", i + 1)))).collect();
    let spec = lore_flow::figure::FlowSpec::from_value(serde_json::json!({ "lore_flow": 1, "dsl": dsl, "types": types, "nodes": nodes, "legend": { "show": "off" } }))?;
    let mut pic = render_spec(cx, ws, &spec)?;
    strip_outer_panel_border(&mut pic);
    Ok(pic)
}

/// Is `hex` a light colour (text for a dark ground)?
fn light(hex: &str) -> bool {
    let c = |i: usize| hex.trim_start_matches('#').get(i..i + 2).and_then(|x| u32::from_str_radix(x, 16).ok()).unwrap_or(0);
    c(0) * 299 + c(2) * 587 + c(4) * 114 > 150_000
}

/// A card's ground: corners small enough that its text stays inside.
fn card_geom() -> Geom {
    let mut g = Geom::preset("roundRect");
    g.adj.insert("adj".into(), 3000.0);
    g
}

/// Render 2–4 structured `[heading, detail]` cards side-by-side with colored top accent strips.
fn cards_objects(cx: &mut Ctx, frame: &Frame, cards: &[Vec<String>], tag: &str) -> Vec<Object> {
    const CARD_PALETTE: [(&str, &str, &str); 4] = [
        ("F2F7FC", "2F6DB0", "D5E5F5"),
        ("F2F9F4", "2E7D4F", "D4EBDC"),
        ("FDF6EE", "C26A10", "F3DEC7"),
        ("F9F3FA", "8A3B8F", "E8D5EC"),
    ];
    let n = cards.len().clamp(1, 4) as i64;
    let gap = frame.w / 45;
    let cw = (frame.w - gap * (n - 1)) / n;
    let bar_h = 54_000i64;
    let mut out = Vec::new();
    let base_look = cx.look(tag, None);
    let mut head_look = base_look.clone();
    head_look.bold = true;
    head_look.size = (base_look.size + 1.0).min(16.0);
    for (i, item) in cards.iter().take(4).enumerate() {
        let (bg, accent, border) = CARD_PALETTE[i % CARD_PALETTE.len()];
        let x = frame.x + (i as i64) * (cw + gap);
        out.push(Object {
            id: 0,
            name: format!("card-bg-{}", i + 1),
            frame: Frame::new(x, frame.y, cw, frame.h),
            hidden: false,
            ph: None,
            slot: None,
            kind: Kind::Shape(SpObj {
                geom: card_geom(),
                fill: Paint::Solid { color: bg.into(), alpha: 1.0 },
                line: Some(Stroke::new(border, 1.0)),
                text: None,
                equation: false,
            }),
            src: None,
        });
        out.push(Object {
            id: 0,
            name: format!("card-bar-{}", i + 1),
            frame: Frame::new(x + 20_000, frame.y, cw - 40_000, bar_h),
            hidden: false,
            ph: None,
            slot: None,
            kind: Kind::Shape(SpObj {
                geom: Geom::preset("rect"),
                fill: Paint::Solid { color: accent.into(), alpha: 1.0 },
                line: None,
                text: None,
                equation: false,
            }),
            src: None,
        });
        let heading = item.first().map(String::as_str).unwrap_or("");
        let detail = item.get(1).map(String::as_str).unwrap_or("");
        let mut h_look = head_look.clone();
        h_look.color = accent.into();
        let mut hp = Para::new(vec![Run::text(heading, tag, h_look.clone())]);
        hp.end = Some(h_look);
        hp.after_pt = Some(8.0);
        let runs = cx.rich(detail, tag, None);
        let mut dp = cx.para(runs, tag);
        dp.line = Some(1.22);
        let pad = 110_000i64;
        let tb = TextBody { insets: [pad, pad, pad, pad], anchor: "t".into(), wrap: true, autofit: "none".into(), paras: vec![hp, dp], ..Default::default() };
        out.push(text_obj(&format!("card-{}", i + 1), Frame::new(x, frame.y + bar_h + 20_000, cw, (frame.h - bar_h - 20_000).max(100_000)), tb, None));
    }
    out
}

/// Render a two-column comparison (`[[left_title, pt1, ...], [right_title, pt1, ...]]`) as
/// side-by-side contrasted panels (neutral left vs. accent-highlighted right).
fn compare_objects(cx: &mut Ctx, frame: &Frame, cols: &[Vec<String>], tag: &str) -> Vec<Object> {
    if cols.len() != 2 {
        return vec![];
    }
    let gap = frame.w / 32;
    let cw = (frame.w - gap) / 2;
    let hdr_h = 400_000i64;
    let styles: [(&str, &str, &str, &str); 2] = [
        ("F4F5F7", "5A6577", "D8DDE6", "FFFFFF"),
        ("EEF6FA", "1B5E7A", "BDD9E8", "FFFFFF"),
    ];
    let mut out = Vec::new();
    let base_look = cx.look(tag, None);
    for (i, col) in cols.iter().enumerate() {
        let (bg, hdr_bg, border, hdr_fg) = styles[i];
        let x = frame.x + (i as i64) * (cw + gap);
        out.push(Object {
            id: 0,
            name: format!("compare-bg-{}", i + 1),
            frame: Frame::new(x, frame.y, cw, frame.h),
            hidden: false,
            ph: None,
            slot: None,
            kind: Kind::Shape(SpObj {
                geom: card_geom(),
                fill: Paint::Solid { color: bg.into(), alpha: 1.0 },
                line: Some(Stroke::new(border, 1.0)),
                text: None,
                equation: false,
            }),
            src: None,
        });
        let header = col.first().map(String::as_str).unwrap_or("");
        let mut hl = base_look.clone();
        hl.bold = true;
        hl.size = (base_look.size + 1.5).min(16.5);
        hl.color = hdr_fg.into();
        let mut hp = Para::new(vec![Run::text(header, tag, hl.clone())]);
        hp.align = "l".into();
        hp.end = Some(hl);
        let htb = TextBody { insets: [120_000, 40_000, 120_000, 40_000], anchor: "ctr".into(), wrap: true, autofit: "none".into(), paras: vec![hp], ..Default::default() };
        out.push(Object {
            id: 0,
            name: format!("compare-hdr-{}", i + 1),
            frame: Frame::new(x, frame.y, cw, hdr_h),
            hidden: false,
            ph: None,
            slot: None,
            kind: Kind::Shape(SpObj {
                geom: Geom::preset("rect"),
                fill: Paint::Solid { color: hdr_bg.into(), alpha: 1.0 },
                line: None,
                text: Some(htb),
                equation: false,
            }),
            src: None,
        });
        let mut paras = Vec::new();
        for pt in col.iter().skip(1) {
            let runs = cx.rich(pt, tag, None);
            let mut p = cx.para(runs, tag);
            p.bullet = Bullet::Char { ch: "•".into() };
            p.mar_l = 210_000;
            p.indent = -210_000;
            p.after_pt = Some(7.0);
            p.line = Some(1.18);
            paras.push(p);
        }
        let pad = 120_000i64;
        let tb = TextBody { insets: [pad, pad, pad, pad], anchor: "t".into(), wrap: true, autofit: "none".into(), paras, ..Default::default() };
        out.push(text_obj(&format!("compare-body-{}", i + 1), Frame::new(x, frame.y + hdr_h + 20_000, cw, (frame.h - hdr_h - 20_000).max(100_000)), tb, None));
    }
    out
}

/// Draw `spec` with the workspace's flow folder as the catalogue, in the deck's fonts.
fn render_spec(cx: &Ctx, ws: &sc_core::Workspace, spec: &lore_flow::figure::FlowSpec) -> Result<Object, String> {
    let dir = ws.root.join("flow");
    let cat = lore_flow::figure::Catalogue::load_all(&[dir.as_path()]);
    let math = lore_flow::PandocMath::new(cx.pandoc.clone());
    let frame = spec.frame_rect();
    // the children's ids sit far above the slide's own (the group itself is numbered with the rest)
    let (fig, g) = lore_flow::figure::render(spec, &cat, None, &math, lore_flow::Rect::new(0.0, 0.0, frame.w, frame.h), 5000)?;
    let mut picture = lore_flow::figure::as_picture(&fig, &g.fig, spec, fig.built.next_id);
    // the labels in the deck's own fonts (one font across the deck), the figure's sizes kept
    let like = cx.look(&cx.tag(&["body"]), None);
    deck_fonts(&mut picture, &like);
    Ok(picture)
}

/// Every text run of `o` (and of what it groups) in `like`'s fonts; math keeps its own.
fn deck_fonts(o: &mut Object, like: &Look) {
    match &mut o.kind {
        Kind::Group(g) => g.children.iter_mut().for_each(|c| deck_fonts(c, like)),
        Kind::Text(sp) | Kind::Shape(sp) => {
            for r in sp.text.iter_mut().flat_map(|t| t.paras.iter_mut()).flat_map(|p| p.runs.iter_mut()).filter(|r| r.kind != "math") {
                r.look.font = like.font.clone();
                r.look.ea_font = like.ea_font.clone();
            }
        }
        _ => {}
    }
}

/// The height of lines set under a figure, with room for inline math (taller than a text
/// line): what the layout keeps free so the conclusion below never overlaps them.
fn under_h(b: &TextBody, w: i64) -> i64 {
    text_h(b, w) * 125 / 100
}

/// The prefix of an empty picture slot's name that carries a suggestion (the editor shows it).
pub const SUGGEST_PREFIX: &str = "建議放：";

/// An empty picture slot (`Object::is_empty_slot`: dashed in the editor, left out of shows,
/// PDF and PPTX) named after the picture the plan suggests for it.
fn suggest_slot(frame: Frame, suggest: &str, lang: &str) -> Object {
    let what = suggest.trim();
    let what = if !what.is_empty() { what } else if lang == "en" { "a picture for this slide" } else { "這一頁的圖" };
    Object {
        id: 0,
        name: format!("{SUGGEST_PREFIX}{what}"),
        frame,
        hidden: false,
        ph: None,
        slot: Some("image-1".into()),
        kind: Kind::Shape(SpObj { geom: Geom::preset("rect"), fill: Paint::None, line: None, text: None, equation: false }),
        src: None,
    }
}

fn pic(name: &str, frame: Frame, asset: &str, crop: Crop, alpha: f64, slot: Option<&str>) -> Object {
    Object {
        id: 0,
        name: name.into(),
        frame,
        hidden: false,
        ph: None,
        slot: slot.map(String::from),
        kind: Kind::Picture(PicObj { asset: asset.into(), crop, alpha, line: None, clip: "rect".into(), masks: vec![], effects: vec![] }),
        src: None,
    }
}

/// The names of what the paired layouts add (the tests and `liveeq` find them by name).
pub const PART_PICTURE: &str = "圖的一段";
pub const TRAINED_PICTURE: &str = "訓練的段落";
pub const PAIR_TEXT: &str = "內文";
pub const PAIR_EQUATION: &str = "配對方程式";

/// The asset of a figure's picture, stored once per deck.
fn asset_of(assets: &mut BTreeMap<String, String>, cx: &Ctx, img: &super::source::Fig) -> Result<String, String> {
    if let Some(a) = assets.get(&img.id) {
        return Ok(a.clone());
    }
    let im = img.image.as_ref().ok_or("no picture")?;
    let a = sc_core::store_asset(&cx.deck_dir, &im.bytes, &im.ext).map_err(|e| e.to_string())?;
    assets.insert(img.id.clone(), a.clone());
    Ok(a)
}

/// A figure at `pframe` with only `spans` of it clear (fractions along the cut axis): the
/// whole picture at the style's ghost alpha, each span laid back over it as it is. The
/// walk-through of the main figure and the training slide draw with it.
fn ghosted(asset: &str, pframe: &Frame, along_x: bool, spans: &[(f64, f64)], ghost: f64, names: &[String]) -> Vec<Object> {
    let mut out = vec![pic("架構圖", pframe.clone(), asset, Crop::default(), ghost, Some("image-1"))];
    for (k, (a, b)) in spans.iter().copied().enumerate() {
        let vis = if along_x { [a, 0.0, b, 1.0] } else { [0.0, a, 1.0, b] };
        out.push(clear_piece(asset, pframe, vis, Crop::default(), names.get(k).map(String::as_str).unwrap_or("段")));
    }
    out
}

/// The clear piece laid over a faint picture at `pframe` (shown with crop `base`): the region
/// `vis` = `[x0, y0, x1, y1]` (fractions of the picture as shown) at full alpha, cropped from the
/// same asset. [`ghosted`] draws its spans with it; 改頁's `highlight_crop` its box.
pub(crate) fn clear_piece(asset: &str, pframe: &Frame, vis: [f64; 4], base: Crop, name: &str) -> Object {
    let (pw, ph) = (pframe.w, pframe.h);
    let [x0, y0, x1, y1] = vis;
    let sub = Frame::new(pframe.x + (pw as f64 * x0) as i64, pframe.y + (ph as f64 * y0) as i64, (pw as f64 * (x1 - x0)) as i64, (ph as f64 * (y1 - y0)) as i64);
    let (sw, sh) = (1.0 - base.l - base.r, 1.0 - base.t - base.b);
    let crop = Crop { l: base.l + x0 * sw, t: base.t + y0 * sh, r: 1.0 - (base.l + x1 * sw), b: 1.0 - (base.t + y1 * sh) };
    pic(name, sub, asset, crop, 1.0, None)
}

/// A rough width (EMU) of a display equation at `size` pt, to decide whether two fit side
/// by side: its glyphs counted (a command is one glyph, font and layout commands none, an
/// operator name its letters), scripts smaller, a fraction as wide as the wider of its
/// parts, the limits of a sum above and below it (no width).
pub fn math_w(latex: &str, size: f64) -> i64 {
    let cs: Vec<char> = latex.chars().collect();
    let mut i = 0;
    (seq_w(&cs, &mut i, false) * 0.62 * size * 12_700.0) as i64
}

/// One `{…}` group or one token at `i`, in glyphs.
fn atom_w(cs: &[char], i: &mut usize) -> f64 {
    while *i < cs.len() && cs[*i].is_whitespace() {
        *i += 1;
    }
    if *i >= cs.len() {
        return 0.0;
    }
    if cs[*i] == '{' {
        *i += 1;
        return seq_w(cs, i, true);
    }
    if cs[*i] == '\\' {
        return command_w(cs, i).0;
    }
    *i += 1;
    1.0
}

/// The command at `i` (a backslash): its glyphs, and whether its scripts are limits.
fn command_w(cs: &[char], i: &mut usize) -> (f64, bool) {
    const NONE: &[&str] = &["mathbf", "mathcal", "mathrm", "mathbb", "mathit", "boldsymbol", "bm", "hat", "bar", "tilde", "vec", "left", "right", "text", "operatorname", "limits", "displaystyle", "begin", "end"];
    const WORDS: &[&str] = &["exp", "log", "max", "min", "sin", "cos", "tan", "arg", "lim", "det", "softmax", "argmax", "argmin"];
    *i += 1;
    let start = *i;
    while *i < cs.len() && cs[*i].is_ascii_alphabetic() {
        *i += 1;
    }
    if *i == start {
        *i = (*i + 1).min(cs.len());
        return (0.3, false);
    }
    let name: String = cs[start..*i].iter().collect();
    match name.as_str() {
        "frac" | "dfrac" | "tfrac" => {
            let (a, b) = (atom_w(cs, i), atom_w(cs, i));
            (a.max(b) + 0.4, false)
        }
        "sum" | "prod" => (1.8, true),
        "int" => (1.2, false),
        "quad" | "qquad" => (2.0, false),
        n if WORDS.contains(&n) => (n.len() as f64 * 0.9, matches!(n, "max" | "min" | "lim" | "argmax" | "argmin")),
        n if NONE.contains(&n) => (0.0, false),
        _ => (1.0, false),
    }
}

/// A run of tokens up to the closing brace (`group`) or the end, in glyphs.
fn seq_w(cs: &[char], i: &mut usize, group: bool) -> f64 {
    let mut n = 0.0;
    let mut limits = false;
    while *i < cs.len() {
        match cs[*i] {
            '}' => {
                *i += 1;
                if group {
                    break;
                }
            }
            '{' => {
                *i += 1;
                n += seq_w(cs, i, true);
                limits = false;
            }
            '_' | '^' => {
                *i += 1;
                let w = atom_w(cs, i) * 0.7;
                if !limits {
                    n += w;
                }
            }
            '\\' => {
                let (w, l) = command_w(cs, i);
                n += w;
                limits = l;
            }
            c => {
                *i += 1;
                if c.is_whitespace() || c == '&' {
                    continue;
                }
                n += if matches!(c, '=' | '+' | '-') { 2.0 } else { 1.0 };
                limits = false;
            }
        }
    }
    n
}

/// Fit `iw × ih` inside `f` (contain, centred across, at the top).
pub(crate) fn contain(f: &Frame, iw: u32, ih: u32) -> Frame {
    let (iw, ih) = (iw.max(1) as f64, ih.max(1) as f64);
    let s = (f.w as f64 / iw).min(f.h as f64 / ih);
    let (w, h) = ((iw * s) as i64, (ih * s) as i64);
    Frame::new(f.x + (f.w - w) / 2, f.y, w, h)
}

/// Fit `iw × ih` inside `f` (contain, centered both horizontally and vertically, zero cropping).
pub(crate) fn contain_centered(f: &Frame, iw: u32, ih: u32) -> Frame {
    let (iw, ih) = (iw.max(1) as f64, ih.max(1) as f64);
    let s = (f.w as f64 / iw).min(f.h as f64 / ih);
    let (w, h) = ((iw * s) as i64, (ih * s) as i64);
    Frame::new(f.x + (f.w - w) / 2, f.y + (f.h - h) / 2, w, h)
}

/// Compute concrete EMU frames for each block of an arrangement.
/// When `has_takeaway == false` and the arrangement defines an optional `takeaway` block,
/// the takeaway block is omitted and its vertical space is automatically reclaimed by the
/// primary content blocks (`image`, `text`, `cards`, `table`) above it!
pub(crate) fn layout_frames(arr: &Arrangement, w: i64, h: i64, has_takeaway: bool) -> Vec<(String, Frame)> {
    let mut rects: Vec<(String, [f64; 4])> = arr.blocks.iter().map(|b| (b.role.clone(), b.rect)).collect();
    if !has_takeaway
        && let Some(ti) = rects.iter().position(|(r, _)| r == "takeaway")
    {
        let (_, tk) = rects.remove(ti);
        let reclaim_bottom = tk[1] + tk[3];
        let content_idxs: Vec<usize> = rects
            .iter()
            .enumerate()
            .filter(|(_, (r, rc))| matches!(r.as_str(), "image" | "text" | "cards" | "table") && rc[1] + rc[3] <= tk[1] + 0.02)
            .map(|(i, _)| i)
            .collect();
        if !content_idxs.is_empty() {
            let max_bottom = content_idxs.iter().map(|&i| rects[i].1[1] + rects[i].1[3]).fold(0.0f64, f64::max);
            let delta = (reclaim_bottom - max_bottom).max(0.0);
            // Detect stacked multi-tier content blocks (like 07-three-tier: upper image + lower text).
            let min_top = content_idxs.iter().map(|&i| rects[i].1[1]).fold(1.0f64, f64::min);
            let stacked = content_idxs.iter().any(|&i| rects[i].1[1] > min_top + 0.12);
            if stacked && delta > 0.0 {
                let upper_gain = delta * 0.65;
                for &i in &content_idxs {
                    let rc = &mut rects[i].1;
                    if rc[1] <= min_top + 0.12 {
                        rc[3] += upper_gain;
                    } else {
                        rc[1] += upper_gain;
                        rc[3] = (reclaim_bottom - rc[1]).max(rc[3]);
                    }
                }
            } else {
                for &i in &content_idxs {
                    let rc = &mut rects[i].1;
                    rc[3] = (reclaim_bottom - rc[1]).max(rc[3]);
                }
            }
        }
    }
    rects
        .into_iter()
        .map(|(role, rc)| {
            let x = (rc[0] * w as f64).round() as i64;
            let y = (rc[1] * h as f64).round() as i64;
            let bw = (rc[2] * w as f64).round().max(1.0) as i64;
            let bh = (rc[3] * h as f64).round().max(1.0) as i64;
            (role, Frame::new(x, y, bw, bh))
        })
        .collect()
}

/// Convert concise bullets into `[heading, detail]` card pairs when a slide switches to `09-three-cards`.
fn bullets_to_cards(bullets: &[String]) -> Vec<Vec<String>> {
    bullets
        .iter()
        .take(4)
        .enumerate()
        .map(|(i, b)| {
            for sep in ["：", ": ", " — ", " - "] {
                if let Some((head, rest)) = b.split_once(sep)
                    && !head.trim().is_empty()
                    && !rest.trim().is_empty()
                {
                    return vec![head.trim().to_string(), rest.trim().to_string()];
                }
            }
            vec![format!("重點 {}", i + 1), b.trim().to_string()]
        })
        .collect()
}

/// Render a slide strictly from its chosen catalog `Arrangement`, with optional takeaway
/// space reclamation, aspect-ratio-preserving GIF/image contain fit, and generous typography.
#[allow(clippy::too_many_arguments)]
fn build_from_arrangement(
    arr: &Arrangement,
    ps: &super::plan::PlanSlide,
    image: Option<&super::source::Fig>,
    table_grid: Option<&Vec<Vec<String>>>,
    kv: bool,
    cx: &mut Ctx,
    ws: &sc_core::Workspace,
    pf: &PageFrames,
    assets: &mut BTreeMap<String, String>,
    objs: &mut Vec<Object>,
    extra: &mut Vec<Object>,
    w: i64,
    h: i64,
    lang: &str,
) -> Result<(), String> {
    let has_takeaway = !ps.takeaway.trim().is_empty();
    let frames = layout_frames(arr, w, h, has_takeaway);
    let is_divider = arr.id == "08-section-divider" || arr.blocks.iter().any(|b| b.role == "title" && b.rect[1] > 0.25);

    for (role, frame) in frames {
        match role.as_str() {
            "title" => {
                if is_divider {
                    let tag = cx.tag(&["cover-title", "title"]);
                    let mut p = cx.para(vec![cx.run(&ps.title, &tag, None)], &tag);
                    p.align = "l".into();
                    let tb = TextBody { insets: [0, 0, 0, 0], anchor: "b".into(), wrap: true, autofit: "none".into(), paras: vec![p], ..Default::default() };
                    if let Some(o) = objs.iter_mut().find(|o| o.slot.as_deref() == Some("title") || matches!(o.ph.as_deref(), Some("title") | Some("ctrTitle"))) {
                        o.frame = frame.clone();
                        if let Some(sp) = o.kind.sp_mut() {
                            sp.text = Some(tb);
                        }
                    } else {
                        extra.push(text_obj("Title", frame.clone(), tb, Some("title")));
                    }
                    // Clean accent divider rule right beneath section title
                    let accent = cx.color(&["accent", "primary", "black"]);
                    extra.push(Object {
                        id: 0,
                        name: "divider-accent".into(),
                        frame: Frame::new(frame.x, frame.y + frame.h + h / 70, w / 9, 36_000),
                        hidden: false,
                        ph: None,
                        slot: None,
                        kind: Kind::Shape(SpObj {
                            geom: Geom::preset("rect"),
                            fill: Paint::Solid { color: accent, alpha: 1.0 },
                            line: None,
                            text: None,
                            equation: false,
                        }),
                        src: None,
                    });
                } else {
                    let title_tag = cx.tag(&["title"]);
                    fill_title(objs, cx, &ps.title, &title_tag, frame);
                }
            }
            "subtitle" => {
                let sub_text = if !ps.caption.trim().is_empty() {
                    ps.caption.trim().to_string()
                } else if let Some(b) = ps.bullets.first().filter(|b| !b.trim().is_empty()) {
                    b.trim().to_string()
                } else {
                    ps.focal.trim().to_string()
                };
                if !sub_text.is_empty() {
                    let tag = cx.tag(&["subtitle", "body"]);
                    let runs = cx.rich(&sub_text, &tag, None);
                    let mut p = cx.para(runs, &tag);
                    p.line = Some(1.35);
                    let tb = TextBody { insets: [0, 30_000, 0, 0], anchor: "t".into(), wrap: true, autofit: "none".into(), paras: vec![p], ..Default::default() };
                    extra.push(text_obj("副標題", frame, tb, Some("subtitle")));
                }
            }
            "image" => {
                if let Some(img) = image {
                    let im = img.image.as_ref().unwrap();
                    let asset = asset_of(assets, cx, img)?;
                    let cap_text = ps.caption.trim();
                    if !cap_text.is_empty() {
                        let cap_tag = cx.tag(&["caption", "label", "body"]);
                        let runs = cx.rich(cap_text, &cap_tag, None);
                        let mut cp = cx.para(runs, &cap_tag);
                        cp.align = "ctr".into();
                        let cap_body = body(vec![cp], "t");
                        let cap_h = text_h(&cap_body, frame.w).min(frame.h / 5);
                        let img_box = Frame::new(frame.x, frame.y, frame.w, (frame.h - cap_h - h / 100).max(frame.h * 3 / 4));
                        let pframe = contain_centered(&img_box, im.w, im.h);
                        let cap_y = pframe.y + pframe.h + h / 120;
                        extra.push(pic("主圖", pframe, &asset, Crop::default(), 1.0, Some("image-1")));
                        extra.push(text_obj("圖說", Frame::new(frame.x, cap_y, frame.w, cap_h), cap_body, Some("caption-1")));
                    } else {
                        let pframe = contain_centered(&frame, im.w, im.h);
                        extra.push(pic("主圖", pframe, &asset, Crop::default(), 1.0, Some("image-1")));
                    }
                } else if !ps.diagram.trim().is_empty() {
                    match diagram_picture(cx, ws, &ps.diagram) {
                        Ok(picture) => {
                            let aspect = picture.frame.w.max(1) as f64 / picture.frame.h.max(1) as f64;
                            let pw = frame.w.min((frame.h as f64 * aspect) as i64);
                            let ph = (pw as f64 / aspect) as i64;
                            let o = lore_canvas::geom::scaled_to(&picture, frame.x + (frame.w - pw) / 2, frame.y + (frame.h - ph) / 2, pw);
                            extra.push(o);
                        }
                        Err(e) => {
                            cx.warnings.push(format!("「{}」的架構流程圖畫不出來（{e}）", clip(&ps.title, 30)));
                            extra.push(suggest_slot(frame, &ps.suggest, lang));
                        }
                    }
                } else if ps.compare.len() == 2 {
                    let tag = cx.tag(&["body"]);
                    extra.extend(compare_objects(cx, &frame, &ps.compare, &tag));
                } else if ps.cards.len() >= 2 {
                    let tag = cx.tag(&["body"]);
                    extra.extend(cards_objects(cx, &frame, &ps.cards, &tag));
                } else if ps.flow.len() >= 2 {
                    match flow_picture(cx, ws, &ps.flow) {
                        Ok(picture) => {
                            let aspect = picture.frame.w.max(1) as f64 / picture.frame.h.max(1) as f64;
                            let pw = frame.w.min((frame.h as f64 * aspect) as i64);
                            let ph = (pw as f64 / aspect) as i64;
                            let o = lore_canvas::geom::scaled_to(&picture, frame.x + (frame.w - pw) / 2, frame.y + (frame.h - ph) / 2, pw);
                            extra.push(o);
                        }
                        Err(e) => {
                            cx.warnings.push(format!("「{}」的流程圖畫不出來（{e}）", clip(&ps.title, 30)));
                            extra.push(suggest_slot(frame, &ps.suggest, lang));
                        }
                    }
                } else if let Some(grid) = table_grid {
                    let key = Some(ps.key_row.trim()).filter(|k| !k.is_empty() && !kv);
                    extra.push(table_obj(cx, &frame, grid, kv, key));
                } else {
                    extra.push(suggest_slot(frame, &ps.suggest, lang));
                }
            }
            "text" => {
                let tag = cx.tag(&["body"]);
                if !ps.bullets.is_empty() {
                    let narrow = frame.w < w / 2;
                    let after_pt = if narrow { 12.0 } else { 8.0 };
                    let num = ps.role == "takeaway";
                    let mut paras = vec![];
                    for b in &ps.bullets {
                        let runs = cx.rich(b, &tag, None);
                        let mut p = cx.para(runs, &tag);
                        p.bullet = if num { Bullet::Num { scheme: "arabicPeriod".into(), start: 1 } } else { Bullet::Char { ch: "•".into() } };
                        p.mar_l = EMU_IN / 4;
                        p.indent = -EMU_IN / 4;
                        p.after_pt = Some(after_pt);
                        p.line = Some(1.32);
                        paras.push(p);
                    }
                    let anchor = if ps.bullets.len() <= 3 { "ctr" } else { "t" };
                    let tb = TextBody {
                        insets: [91_440, 60_000, 91_440, 60_000],
                        anchor: anchor.into(),
                        wrap: true,
                        autofit: "none".into(),
                        paras,
                        ..Default::default()
                    };
                    extra.push(text_obj("內文", frame, tb, Some("text-1")));
                } else if ps.compare.len() == 2 {
                    extra.extend(compare_objects(cx, &frame, &ps.compare, &tag));
                } else if ps.cards.len() >= 2 {
                    extra.extend(cards_objects(cx, &frame, &ps.cards, &tag));
                } else if let Some(grid) = table_grid {
                    let key = Some(ps.key_row.trim()).filter(|k| !k.is_empty() && !kv);
                    extra.push(table_obj(cx, &frame, grid, kv, key));
                } else if !ps.caption.trim().is_empty() {
                    let runs = cx.rich(ps.caption.trim(), &tag, None);
                    let mut p = cx.para(runs, &tag);
                    p.line = Some(1.35);
                    let tb = TextBody { insets: [91_440, 60_000, 91_440, 60_000], anchor: "ctr".into(), wrap: true, autofit: "none".into(), paras: vec![p], ..Default::default() };
                    extra.push(text_obj("內文", frame, tb, Some("text-1")));
                }
            }
            "cards" => {
                let tag = cx.tag(&["body"]);
                let items = if ps.cards.len() >= 2 { ps.cards.clone() } else { bullets_to_cards(&ps.bullets) };
                if !items.is_empty() {
                    extra.extend(cards_objects(cx, &frame, &items, &tag));
                }
            }
            "table" => {
                if let Some(grid) = table_grid {
                    let key = Some(ps.key_row.trim()).filter(|k| !k.is_empty() && !kv);
                    extra.push(table_obj(cx, &frame, grid, kv, key));
                }
            }
            "takeaway" => {
                if has_takeaway {
                    if pf.band.is_some() {
                        let tb = takeaway_body(cx, &ps.takeaway, true);
                        extra.push(takeaway_obj(cx, &frame, tb, true));
                    } else if let Some((_, tint)) = cx.st.pack.palette.tints.iter().next() {
                        let tag = cx.tag(&["label", "body"]);
                        let em = cx
                            .st
                            .pack
                            .emphasis
                            .contains_key("strong")
                            .then_some("strong")
                            .or_else(|| cx.st.pack.emphasis.contains_key("key").then_some("key"));
                        let runs = cx.rich(&ps.takeaway, &tag, em);
                        let mut p = cx.para(runs, &tag);
                        p.align = "ctr".into();
                        let tb = TextBody {
                            insets: [180_000, 45_720, 180_000, 45_720],
                            anchor: "ctr".into(),
                            wrap: true,
                            autofit: "none".into(),
                            paras: vec![p],
                            ..Default::default()
                        };
                        let mut g = Geom::preset("roundRect");
                        g.adj.insert("adj".into(), 14000.0);
                        extra.push(Object {
                            id: 0,
                            name: "takeaway".into(),
                            frame,
                            hidden: false,
                            ph: None,
                            slot: Some("takeaway-1".into()),
                            kind: Kind::Shape(SpObj {
                                geom: g,
                                fill: Paint::Solid { color: tint.hex.to_uppercase(), alpha: 1.0 },
                                line: None,
                                text: Some(tb),
                                equation: false,
                            }),
                            src: None,
                        });
                    } else {
                        let tb = takeaway_body(cx, &ps.takeaway, false);
                        extra.push(takeaway_obj(cx, &frame, tb, false));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Module box of the main figure, in pixels of its image (older job checkpoints; the
/// walk-through uses `figparts::FigureParts`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleBox {
    pub label: String,
    pub bbox: [f64; 4],
}

/// Where everything of one page goes.
struct Areas {
    title: Option<Frame>,
    kicker: Option<Frame>,
    content: Frame,
    takeaway: Option<Frame>,
    subtitle: Option<Frame>,
}

fn areas(ws: &sc_core::Workspace, st: &StyleSystem, source: &lore_ooxml::Deck, kind: &str, w: i64, h: i64) -> Areas {
    let base = ws.base(&st.pack.pack.id).ok().flatten();
    let page = base.as_ref().and_then(|b| b.pages.get(kind).or_else(|| b.pages.get("content")));
    let pa = ws.page_areas(Some(st), source);
    let v = pa.iter().find(|p| p["kind"] == kind).or_else(|| pa.iter().find(|p| p["kind"] == "content"));
    let fr = |k: &str| v.and_then(|v| serde_json::from_value::<Frame>(v[k].clone()).ok());
    Areas {
        title: fr("title"),
        kicker: fr("kicker"),
        content: fr("content").unwrap_or_else(|| Frame::new(w / 25, h / 5, w - 2 * w / 25, h * 3 / 5)),
        takeaway: fr("takeaway"),
        subtitle: page.and_then(|p| p.subtitle.clone()),
    }
}

/// The frames every content page of one deck shares, so the same role sits at the same place
/// on every page: the body area (clear of what the layout draws at the bottom: logo, marks,
/// the page number, a bar) and the `Ref:` line (beside the logo, where the author's own decks
/// put it; never over it).
pub(crate) struct PageFrames {
    pub(crate) content: Frame,
    pub(crate) refs: Frame,
    /// A dark takeaway band the base itself has (`None`: the takeaway is a line under the content).
    pub(crate) band: Option<Frame>,
    pub(crate) kicker: Option<Frame>,
    pub(crate) title: Frame,
}

/// The frames a content page of this base gets from [`build`] (改頁 lays edited pages out in them).
pub(crate) fn content_frames(ws: &sc_core::Workspace, st: &StyleSystem, source: &lore_ooxml::Deck) -> PageFrames {
    let (w, h) = source.slide_size;
    page_frames(ws, st, source, &academic(ws), w, h)
}

/// A part of the main figure (aspect `aspect`) in the body area `full`: beside the lines (left,
/// 48 % of the width) when it is tall enough and the widest equation fits the column left, else on
/// top, centred. Returns the picture's frame and whether the text goes beside it.
pub(crate) fn part_frame(full: &Frame, aspect: f64, has_text: bool, eq_widest: i64, gap: i64) -> (Frame, bool) {
    let col = full.w * 48 / 100;
    let (sw, sh) = if (col as f64 / aspect) as i64 <= full.h { (col, (col as f64 / aspect) as i64) } else { ((full.h as f64 * aspect) as i64, full.h) };
    let text_w = full.w - sw - 2 * gap;
    let side = has_text && sh >= full.h * 35 / 100 && eq_widest <= text_w - EMU_IN / 4;
    let pframe = if side || !has_text {
        Frame::new(if side { full.x } else { full.x + (full.w - sw) / 2 }, full.y, sw, sh)
    } else {
        let ph = (full.h * 45 / 100).min((full.w as f64 / aspect) as i64);
        let pw = (ph as f64 * aspect) as i64;
        Frame::new(full.x + (full.w - pw) / 2, full.y, pw, ph)
    };
    (pframe, side)
}

/// A whole picture (aspect `aspect`) in the body area `full` with a caption `cap_full` tall at
/// full width: beside the lines when the picture is tall, else across the body. Returns the
/// picture's width, the caption's width and whether the text goes beside it.
pub(crate) fn picture_frame(full: &Frame, aspect: f64, has_text: bool, cap_full: i64) -> (i64, i64, bool) {
    let side = has_text && ((full.h - cap_full) as f64 * aspect) <= full.w as f64 * 0.6;
    let (pw, cap_w) = if side {
        let pw = ((full.h - cap_full) as f64 * aspect) as i64;
        (pw, pw.max(full.w * 3 / 10))
    } else {
        (full.w.min(((full.h - cap_full) as f64 * aspect) as i64), full.w)
    };
    (pw, cap_w, side)
}

/// Two lines and their equations as two columns in `tf`: the two lines in one row (as tall as the
/// taller one, measured a little narrow so a line that wraps on screen still has its room), the
/// two equations in the row right under it. Returns the four objects and the height they take.
pub(crate) fn paired_columns(tf: &Frame, gap: i64, cols: Vec<(TextBody, TextBody)>) -> (Vec<Object>, i64) {
    let col_w = (tf.w - 2 * gap) / 2;
    // (a box's own insets on top: the build's boxes have none)
    let lh = cols.iter().map(|(l, _)| text_h(l, col_w * 88 / 100) + l.insets[1] + l.insets[3]).max().unwrap_or(0);
    let eh = cols.iter().map(|(_, e)| text_h(e, col_w) + e.insets[1] + e.insets[3]).max().unwrap_or(0);
    let mut out = vec![];
    for (k, (l, e)) in cols.into_iter().enumerate() {
        let x = tf.x + k as i64 * (col_w + 2 * gap);
        out.push(text_obj(&format!("{PAIR_TEXT} {}", k + 1), Frame::new(x, tf.y, col_w, lh), l, Some(&format!("text-{}", k + 1))));
        out.push(text_obj(&format!("{PAIR_EQUATION} {}", k + 1), Frame::new(x, tf.y + lh, col_w, eh), e, None));
    }
    (out, lh + eh)
}

/// How many lines a `Ref:` box holds.
const REF_LINES: i64 = 3;

fn page_frames(ws: &sc_core::Workspace, st: &StyleSystem, source: &lore_ooxml::Deck, arrs: &[Arrangement], w: i64, h: i64) -> PageFrames {
    let ar = areas(ws, st, source, "content", w, h);
    let layout = st.pack.layouts.get("content").cloned().unwrap_or_default();
    // what the layout draws in the bottom band
    let drawn: Vec<Frame> = lore_canvas::pptx_in::backdrops(source).into_iter().filter(|b| b.layout == layout).flat_map(|b| b.objects).filter(|o| !o.hidden).map(|o| o.frame).filter(|f| f.y + f.h / 2 > h * 86 / 100 && f.y < h).collect();
    let bar_top = drawn.iter().filter(|f| f.w > w * 8 / 10).map(|f| f.y).min().unwrap_or(h * 98 / 100);
    let small: Vec<&Frame> = drawn.iter().filter(|f| f.w <= w * 8 / 10).collect();
    let left = small.iter().filter(|f| f.x + f.w / 2 < w * 35 / 100).map(|f| f.x + f.w).max();
    let right = small.iter().filter(|f| f.x + f.w / 2 > w * 65 / 100).map(|f| f.x).min();
    let ref_size = st.tag("source").or_else(|| st.tag("reference")).or_else(|| st.tag("caption")).map(|t| t.size).unwrap_or(9.0);
    let ref_h = (ref_size * 1.2 * REF_LINES as f64 * 12_700.0) as i64 + h / 200;
    let rx = left.map(|l| l + w / 150).unwrap_or(ar.content.x);
    let rw = (right.unwrap_or(w - ar.content.x) - w / 150 - rx).min(w * 6 / 10).max(w / 4);
    let ry = bar_top - h / 200 - ref_h;
    let refs = Frame::new(rx, ry, rw, ref_h);
    let band = ar.takeaway.clone().filter(|_| st.color("inverse").is_some());
    let mut bottom = (ar.content.y + ar.content.h).min(ry - h / 100);
    if let Some(top) = small.iter().map(|f| f.y).min() {
        bottom = bottom.min(top - h / 100);
    }
    if let Some(b) = &band {
        bottom = bottom.min(b.y - h / 60);
    }
    // the author's arrangements start the body at one line; the base's area when it has one
    let from_arr = arrs.iter().flat_map(|a| a.blocks.iter()).find(|b| b.role == "text").map(|b| ((b.rect[0] * w as f64) as i64, (b.rect[1] * h as f64) as i64, (b.rect[2] * w as f64) as i64));
    let (cx, cy, cw) = match (from_arr, ws.base(&st.pack.pack.id).ok().flatten().is_some()) {
        (Some(a), false) => (a.0, a.1.max(ar.content.y.min(a.1)), a.2),
        _ => (ar.content.x, ar.content.y, ar.content.w),
    };
    let content = Frame::new(cx, cy, cw, (bottom - cy).max(h / 4));
    let title = ar.title.clone().unwrap_or_else(|| {
        arrs.iter().flat_map(|a| a.blocks.iter()).find(|b| b.role == "title").map(|b| Frame::new((b.rect[0] * w as f64) as i64, (b.rect[1] * h as f64) as i64, (b.rect[2] * w as f64) as i64, (b.rect[3] * h as f64) as i64)).unwrap_or_else(|| Frame::new(w / 25, h / 12, w * 23 / 25, h / 10))
    });
    PageFrames { content, refs, band, kicker: ar.kicker, title }
}

fn kicker_label(role: &str, lang: &str) -> &'static str {
    let zh = lang != "en";
    match role {
        "background" => if zh { "背景" } else { "Background" },
        "challenge" | "overview" => if zh { "問題與架構" } else { "Big picture" },
        "method" | "loss" => if zh { "方法" } else { "Method" },
        "training" => if zh { "訓練" } else { "Training" },
        "results" | "ablation" | "visual" => if zh { "結果" } else { "Results" },
        "opinion" | "takeaway" => if zh { "討論" } else { "Discussion" },
        _ => "",
    }
}

/// A slide whose text appears line by line: one copy of the slide per line, each showing
/// the lines so far (L-Slide's reveal: duplicate slides).
#[derive(Debug, Clone, PartialEq)]
pub struct LineReveal {
    /// Index of the slide in [`Built::slides`].
    pub slide: usize,
    /// The text object whose paragraphs appear one by one.
    pub object: u32,
    pub lines: usize,
}

/// Line by line without copies of the slide: each line of a walk-through becomes its own
/// text box, stacked in the frame the lines had, and appears on a click (entrance animation
/// `appear`). One page, one title; a PDF or a viewer without animations shows every line.
pub fn expand_reveals(slides: &mut [Slide], reveals: &[LineReveal], _new_uid: &mut dyn FnMut() -> String) {
    let n = slides.len();
    for r in reveals.iter().filter(|r| r.lines >= 2 && r.slide < n) {
        let sl = &mut slides[r.slide];
        let Some(at) = sl.objects.iter().position(|o| o.id == r.object) else { continue };
        let src = sl.objects[at].clone();
        let Some(tb) = src.kind.sp().and_then(|sp| sp.text.clone()) else { continue };
        let one = |p: &Para| TextBody { paras: vec![p.clone()], ..tb.clone() };
        let heights: Vec<i64> = tb.paras.iter().map(|p| text_h(&one(p), src.frame.w)).collect();
        let total: i64 = heights.iter().sum::<i64>().max(1);
        let mut next = sl.objects.iter().map(|o| o.id).max().unwrap_or(1) + 1;
        let mut y = src.frame.y;
        let mut lines = vec![];
        for (k, p) in tb.paras.iter().enumerate() {
            let hk = src.frame.h * heights[k] / total;
            let mut o = src.clone();
            if k > 0 {
                o.id = next;
                next += 1;
                o.slot = None;
            }
            o.name = format!("{} {}", src.name, k + 1);
            o.frame = Frame::new(src.frame.x, y, src.frame.w, hk);
            if let Some(sp) = o.kind.sp_mut() {
                sp.text = Some(one(p));
            }
            y += hk;
            sl.anims.push(lore_canvas::Anim { obj: o.id, effect: "appear".into(), trigger: "click".into(), duration_ms: 300, delay_ms: 0 });
            lines.push(o);
        }
        sl.objects.splice(at..=at, lines);
    }
}

/// What the build produced besides the slides.
pub struct Built {
    pub slides: Vec<Slide>,
    /// The walk-through slides of the main figure, to expand line by line.
    pub reveals: Vec<LineReveal>,
    pub warnings: Vec<String>,
    /// The body area every content page shares.
    pub content: Frame,
}

pub struct BuildInput<'a> {
    pub ws: &'a sc_core::Workspace,
    pub st: &'a StyleSystem,
    pub source: &'a lore_ooxml::Deck,
    pub deck_dir: &'a Path,
    pub pandoc: &'a lore_math::Pandoc,
    pub macros: BTreeMap<String, String>,
    pub lang: &'a str,
    /// The main figure's parts (`figparts.rs`): its walk-through slides.
    pub parts: Option<super::figparts::FigureParts>,
    /// The cover's Speaker and Supervisor.
    pub presenter: Option<String>,
    pub supervisor: Option<String>,
    pub next_uid: &'a mut dyn FnMut() -> String,
    /// Told after each planned slide: (done, total).
    pub progress: &'a mut dyn FnMut(usize, usize),
}

/// Estimated height of a body `w` wide (EMU), with a little air.
pub(crate) fn text_h(b: &TextBody, w: i64) -> i64 {
    (crate::deckpolish::text_size(b, w).0 * 1.04) as i64 + 12_700 + display_math_extra(b)
}

/// What display equations add to a body's height over one text line each: an equation on
/// its own line is set in display style (stacked fractions, limits above and below a sum),
/// about 2.6 lines tall when it has such a construct, and one row per `\\\\` of an aligned block.
fn display_math_extra(b: &TextBody) -> i64 {
    let mut extra = 0.0;
    for p in &b.paras {
        let [r] = p.runs.as_slice() else { continue };
        if r.kind != "math" {
            continue;
        }
        let tex = r.latex.as_deref().unwrap_or("");
        let rows = tex.matches("\\\\").count() as f64 + 1.0;
        let tall = ["\\frac", "\\sum", "\\prod", "\\int", "\\dfrac"].iter().any(|k| tex.contains(k));
        let per = if tall { 2.6 } else { 1.45 };
        extra += (rows * per - 1.2) * r.look.size * 12_700.0;
    }
    extra as i64
}

/// The slides of a plan.
pub fn build(plan: &Plan, m: &Material, inp: BuildInput) -> Result<Built, String> {
    let (w, h) = inp.source.slide_size;
    let mut cx = Ctx { st: inp.st, pandoc: inp.pandoc, macros: inp.macros, warnings: vec![], deck_dir: inp.deck_dir.to_path_buf(), omml: BTreeMap::new() };
    let arrs = academic(inp.ws);
    let catalog = all_arrangements(inp.ws);
    let pf = page_frames(inp.ws, inp.st, inp.source, &arrs, w, h);
    let gap = h / 60;
    let mut assets: BTreeMap<String, String> = BTreeMap::new();
    let mut out = vec![];
    let mut reveals: Vec<LineReveal> = vec![];
    let main_fig = plan.slides.iter().find(|s| s.role == "overview").map(|s| s.figure.clone()).unwrap_or_default();
    let walk = inp.parts.as_ref().filter(|p| p.walk() && p.figure == main_fig && !main_fig.is_empty());

    for (page, ps) in plan.slides.iter().enumerate() {
        let kind = match ps.role.as_str() {
            "cover" => "cover",
            "thanks" if inp.st.pack.layouts.contains_key("end") => "end",
            _ => "content",
        };
        let layout = inp.st.pack.layouts.get(kind).or_else(|| inp.st.pack.layouts.get("content")).cloned();
        let mut slide = Slide::new((inp.next_uid)(), layout.clone());
        let mut objs = match &layout {
            Some(l) => inp.ws.new_slide_objects(Some(inp.st), inp.source, l, inp.deck_dir).map_err(|e| e.to_string())?,
            None => vec![],
        };
        slide.notes = ps.notes.clone();
        let mut extra: Vec<Object> = vec![];
        let warn_at = format!("第 {} 頁「{}」", page + 1, clip(&ps.title, 24));

        let fig = m.figures.iter().find(|f| f.id == ps.figure && f.image.is_some()).or_else(|| m.tables.iter().find(|t| t.id == ps.figure && t.image.is_some()));
        // the main figure is on the overview (whole) and on its walk-through slides (one part
        // clear); any other method slide does not repeat it small
        let part = walk.filter(|_| ps.role == "method" && ps.figure == main_fig).and_then(|p| (ps.module as usize).checked_sub(1).filter(|i| *i < p.parts.len()));
        let fig = if ps.role == "method" && ps.figure == main_fig && part.is_none() {
            if walk.is_some() && ps.module >= 1 {
                cx.warnings.push(format!("{warn_at}：對不到架構圖的第 {} 段，這頁沒有放圖", ps.module));
            }
            None
        } else {
            fig
        };
        // a part of the main figure cropped beside the lines, or the figure with the trained
        // parts clear: only parts a model cut (never an equal split), on a slide with no
        // picture or table of its own
        let main_img = m.figures.iter().find(|f| f.id == main_fig && f.image.is_some());
        let cut = walk.filter(|p| p.by == "model").zip(main_img);
        let free = ps.figure.is_empty() && ps.table.is_empty() && ps.kv.is_empty();
        let part_crop = if ps.part >= 1 && !super::plan::is_walk(ps) && kind == "content" {
            let got = cut.filter(|(p, _)| free && ps.part as usize <= p.parts.len()).map(|(p, f)| (ps.part as usize - 1, p, f));
            if got.is_none() {
                cx.warnings.push(format!("{warn_at}：對不到架構圖確認過的第 {} 段，這頁沒有放裁切的圖，照原本的版面", ps.part));
            }
            got
        } else {
            None
        };
        let trained_fig = if ps.role == "training" && !ps.trained.is_empty() && part_crop.is_none() {
            let got = cut.filter(|(p, _)| free && ps.trained.len() < p.parts.len() && ps.trained.iter().all(|t| *t >= 1 && *t as usize <= p.parts.len()));
            if got.is_none() {
                cx.warnings.push(format!("{warn_at}：訓練的段落對不到架構圖確認過的分段，沒有標出來，照原本的版面"));
            }
            got
        } else {
            None
        };
        let own_pic = part_crop.is_some() || trained_fig.is_some();
        if own_pic && ps.flow.len() >= 2 {
            cx.warnings.push(format!("{warn_at}：這頁放了架構圖，大綱的流程圖沒有畫"));
        }
        let tab = m.tables.iter().find(|t| t.id == ps.table);
        let tab_native = tab.and_then(|t| t.grid.clone()).filter(|g| !g.is_empty());
        let tab_pic = if tab_native.is_none() { tab.filter(|t| t.image.is_some()) } else { None };
        let image = fig.or(tab_pic);
        let kv = (!ps.kv.is_empty()).then(|| ps.kv.iter().map(|r| vec![r[0].clone(), r[1..].join(" ")]).collect::<Vec<_>>());
        let table_grid = kv.clone().or(tab_native.clone());

        match kind {
            "cover" => {
                let ar = areas(inp.ws, inp.st, inp.source, kind, w, h);
                let title_tag = cx.tag(&["cover-title", "title"]);
                let title = if m.folder && !ps.title.trim().is_empty() {
                    ps.title.clone()
                } else if m.title.is_empty() {
                    ps.title.clone()
                } else {
                    m.title.clone()
                };
                let tf = ar.title.clone().unwrap_or_else(|| Frame::new(w / 16, h * 3 / 10, w * 7 / 8, h / 6));
                fill_title(&mut objs, &cx, &title, &title_tag, tf.clone());
                // a long title grows upwards from where the layout ends it: the block below stays put
                if let Some(o) = objs.iter_mut().find(|o| matches!(o.ph.as_deref(), Some("title") | Some("ctrTitle")) || o.slot.as_deref() == Some("title")) {
                    let need = o.kind.sp().and_then(|s| s.text.as_ref()).map(|t| text_h(t, o.frame.w)).unwrap_or(0);
                    if need > o.frame.h {
                        let bottom = o.frame.y + o.frame.h;
                        o.frame = Frame::new(o.frame.x, (bottom - need).max(h / 12), o.frame.w, need);
                    }
                }
                let venue = [plan.venue.trim(), m.venue.trim()].into_iter().find(|v| !v.is_empty()).unwrap_or("").to_string();
                let venue = if !m.year.is_empty() && !venue.contains(&m.year) && !venue.is_empty() { format!("{venue}, {}", m.year) } else { venue };
                // journal line, optional folder caption/subtitle, then who presents
                let mut paras = vec![];
                if !venue.is_empty() {
                    let t = cx.tag(&["venue", "label", "subtitle"]);
                    let mut p = cx.para(vec![cx.run(&venue, &t, None)], &t);
                    p.after_pt = Some(6.0);
                    paras.push(p);
                }
                if !ps.caption.trim().is_empty() {
                    let t = cx.tag(&["subtitle", "body"]);
                    let runs = cx.rich(ps.caption.trim(), &t, None);
                    let mut p = cx.para(runs, &t);
                    p.after_pt = Some(8.0);
                    p.line = Some(1.3);
                    paras.push(p);
                }
                let zh = inp.lang != "en";
                let who = [(inp.presenter.as_deref(), if zh { "報告者：" } else { "Speaker: " }), (inp.supervisor.as_deref(), if zh { "指導教授：" } else { "Supervisor: " })];
                for (name, label) in who {
                    if let Some(n) = name.map(str::trim).filter(|n| !n.is_empty()) {
                        let t = cx.tag(&["subtitle", "body"]);
                        paras.push(cx.para(vec![cx.run(&format!("{label}{n}"), &t, None)], &t));
                    }
                }
                if !paras.is_empty() {
                    let tb = body(paras, "t");
                    match objs.iter_mut().find(|o| o.ph.as_deref() == Some("subTitle")) {
                        Some(o) => {
                            let need = text_h(&tb, o.frame.w);
                            o.frame.h = o.frame.h.max(need);
                            if let Some(sp) = o.kind.sp_mut() {
                                sp.text = Some(tb);
                            }
                        }
                        None => {
                            let f = ar.subtitle.clone().unwrap_or_else(|| Frame::new(tf.x, tf.y + tf.h + h / 40, tf.w, h / 4));
                            let need = text_h(&tb, f.w);
                            extra.push(text_obj("講者", Frame::new(f.x, f.y, f.w, need.max(f.h.min(h / 5))), tb, None));
                        }
                    }
                }
            }
            "end" => {
                let ar = areas(inp.ws, inp.st, inp.source, kind, w, h);
                let t = cx.tag(&["cover-title", "title"]);
                fill_title(&mut objs, &cx, &ps.title, &t, ar.title.clone().unwrap_or_else(|| Frame::new(w / 16, h * 2 / 5, w * 7 / 8, h / 6)));
            }
            _ if ps.role == "thanks" => {
                // a closing page on the content layout: the title alone, in the middle
                let t = cx.tag(&["title"]);
                fill_title(&mut objs, &cx, &ps.title, &t, pf.title.clone());
                if let Some(o) = objs.iter_mut().find(|o| matches!(o.ph.as_deref(), Some("title") | Some("ctrTitle")) || o.slot.as_deref() == Some("title")) {
                    o.frame = Frame::new(o.frame.x, (h - o.frame.h) / 2, o.frame.w, o.frame.h);
                    if let Some(tb) = o.kind.sp_mut().and_then(|s| s.text.as_mut()) {
                        tb.anchor = "ctr".into();
                        tb.paras.iter_mut().for_each(|p| p.align = "ctr".into());
                    }
                }
            }
            _ if !ps.layout.trim().is_empty() && catalog.iter().any(|a| a.id == ps.layout.trim()) => {
                let arr = catalog.iter().find(|a| a.id == ps.layout.trim()).unwrap();
                slide.arrangement = Some(arr.id.clone());
                build_from_arrangement(
                    arr,
                    ps,
                    image,
                    table_grid.as_ref(),
                    kv.is_some(),
                    &mut cx,
                    inp.ws,
                    &pf,
                    &mut assets,
                    &mut objs,
                    &mut extra,
                    w,
                    h,
                    inp.lang,
                )?;
            }
            _ => {
                let title_tag = cx.tag(&["title"]);
                let has_text = !ps.bullets.is_empty() || !ps.equations.is_empty();
                let need = Need { image: image.is_some() || own_pic, table: table_grid.is_some(), text: has_text };
                let arr = pick(&arrs, need);
                slide.arrangement = arr.map(|a| a.id.clone());
                // the title: always the layout's own title (one frame on every page)
                fill_title(&mut objs, &cx, &ps.title, &title_tag, pf.title.clone());
                if let Some(kf) = &pf.kicker {
                    let label = kicker_label(&ps.role, inp.lang);
                    if !label.is_empty() {
                        let t = cx.tag(&["kicker", "label"]);
                        extra.push(text_obj("kicker", kf.clone(), body(vec![cx.para(vec![cx.run(label, &t, None)], &t)], "b"), None));
                    }
                }
                let c = pf.content.clone();
                // the takeaway: the base's dark band when it has one, else a key line right under the content
                let take = (!ps.takeaway.trim().is_empty()).then(|| takeaway_body(&mut cx, &ps.takeaway, pf.band.is_some()));
                let take_h = match (&take, &pf.band) {
                    (Some(tb), None) => text_h(tb, c.w),
                    _ => 0,
                };
                let bottom = c.y + c.h - if take_h > 0 { take_h + gap } else { 0 };

                // ── the text of the page (one size per role: never a denser tag) ──
                // the takeaway tag may be white, for a dark band: on the page itself it could not be seen
                let same_ground = light(&cx.look("takeaway", None).color) == light(&cx.look("body", None).color);
                let t = if ps.role == "takeaway" && same_ground { cx.tag(&["takeaway", "body"]) } else { cx.tag(&["body"]) };
                let mut lines: Vec<Para> = vec![];
                let num = ps.role == "takeaway";
                for b in &ps.bullets {
                    let runs = cx.rich(b, &t, None);
                    let mut p = cx.para(runs, &t);
                    p.bullet = if num { Bullet::Num { scheme: "arabicPeriod".into(), start: 1 } } else { Bullet::Char { ch: "•".into() } };
                    p.mar_l = EMU_IN / 4;
                    p.indent = -EMU_IN / 4;
                    p.after_pt = Some(6.0);
                    lines.push(p);
                }
                // equations of the slide: native OMML, one per line; one the paper's text
                // could not give is its crop (a picture above the text), never LaTeX as text
                let eq_tag = cx.tag(&["equation", "body"]);
                let mut eq_pics: Vec<&Img> = vec![];
                let mut used_keys: BTreeSet<String> = BTreeSet::new();
                // (the bullet that explains it, the equation's paragraph, its width)
                let mut eqs: Vec<(Option<usize>, Para, i64)> = vec![];
                for (ei, id) in ps.equations.iter().enumerate() {
                    let Some(e) = m.equations.iter().find(|e| &e.id == id) else { continue };
                    let name = e.label.clone().unwrap_or_else(|| e.id.clone());
                    let pair = ps.explained_by(ei);
                    let latex = cx.expand(&e.latex);
                    let size = cx.look(&eq_tag, None).size;
                    let omml = if e.usable() { cx.omml(&latex, true, size) } else { None };
                    let mut p = match omml {
                        Some(omml) => {
                            let look = cx.look(&eq_tag, None);
                            let tag = cx.st.tag("equation").map(|_| "equation".to_string());
                            used_keys.extend(equation_keys(&latex));
                            cx.para(vec![Run { kind: "math".into(), text: latex.clone(), tag, em: None, look, field: None, omml: Some(omml), latex: Some(latex.clone()), src: None, k: 0 }], &eq_tag)
                        }
                        None => {
                            match e.image.as_ref() {
                                Some(im) => {
                                    eq_pics.push(im);
                                    if pair.is_some() {
                                        cx.warnings.push(format!("{warn_at}：{name} 是論文的截圖，沒有和說明它的那一行排在一起"));
                                    }
                                }
                                None => cx.warnings.push(format!("{warn_at}：{name} 無法排版，沒有放")),
                            }
                            continue;
                        }
                    };
                    if pair.is_none() && !ps.bullets.is_empty() {
                        cx.warnings.push(format!("{warn_at}：{name} 沒有配到說明它的那一行，照原本的排法放在條列下面"));
                    }
                    p.align = "ctr".into();
                    p.before_pt = Some(6.0);
                    p.after_pt = Some(6.0);
                    eqs.push((pair, p, math_w(&latex, size)));
                }
                // each equation right under the line that explains it (the author, after a
                // rehearsal); an unpaired one after the lines, as before. `kinds`: which
                // bullet a paragraph is (`None`: an equation)
                let mut paras: Vec<Para> = vec![];
                let mut kinds: Vec<Option<usize>> = vec![];
                for (bi, l) in lines.iter().enumerate() {
                    paras.push(l.clone());
                    kinds.push(Some(bi));
                    for (_, p, _) in eqs.iter().filter(|(pair, _, _)| *pair == Some(bi)) {
                        paras.push(p.clone());
                        kinds.push(None);
                    }
                }
                for (_, p, _) in eqs.iter().filter(|(pair, _, _)| pair.is_none()) {
                    paras.push(p.clone());
                    kinds.push(None);
                }
                // two paired equations: two columns, each a line and its equation, the other
                // lines below (when both equations fit a column; else they stay stacked, each
                // under its line)
                let paired: Vec<&(Option<usize>, Para, i64)> = eqs.iter().filter(|(pair, _, _)| pair.is_some()).collect();
                let columns: Option<(Vec<(TextBody, TextBody, i64)>, Option<TextBody>)> = (paired.len() == 2 && eqs.len() == 2 && eq_pics.is_empty()).then(|| {
                    let cols = paired.iter().map(|(pair, p, w)| (body(vec![lines[pair.unwrap()].clone()], "t"), body(vec![p.clone()], "t"), *w)).collect();
                    let rest: Vec<Para> = lines.iter().enumerate().filter(|(bi, _)| !paired.iter().any(|(pair, _, _)| *pair == Some(*bi))).map(|(_, l)| l.clone()).collect();
                    (cols, (!rest.is_empty()).then(|| body(rest, "t")))
                });
                let eq_widest = eqs.iter().map(|(_, _, w)| *w).max().unwrap_or(0);
                // the symbols the slide's equations use, once each, from the paper's
                // registry (§7.1: 符號說明): never on the slide (a line that only reads the
                // symbols again, the author after a rehearsal), the last item of the notes
                // (the first three: the notes are no glossary either)
                let sym_lines: Vec<String> = symbol_notes(&m.symbols, &used_keys, inp.lang).into_iter().take(3).collect();
                let text_body = (!paras.is_empty()).then(|| body(paras, "t"));

                // ── the picture or table and where the text goes ──
                let mut text_body = text_body;
                // top of what is still free in the body area, and the text's frame
                let mut y = c.y;
                let mut text_f = Frame::new(c.x, c.y, c.w, (bottom - c.y).max(h / 10));
                let mut low = c.y; // the lowest edge of what was placed
                if let Some(grid) = &table_grid {
                    let o = table_obj(&mut cx, &Frame::new(c.x, c.y, c.w, bottom - c.y), grid, kv.is_some(), Some(ps.key_row.trim()).filter(|k| !k.is_empty() && kv.is_none()));
                    // (rows draw a little taller than their text: borders)
                    low = o.frame.y + o.frame.h + h / 80;
                    y = low + gap;
                    if low > bottom {
                        cx.warnings.push(format!("{warn_at}：表格有 {} 列，超出版面，請刪列或拆頁", grid.len()));
                    }
                    extra.push(o);
                    text_f = Frame::new(c.x, y, c.w, (bottom - y).max(h / 10));
                } else if let Some((pi, p, img)) = part_crop {
                    // ── one part of the main figure, cropped at its confirmed cuts, beside the
                    // lines (never the whole figure small): the picture left, the text right; a
                    // part too flat for a column, or lines whose equation needs the width, has
                    // the part on top and the text across the body ──
                    let im = img.image.as_ref().unwrap();
                    let asset = asset_of(&mut assets, &cx, img)?;
                    let full = Frame::new(c.x, c.y, c.w, bottom - c.y);
                    let (a, b) = p.span(pi);
                    let along_x = p.axis != "y";
                    let (crop, iw, ih) = if along_x { (Crop { l: a, t: 0.0, r: 1.0 - b, b: 0.0 }, im.w as f64 * (b - a), im.h as f64) } else { (Crop { l: 0.0, t: a, r: 0.0, b: 1.0 - b }, im.w as f64, im.h as f64 * (b - a)) };
                    let aspect = iw.max(1.0) / ih.max(1.0);
                    let (pframe, side) = part_frame(&full, aspect, has_text, eq_widest, gap);
                    low = pframe.y + pframe.h;
                    if side {
                        let tx = pframe.x + pframe.w + 2 * gap;
                        text_f = Frame::new(tx, c.y, full.x + full.w - tx, (bottom - c.y).max(h / 10));
                    } else {
                        y = low + gap;
                        text_f = Frame::new(c.x, y, c.w, (bottom - y).max(0));
                    }
                    extra.push(pic(PART_PICTURE, pframe, &asset, crop, 1.0, Some("image-1")));
                } else if let Some((p, img)) = trained_fig {
                    // ── the training slide: the whole figure, the trained parts clear and the
                    // rest at the style's ghost alpha (the walk-through's drawing), the lines
                    // under it (beside it when the figure is tall) ──
                    let im = img.image.as_ref().unwrap();
                    let asset = asset_of(&mut assets, &cx, img)?;
                    let aspect = im.w.max(1) as f64 / im.h.max(1) as f64;
                    let area = Frame::new(c.x, c.y, c.w, bottom - c.y);
                    let side = has_text && area.h as f64 * aspect <= area.w as f64 * 0.6;
                    let below = if side { 0 } else { text_body.as_ref().map(|tb| under_h(tb, c.w) + gap).unwrap_or(0) };
                    let pw = if side { (area.h as f64 * aspect) as i64 } else { area.w.min(((area.h - below) as f64 * aspect) as i64).max(area.w * 2 / 3).min((area.h as f64 * aspect) as i64) };
                    let ph = (pw as f64 / aspect) as i64;
                    let pframe = Frame::new(if side { area.x } else { area.x + (area.w - pw) / 2 }, area.y, pw, ph);
                    // neighbouring trained parts are one clear span (no seam between them)
                    let mut spans: Vec<(f64, f64)> = vec![];
                    for t in &ps.trained {
                        let (a, b) = p.span(*t as usize - 1);
                        match spans.last_mut() {
                            Some(last) if (last.1 - a).abs() < 1e-9 => last.1 = b,
                            _ => spans.push((a, b)),
                        }
                    }
                    let ghost = inp.st.pack.ghost.picture_alpha.clamp(0.1, 1.0);
                    let names: Vec<String> = (1..=spans.len()).map(|k| format!("{TRAINED_PICTURE} {k}")).collect();
                    extra.extend(ghosted(&asset, &pframe, p.axis != "y", &spans, ghost, &names));
                    low = pframe.y + pframe.h;
                    if side {
                        let tx = pframe.x + pframe.w + 2 * gap;
                        text_f = Frame::new(tx, c.y, area.x + area.w - tx, (bottom - c.y).max(h / 10));
                    } else {
                        y = low + gap;
                        text_f = Frame::new(c.x, y, c.w, (bottom - y).max(0));
                    }
                } else if let Some(img) = image {
                    let im = img.image.as_ref().unwrap();
                    let asset = asset_of(&mut assets, &cx, img)?;
                    let cap_tag = cx.tag(&["caption"]);
                    let cap = strip_typed_refs(&caption_clip(&img.caption, 140));
                    let aspect = im.w.max(1) as f64 / im.h.max(1) as f64;
                    if let (Some(pi), Some(p)) = (part, walk) {
                        // ── the walk-through: the figure across the body, this part clear and the
                        // rest faint, the lines one by one over the faint side ──
                        let area = Frame::new(c.x, c.y, c.w, bottom - c.y);
                        let (a, b) = p.span(pi);
                        // a faint side under 40 % of the figure is too narrow for the lines: they
                        // go under the figure, across the body (the figure gives them the room,
                        // never under 80 % of the width)
                        let under = a.max(1.0 - b) < 0.4;
                        if under && let Some(tb) = text_body.as_mut() {
                            tb.paras.iter_mut().for_each(|p| p.after_pt = Some(2.0));
                        }
                        // the lines under the figure need their real height (a line with inline math is
                        // taller than the estimate), so the figure gives way: the lines and the
                        // conclusion never meet. It stays at least two thirds of the width.
                        let below = if under { text_body.as_ref().map(|tb| under_h(tb, c.w) + gap).unwrap_or(0) } else { 0 };
                        let mut pw = area.w.min(((area.h - below) as f64 * aspect) as i64);
                        if under {
                            pw = pw.max(area.w * 2 / 3).min((area.h as f64 * aspect) as i64);
                        }
                        let ph = (pw as f64 / aspect) as i64;
                        let pframe = Frame::new(area.x + (area.w - pw) / 2, area.y, pw, ph);
                        if pw < area.w * 8 / 10 && !under {
                            cx.warnings.push(format!("{warn_at}：架構圖比較高，放滿高度後只有內容寬度的 {} %", pw * 100 / area.w.max(1)));
                        }
                        let ghost = inp.st.pack.ghost.picture_alpha.clamp(0.1, 1.0);
                        let along_x = p.axis != "y";
                        extra.extend(ghosted(&asset, &pframe, along_x, &[(a, b)], ghost, &[format!("第 {} 段", pi + 1)]));
                        low = pframe.y + pframe.h;
                        // the text: over the larger faint side
                        let m = h / 60;
                        let tf = if along_x {
                            let (lw, rw) = ((pw as f64 * a) as i64, (pw as f64 * (1.0 - b)) as i64);
                            if rw >= lw { Frame::new(pframe.x + pw - rw + m, pframe.y + m, rw - 2 * m, ph - 2 * m) } else { Frame::new(pframe.x + m, pframe.y + m, lw - 2 * m, ph - 2 * m) }
                        } else {
                            let (th, bh) = ((ph as f64 * a) as i64, (ph as f64 * (1.0 - b)) as i64);
                            if bh >= th { Frame::new(pframe.x + m, pframe.y + ph - bh + m, pw - 2 * m, bh - 2 * m) } else { Frame::new(pframe.x + m, pframe.y + m, pw - 2 * m, th - 2 * m) }
                        };
                        if under {
                            if let Some(tb) = text_body.take() {
                                let lines = tb.paras.len();
                                let ty = pframe.y + ph + gap;
                                let need = under_h(&tb, c.w);
                                if ty + need > bottom + h / 100 {
                                    cx.warnings.push(format!("{warn_at}：講解的字在圖的下面放不下（沒有縮字），請刪短"));
                                }
                                low = ty + need;
                                extra.push(text_obj("講解", Frame::new(c.x, ty, c.w, need), tb, Some("text-1")));
                                if lines >= 2 {
                                    reveals.push(LineReveal { slide: out.len(), object: 0, lines });
                                }
                            }
                        } else if let Some(tb) = text_body.take() {
                            let lines = tb.paras.len();
                            if tf.w < w / 6 || text_h(&tb, tf.w) > tf.h + h / 100 {
                                cx.warnings.push(format!("{warn_at}：講解的字在變淡的那一側放不下（沒有縮字），請刪短"));
                            }
                            // sized to its text, on a veil of the page's own white so the faint
                            // figure under the words does not fight them
                            let mut tb = tb;
                            tb.insets = [91_440, 45_720, 91_440, 45_720];
                            let need = text_h(&tb, tf.w.max(w / 8)) + 2 * 45_720;
                            let mut o = text_obj("講解", Frame::new(tf.x, tf.y, tf.w.max(w / 8), need.min(tf.h.max(h / 10))), tb, Some("text-1"));
                            if let (Some(white), Some(sp)) = (["white", "paper", "background"].iter().find_map(|n| cx.st.color(n)), o.kind.sp_mut()) {
                                sp.fill = Paint::Solid { color: white, alpha: 0.72 };
                            }
                            extra.push(o);
                            if lines >= 2 {
                                reveals.push(LineReveal { slide: out.len(), object: 0, lines });
                            }
                        }
                    } else {
                    // the picture is the subject: the whole body width, or as tall as the body
                    // allows (then the text sits beside it). Text that does not fit under it is
                    // cut from the slide (to the notes), never the picture
                    let cap_body = (!cap.is_empty()).then(|| {
                        let runs = cx.rich(&cap, &cap_tag, None);
                        body(vec![cx.para(runs, &cap_tag)], "t")
                    });
                    let full = Frame::new(c.x, c.y, c.w, bottom - c.y);
                    let cap_full = cap_body.as_ref().map(|b| text_h(b, full.w) + h / 120).unwrap_or(0);
                    let (pw, cap_w, side) = picture_frame(&full, aspect, has_text, cap_full);
                    let cap_h = cap_body.as_ref().map(|b| text_h(b, cap_w) + h / 120).unwrap_or(0);
                    let ph = (pw as f64 / aspect) as i64;
                    let px = if side { full.x } else { full.x + (full.w - pw) / 2 };
                    let pframe = Frame::new(px, full.y, pw, ph);
                    extra.push(pic(if fig.is_some() { "圖" } else { "表" }, pframe.clone(), &asset, Crop::default(), 1.0, Some("image-1")));
                    low = pframe.y + pframe.h;
                    if let Some(cb) = cap_body {
                        // the caption: right under the picture
                        let cf = Frame::new(full.x, pframe.y + pframe.h + h / 120, cap_w, cap_h - h / 120);
                        low = cf.y + cf.h;
                        extra.push(text_obj("圖說", cf, cb, Some("caption-1")));
                    }
                    if side {
                        let tx = full.x + pw.max(cap_w) + 2 * gap;
                        text_f = Frame::new(tx, c.y, (full.x + full.w - tx).max(w / 6), (bottom - c.y).max(h / 10));
                    } else {
                        y = low + gap;
                        text_f = Frame::new(c.x, y, c.w, (bottom - y).max(0));
                    }
                    }
                }
                // Structured visuals when the slide has no paper figure/table/equation:
                // 1) rich lore-flow DSL `diagram` (architecture / branching flowchart)
                // 2) two-column `compare` panels
                // 3) 2–4 pillar `cards`
                // 4) linear `flow` / timeline
                let mut drawn = false;
                let free_for_visual = table_grid.is_none() && image.is_none() && !own_pic && ps.equations.is_empty();
                if free_for_visual && !ps.diagram.trim().is_empty() {
                    match diagram_picture(&mut cx, inp.ws, &ps.diagram) {
                        Ok(picture) => {
                            let aspect = picture.frame.w.max(1) as f64 / picture.frame.h.max(1) as f64;
                            let share = if has_text { 58 } else { 90 };
                            let room = (bottom - c.y) * share / 100;
                            let pw = c.w.min((room as f64 * aspect) as i64);
                            let o = lore_canvas::geom::scaled_to(&picture, c.x + (c.w - pw) / 2, c.y, pw);
                            low = o.frame.y + o.frame.h;
                            y = low + 2 * gap;
                            text_f = Frame::new(c.x, y, c.w, (bottom - y).max(h / 10));
                            extra.push(o);
                            drawn = true;
                        }
                        Err(e) => cx.warnings.push(format!("「{}」的架構流程圖畫不出來（{e}），改用備用視覺", clip(&ps.title, 30))),
                    }
                }
                if !drawn && free_for_visual && ps.compare.len() == 2 {
                    let share = if has_text { 62 } else { 92 };
                    let vh = ((bottom - c.y) * share / 100).max(h / 4);
                    let vf = Frame::new(c.x, c.y, c.w, vh);
                    let tag = cx.tag(&["body"]);
                    extra.extend(compare_objects(&mut cx, &vf, &ps.compare, &tag));
                    low = vf.y + vf.h;
                    y = low + 2 * gap;
                    text_f = Frame::new(c.x, y, c.w, (bottom - y).max(h / 10));
                    drawn = true;
                }
                if !drawn && free_for_visual && ps.cards.len() >= 2 {
                    let share = if has_text { 56 } else { 88 };
                    let vh = ((bottom - c.y) * share / 100).max(h / 4);
                    let vf = Frame::new(c.x, c.y, c.w, vh);
                    let tag = cx.tag(&["body"]);
                    extra.extend(cards_objects(&mut cx, &vf, &ps.cards, &tag));
                    low = vf.y + vf.h;
                    y = low + 2 * gap;
                    text_f = Frame::new(c.x, y, c.w, (bottom - y).max(h / 10));
                    drawn = true;
                }
                if !drawn && free_for_visual && ps.flow.len() >= 2 {
                    match flow_picture(&mut cx, inp.ws, &ps.flow) {
                        Ok(picture) => {
                            let aspect = picture.frame.w.max(1) as f64 / picture.frame.h.max(1) as f64;
                            let share = if has_text { 48 } else { 82 };
                            let room = (bottom - c.y) * share / 100;
                            let pw = c.w.min((room as f64 * aspect) as i64);
                            let o = lore_canvas::geom::scaled_to(&picture, c.x + (c.w - pw) / 2, c.y, pw);
                            low = o.frame.y + o.frame.h;
                            y = low + 2 * gap;
                            text_f = Frame::new(c.x, y, c.w, (bottom - y).max(h / 10));
                            extra.push(o);
                            drawn = true;
                        }
                        Err(e) => cx.warnings.push(format!("「{}」的流程圖畫不出來（{e}），留了空的圖框", clip(&ps.title, 30))),
                    }
                }
                // nothing to show on a page that is not the take-home one: an empty picture slot
                // where the picture would go, saying which picture to put there (editor only,
                // never exported), the text beside it — never a page of bullets alone
                if !drawn && table_grid.is_none() && image.is_none() && !own_pic && ps.equations.is_empty() && !super::plan::text_only_ok(&ps.role) {
                    let sw = c.w * 52 / 100;
                    let sh = (bottom - c.y).min(sw * 10 / 16);
                    extra.push(suggest_slot(Frame::new(c.x, c.y, sw, sh), &ps.suggest, inp.lang));
                    let tx = c.x + sw + 2 * gap;
                    text_f = Frame::new(tx, c.y, (c.x + c.w - tx).max(w / 6), (bottom - c.y).max(h / 10));
                }
                let _ = y;
                if has_text {
                    let mut tf = text_f.clone();
                    // equation crops: stacked at the top of the text area, the text below
                    if !eq_pics.is_empty() {
                        let share = if text_body.is_none() { tf.h } else { tf.h * 3 / 5 };
                        let each = ((share - gap * (eq_pics.len() as i64 - 1)) / eq_pics.len() as i64).max(h / 12);
                        let mut ey = tf.y;
                        for (k, im) in eq_pics.iter().enumerate() {
                            let asset = sc_core::store_asset(&cx.deck_dir, &im.bytes, &im.ext).map_err(|e| e.to_string())?;
                            let ef = contain(&Frame::new(tf.x, ey, tf.w, each), im.w, im.h);
                            extra.push(pic(&format!("方程式 {}", k + 1), Frame::new(ef.x, ey, ef.w, ef.h), &asset, Crop::default(), 1.0, None));
                            ey += ef.h + gap;
                        }
                        low = low.max(ey - gap);
                        tf = Frame::new(tf.x, ey, tf.w, (tf.y + tf.h - ey).max(h / 10));
                    }
                    // two paired equations side by side: each column a line and its equation,
                    // the equations on one line across the columns, the other lines below
                    let col_w = (tf.w - 2 * gap) / 2;
                    let mut text_body = text_body;
                    if let Some((cols, rest)) = columns.filter(|(cols, _)| text_body.is_some() && cols.iter().all(|(_, _, ew)| *ew <= col_w - EMU_IN / 4)) {
                        // the two lines in one row, the two equations in the row right under
                        // it: they sit on one line
                        let (objs, ch) = paired_columns(&tf, gap, cols.into_iter().map(|(l, e, _)| (l, e)).collect());
                        extra.extend(objs);
                        low = low.max(tf.y + ch);
                        if ch > tf.h + h / 100 {
                            cx.warnings.push(format!("{warn_at}：文字放不下（沒有縮字），請刪短或拆頁"));
                        }
                        text_body = None;
                        if let Some(rb) = rest {
                            let ry = tf.y + ch + gap;
                            let need = text_h(&rb, tf.w);
                            if ry + need > tf.y + tf.h + h / 100 {
                                cx.warnings.push(format!("{warn_at}：文字放不下（沒有縮字），請刪短或拆頁"));
                            }
                            low = low.max(ry + need);
                            extra.push(text_obj("內文", Frame::new(tf.x, ry, tf.w, need.max(h / 20)), rb, Some("text-3")));
                        }
                    }
                    if let Some(mut tb) = text_body {
                        // under a picture or a table only the lines that fit stay on the slide;
                        // the others go to the speaker notes (said so)
                        let visual = image.is_some() || table_grid.is_some() || own_pic;
                        let mut kinds = kinds.clone();
                        let mut nb = ps.bullets.len().min(tb.paras.len());
                        let mut moved: Vec<String> = vec![];
                        while visual && text_h(&tb, tf.w) > tf.h + h / 100 {
                            // the last line still on the slide (an equation whose line goes stays)
                            let Some(at) = kinds.iter().rposition(|k| k.is_some()).filter(|_| kinds.len() == tb.paras.len()) else { break };
                            nb -= 1;
                            tb.paras.remove(at);
                            moved.insert(0, ps.bullets[kinds.remove(at).unwrap()].clone());
                        }
                        if !moved.is_empty() {
                            cx.warnings.push(format!("{warn_at}：圖表下面只放得下 {nb} 行，其餘 {} 行移到講者備註", moved.len()));
                            slide.notes = [slide.notes.trim().to_string(), moved.join("\n")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n");
                        }
                        if !tb.paras.is_empty() {
                            let need = text_h(&tb, tf.w);
                            if need > tf.h + h / 100 {
                                cx.warnings.push(format!("{warn_at}：文字放不下（沒有縮字），請刪短或拆頁"));
                            }
                            let f = Frame::new(tf.x, tf.y, tf.w, need.min(tf.h.max(h / 20)).max(h / 20));
                            low = low.max(f.y + f.h);
                            extra.push(text_obj("內文", f, tb, Some("text-1")));
                        }
                    }
                }
                if let Some(tb) = take {
                    let f = match &pf.band {
                        Some(b) => b.clone(),
                        None => Frame::new(c.x, (low + gap).min(c.y + c.h - take_h).max(c.y), c.w, take_h),
                    };
                    extra.push(takeaway_obj(&cx, &f, tb, pf.band.is_some()));
                }
                if !ps.cites.is_empty() {
                    let refs: Vec<String> = ps.cites.iter().filter_map(|c| m.refs.get(c)).cloned().collect();
                    if let Some(o) = ref_obj(&mut cx, &refs, &pf.refs, &warn_at) {
                        extra.push(o);
                    }
                }
                slide.notes = notes_with_symbols(&slide.notes, &sym_lines, inp.lang);
            }
        }
        // ids after the base's objects
        let mut next = objs.iter().map(|o| o.id).max().unwrap_or(1) + 1;
        for mut o in extra {
            o.id = next;
            next += 1;
            objs.push(o);
        }
        // the walk-through's text object, now that it has its id
        if let Some(r) = reveals.last_mut().filter(|r| r.slide == out.len() && r.object == 0) {
            r.object = objs.iter().find(|o| o.name == "講解").map(|o| o.id).unwrap_or(0);
        }
        slide.objects = objs;
        out.push(slide);
        (inp.progress)(out.len(), plan.slides.len());
    }
    Ok(Built { slides: out, reveals, warnings: cx.warnings, content: pf.content })
}

/// The page's title into the layout's title placeholder (else a box at `fallback`). The text
/// keeps its tag's size: nothing shrinks it (`autofit` off).
fn fill_title(objs: &mut Vec<Object>, cx: &Ctx, text: &str, tag: &str, fallback: Frame) {
    let para = cx.para(vec![cx.run(text, tag, None)], tag);
    let slot = objs.iter_mut().find(|o| o.slot.as_deref() == Some("title") || matches!(o.ph.as_deref(), Some("title") | Some("ctrTitle")));
    match slot.and_then(|o| o.kind.sp_mut()) {
        Some(sp) => {
            let tb = sp.text.get_or_insert_with(TextBody::default);
            tb.paras = vec![para];
            tb.autofit = "none".into();
        }
        None => objs.push(text_obj("Title", fallback, body(vec![para], "ctr"), Some("title"))),
    }
}

/// `Ref:` small, beside the logo (tag `source`, else `reference`, else `caption`): whole
/// entries only, as many as the box's lines hold — an entry that does not fit is left out
/// and reported, never cut in the middle.
fn ref_obj(cx: &mut Ctx, refs: &[String], f: &Frame, at: &str) -> Option<Object> {
    let t = cx.tag(&["source", "reference", "caption"]);
    let make = |cx: &Ctx, list: &[&str]| body(vec![cx.para(vec![cx.run(&format!("Ref: {}", list.join("; ")), &t, None)], &t)], "b");
    let mut kept: Vec<&str> = vec![];
    for r in refs {
        let r = r.trim().trim_end_matches(';');
        if r.is_empty() {
            continue;
        }
        let mut next = kept.clone();
        next.push(r);
        if crate::deckpolish::text_size(&make(cx, &next), f.w).1 <= REF_LINES as f64 {
            kept = next;
        }
    }
    let total = refs.iter().filter(|r| !r.trim().is_empty()).count();
    if kept.len() < total {
        cx.warnings.push(format!("{at}：參考文獻放得下 {} 筆（共 {total} 筆），其餘沒有放", kept.len()));
    }
    if kept.is_empty() {
        return None;
    }
    Some(text_obj("Ref", f.clone(), make(cx, &kept), None))
}

fn takeaway_body(cx: &mut Ctx, text: &str, band: bool) -> TextBody {
    if band {
        let t = cx.tag(&["takeaway", "label"]);
        let runs = cx.rich(text, &t, None);
        let mut tb = body(vec![cx.para(runs, &t)], "ctr");
        tb.insets = [228_600, 45_720, 228_600, 45_720];
        return tb;
    }
    // no band in the base: one line in the label tag with the key-result emphasis
    let t = cx.tag(&["label", "body"]);
    let em = cx.st.pack.emphasis.contains_key("key").then_some("key");
    let runs = cx.rich(text, &t, em);
    body(vec![cx.para(runs, &t)], "t")
}

fn takeaway_obj(cx: &Ctx, f: &Frame, tb: TextBody, band: bool) -> Object {
    if band {
        let fill = cx.color(&["inverse"]);
        let mut g = Geom::preset("roundRect");
        g.adj.insert("adj".into(), 12000.0);
        return Object {
            id: 0,
            name: "takeaway".into(),
            frame: f.clone(),
            hidden: false,
            ph: None,
            slot: Some("takeaway-1".into()),
            kind: Kind::Shape(SpObj { geom: g, fill: Paint::solid(&fill), line: None, text: Some(tb), equation: false }),
            src: None,
        };
    }
    text_obj("takeaway", f.clone(), tb, Some("takeaway-1"))
}

/// A native table (無樣式、表格格線) across the body width: first row bold as header;
/// key-value tables have no header and stay narrow. Columns share the width by how much
/// text they hold; every table uses the `table` tag's one size.
fn table_obj(cx: &mut Ctx, f: &Frame, grid: &[Vec<String>], kv: bool, key: Option<&str>) -> Object {
    let t = cx.tag(&["table", "body"]);
    let size = cx.look(&t, None).size;
    let ncol = grid.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let nrow = grid.len().max(1) as i64;
    let rh = ((size * 1.2 * 12_700.0) as i64 + 2 * 45_720).max(EMU_IN / 4);
    let cell_text = |r: &Vec<String>, ci: usize| r.get(ci).map(|s| strip_typed_refs(&lore_docsrc::latex::plain::tidy(&lore_notation::pending::to_plain(s)))).unwrap_or_default();
    let tw = if kv { f.w.min(ncol as i64 * EMU_IN * 13 / 5) } else { f.w };
    let cols: Vec<i64> = if kv && ncol == 2 {
        vec![tw * 2 / 5, tw - tw * 2 / 5]
    } else {
        // by the longest cell of each column, within 0.6–2.4 × an even share
        let longest: Vec<f64> = (0..ncol).map(|ci| grid.iter().map(|r| cell_text(r, ci).chars().count()).max().unwrap_or(1).max(3) as f64).collect();
        let even = longest.iter().sum::<f64>() / ncol as f64;
        let wts: Vec<f64> = longest.iter().map(|l| l.clamp(even * 0.6, even * 2.4)).collect();
        let sum: f64 = wts.iter().sum();
        let mut v: Vec<i64> = wts.iter().map(|x| (tw as f64 * x / sum) as i64).collect();
        let used: i64 = v.iter().sum();
        if let Some(l) = v.last_mut() {
            *l += tw - used;
        }
        v
    };
    // the key row (the proposed method): the style's own key-row tint when it has one, else bold
    let norm = |t: &str| t.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let key_ri = key.map(norm).filter(|k| !k.is_empty()).and_then(|k| {
        let firsts: Vec<String> = grid.iter().map(|r| norm(&cell_text(r, 0))).collect();
        firsts.iter().position(|c| *c == k).or_else(|| firsts.iter().rposition(|c| c.contains(&k) || (!c.is_empty() && k.contains(c.as_str())))).filter(|i| *i > 0)
    });
    let key_fill = cx.st.pack.palette.tints.iter().find(|(_, t)| t.meaning.to_lowercase().contains("table row")).map(|(_, t)| t.hex.to_uppercase());
    let mut rows: Vec<Row> = vec![];
    for (ri, r) in grid.iter().enumerate() {
        let mut cells = vec![];
        let is_key = key_ri == Some(ri);
        for ci in 0..ncol {
            let text = cell_text(r, ci);
            let head = (!kv && ri == 0) || (kv && ci == 0) || (is_key && key_fill.is_none());
            let em = head.then_some("strong").filter(|e| cx.st.pack.emphasis.contains_key(*e));
            // `$…$` in a cell is native math, like in the bullets
            let mut runs = cx.rich(&text, &t, em);
            if runs.is_empty() {
                runs.push(cx.run("", &t, em));
            }
            if head && em.is_none() {
                runs.iter_mut().for_each(|r| r.look.bold = true);
            }
            let mut tb = body(vec![cx.para(runs, &t)], "ctr");
            tb.insets = [91_440, 45_720, 91_440, 45_720];
            cells.push(Cell { text: tb, span: 1, rspan: 1, hmerge: false, vmerge: false, fill: key_fill.clone().filter(|_| is_key), borders: [None, None, None, None], src: None });
        }
        rows.push(Row { h: rh, cells, src: None });
    }
    let height = rh * nrow;
    Object {
        id: 0,
        name: if kv { "訓練細節".into() } else { "表".into() },
        frame: Frame::new(f.x, f.y, cols.iter().sum(), height),
        hidden: false,
        ph: None,
        slot: Some("table-1".into()),
        kind: Kind::Table(TableObj { cols, rows, style_id: Some(TABLE_GRID.into()), first_row: !kv, band_row: false }),
        src: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::todeck::plan::notes_shape_ok;

    #[test]
    fn the_symbol_lines_are_the_last_item_of_the_notes() {
        let en = vec!["where $x$ denotes input image".to_string(), "$k$: a constant".to_string()];
        let notes = "This slide gives the loss.\n1. The first term compares images.\n2. The second term keeps the mask small.";
        let out = notes_with_symbols(notes, &en, "en");
        assert_eq!(out, format!("{notes}\n3. $x$ denotes input image. $k$: a constant."));
        assert!(notes_shape_ok(&out));
        // empty notes: an opening sentence, then the item, still the notes' shape
        let out = notes_with_symbols("", &en, "en");
        assert!(out.ends_with("\n1. $x$ denotes input image. $k$: a constant.") && notes_shape_ok(&out), "{out}");
        let zh = vec!["$x$ 為輸入影像".to_string()];
        let out = notes_with_symbols("", &zh, "zh");
        assert!(out.ends_with("\n1. $x$ 為輸入影像。") && notes_shape_ok(&out), "{out}");
        // no confirmed symbol: the notes as they were
        assert_eq!(notes_with_symbols(notes, &[], "en"), notes);
    }

    #[test]
    fn an_equations_width_decides_whether_two_fit_side_by_side() {
        let short = math_w(r"\mathcal{L}_{rec} = \lVert \mathbf{x} - \hat{\mathbf{x}} \rVert^2", 18.0);
        let long = math_w(r"w_i = \frac{\exp(s_i / \tau)}{\sum_{j=1}^{N} \exp(s_j / \tau)} \cdot \frac{a_i}{\max_{j} a_j} + \beta \, \frac{1}{N} \sum_{j=1}^{N} s_j", 18.0);
        let inch = 914_400;
        assert!(short > inch && short < 3 * inch, "{short}");
        assert!(long > 4 * inch && long < 6 * inch, "a fraction is as wide as its wider part, limits take no width: {long}");
        assert_eq!(math_w("", 18.0), 0);
    }

    fn labels(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn labels_that_all_start_with_a_year_are_a_timeline() {
        let t = as_timeline(&labels(&["2015 first model", "2018 larger data", "2021 cohort"])).unwrap();
        assert_eq!(t, vec![("2015".into(), "first model".into()), ("2018".into(), "larger data".into()), ("2021".into(), "cohort".into())]);
        assert_eq!(as_timeline(&labels(&["2015", "2018"])).unwrap()[1], ("2018".into(), String::new()));
    }

    #[test]
    fn one_label_without_a_time_keeps_the_chain() {
        assert!(as_timeline(&labels(&["2015 a", "later", "2021 c"])).is_none());
        assert!(as_timeline(&labels(&["2015 a"])).is_none());
        assert!(as_timeline(&[]).is_none());
    }

    #[test]
    fn a_number_that_is_not_a_year_is_not_a_time() {
        for l in ["3D U-Net", "2 stages", "1024 px", "1850 old", "2150 far", "20211 x", "2021x", "12345", "Marching 2021"] {
            assert!(as_timeline(&labels(&[l, "2020 a"])).is_none(), "{l}");
        }
    }

    #[test]
    fn ranges_months_and_decades_are_times() {
        let t = as_timeline(&labels(&["2010s: early", "2019–2021 growth", "2019-2021 again", "Mar 2021 launch", "2021/03 x", "2021-03 y", "Sept. 2022 z", "2022-03-15 d"])).unwrap();
        let times: Vec<&str> = t.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(times, ["2010s", "2019–2021", "2019-2021", "Mar 2021", "2021/03", "2021-03", "Sept. 2022", "2022-03-15"]);
        assert_eq!(t[0].1, "early");
        assert_eq!(t[3].1, "launch");
    }

    #[test]
    fn the_separator_after_the_time_is_dropped() {
        for l in ["2021: pilot", "2021：pilot", "2021 - pilot", "2021 – pilot", "2021—pilot", "2021, pilot", "2021，pilot", "2021   pilot"] {
            let t = as_timeline(&labels(&[l, "2022 b"])).unwrap();
            assert_eq!(t[0], ("2021".into(), "pilot".into()), "{l}");
        }
    }

    fn with_ctx<R>(f: impl FnOnce(&mut Ctx, &sc_core::Workspace) -> R) -> R {
        let dir = tempfile::tempdir().unwrap();
        let st = StyleSystem::default();
        let pandoc = lore_math::Pandoc::default();
        let mut cx = Ctx { st: &st, pandoc: &pandoc, macros: BTreeMap::new(), warnings: vec![], deck_dir: dir.path().to_path_buf(), omml: BTreeMap::new() };
        let ws = sc_core::Workspace::new(dir.path(), None);
        f(&mut cx, &ws)
    }

    fn names(o: &Object, out: &mut Vec<String>) {
        out.push(o.name.clone());
        if let Kind::Group(g) = &o.kind {
            g.children.iter().for_each(|c| names(c, out));
        }
    }

    #[test]
    fn a_chain_of_years_is_drawn_as_a_timeline() {
        let p = with_ctx(|cx, ws| flow_picture(cx, ws, &labels(&["2015 first model", "2018 larger data", "2021 cohort"])).unwrap());
        let mut n = vec![];
        names(&p, &mut n);
        assert!(n.iter().any(|s| s.starts_with("flow:timeline/")), "{n:?}");
        assert!(!n.iter().any(|s| s.ends_with("/n1")), "{n:?}");
    }

    #[test]
    fn a_chain_of_steps_is_still_boxes_and_arrows() {
        let p = with_ctx(|cx, ws| flow_picture(cx, ws, &labels(&["Collect", "Train", "Test"])).unwrap());
        let mut n = vec![];
        names(&p, &mut n);
        assert!(n.iter().any(|s| s.starts_with("flow:chain/n1")), "{n:?}");
        assert!(!n.iter().any(|s| s.starts_with("flow:timeline/")), "{n:?}");
    }

    #[test]
    fn quarters_and_chinese_stages_are_timelines() {
        let q = as_timeline(&labels(&["Q1: 收集資料", "Q2: 建立基準", "Q3: 加入新方法", "Q4: 完整驗證"])).unwrap();
        assert_eq!(q.len(), 4);
        assert_eq!(q[0], ("Q1".into(), "收集資料".into()));
        let zh = as_timeline(&labels(&["第一階段：小量試跑", "第二階段：完整訓練"])).unwrap();
        assert_eq!(zh[0], ("第一階段".into(), "小量試跑".into()));
    }

    #[test]
    fn diagram_cards_and_compare_render_native_shapes() {
        let dsl = "fig arch\npanel a \"1. 輸入\" dir=right\n  raw: box \"原始資料\"\n  enc: box \"編碼器\"\n  raw -> enc\nend\npanel b \"2. 模型\" dir=right\n  fuse: box \"融合\"\n  pred: box \"預測\"\n  fuse -> pred\nend\n";
        let pic = with_ctx(|cx, ws| diagram_picture(cx, ws, dsl).unwrap());
        let mut n = vec![];
        names(&pic, &mut n);
        assert!(n.iter().any(|s| s.contains("raw")), "{n:?}");
        assert!(n.iter().any(|s| s.contains("pred")), "{n:?}");

        let f = Frame::new(365_760, 1_085_278, 8_412_480, 2_200_000);
        let cards = with_ctx(|cx, _| cards_objects(cx, &f, &[vec!["情境 A".into(), "只改變輸入".into()], vec!["情境 B".into(), "只改變模型".into()], vec!["情境 C".into(), "兩者並存".into()]], "body"));
        assert_eq!(cards.len(), 9); // 3 cards × (bg + accent bar + text)

        let cmp = with_ctx(|cx, _| compare_objects(cx, &f, &[vec!["前一版".into(), "單一輸入".into()], vec!["這一版".into(), "多個輸入".into()]], "body"));
        assert_eq!(cmp.len(), 6); // 2 columns × (bg + header + body)
    }
}
