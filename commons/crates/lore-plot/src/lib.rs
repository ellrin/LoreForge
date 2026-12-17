//! lore-plot — the shared plotting tool (繪圖, `docs/plot.md`).
//!
//! The figure is a JSON spec ([`Spec`]); `commons/ui/plot/plot.js` draws it as SVG in the
//! browser (the editor, `editor.js`, is the same drawing). This crate keeps the spec model,
//! data import, style presets (public + the author's private ones through lore-home), the
//! export pipeline (headless Chrome → PDF, poppler → SVG/PNG), the `plot-propose` LLM task
//! and the `/plot` routes an app mounts:
//!
//! ```ignore
//! let app = app.merge(lore_plot::router(lore_plot::Plot::new(home).with_llm(Arc::new(my_llm))));
//! ```
//!
//! Equation figures (`kind: "equation"`, [`equation`]): a safe expression language, verified
//! templates, numeric property checks, the `equation-plot` model task and animated GIFs.
//!
//! Documents are the app's business: L-Paper saves `figures/<stem>.pdf` + `.plot.json`
//! with [`figure::save_paper_figure`]; L-Slide stores [`figure::slide_png`] (the spec
//! inside the PNG) as a deck asset.

pub mod assets;
pub mod assist;
pub mod data;
pub mod equation;
pub mod export;
pub mod figure;
pub mod propose;
pub mod publication;
pub mod spec;
pub mod style;

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use serde_json::{Value, json};

pub use export::{Format, Tools};
pub use spec::{Panel, Series, Size, Spec, SpecError, Table};

/// Resolves a document id (`doc`) to a venue constraint string for `plot-assist`.
pub type VenueFn = dyn Fn(&str) -> Option<String> + Send + Sync;

/// What the `/plot` routes need from the app.
#[derive(Clone)]
pub struct Plot {
    pub home: lore_home::Home,
    pub tools: Arc<Tools>,
    pub llm: Option<Arc<dyn propose::Llm>>,
    pub venue_fn: Option<Arc<VenueFn>>,
}

impl Plot {
    pub fn new(home: lore_home::Home) -> Plot {
        Plot { home, tools: Arc::new(Tools::find()), llm: None, venue_fn: None }
    }
    pub fn with_llm(mut self, llm: Arc<dyn propose::Llm>) -> Plot {
        self.llm = Some(llm);
        self
    }
    pub fn with_tools(mut self, tools: Tools) -> Plot {
        self.tools = Arc::new(tools);
        self
    }
    pub fn with_venue(mut self, f: Arc<VenueFn>) -> Self {
        self.venue_fn = Some(f);
        self
    }
}

pub fn bad(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({ "error": msg.into() }))).into_response()
}

