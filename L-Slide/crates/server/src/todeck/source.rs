//! `source`: the paper's material (sections, figures, tables, equations with labels,
//! references) from an L-Paper LaTeX folder or an L-Reader PDF, read-only, and where
//! L-Paper's papers are.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lore_docsrc::{AssetCatalog, AssetKind};
use lore_notation::Notation;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::reader::{Reader, png_size};

// ── Where the papers are ─────────────────────────────────────────────────────

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.trim().is_empty())
}

/// The OS settings folder (what `dirs::config_dir` returns).
fn config_dir() -> Option<PathBuf> {
    let home = env("HOME").or_else(|| env("USERPROFILE")).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Application Support"))
    } else if cfg!(windows) {
        env("APPDATA").map(PathBuf::from)
    } else {
        env("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| home.map(|h| h.join(".config")))
    }
}

/// `key = "…"` at the top level of a small TOML file.
fn toml_top(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            break;
        }
        let Some(rest) = l.strip_prefix(key) else { continue };
        let Some(v) = rest.trim_start().strip_prefix('=') else { continue };
        let v = v.trim();
        let q = v.chars().next()?;
        if q != '"' && q != '\'' {
            return None;
        }
        let end = v[1..].find(q)?;
        return Some(v[1..1 + end].to_string()).filter(|s| !s.is_empty());
    }
    None
}

/// L-Paper's workspace, found like L-Paper does (read-only here):
/// `PAPERCOMPOSER_WORKSPACE` → `workspace_path` in its config.toml → LoreForge `private/PaperComposer`.
pub(crate) fn pc_workspace(home: &lore_home::Home) -> Option<PathBuf> {
    if let Some(w) = env("PAPERCOMPOSER_WORKSPACE") {
        return Some(PathBuf::from(w));
    }
    let cfg = config_dir().map(|d| d.join("PaperComposer/config.toml"));
    if let Some(w) = cfg.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| toml_top(&t, "workspace_path")) {
        return Some(PathBuf::from(w));
    }
    home.app_dir("PaperComposer")
}

/// Folders L-Paper opened where they live (`opened.toml`: `[[paper]] path = "…"`).
fn pc_opened() -> Vec<PathBuf> {
    let file = env("PAPERCOMPOSER_OPENED").map(PathBuf::from).or_else(|| config_dir().map(|d| d.join("PaperComposer/opened.toml")));
    let Some(text) = file.and_then(|f| std::fs::read_to_string(f).ok()) else { return vec![] };
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("path").map(str::trim))
        .filter_map(|v| v.strip_prefix('=').map(str::trim))
        .filter_map(|v| v.strip_prefix('"').and_then(|v| v.strip_suffix('"')))
        .map(|v| PathBuf::from(v.replace("\\\\", "\\")))
        .collect()
}

/// A LaTeX paper folder: has a main .tex (`lore_docsrc::latex::find_main`).
pub(crate) fn is_paper(dir: &Path) -> bool {
    dir.is_dir() && lore_docsrc::latex::find_main(dir).is_ok()
}

/// `\title{…}` of the main file, else the folder name.
fn quick_title(dir: &Path) -> String {
    let main = lore_docsrc::latex::find_main(dir).ok().and_then(|m| std::fs::read_to_string(dir.join(m)).ok()).unwrap_or_default();
    let t = main.find("\\title").and_then(|i| {
        let s = &main[i + 6..];
        let s = &s[s.find('{')? + 1..];
        let mut depth = 1;
        let end = s.char_indices().find(|&(_, c)| {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
            }
            depth == 0
        })?;
        Some(lore_docsrc::latex::plain::tidy(&s[..end.0]))
    });
    t.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
}

/// L-Paper's papers: the workspace's `papers/*` and the folders it opened.
pub fn pc_papers(home: &lore_home::Home) -> Vec<Value> {
    let mut dirs: Vec<PathBuf> = vec![];
    if let Some(ws) = pc_workspace(home) {
        let mut v: Vec<PathBuf> = std::fs::read_dir(ws.join("papers")).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        dirs.extend(v);
    }
    dirs.extend(pc_opened());
    let mut seen = BTreeSet::new();
    dirs.into_iter()
        .filter(|d| is_paper(d) && seen.insert(d.clone()))
        .map(|d| json!({ "path": d, "title": quick_title(&d), "name": d.file_name().map(|n| n.to_string_lossy().to_string()) }))
        .collect()
}

// ── Material ─────────────────────────────────────────────────────────────────

/// A picture of the paper. In a checkpoint the bytes are a file of the job folder
/// (`img/<file>`), written by [`Material::save_images`] and read back by [`Material::load_images`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Img {
    #[serde(skip)]
    pub bytes: Vec<u8>,
    #[serde(default)]
    pub file: String,
    pub ext: String,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Fig {
    pub id: String,
    pub caption: String,
    pub image: Option<Img>,
    /// Table cells (LaTeX tables; a PDF's table from its own text, `extract.rs`).
    pub grid: Option<Vec<Vec<String>>>,
    /// Where it is in the PDF: page (1-based) and `[x0, y0, x1, y1]` page fractions.
    pub page: Option<u32>,
    pub bbox: Option<[f64; 4]>,
    /// The printed number (`1`, `II`).
    pub number: String,
    /// Raw text preview extracted from the PDF inside this table's box when `grid` is None
    /// (so the outline planner still knows what the table contains even when shown as an image).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text_preview: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Eq {
    pub id: String,
    pub latex: String,
    pub label: Option<String>,
    /// Where it is in the PDF (L-Reader): page and `[x0, y0, x1, y1]` page fractions.
    pub page: Option<u32>,
    pub bbox: Option<[f64; 4]>,
    /// How the LaTeX was read: `text` (the PDF's text), `vision` (a model read the crop),
    /// `picture` (no reliable LaTeX: the slide shows `image`, the crop).
    pub read: String,
    pub image: Option<Img>,
}

