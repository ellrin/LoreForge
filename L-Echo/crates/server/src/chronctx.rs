//! L-Chron (the author's progress log) from L-Echo: 「記到 Chron」 and 「加里程碑」, the nudge L-Chron
//! pushes, and today's numbers for the conversation. Contract: `../docs/l-chron-api.md`,
//! `../docs/l-chron.md` §8.1/§12. L-Echo does not link L-Chron's crates: the JSON is handled as
//! `Value`, and the one file it writes ([`InboxItem`]) is a minimal copy of the contract.
//!
//! | method | path | what |
//! |---|---|---|
//! | POST | /api/chron/intent | `{ text }` → `{ kind: log\|milestone\|null, text }` (the sentence without the 「記到 Chron」 lead) |
//! | POST | /api/chron/quick | `{ text, project?, kind? }` → `{ via: chron, preview, project_name?, link }` (L-Chron's `POST /api/quick`, from `le`, nothing written) or, L-Chron not running, `{ via: inbox, id, message }` (the §inbox file; L-Chron is never started) |
//! | POST | /api/chron/commit | `{ preview, project? }` (the author may have edited it) → `{ via: chron, entry?, milestone?, project, project_name?, link, message }` |
//! | GET | /api/chron/today | `{ running, today?: {...}, items: [≤ 10 lines] }` |
//! | POST | /api/lore/nudge | `{ app, text, link? }` → `{ ok, id }`; 400 unknown app, empty or over 300 characters text, a link `lore_engines::link_allowed` refuses |
//! | GET/DELETE | /api/lore/nudge | the pending nudge `{ nudge: { id, app, text, link? } \| null }` (expired after 30 minutes) / drop it |
//! | POST | /api/lore/nudge/answer | `{ text }` → the author's answer to the pending nudge; from `ch` it goes through `quick` (with the project of the nudge's link) → as `quick` plus `nudge: true`; another app's nudge → `{ handled: false }` |
//!
//! Only one nudge is pending (the newest wins). Nothing here calls a model: L-Chron parses.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use kb_core::{Clock, SystemClock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;
use crate::chat::clip;

/// L-Chron's folder under `private/` (the inbox lives in it).
pub const APP: &str = "LoreChron";
/// Short ids a nudge may come from.
const NUDGE_APPS: &[&str] = &["ch", "pc", "sc", "lr", "kb", "ls"];
/// A nudge is a question: this long at most.
pub const NUDGE_CHARS: usize = 300;
/// A nudge nobody answered is dropped after this (seconds).
pub const NUDGE_TTL: u64 = 30 * 60;
/// Lines of today's data given to the model.
pub const TODAY_ITEMS: usize = 10;
/// What the author says when the inbox took it.
pub const INBOX_MESSAGE: &str = "記下了，下次打開 L-Chron 確認";

/// `inbox/<id>.json`, exactly the contract of `docs/l-chron-api.md` (id `i_…`, `at` RFC 3339 local,
/// `text`, `project?`, `from` = `le`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InboxItem {
    pub id: String,
    pub at: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub from: String,
}

/// The pending nudge.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Nudge {
    pub id: String,
    pub app: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(skip)]
    pub at: u64,
}

#[derive(Debug, Default)]
pub struct Chron {
    system: AtomicBool,
    /// `Some(url)` = exactly this server (`None` inside = not running); tests.
    pin: RwLock<Option<Option<String>>>,
    nudge: Mutex<Option<Nudge>>,
}

/// L-Chron's port in ports.json (`ch`).
pub fn ch_port() -> Option<u16> {
    lore_home::ports::live().get("ch").copied()
}

