//! 流程圖 in a paper or a book (lore-flow's shared editor, `docs/flow-figures.md` §6): the same
//! path as 新增圖… and 繪圖….
//!
//! | Method | Path | |
//! |---|---|---|
//! | * | /flow/… | `lore_flow::web::router`: the editor, steps, layouts, previews, 助手 (`doc` = the paper → its notation) |
//! | GET | /api/papers/{name}/flow?file=figures/x.pdf | the spec saved next to that figure (404: not made here) |
//! | GET | /api/papers/{name}/flow/source | `{text}`: the starting material — title, abstract and the method section(s) |
//! | POST | /api/papers/{name}/flow | `{stem, replace, spec, svg}` → `figures/<stem>.pdf` + `<stem>.flow.json` → `{file, stem, registered}` |
//!
//! The SVG comes from the page (`LoreFlow.paperSvg`: the figure at print size with TeX glyphs);
//! the PDF is printed from it like 繪圖's. A PDF in figures/ without a `.flow.json` next to it is the
//! author's own (or 繪圖's) and is never overwritten. New variables of the figure join the paper's
//! own `notation.json` (tag `flow-draft`), never the global registry or `notation.tex`. The LaTeX
//! block is inserted by the page through `figure-block` (floats.rs): label, `\ref`, checks.

use super::*;

use std::sync::RwLock;
use std::time::UNIX_EPOCH;

use lore_flow::figure::FlowSpec;
use lore_know::Sink;

/// The model calls of the discussion and 助手, through this app's routing.
struct FlowLlm(Arc<Llm>);

#[async_trait::async_trait]
impl lore_flow::llm::Llm for FlowLlm {
    async fn complete_json(&self, task: &str, req: lore_llm::LlmRequest) -> Result<(serde_json::Value, String), String> {
        let route = self.0.route(task, None).await?;
        let req = route.apply(req);
        let v = lore_llm::complete_json(route.provider.as_ref(), &req).await.map_err(|e| format!("模型沒有回答：{e}"))?;
        let id = route.provider.id();
        lore_llm::shared::record_used(task, &id);
        Ok((v, id))
    }
}

/// SVG → PDF bytes. Chrome through lore-plot by default; tests put their own in.
pub type PdfMaker = dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync;
static PDF: std::sync::OnceLock<Arc<PdfMaker>> = std::sync::OnceLock::new();

/// Tests: make PDFs without a browser.
pub fn use_pdf_maker(f: Arc<PdfMaker>) {
    let _ = PDF.set(f);
}

// A unit test's stand-in is its own thread's: the other tests of the binary print real PDFs.
#[cfg(test)]
thread_local! {
    static TEST_PDF: std::cell::RefCell<Option<Arc<PdfMaker>>> = const { std::cell::RefCell::new(None) };
}

fn make_pdf(svg: &str) -> Result<Vec<u8>, String> {
    #[cfg(test)]
    if let Some(f) = TEST_PDF.with(|f| f.borrow().clone()) {
        return f(svg);
    }
    match PDF.get() {
        Some(f) => f(svg),
        None => lore_plot::export::export(&lore_plot::Tools::find(), svg, None, lore_plot::Format::Pdf, 0).map_err(|e| e.to_string()),
    }
}

/// The paper folder for a name, without awaiting (the notation provider of `/flow` is sync).
fn paper_dir_now(s: &Shared, name: &str) -> Option<PathBuf> {
    if !paper::safe_name(name) {
        return None;
    }
    let ws = s.loaded.try_read().ok().and_then(|l| l.workspace.clone());
    ws.map(|w| w.join("papers").join(name)).filter(|d| d.is_dir()).or_else(|| opened::external_dir(name).filter(|d| d.is_dir()))
}

fn paper_notation(s: &Shared, name: &str) -> Option<lore_notation::Notation> {
    let dir = paper_dir_now(s, name)?;
    let ws = s.loaded.try_read().ok().and_then(|l| l.workspace.clone())?;
    Some(crate::notation::load(&ws, &dir))
}