impl Eq {
    /// LaTeX a slide may show as an equation (not a picture-only one).
    pub fn usable(&self) -> bool {
        self.read != "picture" && !self.latex.trim().is_empty()
    }
}

/// A symbol of the paper for the notes under an equation: its LaTeX and meaning, in the
/// paper's registry language (`meaning`, the author's) and in English (`meaning_en`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SymbolNote {
    pub latex: String,
    pub meaning: Option<String>,
    pub meaning_en: Option<String>,
}

impl<'de> Deserialize<'de> for SymbolNote {
    /// Also the older `[latex, meaning]` pairs of a saved job.
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum In {
            Pair(String, String),
            Full {
                latex: String,
                #[serde(default)]
                meaning: Option<String>,
                #[serde(default)]
                meaning_en: Option<String>,
            },
        }
        Ok(match In::deserialize(d)? {
            In::Pair(latex, m) => {
                let zh = m.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
                SymbolNote { latex, meaning: zh.then(|| m.clone()), meaning_en: (!zh).then_some(m) }
            }
            In::Full { latex, meaning, meaning_en } => SymbolNote { latex, meaning, meaning_en },
        })
    }
}

/// A high-signal highlight/note or quote the presenter saved in L-Reader while reading.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReaderNote {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// A Q&A turn from L-Reader's `chat.json` (what the presenter asked while reading).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReaderQa {
    pub question: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub answer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
}

/// Relevance-filtered, bounded reading context loaded read-only from L-Reader's per-paper
/// files (`annotations.json`, `quotes.json`, `chat.json`, `reading.json`, `nouns.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReaderContext {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<ReaderNote>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quotes: Vec<ReaderNote>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub qa: Vec<ReaderQa>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread_paras: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub specialist_terms: Vec<String>,
}

/// Everything the plan and the build use, from either source.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Material {
    pub title: String,
    pub authors: Vec<String>,
    pub venue: String,
    pub year: String,
    pub keywords: Vec<String>,
    pub abstract_text: String,
    pub sections: Vec<(String, String)>,
    pub figures: Vec<Fig>,
    pub tables: Vec<Fig>,
    pub equations: Vec<Eq>,
    /// Bibliography key → short `Ref:` text.
    pub refs: BTreeMap<String, String>,
    /// `Ref:` line of the paper itself (cover).
    pub self_ref: String,
    /// The paper's own notation file (L-Paper) — registered into the deck with its ids.
    pub notation: Notation,
    /// L-Reader's symbols.json (its rows are registered through `reader::register_into`).
    pub lr_symbols: Option<Value>,
    /// Relevance-filtered reading context from L-Reader (highlights, notes, quotes, Q&A, specialist terms).
    #[serde(default)]
    pub reader: ReaderContext,
    /// Symbols of the paper's registry, for the notes under an equation.
    pub symbols: Vec<SymbolNote>,
    /// Pages of the PDF (L-Reader papers).
    pub pages: u32,
    /// Name for the deck folder.
    pub slug: String,
    /// What could not be read from the paper as it is (a figure without a picture, an
    /// equation shown as its crop …): the job's warnings, never dropped silently.
    pub warnings: Vec<String>,
    /// From L-Lab's record ([`from_lab`]): a study, not a paper.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lab: bool,
    /// From a media/asset folder ([`from_folder`]): a general presentation, not an academic paper.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
}

/// Width and height of a JPEG (SOFn marker).
pub fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = b[i + 1];
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

/// Width and height of a GIF (`GIF87a` / `GIF89a` logical screen descriptor).
pub fn gif_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 10 || (&b[0..6] != b"GIF87a" && &b[0..6] != b"GIF89a") {
        return None;
    }
    let w = u16::from_le_bytes([b[6], b[7]]) as u32;
    let h = u16::from_le_bytes([b[8], b[9]]) as u32;
    (w > 0 && h > 0).then_some((w, h))
}

/// Width and height of a WebP (`VP8 `, `VP8L`, or `VP8X` chunk).
pub fn webp_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 30 || &b[0..4] != b"RIFF" || &b[8..12] != b"WEBP" {
        return None;
    }
    match &b[12..16] {
        b"VP8 " => {
            if b[23] == 0x9d && b[24] == 0x01 && b[25] == 0x2a {
                let w = (u16::from_le_bytes([b[26], b[27]]) & 0x3fff) as u32;
                let h = (u16::from_le_bytes([b[28], b[29]]) & 0x3fff) as u32;
                (w > 0 && h > 0).then_some((w, h))
            } else {
                None
            }
        }
        b"VP8L" => {
            if b[20] != 0x2f {
                return None;
            }
            let bits = u32::from_le_bytes([b[21], b[22], b[23], b[24]]);
            let w = (bits & 0x3fff) + 1;
            let h = ((bits >> 14) & 0x3fff) + 1;
            Some((w, h))
        }
        b"VP8X" => {
            let w = (b[24] as u32 | ((b[25] as u32) << 8) | ((b[26] as u32) << 16)) + 1;
            let h = (b[27] as u32 | ((b[28] as u32) << 8) | ((b[29] as u32) << 16)) + 1;
            Some((w, h))
        }
        _ => None,
    }
}

pub(crate) fn img_from(bytes: Vec<u8>, ext: &str) -> Option<Img> {
    let ext_low = ext.to_ascii_lowercase();
    let (w, h) = match ext_low.as_str() {
        "png" => png_size(&bytes)?,
        "jpg" | "jpeg" => jpeg_size(&bytes)?,
        "gif" => gif_size(&bytes)?,
        "webp" => webp_size(&bytes)?,
        _ => return None,
    };
    let kept_ext = if ext_low == "jpeg" { "jpg".into() } else { ext_low };
    Some(Img { bytes, file: String::new(), ext: kept_ext, w, h })
}

/// True for supported raster/animated presentation media files (skipping hidden & lock files).
pub fn is_media_file(p: &Path) -> bool {
    if !p.is_file() {
        return false;
    }
    if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.') || n.starts_with("~$")) {
        return false;
    }
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "gif" | "png" | "jpg" | "jpeg" | "webp"))
}

