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
use axum::extract::{Path, Query};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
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
        "returns": crate::story::returns(g, &fig.layout).into_iter().map(|(_,i)| &g.nodes[i].id).collect::<std::collections::BTreeSet<_>>(),
        "crossings": crate::fit::complexity(fig).1,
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
        "story": crate::story::review(&g, &g2, &fig.layout),
        "nodes": g.nodes.iter().map(|n| json!({ "id": n.id, "label": n.label, "module": n.module, "panel": n.panel, "role": n.role, "params": n.params })).collect::<Vec<_>>(),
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
fn object_report(flow:&Flow,cat:&Catalogue,spec:&FlowSpec,fig:&crate::Figure,g:&Graph)->crate::contracts::Report{
    let rules=match crate::contracts::Rules::read(flow.private_dir().as_deref()){
        Ok(r)=>r, Err(e)=>return crate::contracts::Report{issues:vec![e],..Default::default()}
    };
    let mut report=rules.inspect(g,fig,&cat.library,&cat.theme(&spec.theme));
    rules.check_page(&mut report,spec,fig);
    report
}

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
    let notation_findings: Vec<crate::notation::Finding> = notation
        .as_ref()
        .map(|not| {
            let mut g_check = g.clone();
            crate::notation::check_graph(&mut g_check, not).findings
        })
        .unwrap_or_default();
    let (fig, g2) = match render(spec, &cat, notation.as_ref(), &NoMath, spec.frame_rect(), 2) {
        Ok(x) => x,
        Err(e) => return json!({ "error": e, "linear": linear(&g), "notation_findings": notation_findings }),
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
    let contracts=object_report(flow,&cat,spec,&fig,&g2);
    json!({
        "svg": preview_svg(&fig, width),
        "linear": linear(&g),
        "blocks": g2.panels.iter().map(|p| json!({ "id": p.id, "title": p.title, "dir": p.dir })).collect::<Vec<_>>(),
        "story": crate::story::review(&g, &g2, &fig.layout),
        "nodes": g.nodes.iter().map(|n| json!({ "id": n.id, "label": n.label, "module": n.module, "panel": n.panel, "role": n.role, "params": n.params, "parts": crate::modules::parts::fields(n, &theme, &cat.library) })).collect::<Vec<_>>(),
        "lines": lines,
        "suggestions": spec.legend_suggestions(&g),
        "problems": spec.problems(&g),
        "contracts": contracts,
        "warnings": fig.built.warnings.iter().chain(contracts.issues.iter()).collect::<Vec<_>>(),
        "notation_findings": notation_findings,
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
            json!({ "id": n.id, "rect": [pl.rect.x - b.x, pl.rect.y - b.y, pl.rect.w, pl.rect.h], "sites": if pl.ellipse { json!([]) } else { json!(sites) }, "params": n.params })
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
            let (curve_pts, _) = crate::route::resolve_curve(g, &fig.layout, r);
            let curve = curve_pts.map(|c| c.into_iter().map(&at).collect::<Vec<_>>());
            let key = keys.get(r.edge);
            let label_rect = key
                .and_then(|k| fig.layout.edge_labels.get(k))
                .map(|lr| json!([lr[0] - b.x, lr[1] - b.y, lr[2], lr[3]]));
            json!({
                "key": key,
                "from": e.from,
                "to": e.to,
                "kind": e.kind.as_str(),
                "label": e.label,
                "color": e.color,
                "shade": e.shade,
                "dash": e.dash,
                "width": e.width,
                "from_site": r.from_site,
                "to_site": r.to_site,
                "points": r.points.iter().map(|p| at(*p)).collect::<Vec<_>>(),
                "curved": e.curve,
                "curve": curve,
                "runs": runs,
                "label_rect": label_rect,
            })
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
            "tint": r.tint,
            "line": r.line,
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
        let spec_panel = g.panels.iter().find(|q| q.id == p.id);
        let tr = p.title_rect.map(|t| json!([t.x - b.x, t.y - b.y, t.w, t.h]));
        groups.push(json!({
            "kind": "panel",
            "id": p.id,
            "title": p.title,
            "tint": spec_panel.map(|q| q.tint.as_str()).unwrap_or(""),
            "line": spec_panel.map(|q| q.line.as_str()).unwrap_or(""),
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
    /// Available height for the printed figure, after caption allowance.
    #[serde(default)]
    pub max_height_pt: Option<f64>,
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
        let mut style_names: Vec<String> = crate::modules::generator_styles(kind)
            .iter()
            .map(|s| s.to_string())
            .collect();
        if kind == "chart" && style_names.is_empty() {
            style_names.extend(crate::chart::KINDS.iter().map(|s| s.to_string()));
        }
        if let Some(styles) = cat.library.templates.get(kind) {
            for (sname, t) in styles {
                if !style_names.contains(sname) {
                    style_names.push(sname.clone());
                }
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
            "styles": style_names,
            "builtin": true,
        }));
    }
    for kind in cat.library.kinds() {
        let styles = &cat.library.templates[&kind];
        let primary = styles.get(crate::modules::DEFAULT_STYLE).or_else(|| styles.values().next());
        let level = primary.map(|t| if t.level.trim().is_empty() { "module" } else { t.level.trim() }).unwrap_or("module");
        let description = cat.library.description(&kind);
        let style_names: Vec<String> = cat.library.styles(&kind);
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
            "styles": style_names,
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
        "object_types": crate::contracts::Rules::read(flow.private_dir().as_deref()).map(|r|r.objects).unwrap_or_default(),
        // the timeline styles (the neutral ones, then the author's), with what each cannot draw yet
        "timelines": cat.timelines.iter().map(|s| json!({ "id": s.id, "spacing": s.spacing, "name": s.name, "note": s.note, "private": s.private, "cannot": s.cannot })).collect::<Vec<_>>(),
        "timeline_errors": cat.timeline_errors,
        "timeline_colors": cat.timeline_colors,
        "llm": flow.llm.is_some(),
        "knowledge": flow.knowledge.is_some(),
    })
}

/// 1-click auto-draft: `propose_text_with` + `Flow`'s `Knowledge` (Top-K filtered) + `settle` +
/// bounded geometric loop-correction (`look::check`, up to 2 passes keeping only strictly better score).
pub async fn draft(flow: &Flow, req: &DraftRequest) -> Result<Value, (StatusCode, String)> {
    draft_with_sequence(flow, req, &req.description).await
}

/// A manuscript can supply a separate author-written workflow. Do not
/// infer an ordered chain from the abstract, captions or retrieved prose.
pub async fn draft_with_sequence(flow: &Flow, req: &DraftRequest, workflow: &str) -> Result<Value, (StatusCode, String)> {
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
    let prefs = flow.preferences();
    let prefs = prefs.trim();
    if !prefs.is_empty() {
        if !base_desc.is_empty() {
            base_desc.push_str("\n\n");
        }
        base_desc.push_str("## Author's private flowchart preferences\n");
        base_desc.push_str(prefs);
    }
    let assets = crate::icons::gather_assets(&base_desc, notation.as_ref(), &k, lore_icons::Look::Line);
    let enriched_desc = format!("{base_desc}{}", crate::icons::assets_prompt_block(&assets));
    let options = crate::indexed::Settings::read(flow.private_dir().as_deref())
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
    // Never reduce an existing author's DSL to a simple forward-only graph.
    let indexed = prev_dsl.is_empty() && critique.is_empty()
        && options.accepts(if workflow.trim().is_empty() { desc } else { workflow });
    let steps = (indexed && options.ordered).then(|| crate::indexed::sequence(workflow)).flatten();
    let default_theme = if cat.themes.iter().any(|(id, _, _)| id == "lore-macaron") {
        "lore-macaron".to_string()
    } else {
        String::new()
    };
    let rules=crate::contracts::Rules::read(flow.private_dir().as_deref()).map_err(|e|(StatusCode::UNPROCESSABLE_ENTITY,e))?;
    let contract_constraints = rules.prompt_constraints(req.page.as_ref().map(|p| p.width_pt));
    let non_indexed_desc = if contract_constraints.is_empty() {
        enriched_desc.clone()
    } else {
        format!("{enriched_desc}\n\n## Layout and contract rules (must follow)\n{contract_constraints}")
    };
    let author = async { if indexed {
        let source = crate::llm::FlowPrompt {
            description: &base_desc,
            image: None,
            notation: notation.as_ref(),
            library: &cat.library,
            examples: &examples,
            page: page_fmt.clone(),
        };
        crate::indexed::propose(llm.as_ref(), &source, &options, steps.as_deref(), &contract_constraints, |g| {
            rules.prepare(&mut g.clone(), &cat.library, &cat.theme(&default_theme), workflow)
                .map(|_| ())
        }).await
    } else {
        let non_indexed_prompt = crate::llm::FlowPrompt {
            description: &non_indexed_desc,
            image: None,
            notation: notation.as_ref(),
            library: &cat.library,
            examples: &examples,
            page: page_fmt.clone(),
        };
        crate::llm::propose_text_for(llm.as_ref(), &non_indexed_prompt, &k, &effective_emphasis).await
    }};
    // Only the source brief reaches the independent reader. Retrieved examples,
    // private writing hints and previous drafts are not evidence.
    let audit_source = format!("{desc}\n{critique}");
    let reader = async {
        match options.review.as_ref().filter(|_| !desc.is_empty()) {
            Some(review) => review.prepare(&audit_source).await.map(Some),
            None => Ok(None),
        }
    };
    let (drafted, notes) = tokio::join!(author, reader);
    let (mut proposal, shown) = drafted.map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
    let notes = notes.map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;

    if let Ok(resolved) = crate::icons::resolve_icons(&proposal.dsl, lore_icons::Look::Line, llm.as_ref()).await {
        if !resolved.resolved.is_empty() {
            proposal.dsl = resolved.dsl;
            if let Ok(g_new) = crate::dsl::parse_with(&proposal.dsl, &cat.library.kinds()) {
                proposal.graph = g_new;
            }
        }
    }

    let mut best_spec = FlowSpec {
        lore_flow: crate::figure::VERSION,
        dsl: proposal.dsl.clone(),
        theme: default_theme,
        page: req.page.clone(),
        ..Default::default()
    };
    let format_draft=|spec:&mut FlowSpec|->Result<(),(StatusCode,String)>{
        let mut g=spec.graph(&cat.library).map_err(|e|(StatusCode::UNPROCESSABLE_ENTITY,e))?;
        if rules.prepare(&mut g,&cat.library,&cat.theme(&spec.theme),if prev_dsl.is_empty(){workflow}else{prev_dsl})
            .map_err(|e|(StatusCode::UNPROCESSABLE_ENTITY,e))?{
            spec.dsl=crate::dsl::to_dsl(&g);
        }
        Ok(())
    };
    format_draft(&mut best_spec)?;
    let (mut best_fig, mut best_g) = render(&best_spec, &cat, notation.as_ref(), &NoMath, best_spec.frame_rect(), 2)
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
    let mut best_score = quality_score(&best_fig, &best_g);

    // Apply structural settle rules; keep settled result when it renders cleanly without worsening score.
    let (settled_g, mut settled_notes) = crate::settle::settle(&proposal.graph);
    if steps.is_some() { settled_notes.clear(); }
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

    let choice = if indexed {
        crate::motif::candidate(&options.rules, steps.as_deref(), &best_spec, &best_fig, &best_g, &cat, notation.as_ref())
    } else { None };
    let adapted = choice.is_some();
    if let Some((s, f, g)) = choice {
        best_spec = s;
        best_fig = f;
        best_g = g;
    }
    // Re-render the complete diagram. An improvement local to a panel is
    // not sufficient if it degrades another panel or the printed version.
    let trial_layout = |candidate: Graph, current: &FlowSpec, fig: &crate::Figure,
                        graph: &Graph, entry: bool| {
        let trial = FlowSpec { dsl: crate::dsl::to_dsl(&candidate), ..current.clone() };
        if trial.graph(&cat.library).ok()? != candidate { return None; }
        let (f,g) = render(&trial, &cat, notation.as_ref(), &NoMath, trial.frame_rect(), 2).ok()?;
        if entry && !f.layout.nodes.first().is_some_and(|p| p.lane == 0 && p.layer == 0) {
            return None;
        }
        let (forced,cross,bends) = crate::fit::complexity(fig);
        let (a,b,c) = crate::fit::complexity(&f);
        let width = req.page.as_ref().map_or(fig.layout.bounds.w, |p| p.width_pt);
        if a > forced || b > cross || c > bends || (!entry && b == cross && c == bends)
            || quality_score(&f,&g) > quality_score(fig,graph)
            || f.built.warnings.len() > fig.built.warnings.len()
            || crate::fit::measured(&trial, &f, width).0 + 1e-6 < crate::fit::measured(current, fig, width).0
            || (req.page.is_some() && !crate::fit::fits_column(current, &trial, &cat,
                notation.as_ref(), req.max_height_pt, flow.private_dir().as_deref()))
        {
            return None;
        }
        Some((trial, f, g))
    };
    let fresh = indexed && options.narrative && steps.is_none();
    let mut grouping = Value::Null;
    if fresh && options.group_results
        && let Ok(raw) = best_spec.graph(&cat.library)
        && let Some((candidate, mut trace)) = crate::result_pair::propose(&raw)
        && let Some(result) = trial_layout(candidate, &best_spec, &best_fig, &best_g, false)
    {
        trace["original"] = json!(best_spec.dsl);
        grouping = trace;
        (best_spec, best_fig, best_g) = result;
    }
    // A secondary branch may have taken the leading lane during routing.
    let mut led = false;
    if fresh && options.lead_input
        && best_fig.layout.nodes.first().is_some_and(|p| p.lane > 0)
        && let Ok(mut candidate) = best_spec.graph(&cat.library)
        && let Some(first) = candidate.nodes.first_mut().filter(|n| n.role == "input")
    {
        first.params.insert("lead".into(), json!(true));
        if let Some(result) = trial_layout(candidate, &best_spec, &best_fig, &best_g, true) {
            led = true;
            (best_spec, best_fig, best_g) = result;
        }
    }
    let mut redirected = false;
    if fresh && options.direction_min_pt.is_some()
        && let Some(result) = crate::direction::trial(&best_spec, &best_g, &best_fig,
            &cat, notation.as_ref(), flow.private_dir().as_deref(), &options, req.max_height_pt)
    {
        (best_spec, best_fig, best_g) = result;
        redirected = true;
    }
    // Bounded geometric loop-correction (up to 2 passes), keeping ONLY strictly better scores.
    let mut passes = 0usize;
    let kinds = cat.library.kinds();
    let repair_limit = if indexed { 0 } else { 2 };
    for _ in 0..repair_limit {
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

    // Repairs may introduce different modules. Re-apply their contracts to the
    // actual saved DSL before allowing any draft to leave the generator.
    let before=best_spec.dsl.clone();
    let new_method = prev_dsl.is_empty() && req.page.is_some() && req.max_height_pt.is_some();
    let mut evaluations = Vec::new();
    if new_method {
        let mut g = best_spec.graph(&cat.library)
            .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
        evaluations = crate::chart::evaluation_steps(&mut g,desc);
        if !evaluations.is_empty() {
            best_spec.dsl = crate::dsl::to_dsl(&g);
        }
    }
    format_draft(&mut best_spec)?;
    if best_spec.dsl!=before{
        (best_fig,best_g)=render(&best_spec,&cat,notation.as_ref(),&NoMath,best_spec.frame_rect(),2)
            .map_err(|e|(StatusCode::UNPROCESSABLE_ENTITY,e))?;
    }
    let mut report=object_report(flow,&cat,&best_spec,&best_fig,&best_g);
    // Try the local grammar only on a fresh draft. Never rewrite a revision,
    // a pinned drawing, or a graph's semantic content to force a match.
    let mut learned = crate::grammar::Applied::default();
    if prev_dsl.is_empty() && best_spec.place.is_empty() && best_spec.ends.is_empty() {
        let book = crate::grammar::Grammar::read(flow.private_dir().as_deref())
            .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
        let mut candidate = best_spec.graph(&cat.library)
            .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
        let geometry = book.composition_in(&candidate, &best_spec, &cat.theme(&best_spec.theme));
        let applied = book.apply(&mut candidate);
        if geometry.is_some() || applied.panels + applied.defaults > 0 {
            let mut spec = FlowSpec { dsl: crate::dsl::to_dsl(&candidate), ..best_spec.clone() };
            if let Some(plan) = geometry {
                spec.other.insert("composition_v1".into(), plan);
            }
            if let Ok((fig, graph)) = render(&spec, &cat, notation.as_ref(), &NoMath, spec.frame_rect(), 2) {
                let check = object_report(flow, &cat, &spec, &fig, &graph);
                if check.issues.is_empty()
                    && (!report.issues.is_empty() || quality_score(&fig, &graph) <= quality_score(&best_fig, &best_g))
                {
                    (best_spec, best_fig, best_g, report) = (spec, fig, graph, check);
                    learned = applied;
                }
            }
        }
    }
    if !report.issues.is_empty(){
        let mut horizontal=best_g.clone();
        for panel in &mut horizontal.panels {
            if panel.dir != "left" { panel.dir = "right".into(); }
        }
        for e in &mut horizontal.edges{
            if let Some(i) = best_g.node_index(&e.from)
                && report.types.get(&e.from) == Some(&crate::contracts::Kind::Function)
            {
                e.from_side = best_g.port_side(&best_g.nodes[i], false).into();
            }
            if let Some(i) = best_g.node_index(&e.to)
                && report.types.get(&e.to) == Some(&crate::contracts::Kind::Function)
            {
                e.to_side = best_g.port_side(&best_g.nodes[i], true).into();
            }
        }
        let trial=FlowSpec{dsl:crate::dsl::to_dsl(&horizontal),..best_spec.clone()};
        if let Ok((fig,g))=render(&trial,&cat,notation.as_ref(),&NoMath,trial.frame_rect(),2){
            let checked=object_report(flow,&cat,&trial,&fig,&g);
            if checked.issues.is_empty(){
                (best_spec,best_fig,best_g,report)=(trial,fig,g,checked);
            }
        }
    }
    let mut recomposed = false;
    let prefer_rows = req.max_height_pt.is_some()
        && crate::fit::recompose::two_rows(&best_g, &best_spec);
    if prev_dsl.is_empty() && (!report.issues.is_empty() || prefer_rows) {
        let policy = crate::fit::Policy::read(flow.private_dir().as_deref())
            .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY,e))?;
        if let Some(result) = crate::fit::recompose::draft(
            &best_spec, &cat, notation.as_ref(), &rules, &policy, req.max_height_pt, workflow,
        ) {
            (best_spec, best_fig, best_g, report) = result;
            recomposed = true;
        }
    }
    // Contract-guided revision loop: instead of silently surrendering with 422 after the first
    // blind draft fails print/boundary contracts, feed the concrete violations back to the model
    // so it condenses labels, merges parallel branches, or fixes panel boundaries to pass.
    if !report.issues.is_empty() {
        let policy = crate::fit::Policy::read(flow.private_dir().as_deref()).unwrap_or_default();
        let page_w = req.page.as_ref().map(|p| p.width_pt).filter(|w| *w > 0.0);
        let cur_min_pt = |sp: &FlowSpec, f: &crate::Figure| -> f64 {
            page_w.map_or(f64::INFINITY, |w| crate::fit::measured(sp, f, w).0)
        };
        let plate_hint = |g: &Graph, sp: &FlowSpec| -> Option<String> {
            let p = sp.page.as_ref().filter(|p| p.width_pt > 0.0)?;
            let mut fmt = crate::plate::Format::new(p.width_pt, (p.ratio[0].max(1), p.ratio[1].max(1)));
            if rules.min_text_pt() > 0.0 {
                fmt.min_text_pt = rules.min_text_pt();
            }
            let theme = cat.theme(&sp.theme);
            let vars = crate::text::Vars::default();
            let no_img = |_: &str| None;
            let meas = crate::plate::Measure { theme: &theme, vars: &vars, library: &cat.library, image_size: &no_img };
            let placements = crate::plate::place(g, &fmt, &meas)?;
            let best = placements.first()?;
            let b = crate::plate::binding(g, &fmt, best, &meas);
            let axis = if b.tall { "height" } else { "width" };
            let binding_panels: Vec<String> = b
                .areas
                .iter()
                .filter(|a| a.binds)
                .map(|a| {
                    let title = g
                        .panels
                        .iter()
                        .find(|pn| pn.id == a.id)
                        .map(|pn| pn.title.as_str())
                        .filter(|t| !t.is_empty())
                        .unwrap_or(a.id.as_str());
                    format!("{title} ({} cols x {} rows)", a.cols, a.rows)
                })
                .collect();
            if binding_panels.is_empty() {
                return None;
            }
            Some(format!(
                "Plate grid diagnosis ({:.0} pt, {}:{}): bound by {} at {:.1} pt (max achievable by rearrangement alone: {:.1} pt). Overloaded panel(s): {}. Condense labels or merge parallel nodes inside those panel(s) so blocks fit the grid cells cleanly.",
                p.width_pt,
                p.ratio[0].max(1),
                p.ratio[1].max(1),
                axis,
                b.text_pt,
                b.text_if_shaped_pt,
                binding_panels.join(", ")
            ))
        };
        for _ in 0..2 {
            if report.issues.is_empty() {
                break;
            }
            let mut enriched_issues = report.issues.clone();
            if let Some(hint) = plate_hint(&best_g, &best_spec) {
                enriched_issues.push(hint);
            }
            let cand_dsl = if indexed && steps.is_none() {
                let source = crate::llm::FlowPrompt {
                    description: &base_desc,
                    image: None,
                    notation: notation.as_ref(),
                    library: &cat.library,
                    examples: &examples,
                    page: page_fmt.clone(),
                };
                let Ok(revised) = crate::indexed::revise(
                    llm.as_ref(),
                    &source,
                    &options,
                    &best_g,
                    &enriched_issues,
                    &contract_constraints,
                    |g| {
                        rules
                            .prepare(&mut g.clone(), &cat.library, &cat.theme(&best_spec.theme), workflow)
                            .map(|_| ())
                    },
                )
                .await
                else {
                    break;
                };
                revised.dsl
            } else {
                let repair_sys = format!(
                    "You revise a lore-flow DSL figure so it passes every layout and print contract while preserving the study's true facts. Reply with one JSON object {{\"dsl\": \"<full corrected figure text>\", \"vars_new\": []}}.\n{}",
                    contract_constraints
                );
                let repair_user = format!(
                    "Current figure text:\n```\n{}\n```\n\nContract checks failed with these issues:\n- {}\n\nFix ALL listed issues (shorten labels to 2–4 words, group parallel branches, or keep each model's input/output in the same panel or use box for workflow steps). Return the full corrected JSON object.",
                    best_spec.dsl.trim_end(),
                    enriched_issues.join("\n- ")
                );
                let repair_req = LlmRequest::chat(repair_sys, vec![Message::user(repair_user)])
                    .json(crate::llm::text_schema())
                    .max_tokens(8000);
                let Ok((val, _)) = llm.complete_json(crate::llm::TASK, repair_req).await else {
                    break;
                };
                let Ok(dsl) = crate::llm::reply_text(&val) else {
                    break;
                };
                dsl
            };
            let mut cand_spec = FlowSpec {
                lore_flow: crate::figure::VERSION,
                dsl: cand_dsl,
                theme: best_spec.theme.clone(),
                page: req.page.clone(),
                ..Default::default()
            };
            if format_draft(&mut cand_spec).is_err() {
                continue;
            }
            let Ok((mut cand_fig, mut cand_g)) =
                render(&cand_spec, &cat, notation.as_ref(), &NoMath, cand_spec.frame_rect(), 2)
            else {
                continue;
            };
            let mut cand_report = object_report(flow, &cat, &cand_spec, &cand_fig, &cand_g);
            if !cand_report.issues.is_empty() {
                if let Some(res) = crate::fit::recompose::draft(
                    &cand_spec,
                    &cat,
                    notation.as_ref(),
                    &rules,
                    &policy,
                    req.max_height_pt,
                    workflow,
                ) {
                    (cand_spec, cand_fig, cand_g, cand_report) = res;
                    recomposed = true;
                }
            }
            let improved = cand_report.issues.is_empty()
                || cand_report.issues.len() < report.issues.len()
                || (cand_report.issues.len() == report.issues.len()
                    && cur_min_pt(&cand_spec, &cand_fig) > cur_min_pt(&best_spec, &best_fig) + 0.1);
            if improved {
                best_spec = cand_spec;
                best_fig = cand_fig;
                best_g = cand_g;
                report = cand_report;
                passes += 1;
            }
            if report.issues.is_empty() {
                break;
            }
        }
    }
    if !report.issues.is_empty(){
        return Err((StatusCode::UNPROCESSABLE_ENTITY,report.issues.join("；")));
    }
    // Check the final graph, including changes from layout-repair calls.
    // Do not treat number literals in retrieved examples as measurements.
    let previous = crate::dsl::parse_with(prev_dsl, &kinds).ok();
    let missing = crate::chart::missing_measurements(&best_g, &format!("{desc}\n{critique}"), previous.as_ref());
    if !missing.is_empty() {
        return Err((StatusCode::UNPROCESSABLE_ENTITY,
            format!("柱狀圖 {} 缺少可核對的來源數值。請補上各組實測值，或改用評估步驟圖示。", missing.join("、"))));
    }

    let width = req.width.unwrap_or(900.0).clamp(100.0, 4000.0);
    let orig_g = best_spec.graph(&cat.library).unwrap_or_else(|_| best_g.clone());
    let mut info = render_info(&best_spec, &cat, &orig_g, &best_g, &best_fig);
    info["contracts"] = json!(report);
    info["layout_transfer"] = json!(learned);
    if recomposed { info["recomposed"] = json!(true); }
    if !evaluations.is_empty() { info["evaluation_steps"] = json!(evaluations); }
    info["settled"] = json!(settled_notes);
    info["passes"] = json!(passes);
    info["indexed"] = json!(indexed);
    info["adapted"] = json!(adapted);
    if redirected { info["reading_direction"] = json!(true); }
    if led { info["lead_input"] = json!(true); }
    if !grouping.is_null() { info["grouped_results"] = grouping; }
    info["ordered"] = json!(steps.is_some());
    info["retried"] = json!(proposal.retried);
    if let Some(notes) = notes {
        info["review"] = notes.compare(&audit_source, &best_spec.dsl, &orig_g).await
            .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e))?;
    }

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
        crate::command::sync_spec_ends(&mut spec, &said.graph, &said.commands);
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
    let compile = |mut spec:FlowSpec| {
        let fail=|e|(StatusCode::UNPROCESSABLE_ENTITY,e);
        let rules=crate::contracts::Rules::read(f.private_dir().as_deref()).map_err(fail)?;
        let mut g=spec.graph(&cat.library).map_err(fail)?;
        if rules.prepare(&mut g,&cat.library,&cat.theme(&spec.theme),&desc).map_err(fail)?{
            spec.dsl=crate::dsl::to_dsl(&g);
        }
        let (fig,g2)=render(&spec,&cat,n.as_ref(),&NoMath,spec.frame_rect(),2).map_err(fail)?;
        let report=object_report(f,&cat,&spec,&fig,&g2);
        if !report.issues.is_empty(){return Err(fail(report.issues.join("；")))}
        let quality=quality_report(&fig,&g2,spec.page.as_ref());
        Ok((spec.dsl,g,fig.built.warnings,quality))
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
        let (dsl,g,_,quality)=compile(spec)?;
        Ok(json!({
            "dsl": dsl,
            "linear": linear(&g),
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
        let (dsl,g,warnings,quality)=compile(spec)?;
        Ok(json!({
            "dsl": dsl,
            "linear": linear(&g),
            "vars_new": p.graph.vars_new,
            "findings": p.notation.findings.iter().map(|x| json!({ "code": x.code, "message": x.message })).collect::<Vec<_>>(),
            "engine": p.provider,
            "warnings": warnings,
            "told": told_json(&shown),
            "quality": quality,
        }))
    }
}

const CURATED_ICONS: &[&str] = &[
    // Academic, ML & data workflow (Tabler)
    "tabler:database",
    "tabler:cpu",
    "tabler:brain",
    "tabler:server",
    "tabler:file-text",
    "tabler:photo",
    "tabler:chart-bar",
    "tabler:chart-line",
    "tabler:lock",
    "tabler:shield-check",
    "tabler:adjustments",
    "tabler:filter",
    "tabler:layers-subtract",
    "tabler:git-branch",
    "tabler:arrows-split",
    "tabler:check",
    "tabler:alert-triangle",
    "tabler:flame",
    "tabler:snowflake",
    "tabler:eye",
    "tabler:search",
    "tabler:stethoscope",
    "tabler:heart-rate-monitor",
    "tabler:lungs",
    "tabler:microscope",
    "tabler:hospital",
    "tabler:user",
    "tabler:users",
    "tabler:cloud",
    "tabler:settings",
    "tabler:code",
    "tabler:table",
    "tabler:list-check",
    "tabler:clock",
    "tabler:target",
    "tabler:sparkles",
    "tabler:flask",
    "tabler:pencil",
    "tabler:network",
    "tabler:chart-dots",
    "tabler:binary",
    "tabler:robot",
    "tabler:dna",
    "tabler:activity",
    // Medical & clinical (HealthIcons)
    "healthicons:xray",
    "healthicons:xray-outline",
    "healthicons:hospital-outline",
    "healthicons:doctor-outline",
    "healthicons:lungs-outline",
    "healthicons:clinical-fe-outline",
    "healthicons:medical-records-outline",
    "healthicons:radiology-outline",
    "healthicons:microscope-outline",
    "healthicons:heart-outline",
    "healthicons:stethoscope-outline",
    "healthicons:outpatient-outline",
];

#[derive(Debug, Clone, Deserialize, Default)]
pub struct IconsQuery {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub set: Option<String>,
    #[serde(default)]
    pub look: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

fn parse_icon_look(look: Option<&str>) -> Option<lore_icons::Look> {
    match look.map(str::trim).unwrap_or("") {
        "line" | "outline" => Some(lore_icons::Look::Line),
        "filled" | "solid" => Some(lore_icons::Look::Filled),
        _ => None,
    }
}

fn icon_look_str(look: lore_icons::Look) -> &'static str {
    match look {
        lore_icons::Look::Line => "line",
        lore_icons::Look::Filled => "filled",
    }
}

/// JSON payload for `GET /flow/api/icons`.
pub fn icons_json(q: Option<&str>, set: Option<&str>, look: Option<&str>, limit: Option<usize>) -> Value {
    let limit = limit.unwrap_or(48).clamp(1, 120);
    let set_filter = set
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");
    let look_filter = parse_icon_look(look);
    let raw_q = q.map(str::trim).unwrap_or("");

    let mut hits: Vec<lore_icons::Hit> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    if raw_q.is_empty() {
        for &cid in CURATED_ICONS {
            if hits.len() >= limit {
                break;
            }
            // If user explicitly asked for filled look, try converting a line curated id to its filled counterpart
            let candidate_id: String = if look_filter == Some(lore_icons::Look::Filled) {
                if let Some(rest) = cid.strip_prefix("tabler:") {
                    if rest.ends_with("-filled") {
                        cid.to_string()
                    } else {
                        let filled = format!("tabler:{rest}-filled");
                        if lore_icons::exists(&filled) { filled } else { cid.to_string() }
                    }
                } else if let Some(rest) = cid.strip_prefix("healthicons:") {
                    if let Some(base) = rest.strip_suffix("-outline") {
                        let filled = format!("healthicons:{base}");
                        if lore_icons::exists(&filled) { filled } else { cid.to_string() }
                    } else {
                        cid.to_string()
                    }
                } else {
                    cid.to_string()
                }
            } else {
                cid.to_string()
            };

            if !lore_icons::exists(&candidate_id) {
                continue;
            }
            let Some(hit) = lore_icons::lookup(&candidate_id) else {
                continue;
            };
            if set_filter.is_some_and(|sf| sf != hit.set) {
                continue;
            }
            if look_filter.is_some_and(|lf| lf != hit.look) {
                continue;
            }
            if seen.insert(hit.id.clone()) {
                hits.push(hit);
            }
        }
    } else {
        // Direct `<set>:<name>` lookup first
        if raw_q.contains(':')
            && let Some(hit) = lore_icons::lookup(raw_q)
            && set_filter.is_none_or(|sf| sf == hit.set)
            && look_filter.is_none_or(|lf| lf == hit.look)
            && seen.insert(hit.id.clone())
        {
            hits.push(hit);
        }

        // Translate CJK keywords via crate::icons::CJK_ICON_MAP
        let mut sub_queries: Vec<String> = Vec::new();
        for (zh, en) in crate::icons::CJK_ICON_MAP {
            if raw_q.contains(zh) && !sub_queries.iter().any(|s| s == en) {
                sub_queries.push((*en).to_string());
            }
        }
        // Keep ASCII query portion if present
        let ascii: String = raw_q
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == ' ' { c } else { ' ' })
            .collect();
        let ascii_trimmed = ascii.split_whitespace().collect::<Vec<_>>().join(" ");
        if !ascii_trimmed.is_empty() && !sub_queries.iter().any(|s| s.eq_ignore_ascii_case(&ascii_trimmed)) {
            sub_queries.insert(0, ascii_trimmed);
        }
        if sub_queries.is_empty() {
            sub_queries.push(raw_q.to_string());
        }

        for sq in &sub_queries {
            if hits.len() >= limit {
                break;
            }
            for h in lore_icons::search_filtered(sq, set_filter, look_filter, limit) {
                if seen.insert(h.id.clone()) {
                    hits.push(h);
                    if hits.len() >= limit {
                        break;
                    }
                }
            }
        }
    }

    let icons: Vec<Value> = hits
        .into_iter()
        .filter_map(|h| {
            let svg = lore_icons::svg(&h.id)?;
            Some(json!({
                "id": h.id,
                "set": h.set,
                "title": h.title,
                "look": icon_look_str(h.look),
                "svg": svg,
            }))
        })
        .collect();
    let total = icons.len();
    json!({ "icons": icons, "total": total })
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ModulePreviewQuery {
    pub kind: String,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub width: Option<f64>,
}

/// Fast no-LLM SVG thumbnail for a single module (`GET /flow/api/module-preview`).
pub fn module_preview_svg(
    flow: &Flow,
    kind: &str,
    style: Option<&str>,
    theme_id: Option<&str>,
    width: Option<f64>,
) -> Result<String, (StatusCode, String)> {
    let kind = kind.trim();
    if !crate::spec::valid_id(kind) {
        return Err((StatusCode::BAD_REQUEST, format!("無效的模組種類：{kind:?}")));
    }
    let cat = flow.catalogue_arc();
    let is_builtin = crate::spec::MODULES.iter().any(|(m, _)| *m == kind);
    let is_library = cat.library.templates.contains_key(kind);
    if !is_builtin && !is_library {
        return Err((StatusCode::NOT_FOUND, format!("找不到模組種類：{kind}")));
    }
    let style = style.map(str::trim).unwrap_or("");
    let mut node = crate::spec::Node {
        id: "m".into(),
        module: kind.to_string(),
        label: match kind {
            "op" => "+".into(),
            "loss" => "$\\mathcal{L}$".into(),
            "brace" => String::new(),
            _ => "Preview".into(),
        },
        ..Default::default()
    };
    if kind == "icon" {
        node.params.insert("icon".into(), json!("tabler:cpu"));
    }
    if kind == "chart" {
        let chart_kind = if !style.is_empty() && crate::chart::KINDS.contains(&style) {
            style
        } else {
            "bars"
        };
        node.params.insert("chart".into(), json!(chart_kind));
    } else if !style.is_empty() {
        node.style = style.to_string();
    }
    let g = Graph {
        fig: "preview".into(),
        nodes: vec![node],
        ..Default::default()
    };
    let theme = cat.theme(theme_id.unwrap_or(""));
    let d = crate::Drawing {
        theme,
        library: cat.library.clone(),
        notation: None,
        math: &NoMath,
        options: crate::layout::LayoutOptions {
            frame: crate::layout::Rect::new(0.0, 0.0, 160.0, 100.0),
            ..Default::default()
        },
        first_id: 2,
        pictures: None,
    };
    let fig = crate::draw(&g, &d).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e.to_string()))?;
    let w = width.unwrap_or(160.0).clamp(40.0, 600.0);
    Ok(preview_svg(&fig, w))
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct CreateModuleRequest {
    pub kind: String,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub shape: Option<String>,
    #[serde(default)]
    pub fill: Option<String>,
    #[serde(default)]
    pub line: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub layers: Vec<String>,
    #[serde(default)]
    pub objects: Option<Value>,
    #[serde(default)]
    pub w: Option<f64>,
    #[serde(default)]
    pub h: Option<f64>,
}

fn sanitize_module_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch == ' ') && !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn module_color_token(raw: Option<&str>, fallback: &str) -> String {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return fallback.to_string();
    };
    if s.starts_with("role:") || s.starts_with("theme:") || s.starts_with("layer:") {
        return s.to_string();
    }
    let hex = s.trim_start_matches('#');
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return hex.to_uppercase();
    }
    fallback.to_string()
}