/// [`ch_port`] in another ports file (tests).
pub fn ch_port_at(file: &Path) -> Option<u16> {
    lore_home::ports::live_at(file).get("ch").copied()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Chron {
    pub fn use_system(&self) {
        self.system.store(true, Ordering::Relaxed);
    }

    /// Tests: L-Chron at `url` (`None` = not running).
    pub fn pin(&self, url: Option<String>) {
        *self.pin.write().unwrap_or_else(|e| e.into_inner()) = Some(url);
    }

    /// L-Chron's address while it runs.
    pub fn base(&self) -> Option<String> {
        if let Some(p) = self.pin.read().unwrap_or_else(|e| e.into_inner()).clone() {
            return p;
        }
        if !self.system.load(Ordering::Relaxed) {
            return None;
        }
        ch_port().map(|p| format!("http://127.0.0.1:{p}"))
    }

    /// Keep `n` as the pending nudge (the older one is gone).
    pub fn put_nudge(&self, n: Nudge) {
        *self.nudge.lock().unwrap_or_else(|e| e.into_inner()) = Some(n);
    }

    /// The pending nudge at time `now` (unix seconds); an expired one is dropped.
    pub fn nudge_at(&self, now: u64) -> Option<Nudge> {
        let mut g = self.nudge.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_some_and(|n| now.saturating_sub(n.at) >= NUDGE_TTL) {
            *g = None;
        }
        g.clone()
    }

    /// Take the pending nudge away (answered or dropped).
    pub fn take_nudge_at(&self, now: u64) -> Option<Nudge> {
        let n = self.nudge_at(now);
        *self.nudge.lock().unwrap_or_else(|e| e.into_inner()) = None;
        n
    }
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/chron/intent", post(intent_post))
        .route("/api/chron/quick", post(quick_post))
        .route("/api/chron/commit", post(commit_post))
        .route("/api/chron/today", get(today_get))
        .route("/api/lore/nudge", post(nudge_post).get(nudge_get).delete(nudge_delete))
        .route("/api/lore/nudge/answer", post(nudge_answer))
}

fn bad(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

fn client(secs: u64) -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(secs)).no_proxy().build().unwrap_or_default()
}

// ── what the author said ──

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Log,
    Milestone,
}

/// 「記到 Chron：…」 / 「加里程碑：…」 at the start of a sentence (zh/en): the kind and the rest.
pub fn intent(text: &str) -> Option<(Kind, String)> {
    let t = text.trim();
    let lower = t.to_lowercase();
    const LOG: &[&str] = &["記到 chron", "記到chron", "記進 chron", "記進chron", "記錄到 chron", "log to chron", "log in chron", "chron log"];
    const MS: &[&str] = &["加個里程碑", "加一個里程碑", "加里程碑", "新增里程碑", "新增一個里程碑", "add a milestone", "add milestone"];
    let strip = |lead: &str| -> String {
        let rest = t.chars().skip(lead.chars().count()).collect::<String>();
        rest.trim_start_matches([':', '：', ',', '，', '、', ' ', '　']).trim().to_string()
    };
    for l in LOG {
        if lower.starts_with(l) {
            return Some((Kind::Log, strip(l)));
        }
    }
    for l in MS {
        if lower.starts_with(l) {
            return Some((Kind::Milestone, strip(l)));
        }
    }
    None
}

/// 好／對 …: the author confirms what is on screen.
pub fn is_yes(text: &str) -> bool {
    let t = text.trim().trim_end_matches(['。', '.', '!', '！', ' ']).to_lowercase();
    ["好", "好的", "對", "對的", "可以", "確定", "存", "存下", "ok", "okay", "yes", "yeah"].contains(&t.as_str())
}

async fn intent_post(body: Option<Json<Value>>) -> Response {
    let text = body.as_ref().and_then(|b| b["text"].as_str()).unwrap_or("");
    match intent(text) {
        Some((k, rest)) => Json(json!({ "kind": if k == Kind::Log { "log" } else { "milestone" }, "text": rest })).into_response(),
        None => Json(json!({ "kind": null, "text": text })).into_response(),
    }
}

// ── the inbox (L-Chron closed) ──

/// `private/LoreChron/inbox/` of this home.
pub fn inbox_dir(home: &lore_home::Home) -> Option<PathBuf> {
    home.app_dir(APP).map(|d| d.join("inbox"))
}

/// Write `inbox/<id>.json` (temp file in the same folder, then rename); nothing else is written.
/// Returns the item.
pub fn write_inbox(dir: &Path, text: &str, project: Option<&str>, at: &str) -> Result<InboxItem, String> {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let item = InboxItem { id: format!("i_{}", kb_core::id::ulid(ms)), at: at.to_string(), text: text.to_string(), project: project.map(str::to_string).filter(|p| !p.trim().is_empty()), from: "le".into() };
    std::fs::create_dir_all(dir).map_err(|e| format!("收件匣建不起來：{e}"))?;
    let tmp = dir.join(format!(".{}.json.tmp", item.id));
    let fin = dir.join(format!("{}.json", item.id));
    let json = serde_json::to_vec_pretty(&item).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, json).map_err(|e| format!("收件匣寫不進去：{e}"))?;
    std::fs::rename(&tmp, &fin).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("收件匣寫不進去：{e}")
    })?;
    Ok(item)
}

// ── L-Chron's API ──

/// An answer of L-Chron: status and JSON.
pub struct Reply {
    pub status: StatusCode,
    pub body: Value,
}