/// Deterministically sorted media files inside `dir` (top-level plus immediate standard asset
/// subdirectories like `assets/`, `images/`, `media/`, `gifs/`, skipping hidden entries).
pub fn media_files_in(dir: &Path) -> Vec<PathBuf> {
    if !dir.is_dir() {
        return vec![];
    }
    let mut out = vec![];
    let mut subdirs = vec![];
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = entry.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with('.') || name.starts_with("~$") {
            continue;
        }
        if is_media_file(&p) {
            out.push(p);
        } else if p.is_dir() && matches!(name.to_ascii_lowercase().as_str(), "assets" | "images" | "media" | "figures" | "gifs" | "gif") {
            subdirs.push(p);
        }
    }
    subdirs.sort();
    for sd in subdirs {
        let mut sub_hits: Vec<PathBuf> = std::fs::read_dir(sd)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_media_file(p))
            .collect();
        sub_hits.sort();
        out.extend(sub_hits);
    }
    out.sort();
    out
}

/// True if `dir` is a directory containing at least one presentation media file (`.gif`/`.png`/`.jpg`/`.jpeg`/`.webp`).
pub fn is_media_folder(dir: &Path) -> bool {
    !media_files_in(dir).is_empty()
}

/// A media/asset folder as presentation material: preserves animated GIFs and other raster files
/// verbatim (never transcoding GIF → PNG), reads real pixel dimensions from headers, and picks up
/// optional `brief.md`, `outline.md`, `README.md`, or `outline*.json` context files.
pub fn from_folder(dir: &Path, user_brief: Option<&str>) -> Result<Material, String> {
    if !dir.is_dir() {
        return Err(format!("找不到資料夾：{}", dir.display()));
    }
    let media = media_files_in(dir);
    let mut m = Material { folder: true, ..Default::default() };

    // 1. Collect optional context files (`brief.md`, `outline.md`, `README.md`, `outline*.json`).
    let mut ctx_files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            if !p.is_file() {
                return false;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else { return false };
            if name.starts_with('.') {
                return false;
            }
            let low = name.to_ascii_lowercase();
            matches!(low.as_str(), "brief.md" | "outline.md" | "readme.md" | "notes.md")
                || (low.starts_with("outline") && low.ends_with(".json"))
        })
        .collect();
    ctx_files.sort();

    let mut title_from_ctx: Option<String> = None;
    for path in ctx_files {
        let fname = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            m.warnings.push(format!("無法讀取參考檔 {fname}"));
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if title_from_ctx.is_none() {
            if fname.to_ascii_lowercase().ends_with(".json") {
                if let Ok(v) = serde_json::from_str::<Value>(trimmed)
                    && let Some(t) = v.get("title").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty())
                {
                    title_from_ctx = Some(t.to_string());
                }
            } else if let Some(h) = trimmed.lines().find_map(|l| l.trim().strip_prefix("# ").map(str::trim)).filter(|t| !t.is_empty()) {
                title_from_ctx = Some(h.to_string());
            }
        }
        m.sections.push((fname, trimmed.to_string()));
    }

    if let Some(ub) = user_brief.map(str::trim).filter(|s| !s.is_empty()) {
        m.abstract_text = ub.to_string();
    } else if let Some((_, first)) = m.sections.first() {
        m.abstract_text = super::plan::clip(first, 1500);
    }

    // 2. Scan media files preserving raw bytes & real extension (never converting GIF to PNG).
    let mut used_ids: BTreeSet<String> = BTreeSet::new();
    for (idx, path) in media.iter().enumerate() {
        let fname = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                m.warnings.push(format!("{fname} 讀取失敗：{e}"));
                continue;
            }
        };
        let Some(im) = img_from(bytes, &ext) else {
            m.warnings.push(format!("{fname} 無法解析圖片尺寸，已略過"));
            continue;
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let base_id = safe_name(&stem);
        let base_id = if base_id == "_" { format!("fig_{:02}", idx + 1) } else { base_id };
        let mut id = base_id.clone();
        let mut n = 2usize;
        while !used_ids.insert(id.clone()) {
            id = format!("{base_id}_{n}");
            n += 1;
        }
        let label = stem.replace(['_', '-'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
        let caption = format!("{fname} — {label} ({}, {}×{})", im.ext.to_ascii_uppercase(), im.w, im.h);
        m.figures.push(Fig { id, caption, image: Some(im), ..Default::default() });
    }

    if m.figures.is_empty() && m.sections.is_empty() && m.abstract_text.is_empty() {
        return Err("資料夾裡找不到圖片／GIF 或簡報說明素材".into());
    }

    m.title = title_from_ctx
        .or_else(|| dir.file_name().map(|n| n.to_string_lossy().to_string()).filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| "Presentation".into());
    m.slug = slug(&m.title);
    Ok(m)
}

/// A figure file of the paper as a picture: PNG / JPEG as they are, a PDF figure's first
/// page through `pdftoppm` (rendered into `cache`, never next to the paper).
fn figure_file(path: &Path, cache: &Path) -> Option<Img> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" => img_from(std::fs::read(path).ok()?, &ext),
        "pdf" => {
            let tool = crate::reader::pdftoppm()?;
            let bytes = std::fs::read(path).ok()?;
            let key = format!("{:016x}", lore_canvas::fnv(&bytes));
            let png = crate::reader::render_page(&tool, path, &key, 1, 200, cache).ok()?;
            img_from(png, "png")
        }
        _ => None,
    }
}