fn file(path: &str) -> Response {
    match assets::get(path) {
        Some((mime, body)) => ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-cache")], body).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct NameQ {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct ExportBody {
    svg: String,
    #[serde(default)]
    spec: Option<Value>,
    format: String,
    #[serde(default)]
    dpi: Option<u32>,
}

#[derive(Deserialize)]
struct AssistBody {
    /// "alternatives" | "adjust"
    mode: String,
    #[serde(default)]
    doc: Option<String>,
    #[serde(default)]
    spec: Option<Value>,
    #[serde(default)]
    tables: Option<Value>,
    #[serde(default)]
    request: String,
    #[serde(default)]
    style: Option<String>,
    /// The current rendering (adjust): sent to an engine that sees images when `look` is set.
    #[serde(default)]
    svg: Option<String>,
    #[serde(default)]
    look: bool,
}

/// The venue a style is for (its id when it names one).
fn venue_of(style: &str) -> String {
    let cat: Value = serde_json::from_slice(assets::get("formats.json").map(|f| f.1).unwrap_or(b"{}")).unwrap_or_default();
    match cat["venues"].get(style) {
        Some(v) => format!("{} (single {} mm, double {} mm, text {}–{} pt)", v["label"].as_str().unwrap_or(style), v["single"], v["double"], v["font_min"], v["font_max"]),
        None => "not fixed (use the style's widths)".into(),
    }
}

async fn assist_route(p: Arc<Plot>, b: AssistBody) -> Response {
    let Some(llm) = p.llm.clone() else { return bad(StatusCode::SERVICE_UNAVAILABLE, "這個 app 沒有接模型") };
    let list = style::list(&p.home);
    let styles: Vec<String> = list["styles"].as_array().into_iter().flatten().filter_map(|s| s["id"].as_str().map(str::to_string)).collect();
    let current = b.style.clone().filter(|s| styles.contains(s)).unwrap_or_else(|| list["default"].as_str().unwrap_or("clean").to_string());
    let preset = list["styles"].as_array().into_iter().flatten().find(|s| s["id"] == current.as_str()).cloned().unwrap_or_default();
    let formats_json = assets::get("formats.json").map(|f| String::from_utf8_lossy(f.1).to_string()).unwrap_or_default();
    let codes: Vec<String> = serde_json::from_str::<Value>(&formats_json).ok().and_then(|c| c["formats"].as_array().map(|a| a.iter().filter_map(|f| f["code"].as_str().map(str::to_string)).collect())).unwrap_or_default();
    let venue = b.doc.as_deref().and_then(|d| p.venue_fn.as_ref().and_then(|f| f(d))).unwrap_or_else(|| venue_of(&current));
    let ctx = assist::Context { catalogue: assist::catalogue_text(&formats_json), style_preset: format!("{current}: {preset}"), venue, preferences: assist::preferences(&p.home) };
    let r = if b.mode == "adjust" {
        let Some(spec) = b.spec else { return bad(StatusCode::BAD_REQUEST, "沒有目前的圖") };
        let image = match (b.look, b.svg) {
            (true, Some(svg)) => export_blocking(p.tools.clone(), svg, None, Format::Png, 110).await.ok().map(|png| lore_llm::Image::from_bytes("image/png", &png)),
            _ => None,
        };
        assist::adjust(llm.as_ref(), &ctx, &spec, &b.request, image).await
    } else {
        let tables = b.tables.as_ref().map(tables_of).or_else(|| b.spec.as_ref().map(|s| tables_of(&s["data"]))).unwrap_or_default();
        if tables.is_empty() {
            return bad(StatusCode::BAD_REQUEST, "先放資料");
        }
        assist::alternatives(llm.as_ref(), &ctx, &assist::AlternativesAsk { tables: &tables, sentence: &b.request, styles: &styles, style: &current, formats: &codes }).await
    };
    match r {
        Ok(reply) => Json(reply).into_response(),
        Err(e) => bad(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

#[derive(Deserialize)]
struct ProposeBody {
    /// A list of tables, or the spec's `data` map.
    tables: Value,
    sentence: String,
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    target: Option<String>,
}

/// Tables from a list or an id → table map.
pub fn tables_of(v: &Value) -> BTreeMap<String, Table> {
    match v {
        Value::Array(a) => a.iter().enumerate().filter_map(|(i, t)| Some((format!("t{}", i + 1), serde_json::from_value(t.clone()).ok()?))).collect(),
        Value::Object(o) => o.iter().filter_map(|(k, t)| Some((k.clone(), serde_json::from_value(t.clone()).ok()?))).collect(),
        _ => BTreeMap::new(),
    }
}

/// Run an export off the async threads.
pub async fn export_blocking(tools: Arc<Tools>, svg: String, spec_json: Option<String>, format: Format, dpi: u32) -> Result<Vec<u8>, String> {
    tokio::task::spawn_blocking(move || export::export(&tools, &svg, spec_json.as_deref(), format, dpi).map_err(|e| e.to_string())).await.map_err(|e| e.to_string())?
}

#[derive(Deserialize)]
pub struct GifBody {
    /// One SVG per frame (the editor renders them: `LorePlot.eq.frameSpecs`).
    #[serde(default)]
    pub frames: Vec<String>,
    /// Per-frame delays (ms), e.g. paced by change with a hold at the end.
    #[serde(default)]
    pub delays: Vec<u32>,
    /// Heatmap rectangles `[x, y, w, h]` (fractions) that get a light ordered dither.
    #[serde(default)]
    pub dither: Vec<[f64; 4]>,
    #[serde(default)]
    pub spec: Option<Value>,
    #[serde(default)]
    pub dpi: Option<u32>,
    #[serde(default)]
    pub ms: Option<u32>,
    /// Widest the GIF may be (px).
    #[serde(default)]
    pub max_w: Option<u32>,
}

/// SVG frames → GIF bytes off the async threads, with per-frame delays and dithered heatmaps.
pub async fn gif_from_body(tools: Arc<Tools>, b: GifBody, spec_json: Option<String>) -> Result<Vec<u8>, String> {
    let opts = equation::gif::Opts { delays: b.delays, dither: b.dither };
    let (dpi, ms, max_w) = (b.dpi.unwrap_or(200), b.ms.unwrap_or(80), b.max_w.unwrap_or(equation::raster::MAX_W_PX));
    let frames = b.frames;
    tokio::task::spawn_blocking(move || equation::raster::gif_from_svgs_with(&tools, &frames, dpi, max_w, ms, spec_json.as_deref(), &opts).map_err(|e| e.to_string())).await.map_err(|e| e.to_string())?
}

/// SVG frames → GIF bytes off the async threads (the spec inside).
pub async fn gif_blocking(tools: Arc<Tools>, frames: Vec<String>, spec_json: Option<String>, dpi: u32, ms: u32, max_w: u32) -> Result<Vec<u8>, String> {
    tokio::task::spawn_blocking(move || equation::raster::gif_from_svgs(&tools, &frames, dpi, max_w, ms, spec_json.as_deref()).map_err(|e| e.to_string())).await.map_err(|e| e.to_string())?
}

#[derive(Deserialize)]
struct EqProposeBody {
    latex: String,
    /// Symbol rows (strings) or `{latex, meaning}` objects.
    #[serde(default)]
    symbols: Vec<Value>,
    #[serde(default)]
    context: String,
    #[serde(default)]
    style: Option<String>,
}

fn symbol_row(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => {
            let tex = o.get("latex").and_then(Value::as_str).unwrap_or("");
            let mean = ["meaning", "meaning_en", "description", "name"].iter().find_map(|k| o.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty())).unwrap_or("");
            (!tex.is_empty() || !mean.is_empty()).then(|| format!("${tex}$: {mean}"))
        }
        _ => None,
    }
}

async fn eq_propose_route(p: Arc<Plot>, b: EqProposeBody) -> Response {
    let Some(llm) = p.llm.clone() else { return bad(StatusCode::SERVICE_UNAVAILABLE, "這個 app 沒有接模型") };
    if b.latex.trim().is_empty() {
        return bad(StatusCode::BAD_REQUEST, "沒有算式");
    }
    let list = style::list(&p.home);
    let style = b.style.unwrap_or_else(|| list["default"].as_str().unwrap_or("clean").to_string());
    let ask = equation::propose::Ask { latex: b.latex, symbols: b.symbols.iter().filter_map(symbol_row).collect(), context: b.context };
    match equation::propose::propose(llm.as_ref(), &ask).await {
        Ok(pr) => Json(json!({ "spec": equation::spec_for(&pr.eq, &style), "report": pr.report, "engine": pr.engine, "note": pr.note })).into_response(),
        Err(f) => (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "error": f.reason, "draft": f.draft.map(|eq| equation::spec_for(&eq, &style)) }))).into_response(),
    }
}