fn fnv1a_bytes(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn hash_file_meta(mut h: u64, path: &Path) -> u64 {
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

fn hash_dir_tree(mut h: u64, dir: &Path, depth: usize) -> u64 {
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
        if depth > 0 && p.is_dir() {
            h = hash_dir_tree(h, &p, depth - 1);
        } else {
            h = hash_file_meta(h, &p);
        }
    }
    h
}

fn knowledge_fingerprint(hub_dir: Option<&Path>, flow_dirs: &[PathBuf]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    if let Some(hub) = hub_dir.filter(|d| d.is_dir()) {
        h = fnv1a_bytes(h, b"hub:");
        h = fnv1a_bytes(h, hub.to_string_lossy().as_bytes());
        h = hash_file_meta(h, &hub.join("categories.json"));
        if let Ok(rd) = std::fs::read_dir(hub.join("items")) {
            let mut dirs: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
            dirs.sort();
            for d in dirs {
                if d.file_name().is_some_and(|n| {
                    let s = n.to_string_lossy();
                    s.ends_with(".flowspecs") || s.ends_with(".flowrefs")
                }) {
                    h = fnv1a_bytes(h, d.to_string_lossy().as_bytes());
                    h = hash_dir_tree(h, &d, 0);
                }
            }
        }
        h = hash_dir_tree(h, &hub.join("meta").join("sc.flow"), 0);
        h = hash_dir_tree(h, &hub.join("meta").join("sc.flowspecs"), 0);
        h = hash_dir_tree(h, &hub.join("meta").join("sc.flowrefs"), 0);
    } else {
        h = fnv1a_bytes(h, b"nohub");
    }
    for dir in flow_dirs {
        h = fnv1a_bytes(h, dir.to_string_lossy().as_bytes());
        h = hash_dir_tree(h, &dir.join("modules"), 1);
        h = hash_dir_tree(h, &dir.join("examples"), 1);
    }
    h
}

fn load_knowledge(hub_dir: Option<&Path>, home: &lore_home::Home, flow_dirs: &[PathBuf]) -> lore_flow::knowledge::Knowledge {
    if let Some(hub) = hub_dir.filter(|d| d.is_dir())
        && let Ok(reg) = lore_know::registry::Registry::load(&lore_know::reader::builtin_manifests(), hub)
        && let Ok(mut store) = lore_know::store::Store::open(hub.to_path_buf(), reg)
    {
        let save_dir = flow_dirs.iter().find(|d| d.to_string_lossy().contains("SlideComposer")).or_else(|| flow_dirs.last()).cloned().unwrap_or_else(|| hub.join("flow"));
        let cats: Vec<lore_know::Category> = store.registry().all().to_vec();
        for c in &cats {
            if c.format == lore_know::format::FIGURE && c.native.kind == "flow" {
                store.add_adapter(&c.id, Box::new(lore_know::hub::FlowItems::new(&c.id, lore_know::Source::lore(&c.app), flow_dirs.to_vec(), save_dir.clone())));
            } else if c.format == lore_know::format::FIGURE
                && c.native.kind == "dir"
                && let Some(app_root) = home.app_dir(&c.native.app_dir)
            {
                let place = if c.native.path.is_empty() { app_root } else { app_root.join(&c.native.path) };
                store.add_adapter(&c.id, Box::new(lore_know::formats::figure::ReferenceDirs { dir: place, category: c.id.clone(), source: lore_know::Source::lore(&c.app) }));
            }
        }
        let mut items = Vec::new();
        for c in &cats {
            if c.format == lore_know::format::FIGURE
                && matches!(c.native.kind.as_str(), "" | "flow" | "dir")
                && let Ok(list) = store.list(&c.id)
            {
                items.extend(list);
            }
        }
        return lore_know::flowknow::knowledge(&items);
    }
    let dirs: Vec<&Path> = flow_dirs.iter().map(PathBuf::as_path).collect();
    let cat = lore_flow::figure::Catalogue::load_all(&dirs);
    let items = lore_know::formats::figure::from_catalogue(&cat, "sc.flow", lore_know::Source::lore("sc"));
    lore_know::flowknow::knowledge(&items)
}

fn knowledge_provider(home: lore_home::Home, flow_dirs: Vec<PathBuf>) -> Arc<dyn Fn() -> lore_flow::knowledge::Knowledge + Send + Sync> {
    let hub_dir = lore_know::reader::hub_dir(&home);
    let cache: Arc<RwLock<Option<(u64, lore_flow::knowledge::Knowledge)>>> = Arc::new(RwLock::new(None));
    Arc::new(move || {
        let fp = knowledge_fingerprint(hub_dir.as_deref(), &flow_dirs);
        if let Ok(guard) = cache.read()
            && let Some((cached_fp, k)) = guard.as_ref()
            && *cached_fp == fp
        {
            return k.clone();
        }
        let k = load_knowledge(hub_dir.as_deref(), &home, &flow_dirs);
        if let Ok(mut guard) = cache.write() {
            *guard = Some((fp, k.clone()));
        }
        k
    })
}

/// Build L-Paper's `lore-flow` configuration for a given `home`: shared flow dir, read-only
/// SlideComposer flow fallback (`with_extra_dir`), PaperComposer's own flow dir, and mtime-cached
/// L-Brain `Knowledge`.
pub(crate) fn build_flow(home: lore_home::Home) -> lore_flow::web::Flow {
    let mut flow = lore_flow::web::Flow::new(home.clone());
    if let Some(slide_flow) = home.app_dir("SlideComposer").map(|d| d.join("flow")) {
        flow = flow.with_extra_dir(slide_flow);
    }
    if let Some(d) = home.app_dir("PaperComposer") {
        flow = flow.with_app_dir(d.join("flow"));
    }
    let dirs = flow.flow_dirs();
    flow.with_knowledge(knowledge_provider(home, dirs))
}

pub(crate) fn routes(state: &Shared) -> Router<Shared> {
    let home = loreforge_home();
    let s = state.clone();
    let flow = build_flow(home)
        .with_llm(Arc::new(FlowLlm(state.llm.clone())))
        .with_notation(Arc::new(move |doc: &str| paper_notation(&s, doc)));
    Router::new()
        .route("/api/papers/{name}/flow", get(spec_get).post(save).layer(axum::extract::DefaultBodyLimit::max(60 * 1024 * 1024)))
        .route("/api/papers/{name}/flow/source", get(source))
        .merge(lore_flow::web::router(flow))
}

#[derive(Deserialize)]
struct FileQ {
    file: String,
}

/// `figures/x.pdf` inside the paper folder.
fn figure_path(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel = rel.trim();
    if rel.is_empty() || rel.starts_with('/') || rel.contains("..") || rel.contains('\\') {
        return None;
    }
    let p = dir.join(rel);
    Some(if p.extension().is_none() { p.with_extension("pdf") } else { p })
}

/// `a/x.pdf` → `a/x.flow.json`.
pub fn sidecar(figure: &Path) -> PathBuf {
    let stem = figure.file_stem().and_then(|s| s.to_str()).unwrap_or("figure");
    figure.with_file_name(format!("{stem}.flow.json"))
}

async fn spec_get(State(s): State<Shared>, AxPath(name): AxPath<String>, AxQuery(q): AxQuery<FileQ>) -> axum::response::Response {
    let dir = match paper_dir(&s, &name).await { Ok(d) => d, Err(r) => return r };
    let Some(p) = figure_path(&dir, &q.file) else { return bad("圖檔路徑不對") };
    match std::fs::read_to_string(sidecar(&p)).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
        Some(spec) => Json(serde_json::json!({ "spec": spec, "file": q.file })).into_response(),
        None => (StatusCode::NOT_FOUND, "這張圖不是流程圖工具做的").into_response(),
    }
}