/// `Surname et al., Title, Venue, Year.` from BibTeX fields.
pub(crate) fn short_ref(fields: &BTreeMap<String, String>, text: &str) -> String {
    let f = |k: &str| fields.get(k).map(|v| lore_docsrc::latex::plain::tidy(&v.replace(['{', '}'], ""))).unwrap_or_default();
    let authors = f("author");
    if authors.is_empty() {
        return text.trim().to_string();
    }
    let list: Vec<&str> = authors.split(" and ").map(str::trim).filter(|a| !a.is_empty()).collect();
    let surname = |a: &str| a.split(',').next().map(str::trim).filter(|_| a.contains(',')).map(String::from).unwrap_or_else(|| a.split_whitespace().last().unwrap_or(a).to_string());
    let who = match list.len() {
        0 => String::new(),
        1 => surname(list[0]),
        2 => format!("{} and {}", surname(list[0]), surname(list[1])),
        _ => format!("{} et al.", surname(list[0])),
    };
    let venue = [f("journal"), f("booktitle")].into_iter().find(|v| !v.is_empty()).unwrap_or_default();
    [who, f("title"), venue, f("year")].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
}

/// A folder name from a title: letters, digits and dashes, at most ~6 words.
pub fn slug(title: &str) -> String {
    let s: String = title.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let words: Vec<&str> = s.split_whitespace().take(6).collect();
    let out = words.join("-");
    if out.is_empty() { "paper-report".into() } else { out }
}

fn paragraphs_of(cat: &AssetCatalog) -> Vec<(String, String)> {
    cat.sections
        .iter()
        .filter(|s| !s.paragraphs.is_empty())
        .map(|s| {
            let head = match &s.number {
                Some(n) => format!("{n} {}", s.title),
                None => s.title.clone(),
            };
            (head, s.paragraphs.join("\n"))
        })
        .collect()
}

/// A cell of L-Paper's 999 mode: a result still to come (`pc_core::draft::pending::PLACEHOLDER_NUM`).
/// Without this the audience reads a success rate of 999.
fn is_999(cell: &str) -> bool {
    matches!(cell.trim().trim_end_matches('%').trim(), "999" | "999.0" | "999.00")
}

/// An L-Paper paper folder (LaTeX). `cache`: where rendered figure PDFs go.
pub fn from_latex(dir: &Path, cache: &Path) -> Result<Material, String> {
    let cat = lore_docsrc::latex::extract_dir(dir).map_err(|e| format!("讀不到論文：{e}"))?;
    let mut m = Material {
        title: cat.meta.title.clone(),
        authors: cat.meta.authors.clone(),
        keywords: cat.meta.keywords.clone(),
        abstract_text: cat.meta.abstract_text.clone().unwrap_or_default(),
        sections: paragraphs_of(&cat),
        ..Default::default()
    };
    if m.title.trim().is_empty() {
        m.title = quick_title(dir);
    }
    for a in &cat.assets {
        match a.kind {
            AssetKind::Figure => {
                let image = a.files.iter().find_map(|f| figure_file(&dir.join(f), cache));
                m.figures.push(Fig { id: a.id.clone(), caption: a.caption.clone().unwrap_or_default(), image, ..Default::default() });
            }
            // 待補 cells (`\pendingcell{P1}{…}`, or the 999 a submission carries) stay marks: `[pending]`, never a number
            AssetKind::Table => m.tables.push(Fig {
                id: a.id.clone(),
                caption: a.caption.clone().unwrap_or_default(),
                image: None,
                grid: a.grid.clone().filter(|g| !g.is_empty()).map(|g| g.into_iter().map(|r| r.into_iter().map(|c| if is_999(&c) { "[pending]".into() } else { lore_notation::pending::to_plain(&c) }).collect()).collect()),
                ..Default::default()
            }),
            AssetKind::Equation => {
                if let Some(t) = a.text.as_deref().filter(|t| !t.trim().is_empty()) {
                    m.equations.push(Eq { id: a.id.clone(), latex: t.trim().to_string(), label: a.label.clone(), read: "text".into(), ..Default::default() });
                }
            }
            _ => {}
        }
    }
    let waiting = m.tables.iter().filter_map(|t| t.grid.as_ref()).flatten().flatten().filter(|c| *c == "[pending]").count();
    if waiting > 0 {
        m.warnings.push(format!("表格裡有 {waiting} 格還沒有結果，投影片寫 [pending]"));
    }
    for r in &cat.references {
        m.refs.insert(r.key.clone(), short_ref(&r.fields, &r.text));
    }
    m.notation = Notation::load(&dir.join("notation.json")).unwrap_or_default();
    // the author's own `\newcommand`s are known only inside the paper: an equation with one was left off its page
    if let Ok(doc) = lore_notation::Document::load(dir) {
        let mut own = lore_notation::scan::document_macros(&doc.text);
        own.retain(|name, _| !lore_notation::macros::scan_macros(&m.notation).contains_key(name));
        for e in &mut m.equations {
            e.latex = lore_notation::scan::expand_text(&e.latex, &own);
        }
    }
    m.symbols = m
        .notation
        .entries
        .iter()
        .filter(|e| matches!(e.kind(), lore_notation::Kind::Symbol | lore_notation::Kind::Operator))
        .filter_map(|e| Some(SymbolNote { latex: e.latex.clone()?, meaning: e.meaning.clone(), meaning_en: e.meaning_en.clone() }))
        .filter(|n| n.meaning.is_some() || n.meaning_en.is_some())
        .collect();
    let who = match m.authors.len() {
        0 => String::new(),
        1 => m.authors[0].clone(),
        _ => format!("{} et al.", m.authors[0]),
    };
    m.self_ref = format!("Ref: {}", [who, m.title.clone()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", "));
    m.slug = slug(&m.title);
    Ok(m)
}