/// `/plot/` (the editor page and its files), `/plot/katex/*`, `/plot/api/{styles,import,export,propose,assist,gif}`,
/// `/plot/api/equation/{check,propose,roles,scenes}`.
pub fn router<S: Clone + Send + Sync + 'static>(p: Plot) -> axum::Router<S> {
    let p = Arc::new(p);
    let (ps, pe, pp, pa) = (p.clone(), p.clone(), p.clone(), p.clone());
    let (pg, pq, pr) = (p.clone(), p.clone(), p.clone());
    axum::Router::new()
        .route(
            "/plot/api/equation/check",
            post(|Json(b): Json<Value>| async move {
                let eq = b.get("eq").cloned().unwrap_or(b);
                match serde_json::from_value::<equation::Eq>(eq) {
                    Ok(eq) => match tokio::task::spawn_blocking(move || equation::report(&eq)).await {
                        Ok(r) => Json(r).into_response(),
                        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
                    },
                    Err(e) => bad(StatusCode::BAD_REQUEST, format!("eq 欄位不對：{e}")),
                }
            }),
        )
        .route(
            "/plot/api/equation/scenes",
            // the simulation scenes that fit a paper's equation (no model): ids, best first
            post(|Json(b): Json<Value>| async move { Json(json!({ "scenes": equation::sim::suggest(b["latex"].as_str().unwrap_or("")) })) }),
        )
        .route(
            "/plot/api/equation/roles",
            post(move |Json(b): Json<Value>| {
                let p = pr.clone();
                async move {
                    // the colour role of each symbol: templates < the author's global registry < the document's notation
                    let global = p.home.shared_file("notation.json").and_then(|f| lore_notation::Notation::load(&f).ok());
                    let doc: Option<lore_notation::Notation> = serde_json::from_value(b["notation"].clone()).ok();
                    let layers: Vec<&lore_notation::Notation> = global.iter().chain(doc.iter()).collect();
                    let roles = equation::color_roles(&layers);
                    let out: Vec<Value> = b["symbols"].as_array().into_iter().flatten().map(|t| t.as_str().map(|t| lore_notation::math::canonical(t.trim().trim_matches('$'))).and_then(|k| roles.get(&k).copied()).map_or(Value::Null, Value::from)).collect();
                    Json(json!({ "roles": out })).into_response()
                }
            }),
        )
        .route(
            "/plot/api/equation/propose",
            post(move |Json(b): Json<EqProposeBody>| {
                let p = pq.clone();
                async move { eq_propose_route(p, b).await }
            }),
        )
        .route(
            "/plot/api/gif",
            post(move |Json(b): Json<GifBody>| {
                let p = pg.clone();
                async move {
                    if b.frames.is_empty() || b.frames.len() > 240 {
                        return bad(StatusCode::BAD_REQUEST, "格數要在 1–240");
                    }
                    let spec_json = b.spec.as_ref().map(|s| serde_json::to_string(s).unwrap_or_default());
                    match gif_from_body(p.tools.clone(), b, spec_json).await {
                        Ok(bytes) => ([(header::CONTENT_TYPE, "image/gif")], bytes).into_response(),
                        Err(e) => bad(StatusCode::UNPROCESSABLE_ENTITY, e),
                    }
                }
            })
            .layer(DefaultBodyLimit::max(200 * 1024 * 1024)),
        )
        .route("/plot", get(|| async { axum::response::Redirect::permanent("/plot/") }))
        .route("/plot/", get(|| async { file("index.html") }))
        .route("/plot/{*path}", get(|Path(path): Path<String>| async move { file(&path) }))
        .route(
            "/plot/api/styles",
            get(move || {
                let p = ps.clone();
                async move { Json(style::list(&p.home)) }
            }),
        )
        .route(
            "/plot/api/import",
            post(|Query(q): Query<NameQ>, body: Bytes| async move {
                let name = if q.name.is_empty() { "pasted.txt".to_string() } else { q.name };
                match tokio::task::spawn_blocking(move || data::import(&name, &body)).await {
                    Ok(Ok(tables)) => Json(json!({ "tables": tables })).into_response(),
                    Ok(Err(e)) => bad(StatusCode::BAD_REQUEST, e.to_string()),
                    Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
                }
            })
            .layer(DefaultBodyLimit::max(60 * 1024 * 1024)),
        )
        .route(
            "/plot/api/export",
            post(move |Json(b): Json<ExportBody>| {
                let p = pe.clone();
                async move {
                    let Some(format) = Format::parse(&b.format) else { return bad(StatusCode::BAD_REQUEST, "格式只能是 pdf、svg、png") };
                    let spec_json = b.spec.map(|s| serde_json::to_string_pretty(&s).unwrap_or_default());
                    match export_blocking(p.tools.clone(), b.svg, spec_json, format, b.dpi.unwrap_or(300)).await {
                        Ok(bytes) => ([(header::CONTENT_TYPE, format.mime())], bytes).into_response(),
                        Err(e) => bad(StatusCode::UNPROCESSABLE_ENTITY, e),
                    }
                }
            })
            .layer(DefaultBodyLimit::max(60 * 1024 * 1024)),
        )
        .route(
            "/plot/api/assist",
            post(move |Json(b): Json<AssistBody>| {
                let p = pa.clone();
                async move { assist_route(p, b).await }
            })
            .layer(DefaultBodyLimit::max(60 * 1024 * 1024)),
        )
        .route(
            "/plot/api/propose",
            post(move |Json(b): Json<ProposeBody>| {
                let p = pp.clone();
                async move {
                    let Some(llm) = p.llm.clone() else { return bad(StatusCode::SERVICE_UNAVAILABLE, "這個 app 沒有接模型") };
                    let tables = tables_of(&b.tables);
                    if tables.is_empty() {
                        return bad(StatusCode::BAD_REQUEST, "先放資料");
                    }
                    let list = style::list(&p.home);
                    let styles: Vec<String> = list["styles"].as_array().into_iter().flatten().filter_map(|s| s["id"].as_str().map(str::to_string)).collect();
                    let current = b.style.filter(|s| styles.contains(s)).unwrap_or_else(|| list["default"].as_str().unwrap_or("clean").to_string());
                    let examples = style::private_dir(&p.home).map(|d| propose::examples(&d.join("examples"))).unwrap_or_default();
                    let ask = propose::Ask { tables: &tables, sentence: &b.sentence, styles: &styles, style: &current, target: b.target.as_deref(), examples: &examples };
                    match propose::propose(llm.as_ref(), &ask).await {
                        Ok((spec, engine)) => {
                            if ask.target == Some("paper") && let Err(e) = publication::check(&spec) {
                                return bad(StatusCode::UNPROCESSABLE_ENTITY, e);
                            }
                            Json(json!({ "spec": spec, "engine": engine })).into_response()
                        }
                        Err(e) => bad(StatusCode::UNPROCESSABLE_ENTITY, e),
                    }
                }
            }),
        )
}

#[cfg(test)]
mod tests;