async fn call(method: &str, url: &str, body: Option<&Value>, secs: u64) -> Result<Reply, reqwest::Error> {
    let c = client(secs);
    let r = if method == "GET" { c.get(url).send().await? } else { c.post(url).json(body.unwrap_or(&Value::Null)).send().await? };
    let status = StatusCode::from_u16(r.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let body = r.json::<Value>().await.unwrap_or(Value::Null);
    Ok(Reply { status, body })
}

/// `POST /api/quick` from `le`: the preview (nothing written).
pub async fn quick(base: &str, text: &str, project: Option<&str>) -> Result<Reply, reqwest::Error> {
    let mut b = json!({ "text": text, "from": "le" });
    if let Some(p) = project.filter(|p| !p.is_empty()) {
        b["project"] = json!(p);
    }
    call("POST", &format!("{base}/api/quick"), Some(&b), 60).await
}

/// `POST /api/quick/commit`: write what the author confirmed.
pub async fn commit(base: &str, preview: &Value, project: Option<&str>) -> Result<Reply, reqwest::Error> {
    let mut b = json!({ "preview": preview });
    if let Some(p) = project.filter(|p| !p.is_empty()) {
        b["project"] = json!(p);
    }
    call("POST", &format!("{base}/api/quick/commit"), Some(&b), 30).await
}

/// `GET /api/today`.
pub async fn today(base: &str) -> Option<Value> {
    let r = call("GET", &format!("{base}/api/today"), None, 3).await.ok()?;
    r.status.is_success().then_some(r.body)
}

/// A project's name (best effort), for the preview's header.
async fn project_name(base: &str, pid: &str) -> Option<String> {
    let r = call("GET", &format!("{base}/api/projects/{pid}"), None, 3).await.ok()?;
    r.status.is_success().then(|| r.body["project"]["name"].as_str().map(str::to_string)).flatten()
}

fn link_of(pid: &str) -> String {
    format!("lore-ch://project/{pid}")
}

fn now_rfc3339() -> String {
    SystemClock.now().to_rfc3339()
}

/// The sentence sent to L-Chron: 「加里程碑」 says what the author wants, the sentence decides the deadline.
fn prepared(kind: Option<&str>, text: &str) -> String {
    let t = text.trim();
    if kind == Some("milestone") && !t.contains("里程碑") { format!("加里程碑：{t}") } else { t.to_string() }
}

/// `quick` or the inbox. `Err` = the response to show.
pub async fn run_quick(s: &Shared, text: &str, project: Option<&str>, kind: Option<&str>) -> Response {
    let text = prepared(kind, text);
    if text.is_empty() {
        return bad(StatusCode::BAD_REQUEST, "要說要記什麼");
    }
    if let Some(base) = s.chron.base() {
        match quick(&base, &text, project).await {
            Ok(r) if r.status.is_success() => {
                let pid = r.body["project"].as_str().unwrap_or_default().to_string();
                let name = if pid.is_empty() { None } else { project_name(&base, &pid).await };
                return Json(json!({ "via": "chron", "preview": r.body, "project_name": name, "link": link_of(&pid) })).into_response();
            }
            // L-Chron answered and refused: shown as it is (no second copy in the inbox)
            Ok(r) => return (r.status, Json(json!({ "error": r.body["error"].as_str().unwrap_or("L-Chron 沒有接受") }))).into_response(),
            // it was in ports.json but does not answer: the same as closed
            Err(_) => {}
        }
    }
    let Some(dir) = inbox_dir(&s.home) else { return bad(StatusCode::SERVICE_UNAVAILABLE, "沒有 LoreForge 的 private 資料夾，無法記下") };
    match write_inbox(&dir, &text, project, &now_rfc3339()) {
        Ok(i) => Json(json!({ "via": "inbox", "id": i.id, "message": INBOX_MESSAGE })).into_response(),
        Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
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
    let Some(base) = s.chron.base() else { return bad(StatusCode::SERVICE_UNAVAILABLE, "L-Chron 沒有開，沒有寫入") };
    let pid = b.project.clone().filter(|p| !p.is_empty()).or_else(|| b.preview["project"].as_str().map(str::to_string)).unwrap_or_default();
    match commit(&base, &b.preview, b.project.as_deref()).await {
        Ok(r) if r.status.is_success() => {
            let name = project_name(&base, &pid).await;
            let what = if r.body.get("milestone").is_some_and(|m| !m.is_null()) { "里程碑" } else { "紀錄" };
            let message = match &name {
                Some(n) => format!("已記到〈{n}〉的{what}"),
                None => format!("已記到 L-Chron 的{what}"),
            };
            Json(json!({ "via": "chron", "entry": r.body.get("entry"), "milestone": r.body.get("milestone"), "project": pid, "project_name": name, "link": link_of(&pid), "message": message })).into_response()
        }
        Ok(r) => {
            let mut v = json!({ "error": r.body["error"].as_str().unwrap_or("L-Chron 沒有寫入") });
            if let Some(i) = r.body.get("issues") {
                v["issues"] = i.clone();
            }
            (r.status, Json(v)).into_response()
        }
        Err(e) => bad(StatusCode::BAD_GATEWAY, format!("L-Chron 沒有回應：{e}")),
    }
}

// ── today's numbers ──

fn rows(v: &Value, label: &str, out: &mut Vec<String>) {
    for r in v.as_array().into_iter().flatten() {
        let title = r["title"].as_str().unwrap_or("").trim();
        if title.is_empty() {
            continue;
        }
        let pct = r["value"]["pct"].as_f64().map(|p| format!("，{:.0}%", p)).unwrap_or_default();
        let due = r["value"]["due"].as_str().map(|d| format!("，期限 {d}")).unwrap_or_default();
        out.push(format!("{label}：{}{pct}{due}", clip(title, 60)));
    }
}

/// At most [`TODAY_ITEMS`] short lines from `GET /api/today`'s body.
pub fn today_lines(v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(n) = v["entries"].as_u64() {
        out.push(format!("今天已記 {n} 筆"));
    }
    rows(&v["due"], "快到期", &mut out);
    rows(&v["behind"], "落後", &mut out);
    for r in v["reminders"].as_array().into_iter().flatten() {
        if let Some(t) = r["text"].as_str().filter(|t| !t.trim().is_empty()) {
            out.push(format!("提醒：{}", clip(t, 60)));
        }
    }
    if let Some(n) = v["pending"].as_u64().filter(|n| *n > 0) {
        out.push(format!("{n} 筆等你在 L-Chron 確認"));
    }
    out.truncate(TODAY_ITEMS);
    out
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

/// The prompt note for a turn about `text` (empty: L-Chron is not running or the turn is not about it).
pub async fn context_for(s: &Shared, text: &str) -> String {
    if !wants_today(text) {
        return String::new();
    }
    let Some(base) = s.chron.base() else { return String::new() };
    match today(&base).await {
        Some(v) => today_note(&today_lines(&v)),
        None => String::new(),
    }
}

async fn today_get(State(s): State<Shared>) -> Response {
    let Some(base) = s.chron.base() else { return Json(json!({ "running": false, "items": [] })).into_response() };
    match today(&base).await {
        Some(v) => Json(json!({ "running": true, "today": v, "items": today_lines(&v) })).into_response(),
        None => Json(json!({ "running": false, "items": [] })).into_response(),
    }
}

// ── the nudge ──

#[derive(Debug, Deserialize)]
struct NudgeBody {
    #[serde(default)]
    app: String,
    #[serde(default)]
    text: String,
    link: Option<String>,
}

async fn nudge_post(State(s): State<Shared>, body: Option<Json<NudgeBody>>) -> Response {
    let Some(Json(b)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { app, text, link }") };
    if !NUDGE_APPS.contains(&b.app.as_str()) {
        return bad(StatusCode::BAD_REQUEST, "不認得這個 app");
    }
    let text = b.text.trim();
    if text.is_empty() {
        return bad(StatusCode::BAD_REQUEST, "沒有內容");
    }
    if text.chars().count() > NUDGE_CHARS {
        return bad(StatusCode::BAD_REQUEST, format!("內容太長（最多 {NUDGE_CHARS} 字）"));
    }
    let link = b.link.map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
    if let Some(l) = &link
        && !lore_engines::link_allowed(l)
    {
        return bad(StatusCode::BAD_REQUEST, "連結不能用");
    }
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let n = Nudge { id: format!("n_{}", kb_core::id::ulid(ms)), app: b.app, text: text.to_string(), link, at: now_secs() };
    let id = n.id.clone();
    s.chron.put_nudge(n);
    Json(json!({ "ok": true, "id": id })).into_response()
}

async fn nudge_get(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "nudge": s.chron.nudge_at(now_secs()) }))
}

async fn nudge_delete(State(s): State<Shared>) -> Json<Value> {
    s.chron.take_nudge_at(now_secs());
    Json(json!({ "ok": true }))
}

/// The project id in a `lore-ch://project/<pid>…` link.
fn project_of(link: &str) -> Option<String> {
    let rest = link.strip_prefix("lore-ch://project/")?;
    let pid: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    (!pid.is_empty()).then_some(pid)
}

async fn nudge_answer(State(s): State<Shared>, body: Option<Json<Value>>) -> Response {
    let text = body.as_ref().and_then(|b| b["text"].as_str()).unwrap_or("").trim().to_string();
    if text.is_empty() {
        return bad(StatusCode::BAD_REQUEST, "沒有內容");
    }
    let Some(n) = s.chron.take_nudge_at(now_secs()) else { return Json(json!({ "handled": false })).into_response() };
    if n.app != "ch" {
        return Json(json!({ "handled": false, "app": n.app })).into_response();
    }
    let project = n.link.as_deref().and_then(project_of);
    let res = run_quick(&s, &text, project.as_deref(), None).await;
    if !res.status().is_success() {
        return res;
    }
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap_or_default();
    let mut v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    v["nudge"] = json!(true);
    v["handled"] = json!(true);
    Json(v).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intents() {
        assert_eq!(intent("記到 Chron：今天讀了 20 頁"), Some((Kind::Log, "今天讀了 20 頁".into())));
        assert_eq!(intent("記到chron 跑步 5 公里"), Some((Kind::Log, "跑步 5 公里".into())));
        assert_eq!(intent("加里程碑，12 月底前寫完第三章"), Some((Kind::Milestone, "12 月底前寫完第三章".into())));
        assert_eq!(intent("加個里程碑：讀完這本書"), Some((Kind::Milestone, "讀完這本書".into())));
        assert_eq!(intent("今天天氣如何"), None);
        assert!(is_yes("好。") && is_yes("對") && !is_yes("好像不對"));
    }

    fn nudge(text: &str, at: u64) -> Nudge {
        Nudge { id: "n_x".into(), app: "ch".into(), text: text.into(), link: None, at }
    }

    #[test]
    fn nudge_expires_and_newest_wins() {
        let c = Chron::default();
        c.put_nudge(nudge("舊的", 1000));
        c.put_nudge(nudge("新的", 1100));
        assert_eq!(c.nudge_at(1200).unwrap().text, "新的", "only one, the newest");
        assert!(c.nudge_at(1100 + NUDGE_TTL - 1).is_some());
        assert!(c.nudge_at(1100 + NUDGE_TTL).is_none(), "expired after 30 minutes");
        assert!(c.take_nudge_at(1100 + NUDGE_TTL + 5).is_none(), "and gone for good");
        c.put_nudge(nudge("再一個", 5000));
        assert_eq!(c.take_nudge_at(5001).unwrap().text, "再一個");
        assert!(c.nudge_at(5002).is_none(), "taking removes it");
    }

    #[test]
    fn today_context_capped() {
        let rows: Vec<Value> = (0..30).map(|i| json!({ "milestone": format!("m_{i}"), "title": format!("里程碑 {i}"), "parent": null, "value": { "pct": 50.0, "due": "2026-12-31", "known": true } })).collect();
        let v = json!({ "date": "2026-12-02", "entries": 3, "due": rows, "behind": rows, "reminders": [{ "project": "p_1", "text": "x" }], "pending": 2 });
        let lines = today_lines(&v);
        assert_eq!(lines.len(), TODAY_ITEMS);
        assert_eq!(lines[0], "今天已記 3 筆");
        assert!(lines[1].starts_with("快到期：里程碑 0，50%，期限 2026-12-31"), "{}", lines[1]);
        assert!(today_note(&lines).contains("- 今天已記 3 筆"));
        assert_eq!(today_note(&[]), "");
        assert!(wants_today("我的進度怎麼樣") && wants_today("今天有什麼") && !wants_today("傅立葉轉換是什麼"));
    }

    #[test]
    fn inbox_item_is_atomic_and_matches_the_contract() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("inbox");
        let i = write_inbox(&dir, "跑步 5 公里", Some("健身"), "2026-12-02T09:00:00+08:00").unwrap();
        assert!(i.id.starts_with("i_") && i.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && i.id.len() <= 40);
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        assert_eq!(names, vec![format!("{}.json", i.id)], "no temp file left");
        let v: Value = serde_json::from_slice(&std::fs::read(dir.join(&names[0])).unwrap()).unwrap();
        assert_eq!(v, json!({ "id": i.id, "at": "2026-12-02T09:00:00+08:00", "text": "跑步 5 公里", "project": "健身", "from": "le" }));
    }
}
