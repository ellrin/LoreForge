//! 論文報告: a paper (an L-Paper LaTeX folder or an L-Reader PDF) becomes a
//! paper-report deck, as a server-side job (`crate::jobs`) of eight stages
//! (docs/paper-deck.md): `source → notation → terms → profile → outline → review → slides → polish`.
//! Read-only on the paper; the deck is a normal deck.
//!
//! - `source` (`source.rs`, lore-docsrc): L-Paper → `latex::extract_dir` (sections,
//!   figure files, table grids, equations with labels, bibliography) and the paper's own
//!   `notation.json`; L-Reader → `pdf::extract` on the library PDF (crops cached in this
//!   workspace's `cache/todeck/<sha>/`) and L-Reader's `symbols.json`. The pictures are kept
//!   in the job folder (`img/`). For an L-Reader PDF a model then looks at every page and
//!   confirms every crop, table and equation reading (`extract.rs`); the detector's result
//!   is only its proposal, and nothing degraded is dropped silently.
//! - `notation`: the entries the deck registers (the paper's ids) and the registry macros.
//! - `terms` / `profile` / `polish`: other owners' functions (`terms.rs`, `profile.rs`,
//!   `polish.rs`; signatures documented there).
//! - `outline`: first a vision model looks at the figures (`sc-figure-parts`, `figparts.rs`):
//!   the main method figure, its parts and where to cut; then the plan (lore-llm task
//!   `sc-paper-deck`, streamed): the slides in the author's paper-report order (design §7.1)
//!   referring to the material by id, one walk-through slide per part of the main figure.
//! - `review`: the author's edits and answers (skipped with 直接產生).
//! - `slides` (`build.rs`): page kinds from the base, the author's academic arrangements, the
//!   style's tags, native tables, OMML equations (registry macros expanded), `Ref:` lines, the
//!   main figure walked through part by part, line by line (`expand_reveals`); the paper's
//!   notation joins the deck's `notation.json`.
//!
//! Routes: docs/paper-deck.md "API". `/api/todeck*` answer 127.0.0.1 / localhost origins (CORS).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::jobs::{self, Job, Jobs};
use crate::llm::Llm;
use crate::reader::Reader;
use crate::{AppState, R, Shared, bad};

pub mod build;
pub mod eqread;
pub mod extract;
pub mod figparts;
pub mod interview;
pub mod liveeq;
pub mod outline;
pub mod people;
pub mod plan;
pub mod polish;
pub mod profile;
pub mod source;
pub mod stages;
pub mod suggest;
pub mod terms;
pub mod wording;

pub use build::*;
pub use plan::*;
pub use source::*;
pub use stages::{Params, Source, apply_review};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/todeck/papers", get(papers))
        .route("/api/todeck/people", get(people_list))
        .route("/api/todeck", post(make))
        .route("/api/todeck/jobs", get(list).post(create))
        .route("/api/todeck/jobs/{id}", get(one).delete(remove))
        .route("/api/todeck/jobs/{id}/events", get(events))
        .route("/api/todeck/jobs/{id}/stages/{stage}", get(stage_output))
        .route("/api/todeck/jobs/{id}/img/{file}", get(image))
        .route("/api/todeck/jobs/{id}/stop", post(stop))
        .route("/api/todeck/jobs/{id}/cancel", post(stop))
        .route("/api/todeck/jobs/{id}/resume", post(resume))
        .route("/api/todeck/jobs/{id}/review", post(review).put(review))
        .route("/api/todeck/jobs/{id}/params", post(change_params))
}

pub(crate) fn llm(s: &AppState) -> &Llm {
    s.llm.get_or_init(|| Llm::new(s.home.clone()))
}

/// The jobs of this workspace (`cache/todeck/`), read from disk the first time: jobs that
/// were running when the app ended are `interrupted`.
pub fn jobs(s: &Shared) -> Arc<Jobs> {
    type Reg = Mutex<HashMap<PathBuf, (Weak<AppState>, Arc<Jobs>)>>;
    static REG: OnceLock<Reg> = OnceLock::new();
    let root = s.ws.root.join("cache/todeck");
    let mut reg = REG.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some((w, j)) = reg.get(&root)
        && w.upgrade().is_some_and(|x| Arc::ptr_eq(&x, s))
    {
        return j.clone();
    }
    let j = Jobs::open(root.clone(), Arc::new(stages::PaperDeck::new(Arc::downgrade(s))));
    reg.insert(root, (Arc::downgrade(s), j.clone()));
    j
}