fn build_module_objects(req: &CreateModuleRequest) -> (f64, f64, Value) {
    let emu = crate::modules::emu;
    let fill_col = module_color_token(req.fill.as_deref(), "role:fill");
    let line_col = module_color_token(req.line.as_deref(), "role:line");
    let shape_raw = req.shape.as_deref().map(str::trim).unwrap_or("roundRect");
    let (prst, adj): (&str, Option<f64>) = match shape_raw {
        "rect" | "rectangle" => ("rect", None),
        "pill" => ("roundRect", Some(50_000.0)),
        "round" | "roundRect" | "rounded" => ("roundRect", Some(16_000.0)),
        "trapezoid" => ("trapezoid", None),
        "parallelogram" => ("parallelogram", None),
        "hexagon" => ("hexagon", None),
        "ellipse" | "oval" => ("ellipse", None),
        "can" | "cylinder" => ("can", None),
        _ => ("roundRect", Some(16_000.0)),
    };

    let has_icon = req
        .icon
        .as_deref()
        .map(str::trim)
        .is_some_and(|id| !id.is_empty() && lore_icons::icon(id).is_some());
    let has_layers = !req.layers.is_empty();
    let w = req.w.filter(|v| *v >= 20.0 && *v <= 400.0).unwrap_or(if has_layers { 96.0 } else { 84.0 });
    let h = req.h.filter(|v| *v >= 16.0 && *v <= 300.0).unwrap_or(if has_layers { 56.0 } else { 44.0 });

    let mut geom = json!({ "prst": prst });
    if let Some(a) = adj {
        geom["adj"] = json!({ "adj": a });
    }
    let text_slot = req
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("{{label}}");

    let mut objs: Vec<Value> = Vec::new();

    if has_layers {
        // Outer container frame + inner layer bars
        objs.push(json!({
            "id": 0,
            "name": "body",
            "type": "shape",
            "frame": { "x": 0, "y": 0, "w": emu(w), "h": emu(h) },
            "geom": geom,
            "fill": { "kind": "solid", "color": fill_col },
            "line": { "color": line_col, "width_pt": 1.0 }
        }));
        let n_layers = req.layers.len().min(8);
        let pad_x = 6.0;
        let top_h = 14.0;
        let pad_y = 5.0;
        let gap = 3.0;
        let avail_w = (w - 2.0 * pad_x - gap * (n_layers.saturating_sub(1) as f64)).max(10.0);
        let bar_w = avail_w / (n_layers as f64);
        let bar_h = (h - top_h - pad_y - 3.0).max(12.0);
        // Header label inside top strip
        objs.push(json!({
            "id": 0,
            "name": "title",
            "type": "text",
            "frame": { "x": emu(4.0), "y": emu(2.0), "w": emu(w - 8.0), "h": emu(top_h) },
            "geom": { "prst": "rect" },
            "fill": { "kind": "none" },
            "text": {
                "insets": [0, 0, 0, 0],
                "anchor": "ctr",
                "wrap": true,
                "paras": [{
                    "align": "ctr",
                    "runs": [{
                        "kind": "text",
                        "text": text_slot,
                        "look": { "font": "Arial", "size": 9.0, "bold": true, "color": "role:text" }
                    }]
                }]
            }
        }));
        for (i, layer) in req.layers.iter().take(n_layers).enumerate() {
            let bx = pad_x + i as f64 * (bar_w + gap);
            objs.push(json!({
                "id": 0,
                "name": format!("layer-{i}"),
                "type": "shape",
                "frame": { "x": emu(bx), "y": emu(top_h + 2.0), "w": emu(bar_w), "h": emu(bar_h) },
                "geom": { "prst": "roundRect", "adj": { "adj": 12000.0 } },
                "fill": { "kind": "solid", "color": "theme:paper" },
                "line": { "color": line_col, "width_pt": 0.75 },
                "text": {
                    "insets": [12700, 12700, 12700, 12700],
                    "anchor": "ctr",
                    "wrap": true,
                    "paras": [{
                        "align": "ctr",
                        "runs": [{
                            "kind": "text",
                            "text": layer,
                            "look": { "font": "Arial", "size": 7.5, "color": "role:text" }
                        }]
                    }]
                }
            }));
        }
    } else {
        let left_inset = if has_icon { emu(24.0) } else { emu(6.0) };
        objs.push(json!({
            "id": 0,
            "name": "body",
            "type": "shape",
            "frame": { "x": 0, "y": 0, "w": emu(w), "h": emu(h) },
            "geom": geom,
            "fill": { "kind": "solid", "color": fill_col },
            "line": { "color": line_col, "width_pt": 1.0 },
            "text": {
                "insets": [left_inset, emu(3.0), emu(6.0), emu(3.0)],
                "anchor": "ctr",
                "wrap": true,
                "paras": [{
                    "align": "ctr",
                    "runs": [{
                        "kind": "text",
                        "text": text_slot,
                        "look": { "font": "Arial", "size": 10.0, "color": "role:text" }
                    }]
                }]
            }
        }));
    }

    if let Some(icon_id) = req.icon.as_deref().map(str::trim).filter(|s| !s.is_empty())
        && let Some(ic) = lore_icons::icon(icon_id)
    {
        let side = 16.0f64.min(h * 0.55);
        let ix = 6.0;
        let iy = if has_layers { 2.0 } else { (h - side) / 2.0 };
        let icon_frame = lore_canvas::Frame::new(emu(ix), emu(iy), emu(side), emu(side));
        let icon_objs = lore_icons::objects(&ic, icon_frame, "000000", 0, "icon");
        for mut io in icon_objs {
            io.id = 0;
            if let Ok(mut iv) = serde_json::to_value(&io) {
                replace_placeholder_hex(&mut iv, &line_col);
                objs.push(iv);
            }
        }
    }

    if let Some(badge) = req.badge.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(ic) = lore_icons::icon(badge) {
            let side = 12.0;
            let bx = (w - side - 2.0).max(0.0);
            let badge_frame = lore_canvas::Frame::new(emu(bx), emu(2.0), emu(side), emu(side));
            let badge_objs = lore_icons::objects(&ic, badge_frame, "000000", 0, "badge");
            for mut bo in badge_objs {
                bo.id = 0;
                if let Ok(mut bv) = serde_json::to_value(&bo) {
                    replace_placeholder_hex(&mut bv, &line_col);
                    objs.push(bv);
                }
            }
        } else {
            let bw = (badge.chars().count() as f64 * 5.2 + 8.0).clamp(18.0, w * 0.55);
            let bh = 12.0;
            let bx = (w - bw - 2.0).max(0.0);
            objs.push(json!({
                "id": 0,
                "name": "badge",
                "type": "shape",
                "frame": { "x": emu(bx), "y": emu(2.0), "w": emu(bw), "h": emu(bh) },
                "geom": { "prst": "roundRect", "adj": { "adj": 50000.0 } },
                "fill": { "kind": "solid", "color": line_col },
                "line": { "color": line_col, "width_pt": 0.5 },
                "text": {
                    "insets": [12700, 0, 12700, 0],
                    "anchor": "ctr",
                    "wrap": false,
                    "paras": [{
                        "align": "ctr",
                        "runs": [{
                            "kind": "text",
                            "text": badge,
                            "look": { "font": "Arial", "size": 7.0, "bold": true, "color": "theme:paper" }
                        }]
                    }]
                }
            }));
        }
    }

    (w, h, Value::Array(objs))
}

