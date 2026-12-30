//! The paper → deck pipeline on the job runner (`crate::jobs`):
//! `source → notation → terms → profile → outline → review → slides → polish`
//! (docs/paper-deck.md, the stage table). Every stage reads its inputs from the earlier
//! stages' checkpoints in the job folder, never from memory, so any one can be redone alone.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use lore_canvas::Op;
use lore_llm::LlmRequest;
use lore_notation::Notation;
use serde::{Deserialize, Serialize};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::build::{BuildInput, ModuleBox, build, expand_reveals};
use super::figparts::{self, FigureParts};
use super::plan::{Plan, PlanSlide, brief_block, brief_missing, brief_problems, brief_warning, check_folder_plan, check_plan, clean_plan, drop_unusable, enforce_limits, fit_under_tables, folder_prompt, folder_schema, folder_target_range, number_problems, part_problems, prompt, schema, settle_parts, target_slides, unknown_numbers, valid_role};
use super::profile::{ProfileInput, StyleProfile};
use super::source::{Material, from_folder, from_lab, from_latex, from_lorereader, is_paper};
use super::suggest::point_of;
use super::{interview, outline, polish, profile, suggest, terms};
use crate::AppState;
use crate::jobs::{Job, Pipeline, StageCx, StageError, StageFuture, StageSpec, status};
use crate::llm::TASK_PAPER_DECK;
use crate::reader::{Reader, valid_sha};

pub const STAGES: &[StageSpec] = &[
    StageSpec { id: "source", label: "讀論文", model: false, wait: false },
    StageSpec { id: "notation", label: "對照表", model: false, wait: false },
    StageSpec { id: "terms", label: "名詞", model: false, wait: false },
    StageSpec { id: "profile", label: "風格", model: false, wait: false },
    StageSpec { id: "outline", label: "大綱", model: true, wait: false },
    StageSpec { id: "review", label: "微調", model: false, wait: true },
    StageSpec { id: "slides", label: "投影片", model: false, wait: false },
    StageSpec { id: "polish", label: "排版用字", model: true, wait: false },
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub kind: String,
    pub path: Option<String>,
    pub sha: Option<String>,
    /// `lab`: L-Lab's lore-json export (`crate::research`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bundle: Option<Value>,
}

/// A job's parameters (`job.json` → `params`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    pub source: Source,
    pub length: String,
    pub lang: String,
    pub style: String,
    pub engine: Option<String>,
    /// The cover's Speaker and Supervisor (names; picked from L-Paper's people).
    pub presenter: Option<String>,
    pub supervisor: Option<String>,
    /// The language of the speaker notes (`zh` | `en`); empty = `zh`.
    #[serde(default)]
    pub notes: String,
    /// Target audience (`lab` | `seminar` | `conference` | `defense`).
    #[serde(default)]
    pub audience: Option<String>,
    /// 微調's 補充: what only the presenter can say, one line each ([`norm_brief`]); the
    /// outline prompt carries them and `plan::brief_missing` reports a line no slide carries.
    #[serde(default)]
    pub brief: Vec<String>,
    /// The research the deck belongs to (L-Chron's project id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research: Option<String>,
    /// Target slide count override for folder-to-deck presentations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide_count: Option<u32>,
    /// Optional deck folder name override (e.g. from `POST /api/decks/from-folder`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_name: Option<String>,
    /// Optional structured `Plan` JSON override for deterministic layout-driven builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Value>,
}

/// Cache directory `<ws>/cache/todeck/<key>/verify` for vision results (`extract`, `figparts`).
fn verify_cache_dir(ws_root: &Path, src: &Source) -> PathBuf {
    let key = match (src.kind.as_str(), &src.sha, &src.path) {
        ("lr", Some(sha), _) if !sha.is_empty() => sha.clone(),
        ("lab", ..) => format!("lab-{:016x}", lore_canvas::fnv(src.bundle.as_ref().map(Value::to_string).unwrap_or_default().as_bytes())),
        ("folder", _, Some(path)) => format!("folder-{:016x}", lore_canvas::fnv(path.as_bytes())),
        (_, _, Some(path)) => format!("pc-{:016x}", lore_canvas::fnv(path.as_bytes())),
        _ => "default".into(),
    };
    ws_root.join("cache/todeck").join(key).join("verify")
}

/// At most this many brief lines, of at most [`BRIEF_CHARS`] characters each.
pub const BRIEF_LINES: usize = 8;
pub const BRIEF_CHARS: usize = 300;

/// The brief as kept: lines trimmed, empty ones dropped. `Err` (one line, 繁中) when there are
/// more than [`BRIEF_LINES`] or one is longer than [`BRIEF_CHARS`].
pub fn norm_brief(lines: &[String]) -> Result<Vec<String>, String> {
    let v: Vec<String> = lines.iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    if v.len() > BRIEF_LINES || v.iter().any(|l| l.chars().count() > BRIEF_CHARS) {
        return Err(format!("補充最多 {BRIEF_LINES} 行、每行 {BRIEF_CHARS} 字"));
    }
    Ok(v)
}

pub struct PaperDeck {
    s: Weak<AppState>,
    /// The review material per job (read once from the checkpoints).
    review_view: Mutex<HashMap<String, (Option<std::time::SystemTime>, Value)>>,
}

impl PaperDeck {
    pub fn new(s: Weak<AppState>) -> PaperDeck {
        PaperDeck { s, review_view: Mutex::new(HashMap::new()) }
    }

    fn shared(&self) -> Result<Arc<AppState>, StageError> {
        self.s.upgrade().ok_or_else(|| StageError::new(500, "伺服器已關閉"))
    }
}

fn join_err(e: tokio::task::JoinError) -> StageError {
    StageError::new(500, e.to_string())
}

fn params(cx: &StageCx) -> Result<Params, StageError> {
    serde_json::from_value(cx.params()).map_err(|e| StageError::new(400, format!("工作參數無法讀取：{e}")))
}

fn typed<T: DeserializeOwned>(cx: &StageCx, stage: &str) -> Result<T, StageError> {
    serde_json::from_value(cx.output(stage)?).map_err(|e| StageError::new(500, format!("「{stage}」的結果無法讀取：{e}")))
}

fn to_value(v: &impl Serialize) -> Result<Value, StageError> {
    serde_json::to_value(v).map_err(|e| StageError::new(500, e.to_string()))
}

/// The material from `source.json`, with its pictures read back from `img/`.
fn material(cx: &StageCx, images: bool) -> Result<Material, StageError> {
    let mut m: Material = typed(cx, "source")?;
    if images {
        m.load_images(&cx.dir().join("img")).map_err(|e| StageError::new(500, format!("論文的圖不見了（{e}）")))?;
    }
    Ok(m)
}

/// The paper's or folder's material (blocking: files, poppler). `cache`: rendered figure PDFs, L-Reader crops.
pub fn read_source(src: &Source, home: &lore_home::Home, cache: &Path) -> Result<Material, String> {
    read_source_with_brief(src, home, cache, None)
}

pub(crate) fn read_source_with_brief(src: &Source, home: &lore_home::Home, cache: &Path, brief: Option<&str>) -> Result<Material, String> {
    match src.kind.as_str() {
        "pc" => {
            let p = PathBuf::from(src.path.clone().ok_or("缺少論文資料夾")?);
            if !is_paper(&p) {
                return Err("這個資料夾不是 LaTeX 論文".into());
            }
            from_latex(&p, cache)
        }
        "lr" => {
            let sha = src.sha.clone().filter(|x| valid_sha(x)).ok_or("缺少論文")?;
            let r = Reader::discover(home).ok_or("找不到 L-Reader 的資料夾")?;
            from_lorereader(&r, &sha, cache)
        }
        "lab" => from_lab(src.bundle.as_ref().unwrap_or(&Value::Null)),
        "folder" => {
            let p = PathBuf::from(src.path.clone().ok_or("缺少素材資料夾")?);
            from_folder(&p, brief)
        }
        _ => Err("不認得的來源".into()),
    }
}