async fn papers(State(s): State<Shared>) -> R {
    let home = s.home.clone();
    let (pc, lr) = tokio::task::spawn_blocking(move || {
        let pc = pc_papers(&home);
        let lr: Vec<Value> = Reader::discover(&home)
            .map(|r| r.list().iter().map(|m| json!({ "sha": m["sha256"], "title": crate::reader::title_of(m), "pdf": r.pdf(m["sha256"].as_str().unwrap_or("")).is_some() })).collect())
            .unwrap_or_default();
        (pc, lr)
    })
    .await
    .map_err(|e| bad(e.to_string()))?;
    Ok(Json(json!({ "pc": pc, "lr": lr })))
}

/// The people a deck's Speaker / Supervisor are picked from (L-Paper's, id and name only)
/// and the last choice.
async fn people_list(State(s): State<Shared>) -> R {
    let real = s.real_kb.load(std::sync::atomic::Ordering::Relaxed);
    let (home, root) = (s.home.clone(), s.ws.root.clone());
    let v = tokio::task::spawn_blocking(move || {
        let list = people::load(people::file(&home, real).as_deref());
        let last = people::last(&root);
        let known = |id: &Option<String>| id.clone().filter(|id| list.iter().any(|p| &p.id == id));
        json!({ "people": list, "presenter": known(&last.presenter), "supervisor": known(&last.supervisor) })
    })
    .await
    .map_err(|e| bad(e.to_string()))?;
    Ok(Json(v))
}

// ── Jobs over HTTP ───────────────────────────────────────────────────────────

fn err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({ "error": msg.into() }))).into_response()
}

#[derive(Debug, Deserialize)]
pub struct MakeBody {
    pub source: Source,
    #[serde(default)]
    pub length: Option<String>,
    #[serde(default)]
    pub lang: Option<String>,
    /// The speaker notes' language (`zh` | `en`).
    #[serde(default)]
    pub notes: Option<String>,
    /// Target audience (`lab` | `seminar` | `conference` | `defense`).
    #[serde(default)]
    pub audience: Option<String>,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub engine: Option<String>,
    /// Optional explicit model override (`claude:sonnet`, `agy:...`, etc.).
    #[serde(default)]
    pub model: Option<String>,
    /// Ids of `/api/todeck/people` for the cover's Speaker and Supervisor (`""` = nobody;
    /// absent = the last choice).
    #[serde(default)]
    pub presenter: Option<String>,
    #[serde(default)]
    pub supervisor: Option<String>,
    /// `review` (先看大綱) or `direct` (直接產生): answers `{job}` at once. Without it the old
    /// one-shot behaviour: a direct job, answered when it is done.
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub direct: Option<bool>,
    /// Optional presentation brief (string or array of lines).
    #[serde(default)]
    pub brief: Option<Value>,
    /// Optional target slide count override (for folder-to-deck presentations).
    #[serde(default)]
    pub slide_count: Option<u32>,
    /// Optional deck folder name override.
    #[serde(default)]
    pub name: Option<String>,
    /// Optional pre-built structured `Plan` JSON override for deterministic layout-driven builds.
    #[serde(default)]
    pub plan: Option<Value>,
    /// The research the deck belongs to (`crate::research`).
    #[serde(default)]
    pub research: Option<String>,
}

pub(crate) fn parse_brief(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => s
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect(),
        _ => vec![],
    }
}

