//! The shared flow-figure editor's routes (`docs/flow-figures.md`), mounted by an app
//! like lore-plot's `/plot/*`:
//!
//! ```ignore
//! let app = app.merge(lore_flow::web::router(lore_flow::web::Flow::new(home).with_llm(llm).with_notation(notation)));
//! ```
//!
//! | Route | |
//! |---|---|
//! | `GET /flow/`, `/flow/editor.js`, `/flow/editor.css`, `/flow/katex/*` | the editor (`commons/ui/flow/`, compiled in) |
//! | `GET /flow/api/catalogue` | steps, layout templates, themes, line kinds, block colours, module summaries |
//! | `POST /flow/api/notation` | `{doc}` → the registry entries (id, LaTeX, meaning) |
//! | `POST /flow/api/preview` | `{spec, doc, width}` → `{svg, linear, blocks, nodes, lines, suggestions, problems, warnings, quality, error}` |
//! | `POST /flow/api/layouts` | `{spec, doc, width}` → `{layouts: [{id, name, private, svg}]}` (the figure in every template that fits) |
//! | `POST /flow/api/discuss` | `{step, source, answers, doc}` → `{say, options, pick, question, rows?, engine}` |
//! | `POST /flow/api/graph` | `{source, answers, doc, traits?, mode?, page?}` → `{dsl, linear, vars_new, findings, engine, warnings?, told?, quality?}` |
//! | `POST /flow/api/draft` | `{description, doc?, page?, traits?}` → `{spec, svg, info, warnings, quality, told, provider}` |
//! | `POST /flow/api/command` | `{spec, instruction, doc?}` → `{spec, applied, note, svg, info, warnings, quality, cannot?, unclear?}` |
//! | `POST /flow/api/assist` | `{mode: adjust｜alternatives, spec, request, doc}` → `{spec, changes, note, question}` ｜ `{alternatives}` |
//! | `POST /flow/api/svg` | `{spec, doc, tex}` → the figure as an SVG file (`tex`: print size in mm, each line with LaTeX maths marked `data-tex` for TeX glyphs — `LoreFlow.paperSvg`) |
//!
//! `doc` names the document whose notation registry is in force; the app resolves it
//! ([`Flow::with_notation`]). The author's own templates, themes, block colours,
//! examples and habits live in `private/shared/flow/` (lore-home).

use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::UNIX_EPOCH;

use axum::Json;
use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use lore_llm::{LlmRequest, Message};
use lore_notation::Notation;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::figure::{Catalogue, FlowSpec, PALETTE, PageSpec, linear, preview_svg, render};
use crate::knowledge::Knowledge;
use crate::llm::Llm;
use crate::spec::{EdgeKind, Graph};
use crate::text::NoMath;

/// Resolves a document id to its notation registry (global + document).
pub type NotationFn = dyn Fn(&str) -> Option<Notation> + Send + Sync;

/// Resolves the author's figure knowledge (modules and worked examples from L-Brain).
pub type KnowledgeFn = dyn Fn() -> Knowledge + Send + Sync;

/// What the `/flow` routes need from the app.
#[derive(Clone)]
pub struct Flow {
    pub home: Option<lore_home::Home>,
    pub llm: Option<Arc<dyn Llm>>,
    pub notation: Option<Arc<NotationFn>>,
    /// Overrides `private/shared/flow` (tests).
    pub dir: Option<PathBuf>,
    /// The app's own `flow/` folder (its templates, themes, drawings), read after the shared one.
    pub app_dir: Option<PathBuf>,
    /// Additional flow folders (e.g., a sibling app's shared `flow/` dir), merged into `Catalogue`
    /// and example lookup.
    pub extra_dirs: Vec<PathBuf>,
    /// Resolves L-Brain knowledge (modules & worked examples) for drafting routes.
    pub knowledge: Option<Arc<KnowledgeFn>>,
    /// Mtime + file-list fingerprint invalidated cache of the loaded [`Catalogue`].
    cat_cache: Arc<RwLock<Option<(u64, Arc<Catalogue>)>>>,
}

fn new_cache() -> Arc<RwLock<Option<(u64, Arc<Catalogue>)>>> {
    Arc::new(RwLock::new(None))
}

fn fnv1a_bytes(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn hash_meta(mut h: u64, path: &FsPath) -> u64 {
    if let Ok(m) = std::fs::metadata(path) {
        h = fnv1a_bytes(h, b"1");
        h = fnv1a_bytes(h, &m.len().to_le_bytes());
        if let Ok(mt) = m.modified()
            && let Ok(dur) = mt.duration_since(UNIX_EPOCH)
        {
            h = fnv1a_bytes(h, &dur.as_secs().to_le_bytes());
            h = fnv1a_bytes(h, &dur.subsec_nanos().to_le_bytes());
        }
    } else {
        h = fnv1a_bytes(h, b"0");
    }
    h
}

fn hash_dir_entries(mut h: u64, dir: &FsPath, recurse_once: bool) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return fnv1a_bytes(h, b"-");
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entries.sort();
    h = fnv1a_bytes(h, &(entries.len() as u64).to_le_bytes());
    for p in entries {
        if let Some(name) = p.file_name() {
            h = fnv1a_bytes(h, name.to_string_lossy().as_bytes());
            h = fnv1a_bytes(h, b"\0");
        }
        if p.is_dir() && recurse_once {
            h = hash_dir_entries(h, &p, false);
        } else {
            h = hash_meta(h, &p);
        }
    }
    h
}

/// Fast metadata-only fingerprint over all flow directories (file names, counts, sizes, mtimes).
fn dir_fingerprint(dirs: &[PathBuf]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    h = fnv1a_bytes(h, &(dirs.len() as u64).to_le_bytes());
    for dir in dirs {
        h = fnv1a_bytes(h, dir.to_string_lossy().as_bytes());
        h = fnv1a_bytes(h, b"|");
        if let Some(parent) = dir.parent() {
            h = hash_meta(h, &parent.join("fonts.toml"));
        }
        h = hash_meta(h, &dir.join("palette.json"));
        for sub in ["layouts", "templates", "themes", "timelines", "examples"] {
            h = fnv1a_bytes(h, sub.as_bytes());
            h = hash_dir_entries(h, &dir.join(sub), false);
        }
        h = fnv1a_bytes(h, b"modules");
        h = hash_dir_entries(h, &dir.join("modules"), true);
    }
    h
}

impl Flow {
    pub fn new(home: lore_home::Home) -> Flow {
        Flow {
            home: Some(home),
            llm: None,
            notation: None,
            dir: None,
            app_dir: None,
            extra_dirs: Vec::new(),
            knowledge: None,
            cat_cache: new_cache(),
        }
    }
    /// No private folder (tests, demos).
    pub fn bare() -> Flow {
        Flow {
            home: None,
            llm: None,
            notation: None,
            dir: None,
            app_dir: None,
            extra_dirs: Vec::new(),
            knowledge: None,
            cat_cache: new_cache(),
        }
    }
    pub fn with_llm(mut self, llm: Arc<dyn Llm>) -> Flow {
        self.llm = Some(llm);
        self
    }
    pub fn with_notation(mut self, f: Arc<NotationFn>) -> Flow {
        self.notation = Some(f);
        self
    }
    pub fn with_dir(mut self, dir: PathBuf) -> Flow {
        self.dir = Some(dir);
        self.cat_cache = new_cache();
        self
    }
    pub fn with_app_dir(mut self, dir: PathBuf) -> Flow {
        self.app_dir = Some(dir);
        self.cat_cache = new_cache();
        self
    }
    /// Add an extra flow directory whose `modules/`, `themes/`, `layouts/`, `timelines/`,
    /// and `examples/` are merged into [`Catalogue`] and example lookup.
    pub fn with_extra_dir(mut self, dir: PathBuf) -> Self {
        self.extra_dirs.push(dir);
        self.cat_cache = new_cache();
        self
    }
    /// Supply L-Brain [`Knowledge`] (modules & `sc.flowspecs` examples) to `/flow/api/graph` and `/flow/api/draft`.
    pub fn with_knowledge(mut self, f: Arc<dyn Fn() -> Knowledge + Send + Sync>) -> Self {
        self.knowledge = Some(f);
        self
    }