impl Pipeline for PaperDeck {
    fn stages(&self) -> &'static [StageSpec] {
        STAGES
    }

    fn run<'a>(&'a self, cx: &'a StageCx, stage: &'static str) -> StageFuture<'a> {
        Box::pin(async move {
            let s = self.shared()?;
            match stage {
                "source" => source(&s, cx).await,
                "notation" => notation(&s, cx),
                "terms" => terms_stage(&s, cx).await,
                "profile" => profile_stage(&s, cx).await,
                "outline" => outline_stage(&s, cx).await,
                "slides" => slides(&s, cx).await,
                "polish" => polish_stage(&s, cx).await,
                other => Err(StageError::new(500, format!("沒有這個階段：{other}"))),
            }
        })
    }

    fn decorate(&self, job: &Job, snap: &mut Map<String, Value>) {
        let st = job.status();
        let p = job.meta().params;
        let mut opts = json!({ "length": p["length"], "lang": p["lang"], "style": p["style"], "brief": p.get("brief").cloned().unwrap_or(json!([])) });
        if let Some(a) = p.get("audience").and_then(Value::as_str).filter(|a| !a.is_empty()) {
            opts["audience"] = json!(a);
        }
        snap.insert("options".into(), opts);
        if st == status::DONE
            && let Some(out) = job.output("slides")
        {
            snap.insert("deck".into(), out["name"].clone());
            snap.insert("warnings".into(), out["warnings"].clone());
            let mut result = out.clone();
            if let Some(p) = job.output("polish") {
                result["polish"] = json!({ "checks": p["checks"], "fixes": p["fixes"].as_array().map_or(0, Vec::len) });
            }
            snap.insert("result".into(), result);
        }
        if st == status::REVIEW {
            // keyed by the outline file's time: a redone outline (語言／長度) is read again
            let stamp = std::fs::metadata(job.stage_file("outline")).and_then(|m| m.modified()).ok();
            let cached = self.review_view.lock().unwrap_or_else(|e| e.into_inner()).get(&job.id).filter(|(t, _)| *t == stamp).map(|(_, v)| v.clone());
            let v = match cached {
                Some(v) => v,
                None => {
                    let app = self.s.upgrade();
                    let v = review_view(job, app.as_ref().map(|a| &a.ws));
                    self.review_view.lock().unwrap_or_else(|e| e.into_inner()).insert(job.id.clone(), (stamp, v.clone()));
                    v
                }
            };
            snap.insert("review".into(), v);
        }
    }
}

// ── stages ───────────────────────────────────────────────────────────────────

async fn source(s: &Arc<AppState>, cx: &StageCx) -> Result<Value, StageError> {
    let p = params(cx)?;
    let (home, cache, img) = (s.home.clone(), s.ws.root.join("cache/todeck"), cx.dir().join("img"));
    let src = p.source.clone();
    let brief_joined = (!p.brief.is_empty()).then(|| p.brief.join("\n"));
    let (h2, c2) = (home.clone(), cache.clone());
    let mut m = tokio::task::spawn_blocking(move || read_source_with_brief(&src, &h2, &c2, brief_joined.as_deref()).map_err(|e| StageError::new(422, e)))
        .await
        .map_err(join_err)??;
    if let Some(dn) = p.deck_name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        m.slug = super::source::slug(dn);
    }
    // an L-Reader PDF: a model looks at every page, confirms every crop and compares every
    // equation's reading with its crop (`extract.rs`); the detector's result is only its proposal
    let mut calls = (0u32, 0u32);
    if p.source.kind == "lr" {
        let sha = p.source.sha.clone().unwrap_or_default();
        let pages = m.pages;
        let mut hints: Vec<super::extract::Hint> = vec![];
        for (kind, list) in [("figure", &m.figures), ("table", &m.tables)] {
            hints.extend(list.iter().filter_map(|f| Some(super::extract::Hint { page: f.page?, kind, number: f.number.clone(), bbox: f.bbox, latex: String::new() })));
        }
        hints.extend(m.equations.iter().filter_map(|e| {
            Some(super::extract::Hint { page: e.page?, kind: "equation", number: e.label.clone().unwrap_or_default(), bbox: e.bbox, latex: if super::extract::has_control(&e.latex) { String::new() } else { e.latex.clone() } })
        }));

        type Prep = (HashMap<(u32, u32), Vec<u8>>, Vec<lore_docsrc::pdf::layout::TextPage>, BTreeSet<u32>, Option<(PathBuf, PathBuf)>, Option<String>);
        let (renders, text, skip_pages, lazy_ctx, why): Prep = {
            let (home, cache, sha, hints_for_skip) = (home.clone(), cache.clone(), sha.clone(), hints.clone());
            tokio::task::spawn_blocking(move || {
                let mut out = HashMap::new();
                let Some(pdf) = Reader::discover(&home).and_then(|r| r.pdf(&sha)) else { return (out, vec![], BTreeSet::new(), None, Some("找不到 PDF".to_string())) };
                let text = lore_docsrc::pdf::table::text_pages(&pdf).unwrap_or_default();
                let page_lines: Vec<(u32, Vec<String>)> = text.iter().map(|tp| (tp.number, tp.lines.iter().map(|l| l.squeezed()).collect())).collect();
                let skip_pages = super::extract::reference_tail_pages(&page_lines, &hints_for_skip);
                let Some(tool) = crate::reader::pdftoppm() else { return (out, text, skip_pages, None, Some("需要 poppler 的 pdftoppm（brew install poppler）".to_string())) };
                let mut why = None;
                // Only render 150 DPI up front for non-skipped pages; 200 DPI is rendered lazily
                // on demand only for pages where `sc-locate-material` found a figure/table/equation.
                for n in 1..=pages {
                    if skip_pages.contains(&n) {
                        continue;
                    }
                    match crate::reader::render_page(&tool, &pdf, &sha, n, 150, &cache) {
                        Ok(b) => {
                            out.insert((n, 150), b);
                        }
                        Err(e) => why = Some(e),
                    }
                }
                (out, text, skip_pages, Some((tool, pdf)), why)
            })
            .await
            .map_err(join_err)?
        };
        if let Some(w) = why.filter(|_| renders.is_empty()) {
            m.warnings.push(format!("論文的頁面無法轉成圖片（{w}）：圖、表、方程式沒有經過模型確認"));
        }
        let real = s.real_kb.load(std::sync::atomic::Ordering::Relaxed);
        let typeset: Option<Arc<dyn super::extract::Typeset>> = s.typeset.get().cloned().or_else(|| (real && sc_core::find_chrome().is_some()).then(|| Arc::new(super::extract::ChromeTypeset { web: s.web.clone() }) as Arc<dyn super::extract::Typeset>));
        if typeset.is_none() {
            m.warnings.push("沒有 Chrome，方程式的比對沒有排版後的圖可以對照（模型直接讀 LaTeX 比對）".to_string());
        }
        let pdf_path = lazy_ctx.as_ref().map(|(_, p)| p.clone());
        let renders = Arc::new(Mutex::new(renders));
        let page_locks: Arc<Mutex<HashMap<(u32, u32), Arc<Mutex<()>>>>> = Arc::new(Mutex::new(HashMap::new()));
        let (sha_lazy, cache_lazy) = (sha.clone(), cache.clone());
        let page_png: Arc<dyn Fn(u32, u32) -> Option<Vec<u8>> + Send + Sync> = Arc::new(move |n: u32, dpi: u32| {
            if let Some(b) = renders.lock().unwrap_or_else(|e| e.into_inner()).get(&(n, dpi)).cloned() {
                return Some(b);
            }
            // Serialize concurrent renders of the same (page, dpi) so parallel table/figure
            // checks on the same page don't race on writing `p{n}-{dpi}.png`.
            let key_lock = {
                let mut map = page_locks.lock().unwrap_or_else(|e| e.into_inner());
                map.entry((n, dpi)).or_insert_with(|| Arc::new(Mutex::new(()))).clone()
            };
            let _guard = key_lock.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(b) = renders.lock().unwrap_or_else(|e| e.into_inner()).get(&(n, dpi)).cloned() {
                return Some(b);
            }
            let (tool, pdf) = lazy_ctx.as_ref()?;
            let b = crate::reader::render_page(tool, pdf, &sha_lazy, n, dpi, &cache_lazy).ok()?;
            renders.lock().unwrap_or_else(|e| e.into_inner()).insert((n, dpi), b.clone());
            Some(b)
        });
        let table_grid = |n: u32, b: [f64; 4]| text.iter().find(|t| t.number == n).and_then(|t| lore_docsrc::pdf::table::grid_in(t, b));
        let inp = super::extract::Input { pages, page_png, table_grid: &table_grid, typeset, cache: cache.join(&sha).join("verify"), hints, candidates: m.lr_symbols.as_ref().map(super::source::lr_symbol_candidates).unwrap_or_default(), skip_pages, pdf_path };
        cx.counts(json!({ "pages": pages, "looking": true }));
        let rep = super::extract::verify(super::llm(s), &mut m, &inp).await;
        calls = (rep.calls, rep.cached);
        m.warnings.extend(rep.notes);
    }
    for f in m.figures.iter().filter(|f| f.image.is_none()) {
        m.warnings.push(format!("{}：論文裡找不到這張圖的範圍，沒有圖檔", f.id));
    }
    let m = tokio::task::spawn_blocking(move || -> Result<Material, StageError> {
        m.save_images(&img).map_err(|e| StageError::new(500, format!("無法寫入快取：{e}")))?;
        Ok(m)
    })
    .await
    .map_err(join_err)??;
    cx.title(&m.title);
    cx.counts(json!({
        "fig": m.figures.iter().filter(|f| f.image.is_some()).count(),
        "figTotal": m.figures.len(),
        "table": m.tables.len(),
        "eq": m.equations.len(),
        "eqVision": m.equations.iter().filter(|e| e.read == "vision").count(),
        "eqPicture": m.equations.iter().filter(|e| e.read == "picture").count(),
        "sections": m.sections.len(),
        "refs": m.refs.len(),
        "warnings": m.warnings.len(),
        "calls": calls.0,
        "cached": calls.1,
    }));
    to_value(&m)
}

