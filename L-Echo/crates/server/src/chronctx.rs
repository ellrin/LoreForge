//! L-Chron's data from L-Echo, directly through the shared crate `lore-chron` (the app's front end is
//! separate from its data: nothing here needs L-Chron to run, nothing goes through its HTTP, there is
//! no inbox). 「記到 Chron」 / 「加里程碑」, the bell and today's numbers for the conversation.
//!
//! | method | path | what |
//! |---|---|---|
//! | POST | /api/chron/quick | `{ text, project?, kind? }` → `{ via: chron, preview, project_name?, link }` (`ops::quick_ask` → task `le-chron-quick` → `quick_parse`; nothing written). No model answering = 503 `{ error, keep: true }`: the page keeps the sentence |
//! | POST | /api/chron/commit | `{ preview, project? }` (the author may have edited it) → `{ via: chron, entry?, milestone?, project, project_name?, link, message }` (`Store::lock` + `ops::apply_preview`) |
//! | GET | /api/chron/today | `{ date, entries, bell, rows: [{ project, project_name, milestone, title, pct, due?, kind: due\|behind, link }], items: [≤ 10 lines] }` computed locally with `today::summary` |
//!
//! Data folder: `Home::seed_app("LoreChron")`; index: `lore_chron::today::cache_dir()/index.sqlite`
//! (only changed files are read). Tests pin the cache folder and the date with [`Chron::pin`].

use std::path::PathBuf;
use std::sync::RwLock;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use chrono::NaiveDate;
use lore_chron::index::Index;
use lore_chron::lore::{LoreRead, LocalLore, NoLore};
use lore_chron::store::Store;
use lore_chron::today::{Today, TodayRow};
use lore_llm::{LlmRequest, Message};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::chat::clip;

/// L-Chron's folder under `private/`.
pub const APP: &str = "LoreChron";
/// The model call of 記到 Chron / 加里程碑 (`tasks.toml`).
pub const TASK_QUICK: &str = "le-chron-quick";
/// Lines of today's data given to the model.
pub const TODAY_ITEMS: usize = 10;
/// What he is told when no model could answer (his sentence stays in the input).
pub const MODEL_DOWN: &str = "模型現在不能用，這句話沒有記下";

/// Where the index lives, what day it is, and whether the other apps' Lore is read (the real app).
#[derive(Debug, Clone, Default)]
pub struct Pins {
    pub cache: Option<PathBuf>,
    pub today: Option<NaiveDate>,
    pub system: bool,
}

#[derive(Debug, Default)]
pub struct Chron {
    pins: RwLock<Pins>,
}

impl Chron {
    /// The real app: the shared cache folder and the Lore of the other apps.
    pub fn use_system(&self) {
        self.pins.write().unwrap_or_else(|e| e.into_inner()).system = true;
    }

    /// Tests: the index in `cache`, today = `today`.
    pub fn pin(&self, cache: PathBuf, today: NaiveDate) {
        let mut p = self.pins.write().unwrap_or_else(|e| e.into_inner());
        p.cache = Some(cache);
        p.today = Some(today);
    }

    fn ctx(&self, home: &lore_home::Home) -> Ctx {
        Ctx { home: home.clone(), pins: self.pins.read().unwrap_or_else(|e| e.into_inner()).clone() }
    }
}

/// What a blocking job needs (owned, so it can leave the async task).
#[derive(Clone)]
struct Ctx {
    home: lore_home::Home,
    pins: Pins,
}

impl Ctx {
    fn today(&self) -> NaiveDate {
        self.pins.today.unwrap_or_else(|| chrono::Local::now().date_naive())
    }

    fn store(&self) -> Result<(Store, PathBuf), String> {
        let dir = match self.home.seed_app(APP) {
            Ok(Some(d)) => d,
            Ok(None) => return Err("沒有 LoreForge 的 private 資料夾".into()),
            Err(e) => return Err(format!("L-Chron 的資料夾打不開：{e}")),
        };
        let store = Store::open(&dir).map_err(|e| format!("L-Chron 的資料夾打不開：{e}"))?;
        Ok((store, dir))
    }