pub(crate) fn resolve_engine(engine: Option<String>, model: Option<String>) -> Option<String> {
    if let Some(m) = model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
        if let Some(ok) = crate::llm::deck_engine(Some(m.to_string())) {
            return Some(ok);
        }
        if !m.contains(':') {
            if let Some(eng) = engine.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
                let combined = format!("{eng}:{m}");
                if let Some(ok) = crate::llm::deck_engine(Some(combined)) {
                    return Some(ok);
                }
            }
            let low = m.to_ascii_lowercase();
            let inferred = if low.starts_with("claude-") || matches!(low.as_str(), "opus" | "sonnet" | "haiku") {
                Some(format!("claude:{m}"))
            } else if low.starts_with("gemini-") {
                Some(format!("agy:{m}"))
            } else if low.starts_with("gpt-") || low.starts_with("o3") || low.starts_with("o4") {
                Some(format!("codex:{m}"))
            } else {
                None
            };
            if let Some(ok) = crate::llm::deck_engine(inferred) {
                return Some(ok);
            }
        }
    }
    crate::llm::deck_engine(engine)
}

/// A new job from a request body (the base is checked now).
pub(crate) fn new_job(s: &Shared, b: &MakeBody, direct: bool) -> Result<Arc<Job>, Response> {
    let style = match &b.style {
        Some(st) if !st.is_empty() => st.clone(),
        _ => s.ws.style_ids().into_iter().next().ok_or_else(|| err(StatusCode::BAD_REQUEST, "沒有底版"))?,
    };
    s.ws.style(&style).map_err(|e| crate::ApiError::from(e).into_response())?;
    // a record is read at once: a bad one never becomes a job
    let lab_title = match b.source.kind.as_str() {
        "pc" | "lr" => None,
        "folder" => {
            let p = b.source.path.as_deref().map(str::trim).filter(|p| !p.is_empty()).ok_or_else(|| err(StatusCode::UNPROCESSABLE_ENTITY, "缺少素材資料夾"))?;
            if !std::path::Path::new(p).is_dir() {
                return Err(err(StatusCode::UNPROCESSABLE_ENTITY, format!("找不到資料夾：{p}")));
            }
            None
        }
        "lab" => Some(from_lab(b.source.bundle.as_ref().unwrap_or(&Value::Null)).map_err(|e| err(StatusCode::UNPROCESSABLE_ENTITY, e))?.title),
        _ => return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "不認得的來源")),
    };
    let real = s.real_kb.load(std::sync::atomic::Ordering::Relaxed);
    let list = people::load(people::file(&s.home, real).as_deref());
    let (presenter, supervisor) = people::resolve(&s.ws.root, &list, (b.presenter.as_deref(), b.supervisor.as_deref()));
    let params = Params {
        presenter,
        supervisor,
        source: b.source.clone(),
        length: b.length.clone().unwrap_or_else(|| "standard".into()),
        lang: b.lang.clone().unwrap_or_else(|| "zh".into()),
        notes: b.notes.clone().filter(|n| n == "en" || n == "zh").unwrap_or_else(|| "zh".into()),
        audience: b.audience.clone().filter(|a| matches!(a.as_str(), "lab" | "seminar" | "conference" | "defense")),
        style,
        engine: resolve_engine(b.engine.clone(), b.model.clone()),
        brief: parse_brief(b.brief.as_ref()),
        research: b.research.clone().filter(|r| !r.trim().is_empty()),
        slide_count: b.slide_count.filter(|&n| n >= 3),
        deck_name: b.name.clone().filter(|n| !n.trim().is_empty()),
        plan: b.plan.clone(),
    };
    let title = b
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(String::from)
        .unwrap_or_else(|| match (&b.source.kind[..], &b.source.path) {
            ("pc" | "folder", Some(p)) => std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            _ => lab_title.unwrap_or_default(),
        });
    let params = serde_json::to_value(params).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    jobs(s).create(params, direct, &title).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, format!("無法建立工作：{e}")))
}

/// The job object plus `job` (its id), as `POST /api/todeck` with a mode answers.
pub(crate) fn view_with_id(s: &Shared, job: &Job) -> Value {
    let mut v = jobs(s).view(job);
    v["job"] = job.id.clone().into();
    v
}

async fn create(State(s): State<Shared>, Json(b): Json<MakeBody>) -> Response {
    let direct = b.direct.unwrap_or(false) || b.mode.as_deref() == Some("direct");
    match new_job(&s, &b, direct) {
        Ok(job) => (StatusCode::CREATED, Json(view_with_id(&s, &job))).into_response(),
        Err(r) => r,
    }
}