/// `notation.json` of the job: the entries the deck registers (the paper's ids kept) and the
/// macros the equations are expanded with (shared registry + the paper's).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NotationOut {
    pub doc: Notation,
    pub macros: BTreeMap<String, String>,
}

fn notation(s: &Arc<AppState>, cx: &StageCx) -> Result<Value, StageError> {
    let p = params(cx)?;
    if p.source.kind == "folder" {
        cx.counts(json!({ "entries": 0, "skipped": true }));
        return to_value(&NotationOut::default());
    }
    let m = material(cx, false)?;
    let global = s.home.shared_dir().map(|d| d.join("notation.json")).and_then(|p| Notation::load(&p).ok()).unwrap_or_default();
    let macros = lore_notation::katex_macros(&Notation::effective(&global, &m.notation));
    let mut doc = Notation { entries: m.notation.entries.clone(), ..Default::default() };
    if let Some(table) = &m.lr_symbols {
        let ids: Vec<String> = table["entries"].as_array().into_iter().flatten().chain(table["equations"].as_array().into_iter().flatten()).filter_map(|e| e["id"].as_str().map(String::from)).collect();
        crate::reader::register_into(&mut doc, table, &ids);
    }
    cx.counts(json!({ "entries": doc.entries.len() }));
    to_value(&NotationOut { doc, macros })
}

async fn terms_stage(s: &Arc<AppState>, cx: &StageCx) -> Result<Value, StageError> {
    let p = params(cx)?;
    if p.source.kind == "folder" {
        cx.counts(json!({ "terms": 0, "unknown": 0, "skipped": true }));
        return to_value(&terms::TermsResult::default());
    }
    let m = material(cx, false)?;
    let n: NotationOut = typed(cx, "notation")?;
    let home = s.home.clone();
    let out = tokio::task::spawn_blocking(move || terms::terms(&terms::TermsInput { material: &m, notation: &n.doc, home: &home })).await.map_err(join_err)?;
    cx.counts(json!({ "terms": out.total, "unknown": out.unfamiliar }));
    to_value(&out)
}

async fn profile_stage(s: &Arc<AppState>, cx: &StageCx) -> Result<Value, StageError> {
    let p = params(cx)?;
    let s = s.clone();
    let (out, voice) = tokio::task::spawn_blocking(move || {
        let out = profile::profile(&ProfileInput { home: &s.home, ws: &s.ws, style: &p.style, lang: &p.lang });
        // the author's example lines (語氣): kept in the private workspace, never in this checkpoint
        let voice = crate::deckvoice::refresh(&s.home, &s.ws.root.join("cache")).map_or(0, |v| v.count());
        (out, voice)
    })
    .await
    .map_err(join_err)?;
    cx.counts(json!({ "voice": voice }));
    to_value(&out)
}

/// `outline.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlineOut {
    pub plan: Plan,
    /// Up to 4 questions for the review window (none yet: the page asks its own four).
    pub questions: Vec<Value>,
    /// Older checkpoints only (module boxes of the main figure).
    pub boxes: Vec<ModuleBox>,
    /// The main figure and its parts, as a model saw them (`figparts.rs`); `None`: not asked
    /// (an older checkpoint) or the paper has no figure.
    pub parts: Option<FigureParts>,
    /// Provider id that wrote the plan.
    pub engine: String,
    /// 微調's 建議 (`suggest.rs`): at most 5 edits on the review rows, often none.
    pub suggestions: Vec<suggest::Suggestion>,
    /// 微調's 預想選項 (`interview.rs`): options for each slide's point and for the brief, each
    /// tied to records; `None` when not asked (直接產生), failed or nothing stood on the records.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interview: Option<interview::Interview>,
    /// What the plan could not keep (a limit, the length, material without a picture), for
    /// the job's warnings.
    pub warnings: Vec<String>,
    /// Model calls this stage made.
    pub calls: u32,
}

/// Lines once each, in order.
fn uniq(v: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    v.into_iter().filter(|x| seen.insert(x.clone())).collect()
}

/// The plan's reply: every slide carries numbered speaker notes, so a long deck needs room.
const OUTLINE_TOKENS: u32 = 20_000;