    /// `private/shared/flow` (the author's templates, themes, colours, examples, habits).
    pub fn private_dir(&self) -> Option<PathBuf> {
        self.dir.clone().or_else(|| self.home.as_ref().and_then(|h| h.shared_dir()).map(|d| d.join("flow")))
    }
    /// All flow directories in merge order: private shared dir, extra dirs, then app dir.
    pub fn flow_dirs(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = self.private_dir().into_iter().collect();
        dirs.extend(self.extra_dirs.iter().cloned());
        if let Some(a) = &self.app_dir {
            dirs.push(a.clone());
        }
        dirs
    }
    /// Cached `Arc<Catalogue>`, automatically invalidated whenever any file under the configured
    /// flow directories is added, removed, or modified.
    pub fn catalogue_arc(&self) -> Arc<Catalogue> {
        let dirs = self.flow_dirs();
        let fp = dir_fingerprint(&dirs);
        if let Ok(guard) = self.cat_cache.read()
            && let Some((cached_fp, arc)) = guard.as_ref()
            && *cached_fp == fp
        {
            return Arc::clone(arc);
        }
        let cat = Arc::new(Catalogue::load_all(&dirs.iter().map(|d| d.as_path()).collect::<Vec<_>>()));
        if let Ok(mut guard) = self.cat_cache.write() {
            *guard = Some((fp, Arc::clone(&cat)));
        }
        cat
    }
    pub fn catalogue(&self) -> Catalogue {
        (*self.catalogue_arc()).clone()
    }
    /// The author's L-Brain knowledge, or empty when no provider is configured.
    pub fn knowledge(&self) -> Knowledge {
        self.knowledge.as_ref().map(|f| f()).unwrap_or_default()
    }
    pub fn preferences(&self) -> String {
        self.private_dir().and_then(|d| std::fs::read_to_string(d.join("assist.md")).ok()).unwrap_or_default()
    }
    fn example_files(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = Vec::new();
        for dir in self.flow_dirs() {
            let mut found: Vec<PathBuf> = std::fs::read_dir(dir.join("examples"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect();
            found.sort();
            for p in found {
                if !v.contains(&p) {
                    v.push(p);
                }
            }
        }
        v
    }
    /// The worked examples for a figure of this kind (`examples/*.json` = `{ "description",
    /// "dsl", "traits": {scale, emphasis, shape, parts} }`): those most alike in kind first
    /// ([`crate::traits::pick`]), at most four. An example without traits is alike to nothing.
    pub fn examples_like(&self, lib: &crate::Library, want: &crate::traits::Traits) -> Vec<(String, Graph)> {
        let v = self.example_files();
        if v.is_empty() {
            return vec![];
        }
        let all: Vec<(crate::traits::Traits, (String, Graph))> = v
            .iter()
            .filter_map(|p| {
                let j: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
                let g = crate::dsl::parse_with(j["dsl"].as_str()?, &lib.kinds()).ok()?;
                let t = serde_json::from_value(j["traits"].clone()).unwrap_or_default();
                Some((t, (j["description"].as_str()?.to_string(), g)))
            })
            .collect();
        crate::traits::pick(all, want, 4)
    }

    /// Worked examples for the graph task: `examples/*.json` = `{ "description", "dsl" }`.
    pub fn examples(&self, lib: &crate::Library) -> Vec<(String, Graph)> {
        let v = self.example_files();
        if v.is_empty() {
            return vec![];
        }
        v.iter()
            .filter_map(|p| {
                let j: Value = serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
                let g = crate::dsl::parse_with(j["dsl"].as_str()?, &lib.kinds()).ok()?;
                Some((j["description"].as_str()?.to_string(), g))
            })
            .take(4)
            .collect()
    }
    /// Block colours: the author's `palette.json` (`[[name, fill, line], …]`) or the neutral list.
    pub fn palette(&self) -> Value {
        for dir in self.private_dir().into_iter().chain(self.app_dir.clone()).chain(self.extra_dirs.iter().cloned()) {
            if let Some(v) = std::fs::read_to_string(dir.join("palette.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(Value::is_array) {
                return v;
            }
        }
        json!(PALETTE.iter().map(|(n, f, l)| json!([n, f, l])).collect::<Vec<_>>())
    }
    fn notation_of(&self, doc: &str) -> Option<Notation> {
        self.notation.as_ref().and_then(|f| f(doc))
    }
}

// ── the editor's files ───────────────────────────────────────────────

macro_rules! katex_fonts {
    ($($f:literal),* $(,)?) => { &[$(($f, include_bytes!(concat!("../../../ui/notation-panel/vendor/katex/fonts/", $f)) as &[u8])),*] };
}

/// `(path under /flow/, content type, bytes)`.
pub const FILES: &[(&str, &str, &[u8])] = &[
    ("index.html", "text/html; charset=utf-8", include_bytes!("../../../ui/flow/index.html")),
    ("editor.js", "text/javascript; charset=utf-8", include_bytes!("../../../ui/flow/editor.js")),
    ("editor.css", "text/css; charset=utf-8", include_bytes!("../../../ui/flow/editor.css")),
    ("mathsvg.js", "text/javascript; charset=utf-8", include_bytes!("../../../ui/mathsvg.js")),
    ("katex/katex.min.js", "text/javascript; charset=utf-8", include_bytes!("../../../ui/notation-panel/vendor/katex/katex.min.js")),
    ("katex/katex.min.css", "text/css; charset=utf-8", include_bytes!("../../../ui/notation-panel/vendor/katex/katex.min.css")),
];

pub const KATEX_FONTS: &[(&str, &[u8])] = katex_fonts!(
    "KaTeX_AMS-Regular.woff2",
    "KaTeX_Caligraphic-Regular.woff2",
    "KaTeX_Fraktur-Regular.woff2",
    "KaTeX_Main-Bold.woff2",
    "KaTeX_Main-BoldItalic.woff2",
    "KaTeX_Main-Italic.woff2",
    "KaTeX_Main-Regular.woff2",
    "KaTeX_Math-BoldItalic.woff2",
    "KaTeX_Math-Italic.woff2",
    "KaTeX_SansSerif-Regular.woff2",
    "KaTeX_Script-Regular.woff2",
    "KaTeX_Size1-Regular.woff2",
    "KaTeX_Size2-Regular.woff2",
    "KaTeX_Size3-Regular.woff2",
    "KaTeX_Size4-Regular.woff2",
    "KaTeX_Typewriter-Regular.woff2",
);

/// A file by its path under `/flow/`.
pub fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    let path = path.trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    if let Some(f) = path.strip_prefix("katex/fonts/") {
        return KATEX_FONTS.iter().find(|(n, _)| *n == f).map(|(_, b)| ("font/woff2", *b));
    }
    FILES.iter().find(|(p, _, _)| *p == path).map(|(_, m, b)| (*m, *b))
}

fn file(path: &str) -> Response {
    match asset(path) {
        Some((mime, body)) => ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-cache")], body).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub fn bad(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({ "error": msg.into() }))).into_response()
}

// ── answers ──────────────────────────────────────────────────────────

/// Geometric quality summary for a drawn figure: structured `look::check` counts, frame faults,
/// hugging stretches, human-readable findings, and `min_text_pt` when a page is set.
pub fn quality_report(fig: &crate::Figure, g: &Graph, page: Option<&PageSpec>) -> Value {
    let rep = crate::look::check(fig.objects());
    let ff = crate::look::frame_faults(g, &fig.layout);
    let hugging = crate::route::hugging(&fig.layout, &fig.routes);
    let findings = crate::llm::looks(fig);
    let issues = rep.over_text.len()
        + rep.through_open.len()
        + rep.words_cut.len()
        + rep.loose_ends.len()
        + rep.on_line.len()
        + rep.behind_block.len()
        + rep.over_module.len()
        + rep.hidden_heads.len()
        + ff.count()
        + hugging;
    let min_text_pt = page
        .filter(|p| p.width_pt > 0.0)
        .map(|p| crate::look::page_text(fig.objects(), &fig.layout, p.width_pt, (p.ratio[0].max(1), p.ratio[1].max(1))));
    json!({
        "clean": issues == 0,
        "issues": issues,
        "over_text": rep.over_text.len(),
        "through_open": rep.through_open.len(),
        "words_cut": rep.words_cut.len(),
        "loose_ends": rep.loose_ends.len(),
        "on_line": rep.on_line.len(),
        "behind_block": rep.behind_block.len(),
        "over_module": rep.over_module.len(),
        "hidden_heads": rep.hidden_heads.len(),
        "hugging": hugging,
        "frame_faults": ff.count(),
        "findings": findings,
        "min_text_pt": min_text_pt,
    })
}

fn quality_score(fig: &crate::Figure, g: &Graph) -> usize {
    let rep = crate::look::check(fig.objects());
    let ff = crate::look::frame_faults(g, &fig.layout);
    let hug = crate::route::hugging(&fig.layout, &fig.routes);
    rep.over_text.len()
        + rep.through_open.len()
        + rep.words_cut.len()
        + rep.loose_ends.len()
        + rep.on_line.len()
        + rep.behind_block.len()
        + rep.over_module.len()
        + rep.hidden_heads.len()
        + ff.count()
        + hug
}

fn told_json(shown: &crate::llm::Shown) -> Value {
    json!({
        "modules": shown.modules.iter().map(|m| json!({
            "kind": m.item.kind,
            "style": m.item.style,
            "title": m.item.title,
            "score": m.score,
            "why": m.why,
        })).collect::<Vec<_>>(),
        "examples": shown.examples.iter().map(|e| json!({
            "id": e.item.id,
            "title": e.item.title,
            "score": e.score,
            "why": e.why,
        })).collect::<Vec<_>>(),
    })
}

fn render_info(spec: &FlowSpec, cat: &Catalogue, g: &Graph, g2: &Graph, fig: &crate::Figure) -> Value {
    let (_, theme, _) = spec.prepare(cat, spec.frame_rect()).unwrap_or_else(|_| (g.clone(), cat.theme(&spec.theme), Default::default()));
    let lines: Vec<Value> = g
        .line_kinds()
        .into_iter()
        .map(|k| {
            let e = theme.edge(k);
            json!({ "id": k.as_str(), "label": k.label(), "color": e.color, "dash": e.dash, "width": e.width, "meaning": spec.lines.get(k.as_str()).map(|l| l.meaning.clone()).unwrap_or_default() })
        })
        .collect();
    let pb = crate::figure::print_bounds(fig, spec.frame.map(|_| spec.frame_rect()));
    json!({
        "linear": linear(g),
        "blocks": g2.panels.iter().map(|p| json!({ "id": p.id, "title": p.title, "dir": p.dir })).collect::<Vec<_>>(),
        "nodes": g.nodes.iter().map(|n| json!({ "id": n.id, "label": n.label, "module": n.module, "panel": n.panel })).collect::<Vec<_>>(),
        "lines": lines,
        "suggestions": spec.legend_suggestions(g),
        "problems": spec.problems(g),
        "size": [fig.layout.bounds.w, fig.layout.bounds.h],
        "print_size": [pb.w, pb.h],
        "geom": geometry(fig, g2),
    })
}

/// Everything the page shows about a spec: the drawing, the per-block list, the
/// blocks / nodes / lines it has (for the colour and legend blocks), what is wrong, and quality.
pub fn preview(flow: &Flow, spec: &FlowSpec, doc: &str, width: f64) -> Value {
    let cat = flow.catalogue_arc();
    if let Some(t) = &spec.timeline {
        // a timeline has no blocks, lines or legend: the drawing, and what its style cannot draw yet
        return match render(spec, &cat, None, &NoMath, spec.frame_rect(), 2) {
            Ok((fig, _)) => {
                let style = crate::timeline::style::pick(&cat.timelines, &t.style);
                let pb = crate::figure::print_bounds(&fig, spec.frame.map(|_| spec.frame_rect()));
                json!({ "svg": preview_svg(&fig, width), "timeline": true, "style": style.id, "cannot": style.cannot, "warnings": fig.built.warnings, "size": [fig.layout.bounds.w, fig.layout.bounds.h], "print_size": [pb.w, pb.h] })
            }
            Err(e) => json!({ "error": e, "timeline": true }),
        };
    }
    let g = match spec.graph(&cat.library) {
        Ok(g) => g,
        Err(e) => return json!({ "error": e }),
    };
    let notation = flow.notation_of(doc);
    let (fig, g2) = match render(spec, &cat, notation.as_ref(), &NoMath, spec.frame_rect(), 2) {
        Ok(x) => x,
        Err(e) => return json!({ "error": e, "linear": linear(&g) }),
    };
    let (_, theme, _) = spec.prepare(&cat, spec.frame_rect()).unwrap_or_else(|_| (g.clone(), cat.theme(&spec.theme), Default::default()));
    let lines: Vec<Value> = g
        .line_kinds()
        .into_iter()
        .map(|k| {
            let e = theme.edge(k);
            json!({ "id": k.as_str(), "label": k.label(), "color": e.color, "dash": e.dash, "width": e.width, "meaning": spec.lines.get(k.as_str()).map(|l| l.meaning.clone()).unwrap_or_default() })
        })
        .collect();
    let pb = crate::figure::print_bounds(&fig, spec.frame.map(|_| spec.frame_rect()));
    json!({
        "svg": preview_svg(&fig, width),
        "linear": linear(&g),
        "blocks": g2.panels.iter().map(|p| json!({ "id": p.id, "title": p.title, "dir": p.dir })).collect::<Vec<_>>(),
        "nodes": g.nodes.iter().map(|n| json!({ "id": n.id, "label": n.label, "module": n.module, "panel": n.panel })).collect::<Vec<_>>(),
        "lines": lines,
        "suggestions": spec.legend_suggestions(&g),
        "problems": spec.problems(&g),
        "warnings": fig.built.warnings,
        "size": [fig.layout.bounds.w, fig.layout.bounds.h],
        "print_size": [pb.w, pb.h],
        "geom": geometry(&fig, &g2),
        "quality": quality_report(&fig, &g2, spec.page.as_ref()),
    })
}

/// Where the blocks, their sixteen connection points and the lines are, in the coordinates of
/// the preview's `viewBox`, so the editor can let the author drag a block and pick a point
/// without reading the SVG. `scale` turns a distance on screen (in viewBox units) into the
/// natural size that `FlowSpec::place` is written in.
fn geometry(fig: &crate::Figure, g: &Graph) -> Value {
    use crate::route::{Side, edge_keys, site_point, sides_of};
    let b = fig.layout.bounds.inflate(6.0);
    let at = |p: (f64, f64)| json!([p.0 - b.x, p.1 - b.y]);
    let nodes: Vec<Value> = g
        .nodes
        .iter()
        .zip(&fig.layout.nodes)
        .map(|(n, pl)| {
            let sites: Vec<Value> = (0..crate::figure::SITES as u8)
                .map(|i| {
                    let (side, slot): (Side, usize) = sides_of(i).first().copied().unwrap_or((Side::Top, 2));
                    at(site_point(pl, side, slot))
                })
                .collect();
            json!({ "id": n.id, "rect": [pl.rect.x - b.x, pl.rect.y - b.y, pl.rect.w, pl.rect.h], "sites": if pl.ellipse { json!([]) } else { json!(sites) } })
        })
        .collect();
    let keys = edge_keys(g);
    let edges: Vec<Value> = fig
        .routes
        .iter()
        .map(|r| {
            let e = &g.edges[r.edge];
            // the runs the author may slide: `value` is what `ends[key].turns[index]` holds
            let runs: Vec<Value> = g
                .node_index(&e.from)
                .map(|a| crate::route::runs(&fig.layout, a, r))
                .unwrap_or_default()
                .iter()
                .map(|u| json!({ "index": u.index, "axis": if u.vertical { "x" } else { "y" }, "value": u.value, "a": at(u.a), "b": at(u.b) }))
                .collect();
            json!({ "key": keys.get(r.edge), "from": e.from, "to": e.to, "from_site": r.from_site, "to_site": r.to_site, "points": r.points.iter().map(|p| at(*p)).collect::<Vec<_>>(), "runs": runs })
        })
        .collect();
    let mut groups: Vec<Value> = Vec::new();
    for r in &fig.layout.regions {
        let members: Vec<String> = g
            .regions
            .iter()
            .find(|rg| rg.id == r.id)
            .map(|rg| rg.members.clone())
            .unwrap_or_default();
        if members.is_empty() {
            continue;
        }
        let tr = r.title_rect.map(|t| json!([t.x - b.x, t.y - b.y, t.w, t.h]));
        groups.push(json!({
            "kind": "region",
            "id": r.id,
            "title": r.title,
            "rect": [r.rect.x - b.x, r.rect.y - b.y, r.rect.w, r.rect.h],
            "title_rect": tr,
            "members": members,
        }));
    }
    for p in &fig.layout.panels {
        if p.bare {
            continue;
        }
        let members: Vec<String> = g.nodes.iter().filter(|n| n.panel == p.id).map(|n| n.id.clone()).collect();
        if members.is_empty() {
            continue;
        }
        let tr = p.title_rect.map(|t| json!([t.x - b.x, t.y - b.y, t.w, t.h]));
        groups.push(json!({
            "kind": "panel",
            "id": p.id,
            "title": p.title,
            "rect": [p.rect.x - b.x, p.rect.y - b.y, p.rect.w, p.rect.h],
            "title_rect": tr,
            "members": members,
        }));
    }
    json!({ "scale": fig.layout.scale, "nodes": nodes, "edges": edges, "groups": groups })
}

/// The figure drawn in every layout template that fits its block count; a timeline, in every
/// style (the same shape: `id`, `name`, `private`, `svg`, and `cannot` for a style).
pub fn layouts(flow: &Flow, spec: &FlowSpec, doc: &str, width: f64) -> Value {
    let cat = flow.catalogue_arc();
    if let Some(t) = &spec.timeline {
        let out: Vec<Value> = cat
            .timelines
            .iter()
            .filter_map(|st| {
                let mut s = spec.clone();
                s.timeline = Some(crate::timeline::TimelineSpec { style: st.id.clone(), ..t.clone() });
                let (fig, _) = render(&s, &cat, None, &NoMath, s.frame_rect(), 2).ok()?;
                Some(json!({ "id": st.id, "name": st.name, "note": st.note, "private": st.private, "cannot": st.cannot, "svg": preview_svg(&fig, width) }))
            })
            .collect();
        return json!({ "layouts": out, "timeline": true });
    }
    let Ok(g) = spec.graph(&cat.library) else { return json!({ "layouts": [] }) };
    let notation = flow.notation_of(doc);
    let out: Vec<Value> = cat
        .layouts
        .iter()
        .filter(|l| l.fits(g.panels.len()))
        .filter_map(|l| {
            let mut s = spec.clone();
            s.layout = l.id.clone();
            // the template decides the directions here
            s.dirs.clear();
            let (fig, _) = render(&s, &cat, notation.as_ref(), &NoMath, s.frame_rect(), 2).ok()?;
            Some(json!({ "id": l.id, "name": l.name, "private": l.private, "svg": preview_svg(&fig, width) }))
        })
        .collect();
    json!({ "layouts": out })
}

#[derive(Deserialize)]
struct SpecBody {
    spec: Value,
    #[serde(default)]
    doc: String,
    #[serde(default)]
    width: Option<f64>,
    /// `/svg`: maths kept as LaTeX (`data-tex` on each line) for TeX glyphs, size in mm.
    #[serde(default)]
    tex: bool,
}

#[derive(Deserialize)]
struct DiscussBody {
    #[serde(default)]
    step: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    answers: Value,
    #[serde(default)]
    doc: String,
    /// What kind of figure it is, said at the start (scale, emphasis, shapes): the worked
    /// examples shown to the model are those most alike in kind.
    #[serde(default)]
    traits: crate::traits::Traits,
    /// Optional drafting mode for `/flow/api/graph` (`"text"` uses `propose_text_with`; default
    /// keeps the JSON graph schema with `Knowledge` injected via `propose_with`).
    #[serde(default)]
    mode: String,
    #[serde(default)]
    page: Option<PageSpec>,
    /// Optional author note when redoing a discussion step.
    #[serde(default)]
    feedback: String,
}

/// Request body for `POST /flow/api/draft`.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct DraftRequest {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub doc: String,
    #[serde(default)]
    pub page: Option<PageSpec>,
    #[serde(default)]
    pub traits: crate::traits::Traits,
    #[serde(default)]
    pub width: Option<f64>,
    /// Optional previous L1 DSL when redrawing an existing figure.
    #[serde(default)]
    pub previous_dsl: String,
    /// Optional author critique describing what was wrong with the previous version and what to improve.
    #[serde(default)]
    pub critique: String,
    /// Optional quality/geometry findings from the previous render.
    #[serde(default)]
    pub previous_issues: Vec<String>,
}

/// Request body for `POST /flow/api/command`.
#[derive(Debug, Clone, Deserialize)]
pub struct CommandRequest {
    pub spec: Value,
    #[serde(default)]
    pub instruction: String,
    #[serde(default)]
    pub doc: String,
    #[serde(default)]
    pub width: Option<f64>,
}

#[derive(Deserialize)]
struct AssistBody {
    #[serde(default)]
    mode: String,
    spec: Value,
    #[serde(default)]
    request: String,
    #[serde(default)]
    doc: String,
}

#[derive(Deserialize)]
struct DocBody {
    #[serde(default)]
    doc: String,
}

fn spec_of(v: Value) -> Result<FlowSpec, Response> {
    FlowSpec::from_value(v).map_err(|e| bad(StatusCode::BAD_REQUEST, e))
}

fn modules_summary(cat: &Catalogue) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for (kind, desc) in crate::spec::MODULES {
        let mut tags: Vec<String> = Vec::new();
        if let Some(styles) = cat.library.templates.get(kind) {
            for t in styles.values() {
                for tag in &t.tags {
                    if !tag.trim().is_empty() && !tags.contains(tag) {
                        tags.push(tag.clone());
                    }
                }
            }
        }
        out.push(json!({
            "kind": kind,
            "level": "builtin",
            "description": desc,
            "tags": tags,
            "builtin": true,
        }));
    }
    for kind in cat.library.kinds() {
        let styles = &cat.library.templates[&kind];
        let primary = styles.get(crate::modules::DEFAULT_STYLE).or_else(|| styles.values().next());
        let level = primary.map(|t| if t.level.trim().is_empty() { "module" } else { t.level.trim() }).unwrap_or("module");
        let description = cat.library.description(&kind);
        let mut tags: Vec<String> = Vec::new();
        for t in styles.values() {
            for tag in &t.tags {
                if !tag.trim().is_empty() && !tags.contains(tag) {
                    tags.push(tag.clone());
                }
            }
        }
        out.push(json!({
            "kind": kind,
            "level": level,
            "description": description,
            "tags": tags,
            "builtin": false,
        }));
    }
    out
}

/// JSON payload for `GET /flow/api/catalogue`.
pub fn catalogue_json(flow: &Flow) -> Value {
    let cat = flow.catalogue_arc();
    let th = crate::theme::Theme::classic_bw();
    json!({
        "steps": crate::discuss::STEPS.iter().map(|s| json!({ "id": s.0, "title": s.1 })).collect::<Vec<_>>(),
        "layouts": cat.layouts,
        "themes": cat.themes.iter().filter(|t| t.2.part.is_empty()).map(|t| json!({ "id": t.0, "name": t.1 })).collect::<Vec<_>>(),
        "lines": EdgeKind::ALL.iter().map(|k| { let e = th.edge(*k); json!({ "id": k.as_str(), "label": k.label(), "color": e.color, "dash": e.dash, "width": e.width }) }).collect::<Vec<_>>(),
        "palette": flow.palette(),
        "modules": modules_summary(&cat),
        // the timeline styles (the neutral ones, then the author's), with what each cannot draw yet
        "timelines": cat.timelines.iter().map(|s| json!({ "id": s.id, "name": s.name, "note": s.note, "private": s.private, "cannot": s.cannot })).collect::<Vec<_>>(),
        "timeline_errors": cat.timeline_errors,
        "timeline_colors": cat.timeline_colors,
        "llm": flow.llm.is_some(),
        "knowledge": flow.knowledge.is_some(),
    })
}

/// 1-click auto-draft: `propose_text_with` + `Flow`'s `Knowledge` (Top-K filtered) + `settle` +
/// bounded geometric loop-correction (`look::check`, up to 2 passes keeping only strictly better score).
pub async fn draft(flow: &Flow, req: &DraftRequest) -> Result<Value, (StatusCode, String)> {
    let desc = req.description.trim();
    let prev_dsl = req.previous_dsl.trim();
    let critique = req.critique.trim();
    if desc.is_empty() && prev_dsl.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "請提供圖的描述".into()));
    }
    let Some(llm) = flow.llm.clone() else {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "這個 app 沒有接模型".into()));
    };
    let cat = flow.catalogue_arc();
    let notation = flow.notation_of(&req.doc);
    let k = flow.knowledge();
    let effective_emphasis = if !req.traits.emphasis.trim().is_empty() {
        req.traits.emphasis.trim().to_string()
    } else {
        crate::knowledge::infer_emphasis(&format!("{desc}\n{critique}"), prev_dsl).to_string()
    };
    let mut eff_traits = req.traits.clone();
    if eff_traits.emphasis.trim().is_empty() && !effective_emphasis.is_empty() {
        eff_traits.emphasis = effective_emphasis.clone();
    }
    let examples = if eff_traits == crate::traits::Traits::default() {
        flow.examples(&cat.library)
    } else {
        flow.examples_like(&cat.library, &eff_traits)
    };
    let page_fmt = req.page.as_ref().filter(|p| p.width_pt > 0.0).map(|p| crate::plate::Format::new(p.width_pt, (p.ratio[0].max(1), p.ratio[1].max(1))));
    let mut base_desc = String::new();
    if !desc.is_empty() {
        base_desc.push_str(desc);
    }
    if !prev_dsl.is_empty() {
        if !base_desc.is_empty() {
            base_desc.push_str("\n\n");
        }
        let prev_box_count = prev_dsl.lines().filter(|l| l.contains(": box ")).count();
        let prev_node_count = prev_dsl.lines().filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#') && !t.starts_with("fig ") && !t.starts_with("panel ")
                && !t.starts_with("region ") && !t.starts_with("arrange ") && t != "end"
                && !t.contains("->") && t.contains(':')
        }).count();
        let mostly_boxes = prev_node_count > 0 && prev_box_count * 10 >= prev_node_count * 6;
        let wants_richer = critique.contains("圖示") || critique.contains("單調") || critique.contains("icon") || critique.contains("視覺");
        if mostly_boxes || wants_richer {
            base_desc.push_str("## Previous version (content reference ONLY — DO NOT copy its plain `box` kinds!)\nThe previous draft lazily drew nodes as plain `box` rectangles. Keep all accurate stage names, numbers, captions, and flow connections, but MANDATORILY replace plain `box` nodes with expressive, architecture-accurate semantic blocks (`image-stack`, `image`, `encoder-stage`, `cuboid-seq`, `layer-bars`, `chart`, `icon`, or saved library modules matching the study's true architecture):\n```dsl\n");
        } else {
            base_desc.push_str("## Previous version (redraw baseline)\nKeep all accurate stage labels, numbers, and flow logic from this version unless the author explicitly asks to change them, and upgrade the visual design using appropriate library modules, icons, grouping, and layout:\n```dsl\n");
        }
        base_desc.push_str(prev_dsl);
        base_desc.push_str("\n```");
        let issues: Vec<&str> = req.previous_issues.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).take(8).collect();
        if !issues.is_empty() {
            base_desc.push_str("\n\nDetected issues in the previous version to fix:\n- ");
            base_desc.push_str(&issues.join("\n- "));
        }
    }
    if !critique.is_empty() {
        if !base_desc.is_empty() {
            base_desc.push_str("\n\n");
        }
        base_desc.push_str("## Author's critique of the previous version (must address every point)\n");
        base_desc.push_str(critique);
    }
    let assets = crate::icons::gather_assets(&base_desc, notation.as_ref(), &k, lore_icons::Look::Line);
    let enriched_desc = format!("{base_desc}{}", crate::icons::assets_prompt_block(&assets));
    let prompt = crate::llm::FlowPrompt {
        description: &enriched_desc,
        image: None,
        notation: notation.as_ref(),
        library: &cat.library,
        examples: &examples,
        page: page_fmt,
    };
    let (mut proposal, shown) = crate::llm::propose_text_for(llm.as_ref(), &prompt, &k, &effective_emphasis)
        .await
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;

    if let Ok(resolved) = crate::icons::resolve_icons(&proposal.dsl, lore_icons::Look::Line, llm.as_ref()).await {
        if !resolved.resolved.is_empty() {
            proposal.dsl = resolved.dsl;
            if let Ok(g_new) = crate::dsl::parse_with(&proposal.dsl, &cat.library.kinds()) {
                proposal.graph = g_new;
            }
        }
    }

    let default_theme = if cat.themes.iter().any(|(id, _, _)| id == "lore-macaron") {
        "lore-macaron".to_string()
    } else {
        String::new()
    };
    let mut best_spec = FlowSpec {
        lore_flow: crate::figure::VERSION,
        dsl: proposal.dsl.clone(),
        theme: default_theme,
        page: req.page.clone(),
        ..Default::default()
    };
    let (mut best_fig, mut best_g) = render(&best_spec, &cat, notation.as_ref(), &NoMath, best_spec.frame_rect(), 2)
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
    let mut best_score = quality_score(&best_fig, &best_g);

    // Apply structural settle rules; keep settled result when it renders cleanly without worsening score.
    let (settled_g, mut settled_notes) = crate::settle::settle(&proposal.graph);
    if !settled_notes.is_empty() {
        let cand_spec = FlowSpec {
            dsl: crate::dsl::to_dsl(&settled_g),
            ..best_spec.clone()
        };
        if let Ok((cand_fig, cand_g)) = render(&cand_spec, &cat, notation.as_ref(), &NoMath, cand_spec.frame_rect(), 2) {
            let cand_score = quality_score(&cand_fig, &cand_g);
            if cand_score <= best_score {
                best_spec = cand_spec;
                best_fig = cand_fig;
                best_g = cand_g;
                best_score = cand_score;
            } else {
                settled_notes.clear();
            }
        } else {
            settled_notes.clear();
        }
    }

    // Bounded geometric loop-correction (up to 2 passes), keeping ONLY strictly better scores.
    let mut passes = 0usize;
    let kinds = cat.library.kinds();
    for _ in 0..2 {
        if best_score == 0 {
            break;
        }
        let mut issues = crate::llm::looks(&best_fig);
        let ff = crate::look::frame_faults(&best_g, &best_fig.layout);
        for (a, b) in &ff.overlaps {
            issues.push(format!("frame {a} overlaps frame {b}"));
        }
        for (a, b) in &ff.titles {
            issues.push(format!("title of {a} clashes with {b}"));
        }
        for (n, f) in &ff.strays {
            issues.push(format!("block {n} strays against frame {f}"));
        }
        if issues.is_empty() {
            break;
        }
        let repair_sys = "You repair layout and routing faults in a lore-flow figure text. Reply with one JSON object {\"dsl\": \"<the full corrected figure text>\", \"vars_new\": []}. Keep every block and meaning the same; fix only pins (col=, lane=), labels, line sides (from=, to=), or kinds so the faults disappear.";
        let repair_user = format!(
            "Current figure text:\n```\n{}\n```\n\nGeometric check found these faults:\n- {}\n\nReturn the full corrected JSON object.",
            best_spec.dsl.trim_end(),
            issues.join("\n- ")
        );
        let repair_req = LlmRequest::chat(repair_sys.to_string(), vec![Message::user(repair_user)])
            .json(crate::llm::text_schema())
            .max_tokens(8000);
        let Ok((val, _)) = llm.complete_json(crate::llm::TASK, repair_req).await else {
            break;
        };
        let Ok(cand_dsl) = crate::llm::reply_text(&val) else {
            break;
        };
        let Ok(cand_parsed) = crate::dsl::parse_with(&cand_dsl, &kinds) else {
            break;
        };
        if cand_parsed.validate(&kinds).is_err() {
            break;
        }
        let (cand_settled, _) = crate::settle::settle(&cand_parsed);
        let cand_final_dsl = if cand_settled != cand_parsed { crate::dsl::to_dsl(&cand_settled) } else { cand_dsl };
        let cand_spec = FlowSpec { dsl: cand_final_dsl, ..best_spec.clone() };
        let Ok((cand_fig, cand_g)) = render(&cand_spec, &cat, notation.as_ref(), &NoMath, cand_spec.frame_rect(), 2) else {
            break;
        };
        let cand_score = quality_score(&cand_fig, &cand_g);
        if cand_score < best_score {
            best_spec = cand_spec;
            best_fig = cand_fig;
            best_g = cand_g;
            best_score = cand_score;
            passes += 1;
        } else {
            break;
        }
    }

    let width = req.width.unwrap_or(900.0).clamp(100.0, 4000.0);
    let orig_g = best_spec.graph(&cat.library).unwrap_or_else(|_| best_g.clone());
    let mut info = render_info(&best_spec, &cat, &orig_g, &best_g, &best_fig);
    info["settled"] = json!(settled_notes);
    info["passes"] = json!(passes);

    Ok(json!({
        "spec": best_spec.to_value(),
        "svg": preview_svg(&best_fig, width),
        "info": info,
        "warnings": best_fig.built.warnings,
        "quality": quality_report(&best_fig, &best_g, best_spec.page.as_ref()),
        "told": told_json(&shown),
        "provider": proposal.provider,
    }))
}