fn replace_placeholder_hex(v: &mut Value, target: &str) {
    match v {
        Value::Object(m) => {
            if m.get("color").and_then(Value::as_str) == Some("000000") {
                m.insert("color".into(), Value::String(target.to_string()));
            }
            for x in m.values_mut() {
                replace_placeholder_hex(x, target);
            }
        }
        Value::Array(a) => {
            for x in a {
                replace_placeholder_hex(x, target);
            }
        }
        _ => {}
    }
}

fn writable_modules_dir(flow: &Flow) -> Option<PathBuf> {
    flow.private_dir()
        .or_else(|| flow.extra_dirs.first().cloned())
        .or_else(|| flow.app_dir.clone())
        .map(|d| d.join("modules"))
}

fn clear_catalogue_cache(flow: &Flow) {
    if let Ok(mut guard) = flow.cat_cache.write() {
        *guard = None;
    }
}

/// Create or update a custom module template (`POST /flow/api/modules`).
pub fn create_module(flow: &Flow, req: &CreateModuleRequest) -> Result<Value, (StatusCode, String)> {
    let kind = sanitize_module_slug(&req.kind);
    if kind.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "模組 kind 不可為空（僅允許小寫英數與 -）".into()));
    }
    if crate::spec::MODULES.iter().any(|(m, _)| *m == kind) {
        return Err((StatusCode::BAD_REQUEST, format!("不可覆蓋內建模組：{kind}")));
    }
    let style_raw = req.style.as_deref().unwrap_or(crate::modules::DEFAULT_STYLE);
    let style = {
        let s = sanitize_module_slug(style_raw);
        if s.is_empty() { crate::modules::DEFAULT_STYLE.to_string() } else { s }
    };
    let Some(mods_dir) = writable_modules_dir(flow) else {
        return Err((StatusCode::INTERNAL_SERVER_ERROR, "沒有可寫入的模組目錄".into()));
    };

    let (w, h, objects) = if let Some(objs) = &req.objects {
        if !objs.is_array() {
            return Err((StatusCode::BAD_REQUEST, "objects 必須是陣列".into()));
        }
        // Compute natural size from objects' frames when w/h are not explicitly given
        let mut max_x = 0i64;
        let mut max_y = 0i64;
        if let Some(arr) = objs.as_array() {
            for o in arr {
                if let Some(fr) = o.get("frame") {
                    let x = fr.get("x").and_then(Value::as_i64).unwrap_or(0);
                    let y = fr.get("y").and_then(Value::as_i64).unwrap_or(0);
                    let fw = fr.get("w").and_then(Value::as_i64).unwrap_or(0);
                    let fh = fr.get("h").and_then(Value::as_i64).unwrap_or(0);
                    max_x = max_x.max(x + fw);
                    max_y = max_y.max(y + fh);
                }
            }
        }
        let calc_w = if max_x > 0 { max_x as f64 / crate::modules::EMU_PT } else { 84.0 };
        let calc_h = if max_y > 0 { max_y as f64 / crate::modules::EMU_PT } else { 44.0 };
        (
            req.w.filter(|v| *v > 0.0).unwrap_or(calc_w),
            req.h.filter(|v| *v > 0.0).unwrap_or(calc_h),
            objs.clone(),
        )
    } else {
        build_module_objects(req)
    };

    let template = crate::modules::ModuleTemplate {
        kind: kind.clone(),
        style: style.clone(),
        description: req.description.clone().unwrap_or_default(),
        level: "module".into(),
        tags: req.tags.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect(),
        w,
        h,
        objects,
        ..Default::default()
    };

    // Validate through Library::add before persisting
    let mut check_lib = crate::modules::Library::default();
    check_lib
        .add(template.clone())
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    let folder = mods_dir.join(&kind);
    std::fs::create_dir_all(&folder).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("{}: {e}", folder.display())))?;
    let path = folder.join(format!("{style}.json"));
    let text = serde_json::to_string_pretty(&template).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))? + "\n";
    lore_notation::write_atomic(&path, &text).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("{}: {e}", path.display())))?;

    clear_catalogue_cache(flow);

    Ok(json!({
        "ok": true,
        "kind": kind,
        "style": style,
        "path": path.to_string_lossy(),
    }))
}