/// L-Lab's record as material (what its `GET /api/studies/{sid}/export/lore-json` answers; the contract
/// is in `crate::research`): the question as the abstract, one section per experiment, the plan and what
/// happened, the result tables as `tab1`, `tab2`, … with their cells as they are. An experiment without a
/// result is written as planned and is a line of `warnings`. `Err`: not such a record, or one without
/// experiments.
pub fn from_lab(bundle: &Value) -> Result<Material, String> {
    let record = &bundle["record"];
    let experiments = list(&record["experiments"]);
    if !record.is_object() {
        return Err("這不是 L-Lab 匯出的實驗紀錄".into());
    }
    if experiments.iter().all(|e| text(&e["title"]).is_empty() && text(&e["change"]).is_empty()) {
        return Err("實驗紀錄裡沒有實驗".into());
    }
    let summary = text(&record["summary"]);
    let mut m = Material { lab: true, title: lab_title(&summary, &experiments[0]), abstract_text: summary, ..Default::default() };
    for (i, e) in experiments.iter().enumerate() {
        let [id, title, change, purpose, metrics, result] = ["id", "title", "change", "purpose", "metrics", "result"].map(|k| text(&e[k]));
        let id = if id.is_empty() { format!("E{}", i + 1) } else { id };
        let head = format!("{id} {title}").trim().to_string();
        // 999 (`?` in an older record) is L-Lab's mark for a result still to come
        let planned = result.is_empty() || result == "?" || result == "999";
        if planned {
            m.warnings.push(format!("{head}：還沒有結果，當作規畫中"));
        }
        let unsure = if e["purpose_sure"] == false && !purpose.is_empty() { " (not confirmed)" } else { "" };
        let result = if planned { "planned (no result yet)".to_string() } else { result };
        let body: Vec<String> = [("Change", change), ("Purpose", format!("{purpose}{unsure}")), ("Metrics", metrics), ("Result", result)]
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}: {v}"))
            .collect();
        m.sections.push((head, body.join("\n")));
    }
    if let Some(n) = bundle["pending_count"].as_u64().filter(|n| *n > 0) {
        m.warnings.push(format!("紀錄裡有 {n} 個待補的結果"));
    }
    let mut notes = vec![];
    for (i, t) in list(&record["tables"]).iter().enumerate() {
        let caption = text(&t["caption"]);
        let columns: Vec<String> = list(&t["columns"]).iter().map(cell).collect();
        let rows: Vec<Vec<String>> = list(&t["rows"]).iter().map(|r| list(r).iter().map(cell).map(|c| if c.trim() == "999" { "?".into() } else { c }).collect()).collect();
        if columns.is_empty() || rows.is_empty() || rows.iter().any(|r| r.len() != columns.len()) {
            m.warnings.push(format!("表格「{caption}」是空的或欄數不對，沒有放"));
            continue;
        }
        let id = format!("tab{}", i + 1);
        let from: Vec<String> = list(&t["from"]).iter().map(text).collect();
        notes.push(format!("{id}: {caption}. {} (from {})", text(&t["note"]), from.join(", ")));
        m.tables.push(Fig { id, caption, grid: Some(std::iter::once(columns).chain(rows).collect()), ..Default::default() });
    }
    for x in list(&record["methods"]) {
        let known: Vec<String> = text(&x["text"]).lines().filter(|l| !l.ends_with(": 999")).map(String::from).chain(list(&x["equations"]).iter().map(|e| format!("${}$", text(e)))).collect();
        if !known.is_empty() {
            m.sections.push((text(&x["title"]), known.join("\n")));
        }
    }
    let timeline = list(&record["timeline"]).iter().map(|s| format!("{}. {}; observed: {}; changed: {}", text(&s["step"]), text(&s["what"]), text(&s["observed"]), text(&s["changed"]))).collect();
    let thoughts = list(&record["thoughts"])
        .iter()
        .map(|t| {
            let about: Vec<String> = list(&t["about"]).iter().map(text).collect();
            let about = if about.is_empty() { String::new() } else { format!(" (about {})", about.join(", ")) };
            format!("- {}{about}", text(&t["text"]))
        })
        .collect();
    let conflicts = list(&record["conflicts"]).iter().map(text).collect();
    for (head, lines) in [("Result tables", notes), ("Timeline", timeline), ("Thoughts", thoughts), ("Conflicts", conflicts)] {
        let lines: Vec<String> = lines;
        if !lines.is_empty() {
            m.sections.push((head.into(), lines.join("\n")));
        }
    }
    m.slug = slug(&m.title);
    Ok(m)
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// A table cell as it is; a number as it is written.
fn cell(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn text(v: &Value) -> String {
    cell(v).trim().to_string()
}

/// The record has no title: the study's name in L-Lab's stock summary, else the summary's first
/// line, else the first experiment's title.
fn lab_title(summary: &str, first: &Value) -> String {
    let line = summary.lines().next().unwrap_or("").trim();
    let line = line.strip_prefix("研究「").and_then(|x| x.strip_suffix("」的結構化實驗紀錄。")).unwrap_or(line);
    let line = if line.is_empty() { text(&first["title"]) } else { line.to_string() };
    super::plan::clip(&line, 60)
}

/// An L-Reader paper (its library PDF): crops through lore-docsrc's PDF extraction.
pub fn from_lorereader(r: &Reader, sha: &str, cache: &Path) -> Result<Material, String> {
    let meta = r.paper_json(sha).ok_or("L-Reader 沒有這篇論文")?;
    let pdf = r.pdf(sha).ok_or("L-Reader 的書庫裡沒有這篇的 PDF")?;
    let out = cache.join(sha);
    let mut o = lore_docsrc::pdf::PdfOptions::new(&out);
    o.crop_dpi = 200;
    let cat = lore_docsrc::pdf::extract(&pdf, &o).map_err(|e| format!("PDF 無法分析：{e}"))?;
    let s = |k: &str| meta.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let authors: Vec<String> = match meta.get("authors") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
        Some(Value::String(x)) => x.split([';', '\n']).map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect(),
        _ => cat.meta.authors.clone(),
    };
    let year = match meta.get("year") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(x)) => x.clone(),
        _ => String::new(),
    };
    let mut m = Material {
        title: crate::reader::title_of(&meta),
        authors,
        venue: s("venue"),
        year,
        keywords: cat.meta.keywords.clone(),
        abstract_text: cat.meta.abstract_text.clone().unwrap_or_default(),
        sections: paragraphs_of(&cat),
        self_ref: crate::reader::ref_line(&meta),
        lr_symbols: r.symbols_json(sha),
        ..Default::default()
    };
    // Safety net: if heading detection yielded no sections (or nearly empty text, e.g. memos,
    // proposals, or non-standard layouts), fall back to full text grouped by page so the
    // outline planner never plans blindly from the title alone.
    let body_chars: usize = m.sections.iter().map(|(_, t)| t.chars().count()).sum();
    if body_chars < 200 {
        if let Ok(pages) = lore_docsrc::pdf::table::text_pages(&pdf) {
            let mut fallback: Vec<(String, String)> = vec![];
            for pg in pages {
                let text = pg
                    .lines
                    .iter()
                    .map(|l| l.squeezed())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                if !text.is_empty() {
                    fallback.push((format!("第 {} 頁", pg.number), text));
                }
            }
            if !fallback.is_empty() {
                m.sections = fallback;
            }
        }
    }
    let crop = |a: &lore_docsrc::Asset| a.crop.as_ref().and_then(|c| std::fs::read(out.join(c)).ok()).and_then(|b| img_from(b, "png"));
    // where the detector saw it (a proposal for the model that looks at the pages, `extract.rs`)
    let place = |a: &lore_docsrc::Asset| {
        let pg = cat.pages.iter().find(|p| Some(p.number) == a.page)?;
        let b = a.bbox.as_ref()?;
        (pg.width > 0.0 && pg.height > 0.0).then(|| [b.x0 / pg.width, b.y0 / pg.height, b.x1 / pg.width, b.y1 / pg.height])
    };
    m.pages = cat.pages.len() as u32;
    for a in &cat.assets {
        let fig = || Fig { id: a.id.clone(), caption: a.caption.clone().unwrap_or_default(), image: crop(a), grid: None, page: a.page, bbox: place(a), number: a.number.clone().unwrap_or_default(), text_preview: String::new() };
        match a.kind {
            AssetKind::Figure => m.figures.push(fig()),
            AssetKind::Table => m.tables.push(fig()),
            _ => {}
        }
    }
    // equations: L-Reader's own LaTeX (symbols.json), ids and numbers kept
    if let Some(v) = &m.lr_symbols {
        m.equations = lr_equations(v);
        m.symbols = lr_symbol_notes(v);
    }
    for r in &cat.references {
        m.refs.insert(r.key.clone(), r.text.trim().to_string());
    }
    let query = format!(
        "{} {} {}",
        m.title,
        m.abstract_text,
        m.sections.iter().map(|(h, _)| h.as_str()).collect::<Vec<_>>().join(" ")
    );
    m.reader = lr_reader_context(r, sha, &query);
    m.slug = slug(&m.title);
    Ok(m)
}