/// One-sentence adjustment via `say::say` (`flow-command`), applying closed-set `command::Command`s
/// and re-rendering the preview.
pub async fn apply_command(flow: &Flow, req: &CommandRequest) -> Result<Value, (StatusCode, String)> {
    let instruction = req.instruction.trim();
    if instruction.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "請輸入一句話調整指令".into()));
    }
    let Some(llm) = flow.llm.clone() else {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "這個 app 沒有接模型".into()));
    };
    let mut spec = FlowSpec::from_value(req.spec.clone()).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let cat = flow.catalogue_arc();
    let g = spec.graph(&cat.library).map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    let said = crate::say::say(llm.as_ref(), &g, instruction)
        .await
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;

    if !said.done.is_empty() {
        spec.dsl = crate::dsl::to_dsl(&said.graph);
    }

    let clashes: Vec<Value> = said
        .cannot
        .iter()
        .map(|c| json!({ "why": c.why, "who": c.who }))
        .collect();

    let mut note_parts: Vec<String> = Vec::new();
    if !said.done.is_empty() {
        note_parts.push(said.done.join("；"));
    }
    for c in &said.cannot {
        if c.who.is_empty() {
            note_parts.push(format!("無法套用：{}", c.why));
        } else {
            note_parts.push(format!("無法套用：{}（相關：{}）", c.why, c.who.join("、")));
        }
    }
    if !said.unclear.trim().is_empty() {
        note_parts.push(said.unclear.trim().to_string());
    }
    let note = note_parts.join("\n");

    let notation = flow.notation_of(&req.doc);
    let width = req.width.unwrap_or(900.0).clamp(100.0, 4000.0);
    let (fig, g2) = render(&spec, &cat, notation.as_ref(), &NoMath, spec.frame_rect(), 2)
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
    let g_cur = spec.graph(&cat.library).unwrap_or_else(|_| g2.clone());
    let info = render_info(&spec, &cat, &g_cur, &g2, &fig);

    Ok(json!({
        "spec": spec.to_value(),
        "applied": said.done,
        "commands": said.commands,
        "cannot": clashes,
        "unclear": said.unclear,
        "note": note,
        "provider": said.provider,
        "retried": said.retried,
        "svg": preview_svg(&fig, width),
        "info": info,
        "warnings": fig.built.warnings,
        "quality": quality_report(&fig, &g2, spec.page.as_ref()),
    }))
}