async fn outline_stage(s: &Arc<AppState>, cx: &StageCx) -> Result<Value, StageError> {
    let p = params(cx)?;
    let m = material(cx, true)?;

    // Optional direct/structured plan override: skip LLM planning for deterministic layout-driven builds.
    if let Some(raw_plan) = &p.plan {
        let plan: Plan = serde_json::from_value(raw_plan.clone()).map_err(|e| StageError::new(400, format!("指定的 plan 格式不正確：{e}")))?;
        let mut plan = clean_plan(plan, &m);
        let mut warnings = drop_unusable(&mut plan, &m);
        if plan.slides.is_empty() {
            return Err(StageError::new(400, "指定的 plan 沒有任何投影片"));
        }
        warnings = uniq(warnings);
        cx.counts(json!({ "slides": plan.slides.len(), "parts": 0, "suggestions": 0, "calls": 0, "warnings": warnings.len() }));
        return to_value(&OutlineOut {
            plan,
            questions: vec![],
            boxes: vec![],
            parts: None,
            engine: "direct-plan".into(),
            suggestions: vec![],
            interview: None,
            warnings,
            calls: 0,
        });
    }

    let prof: StyleProfile = typed(cx, "profile").unwrap_or_default();
    let tr: terms::TermsResult = typed(cx, "terms").unwrap_or_default();
    let llm = super::llm(s);

    // Media-folder presentation path: skip paper-only figparts/interview, inject arrangement catalog & anti-wall-of-text rules.
    if p.source.kind == "folder" || m.folder {
        let catalog = super::build::all_arrangements(&s.ws);
        let layout_ids: Vec<String> = catalog.iter().map(|a| a.id.clone()).collect();
        let range = folder_target_range(&p.length, p.slide_count);
        let (mut system, user) = folder_prompt(&m, &catalog, &p.length, p.slide_count, &p.lang, &p.brief);
        system += &super::plan::notes_rule(&p.notes);
        system += &super::plan::audience_rule(p.audience.as_deref());
        let sees = llm.route(TASK_PAPER_DECK, p.engine.as_deref()).await.map(|r| r.provider.capabilities().vision).unwrap_or(false);
        let shown: Vec<(String, lore_llm::Image)> = if sees {
            super::plan::pictures(&m)
                .into_iter()
                .filter_map(|(id, kind, im)| {
                    let (bytes, media) = match im.ext.as_str() {
                        "png" => (lore_docsrc::crop::fit_png(&im.bytes, 1100).ok()?, "image/png"),
                        "jpg" | "jpeg" => (im.bytes.clone(), "image/jpeg"),
                        "webp" => (im.bytes.clone(), "image/webp"),
                        _ => return None, // animated GIFs stay as raw assets
                    };
                    Some((format!("{kind} {id}"), lore_llm::Image::from_bytes(media, &bytes)))
                })
                .collect()
        } else {
            vec![]
        };
        let (system, user) = if shown.is_empty() {
            (system, user)
        } else {
            let list: Vec<String> = shown.iter().enumerate().map(|(i, (what, _))| format!("- image {}: {what}", i + 1)).collect();
            (system + super::plan::PICTURES_RULE, format!("{user}\n\n## Attached Static Preview Images\n{}", list.join("\n")))
        };
        let with_pictures = |mut r: LlmRequest| {
            for (_, im) in &shown {
                r = r.image(im.clone());
            }
            r
        };
        let shape = folder_schema(&layout_ids);
        let req = with_pictures(LlmRequest::prompt(system.clone(), user.clone()).json(shape.clone()).max_tokens(OUTLINE_TOKENS));
        cx.chars(0);
        let mut calls = 1u32;
        let mut warnings = vec![];
        let (v, engine) = outline::ask_json(llm, TASK_PAPER_DECK, req, p.engine.as_deref(), &|n| cx.chars(n)).await?;
        let plan: Plan = serde_json::from_value(v).map_err(|e| StageError::new(502, format!("模型的大綱無法使用：{e}")))?;
        let mut plan = clean_plan(plan, &m);
        if plan.slides.is_empty() {
            return Err(StageError::new(502, "模型的大綱太短"));
        }
        let problems = check_folder_plan(&plan, &layout_ids, range);
        if !problems.is_empty() {
            let before = cx.job.meta().stages.get("outline").and_then(|s| s.chars).unwrap_or(0);
            let again = format!(
                "{user}\n\n## Your previous plan\n{}\n\n## It breaks these rules\n{}\n\nReturn the complete corrected plan (all slides), keeping everything that was fine.",
                serde_json::to_string(&plan).unwrap_or_default(),
                problems.iter().map(|x| format!("- {x}")).collect::<Vec<_>>().join("\n")
            );
            calls += 1;
            let req = with_pictures(LlmRequest::prompt(system, again).json(shape).max_tokens(OUTLINE_TOKENS));
            if let Ok((v, _)) = outline::ask_json(llm, TASK_PAPER_DECK, req, p.engine.as_deref(), &|n| cx.chars(before + n)).await
                && let Ok(fixed) = serde_json::from_value::<Plan>(v).map(|x| clean_plan(x, &m))
                && !fixed.slides.is_empty()
                && check_folder_plan(&fixed, &layout_ids, range).len() < problems.len()
            {
                plan = fixed;
            }
        }
        warnings.extend(drop_unusable(&mut plan, &m));
        let (lo, hi) = range;
        if plan.slides.len() < lo || plan.slides.len() > hi {
            warnings.push(format!("大綱有 {} 頁，不在目標的 {lo}–{hi} 頁內", plan.slides.len()));
        }
        cx.counts(json!({ "slides": plan.slides.len(), "parts": 0, "suggestions": 0, "calls": calls, "warnings": warnings.len() }));
        return to_value(&OutlineOut {
            plan,
            questions: vec![],
            boxes: vec![],
            parts: None,
            engine,
            suggestions: vec![],
            interview: None,
            warnings: uniq(warnings),
            calls,
        });
    }
    // first a model looks at the figures: which one is the method's big picture, and in how
    // many parts (and where cut) the talk walks through it — the plan is written for those parts
    // (cached under `<ws>/cache/todeck/<sha>/verify/figparts-<hash>.json` so re-planning for
    // length/lang/brief never pays for Opus Vision again)
    let mut warnings = vec![];
    let verify_cache = verify_cache_dir(&s.ws.root, &p.source);
    let seen = figparts::figure_parts(llm, &m, &figparts::Ask { cache: Some(&verify_cache), ..Default::default() }).await;
    let mut calls = seen.calls;
    warnings.extend(seen.notes);
    let parts = seen.parts;
    let (mut system, user) = prompt(&m, &p.length, &p.lang, parts.as_ref());
    // Top unfamiliar domain terms so speaker notes proactively carry plain-language reminders.
    let unfamiliar: Vec<String> = tr.terms.iter().filter(|t| t.unfamiliar()).take(12).map(|t| t.text.clone()).collect();
    // 微調's 補充: what only the presenter can say (empty: the request is unchanged)
    let user = user + &super::plan::unfamiliar_terms_block(&unfamiliar) + &brief_block(&p.brief);
    system += &super::plan::notes_rule(&p.notes);
    system += &super::plan::audience_rule(p.audience.as_deref());
    // the presenter's own note patterns (private, optional, bounded)
    system += &crate::deckvoice::notes_guide(&s.home);
    if !prof.summary.trim().is_empty() {
        system += &format!("\n\nThe presenter's own decks, summarised — follow these habits:\n{}", prof.summary.trim());
    }
    // 語氣: example lines from the author's own decks, the ones closest to this paper
    let voice = crate::deckvoice::load(&s.home);
    let query = format!("{} {} {} {}", m.title, m.keywords.join(" "), m.abstract_text, m.sections.iter().map(|(h, _)| h.as_str()).collect::<Vec<_>>().join(" "));
    let voice_block = |budget| voice.as_ref().map(|v| v.block(&query, &p.lang, budget)).unwrap_or_default();
    let examples = voice_block(2600);
    if !examples.is_empty() {
        system += &format!("\n\n{examples}");
    }
    // the planner looks at the paper's pictures (downscaled), when its engine can see
    let sees = llm.route(TASK_PAPER_DECK, p.engine.as_deref()).await.map(|r| r.provider.capabilities().vision).unwrap_or(false);
    let shown: Vec<(String, lore_llm::Image)> = if sees {
        super::plan::pictures(&m)
            .into_iter()
            .filter_map(|(id, kind, im)| {
                let (bytes, media) = match im.ext.as_str() {
                    "png" => (lore_docsrc::crop::fit_png(&im.bytes, 1100).ok()?, "image/png"),
                    "jpg" | "jpeg" => (im.bytes.clone(), "image/jpeg"),
                    "webp" => (im.bytes.clone(), "image/webp"),
                    _ => return None,
                };
                Some((format!("{kind} {id}"), lore_llm::Image::from_bytes(media, &bytes)))
            })
            .collect()
    } else {
        vec![]
    };
    let (system, user) = if shown.is_empty() {
        if !super::plan::pictures(&m).is_empty() {
            warnings.push("寫大綱的模型不能看圖：大綱只依圖說決定每張圖放哪裡".to_string());
        }
        if p.engine.as_deref().is_some_and(|e| e.starts_with("agy:")) {
            warnings.push("Antigravity 的模型只寫大綱和文字；看圖的步驟（找圖表、讀方程式、分段）仍由 Claude 做".to_string());
        }
        (system, user)
    } else {
        let list: Vec<String> = shown.iter().enumerate().map(|(i, (what, _))| format!("- image {}: {what}", i + 1)).collect();
        (system + super::plan::PICTURES_RULE, format!("{user}\n\n## The attached images, in order\n{}", list.join("\n")))
    };
    let with_pictures = |mut r: LlmRequest| {
        for (_, im) in &shown {
            r = r.image(im.clone());
        }
        r
    };
    let mut shape = schema();
    if m.lab {
        // a study has no venue: not asked for
        shape["required"] = json!(["keywords", "slides"]);
    }
    let req = with_pictures(LlmRequest::prompt(system.clone(), user.clone()).json(shape.clone()).max_tokens(OUTLINE_TOKENS));
    cx.chars(0);
    calls += 1;
    let (v, engine) = outline::ask_json(llm, TASK_PAPER_DECK, req, p.engine.as_deref(), &|n| cx.chars(n)).await?;
    let plan: Plan = serde_json::from_value(v).map_err(|e| StageError::new(502, format!("模型的大綱無法使用：{e}")))?;
    let mut plan = clean_plan(plan, &m);
    if m.lab {
        // nothing was published: no journal line on the cover
        plan.venue.clear();
    }
    if plan.slides.len() < 3 {
        return Err(StageError::new(502, "模型的大綱太短"));
    }
    // the limits and the length are checked, not trusted: one corrective request, then what
    // is still over is split or reported (nothing is ever shrunk to fit)
    // a brief line no slide carries is one more problem of the same single corrective request
    // a paper's or study's numbers must come from the source (or the presenter's own 補充), checked even for local models
    let unknown = |x: &Plan| unknown_numbers(x, &m, &p.brief);
    let problems_of = |x: &Plan| [check_plan(x, &p.length), part_problems(x, parts.as_ref()), brief_problems(x, &p.brief), number_problems(x, &unknown(x))].concat();
    let count = |u: &[(usize, Vec<String>)]| u.iter().map(|(_, n)| n.len()).sum::<usize>();
    let problems = problems_of(&plan);
    if !problems.is_empty() {
        let before = cx.job.meta().stages.get("outline").and_then(|s| s.chars).unwrap_or(0);
        let again = format!(
            "{user}\n\n## Your previous plan\n{}\n\n## It breaks these rules\n{}\n\nReturn the complete corrected plan (all slides), keeping everything that was fine.",
            serde_json::to_string(&plan).unwrap_or_default(),
            problems.iter().map(|x| format!("- {x}")).collect::<Vec<_>>().join("\n")
        );
        calls += 1;
        let req = with_pictures(LlmRequest::prompt(system, again).json(shape).max_tokens(OUTLINE_TOKENS));
        match outline::ask_json(llm, TASK_PAPER_DECK, req, p.engine.as_deref(), &|n| cx.chars(before + n)).await {
            Ok((v, _)) => match serde_json::from_value::<Plan>(v).map(|x| clean_plan(x, &m)) {
                // fewer made-up numbers is better whatever else it did; more is never
                Ok(fixed) if match (count(&unknown(&fixed)), count(&unknown(&plan))) {
                    (new, old) if new != old => new < old && fixed.slides.len() >= 3,
                    _ => super::plan::retry_improves(&plan, &fixed, &p.length, parts.as_ref(), &p.brief),
                } => plan = fixed,
                _ => warnings.push("大綱不符合規則（字數、頁數、備忘稿格式等），請模型修正後沒有變好，沿用第一版".to_string()),
            },
            Err(e) => warnings.push(format!("大綱不符合規則（字數、頁數、備忘稿格式等），修正的請求沒有完成（{}）", e.message)),
        }
    }
    // a part or trained parts the figure's confirmed parts do not have: off the slide, said so
    warnings.extend(settle_parts(&mut plan, parts.as_ref(), false));
    warnings.extend(enforce_limits(&mut plan));
    warnings.extend(drop_unusable(&mut plan, &m));
    // the author's wording rules (shared style/wording.toml) on the English lines and notes
    if let Some(g) = super::wording::guard_of(&s.home) {
        warnings.extend(super::wording::apply(&mut plan, &m, &g));
    }
    let (lo, hi) = target_slides(&p.length);
    if plan.slides.len() < lo || plan.slides.len() > hi {
        warnings.push(format!("大綱有 {} 頁，不在所選長度的 {lo}–{hi} 頁內", plan.slides.len()));
    }
    // the big picture is the figure the model looked at
    if let Some(f) = parts.as_ref().map(|p| p.figure.clone()).filter(|f| !f.is_empty()) {
        let old = plan.slides.iter().find(|s| s.role == "overview").map(|s| s.figure.clone()).unwrap_or_default();
        for s in plan.slides.iter_mut().filter(|s| s.role == "overview" || (s.role == "method" && s.figure == old && !old.is_empty())) {
            s.figure = f.clone();
        }
    }
    // what is still not the record's is said, slide by slide; the slide stays as planned
    warnings.extend(unknown(&plan).iter().map(|(i, n)| format!("第 {} 張的 {} 不在實驗紀錄裡", i + 1, n.join("、"))));
    // 補充: a line the final plan does not carry is said, never dropped silently
    warnings.extend(brief_missing(&plan, &p.brief).iter().map(|b| brief_warning(b)));
    let n_parts = parts.as_ref().filter(|p| p.walk()).map_or(0, |p| p.parts.len());
    // 建議 + 預想選項 run concurrently via `tokio::join!` (both operate read-only on the final plan).
    let base = cx.job.meta().stages.get("outline").and_then(|s| s.chars).unwrap_or(0);
    let voice_1200 = voice_block(1200);
    let s_chars = std::sync::atomic::AtomicU64::new(0);
    let i_chars = std::sync::atomic::AtomicU64::new(0);
    let bump = || {
        use std::sync::atomic::Ordering::Relaxed;
        cx.chars(base + s_chars.load(Relaxed) + i_chars.load(Relaxed));
    };
    let on_suggest = |n: u64| {
        s_chars.store(n, std::sync::atomic::Ordering::Relaxed);
        bump();
    };
    let on_interview = |n: u64| {
        i_chars.store(n, std::sync::atomic::Ordering::Relaxed);
        bump();
    };
    calls += 1; // suggest call
    let (suggestions, interview) = if cx.job.meta().direct {
        let sug = suggest::suggest(llm, &plan, &m, &p.length, &p.lang, &prof.summary, &voice_1200, p.engine.as_deref(), &on_suggest).await;
        (sug, None)
    } else {
        calls += 1; // interview call
        let presented = (p.source.kind == "pc").then(|| p.source.path.clone().map(PathBuf::from)).flatten();
        let (home, real) = (s.home.clone(), s.real_kb.load(std::sync::atomic::Ordering::Relaxed));
        let suggest_fut = suggest::suggest(llm, &plan, &m, &p.length, &p.lang, &prof.summary, &voice_1200, p.engine.as_deref(), &on_suggest);
        let interview_fut = async {
            let own = tokio::task::spawn_blocking(move || {
                let pc = if real { super::source::pc_papers(&home) } else { interview::papers_in_home(&home) };
                interview::own_records(&home, &pc, presented.as_deref(), &tr)
            })
            .await
            .map_err(join_err)?;
            let reader_recs = interview::reader_records(&m, &crate::deckvoice::Exclude::for_home(&s.home));
            let recs: Vec<interview::Rec> = interview::paper_records(&m).into_iter().chain(reader_recs).chain(own).collect();
            Ok::<_, StageError>(interview::interview(llm, &plan, &m, &recs, &p.brief, &p.lang, &voice_1200, p.engine.as_deref(), &on_interview).await)
        };
        let (sug, iv_res) = tokio::join!(suggest_fut, interview_fut);
        let (got, notes) = iv_res?;
        warnings.extend(notes);
        (sug, got)
    };
    cx.counts(json!({ "slides": plan.slides.len(), "parts": n_parts, "suggestions": suggestions.len(), "calls": calls, "warnings": warnings.len() }));
    to_value(&OutlineOut { plan, questions: vec![], boxes: vec![], parts, engine, suggestions, interview, warnings: uniq(warnings), calls })
}