fn is_safe_path_segment(s: &str) -> bool {
    !s.is_empty()
        && !s.contains("..")
        && !s.contains('/')
        && !s.contains('\\')
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Delete a custom module template (`DELETE /flow/api/modules/{kind}/{style}`).
pub fn delete_module(flow: &Flow, kind: &str, style: &str) -> Result<Value, (StatusCode, String)> {
    if !is_safe_path_segment(kind) || !is_safe_path_segment(style) {
        return Err((StatusCode::BAD_REQUEST, "無效的模組名稱或樣式".into()));
    }
    if crate::spec::MODULES.iter().any(|(m, _)| *m == kind) {
        return Err((StatusCode::BAD_REQUEST, format!("不可刪除內建模組：{kind}")));
    }
    let Some(mods_dir) = writable_modules_dir(flow) else {
        return Err((StatusCode::INTERNAL_SERVER_ERROR, "沒有可寫入的模組目錄".into()));
    };
    let folder = mods_dir.join(kind);
    let path = folder.join(format!("{style}.json"));
    if !path.is_file() {
        return Err((StatusCode::NOT_FOUND, format!("找不到模組檔案：{kind}/{style}")));
    }
    std::fs::remove_file(&path).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("{}: {e}", path.display())))?;
    let _ = std::fs::remove_dir(&folder); // remove folder only if now empty
    clear_catalogue_cache(flow);
    Ok(json!({ "ok": true }))
}