async fn graph_answer(f: &Flow, b: &DiscussBody) -> Result<Value, (StatusCode, String)> {
    let Some(llm) = f.llm.clone() else {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "這個 app 沒有接模型".into()));
    };
    let n = f.notation_of(&b.doc);
    let cat = f.catalogue_arc();
    let k = f.knowledge();
    let examples = if b.traits == crate::traits::Traits::default() { f.examples(&cat.library) } else { f.examples_like(&cat.library, &b.traits) };
    let desc = crate::discuss::description(&b.source, &b.answers);
    let assets = crate::icons::gather_assets(&desc, n.as_ref(), &k, lore_icons::Look::Line);
    let enriched_desc = format!("{desc}{}", crate::icons::assets_prompt_block(&assets));
    let page_fmt = b.page.as_ref().filter(|p| p.width_pt > 0.0).map(|p| crate::plate::Format::new(p.width_pt, (p.ratio[0].max(1), p.ratio[1].max(1))));
    let prompt = crate::llm::FlowPrompt {
        description: &enriched_desc,
        image: None,
        notation: n.as_ref(),
        library: &cat.library,
        examples: &examples,
        page: page_fmt,
    };
    let default_theme = if cat.themes.iter().any(|(id, _, _)| id == "lore-macaron") {
        "lore-macaron".to_string()
    } else {
        String::new()
    };
    if b.mode == "text" {
        let (mut t, shown) = crate::llm::propose_text_with(llm.as_ref(), &prompt, &k)
            .await
            .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
        let empty = Notation { version: 1, entries: vec![], conventional: vec![], ignored: vec![] };
        let not_rep = crate::notation::check_graph(&mut t.graph, n.as_ref().unwrap_or(&empty));
        if let Ok(resolved) = crate::icons::resolve_icons(&t.dsl, lore_icons::Look::Line, llm.as_ref()).await {
            if !resolved.resolved.is_empty() {
                t.dsl = resolved.dsl;
            }
        }
        let spec = FlowSpec { lore_flow: crate::figure::VERSION, dsl: t.dsl.clone(), theme: default_theme, page: b.page.clone(), ..Default::default() };
        let quality = render(&spec, &cat, n.as_ref(), &NoMath, spec.frame_rect(), 2)
            .ok()
            .map(|(fig, g2)| quality_report(&fig, &g2, spec.page.as_ref()));
        Ok(json!({
            "dsl": t.dsl,
            "linear": linear(&t.graph),
            "vars_new": t.graph.vars_new,
            "findings": not_rep.findings.iter().map(|x| json!({ "code": x.code, "message": x.message })).collect::<Vec<_>>(),
            "engine": t.provider,
            "warnings": t.warnings,
            "told": told_json(&shown),
            "quality": quality,
        }))
    } else {
        let (p, shown) = crate::llm::propose_with(llm.as_ref(), &prompt, &k)
            .await
            .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
        let spec = FlowSpec { lore_flow: crate::figure::VERSION, dsl: p.dsl.clone(), page: b.page.clone(), ..Default::default() };
        let (warnings, quality) = match render(&spec, &cat, n.as_ref(), &NoMath, spec.frame_rect(), 2) {
            Ok((fig, g2)) => (fig.built.warnings.clone(), Some(quality_report(&fig, &g2, spec.page.as_ref()))),
            Err(_) => (Vec::new(), None),
        };
        Ok(json!({
            "dsl": p.dsl,
            "linear": linear(&p.graph),
            "vars_new": p.graph.vars_new,
            "findings": p.notation.findings.iter().map(|x| json!({ "code": x.code, "message": x.message })).collect::<Vec<_>>(),
            "engine": p.provider,
            "warnings": warnings,
            "told": told_json(&shown),
            "quality": quality,
        }))
    }
}