async fn slides(s: &Arc<AppState>, cx: &StageCx) -> Result<Value, StageError> {
    let p = params(cx)?;
    let m = material(cx, true)?;
    let n: NotationOut = typed(cx, "notation")?;
    let o: OutlineOut = typed(cx, "outline")?;
    // the terms as the review left them (我懂 already applied)
    let tr: terms::TermsResult = typed(cx, "terms").unwrap_or_default();
    let review = cx.output("review").unwrap_or(json!({ "skipped": true }));
    let mut plan = apply_review(o.plan, &review, &m);
    // the author's edits keep the same rules: over a limit is split or reported, never shrunk
    let mut warnings = o.warnings.clone();
    warnings.extend(m.warnings.iter().cloned());
    // 微調: 方法拆幾個模組 (2–5)
    let modules = review["answers"]["modules"].as_u64().filter(|n| (2..=5).contains(n)).map(|n| n as usize);
    let mut calls = 0u32;
    let parts = if m.folder || p.source.kind == "folder" {
        warnings.extend(drop_unusable(&mut plan, &m));
        None
    } else {
        // the main figure's parts: the ones the outline was planned for, unless the author changed
        // the figure or the number of parts (or an older outline has none) — then a model looks again
        let main = plan.slides.iter().find(|s| s.role == "overview").map(|s| s.figure.clone()).unwrap_or_default();
        let fits = |p: &FigureParts| p.figure == main && modules.is_none_or(|n| p.walk() && p.parts.len() == n);
        // cut again (another figure, another number of parts): the plan's part numbers name the old parts
        let recut = !main.is_empty() && !o.parts.as_ref().is_some_and(&fits);
        let parts = match o.parts {
            _ if main.is_empty() => None,
            Some(p) if fits(&p) => Some(p),
            _ => {
                let file = cx.dir().join(format!("figparts-{}-{}.json", super::source::safe_name(&main), modules.unwrap_or(0)));
                // the method slides that explain the figure: the ones that show it; when none does
                // (the outline showed the figure whole), every method slide without equations
                if !plan.slides.iter().any(|s| s.role == "method" && s.figure == main) {
                    for sl in plan.slides.iter_mut().filter(|s| s.role == "method" && s.equations.is_empty() && s.figure.is_empty()) {
                        sl.figure = main.clone();
                    }
                }
                let listed: Vec<(String, String)> = plan.slides.iter().filter(|s| s.role == "method" && s.figure == main).map(|s| (s.title.clone(), s.bullets.join(" "))).collect();
                if listed.is_empty() && modules.is_some() {
                    warnings.push("大綱沒有可以分段講解架構圖的方法頁：「方法拆幾個模組」沒有作用".to_string());
                }
                let verify_cache = verify_cache_dir(&s.ws.root, &p.source);
                let saved: Option<FigureParts> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok());
                let p = match saved.filter(|p: &FigureParts| p.slides.len() == listed.len() || listed.is_empty()) {
                    Some(p) => Some(p),
                    None => {
                        let got = figparts::figure_parts(super::llm(s), &m, &figparts::Ask { figure: Some(&main), parts: modules, slides: &listed, cache: Some(&verify_cache) }).await;
                        calls += got.calls;
                        warnings.extend(got.notes);
                        if let Some(p) = &got.parts {
                            let _ = crate::jobs::write_atomic(&file, &serde_json::to_vec(p).unwrap_or_default());
                        }
                        got.parts
                    }
                };
                // the method slides go to the parts the model put them on
                if let Some(p) = p.as_ref().filter(|p| p.walk()) {
                    let mut k = 0;
                    let mut used = BTreeSet::new();
                    for sl in plan.slides.iter_mut().filter(|s| s.role == "method" && s.figure == main) {
                        sl.module = p.slides.get(k).map_or(sl.module.clamp(1, p.parts.len() as u32), |i| *i as u32 + 1);
                        used.insert(sl.module as usize);
                        k += 1;
                    }
                    for (i, part) in p.parts.iter().enumerate().filter(|(i, _)| k > 0 && !used.contains(&(i + 1))) {
                        warnings.push(format!("架構圖的第 {} 段（{}）沒有對應的方法頁，沒有講解頁", i + 1, part.label));
                    }
                } else if modules.is_some() && p.is_some() {
                    warnings.push("模型看圖後認為這張圖不適合分段：「方法拆幾個模組」沒有作用".to_string());
                }
                p
            }
        };
        warnings.extend(settle_parts(&mut plan, parts.as_ref(), recut));
        warnings.extend(enforce_limits(&mut plan));
        warnings.extend(drop_unusable(&mut plan, &m));
        warnings.extend(fit_under_tables(&mut plan, &m));
        let (lo, hi) = target_slides(&p.length);
        if plan.slides.len() < lo || plan.slides.len() > hi {
            warnings.retain(|w| !w.starts_with("大綱有 "));
            warnings.push(format!("大綱有 {} 頁，不在所選長度的 {lo}–{hi} 頁內", plan.slides.len()));
        }
        parts
    };
    let total = plan.slides.len();
    cx.counts(json!({ "slide": 0, "slides": total }));
    // Run `liveeq::prepare` (LLM + Chrome GIF) concurrently with `build::build` (pandoc + crops),
    // then attach the GIF to the built deck before saving. Skipped for media-folder decks.
    let live_off = m.folder || p.source.kind == "folder" || review["answers"]["liveEq"] == false;
    let macros_val = serde_json::to_value(&n.macros).unwrap_or_default();
    let live_fut = async {
        if live_off {
            (None, None)
        } else {
            super::liveeq::prepare(s, &plan, &m, &macros_val, p.engine.as_deref(), &p.lang).await
        }
    };
    let count = cx.counter();
    let (s_b, dir_b, p_b, m_b, n_b, plan_b, parts_b) = (s.clone(), cx.dir().to_path_buf(), p.clone(), m.clone(), n.clone(), plan.clone(), parts.clone());
    let build_fut = tokio::task::spawn_blocking(move || build_deck_phase(&s_b, &dir_b, &p_b, &m_b, &n_b, &plan_b, parts_b, &|i, t| count(json!({ "slide": i, "slides": t }))));
    let (live, built_res) = tokio::join!(live_fut, build_fut);
    let built_phase = built_res.map_err(join_err)??;
    let audience = review["answers"]["audience"].as_str().map(String::from).or_else(|| p.audience.clone());
    let (s, dir, engine) = (s.clone(), cx.dir().to_path_buf(), o.engine);
    let warnings = uniq(warnings);
    tokio::task::spawn_blocking(move || {
        let mut out = finalize_deck(&s, &dir, built_phase, &n, &plan, &tr, parts, modules, calls, warnings, live, &engine, audience.as_deref())?;
        if let Some(pid) = &p.research {
            tell_research(&s, pid, &m.title, &mut out);
        }
        Ok(out)
    })
    .await
    .map_err(join_err)?
}