/// `POST /api/todeck`: with `mode`, a job (`{job, …job object}`); without, the old one-shot
/// call — a direct job, answered with its result once done (or its error).
async fn make(State(s): State<Shared>, Json(b): Json<MakeBody>) -> Response {
    if let Some(mode) = b.mode.clone() {
        return match new_job(&s, &b, mode == "direct") {
            Ok(job) => Json(view_with_id(&s, &job)).into_response(),
            Err(r) => r,
        };
    }
    let job = match new_job(&s, &b, true) {
        Ok(j) => j,
        Err(r) => return r,
    };
    job.settled().await;
    let v = jobs(&s).view(&job);
    match v["state"].as_str() {
        Some(jobs::status::DONE) => Json(v["result"].clone()).into_response(),
        _ => {
            let mut f = v["failure"].clone();
            let code = f["status"].as_u64().and_then(|c| StatusCode::from_u16(c as u16).ok()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            if let Some(o) = f.as_object_mut() {
                o.remove("status");
                o.remove("stage");
            }
            if f.is_null() {
                f = json!({ "error": "沒有完成" });
            }
            (code, Json(f)).into_response()
        }
    }
}

fn find(s: &Shared, id: &str) -> Result<Arc<Job>, Response> {
    if !jobs::valid_id(id) {
        return Err(err(StatusCode::NOT_FOUND, "沒有這個工作"));
    }
    jobs(s).get(id).ok_or_else(|| err(StatusCode::NOT_FOUND, "沒有這個工作"))
}

async fn list(State(s): State<Shared>, Query(q): Query<HashMap<String, String>>) -> Response {
    let unfinished = q.get("unfinished").is_some_and(|v| v == "1" || v == "true");
    let js = jobs(&s);
    let out: Vec<Value> = js
        .list()
        .iter()
        // a running one too: left out, the home showed nothing of a deck being made and it was started twice
        .filter(|j| !unfinished || j.status() != jobs::status::DONE)
        .map(|j| js.view(j))
        .collect();
    Json(json!({ "jobs": out })).into_response()
}

async fn one(State(s): State<Shared>, UrlPath(id): UrlPath<String>) -> Response {
    match find(&s, &id) {
        Ok(j) => Json(jobs(&s).view(&j)).into_response(),
        Err(r) => r,
    }
}

/// Long-poll: answers when the job's `seq` passes `after` (or after 25 s).
async fn events(State(s): State<Shared>, UrlPath(id): UrlPath<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    let job = match find(&s, &id) {
        Ok(j) => j,
        Err(r) => return r,
    };
    let after = q.get("after").or_else(|| q.get("since")).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    job.changed_after(after, Duration::from_secs(25)).await;
    Json(jobs(&s).view(&job)).into_response()
}

async fn stage_output(State(s): State<Shared>, UrlPath((id, stage)): UrlPath<(String, String)>) -> Response {
    let job = match find(&s, &id) {
        Ok(j) => j,
        Err(r) => return r,
    };
    if !stages::STAGES.iter().any(|st| st.id == stage) {
        return err(StatusCode::NOT_FOUND, "沒有這個階段");
    }
    match job.output(&stage) {
        Some(v) => Json(v).into_response(),
        None => err(StatusCode::NOT_FOUND, "這個階段還沒完成"),
    }
}

async fn image(State(s): State<Shared>, UrlPath((id, file)): UrlPath<(String, String)>) -> Response {
    let job = match find(&s, &id) {
        Ok(j) => j,
        Err(r) => return r,
    };
    let ok = !file.is_empty() && !file.starts_with('.') && file.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    let ctype = match file.rsplit('.').next().map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "",
    };
    if !ok || ctype.is_empty() {
        return err(StatusCode::NOT_FOUND, "沒有這張圖");
    }
    match std::fs::read(job.dir.join("img").join(&file)) {
        Ok(b) => ([(header::CONTENT_TYPE, ctype), (header::CACHE_CONTROL, "max-age=3600")], b).into_response(),
        Err(_) => err(StatusCode::NOT_FOUND, "沒有這張圖"),
    }
}

async fn stop(State(s): State<Shared>, UrlPath(id): UrlPath<String>) -> Response {
    let job = match find(&s, &id) {
        Ok(j) => j,
        Err(r) => return r,
    };
    let js = jobs(&s);
    js.stop(&job).await;
    Json(js.view(&job)).into_response()
}