/// Title, abstract and the method section(s) of a paper (or a book's chapters on the method):
/// what the discussion starts from. Bounded; plain text with `$…$` maths.
pub fn starting_material(dir: &Path) -> String {
    // lore-docsrc parses whatever the author wrote: if it fails (or panics), the paper's own fields below
    let from_docsrc = std::panic::catch_unwind(|| docsrc_material(dir)).unwrap_or_default();
    // the paper's own title-block fields: a journal class (sn-jnl's \abstract{…}) that lore-docsrc
    // reads only in part, or not at all
    let main = std::fs::read_to_string(pc_core::open::main_file(dir)).unwrap_or_default();
    let fields = pc_core::front::fields_in(dir, &main);
    let field = |k: &str| fields.iter().find(|f| f.field == k).map(|f| pc_core::text::strip_latex(&f.value).trim().to_string()).unwrap_or_default();
    let mut head = String::new();
    if !from_docsrc.contains("Title: ") && !field("title").is_empty() {
        head += &format!("Title: {}\n\n", field("title"));
    }
    if !from_docsrc.contains("Abstract: ") && !field("abstract").is_empty() {
        head += &format!("Abstract: {}\n\n", field("abstract"));
    }
    let out = if !from_docsrc.trim().is_empty() {
        // the abstract after docsrc's title line
        match from_docsrc.strip_prefix("Title: ").and_then(|r| r.split_once("\n\n")) {
            Some((title, rest)) if !head.contains("Title: ") => format!("Title: {title}\n\n{head}{rest}"),
            _ => format!("{head}{from_docsrc}"),
        }
    } else {
        let mut out = head;
        for sec in pc_core::open::sections(dir).iter().filter(|s| {
            let t = s.title.to_lowercase();
            ["method", "approach", "model", "framework", "pipeline", "materials", "方法"].iter().any(|w| t.contains(w))
        }) {
            out += &format!("{}\n{}\n\n", pc_core::text::strip_latex(&sec.title), sec.paragraphs.join("\n"));
        }
        out
    };
    out.chars().take(20000).collect::<String>().trim().to_string()
}