/// The saved deck told to its research (`crate::research`); what fails is one more warning.
fn tell_research(s: &AppState, pid: &str, title: &str, out: &mut Value) {
    let name = out["name"].as_str().unwrap_or("").to_string();
    let done = match s.research.get() {
        Some(at) => crate::research::deck_made(at, pid, &name, title),
        None => Err("找不到研究的資料，簡報沒有連到研究".into()),
    };
    if let Err(e) = done
        && let Some(w) = out["warnings"].as_array_mut()
    {
        w.push(e.into());
    }
}

struct BuiltDeckPhase {
    name: String,
    sess: sc_core::Session,
    deck: lore_canvas::Deck,
    built: super::build::Built,
}

/// Phase A of deck construction (runs concurrently with `liveeq::prepare`): creates the deck
/// folder, writes `slides.pending`, and builds the slide objects via `build::build`.
#[allow(clippy::too_many_arguments)]
fn build_deck_phase(s: &AppState, dir: &Path, p: &Params, m: &Material, n: &NotationOut, plan: &Plan, parts: Option<FigureParts>, progress: &dyn Fn(usize, usize)) -> Result<BuiltDeckPhase, StageError> {
    let pending = dir.join("slides.pending");
    if let Ok(old) = std::fs::read_to_string(&pending) {
        let old = old.trim();
        if !old.is_empty() && !old.contains(['/', '\\']) && old != "." && old != ".." {
            let _ = std::fs::remove_dir_all(s.ws.decks.join(old));
        }
    }
    let api = |e: crate::ApiError| StageError::new(e.0.as_u16(), e.1);
    let st = s.ws.style(&p.style).map_err(|e| api(e.into()))?;
    // the author's deck fonts (private/shared/fonts.toml `[deck]`): this deck's own fonts, over the style's
    let fonts = s.home.prefs().fonts.deck.chosen().map(|(latin, east_asian)| lore_canvas::DeckFonts { latin, east_asian });
    let st = match &fonts {
        Some(f) => st.with_fonts(f),
        None => st,
    };
    let name = s.ws.new_deck(&m.slug, &p.style).map_err(|e| api(e.into()))?;
    crate::jobs::write_atomic(&pending, name.as_bytes()).map_err(|e| StageError::new(500, e.to_string()))?;
    let res = (|| -> Result<BuiltDeckPhase, StageError> {
        let mut sess = s.ws.open(&name).map_err(|e| api(e.into()))?;
        sess.editor.deck.fonts = fonts.clone();
        sess.editor.style = Some(st.clone());
        let deck_dir = sess.dir.clone();
        let mut deck = sess.editor.deck.clone();
        let built = {
            let mut uid = || deck.new_uid();
            let mut prog = |i: usize, t: usize| progress(i, t);
            build(plan, m, BuildInput { ws: &s.ws, st: &st, source: &sess.source, deck_dir: &deck_dir, pandoc: &s.pandoc, macros: n.macros.clone(), lang: &p.lang, parts, presenter: p.presenter.clone(), supervisor: p.supervisor.clone(), next_uid: &mut uid, progress: &mut prog })
                .map_err(|e| StageError::new(422, e))?
        };
        Ok(BuiltDeckPhase { name: name.clone(), sess, deck, built })
    })();
    if res.is_err() {
        let _ = std::fs::remove_dir_all(s.ws.decks.join(&name));
        let _ = std::fs::remove_file(&pending);
    }
    res
}

/// Phase B of deck construction (after `build_deck_phase` and `liveeq::prepare` both finish):
/// attaches the live equation GIF, applies learn marks, expands reveals, saves deck & sidecars.
#[allow(clippy::too_many_arguments)]
fn finalize_deck(s: &AppState, dir: &Path, phase: BuiltDeckPhase, n: &NotationOut, plan: &Plan, tr: &terms::TermsResult, parts: Option<FigureParts>, modules: Option<usize>, calls: u32, before: Vec<String>, live: (Option<super::liveeq::EqGif>, Option<String>), engine: &str, audience: Option<&str>) -> Result<Value, StageError> {
    let pending = dir.join("slides.pending");
    let BuiltDeckPhase { name, mut sess, mut deck, built } = phase;
    let api = |e: crate::ApiError| StageError::new(e.0.as_u16(), e.1);
    let deck_dir = sess.dir.clone();
    let out = (|| -> Result<Value, StageError> {
        let content = built.content.clone();
        let mut slides = built.slides;
        let mut warnings = before.clone();
        warnings.extend(built.warnings);
        warnings.extend(live.1.clone());
        // 會動的方程式: the GIF beside the main loss (before the big picture splits slides: same index as the plan)
        let mut live_eq = Value::Null;
        if let Some(g) = &live.0
            && let Some(sl) = slides.get_mut(g.slide)
        {
            match sc_core::store_asset(&deck_dir, &g.gif, "gif") {
                Ok(asset) => {
                    let id = sl.objects.iter().map(|o| o.id).max().unwrap_or(1) + 1;
                    super::liveeq::colour_slide_equations(sl, &g.inks, &g.out);
                    super::liveeq::place(sl, &asset, g.mm, (sess.editor.deck.size.w, sess.editor.deck.size.h), content.y + content.h, id);
                    live_eq = json!({ "slide": g.slide, "equation": g.eq_id, "asset": asset });
                }
                Err(e) => warnings.push(format!("會動的方程式沒有放：{e}")),
            }
        }
        // 不熟: learn marks on the unfamiliar terms (whole sentences in background / method
        // narration), before the big picture is split so its steps keep them
        let matcher = tr.matcher();
        if !matcher.is_empty() {
            for (sl, ps) in slides.iter_mut().zip(&plan.slides) {
                crate::kbterms::mark_slide(sl, &matcher, crate::kbterms::sentence_role(&ps.role));
            }
        }
        // the walk-through of the main figure: one copy of a slide per line (after the GIF and
        // the 不熟 marks, so every copy has them; from the last slide backwards)
        let planned = slides.len();
        expand_reveals(&mut slides, &built.reveals, &mut || deck.new_uid());
        let mut ops: Vec<Op> = sess.editor.deck.slides.iter().map(|sl| Op::DeleteSlide { slide: sl.uid.clone() }).collect();
        for (i, sl) in slides.into_iter().enumerate() {
            ops.push(Op::InsertSlide { index: i, slide: sl });
        }
        sess.editor.apply(ops, "論文報告").map_err(|e| api(e.into()))?;
        sess.save().map_err(|e| api(e.into()))?;
        crate::kbterms::save_terms(&sess.dir, tr).map_err(|e| StageError::new(500, e.to_string()))?;
        // the paper's notation, with its ids, into the deck's own file
        let (_, mut doc) = crate::notation::load(&sess.dir, None);
        let mut added = 0;
        for e in &n.doc.entries {
            if doc.get(&e.id).is_none() {
                doc.entries.push(e.clone());
                added += 1;
            }
        }
        if added > 0 {
            doc.save(&sess.dir.join("notation.json")).map_err(|e| StageError::new(500, e.to_string()))?;
        }
        Ok(json!({
            "name": name,
            "slides": sess.editor.deck.slides.len(),
            "engine": crate::llm::engine_label(engine),
            "planned": planned,
            "parts": parts.as_ref().filter(|p| p.walk()).map_or(0, |p| p.parts.len()),
            "partsBy": parts.as_ref().map(|p| p.by.clone()),
            "modules": modules,
            "audience": audience,
            "calls": calls,
            "notation": added,
            "unknown": tr.unfamiliar,
            "warnings": uniq(warnings),
            "live_eq": live_eq,
        }))
    })();
    if out.is_err() {
        // a half-made deck is not left behind
        let _ = std::fs::remove_dir_all(s.ws.decks.join(&name));
    }
    let _ = std::fs::remove_file(&pending);
    out
}