/// Rich JSON payload for `POST /flow/api/notation` (all entries: symbols, operators, equations, abbrevs, terms, etc.).
pub fn notation_json(flow: &Flow, doc: &str) -> Value {
    let entries: Vec<Value> = flow
        .notation_of(doc)
        .map(|n| {
            n.entries
                .iter()
                .map(|e| {
                    json!({
                        "id": e.id,
                        "kind": e.kind().as_str(),
                        "latex": e.latex,
                        "macro_name": e.macro_name,
                        "meaning": e.meaning.clone().or_else(|| e.meaning_en.clone()).unwrap_or_default(),
                        "meaning_en": e.meaning_en,
                        "label": e.label,
                        "unit": e.unit,
                        "shape": e.shape,
                        "domain": e.domain,
                        "defined_at": e.defined_at,
                        "uses": e.uses,
                        "tags": e.tags,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({ "entries": entries })
}

/// `/flow/` (the editor and its files) and `/flow/api/*`.
pub fn router<S: Clone + Send + Sync + 'static>(flow: Flow) -> axum::Router<S> {
    let f = Arc::new(flow);
    let (f1, f2, f3, f4, f5, f6, f7, f8, f9, f10, f11, f12, f13) = (
        f.clone(), f.clone(), f.clone(), f.clone(), f.clone(),
        f.clone(), f.clone(), f.clone(), f.clone(), f.clone(),
        f.clone(), f.clone(), f.clone(),
    );
    axum::Router::new()
        .route("/flow", get(|| async { axum::response::Redirect::permanent("/flow/") }))
        .route("/flow/", get(|| async { file("index.html") }))
        .route("/flow/{*path}", get(|Path(path): Path<String>| async move { file(&path) }))
        .route("/flow/api/catalogue", get(move || { let f = f1.clone(); async move { Json(catalogue_json(&f)) } }))
        .route(
            "/flow/api/icons",
            get(|Query(q): Query<IconsQuery>| async move {
                Json(icons_json(q.q.as_deref(), q.set.as_deref(), q.look.as_deref(), q.limit))
            }),
        )
        .route(
            "/flow/api/module-preview",
            get(move |Query(q): Query<ModulePreviewQuery>| {
                let f = f11.clone();
                async move {
                    match tokio::task::spawn_blocking(move || {
                        module_preview_svg(&f, &q.kind, q.style.as_deref(), q.theme.as_deref(), q.width)
                    })
                    .await
                    {
                        Ok(Ok(svg)) => (
                            [(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "public, max-age=60")],
                            svg,
                        )
                            .into_response(),
                        Ok(Err((code, msg))) => bad(code, msg),
                        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
                    }
                }
            }),
        )
        .route(
            "/flow/api/modules",
            post(move |Json(req): Json<CreateModuleRequest>| {
                let f = f12.clone();
                async move {
                    match create_module(&f, &req) {
                        Ok(v) => Json(v).into_response(),
                        Err((code, msg)) => bad(code, msg),
                    }
                }
            }),
        )
        .route(
            "/flow/api/modules/{kind}/{style}",
            delete(move |Path((kind, style)): Path<(String, String)>| {
                let f = f13.clone();
                async move {
                    match delete_module(&f, &kind, &style) {
                        Ok(v) => Json(v).into_response(),
                        Err((code, msg)) => bad(code, msg),
                    }
                }
            }),
        )
        .route(
            "/flow/api/notation",
            post(move |Json(b): Json<DocBody>| {
                let f = f2.clone();
                async move { Json(notation_json(&f, &b.doc)) }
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
    fn primary_lane_precedes_a_parallel_auxiliary_chain_only_on_opt_in() {
        let dir = tempfile::tempdir().unwrap();
        let row = |role: &str, label: &str, inputs: &[usize]| json!({
            "panel":"Test", "label":label, "module":"box", "inputs":inputs, "role":role,"compare":[]
        });
        let response = json!({"nodes":[row("input","Source samples",&[]),
            row("input","Auxiliary 1",&[]),row("op","Process 1",&[1]),
            row("op","Stage 1",&[2]),row("merge","Joint analysis",&[3,4]),
            row("output","Result",&[5])]});
        let draft_for = |enabled,setting:&str| {
            std::fs::write(dir.path().join("draft.toml"),format!("indexed = true\nnarrative = true\nlead_input = {enabled}\n{setting}")).unwrap();
            let flow = Flow::bare().with_dir(dir.path().to_owned()).with_llm(ScriptedLlm::new(vec![response.clone()]));
            let req = DraftRequest { description: "Study of a primary sequence with auxiliary branches.".into(),
                page: Some(PageSpec { width_pt:372., ratio:[2,1], arrangement:String::new() }), ..Default::default() };
            rt().block_on(draft(&flow,&req)).unwrap()
        };
        let old = draft_for(false,"");
        let new = draft_for(true,"");
        let clean = draft_for(true,"direction_min_pt = 8");
        assert_eq!(clean["info"]["reading_direction"],true);
        assert_eq!(clean["quality"]["returns"],json!([]));
        assert_eq!(clean["quality"]["crossings"],json!(0));
        let parse = |v:&Value| crate::dsl::parse(v["spec"]["dsl"].as_str().unwrap()).unwrap();
        assert_eq!(parse(&clean).edges,parse(&new).edges);
        let strict = draft_for(true,"direction_min_pt = 20");
        assert_eq!(strict["spec"],new["spec"]);
        let y = |v: &Value, i:usize| v["info"]["geom"]["nodes"][i]["rect"][1].as_f64().unwrap();
        // Putting the source first does not by itself fix a folded join.
        assert_eq!(new["quality"]["returns"],json!(["n5"]));
        assert!(new["quality"]["crossings"].as_u64().unwrap() > 0);
        assert!(y(&old,0) > y(&old,1));
        assert!(y(&new,0) < y(&new,1));
        assert_eq!(new["info"]["lead_input"],true);
        // Peer inputs have no priority until one is designated as auxiliary data.
        assert_eq!(old["info"]["story"]["findings"],json!([]));
        let mut auxiliary: FlowSpec=serde_json::from_value(old["spec"].clone()).unwrap();
        let mut before=parse(&old);
        before.nodes[1].role="data".into();
        auxiliary.dsl=crate::dsl::to_dsl(&before);
        let report=preview(&Flow::bare(),&auxiliary,"",600.);
        assert_eq!(report["story"]["findings"],json!([{"node":"n2","code":"precedence"}]));
        assert_eq!(new["info"]["story"]["findings"],json!([]));
        let mut after = crate::dsl::parse(new["spec"]["dsl"].as_str().unwrap()).unwrap();
        after.nodes[0].params.remove("lead");
        assert_eq!(after,crate::dsl::parse(old["spec"]["dsl"].as_str().unwrap()).unwrap());
    }

    #[test]
    fn grouped_result_draft_keeps_auditable_sources_and_readable_labels() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("draft.toml"), "indexed = true\nnarrative = true\ngroup_results = true").unwrap();
        let row = |role:&str,label:&str,inputs:&[usize]| json!({"panel":"Study","label":label,"module":"box","inputs":inputs,"role":role,"compare":[]});
        let llm = ScriptedLlm::new(vec![json!({"nodes":[row("input","Source",&[]),
            row("model","Left",&[1]),row("model","Right",&[1]),
            row("output","Score",&[2,3]),row("output","Time",&[2,3])]})]);
        let flow=Flow::bare().with_dir(dir.path().to_owned()).with_llm(llm);
        let req=DraftRequest{description:"Evaluate two arms".into(),..Default::default()};
        let value=rt().block_on(draft(&flow,&req)).unwrap();
        assert_eq!(value["info"]["story"]["starts"],json!(["n1"]));
        assert_eq!(value["info"]["nodes"][0]["role"],"input");
        let g=crate::dsl::parse(value["spec"]["dsl"].as_str().unwrap()).unwrap();
        let before=crate::dsl::parse(value["info"]["grouped_results"]["original"].as_str().unwrap()).unwrap();
        assert_eq!(before.nodes.len(),5);
        assert_eq!(g.nodes.len(),4);
        assert_eq!(g.nodes[3].label,"Score\\\\Time");
        assert_eq!(g.edges.len(),4);
    }

    #[test]
    fn indexed_model_without_a_source_is_returned_to_the_author_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("draft.toml"), "indexed = true\nnarrative = true").unwrap();
        let row = |role, label, inputs: &[usize]| json!({
            "role":role,"module":"box","panel":"Pipeline","label":label,
            "inputs":inputs,"compare":[]
        });
        let rows = |xs:&[usize]|json!({"nodes":[
            row("input","Source",&[]),row("model","Transform",xs),row("output","Score",&[1,2])
        ]});
        for good in [false,true] {
            let llm = ScriptedLlm::new(vec![rows(&[]),rows(if good {&[1]}else{&[]})]);
            let flow = Flow::bare().with_dir(dir.path().to_owned()).with_llm(llm);
            let req = DraftRequest {description:"Apply transform and score the output".into(), ..Default::default()};
            let result = rt().block_on(draft(&flow,&req));
            if good {
                let value = result.unwrap();
                assert_eq!(value["info"]["retried"],true);
                let g = crate::dsl::parse(value["spec"]["dsl"].as_str().unwrap()).unwrap();
                assert!(g.edges.iter().any(|e|e.from=="n1" && e.to=="n2"));
            } else {
                assert!(result.unwrap_err().1.contains("n2"));
            }
        }
    }

    #[test]
    fn indexed_draft_retries_invalid_parent_and_preserves_branch_edges() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("draft.toml"), "indexed = true").unwrap();
        let input = json!({"panel":"Inputs","label":"Source","module":"box","inputs":[]});
        let left = json!({"panel":"Models","label":"Left","module":"box","inputs":[1]});
        let right = json!({"panel":"Models","label":"Right","module":"box","inputs":[1]});
        let last = json!({"panel":"Models","label":"Compare","module":"box","inputs":[2,3]});
        let llm = ScriptedLlm::new(vec![json!({"nodes":[input,last]}), json!({"nodes":[input,left,right,last]})]);
        let flow = Flow::bare().with_dir(dir.path().to_owned()).with_llm(llm);
        let req = DraftRequest { description: "Compare two branches".into(), ..Default::default() };
        let value = rt().block_on(draft(&flow, &req)).unwrap();
        assert_eq!(value["info"]["indexed"], true);
        assert_eq!(value["info"]["retried"], true);
        let g = crate::dsl::parse(value["spec"]["dsl"].as_str().unwrap()).unwrap();
        assert_eq!(g.nodes.len(), 4);
        assert_eq!(g.edges.len(), 4);
        assert_eq!(g.edges.iter().filter(|e| e.to == "n4").count(), 2);
    }

    #[test]
    fn methods_draft_retains_the_evaluation_without_publishing_sparse_bars() {
        let dsl = "fig measure\nx: box \"Study\"\ny: chart \"Sensitivity\" chart=bars values=[2,3]\nx -> y";
        let run = |old: &str| {
            let reply = json!({"dsl":dsl, "vars_new":[]});
            let flow = Flow::bare().with_llm(ScriptedLlm::new(vec![reply]));
            let req = DraftRequest {
                description:"Show the evaluation step for measurements 2 and 3".into(),
                page: Some(crate::figure::PageSpec{width_pt:380.,ratio:[2,1],arrangement:String::new()}),
                max_height_pt:Some(540.),
                previous_dsl:old.into(),
                ..Default::default()
            };
            rt().block_on(draft(&flow,&req)).unwrap()
        };
        let new = run("");
        let current = new["spec"]["dsl"].as_str().unwrap();
        assert_eq!(new["info"]["evaluation_steps"],json!(["y"]));
        assert!(current.contains("Sensitivity") && !current.contains("chart=bars"));
        let old = run(dsl);
        assert!(old["info"]["evaluation_steps"].is_null());
        assert!(old["spec"]["dsl"].as_str().unwrap().contains("chart"));
    }

    #[test]
    fn models_split_by_a_panel_boundary_keep_their_directed_path() {
        let dsl = "fig pipeline\npanel a \"First\"\nx: image \"Input\"\ne: encoder \"Encode\"\nx -> e\nend\npanel b \"Second\"\nd: decoder \"Decode\"\ny: image \"Output\"\nd -> y\nend\ne -> d : cross \"Signal\"";
        let flow = Flow::bare().with_llm(ScriptedLlm::new(vec![json!({"dsl":dsl,"vars_new":[]})]));
        let req = DraftRequest {description:"An encoder connected to a decoder across two stages".into(), ..Default::default()};
        let r = rt().block_on(draft(&flow,&req)).unwrap();
        assert_eq!(r["info"]["recomposed"],json!(true));
        assert_eq!(r["info"]["contracts"]["issues"],json!([]));
        assert!(r["spec"]["dsl"].as_str().unwrap().contains("Signal"));
    }

    #[test]
    fn fresh_draft_can_inherit_a_measured_comparison_without_inheriting_content() {
        let dir = tempfile::tempdir().unwrap();
        let src = crate::dsl::parse("fig private\npanel first\nsource: box \"Old label\"\noutput: box \"Old result\"\nsource -> output\nend").unwrap();
        let mut sample = FlowSpec::default();
        sample.other.insert("composition_v1".into(), json!({
            "panels":{"first":[0,0,400,120]},
            "slots":{"source":[0.2,0.4],"output":[0.7,0.4]}
        }));
        let mut book = crate::grammar::Grammar::default();
        book.learn_figure(&src, &sample);
        std::fs::write(dir.path().join("layout-patterns.json"),serde_json::to_vec(&book).unwrap()).unwrap();
        let reply = json!({"dsl":"fig example\npanel pipeline\na: box \"Read\"\nb: box \"Write\"\na -> b\nend", "vars_new":[]});
        let llm = ScriptedLlm::new(vec![reply]);
        let flow = Flow::bare().with_dir(dir.path().to_owned()).with_llm(llm);
        let req = DraftRequest { description:"Read then write".into(), ..Default::default() };
        let v = rt().block_on(draft(&flow,&req)).unwrap();
        let s = &v["spec"];
        assert_eq!(s["composition_v1"]["slots"]["a"],json!([0.2,0.4]));
        assert!(!s.to_string().contains("Old label"));
        let spec = FlowSpec::from_value(s.clone()).unwrap();
        let (f, _) = render(&spec,&flow.catalogue_arc(),None,&NoMath,spec.frame_rect(),2).unwrap();
        let p = f.layout.panels[0].rect;
        assert!(((f.layout.nodes[0].art.cx()-p.x)/p.w-0.2).abs() < 1e-6);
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
                    { "id": "u", "module": "unet", "label": "U-Net", "panel": "a" },
                    { "id": "y", "module": "image", "label": "Mask", "panel": "a" }
                ],
                "edges": [{ "from": "x", "to": "u", "kind": "data" },{ "from": "u", "to": "y", "kind": "data" }],
                "vars_new": []
            }),
            json!({
                "dsl": "fig seg\npanel a \"a. Seg\"\n  x: image \"$x$\" col=0 lane=0\n  u: unet \"U-Net\" col=1 lane=0\n  y: image \"Mask\" col=2 lane=0\n  x -> u -> y\nend\n",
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

    #[test]
    fn preview_geometry_exposes_node_params_and_edge_curve_metadata() {
        let flow = Flow::bare();
        let dsl = "fig geom_meta\npanel p \"Results\"\n  a: box \"Model\" col=0 lane=0\n  b: box \"Eval\" col=1 lane=0\n  c: chart \"Metrics\" chart=bars values=[0.7,0.9,0.8] labels=[A,B,C] colors=each axes=true fill=true col=2 lane=0\n  a -> b : data \"feat\"\n  b -> c\n  a -> c : skip \"residual\" curve from=top to=top\nend\n";
        let spec = FlowSpec { lore_flow: 1, dsl: dsl.into(), ..Default::default() };
        let v = preview(&flow, &spec, "", 800.0);

        // Node params present on both preview.nodes and preview.geom.nodes
        let chart_node = v["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "c").unwrap();
        assert_eq!(chart_node["params"]["chart"], "bars");
        assert_eq!(chart_node["params"]["colors"], "each");
        assert_eq!(chart_node["params"]["axes"], true);
        assert_eq!(chart_node["params"]["fill"], true);
        let geom_chart = v["geom"]["nodes"].as_array().unwrap().iter().find(|n| n["id"] == "c").unwrap();
        assert_eq!(geom_chart["params"]["chart"], "bars");
        assert_eq!(geom_chart["params"]["labels"], json!(["A", "B", "C"]));

        // Edges expose kind, label, curved, and 4-point shifted curve when active
        let edges = v["geom"]["edges"].as_array().unwrap();
        let e_ab = edges.iter().find(|e| e["from"] == "a" && e["to"] == "b").unwrap();
        assert_eq!(e_ab["kind"], "data");
        assert_eq!(e_ab["label"], "feat");
        assert_eq!(e_ab["curved"], false);
        assert!(e_ab["curve"].is_null());

        let e_ac = edges.iter().find(|e| e["from"] == "a" && e["to"] == "c").unwrap();
        assert_eq!(e_ac["kind"], "skip");
        assert_eq!(e_ac["label"], "residual");
        assert_eq!(e_ac["curved"], true);
        let curve = e_ac["curve"].as_array().expect("4 Bézier control points");
        assert_eq!(curve.len(), 4);
        assert_eq!(curve[0].as_array().unwrap().len(), 2);
    }

    #[test]
    fn command_endpoint_supports_line_curve_and_delete_edge_clearing_ends() {
        let dsl = "fig cmd_edge\npanel a \"Flow\"\n  x: box \"A\" col=0 lane=0\n  y: box \"B\" col=1 lane=0\n  z: box \"C\" col=2 lane=0\n  x -> y -> z\n  x -> z : skip\nend\n";
        let mut spec = FlowSpec { lore_flow: 1, dsl: dsl.into(), ..Default::default() };
        spec.ends.insert("x>z".into(), crate::figure::EdgeEnds { from: Some(0), to: Some(0), turns: vec![], label_offset: None });
        spec.ends.insert("x>y".into(), crate::figure::EdgeEnds { from: Some(3), to: Some(1), turns: vec![], label_offset: None });

        // 1. Toggle curve on x -> z
        let llm_curve = ScriptedLlm::new(vec![json!({
            "commands": [{ "do": "line-curve", "from": "x", "to": "z", "curve": true }],
            "unclear": ""
        })]);
        let flow = Flow::bare().with_llm(llm_curve);
        let res = rt()
            .block_on(apply_command(
                &flow,
                &CommandRequest {
                    spec: spec.to_value(),
                    instruction: "把 x 到 z 的線改成曲線".into(),
                    doc: String::new(),
                    width: Some(600.0),
                },
            ))
            .unwrap();
        assert_eq!(res["applied"].as_array().unwrap().len(), 1);
        assert!(res["spec"]["dsl"].as_str().unwrap().contains("curve"));

        // 2. Delete x -> z and verify spec.ends["x>z"] is cleared while "x>y" remains
        let llm_del = ScriptedLlm::new(vec![json!({
            "commands": [{ "do": "delete-edge", "from": "x", "to": "z" }],
            "unclear": ""
        })]);
        let flow2 = Flow::bare().with_llm(llm_del);
        let res2 = rt()
            .block_on(apply_command(
                &flow2,
                &CommandRequest {
                    spec: res["spec"].clone(),
                    instruction: "刪掉 x 到 z 的箭頭".into(),
                    doc: String::new(),
                    width: Some(600.0),
                },
            ))
            .unwrap();
        assert_eq!(res2["applied"].as_array().unwrap().len(), 1);
        let ends = res2["spec"]["ends"].as_object().unwrap();
        assert!(!ends.contains_key("x>z"));
        assert!(ends.contains_key("x>y"));
    }

    #[test]
    fn edge_shade_dash_and_movable_label_offset_work_end_to_end() {
        let dsl = "fig styled\n\
            panel p \"Stage 1\" tint=blue dashed\n\
              a: box \"A\" dash=dashed alpha=0.6 col=0 lane=0\n\
              b: box \"B\" dash=none col=1 lane=0\n\
              a -> b \"flow\" color=2F6DB0 shade=light dash=sysDot width=2\n\
            end\n\
            region r \"Core\" tint=green dotted\n\
              a b\n\
            end\n";
        let g = crate::dsl::parse(dsl).unwrap();
        assert_eq!(g.edges[0].shade.as_deref(), Some("light"));
        assert_eq!(g.edges[0].dash.as_deref(), Some("sysDot"));
        let round = crate::dsl::to_dsl(&g);
        assert!(round.contains("shade=light"));
        assert!(round.contains("dash=sysDot"));
        assert_eq!(crate::dsl::parse(&round).unwrap(), g);

        // Render with light, medium, dark shades and verify blended colors differ properly
        let render_edge_color_and_dash = |shade: &str, dash: &str| {
            let s = format!("fig c\na: box \"A\"\nb: box \"B\"\na -> b color=2F6DB0 shade={shade} dash={dash}\n");
            let gr = crate::dsl::parse(&s).unwrap();
            let fig = crate::draw(&gr, &crate::Drawing::default()).unwrap();
            let edge_obj = fig.objects().iter().find(|o| o.name.contains("edge:a-b")).unwrap();
            match &edge_obj.kind {
                lore_canvas::Kind::Connector(c) => {
                    let l = c.line.as_ref().unwrap();
                    (l.color.clone(), l.dash.clone())
                }
                lore_canvas::Kind::Shape(sp) => {
                    let l = sp.line.as_ref().unwrap();
                    (l.color.clone(), l.dash.clone())
                }
                _ => panic!("expected connector/shape"),
            }
        };
        let (col_med, dash_dashed) = render_edge_color_and_dash("medium", "dashed");
        let (col_light, dash_dotted) = render_edge_color_and_dash("light", "dotted");
        let (col_dark, _) = render_edge_color_and_dash("dark", "lgDash");
        assert_eq!(col_med, "2F6DB0");
        assert_eq!(dash_dashed, "dash");
        assert_eq!(dash_dotted, "sysDot");
        assert_ne!(col_light, col_med);
        assert_ne!(col_dark, col_med);
        // Light shade is brighter than medium, dark shade is darker than medium
        let lum = |h: &str| (0..3).map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap() as u32).sum::<u32>();
        assert!(lum(&col_light) > lum(&col_med), "light={col_light} med={col_med}");
        assert!(lum(&col_dark) < lum(&col_med), "dark={col_dark} med={col_med}");

        // Preview geometry exposes edge color/shade/dash/width, label_rect, and group tint/line
        let flow = Flow::bare();
        let spec_base = FlowSpec { lore_flow: 1, dsl: dsl.into(), ..Default::default() };
        let v1 = preview(&flow, &spec_base, "", 600.0);
        let svg1 = v1["svg"].as_str().unwrap();
        assert!(svg1.contains("fill-opacity=\"0.6\""), "node alpha=0.6 should render in SVG");
        assert!(svg1.contains("stroke-dasharray"), "dash should render in SVG");
        let e1 = &v1["geom"]["edges"][0];
        assert_eq!(e1["color"], "2F6DB0");
        assert_eq!(e1["shade"], "light");
        assert_eq!(e1["dash"], "sysDot");
        assert_eq!(e1["width"], 2.0);
        let lr1 = e1["label_rect"].as_array().expect("label_rect emitted for labeled edge");
        assert_eq!(lr1.len(), 4);

        let groups = v1["geom"]["groups"].as_array().unwrap();
        let panel_g = groups.iter().find(|g| g["kind"] == "panel" && g["id"] == "p").unwrap();
        assert_eq!(panel_g["tint"], "blue");
        assert_eq!(panel_g["line"], "dashed");
        let region_g = groups.iter().find(|g| g["kind"] == "region" && g["id"] == "r").unwrap();
        assert_eq!(region_g["tint"], "green");
        assert_eq!(region_g["line"], "dotted");

        // Moving label via ends["a>b"].label_offset shifts label_rect by (dx * scale, dy * scale)
        let mut spec_moved = spec_base.clone();
        spec_moved.ends.insert(
            "a>b".into(),
            crate::figure::EdgeEnds {
                from: None,
                to: None,
                turns: vec![],
                label_offset: Some([18.0, -12.0]),
            },
        );
        let (fig_base, _) = render(&spec_base, &flow.catalogue_arc(), None, &NoMath, spec_base.frame_rect(), 2).unwrap();
        let (fig_moved, _) = render(&spec_moved, &flow.catalogue_arc(), None, &NoMath, spec_moved.frame_rect(), 2).unwrap();
        let b_rect = fig_base.layout.edge_labels.get("a>b").unwrap();
        let m_rect = fig_moved.layout.edge_labels.get("a>b").unwrap();
        let k = fig_base.layout.scale;
        assert!(((m_rect[0] - b_rect[0]) - 18.0 * k).abs() < 1e-4, "dx mismatch: {b_rect:?} vs {m_rect:?}");
        assert!(((m_rect[1] - b_rect[1]) - (-12.0 * k)).abs() < 1e-4, "dy mismatch: {b_rect:?} vs {m_rect:?}");
    }

    #[test]
    fn icons_endpoint_returns_curated_filtered_and_cjk_search_results() {
        let curated = icons_json(None, None, None, None);
        let list = curated["icons"].as_array().unwrap();
        assert!(list.len() >= 40, "expected >= 40 curated icons, got {}", list.len());
        assert_eq!(curated["total"].as_u64().unwrap() as usize, list.len());
        for item in list {
            let id = item["id"].as_str().unwrap();
            assert!(lore_icons::exists(id), "curated icon must exist: {id}");
            assert!(item["svg"].as_str().unwrap().contains("<svg"));
        }

        // Filter by set=healthicons
        let hi = icons_json(None, Some("healthicons"), Some("line"), Some(20));
        let hi_list = hi["icons"].as_array().unwrap();
        assert!(!hi_list.is_empty());
        assert!(hi_list.iter().all(|x| x["set"] == "healthicons" && x["look"] == "line"));

        // CJK search ("醫師" -> doctor, "資料庫" -> database)
        let zh_doc = icons_json(Some("醫師"), None, Some("line"), Some(10));
        let zh_list = zh_doc["icons"].as_array().unwrap();
        assert!(!zh_list.is_empty(), "CJK '醫師' should match doctor icons");
        assert!(zh_list.iter().any(|x| x["title"].as_str().unwrap().contains("doctor")));

        let zh_db = icons_json(Some("資料庫"), Some("tabler"), None, Some(10));
        assert!(zh_db["icons"].as_array().unwrap().iter().any(|x| x["id"] == "tabler:database"));
    }

    #[test]
    fn custom_module_create_preview_catalogue_styles_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let flow = Flow::bare().with_dir(dir.path().to_path_buf());

        // Builtins include styles in catalogue
        let cat0 = catalogue_json(&flow);
        let mods0 = cat0["modules"].as_array().unwrap();
        let enc = mods0.iter().find(|m| m["kind"] == "encoder").unwrap();
        let enc_styles = enc["styles"].as_array().unwrap();
        assert!(enc_styles.iter().any(|s| s == "trapezoid") && enc_styles.iter().any(|s| s == "cubes"));
        let ch = mods0.iter().find(|m| m["kind"] == "chart").unwrap();
        assert!(ch["styles"].as_array().unwrap().iter().any(|s| s == "bell"));

        // Module preview renders SVG for builtin + style
        let enc_svg = module_preview_svg(&flow, "encoder", Some("cubes"), None, Some(160.0)).unwrap();
        assert!(enc_svg.contains("<svg"));
        let chart_svg = module_preview_svg(&flow, "chart", Some("bell"), None, Some(160.0)).unwrap();
        assert!(chart_svg.contains("<svg"));

        // Create rejects builtin collision
        let bad_builtin = create_module(
            &flow,
            &CreateModuleRequest {
                kind: "box".into(),
                ..Default::default()
            },
        );
        assert!(bad_builtin.is_err());

        // Create custom module with icon + badge + layers
        let created = create_module(
            &flow,
            &CreateModuleRequest {
                kind: "My Custom Block".into(),
                style: Some("Frozen".into()),
                description: Some("A custom frozen block".into()),
                tags: vec!["custom".into(), "ml".into()],
                shape: Some("roundRect".into()),
                fill: Some("#D6E6F7".into()),
                line: Some("#2F6DB0".into()),
                icon: Some("tabler:brain".into()),
                badge: Some("frozen".into()),
                label: Some("{{label}}".into()),
                layers: vec!["Conv".into(), "BN".into(), "ReLU".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(created["ok"], true);
        assert_eq!(created["kind"], "my-custom-block");
        assert_eq!(created["style"], "frozen");
        assert!(std::path::Path::new(created["path"].as_str().unwrap()).is_file());

        // Cache was cleared, so catalogue & preview see it immediately
        let cat1 = catalogue_json(&flow);
        let custom = cat1["modules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["kind"] == "my-custom-block")
            .expect("custom module appears in catalogue");
        assert_eq!(custom["styles"], json!(["frozen"]));
        assert_eq!(custom["builtin"], false);

        let custom_svg = module_preview_svg(&flow, "my-custom-block", Some("frozen"), None, Some(160.0)).unwrap();
        assert!(custom_svg.contains("<svg"));

        // Delete refuses path traversal and builtins
        assert!(delete_module(&flow, "../evil", "default").is_err());
        assert!(delete_module(&flow, "box", "default").is_err());

        // Delete removes custom module and clears cache
        let del = delete_module(&flow, "my-custom-block", "frozen").unwrap();
        assert_eq!(del["ok"], true);
        let cat2 = catalogue_json(&flow);
        assert!(cat2["modules"].as_array().unwrap().iter().all(|m| m["kind"] != "my-custom-block"));
    }

    #[test]
    fn rich_notation_endpoint_and_preview_notation_findings() {
        let mut reg = Notation::default();
        let mut sym = lore_notation::Entry::new("img", lore_notation::Kind::Symbol);
        sym.latex = Some("\\boldsymbol{x}".into());
        sym.macro_name = Some("imgx".into());
        sym.meaning = Some("輸入影像".into());
        sym.meaning_en = Some("input image".into());
        sym.shape = Some("H \\times W".into());
        sym.domain = Some("\\mathbb{R}".into());
        sym.unit = Some("HU".into());
        sym.defined_at = Some("sec:method".into());
        sym.tags = vec!["input".into()];
        reg.upsert(sym);

        let mut abbr = lore_notation::Entry::new("cxr", lore_notation::Kind::Abbrev);
        abbr.meaning = Some("胸部 X 光".into());
        abbr.short = Some("CXR".into());
        abbr.long = Some("chest radiograph".into());
        reg.upsert(abbr);

        let reg_clone = reg.clone();
        let flow = Flow::bare().with_notation(Arc::new(move |_| Some(reg_clone.clone())));

        let nj = notation_json(&flow, "paper1");
        let entries = nj["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2, "must include non-latex entries like abbrev too");
        let e_sym = entries.iter().find(|e| e["id"] == "img").unwrap();
        assert_eq!(e_sym["kind"], "symbol");
        assert_eq!(e_sym["latex"], "\\boldsymbol{x}");
        assert_eq!(e_sym["macro_name"], "imgx");
        assert_eq!(e_sym["meaning"], "輸入影像");
        assert_eq!(e_sym["meaning_en"], "input image");
        assert_eq!(e_sym["shape"], "H \\times W");
        assert_eq!(e_sym["domain"], "\\mathbb{R}");
        assert_eq!(e_sym["unit"], "HU");
        assert_eq!(e_sym["defined_at"], "sec:method");
        assert_eq!(e_sym["tags"], json!(["input"]));

        let e_abbr = entries.iter().find(|e| e["id"] == "cxr").unwrap();
        assert_eq!(e_abbr["kind"], "abbrev");
        assert!(e_abbr["latex"].is_null());

        // Preview includes live notation_findings
        let spec = FlowSpec {
            lore_flow: 1,
            dsl: "fig n\na: box \"Input $\\boldsymbol{x}$\"\nb: box \"Net $\\theta_{enc}$ ($n = 3,423$)\"\na -> b\n".into(),
            ..Default::default()
        };
        let pv = preview(&flow, &spec, "paper1", 600.0);
        let findings = pv["notation_findings"].as_array().unwrap();
        assert!(findings.iter().any(|f| f["code"] == "use_registered" && f["node"] == "a"));
        assert!(findings.iter().any(|f| f["code"] == "unregistered_symbol" && f["node"] == "b" && f["severity"] == "info" && f["suggestion"] == "\\theta_{enc}"));
        assert!(!findings.iter().any(|f| f["suggestion"] == "n = 3,423"));
    }

    #[test]
    fn contract_violations_guide_indexed_revision_instead_of_immediate_rejection() {
        let dir = std::env::temp_dir().join(format!("lore-flow-contract-repair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let priv_flow = dir.join("private").join("shared").join("flow");
        std::fs::create_dir_all(&priv_flow).unwrap();
        std::fs::write(priv_flow.join("draft.toml"), "indexed = true\nnarrative = true\n").unwrap();
        std::fs::write(priv_flow.join("object-types.toml"), "gap = 1.0\ninset = 0.0\nmin_text_pt = 7.0\n").unwrap();

        let crowded = json!({
            "nodes": [
                {"role":"input","panel":"Stage One","label":"Very Long Public Medical Chest Radiographs Dataset Cohort One (n=500,000)","module":"image-stack","inputs":[],"compare":[]},
                {"role":"op","panel":"Stage One","label":"Very Long Stage A Proxy Pretrained Backbone Model Architecture Step","module":"box","inputs":[1],"compare":[]},
                {"role":"op","panel":"Stage One","label":"Very Long Intermediate Representation Extraction And Normalization Step","module":"box","inputs":[2],"compare":[]},
                {"role":"data","panel":"Stage Two","label":"Very Long Target Domain Fine-Tuning Cohort Two (n=50,000)","module":"image-stack","inputs":[],"compare":[]},
                {"role":"op","panel":"Stage Two","label":"Very Long Method One Proxy Pretrained Plus Domain Fine-Tuning Backbone","module":"box","inputs":[3,4],"compare":[]},
                {"role":"op","panel":"Stage Two","label":"Very Long Method Two ImageNet Initialized Plus Domain Fine-Tuning Backbone","module":"box","inputs":[4],"compare":[]},
                {"role":"op","panel":"Stage Two","label":"Very Long Stage C Platt Calibration And Operating Point Freezing Step","module":"box","inputs":[5,6],"compare":[]},
                {"role":"data","panel":"Stage Three","label":"Very Long Development Validation And External Benchmark Cohorts","module":"image-stack","inputs":[],"compare":[]},
                {"role":"output","panel":"Stage Three","label":"Very Long Development Validation And External AUROC Evaluation Metrics","module":"box","inputs":[7,8],"compare":[]},
                {"role":"output","panel":"Stage Three","label":"Very Long Locked Formal Held-Out Test Evaluation Comparison Metrics","module":"box","inputs":[7,8],"compare":[]}
            ]
        });
        let clean = json!({
            "nodes": [
                {"role":"input","panel":"Training","label":"Public CXRs","module":"image-stack","inputs":[],"compare":[]},
                {"role":"data","panel":"Training","label":"Target CXRs","module":"image-stack","inputs":[],"compare":[]},
                {"role":"op","panel":"Training","label":"Proxy vs ImageNet","module":"box","inputs":[1,2],"compare":[]},
                {"role":"op","panel":"Training","label":"Calibration","module":"box","inputs":[3],"compare":[]},
                {"role":"data","panel":"Evaluation","label":"Eval Cohorts","module":"image-stack","inputs":[],"compare":[]},
                {"role":"output","panel":"Evaluation","label":"AUROC Metrics","module":"box","inputs":[4,5],"compare":[]}
            ]
        });

        let llm = ScriptedLlm::new(vec![crowded, clean]);
        let flow = Flow::bare().with_dir(priv_flow).with_llm(llm.clone());
        let req = DraftRequest {
            description: "Proxy pretraining vs ImageNet initialization on radiographs.".into(),
            doc: "paper".into(),
            page: Some(crate::figure::PageSpec { width_pt: 372.0, ratio: [2, 1], arrangement: String::new() }),
            max_height_pt: Some(400.0),
            ..Default::default()
        };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let out = rt.block_on(draft(&flow, &req)).expect("contract-guided revision should succeed");
        assert!(out["spec"]["dsl"].as_str().unwrap().contains("Proxy vs ImageNet"));
        let seen = llm.seen.lock().unwrap();
        assert_eq!(seen.len(), 2, "initial draft + 1 contract-guided revision");
        assert!(seen[0].1.system.contains("7.0 pt"), "upfront prompt must state min_text_pt contract");
        assert!(
            seen[1].1.messages.iter().any(|m| m.text().contains("Post-layout contract checks failed")),
            "revision prompt must feed back contract violations"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