#[derive(Debug, Default, Deserialize)]
struct ResumeBody {
    #[serde(default)]
    engine: Option<String>,
}

async fn resume(State(s): State<Shared>, UrlPath(id): UrlPath<String>, body: Option<Json<ResumeBody>>) -> Response {
    let job = match find(&s, &id) {
        Ok(j) => j,
        Err(r) => return r,
    };
    let js = jobs(&s);
    if job.is_running() {
        return err(StatusCode::CONFLICT, "工作正在進行");
    }
    if let Some(e) = crate::llm::deck_engine(body.and_then(|Json(b)| b.engine)) {
        js.set_params(&job, |p| p["engine"] = e.into());
    }
    js.start(&job);
    Json(js.view(&job)).into_response()
}

async fn review(State(s): State<Shared>, UrlPath(id): UrlPath<String>, body: Option<Json<Value>>) -> Response {
    let job = match find(&s, &id) {
        Ok(j) => j,
        Err(r) => return r,
    };
    let mut b = body.map(|Json(v)| v).unwrap_or(json!({}));
    if !b.is_object() {
        return err(StatusCode::BAD_REQUEST, "要送 JSON 物件");
    }
    if b["skip"] == true || b["skipped"] == true {
        b = json!({ "skipped": true });
    }
    if b.get("outline").is_some_and(|o| !o.is_array()) {
        return err(StatusCode::BAD_REQUEST, "outline 要是陣列");
    }
    let js = jobs(&s);
    if job.is_running() || job.status() != jobs::status::REVIEW {
        return err(StatusCode::CONFLICT, "這個工作沒有在等微調");
    }
    let notes = stages::review_terms(&job, &b, &crate::kbterms::brain(&s)).await;
    if !notes.is_empty() {
        b["notes"] = json!(notes);
    }
    if let Some(aud) = b["answers"]["audience"].as_str().filter(|a| matches!(*a, "lab" | "seminar" | "conference" | "defense")) {
        js.set_params(&job, |p| p["audience"] = aud.into());
    }
    match js.submit(&job, "review", b) {
        Ok(()) => Json(js.view(&job)).into_response(),
        Err(m) => err(StatusCode::CONFLICT, m),
    }
}

#[derive(Debug, Default, Deserialize)]
struct ParamsBody {
    #[serde(default)]
    length: Option<String>,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    audience: Option<String>,
    #[serde(default)]
    style: Option<String>,
    /// 補充: what only the presenter can say, one line each (`stages::norm_brief`).
    #[serde(default)]
    brief: Option<Vec<String>>,
    /// The review rows as the page holds them (`review.outline`'s shape): points the author
    /// edited are carried onto the redone outline where the slide is still there.
    #[serde(default)]
    outline: Option<Vec<Value>>,
}

/// 微調's 語言／長度／底版／補充 while the job waits for the author: 語言, 長度 or a changed 補充
/// redo the outline (the job runs again and comes back to the review); 底版 only changes what
/// the slides are made with.
async fn change_params(State(s): State<Shared>, UrlPath(id): UrlPath<String>, Json(b): Json<ParamsBody>) -> Response {
    let job = match find(&s, &id) {
        Ok(j) => j,
        Err(r) => return r,
    };
    let js = jobs(&s);
    if job.is_running() || job.status() != jobs::status::REVIEW {
        return err(StatusCode::CONFLICT, "這個工作沒有在等微調");
    }
    if b.length.as_deref().is_some_and(|l| !matches!(l, "short" | "standard" | "long"))
        || b.lang.as_deref().is_some_and(|l| !matches!(l, "zh" | "en"))
        || b.notes.as_deref().is_some_and(|l| !matches!(l, "zh" | "en"))
        || b.audience.as_deref().is_some_and(|a| !matches!(a, "" | "lab" | "seminar" | "conference" | "defense"))
    {
        return err(StatusCode::BAD_REQUEST, "不認得的長度、語言或聽眾");
    }
    if let Some(st) = &b.style
        && let Err(e) = s.ws.style(st)
    {
        return crate::ApiError::from(e).into_response();
    }
    let brief = match b.brief.as_deref().map(stages::norm_brief).transpose() {
        Ok(x) => x,
        Err(m) => return err(StatusCode::BAD_REQUEST, m),
    };
    let p = job.meta().params;
    let changed = |k: &str, v: &Option<String>| v.as_deref().is_some_and(|v| p[k].as_str().unwrap_or("") != v);
    let old_brief: Vec<String> = serde_json::from_value(p["brief"].clone()).unwrap_or_default();
    let redo = changed("length", &b.length) || changed("lang", &b.lang) || changed("audience", &b.audience) || brief.as_ref().is_some_and(|x| *x != old_brief);
    js.set_params(&job, |p| {
        for (k, v) in [("length", &b.length), ("lang", &b.lang), ("notes", &b.notes), ("style", &b.style)] {
            if let Some(v) = v {
                p[k] = v.clone().into();
            }
        }
        if let Some(a) = &b.audience {
            p["audience"] = if a.is_empty() { Value::Null } else { a.clone().into() };
        }
        if let Some(x) = &brief {
            p["brief"] = json!(x);
        }
    });
    if redo {
        if let Err(e) = stages::keep_points(&job, b.outline.as_deref()) {
            return err(StatusCode::INTERNAL_SERVER_ERROR, format!("無法保留改過的重點：{e}"));
        }
        if let Err(m) = js.redo_from(&job, "outline") {
            return err(StatusCode::CONFLICT, m);
        }
    }
    Json(js.view(&job)).into_response()
}