async fn polish_stage(s: &Arc<AppState>, cx: &StageCx) -> Result<Value, StageError> {
    let p = params(cx)?;
    let made = cx.output("slides")?;
    let name = made["name"].as_str().unwrap_or("").to_string();
    let prof: StyleProfile = typed(cx, "profile").unwrap_or_default();
    let api = |e: crate::ApiError| StageError::new(e.0.as_u16(), e.1);
    // the deck's shared session: a page that has it open sees the fixes and never saves over them
    let sess = crate::session(s, &name).map_err(api)?;
    let (s2, style, lang) = (s.clone(), p.style.clone(), p.lang.clone());
    let job_warnings: Vec<String> = made["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    let (mut report, deck, deck_dir) = tokio::task::spawn_blocking(move || -> Result<(polish::PolishReport, lore_canvas::Deck, PathBuf), StageError> {
        let mut sess = sess.lock().unwrap_or_else(|e| e.into_inner());
        // the deck's own rules (its fonts over the style's)
        let st = match sess.editor.style.clone() {
            Some(st) => st,
            None => s2.ws.style(&style).map_err(|e| api(e.into()))?,
        };
        let (_, doc) = crate::notation::load(&sess.dir, None);
        let mut slides = sess.editor.deck.slides.clone();
        let report = polish::polish(&mut slides, &polish::PolishInput { st: &st, profile: &prof, notation: &doc, lang: &lang });
        if !report.fixes.is_empty() {
            let mut ops: Vec<Op> = sess.editor.deck.slides.iter().map(|sl| Op::DeleteSlide { slide: sl.uid.clone() }).collect();
            for (i, sl) in slides.into_iter().enumerate() {
                ops.push(Op::InsertSlide { index: i, slide: sl });
            }
            sess.editor.apply(ops, "排版用字微調").map_err(|e| api(e.into()))?;
            sess.save().map_err(|e| api(e.into()))?;
        }
        Ok((report, sess.editor.deck.clone(), sess.dir.clone()))
    })
    .await
    .map_err(join_err)??;
    // rule 6's model step (one term per concept): suggestions only, never applied here
    cx.counts(json!({ "checks": report.checks, "fixes": report.fixes.len() }));
    // what the job could not do as asked is part of the deck's report: the editor shows it
    let mut rep = crate::deckpolish::Report { items: std::mem::take(&mut report.items), notes: job_warnings, ..Default::default() };
    if !(p.source.kind == "folder" && p.plan.is_some()) {
        match crate::deckpolish::suggest_terms(super::llm(s), &deck, p.engine.as_deref()).await {
            Ok((groups, terms, engine)) => {
                crate::deckpolish::term_items(&deck, &groups, &terms, &mut rep);
                rep.engine = engine;
            }
            Err(e) => rep.notes.push(format!("用詞一致的建議沒有做：{e}")),
        }
    }
    // the deck's own report (`decks/<name>/polish.json`): the editor shows it, 復原 and 套用
    // go through `POST /api/decks/{name}/polish/{item}` (the editor's undo path)
    crate::deckpolish::save_report(&deck_dir, &rep).map_err(|e| StageError::new(500, e))?;
    report.items = rep.items;
    to_value(&report)
}

// ── the review window ────────────────────────────────────────────────────────

/// `review` of the job object while it waits: the outline rows (with `layout`, `takeaway`,
/// `focal`), the available arrangement catalog (`arrangements`), the material's figures and
/// tables (thumbnails from the job folder) and the unknown terms.
fn review_view(job: &Job, ws: Option<&sc_core::Workspace>) -> Value {
    let out: OutlineOut = job.output("outline").and_then(|o| serde_json::from_value(o).ok()).unwrap_or_default();
    let plan = out.plan;
    let m: Material = job.output("source").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let mut outline = suggest::rows(&plan);
    for (row, slide) in outline.iter_mut().zip(&plan.slides) {
        if m.folder || !slide.layout.is_empty() || !slide.focal.is_empty() {
            row["layout"] = json!(slide.layout);
            row["takeaway"] = json!(slide.takeaway);
            row["focal"] = json!(slide.focal);
        }
    }
    // points the author edited before the outline was redone, on the slides that are still there
    let lost = carry_points(&mut outline, &read_kept(job));
    let arrangements: Vec<Value> = match ws {
        Some(w) => super::build::all_arrangements(w),
        None => super::build::all_arrangements(&sc_core::Workspace::new(&job.dir, None)),
    }
    .into_iter()
    .map(|a| json!({ "id": a.id, "name": a.name, "roles": a.roles() }))
    .collect();
    let thumb = |f: &super::source::Fig| f.image.as_ref().filter(|im| !im.file.is_empty()).map(|im| format!("/api/todeck/jobs/{}/img/{}", job.id, im.file));
    let mut figures: Vec<Value> = m.figures.iter().enumerate().map(|(i, f)| json!({ "id": f.id, "label": format!("圖 {}", i + 1), "caption": f.caption, "thumb": thumb(f) })).collect();
    figures.extend(m.tables.iter().enumerate().map(|(i, f)| json!({ "id": f.id, "label": format!("表 {}", i + 1), "caption": f.caption, "thumb": thumb(f) })));
    let terms: terms::TermsResult = job.output("terms").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let unknown: Vec<Value> = terms.terms.iter().filter(|t| t.unfamiliar()).map(|t| json!({ "term": t.text, "n": t.count })).collect();
    // what could not be read or planned as asked so far (shown above the outline)
    let warnings = uniq(m.warnings.iter().chain(&out.warnings).cloned().chain(lost).collect());
    let mut v = json!({
        "outline": outline,
        "arrangements": arrangements,
        "figures": figures,
        "unknown": unknown,
        "suggestions": out.suggestions,
        "warnings": warnings,
    });
    if let Some(i) = out.interview {
        v["interview"] = json!(i);
    }
    v
}

/// A point the author had edited when the outline was redone (`review-keep.json` in the job
/// folder, written by `POST …/params` from the rows the page sent): the slide's kind and title
/// in the outline it was edited on, its row id there, and the point.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptPoint {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub point: String,
    /// The only slide of its kind in that outline.
    pub alone: bool,
}

fn kept_file(job: &Job) -> PathBuf {
    job.dir.join("review-keep.json")
}