    /// The index; `None` when it cannot be opened (the ask then uses the project order).
    fn index(&self, data: &std::path::Path) -> Option<Index> {
        let dir = self.pins.cache.clone().or_else(|| if self.pins.system { lore_chron::today::cache_dir() } else { None }).unwrap_or_else(|| data.join(".cache"));
        Index::open(&dir.join("index.sqlite")).ok()
    }

    fn lore(&self) -> Box<dyn LoreRead> {
        if self.pins.system { Box::new(LocalLore::discover(Some(self.home.clone()))) } else { Box::new(NoLore) }
    }
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/chron/quick", post(quick_post))
        .route("/api/chron/commit", post(commit_post))
        .route("/api/chron/today", get(today_get))
}

fn bad(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

fn link_of(pid: &str) -> String {
    format!("lore-ch://project/{pid}")
}

// ── quick: the sentence → a preview ──

/// The sentence sent to the model: 「加里程碑」 says what the author wants, the sentence decides the deadline.
fn prepared(kind: Option<&str>, text: &str) -> String {
    let t = text.trim();
    if kind == Some("milestone") && !t.contains("里程碑") { format!("加里程碑：{t}") } else { t.to_string() }
}

fn model_down() -> Response {
    (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": MODEL_DOWN, "keep": true }))).into_response()
}

fn unreadable() -> Response {
    (StatusCode::BAD_GATEWAY, Json(json!({ "error": "模型的回答看不懂，這句話沒有記下", "keep": true }))).into_response()
}

/// Ask the model (task `le-chron-quick`) and parse its answer. `Err` = the response to show.
pub async fn ask_model(s: &Shared, ask: &lore_chron::llm::QuickAsk) -> Result<lore_chron::Preview, Response> {
    let prompt = lore_chron::llm::quick_prompt(ask);
    let Ok(route) = s.llm.route(TASK_QUICK, None).await else { return Err(model_down()) };
    let Some(schema) = prompt.schema.clone() else { return Err(unreadable()) };
    let req = route.apply(LlmRequest::chat(prompt.system.clone(), vec![Message::user(prompt.user.clone())]).temperature(0.2).json(schema));
    let text = match lore_llm::complete_json(route.provider.as_ref(), &req).await {
        Ok(v) => v.to_string(),
        Err(lore_llm::LlmError::Parse(..) | lore_llm::LlmError::Truncated(_)) => return Err(unreadable()),
        Err(_) => return Err(model_down()),
    };
    let mut p = lore_chron::llm::quick_parse(&text, ask).map_err(|_| unreadable())?;
    p.from = "le".into();
    Ok(p)
}

/// Sentence → preview card data. Nothing is written.
pub async fn run_quick(s: &Shared, text: &str, project: Option<&str>, kind: Option<&str>) -> Response {
    let text = prepared(kind, text);
    if text.is_empty() {
        return bad(StatusCode::BAD_REQUEST, "要說要記什麼");
    }
    let ctx = s.chron.ctx(&s.home);
    let (t, p) = (text.clone(), project.filter(|p| !p.is_empty()).map(str::to_string));
    let ask = tokio::task::spawn_blocking(move || {
        let (store, dir) = ctx.store()?;
        let index = ctx.index(&dir);
        lore_chron::ops::quick_ask(&store, index.as_ref(), &t, p.as_deref(), ctx.today()).map_err(|e| format!("L-Chron 的資料讀不了：{e}"))
    })
    .await;
    let ask = match ask {
        Ok(Ok(a)) => a,
        Ok(Err(e)) => return bad(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(_) => return bad(StatusCode::INTERNAL_SERVER_ERROR, "L-Chron 的資料讀不了"),
    };
    let preview = match ask_model(s, &ask).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    let name = ask.projects.iter().find(|p| p.0 == preview.project).map(|p| p.1.clone());
    let pv = serde_json::to_value(&preview).unwrap_or(Value::Null);
    Json(json!({ "via": "chron", "preview": pv, "project_name": name, "link": link_of(&preview.project) })).into_response()
}

#[derive(Debug, Deserialize)]
struct QuickBody {
    #[serde(default)]
    text: String,
    project: Option<String>,
    kind: Option<String>,
}

async fn quick_post(State(s): State<Shared>, body: Option<Json<QuickBody>>) -> Response {
    let Some(Json(b)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { text }") };
    if b.text.chars().count() > 4000 {
        return bad(StatusCode::BAD_REQUEST, "太長了");
    }
    run_quick(&s, &b.text, b.project.as_deref(), b.kind.as_deref()).await
}

#[derive(Debug, Deserialize)]
struct CommitBody {
    preview: Value,
    project: Option<String>,
}

async fn commit_post(State(s): State<Shared>, body: Option<Json<CommitBody>>) -> Response {
    let Some(Json(b)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { preview }") };
    let preview: lore_chron::Preview = match serde_json::from_value(b.preview) {
        Ok(p) => p,
        Err(e) => return bad(StatusCode::BAD_REQUEST, format!("預覽的內容不對：{e}")),
    };
    let ctx = s.chron.ctx(&s.home);
    let project = b.project.filter(|p| !p.is_empty());
    let done = tokio::task::spawn_blocking(move || -> Result<(lore_chron::ops::Applied, Option<String>), (StatusCode, String)> {
        let (store, _) = ctx.store().map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
        let _lock = store.lock(2000).map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, "L-Chron 的資料現在被占用，沒有寫入，再試一次".to_string()))?;
        let lore = ctx.lore();
        let applied = lore_chron::ops::apply_preview(&store, project.as_deref(), &preview, lore.as_ref(), ctx.today()).map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, format!("沒有寫入：{e}")))?;
        let name = store.project(&applied.project).ok().map(|p| p.name);
        Ok((applied, name))
    })
    .await;
    match done {
        Ok(Ok((a, name))) => {
            let what = if a.milestone.is_some() { "里程碑" } else { "紀錄" };
            let message = match &name {
                Some(n) => format!("已記到〈{n}〉的{what}"),
                None => format!("已記到 L-Chron 的{what}"),
            };
            Json(json!({ "via": "chron", "entry": a.entry, "milestone": a.milestone, "project": a.project, "project_name": name, "link": link_of(&a.project), "message": message })).into_response()
        }
        Ok(Err((st, e))) => bad(st, e),
        Err(_) => bad(StatusCode::INTERNAL_SERVER_ERROR, "沒有寫入"),
    }
}

// ── today's numbers: the bell and the chat context ──

/// Due ∪ behind, each milestone once (one that is both is labelled `due`).
fn listed(t: &Today) -> impl Iterator<Item = (&'static str, &TodayRow)> {
    t.due.iter().map(|r| ("due", r)).chain(t.behind.iter().filter(|r| !t.due.iter().any(|d| d.row.milestone == r.row.milestone)).map(|r| ("behind", r)))
}

/// The bell's list.
pub fn bell_json(t: &Today) -> Value {
    let rows: Vec<Value> = listed(t).map(|(kind, r)| json!({ "project": r.project, "project_name": r.project_name, "milestone": r.row.milestone, "title": r.row.title, "pct": r.row.value.pct, "due": r.row.value.due, "kind": kind, "link": link_of(&r.project) })).collect();
    json!({ "date": t.date, "entries": t.entries, "bell": t.bell(), "rows": rows, "items": today_lines(t) })
}

/// At most [`TODAY_ITEMS`] short lines.
pub fn today_lines(t: &Today) -> Vec<String> {
    let mut out = vec![format!("今天已記 {} 筆", t.entries)];
    out.extend(listed(t).map(|(kind, r)| {
        let due = r.row.value.due.map(|d| format!("，期限 {d}")).unwrap_or_default();
        format!("{}：{} · {}，{:.0}%{due}", if kind == "due" { "快到期" } else { "落後" }, clip(&r.project_name, 30), clip(r.row.title.trim(), 60), r.row.value.pct)
    }));
    out.truncate(TODAY_ITEMS);
    out
}

/// `today::summary` over the data folder (blocking).
fn summary(ctx: &Ctx) -> Option<Today> {
    let (store, _) = ctx.store().ok()?;
    let lore = ctx.lore();
    lore_chron::today::summary(&store, lore.as_ref(), ctx.today()).ok()
}

async fn today_of(s: &Shared) -> Option<Today> {
    let ctx = s.chron.ctx(&s.home);
    tokio::task::spawn_blocking(move || summary(&ctx)).await.ok().flatten()
}

/// Is the author asking about progress, today or deadlines?
pub fn wants_today(text: &str) -> bool {
    let t = text.to_lowercase();
    ["進度", "今天", "今日", "期限", "到期", "截止", "里程碑", "落後", "deadline", "progress", "due today", "milestone"].iter().any(|k| t.contains(k))
}

/// The note for the prompt (empty when there is nothing).
pub fn today_note(lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    format!("使用者的 L-Chron（進度紀錄）今天的狀況：\n{}\n如果他在問進度、今天或期限，照這些回答，不要編造清單以外的專案或數字；不是在問就不用提。", lines.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n"))
}

/// The prompt note for a turn about `text` (empty: the turn is not about it, or the data cannot be read).
pub async fn context_for(s: &Shared, text: &str) -> String {
    if !wants_today(text) {
        return String::new();
    }
    match today_of(s).await {
        Some(t) => today_note(&today_lines(&t)),
        None => String::new(),
    }
}

/// Today's note whatever the sentence says (a turn that offers to open L-Chron answers from it first).
pub async fn today_context(s: &Shared) -> String {
    match today_of(s).await {
        Some(t) => today_note(&today_lines(&t)),
        None => String::new(),
    }
}

/// The projects that are not archived, `(id, name)`: read on this machine, for [`crate::open`].
pub async fn projects(s: &Shared) -> Vec<(String, String)> {
    let ctx = s.chron.ctx(&s.home);
    tokio::task::spawn_blocking(move || {
        let Ok((store, _)) = ctx.store() else { return vec![] };
        store.projects().unwrap_or_default().into_iter().filter(|p| !p.archived).map(|p| (p.id.to_string(), p.name)).collect()
    })
    .await
    .unwrap_or_default()
}

async fn today_get(State(s): State<Shared>) -> Response {
    match today_of(&s).await {
        Some(t) => Json(bell_json(&t)).into_response(),
        None => Json(json!({ "bell": 0, "rows": [], "items": [], "entries": 0 })).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_chron::rows::ProgressRow;
    use lore_chron::ProgressValue;

    pub(crate) fn trow(i: usize, pct: f64) -> TodayRow {
        TodayRow {
            project: format!("p_{}", i % 3),
            project_name: format!("專案 {}", i % 3),
            row: ProgressRow { milestone: format!("m_{i}"), title: format!("里程碑 {i}"), parent: None, value: ProgressValue { pct, detail: String::new(), state: None, due: NaiveDate::from_ymd_opt(2026, 12, 31), known: true } },
        }
    }

    fn today_of_rows(due: Vec<TodayRow>, behind: Vec<TodayRow>) -> Today {
        Today { date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(), entries: 3, due, behind }
    }

    #[test]
    fn today_context_capped() {
        let rows: Vec<TodayRow> = (0..30).map(|i| trow(i, 50.0)).collect();
        let t = today_of_rows(rows.clone(), rows);
        let lines = today_lines(&t);
        assert_eq!(lines.len(), TODAY_ITEMS);
        assert_eq!(lines[0], "今天已記 3 筆");
        assert!(lines[1].starts_with("快到期：專案 0 · 里程碑 0，50%，期限 2026-12-31"), "{}", lines[1]);
        assert!(today_note(&lines).contains("- 今天已記 3 筆"));
        assert_eq!(today_note(&[]), "");
        assert!(wants_today("我的進度怎麼樣") && wants_today("今天有什麼") && !wants_today("傅立葉轉換是什麼"));
    }

    #[test]
    fn bell_route_counts_due_and_behind() {
        // m_0 is both due and behind; m_1 only due; m_2 only behind
        let t = today_of_rows(vec![trow(0, 10.0), trow(1, 20.0)], vec![trow(0, 10.0), trow(2, 30.0)]);
        let v = bell_json(&t);
        assert_eq!(v["bell"], 3);
        let rows = v["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["kind"], "due");
        assert_eq!(rows[2]["kind"], "behind");
        assert_eq!(rows[0]["link"], "lore-ch://project/p_0");
        assert_eq!(rows[1]["pct"], 20.0);
        assert_eq!(rows[0]["due"], "2026-12-31");
        assert_eq!(bell_json(&today_of_rows(vec![], vec![]))["bell"], 0);
    }
}