/// L-Reader specialist ("red") noun categories (`L-Reader/crates/core/src/nouns.rs`).
const LR_SPECIALIST: [&str; 6] = ["方法", "指標", "資料集", "統計", "臨床／解剖", "其他術語"];
const MAX_READER_NOTES_AND_QUOTES: usize = 8;
const MAX_READER_QA: usize = 5;
const MAX_READER_UNREAD: usize = 5;
const MAX_READER_TERMS: usize = 60;

/// Load and relevance-filter L-Reader's per-paper reading files (read-only, non-fatal if missing).
pub fn lr_reader_context(r: &Reader, sha: &str, query: &str) -> ReaderContext {
    extract_reader_context(
        r.annotations_json(sha).as_ref(),
        r.quotes_json(sha).as_ref(),
        r.chat_json(sha).as_ref(),
        r.reading_json(sha).as_ref(),
        r.paragraphs_json(sha).as_ref(),
        r.nouns_json(sha).as_ref(),
        query,
    )
}

/// Pure extraction and Top-K relevance filtering of L-Reader's reading files.
pub fn extract_reader_context(
    annotations: Option<&Value>,
    quotes: Option<&Value>,
    chat: Option<&Value>,
    reading: Option<&Value>,
    paragraphs: Option<&Value>,
    nouns: Option<&Value>,
    query: &str,
) -> ReaderContext {
    let q_toks = crate::deckvoice::tokens(query);
    let score_of = |s: &str| crate::deckvoice::tokens(s).intersection(&q_toks).count();
    let clip = super::plan::clip;

    // 1. Annotations & Quotes combined, bounded to MAX_READER_NOTES_AND_QUOTES highest-signal items.
    //    (User-written notes receive strong priority over bare highlights.)
    #[derive(Clone)]
    struct Cand {
        is_quote: bool,
        score: usize,
        order: usize,
        item: ReaderNote,
    }
    let mut cands: Vec<Cand> = vec![];
    let mut order = 0usize;
    if let Some(a) = annotations {
        for x in a["annotations"].as_array().into_iter().flatten() {
            let text = crate::reader::clean(x["quote"]["exact"].as_str().unwrap_or(""));
            let note = x["note"].as_str().unwrap_or("").trim().to_string();
            if text.is_empty() && note.is_empty() {
                continue;
            }
            let page = x["page"].as_u64().map(|p| p as u32);
            let boost = if !note.is_empty() { 10 } else { 1 };
            let sc = boost + score_of(&format!("{text} {note}"));
            cands.push(Cand {
                is_quote: false,
                score: sc,
                order,
                item: ReaderNote { page, text: clip(&text, 240), note: clip(&note, 200) },
            });
            order += 1;
        }
    }
    if let Some(q) = quotes {
        for x in q["quotes"].as_array().into_iter().flatten() {
            let text = crate::reader::clean(x["text"].as_str().unwrap_or(""));
            let note = x["note"].as_str().unwrap_or("").trim().to_string();
            if text.is_empty() {
                continue;
            }
            let page = x["page"].as_u64().map(|p| p as u32);
            // Explicitly saved quotes are strong signals (user chose to clip them).
            let boost = if !note.is_empty() { 12 } else { 6 };
            let sc = boost + score_of(&format!("{text} {note}"));
            cands.push(Cand {
                is_quote: true,
                score: sc,
                order,
                item: ReaderNote { page, text: clip(&text, 240), note: clip(&note, 200) },
            });
            order += 1;
        }
    }
    cands.sort_by(|a, b| b.score.cmp(&a.score).then(a.order.cmp(&b.order)));
    let mut seen_norm = BTreeSet::new();
    let mut notes = vec![];
    let mut kept_quotes = vec![];
    for c in cands {
        if notes.len() + kept_quotes.len() >= MAX_READER_NOTES_AND_QUOTES {
            break;
        }
        let key = crate::deckstyle::norm_text(&format!("{} {}", c.item.text, c.item.note));
        if key.is_empty() || !seen_norm.insert(key) {
            continue;
        }
        if c.is_quote {
            kept_quotes.push(c.item);
        } else {
            notes.push(c.item);
        }
    }

    // 2. Chat Q&A (up to MAX_READER_QA user questions with brief assistant answer if present).
    let mut qa_cands: Vec<(usize, usize, ReaderQa)> = vec![];
    if let Some(c) = chat {
        let msgs = c["messages"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        for (i, m) in msgs.iter().enumerate() {
            if m["role"].as_str() != Some("user") {
                continue;
            }
            let raw_q = m["text"].as_str().unwrap_or("").trim();
            let attach = m["attachments"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|x| x["text"].as_str())
                .map(crate::reader::clean)
                .unwrap_or_default();
            let page = m["attachments"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|x| x["page"].as_u64())
                .map(|p| p as u32);
            let is_default_q = raw_q == "只解釋我卡住的點，不要翻譯整段";
            let question = if raw_q.is_empty() || (is_default_q && !attach.is_empty()) {
                attach.clone()
            } else if !attach.is_empty() {
                format!("{raw_q}（關於：{}）", clip(&attach, 100))
            } else {
                raw_q.to_string()
            };
            if question.trim().is_empty() || (is_default_q && attach.is_empty()) {
                continue;
            }
            let answer = msgs
                .get(i + 1)
                .filter(|n| n["role"].as_str() == Some("assistant"))
                .and_then(|n| n["text"].as_str())
                .map(|t| clip(t.trim(), 180))
                .unwrap_or_default();
            let sc = 2 + score_of(&question) + if !is_default_q { 4 } else { 0 };
            qa_cands.push((sc, i, ReaderQa { question: clip(&question, 220), answer, page }));
        }
    }
    qa_cands.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut qa = vec![];
    let mut seen_q = BTreeSet::new();
    for (_, _, item) in qa_cands {
        if qa.len() >= MAX_READER_QA {
            break;
        }
        if seen_q.insert(crate::deckstyle::norm_text(&item.question)) {
            qa.push(item);
        }
    }

    // 3. Not-yet-understood paragraphs from reading.json + paragraphs.json (up to MAX_READER_UNREAD).
    let mut unread_paras = vec![];
    if let Some(rd) = reading {
        let understood: BTreeSet<String> = rd["understood"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
        // If paragraphs.json has analyses, surface summaries of paragraphs not yet marked understood.
        if let Some(analyses) = paragraphs.and_then(|p| p["analyses"].as_object()) {
            for (pid, a) in analyses {
                if unread_paras.len() >= MAX_READER_UNREAD {
                    break;
                }
                if understood.contains(pid) {
                    continue;
                }
                let snippet = a["point"]
                    .as_str()
                    .or_else(|| a["summary"].as_str())
                    .or_else(|| a["plain"].as_str())
                    .unwrap_or("")
                    .trim();
                if !snippet.is_empty() {
                    unread_paras.push(clip(snippet, 160));
                }
            }
        }
        // Also support explicit `unread` / `stuck` lists if present in reading.json.
        for key in ["unread", "stuck", "unfamiliar"] {
            for v in rd[key].as_array().into_iter().flatten() {
                if unread_paras.len() >= MAX_READER_UNREAD {
                    break;
                }
                let text = v.as_str().or_else(|| v["text"].as_str()).unwrap_or("").trim();
                if !text.is_empty() {
                    unread_paras.push(clip(text, 160));
                }
            }
        }
    }

    // 4. Specialist ("red") terms from nouns.json.
    let mut specialist_terms = vec![];
    if let Some(n) = nouns
        && let Some(cats) = n["categories"].as_object()
    {
        for (term, cat) in cats {
            if specialist_terms.len() >= MAX_READER_TERMS {
                break;
            }
            let t = term.trim();
            if !t.is_empty() && cat.as_str().is_some_and(|c| LR_SPECIALIST.contains(&c)) {
                specialist_terms.push(t.to_string());
            }
        }
    }

    ReaderContext { notes, quotes: kept_quotes, qa, unread_paras, specialist_terms }
}

/// L-Reader's display equations (symbols.json `equations`): the label is the paper's
/// number (`(1)`); a paper bound twice (a manuscript and its marked-up copy) gives every
/// equation twice — the second copy (same LaTeX, or the same number) is left out; an
/// equation without LaTeX is left out.
pub fn lr_equations(v: &Value) -> Vec<Eq> {
    let mut out: Vec<Eq> = vec![];
    let squeeze = |s: &str| s.split_whitespace().collect::<String>();
    for e in v["equations"].as_array().into_iter().flatten() {
        let (Some(id), Some(latex)) = (e["id"].as_str(), e["latex"].as_str()) else { continue };
        let latex = latex.trim();
        if latex.is_empty() {
            continue;
        }
        let label = e["label"].as_str().map(str::to_string).or_else(|| e["number"].as_str().map(|n| format!("({n})"))).filter(|l| !l.trim().is_empty());
        let dup = out.iter().any(|o| o.id == id || squeeze(&o.latex) == squeeze(latex) || (label.is_some() && o.label == label));
        if dup {
            continue;
        }
        let bbox = e["bbox"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).filter(|b| b.len() == 4 && b[2] > b[0] && b[3] > b[1]).map(|b| [b[0], b[1], b[2], b[3]]);
        let page = e["page"].as_u64().map(|p| p as u32);
        out.push(Eq { id: id.to_string(), latex: latex.to_string(), label, page, bbox, read: "text".into(), image: None });
    }
    out
}

/// L-Reader's symbol rows whose meaning can be trusted as it is: graded `certain`, or
/// `defined` by somebody other than its rule-based finder (the author, a model). A meaning
/// only the program found (even with a quote) can be wrong, so it is a candidate that a
/// model must confirm against the equation ([`lr_symbol_candidates`], `extract.rs`); a
/// slide never shows an unconfirmed one.
pub fn lr_symbol_notes(v: &Value) -> Vec<SymbolNote> {
    let s = |e: &Value, k: &str| e[k].as_str().map(str::trim).filter(|x| !x.is_empty()).map(str::to_string);
    v["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["grade"] == "certain" || (e["grade"] == "defined" && e["resolved_by"].as_str().is_some_and(|b| b != "program")))
        .filter_map(|e| Some(SymbolNote { latex: s(e, "latex")?, meaning: s(e, "meaning"), meaning_en: s(e, "meaning_en") }))
        .filter(|n| n.meaning.is_some() || n.meaning_en.is_some())
        .collect()
}

/// A meaning L-Reader's program found for a symbol, with the sentence it took it from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SymbolCandidate {
    pub latex: String,
    pub meaning: String,
    pub quote: String,
}

/// The rows [`lr_symbol_notes`] does not trust but that have a meaning: to be confirmed.
pub fn lr_symbol_candidates(v: &Value) -> Vec<SymbolCandidate> {
    let trusted: BTreeSet<String> = lr_symbol_notes(v).into_iter().map(|n| n.latex).collect();
    let s = |e: &Value, k: &str| e[k].as_str().map(str::trim).filter(|x| !x.is_empty()).map(str::to_string);
    v["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let latex = s(e, "latex").filter(|l| !trusted.contains(l))?;
            let meaning = s(e, "meaning_en").or_else(|| s(e, "meaning"))?;
            let quote = e["evidence"].as_array().into_iter().flatten().find_map(|x| x["quote"].as_str()).unwrap_or("").trim().to_string();
            Some(SymbolCandidate { latex, meaning, quote })
        })
        .collect()
}

impl Material {
    fn pictures_mut(&mut self) -> impl Iterator<Item = (String, &mut Img)> {
        let figs = self.figures.iter_mut().chain(self.tables.iter_mut()).filter_map(|f| Some((f.id.clone(), f.image.as_mut()?)));
        let eqs = self.equations.iter_mut().filter_map(|e| Some((e.id.clone(), e.image.as_mut()?)));
        figs.chain(eqs)
    }

    /// Every picture's bytes into `dir` (`<id>.<ext>`), its file name kept in the picture.
    pub fn save_images(&mut self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        for (id, im) in self.pictures_mut() {
            let name = format!("{}.{}", safe_name(&id), im.ext);
            crate::jobs::write_atomic(&dir.join(&name), &im.bytes)?;
            im.file = name;
        }
        Ok(())
    }

    /// The pictures' bytes back from `dir`; a missing file is an error (the stage is redone).
    pub fn load_images(&mut self, dir: &Path) -> Result<(), String> {
        for (_, im) in self.pictures_mut() {
            im.bytes = std::fs::read(dir.join(&im.file)).map_err(|e| format!("{}: {e}", im.file))?;
        }
        Ok(())
    }
}

/// An id as a file name: letters, digits, `-`, `_`.
pub fn safe_name(id: &str) -> String {
    let s: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if s.is_empty() { "_".into() } else { s }
}

#[cfg(test)]
mod lab_tests {
    use super::*;

    #[test]
    fn an_equation_brings_the_papers_own_commands() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("main.tex"), "\\documentclass{article}\n\\newcommand{\\norm}[1]{\\lVert #1 \\rVert}\n\\begin{document}\n\\section{Method}\n\\begin{equation}\\label{eq:r}\nr = \\norm{v}^2\n\\end{equation}\n\\end{document}\n").unwrap();
        let m = from_latex(d.path(), &d.path().join("cache")).unwrap();
        assert!(m.equations[0].latex.contains("\\lVert v \\rVert^2"), "{:?}", m.equations);
    }

    #[test]
    fn odd_records_are_read_or_said() {
        for bad in [json!(null), json!({ "record": "x" }), json!({ "record": { "experiments": "E1" } }), json!({ "record": { "experiments": [{}] } })] {
            let e = from_lab(&bad).unwrap_err();
            assert!(!e.is_empty() && !e.contains('\n'), "{e}");
        }
        let m = from_lab(&json!({ "pending_count": 1, "record": {
            "summary": "研究「街樹降溫」的結構化實驗紀錄。",
            "experiments": [{ "title": "Wet soil", "result": "?" }, { "title": "Dry", "result": 4.5 }],
            "tables": [{ "caption": "Ragged", "columns": ["a", "b"], "rows": [["1"]] }, { "caption": "Fine", "columns": ["a"], "rows": [[" ? "], ["999"]] }],
            "methods": [{ "title": "Model", "text": "Net: MLP\nTraining: 999", "equations": ["r = w v"] }] } }))
        .unwrap();
        assert!(m.lab);
        assert_eq!((m.title.as_str(), m.sections[0].0.as_str()), ("街樹降溫", "E1 Wet soil"));
        assert!(m.sections[0].1.contains("planned") && m.sections[1].1.contains("Result: 4.5"), "{:?}", m.sections);
        assert_eq!((m.tables.len(), m.tables[0].id.as_str(), m.tables[0].grid.as_ref().unwrap()[1][0].as_str()), (1, "tab2", " ? "));
        assert_eq!(m.tables[0].grid.as_ref().unwrap()[2][0], "?");
        assert!(m.sections.iter().any(|(h, b)| h == "Model" && b == "Net: MLP\n$r = w v$"), "{:?}", m.sections);
        assert!(m.warnings.iter().any(|w| w.contains("Ragged")) && m.warnings.iter().any(|w| w.contains("1 個待補")), "{:?}", m.warnings);
    }
}