fn read_kept(job: &Job) -> Vec<KeptPoint> {
    std::fs::read(kept_file(job)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Before an outline redo: the rows the page holds (`review.outline`'s shape) whose point
/// differs from the current outline's are kept for the next review view; without rows nothing
/// is kept (an earlier file is removed).
pub fn keep_points(job: &Job, rows: Option<&[Value]>) -> std::io::Result<()> {
    let plan = job.output("outline").and_then(|o| serde_json::from_value::<OutlineOut>(o).ok()).unwrap_or_default().plan;
    let mut kept = vec![];
    for r in rows.unwrap_or(&[]) {
        let Some(i) = r["id"].as_str().and_then(|x| x.strip_prefix('s')).and_then(|n| n.parse::<usize>().ok()).and_then(|n| n.checked_sub(1)) else { continue };
        let (Some(orig), Some(pt)) = (plan.slides.get(i), r["point"].as_str().map(str::trim)) else { continue };
        if pt != point_of(orig).trim() {
            let alone = plan.slides.iter().filter(|s| s.role == orig.role).count() == 1;
            kept.push(KeptPoint { id: format!("s{}", i + 1), kind: orig.role.clone(), title: orig.title.clone(), point: pt.to_string(), alone });
        }
    }
    if kept.is_empty() {
        return match std::fs::remove_file(kept_file(job)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    crate::jobs::write_atomic(&kept_file(job), &serde_json::to_vec(&kept).unwrap_or_default())
}

/// Kept points onto the new outline's rows: the row of the same kind and title (case and
/// spaces aside), else — only when the kind has one slide in both outlines — the slide of that
/// kind (row ids are places, so a repeated kind such as the walk-through slides never takes a
/// point by place). One line per point that found no row (for the review's warnings): nothing
/// goes silently.
pub fn carry_points(rows: &mut [Value], kept: &[KeptPoint]) -> Vec<String> {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let mut taken = BTreeSet::new();
    let mut lost = vec![];
    for k in kept {
        let same_title = rows.iter().position(|r| r["kind"] == k.kind.as_str() && norm(r["title"].as_str().unwrap_or("")) == norm(&k.title));
        let only = || {
            let of_kind: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r["kind"] == k.kind.as_str()).map(|(i, _)| i).collect();
            (k.alone && of_kind.len() == 1).then(|| of_kind[0])
        };
        match same_title.or_else(only).filter(|i| taken.insert(*i)) {
            Some(i) => rows[i]["point"] = k.point.clone().into(),
            None => lost.push(format!("「{}」改過的重點在新的大綱找不到同一頁，沒有帶過來：{}", super::plan::clip(&k.title, 30), super::plan::clip(&k.point, 60))),
        }
    }
    lost
}

/// 我懂 from the review window, before the slides are made: the terms checkpoint marks them
/// `understood`; with `remember` each one is also saved in L-Brain as 記得 (its own card
/// when it has one). Returns one line per term saving that failed.
pub async fn review_terms(job: &Job, review: &Value, brain: &lore_cards::Brain) -> Vec<String> {
    let known: Vec<String> = review["known"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    if known.is_empty() {
        return vec![];
    }
    let Some(mut tr) = job.output("terms").and_then(|v| serde_json::from_value::<terms::TermsResult>(v).ok()) else { return vec![] };
    for k in &known {
        tr.understood(k);
    }
    if let Ok(v) = serde_json::to_value(&tr)
        && let Err(e) = job.replace_output("terms", v, json!({ "terms": tr.total, "unknown": tr.unfamiliar }))
    {
        return vec![format!("無法更新名詞：{e}")];
    }
    let mut notes = vec![];
    if review["remember"] == true {
        for k in &known {
            let card = tr.terms.iter().find(|t| t.understood && (t.text == *k || t.key == *k || t.forms.iter().any(|f| f == k))).and_then(|t| t.card.clone());
            if let Err(e) = crate::kbterms::save_known(brain, k, card.as_deref()).await {
                notes.push(e);
                break; // no L-Brain and no folder: once is enough
            }
        }
    }
    notes
}

/// The plan after the author's review (docs/paper-deck.md "API", 微調): rows reordered,
/// retitled, figures swapped, points rewritten, rows removed; the answers 主架構圖 and
/// 我的看法頁 applied. Then cleaned again (only ids the material has).
pub fn apply_review(mut plan: Plan, review: &Value, m: &Material) -> Plan {
    if review["skipped"] == true || review["skip"] == true {
        return plan;
    }
    let figs: BTreeSet<&str> = m.figures.iter().map(|f| f.id.as_str()).collect();
    let tabs: BTreeSet<&str> = m.tables.iter().map(|f| f.id.as_str()).collect();
    if let Some(rows) = review["outline"].as_array() {
        let mut out = vec![];
        for r in rows {
            let idx = r["id"].as_str().and_then(|x| x.strip_prefix('s')).and_then(|n| n.parse::<usize>().ok()).and_then(|n| n.checked_sub(1)).filter(|&i| i < plan.slides.len());
            let orig = idx.map(|i| plan.slides[i].clone());
            let mut sl = orig.clone().unwrap_or_else(|| PlanSlide { role: "background".into(), ..Default::default() });
            if let Some(k) = r["kind"].as_str().filter(|k| valid_role(k, true)) {
                sl.role = k.to_string();
            }
            if let Some(t) = r["title"].as_str() {
                sl.title = t.trim().to_string();
            }
            if let Some(l) = r.get("layout").and_then(Value::as_str) {
                sl.layout = l.trim().to_string();
            }
            if let Some(f) = r.get("focal").and_then(Value::as_str) {
                sl.focal = f.trim().to_string();
            }
            if let Some(list) = r["figs"].as_array() {
                let ids: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
                sl.figure = ids.iter().find(|i| figs.contains(**i)).map(|s| s.to_string()).unwrap_or_default();
                sl.table = ids.iter().find(|i| tabs.contains(**i)).map(|s| s.to_string()).unwrap_or_default();
            }
            let before_tk = orig.as_ref().map(|s| s.takeaway.trim()).unwrap_or("");
            let before_pt = orig.as_ref().map(point_of).unwrap_or_default();
            let pt_changed = r["point"].as_str().map(str::trim).is_some_and(|pt| pt != before_pt.trim());
            if let Some(tk) = r.get("takeaway").and_then(Value::as_str).map(str::trim)
                && (tk != before_tk || !pt_changed)
            {
                sl.takeaway = tk.to_string();
            } else if let Some(pt) = r["point"].as_str().map(str::trim)
                && pt != before_pt.trim()
            {
                if !sl.takeaway.trim().is_empty() {
                    sl.takeaway = pt.to_string();
                } else if let Some(b) = sl.bullets.first_mut() {
                    *b = pt.to_string();
                } else if !pt.is_empty() {
                    sl.bullets.push(pt.to_string());
                }
            }
            out.push(sl);
        }
        plan.slides = out;
    }
    let a = &review["answers"];
    if let Some(f) = a["mainFig"].as_str().filter(|f| figs.contains(f)) {
        for s in plan.slides.iter_mut().filter(|s| s.role == "overview" || s.role == "method") {
            s.figure = f.to_string();
        }
    }
    match a["opinion"].as_bool() {
        Some(false) => plan.slides.retain(|s| s.role != "opinion"),
        Some(true) if !plan.slides.iter().any(|s| s.role == "opinion") => {
            let at = plan.slides.iter().position(|s| s.role == "takeaway" || s.role == "thanks").unwrap_or(plan.slides.len());
            plan.slides.insert(at, PlanSlide { role: "opinion".into(), title: "Some opinions".into(), ..Default::default() });
        }
        _ => {}
    }
    if let Some(aud) = a["audience"].as_str().filter(|x| matches!(*x, "lab" | "seminar" | "conference" | "defense"))
        && let Some(cover) = plan.slides.iter_mut().find(|s| s.role == "cover")
        && cover.notes.trim().is_empty()
    {
        cover.notes = match aud {
            "lab" => "實驗室組會報告：著重方法細節、實作與實驗設定。".into(),
            "seminar" | "conference" => "研討會報告：著重問題動機、核心直覺與主要結果。".into(),
            "defense" => "口試報告：著重研究定位、設計取捨、消融驗證與限制說明。".into(),
            _ => String::new(),
        };
    }
    clean_plan(plan, m)
}

#[cfg(test)]
mod lab_tests {
    use super::*;

    #[test]
    fn saved_jobs_still_load_and_a_record_has_its_own_cache() {
        let p: Params = serde_json::from_value(json!({ "source": { "kind": "pc", "path": "/t/p" }, "length": "standard" })).unwrap();
        assert!(p.research.is_none() && p.source.bundle.is_none());
        assert!(!serde_json::to_string(&p).unwrap().contains("bundle"));
        let lab = |b: Value| verify_cache_dir(Path::new("/w"), &Source { kind: "lab".into(), bundle: Some(b), ..Default::default() });
        assert!(lab(json!(1)) != lab(json!(2)) && lab(json!(1)).to_string_lossy().contains("lab-"));
        assert!(read_source(&Source { kind: "lab".into(), ..Default::default() }, &lore_home::Home::at("/nowhere"), Path::new("/nowhere")).is_err());
    }
}