async fn remove(State(s): State<Shared>, UrlPath(id): UrlPath<String>) -> Response {
    let job = match find(&s, &id) {
        Ok(j) => j,
        Err(r) => return r,
    };
    match jobs(&s).delete(&job) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(m) => err(StatusCode::CONFLICT, m),
    }
}

impl From<String> for crate::ApiError {
    fn from(e: String) -> Self {
        crate::ApiError(StatusCode::UNPROCESSABLE_ENTITY, e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn typed_references_are_dropped() {
        assert_eq!(strip_typed_refs("As shown in Fig. 3, the model wins"), "As shown in, the model wins");
        assert_eq!(strip_typed_refs("Results (Table 2) are better"), "Results are better");
        assert_eq!(strip_typed_refs("Minimise Eq. (1) jointly"), "Minimise jointly");
        assert_eq!(strip_typed_refs("A figure of merit"), "A figure of merit");
    }

    #[test]
    fn macros_expand_until_stable() {
        let m: BTreeMap<String, String> = [("\\vx".to_string(), "\\mathbf{x}".to_string()), ("\\loss".to_string(), "\\mathcal{L}(\\vx)".to_string())].into();
        assert_eq!(expand_macros("\\loss = \\vxy + \\vx", &m), "\\mathcal{L}(\\mathbf{x}) = \\vxy + \\mathbf{x}");
    }

    /// L-Reader's equations of a paper bound twice (synthetic): one copy each, the
    /// number as label, the page box kept; an equation without LaTeX left out.
    #[test]
    fn lorereader_equations_once_with_numbers() {
        let v = json!({ "equations": [
            { "id": "eq:1", "latex": "\\mathcal{L} = \\frac{1}{2} a", "label": "(1)", "number": "1", "page": 3, "bbox": [0.2, 0.7, 0.7, 0.86] },
            { "id": "eq:2", "latex": "x'_{p} = R(x)", "number": "2", "page": 4, "bbox": [0.3, 0.2, 0.6, 0.3] },
            { "id": "eq:5", "label": "(5)", "page": 4, "bbox": [1.0, 1.0, 0.0, 0.0] },
            { "id": "eq:1-2", "latex": "\\mathcal{L} = \\frac{1}{2}  a", "label": "(1)", "page": 28 },
            { "id": "eq:2", "latex": "x'_{p} = R(x)", "label": "(2)", "page": 29 }
        ], "entries": [
            { "latex": "r", "meaning_en": "a predefined hyperparameter", "grade": "certain", "resolved_by": "author" },
            { "latex": "\\mathcal{P}_{\\mathrm{real}}", "meaning": "真實影像的分布", "meaning_en": "the distribution of real images", "grade": "defined", "resolved_by": "claude" },
            { "latex": "D", "meaning_en": "something a rule found", "grade": "defined", "resolved_by": "program", "evidence": [{ "by": "program", "quote": "Let $Q$ and $D$ denote something." }] },
            { "latex": "N" }
        ] });
        let eqs = lr_equations(&v);
        let got: Vec<(&str, Option<&str>, Option<u32>)> = eqs.iter().map(|e| (e.id.as_str(), e.label.as_deref(), e.page)).collect();
        assert_eq!(got, [("eq:1", Some("(1)"), Some(3)), ("eq:2", Some("(2)"), Some(4))]);
        assert_eq!(eqs[0].bbox, Some([0.2, 0.7, 0.7, 0.86]));
        assert!(eqs.iter().all(|e| e.read == "text" && e.usable()));
        let notes = lr_symbol_notes(&v);
        assert_eq!(notes.len(), 2, "a row without a meaning is no note; a meaning only the program found is a candidate, not a note");
        assert_eq!(lr_symbol_candidates(&v), [SymbolCandidate { latex: "D".into(), meaning: "something a rule found".into(), quote: "Let $Q$ and $D$ denote something.".into() }]);
        // older saved jobs: [latex, meaning] pairs
        let old: Vec<SymbolNote> = serde_json::from_value(json!([["r", "a radius"], ["x", "輸入影像"]])).unwrap();
        assert_eq!((old[0].meaning_en.as_deref(), old[1].meaning.as_deref()), (Some("a radius"), Some("輸入影像")));
    }

    /// The notes under an equation: only symbols that occur in it (not a letter of a
    /// subscript name), each once, in the deck's language, an English-only meaning as
    /// `$r$：…` (never `為a`).
    #[test]
    fn symbol_notes_only_for_symbols_in_the_equation() {
        let notes = vec![
            SymbolNote { latex: "r".into(), meaning: None, meaning_en: Some("a predefined hyperparameter".into()) },
            SymbolNote { latex: "\\mathcal{P}_{\\mathrm{real}}".into(), meaning: Some("真實影像的分布".into()), meaning_en: Some("the distribution of real images".into()) },
            SymbolNote { latex: "\\boldsymbol{x}_{\\boldsymbol{p}}".into(), meaning: None, meaning_en: Some("an image patch".into()) },
            SymbolNote { latex: "\\boldsymbol{x}_{\\boldsymbol{p}}".into(), meaning: None, meaning_en: Some("an image patch".into()) },
        ];
        let e1 = "\\mathcal{L}_{\\mathrm{reco}} = \\mathbb{E}_{\\boldsymbol{x}_{\\boldsymbol{p}}\\sim\\mathcal{P}_{\\mathrm{real}}}[\\|\\boldsymbol{x}_{\\boldsymbol{p}} - \\boldsymbol{x}'_{\\boldsymbol{p}}\\|_{2}]";
        let mut used = equation_keys(e1);
        // the old reading, italic letters in the subscript: still no `r`
        used.extend(equation_keys("\\mathcal{L}_{reco} = \\lambda_{reco} a"));
        assert!(!used.contains("r"), "{used:?}");
        assert_eq!(symbol_notes(&notes, &used, "zh"), ["$\\mathcal{P}_{\\mathrm{real}}$ 為真實影像的分布", "$\\boldsymbol{x}_{\\boldsymbol{p}}$：an image patch"]);
        assert_eq!(symbol_notes(&notes, &used, "en"), ["where $\\mathcal{P}_{\\mathrm{real}}$ denotes the distribution of real images", "where $\\boldsymbol{x}_{\\boldsymbol{p}}$ denotes an image patch"]);
        assert!(symbol_notes(&notes, &equation_keys("r = 2 s"), "zh").contains(&"$r$：a predefined hyperparameter".to_string()));
    }

    #[test]
    fn captions_keep_whole_sentences_and_math() {
        let c = "Illustration of the pipeline. The classifier, $C_{\\mathrm{enc}}$, a SOTA model, takes the full-size image as input. The model consists of a generator $G_{p}$ and more words here.";
        assert_eq!(caption_clip(c, 140), "Illustration of the pipeline. The classifier, $C_{\\mathrm{enc}}$, a SOTA model, takes the full-size image as input.");
        assert_eq!(caption_clip("A very long first sentence with $x_{1}$ and $C_{\\mathrm{enc}}$ in it", 40), "A very long first sentence with $x_{1}$…");
        assert_eq!(caption_clip("Short.", 140), "Short.");
        assert_eq!(math_plain("C_{\\mathrm{enc}}"), "C_enc");
        assert_eq!(math_plain("\\tilde{x} \\sim P_{\\alpha}"), "x ∼ P_α");
    }

    #[test]
    fn jpeg_size_reads_sof() {
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0, 0, 0xFF, 0xC0, 0x00, 0x11, 8, 0x00, 0x20, 0x00, 0x40, 3];
        b.extend([0u8; 16]);
        assert_eq!(jpeg_size(&b), Some((64, 32)));
    }

    #[test]
    fn short_refs() {
        let f: BTreeMap<String, String> = [("author", "Ellrin, A. and Daidai, B. and Third, C."), ("title", "A {Synthetic} Study"), ("journal", "Journal of Tests"), ("year", "2025")].into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(source::short_ref(&f, ""), "Ellrin et al., A Synthetic Study, Journal of Tests, 2025");
    }

    #[test]
    fn resolve_engine_infers_provider_prefix_for_bare_model_ids() {
        assert_eq!(resolve_engine(None, Some("claude-sonnet-4-6".into())).as_deref(), Some("claude:claude-sonnet-4-6"));
        assert_eq!(resolve_engine(None, Some("gemini-2.5-pro".into())).as_deref(), Some("agy:gemini-2.5-pro"));
        assert_eq!(resolve_engine(None, Some("gpt-5".into())).as_deref(), Some("codex:gpt-5"));
        assert_eq!(resolve_engine(None, Some("o4-mini".into())).as_deref(), Some("codex:o4-mini"));
        assert_eq!(resolve_engine(Some("claude".into()), Some("opus".into())).as_deref(), Some("claude:opus"));
        assert_eq!(resolve_engine(None, Some("agy:gemini-3-flash".into())).as_deref(), Some("agy:gemini-3-flash"));
    }

    #[test]
    fn review_edits_the_plan() {
        let m = Material {
            title: "T".into(),
            figures: vec![Fig { id: "fig1".into(), ..Default::default() }, Fig { id: "fig2".into(), ..Default::default() }],
            tables: vec![Fig { id: "tab1".into(), ..Default::default() }],
            ..Default::default()
        };
        let ps = |role: &str, title: &str| PlanSlide { role: role.into(), title: title.into(), ..Default::default() };
        let mut overview = ps("overview", "Big picture");
        overview.figure = "fig1".into();
        let mut results = ps("results", "Results");
        results.table = "tab1".into();
        results.takeaway = "Ours wins".into();
        let plan = Plan { slides: vec![ps("cover", "T"), overview, results, ps("opinion", "Some opinions"), ps("thanks", "Thanks")], ..Default::default() };
        let rv = json!({
            "outline": [
                { "id": "s1", "kind": "cover", "title": "T", "figs": [], "point": "" },
                { "id": "s3", "kind": "results", "title": "Main results", "figs": ["tab1", "fig2"], "point": "Ours wins by far" },
                { "id": "s2", "kind": "overview", "title": "Big picture", "figs": ["fig1"], "point": "" },
                { "id": "s4", "kind": "opinion", "title": "Some opinions", "figs": [], "point": "" },
                { "id": "s5", "kind": "thanks", "title": "Thanks", "figs": [], "point": "" }
            ],
            "answers": { "mainFig": "fig2", "opinion": false }
        });
        let out = apply_review(plan.clone(), &rv, &m);
        let roles: Vec<&str> = out.slides.iter().map(|s| s.role.as_str()).collect();
        assert_eq!(roles, ["cover", "results", "overview", "thanks"]);
        assert_eq!(out.slides[1].title, "Main results");
        assert_eq!(out.slides[1].takeaway, "Ours wins by far");
        assert_eq!((out.slides[1].figure.as_str(), out.slides[1].table.as_str()), ("fig2", "tab1"));
        assert_eq!(out.slides[2].figure, "fig2", "主架構圖 answer");
        assert_eq!(apply_review(plan.clone(), &json!({ "skipped": true }), &m).slides.len(), 5);
    }
}