/// `/flow/` (the editor and its files) and `/flow/api/*`.
pub fn router<S: Clone + Send + Sync + 'static>(flow: Flow) -> axum::Router<S> {
    let f = Arc::new(flow);
    let (f1, f2, f3, f4, f5, f6, f7, f8, f9, f10) = (
        f.clone(), f.clone(), f.clone(), f.clone(), f.clone(),
        f.clone(), f.clone(), f.clone(), f.clone(), f.clone(),
    );
    axum::Router::new()
        .route("/flow", get(|| async { axum::response::Redirect::permanent("/flow/") }))
        .route("/flow/", get(|| async { file("index.html") }))
        .route("/flow/{*path}", get(|Path(path): Path<String>| async move { file(&path) }))
        .route("/flow/api/catalogue", get(move || { let f = f1.clone(); async move { Json(catalogue_json(&f)) } }))
        .route(
            "/flow/api/notation",
            post(move |Json(b): Json<DocBody>| {
                let f = f2.clone();
                async move {
                    let entries: Vec<Value> = f.notation_of(&b.doc).map(|n| n.entries.iter().filter(|e| e.latex.is_some()).map(|e| json!({ "id": e.id, "latex": e.latex, "meaning": e.meaning.clone().or(e.meaning_en.clone()).unwrap_or_default() })).collect()).unwrap_or_default();
                    Json(json!({ "entries": entries }))
                }
            }),
        )
        .route(
            "/flow/api/preview",
            post(move |Json(b): Json<SpecBody>| {
                let f = f3.clone();
                async move {
                    let spec = match spec_of(b.spec) { Ok(s) => s, Err(r) => return r };
                    let w = b.width.unwrap_or(900.0).clamp(100.0, 4000.0);
                    match tokio::task::spawn_blocking(move || preview(&f, &spec, &b.doc, w)).await {
                        Ok(v) => Json(v).into_response(),
                        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
                    }
                }
            }),
        )
        .route(
            "/flow/api/layouts",
            post(move |Json(b): Json<SpecBody>| {
                let f = f4.clone();
                async move {
                    let spec = match spec_of(b.spec) { Ok(s) => s, Err(r) => return r };
                    let w = b.width.unwrap_or(180.0).clamp(60.0, 800.0);
                    match tokio::task::spawn_blocking(move || layouts(&f, &spec, &b.doc, w)).await {
                        Ok(v) => Json(v).into_response(),
                        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
                    }
                }
            }),
        )
        .route(
            "/flow/api/discuss",
            post(move |Json(b): Json<DiscussBody>| {
                let f = f5.clone();
                async move {
                    let Some(llm) = f.llm.clone() else { return bad(StatusCode::SERVICE_UNAVAILABLE, "這個 app 沒有接模型") };
                    let n = f.notation_of(&b.doc);
                    match crate::discuss::turn_with_feedback(llm.as_ref(), &b.step, &b.source, &b.answers, n.as_ref(), &f.preferences(), &b.feedback).await {
                        Ok((mut v, engine)) => {
                            v["engine"] = json!(engine);
                            Json(v).into_response()
                        }
                        Err(e) => bad(StatusCode::UNPROCESSABLE_ENTITY, e),
                    }
                }
            }),
        )
        .route(
            "/flow/api/graph",
            post(move |Json(b): Json<DiscussBody>| {
                let f = f6.clone();
                async move {
                    match graph_answer(&f, &b).await {
                        Ok(v) => Json(v).into_response(),
                        Err((code, msg)) => bad(code, msg),
                    }
                }
            }),
        )
        .route(
            "/flow/api/assets",
            post({
                let f_assets = f9.clone();
                move |Json(b): Json<Value>| {
                    let f = f_assets.clone();
                    async move {
                        let desc = b["description"].as_str().unwrap_or("");
                        let doc = b["doc"].as_str().unwrap_or("");
                        let n = f.notation_of(doc);
                        let k = f.knowledge();
                        let assets = crate::icons::gather_assets(desc, n.as_ref(), &k, lore_icons::Look::Line);
                        Json(assets).into_response()
                    }
                }
            }),
        )
        .route(
            "/flow/api/draft",
            post(move |Json(b): Json<DraftRequest>| {
                let f = f9.clone();
                async move {
                    match draft(&f, &b).await {
                        Ok(v) => Json(v).into_response(),
                        Err((code, msg)) => bad(code, msg),
                    }
                }
            }),
        )
        .route(
            "/flow/api/command",
            post(move |Json(b): Json<CommandRequest>| {
                let f = f10.clone();
                async move {
                    match apply_command(&f, &b).await {
                        Ok(v) => Json(v).into_response(),
                        Err((code, msg)) => bad(code, msg),
                    }
                }
            }),
        )
        .route(
            "/flow/api/assist",
            post(move |Json(b): Json<AssistBody>| {
                let f = f7.clone();
                async move {
                    let Some(llm) = f.llm.clone() else { return bad(StatusCode::SERVICE_UNAVAILABLE, "這個 app 沒有接模型") };
                    let spec = match spec_of(b.spec) { Ok(s) => s, Err(r) => return r };
                    let cat = f.catalogue_arc();
                    let r = if b.mode == "alternatives" {
                        let n = f.notation_of(&b.doc);
                        crate::assist::alternatives(llm.as_ref(), &cat, &spec, &b.request, &f.preferences(), n.as_ref(), 260.0).await
                    } else {
                        if b.request.trim().is_empty() {
                            return bad(StatusCode::BAD_REQUEST, "要改什麼？");
                        }
                        crate::assist::adjust(llm.as_ref(), &cat, &spec, &b.request, &f.preferences()).await
                    };
                    match r {
                        Ok(v) => Json(v).into_response(),
                        Err(e) => bad(StatusCode::UNPROCESSABLE_ENTITY, e),
                    }
                }
            }),
        )
        .route(
            "/flow/api/svg",
            post(move |Json(b): Json<SpecBody>| {
                let f = f8.clone();
                async move {
                    let spec = match spec_of(b.spec) { Ok(s) => s, Err(r) => return r };
                    let cat = f.catalogue_arc();
                    let n = f.notation_of(&b.doc);
                    let math: &dyn crate::MathSource = if b.tex { &crate::TexMath } else { &NoMath };
                    match render(&spec, &cat, n.as_ref(), math, spec.frame_rect(), 2) {
                        Ok((fig, _)) if b.tex => ([(header::CONTENT_TYPE, "image/svg+xml")], crate::figure::svg_mm(&fig, spec.frame.map(|_| spec.frame_rect()))).into_response(),
                        Ok((fig, _)) => {
                            let b = fig.layout.bounds;
                            ([(header::CONTENT_TYPE, "image/svg+xml")], preview_svg(&fig, b.w.max(1.0) * 4.0 / 3.0)).into_response()
                        }
                        Err(e) => bad(StatusCode::UNPROCESSABLE_ENTITY, e),
                    }
                }
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::knowledge::{Example, ModuleNote, Var};
    use std::sync::Mutex;

    struct ScriptedLlm {
        replies: Mutex<Vec<Value>>,
        seen: Mutex<Vec<(String, LlmRequest)>>,
    }

    impl ScriptedLlm {
        fn new(replies: Vec<Value>) -> Arc<Self> {
            Arc::new(Self { replies: Mutex::new(replies), seen: Mutex::new(Vec::new()) })
        }
    }

    #[async_trait::async_trait]
    impl Llm for ScriptedLlm {
        async fn complete_json(&self, task: &str, req: LlmRequest) -> Result<(Value, String), String> {
            self.seen.lock().unwrap().push((task.to_string(), req));
            let mut r = self.replies.lock().unwrap();
            if r.is_empty() {
                Err("no more replies".into())
            } else {
                Ok((r.remove(0), "scripted".into()))
            }
        }
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().build().unwrap()
    }

    #[test]
    fn catalogue_cache_hits_and_invalidates_on_new_module() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("modules/alpha");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(
            mods.join("default.json"),
            r#"{ "kind": "alpha", "description": "first custom block", "tags": ["seg", "分割"], "w": 50, "h": 30, "objects": [] }"#,
        )
        .unwrap();

        let extra = tempfile::tempdir().unwrap();
        let extra_mods = extra.path().join("modules/shared-block");
        std::fs::create_dir_all(&extra_mods).unwrap();
        std::fs::write(
            extra_mods.join("default.json"),
            r#"{ "kind": "shared-block", "level": "component", "description": "from extra dir", "tags": ["shared"], "w": 40, "h": 24, "objects": [] }"#,
        )
        .unwrap();
        let extra_ex = extra.path().join("examples");
        std::fs::create_dir_all(&extra_ex).unwrap();
        std::fs::write(
            extra_ex.join("ex1.json"),
            r#"{ "description": "Extra example", "dsl": "fig ex\na: box \"A\"\n" }"#,
        )
        .unwrap();

        let flow = Flow::bare().with_dir(dir.path().to_path_buf()).with_extra_dir(extra.path().to_path_buf());
        let c1 = flow.catalogue_arc();
        let c2 = flow.catalogue_arc();
        assert!(Arc::ptr_eq(&c1, &c2), "second call must hit the in-memory Catalogue cache");
        assert!(c1.library.kinds().contains(&"alpha".to_string()));
        assert!(c1.library.kinds().contains(&"shared-block".to_string()));
        assert_eq!(flow.examples(&c1.library).len(), 1);

        // Catalogue JSON exposes lightweight modules summary list
        let cat_v = catalogue_json(&flow);
        let mods_list = cat_v["modules"].as_array().unwrap();
        let alpha = mods_list.iter().find(|m| m["kind"] == "alpha").expect("alpha in modules");
        assert_eq!(alpha["builtin"], false);
        assert_eq!(alpha["level"], "module");
        assert_eq!(alpha["description"], "first custom block");
        assert_eq!(alpha["tags"], json!(["seg", "分割"]));
        let shared = mods_list.iter().find(|m| m["kind"] == "shared-block").expect("shared-block");
        assert_eq!(shared["level"], "component");
        assert_eq!(shared["builtin"], false);
        let builtin_box = mods_list.iter().find(|m| m["kind"] == "box").expect("builtin box");
        assert_eq!(builtin_box["builtin"], true);
        assert_eq!(builtin_box["level"], "builtin");

        // Adding a new module file invalidates the cache immediately
        let beta = dir.path().join("modules/beta");
        std::fs::create_dir_all(&beta).unwrap();
        std::fs::write(
            beta.join("default.json"),
            r#"{ "kind": "beta", "description": "added later", "w": 40, "h": 30, "objects": [] }"#,
        )
        .unwrap();
        let c3 = flow.catalogue_arc();
        assert!(!Arc::ptr_eq(&c1, &c3), "new module file must invalidate cached Catalogue");
        assert!(c3.library.kinds().contains(&"beta".to_string()));
    }

    #[test]
    fn preview_includes_quality_report_and_min_text_pt_with_page() {
        let flow = Flow::bare();
        let dsl = "fig p\npanel a \"a. Pipeline\"\n  x: image \"$x$\" col=0 lane=0\n  m: box \"Model\" col=1 lane=0\n  y: label \"Out\" col=2 lane=0\n  x -> m -> y\nend\n";
        let spec_no_page = FlowSpec { lore_flow: 1, dsl: dsl.into(), ..Default::default() };
        let v1 = preview(&flow, &spec_no_page, "", 600.0);
        assert!(v1["svg"].as_str().unwrap().contains("<svg"));
        assert!(v1["quality"].is_object());
        assert!(v1["quality"]["issues"].is_u64());
        assert!(v1["quality"]["findings"].is_array());
        assert!(v1["quality"]["min_text_pt"].is_null());

        let spec_with_page = FlowSpec {
            lore_flow: 1,
            dsl: dsl.into(),
            page: Some(PageSpec { width_pt: 500.0, ratio: [3, 2], arrangement: String::new() }),
            ..Default::default()
        };
        let v2 = preview(&flow, &spec_with_page, "", 600.0);
        assert!(v2["quality"]["min_text_pt"].as_f64().unwrap() > 0.0);
    }

    #[test]
    fn draft_uses_knowledge_settle_and_bounded_loop_correction() {
        let llm = ScriptedLlm::new(vec![json!({
            "dsl": "fig seg\npanel a \"a. Pipeline\"\n  x: image \"$x$\" col=0 lane=0\n  u: unet \"U-Net\" col=1 lane=0\n  y: label \"Mask\" col=2 lane=0\n  x -> u -> y\nend\n",
            "vars_new": []
        })]);
        let k = Knowledge {
            modules: vec![ModuleNote {
                kind: "unet".into(),
                title: "3D segmentation U-Net".into(),
                prompt: String::new(),
                inputs: vec![Var { id: "x".into(), kind: "volume".into(), meaning: String::new() }],
                outputs: vec![Var { id: "y".into(), kind: "mask".into(), meaning: String::new() }],
                tags: vec!["segmentation".into()],
                ..Default::default()
            }],
            examples: vec![Example {
                id: "ex-seg".into(),
                title: "My Seg".into(),
                description: "CT volume to segmentation mask".into(),
                dsl: "fig ex\nx: image \"$x$\"\nu: unet \"U\"\nx -> u\n".into(),
                inputs: vec![Var { id: "x".into(), kind: "volume".into(), meaning: String::new() }],
                outputs: vec![Var { id: "y".into(), kind: "mask".into(), meaning: String::new() }],
                tags: vec!["segmentation".into()],
            }],
        };
        let flow = Flow::bare()
            .with_llm(llm.clone())
            .with_knowledge(Arc::new(move || k.clone()));

        let req = DraftRequest {
            description: "A CT volume goes into a segmentation network and outputs a mask".into(),
            doc: String::new(),
            page: Some(PageSpec { width_pt: 500.0, ratio: [16, 9], arrangement: String::new() }),
            traits: Default::default(),
            width: Some(800.0),
            ..Default::default()
        };
        let v = rt().block_on(draft(&flow, &req)).unwrap();
        assert_eq!(v["provider"], "scripted");
        assert!(v["svg"].as_str().unwrap().contains("<svg"));
        assert!(v["spec"]["dsl"].as_str().unwrap().contains("u: unet"));
        assert!(v["info"]["linear"].is_array());
        assert!(v["warnings"].is_array());
        assert!(v["quality"]["issues"].is_u64());
        assert!(v["quality"]["min_text_pt"].as_f64().unwrap() > 0.0);
        assert_eq!(v["told"]["modules"].as_array().unwrap().len(), 1);
        assert_eq!(v["told"]["examples"].as_array().unwrap().len(), 1);
        assert_eq!(v["told"]["modules"][0]["kind"], "unet");

        // Bounded geometric loop-correction test: a saved block whose label spills past its box
        // is repaired when a strictly better draft is returned.
        let dir = tempfile::tempdir().unwrap();
        let cap_dir = dir.path().join("modules/capped");
        std::fs::create_dir_all(&cap_dir).unwrap();
        std::fs::write(
            cap_dir.join("x.json"),
            r#"{ "kind": "capped", "style": "x", "description": "a tight block", "w": 40, "h": 20, "objects": [
                { "id": 0, "name": "cap", "type": "shape", "frame": { "x": 0, "y": 0, "w": 508000, "h": 254000 }, "geom": { "prst": "rect" },
                  "fill": { "kind": "solid", "color": "FFFFFF" }, "line": { "color": "000000", "width_pt": 1.0 },
                  "text": { "insets": [0, 0, 0, 0], "anchor": "ctr", "wrap": true, "paras": [ { "align": "ctr", "runs": [ { "kind": "text", "text": "{{label}}", "look": { "font": "Arial", "size": 10, "color": "role:text" } } ] } ] } } ] }"#,
        )
        .unwrap();
        // First reply spills; propose_text_with's polish gets same bad reply; then draft's bounded loop fixes it!
        let bad_dsl = "fig f\nn: capped \"Supercalifragilisticexpialidocious\" style=x\n";
        let good_dsl = "fig f\nn: capped \"Ok\" style=x\n";
        let llm2 = ScriptedLlm::new(vec![
            json!({ "dsl": bad_dsl, "vars_new": [] }),
            json!({ "dsl": bad_dsl, "vars_new": [] }),
            json!({ "dsl": good_dsl, "vars_new": [] }),
        ]);
        let flow2 = Flow::bare().with_dir(dir.path().to_path_buf()).with_llm(llm2);
        let v2 = rt()
            .block_on(draft(&flow2, &DraftRequest { description: "A tight capped block".into(), ..Default::default() }))
            .unwrap();
        assert!(v2["spec"]["dsl"].as_str().unwrap().contains("\"Ok\""), "{}", v2["spec"]["dsl"]);
        assert_eq!(v2["quality"]["clean"], true);
        assert_eq!(v2["info"]["passes"], 1);
    }

    #[test]
    fn command_applies_closed_set_commands_and_reports_clashes() {
        let dsl = "fig cmd\npanel a \"a. Flow\"\n  x: box \"A\" col=0 lane=0\n  y: box \"B\" col=1 lane=0\n  x -> y\nend\n";
        let spec_v = FlowSpec { lore_flow: 1, dsl: dsl.into(), ..Default::default() }.to_value();

        // Successful command: swap x and y
        let llm = ScriptedLlm::new(vec![json!({
            "commands": [{ "do": "swap", "a": "x", "b": "y" }],
            "unclear": ""
        })]);
        let flow = Flow::bare().with_llm(llm);
        let res = rt()
            .block_on(apply_command(
                &flow,
                &CommandRequest {
                    spec: spec_v.clone(),
                    instruction: "把 x 和 y 對調".into(),
                    doc: String::new(),
                    width: Some(600.0),
                },
            ))
            .unwrap();
        assert_eq!(res["applied"].as_array().unwrap().len(), 1);
        assert!(res["cannot"].as_array().unwrap().is_empty());
        assert!(res["svg"].as_str().unwrap().contains("<svg"));
        assert!(res["quality"].is_object());
        assert!(!res["note"].as_str().unwrap().is_empty());

        // Clash case: unknown block name triggers retry and surfaces helpful clash explanation
        let llm_clash = ScriptedLlm::new(vec![
            json!({ "commands": [{ "do": "swap", "a": "x", "b": "ghost" }], "unclear": "" }),
            json!({ "commands": [{ "do": "swap", "a": "x", "b": "ghost" }], "unclear": "" }),
        ]);
        let flow_clash = Flow::bare().with_llm(llm_clash);
        let res_clash = rt()
            .block_on(apply_command(
                &flow_clash,
                &CommandRequest {
                    spec: spec_v,
                    instruction: "把 x 和 ghost 對調".into(),
                    doc: String::new(),
                    width: None,
                },
            ))
            .unwrap();
        assert!(res_clash["applied"].as_array().unwrap().is_empty());
        assert_eq!(res_clash["cannot"].as_array().unwrap().len(), 1);
        assert!(res_clash["note"].as_str().unwrap().contains("無法套用"), "{}", res_clash["note"]);
        assert!(res_clash["svg"].as_str().unwrap().contains("<svg"));
    }

    #[test]
    fn graph_endpoint_keeps_backwards_compat_and_adds_told_warnings_quality() {
        let llm = ScriptedLlm::new(vec![
            json!({
                "fig": "seg",
                "panels": [{ "id": "a", "title": "a. Seg" }],
                "nodes": [
                    { "id": "x", "module": "image", "label": "$x$", "panel": "a" },
                    { "id": "u", "module": "unet", "label": "U-Net", "panel": "a" }
                ],
                "edges": [{ "from": "x", "to": "u", "kind": "data" }],
                "vars_new": []
            }),
            json!({
                "dsl": "fig seg\npanel a \"a. Seg\"\n  x: image \"$x$\" col=0 lane=0\n  u: unet \"U-Net\" col=1 lane=0\n  x -> u\nend\n",
                "vars_new": []
            }),
        ]);
        let k = Knowledge {
            modules: vec![ModuleNote {
                kind: "unet".into(),
                title: "3D segmentation U-Net".into(),
                tags: vec!["segmentation".into()],
                ..Default::default()
            }],
            examples: vec![],
        };
        let flow = Flow::bare().with_llm(llm).with_knowledge(Arc::new(move || k.clone()));
        let body = DiscussBody {
            step: String::new(),
            source: "A segmentation pipeline using a U-Net".into(),
            answers: json!({ "start": "Segmentation" }),
            doc: String::new(),
            traits: Default::default(),
            mode: String::new(),
            page: None,
            feedback: String::new(),
        };
        let v = rt().block_on(graph_answer(&flow, &body)).unwrap();
        assert!(v["dsl"].as_str().unwrap().contains("unet"));
        assert!(v["linear"].is_array());
        assert!(v["vars_new"].is_array());
        assert!(v["findings"].is_array());
        assert_eq!(v["engine"], "scripted");
        assert!(v["warnings"].is_array());
        assert_eq!(v["told"]["modules"][0]["kind"], "unet");
        assert!(v["quality"]["issues"].is_u64());

        // Text mode also works and returns the same contract
        let body_text = DiscussBody { mode: "text".into(), ..body };
        let vt = rt().block_on(graph_answer(&flow, &body_text)).unwrap();
        assert!(vt["dsl"].as_str().unwrap().contains("col=0 lane=0"));
        assert_eq!(vt["engine"], "scripted");
        assert!(vt["quality"]["issues"].is_u64());
    }

    #[test]
    fn preview_print_size_matches_svg_mm_and_steps_localized() {
        let flow = Flow::bare();
        let spec = FlowSpec {
            lore_flow: 1,
            dsl: "fig demo\na: box \"Hello\\\\World\"\nb: loss \"$\\mathcal L_{seg}$\"\na -> b\n".into(),
            frame: Some([372.0, 300.0]),
            ..Default::default()
        };
        let v = preview(&flow, &spec, "", 1200.0);
        let ps = v["print_size"].as_array().expect("print_size array");
        let sz = v["size"].as_array().expect("size array");
        assert!(ps[0].as_f64().unwrap() >= 372.0);
        assert!((ps[1].as_f64().unwrap() - (sz[1].as_f64().unwrap() + 12.0)).abs() < 1e-6);
        assert!(v["svg"].as_str().unwrap().contains("data-node-id=\"a\""));
        assert!(v["svg"].as_str().unwrap().contains("data-node-id=\"b\""));

        let cat = catalogue_json(&flow);
        let blocks_step = cat["steps"].as_array().unwrap().iter().find(|s| s["id"] == "blocks").unwrap();
        assert_eq!(blocks_step["title"], "幾個區塊");
    }
}