fn docsrc_material(dir: &Path) -> String {
    let Ok(cat) = lore_docsrc::latex::extract_dir(dir) else { return String::new() };
    let mut out = String::new();
    if !cat.meta.title.trim().is_empty() {
        out += &format!("Title: {}\n\n", cat.meta.title.trim());
    }
    if let Some(a) = cat.meta.abstract_text.as_deref().filter(|a| !a.trim().is_empty()) {
        out += &format!("Abstract: {}\n\n", a.trim());
    }
    let method = |t: &str| {
        let t = t.to_lowercase();
        ["method", "approach", "model", "framework", "pipeline", "architecture", "proposed", "方法"].iter().any(|w| t.contains(w))
    };
    let mut picked: Vec<&lore_docsrc::Section> = cat.sections.iter().filter(|s| s.level == 1 && method(&s.title)).collect();
    if let Some(top) = picked.first().map(|s| s.id.clone()) {
        // the method section's own subsections come with it
        picked.extend(cat.sections.iter().filter(|s| s.level > 1 && s.id.starts_with(&format!("{top}."))));
    }
    for s in picked {
        let body: String = s.paragraphs.join("\n");
        if body.trim().is_empty() {
            continue;
        }
        out += &format!("{}\n{}\n\n", s.title.trim(), body.trim());
        if out.chars().count() > 9000 {
            break;
        }
    }
    if !out.contains('\n') || !picked_any(&out, &cat) {
        // a book: its chapters (lore-docsrc reads sections only)
        out += &chapters_on_method(dir, &method);
    }
    let out: String = out.chars().take(9000).collect();
    out.trim().to_string()
}

fn picked_any(out: &str, cat: &lore_docsrc::AssetCatalog) -> bool {
    cat.sections.iter().any(|s| s.level == 1 && out.contains(&format!("{}\n", s.title.trim())))
}

/// `\chapter{…}` blocks whose title is about the method, as plain text (books).
fn chapters_on_method(dir: &Path, method: &dyn Fn(&str) -> bool) -> String {
    let text: String = pc_core::open::source_files(dir).iter().filter_map(|p| std::fs::read_to_string(p).ok()).collect::<Vec<_>>().join("\n");
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(i) = rest.find("\\chapter") {
        let after = &rest[i..];
        let Some(open) = after.find('{') else { break };
        let Some(close) = after[open..].find('}').map(|c| open + c) else { break };
        let title = after[open + 1..close].to_string();
        let body_start = close + 1;
        let body_end = after[body_start..].find("\\chapter").map(|e| body_start + e).unwrap_or(after.len());
        let body = after[body_start..body_end].replace("\\end{document}", "");
        if method(&title) {
            out += &format!("{}\n{}\n\n", title.trim(), lore_docsrc::latex::plain::tidy(&body).trim());
        }
        rest = &after[body_end..];
        if out.chars().count() > 9000 {
            break;
        }
    }
    out
}

async fn source(State(s): State<Shared>, AxPath(name): AxPath<String>) -> axum::response::Response {
    let dir = match paper_dir(&s, &name).await { Ok(d) => d, Err(r) => return r };
    let text = tokio::task::spawn_blocking(move || starting_material(&dir)).await.unwrap_or_default();
    Json(serde_json::json!({ "text": text })).into_response()
}

/// A free stem in `figs`: not a PDF, `.plot.json` or `.flow.json` there — or `stem` itself when
/// `replace` and the flow editor made it (its `.flow.json` is next to it).
pub fn free_stem(figs: &Path, stem: &str, replace: bool) -> String {
    let stem = lore_plot::figure::stem_of(stem);
    let ours = |s: &str| figs.join(format!("{s}.flow.json")).is_file();
    let taken = |s: &str| ["pdf", "plot.json", "flow.json"].iter().any(|e| figs.join(format!("{s}.{e}")).exists());
    if replace && ours(&stem) || !taken(&stem) {
        return stem;
    }
    (2..).map(|k| format!("{stem}-{k}")).find(|s| !taken(s)).expect("a free name")
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{}.{}.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("f"), std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Templates, themes and drawings: the public ones, `private/shared/flow`, `private/SlideComposer/flow`, `private/PaperComposer/flow`.
fn catalogue() -> lore_flow::figure::Catalogue {
    let home = loreforge_home();
    let dirs: Vec<PathBuf> = [home.shared_dir(), home.app_dir("SlideComposer"), home.app_dir("PaperComposer")]
        .into_iter()
        .flatten()
        .map(|d| d.join("flow"))
        .collect();
    lore_flow::figure::Catalogue::load_all(&dirs.iter().map(|d| d.as_path()).collect::<Vec<_>>())
}

/// The figure's new variables into the paper's own registry (tag `flow-draft`); their ids.
pub fn register_vars(paper: &Path, spec: &FlowSpec) -> Result<Vec<String>, String> {
    let g = spec.graph(&catalogue().library)?;
    if g.vars_new.is_empty() {
        return Ok(vec![]);
    }
    let path = pc_core::paper::app_dir(paper).join("notation.json");
    let mut doc = lore_notation::Notation::load(&path).unwrap_or_default();
    let added = lore_flow::notation::register_new(&mut doc, &g.vars_new);
    if !added.is_empty() {
        doc.save(&path)?;
    }
    Ok(added)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Saved {
    pub file: String,
    pub stem: String,
    pub registered: Vec<String>,
    /// A first caption from the panel titles, for the figure block (the author rewrites it).
    pub caption: String,
    /// Notation consistency findings checked against the paper's notation registry.
    pub notation_findings: Vec<lore_flow::notation::Finding>,
}

/// "(a) Datasets, (b) Label check." from the panels' titles (`a. Datasets`): a first caption the author rewrites.
pub fn draft_caption(g: &lore_flow::spec::Graph) -> String {
    let titles: Vec<(String, String)> = g
        .panels
        .iter()
        .filter(|p| !p.title.trim().is_empty())
        .enumerate()
        .map(|(idx, p)| {
            let t = p.title.trim();
            // "a. Datasets" / "(a) Datasets" → ("a", "Datasets")
            let (k, rest) = match t.split_once(". ").or_else(|| t.strip_prefix('(').and_then(|r| r.split_once(") "))) {
                Some((k, r)) if k.len() <= 2 && k.chars().all(|c| c.is_ascii_alphanumeric()) => (k.to_string(), r.trim().to_string()),
                _ => (((b'a' + (idx as u8).min(25)) as char).to_string(), t.to_string()),
            };
            (k, rest)
        })
        .collect();
    match titles.as_slice() {
        [] => String::new(),
        [(_, one)] => format!("{one}."),
        // periods and commas only (the author's rule: no semicolons in captions either)
        many => format!("{}.", many.iter().map(|(k, t)| format!("({k}) {t}")).collect::<Vec<_>>().join(", ")),
    }
}

/// Write `figures/<stem>.pdf` and `<stem>.flow.json`, register the new variables.
pub fn save_figure(paper: &Path, stem: &str, replace: Option<&str>, spec: &FlowSpec, svg: &str) -> Result<Saved, String> {
    save_figure_with_notation(paper, stem, replace, spec, svg, None)
}

/// Write `figures/<stem>.pdf` and `<stem>.flow.json`, register the new variables, and run
/// notation consistency checks against `notation` when available.
pub fn save_figure_with_notation(
    paper: &Path,
    stem: &str,
    replace: Option<&str>,
    spec: &FlowSpec,
    svg: &str,
    notation: Option<&lore_notation::Notation>,
) -> Result<Saved, String> {
    // Re-evaluate the final spec after column fitting or manual edits.
    // Keep the supplied SVG (it may contain outlined maths), but do not
    // write a PDF, sidecar or notation entries for an incomplete graph.
    let cat = catalogue();
    let mut g = spec.graph(&cat.library)?;
    if spec.timeline.is_none() {
        let dir = loreforge_home().shared_dir().map(|d| d.join("flow"));
        let rules = lore_flow::contracts::Rules::read(dir.as_deref())?;
        let (fig, placed) = lore_flow::figure::render(spec, &cat, notation, &lore_flow::NoMath, spec.frame_rect(), 2)?;
        let mut report = rules.inspect(&placed, &fig, &cat.library, &cat.theme(&spec.theme));
        rules.check_page(&mut report, spec, &fig);
        if !report.issues.is_empty() {
            return Err(report.issues.join("；"));
        }
    }
    let p = spec.problems(&g);
    if !p.is_empty() {
        return Err(p.join("；"));
    }
    let caption = draft_caption(&g);
    let figs = paper.join("figures");
    // re-edit: the same file when it lives in figures/ and this tool made it (else a new one)
    let (want, replace) = match replace.and_then(|r| figure_path(paper, r)) {
        Some(p) if p.parent() == Some(figs.as_path()) => (p.file_stem().and_then(|x| x.to_str()).unwrap_or("figure").to_string(), true),
        _ => (if stem.trim().is_empty() { g.fig.clone() } else { stem.to_string() }, false),
    };
    let stem = free_stem(&figs, &want, replace);
    let pdf = make_pdf(svg)?;
    write_atomic(&figs.join(format!("{stem}.pdf")), &pdf).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&spec.to_value()).map_err(|e| e.to_string())?;
    write_atomic(&figs.join(format!("{stem}.flow.json")), json.as_bytes()).map_err(|e| e.to_string())?;
    let registered = register_vars(paper, spec)?;
    let notation_findings = notation
        .map(|not| lore_flow::notation::check_graph(&mut g, not).findings)
        .unwrap_or_default();
    Ok(Saved { file: format!("figures/{stem}.pdf"), stem, registered, caption, notation_findings })
}

#[derive(Deserialize)]
struct SaveBody {
    #[serde(default)]
    stem: String,
    #[serde(default)]
    replace: Option<String>,
    spec: serde_json::Value,
    svg: String,
}

async fn save(State(s): State<Shared>, AxPath(name): AxPath<String>, Json(b): Json<SaveBody>) -> axum::response::Response {
    let dir = match paper_dir(&s, &name).await { Ok(d) => d, Err(r) => return r };
    let spec = match FlowSpec::from_value(b.spec) {
        Ok(sp) => sp,
        Err(e) => return bad(&e),
    };
    if lore_plot::export::size_mm(&b.svg).is_none() {
        return bad("圖沒有 mm 大小（要用 LoreFlow.paperSvg）");
    }
    let notation = match paper_notation(&s, &name) {
        Some(n) => Some(n),
        None => s.loaded.read().await.workspace.clone().map(|ws| crate::notation::load(&ws, &dir)),
    };
    let res = tokio::task::spawn_blocking(move || save_figure_with_notation(&dir, &b.stem, b.replace.as_deref(), &spec, &b.svg, notation.as_ref())).await;
    match res {
        Ok(Ok(saved)) => Json(saved).into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stems_never_take_the_authors_or_the_plotting_tools_files() {
        let d = std::env::temp_dir().join(format!("pc-flow-stem-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("method.pdf"), b"%PDF mine").unwrap();
        assert_eq!(free_stem(&d, "Method", true), "method-2", "the author's PDF");
        std::fs::write(d.join("bars.pdf"), b"%PDF").unwrap();
        std::fs::write(d.join("bars.plot.json"), b"{}").unwrap();
        assert_eq!(free_stem(&d, "bars", true), "bars-2", "繪圖's figure");
        std::fs::write(d.join("seg.pdf"), b"%PDF").unwrap();
        std::fs::write(d.join("seg.flow.json"), b"{}").unwrap();
        assert_eq!(free_stem(&d, "seg", true), "seg", "ours: replaced in place");
        assert_eq!(free_stem(&d, "seg", false), "seg-2");
        assert_eq!(sidecar(Path::new("/p/figures/seg.pdf")), PathBuf::from("/p/figures/seg.flow.json"));
        // the figure block gets a first caption from the panels, never an empty \caption{}
        let g = lore_flow::dsl::parse("fig t\npanel a \"a. Datasets & labels\"\n  x: box \"X\"\nend\npanel b \"b. Model\"\n  m: box \"M\"\nend\nx -> m\n").unwrap();
        assert_eq!(draft_caption(&g), "(a) Datasets & labels, (b) Model.");
        let g = lore_flow::dsl::parse("fig t\npanel a \"Pipeline\"\n  x: box \"X\"\nend\n").unwrap();
        assert_eq!(draft_caption(&g), "Pipeline.");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_journal_class_paper_with_dashes_still_gives_a_starting_point() {
        // a journal-class (sn-jnl) paper: \abstract{…} in the title block, sections by \input, "0.15–0.2"
        // in the text made lore-docsrc panic and the editor opened empty
        let d = std::env::temp_dir().join(format!("pc-flow-src-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sections")).unwrap();
        std::fs::write(
            d.join("main.tex"),
            "\\documentclass[pdflatex,sn-mathphys-num]{sn-jnl}\n\\begin{document}\n\\title[Article Title]{Label noise drives the shift}\n\\abstract{We test a classifier on a second site – with care.}\n\\maketitle\n\\input{sections/methods}\n\\input{sections/results}\n\\end{document}\n",
        )
        .unwrap();
        std::fs::write(d.join("sections/methods.tex"), "\\section{Materials and Methods}\\label{sec:m}\n\nImages were resized to 64 \\ensuremath{\\times} 64 – the score was 0.15–0.2 lower.\n\nA small encoder was trained on site A.\n").unwrap();
        std::fs::write(d.join("sections/results.tex"), "\\section{Results}\n\nCafé – score 0.81.\n").unwrap();
        let t = starting_material(&d);
        assert!(t.contains("Label noise drives the shift"), "{t}");
        assert!(t.contains("second site"), "abstract: {t}");
        assert!(t.contains("small encoder"), "method section: {t}");
        assert!(!t.contains("Café"), "results are not the method: {t}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn extra_dir_custom_module_renders_and_hub_knowledge_loads() {
        let dir = tempfile::tempdir().unwrap();
        let home = lore_home::Home::at(dir.path());
        // Place a custom module in SlideComposer's flow/ folder (secondary extra_dir for L-Paper)
        let mod_dir = home.app_dir("SlideComposer").unwrap().join("flow/modules/custom-chip");
        std::fs::create_dir_all(&mod_dir).unwrap();
        std::fs::write(
            mod_dir.join("default.json"),
            r#"{
              "kind": "custom-chip",
              "style": "default",
              "level": "module",
              "description": "Custom shared sensor chip",
              "tags": ["sensor", "感測"],
              "w": 60,
              "h": 30,
              "objects": [
                {
                  "id": 0, "name": "body", "type": "shape",
                  "frame": { "x": 0, "y": 0, "w": 762000, "h": 381000 },
                  "geom": { "prst": "roundRect" },
                  "fill": { "kind": "solid", "color": "E3F2FD" },
                  "line": { "color": "1565C0", "width_pt": 1.0 },
                  "text": { "insets": [0,0,0,0], "anchor": "ctr", "wrap": true, "paras": [
                    { "align": "ctr", "runs": [{ "kind": "text", "text": "{{label}}", "look": { "font": "Arial", "size": 10, "color": "role:text" } }] }
                  ] }
                }
              ]
            }"#,
        )
        .unwrap();

        // Also seed a synthetic L-Brain hub flowspec so Knowledge loads both modules & examples
        let hub_specs = home.app_dir("KnowledgeBase").unwrap().join("hub/items/sc.flowspecs");
        std::fs::create_dir_all(&hub_specs).unwrap();
        let mut ex_item = lore_know::Item::new("sc.flowspecs", lore_know::format::FIGURE, "Sensor pipeline", lore_know::Source::author());
        ex_item.entity = true;
        ex_item.level = lore_know::level::FIGURE.into();
        ex_item.set("what", "spec").set("description", "Sensor chip to classifier").set(
            "params",
            serde_json::json!({ "lore_flow": 1, "dsl": "fig s\nc: custom-chip \"Sensor\"\nm: box \"Model\"\nc -> m\n" }),
        );
        std::fs::write(hub_specs.join("s1.json"), serde_json::to_vec_pretty(&ex_item).unwrap()).unwrap();

        // Seed a reference in SlideComposer/flow/examples (sc.flowrefs)
        let ref_dir = home.app_dir("SlideComposer").unwrap().join("flow/examples/f44");
        std::fs::create_dir_all(&ref_dir).unwrap();
        std::fs::write(ref_dir.join("desc.md"), "# f44 Reference pipeline\n\nTwo-stage encoder.\n").unwrap();

        let flow = build_flow(home.clone());
        let cat = lore_flow::web::catalogue_json(&flow);
        assert_eq!(cat["knowledge"], true);
        assert!(cat["modules"].as_array().unwrap().iter().any(|m| m["kind"] == "custom-chip" && m["builtin"] == false));

        // Preview a DSL using the custom module from SlideComposer's flow dir
        let spec = FlowSpec {
            lore_flow: 1,
            dsl: "fig demo\nc: custom-chip \"IMU\"\nm: box \"Encoder\"\nc -> m\n".into(),
            ..Default::default()
        };
        let prev = lore_flow::web::preview(&flow, &spec, "", 600.0);
        assert!(prev["error"].is_null(), "custom module from extra_dir must render cleanly: {prev}");
        assert!(prev["svg"].as_str().unwrap().contains("<svg"));
        assert!(prev["quality"].is_object());

        // Knowledge includes the custom module, the flowspec, and the sc.flowrefs reference
        let k = flow.knowledge();
        assert!(k.modules.iter().any(|m| m.kind == "custom-chip"), "{:?}", k.modules);
        assert!(k.examples.iter().any(|e| e.title == "Sensor pipeline"), "{:?}", k.examples);
        assert!(k.examples.iter().any(|e| e.id == "sc.flowrefs:f44" && e.title == "Reference pipeline"), "{:?}", k.examples);

        // Fingerprint invalidates when meta/sc.flowrefs changes
        let hub_dir = lore_know::reader::hub_dir(&home).unwrap();
        let meta_refs = hub_dir.join("meta/sc.flowrefs");
        std::fs::create_dir_all(&meta_refs).unwrap();
        let fp1 = knowledge_fingerprint(Some(&hub_dir), &flow.flow_dirs());
        std::fs::write(meta_refs.join("f44.json"), r#"{"know":{"prompt":"Use for dual-stage models."}}"#).unwrap();
        let fp2 = knowledge_fingerprint(Some(&hub_dir), &flow.flow_dirs());
        assert_ne!(fp1, fp2);
        let k2 = flow.knowledge();
        let f44 = k2.examples.iter().find(|e| e.id == "sc.flowrefs:f44").unwrap();
        assert_eq!(f44.description, "Use for dual-stage models.");
    }

    #[test]
    fn incomplete_network_cannot_replace_files_or_register_symbols() {
        let dir = tempfile::tempdir().unwrap();
        let spec = FlowSpec {
            lore_flow: 1,
            dsl: "fig demo\nx: image \"Input\"\ne: encoder \"Encoder\"\nx -> e\n".into(),
            ..Default::default()
        };
        let result = save_figure(dir.path(), "demo", None, &spec, "<svg/>");
        assert!(result.err().unwrap().contains("右側輸出"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn save_figure_surfaces_notation_findings_when_notation_is_provided() {
        TEST_PDF.with(|f| *f.borrow_mut() = Some(Arc::new(|_svg| Ok(b"%PDF-1.4 test".to_vec()))));
        let dir = tempfile::tempdir().unwrap();
        let not = lore_notation::Notation::from_json(
            r#"{"version":1,"entries":[{"id":"w","kind":"symbol","latex":"\\boldsymbol{w}","meaning_en":"weight"}]}"#,
        )
        .unwrap();
        let spec = FlowSpec {
            lore_flow: 1,
            dsl: "fig demo\na: box \"$\\boldsymbol{w}$ and @missing\"\nb: box \"See Table 1\"\na -> b\n".into(),
            ..Default::default()
        };
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm"></svg>"#;
        let saved = save_figure_with_notation(dir.path(), "demo", None, &spec, svg, Some(&not)).unwrap();
        assert_eq!(saved.file, "figures/demo.pdf");
        let codes: Vec<&str> = saved.notation_findings.iter().map(|f| f.code.as_str()).collect();
        assert!(codes.contains(&"unknown_ref"), "expected unknown_ref in {codes:?}");
        assert!(codes.contains(&"use_registered"), "expected use_registered in {codes:?}");
        assert!(codes.contains(&"hardcoded_reference"), "expected hardcoded_reference in {codes:?}");
        // Backwards-compatible serialization includes existing fields + notation_findings
        let json = serde_json::to_value(&saved).unwrap();
        assert_eq!(json["file"], "figures/demo.pdf");
        assert_eq!(json["stem"], "demo");
        assert!(json["registered"].is_array());
        assert!(json["caption"].is_string());
        assert!(json["notation_findings"].as_array().is_some_and(|a| a.len() >= 3));
    }
}
