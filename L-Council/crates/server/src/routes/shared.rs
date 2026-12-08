//! The routes every LoreForge app has: theme and fonts, the 模型 tab (`/api/engines*`), the
//! permissions of the voice, and the long poll of a job. Owned by the main line.

use crate::api::{ApiError, Q, Res};
use crate::{AppState, Shared, llm};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const NO_CACHE: &str = "no-cache";

pub async fn prefs_css(State(s): State<Shared>) -> impl IntoResponse {
    let css = s.home.as_ref().map(|h| h.prefs().fonts.css()).unwrap_or_default();
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)], css)
}

pub async fn prefs_js(State(s): State<Shared>) -> impl IntoResponse {
    let theme = s.home.as_ref().and_then(|h| h.theme());
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)], format!("window.LORE_PREFS = {};\n", json!({ "theme": theme })))
}

pub async fn theme_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)], lore_home::theme::CSS)
}

pub async fn theme_js(State(s): State<Shared>) -> impl IntoResponse {
    // without a LoreForge folder there is no shared choice, but the page still needs the script
    // (the theme picker, the default theme, the walk server's pictures)
    let body = s.home.as_ref().map(lore_home::theme::script).unwrap_or_else(|| lore_home::theme::JS.to_string());
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)], body)
}

pub async fn theme_get(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "theme": s.home.as_ref().and_then(|h| h.theme()) }))
}

pub async fn theme_put(State(s): State<Shared>, Json(b): Json<Value>) -> Res<Json<Value>> {
    let home = s.home.as_ref().ok_or_else(|| ApiError::unavailable("找不到 LoreForge 資料夾"))?;
    let t = home.set_theme(b["theme"].as_str().unwrap_or_default()).map_err(|e| ApiError::bad(e.to_string()))?;
    Ok(Json(json!({ "theme": t })))
}

/// The shell's 模型 tab (`GET/PUT /api/engines`) and `POST /api/links/open` (lore-engines).
pub fn engines(s: &AppState) -> lore_engines::Engines {
    let home = s.home.clone().unwrap_or_default();
    let e = lore_engines::Engines::new(home, llm::SERVICE, crate::TASKS);
    if s.isolated {
        let mut e = e.isolated();
        e.install_routing = false;
        return e;
    }
    e
}

/// The microphone and speech recognition (`/api/permissions*`), asked once when the window opens.
pub fn permissions(s: &AppState) -> lore_shell::permissions::Permissions {
    use lore_shell::permissions::{Permission, Permissions};
    let p = Permissions::new(&[Permission::Microphone, Permission::Speech]).with(Arc::new(s.voice.clone()));
    if s.isolated { p.isolated() } else { p }
}

#[derive(Deserialize)]
pub struct JobQ {
    wait: Option<u64>,
    /// The `seq` of the last answer: return when the job moved past it.
    after: Option<u64>,
}

/// Longest long poll.
pub const MAX_WAIT_S: u64 = 25;

/// `GET /api/jobs/{id}?wait=&after=`: the job object of lore-jobs, when it changed after `after`
/// (default: as it is when the request comes), when it is settled, or after `wait` seconds.
pub async fn job(State(s): State<Shared>, Path(id): Path<String>, Q(q): Q<JobQ>) -> Res<Json<Value>> {
    let missing = || ApiError::not_found(format!("找不到這個工作：{id}"));
    if !lore_jobs::valid_id(&id) {
        return Err(missing());
    }
    let job = s.jobs.get(&id).ok_or_else(missing)?;
    let seq = q.after.unwrap_or_else(|| job.seq());
    if matches!(job.status().as_str(), lore_jobs::status::RUNNING | lore_jobs::status::REVIEW) {
        job.changed_after(seq, Duration::from_secs(q.wait.unwrap_or(0).min(MAX_WAIT_S))).await;
    }
    Ok(Json(s.jobs.view(&job)))
}

/// `POST /api/jobs/{id}/resume`: 繼續 a reading that stopped or failed, from the first stage that
/// is not done. A job that is running is left alone. Answers the job object.
pub async fn job_resume(State(s): State<Shared>, Path(id): Path<String>) -> Res<Json<Value>> {
    let missing = || ApiError::not_found(format!("找不到這個工作：{id}"));
    if !lore_jobs::valid_id(&id) {
        return Err(missing());
    }
    let job = s.jobs.get(&id).ok_or_else(missing)?;
    s.jobs.start(&job);
    Ok(Json(s.jobs.view(&job)))
}

/// `POST /api/echo/chat`: proxies a compact side-chat turn to the local L-Echo server so the user
/// can invoke L-Echo's existing capabilities (L-Brain cards, L-Chron timeline, L-Paper notes,
/// opening Lore apps) directly from the mini popover rising above Echo's orb.
pub async fn echo_chat(State(s): State<Shared>, Json(mut body): Json<Value>) -> Res<Json<Value>> {
    if s.isolated {
        return Err(ApiError::unavailable("目前為離線／測試模式，未連接 L-Echo。"));
    }
    let port = lore_home::ports::live()
        .get("le")
        .copied()
        .or_else(|| lore_home::ports::ensure("le", None).ok())
        .ok_or_else(|| ApiError::unavailable("連不上 L-Echo，請先打開 L-Echo。"))?;
    let meeting_id = body.as_object_mut().and_then(|obj| obj.remove("meeting_id")).and_then(|v| v.as_str().map(String::from));
    let mut wants_share = false;
    let mut wants_file = false;
    if let Some(obj) = body.as_object_mut() {
        obj.entry("character".to_string()).or_insert_with(|| Value::String("echo".into()));
        if let Some(msgs) = obj.get("messages").and_then(Value::as_array)
            && let Some(last_user) = msgs.iter().rev().find(|m| m.get("role").and_then(Value::as_str) == Some("user"))
            && let Some(t) = last_user.get("text").and_then(Value::as_str)
        {
            wants_share = ["分享", "傳給", "給大家", "給會議", "給與會", "給其他人", "給專家", "給全場"].iter().any(|k| t.contains(k));
            wants_file = ["檔案", "下載", "pdf", "PDF", "這篇", "論文", "文件"].iter().any(|k| t.contains(k));
        }
        // Inject L-Council assistant framing + meeting/latest-file context so Echo executes directly
        // for AI agent seats instead of arguing or asking rhetorical questions.
        if let Some(mid) = meeting_id.as_deref().filter(|id| lc_core::text::valid_id(id))
            && let Ok(meeting) = s.cx.store.meeting(mid)
            && let Some(msgs) = obj.get_mut("messages").and_then(Value::as_array_mut)
            && let Some(first_user) = msgs.iter_mut().find(|m| m.get("role").and_then(Value::as_str) == Some("user"))
            && let Some(orig) = first_user.get("text").and_then(Value::as_str).map(String::from)
        {
            let mut prefix = format!(
                "【L-Council 會議助理模式】你是這場 L-Council 會議的一員，負責直接幫作者整理資料並傳遞給桌上的 AI 專家席位（背後靈），不是在對人類聽眾演講。\n\
                 規則：\n\
                 1. 直接執行作者要求，一次輸出完整、高密度的結構化整理（實驗設計、量測方法、跨時段對應方式、關鍵數據），禁止反問作者「你想強調哪一塊」、禁止說教或嫌範圍太廣。\n\
                 2. 你有權限直接把整理好的內容傳給全場與會人員（系統會附上確認按鈕讓作者一鍵送出），所以不要問「你手邊有資料嗎」或拒絕傳遞，直接整理好交出來即可。\n\
                 會議議題：{}\n",
                meeting.purpose.trim()
            );
            if let Some(last_file) = meeting.contents.last() {
                if let Ok(full) = crate::contents::text(&s.cache, last_file) {
                    let snippet: String = full.trim().chars().take(6000).collect();
                    prefix.push_str(&format!("目前會議最新加入的檔案《{}》內容節錄：\n{}\n", last_file.title, snippet));
                }
            }
            first_user["text"] = Value::String(format!("{prefix}\n作者說：{orig}"));
        }
    }
    let http = lore_research::ReqwestHttp::new("LoreForge-L-Council", Duration::from_secs(90));
    let url = format!("http://127.0.0.1:{port}/api/chat");
    let req = lore_research::Request::post_json(url, &body);
    let res = lore_research::Http::send(&http, req).await.map_err(|_| ApiError::unavailable("連不上 L-Echo，請確認它還開著。"))?;
    let text = String::from_utf8_lossy(&res.body).into_owned();
    if res.status >= 400 {
        let msg = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["error"].as_str().map(String::from))
            .unwrap_or_else(|| format!("L-Echo 回覆錯誤（{}）", res.status));
        return Err(ApiError::unavailable(msg));
    }
    // Parse L-Echo's SSE stream into a compact JSON reply `{ reply, open?, opened? }`
    let mut reply = String::new();
    let mut open: Option<Value> = None;
    let mut opened: Option<Value> = None;
    let mut cur_event = String::new();
    for line in text.lines() {
        if let Some(ev) = line.strip_prefix("event:") {
            cur_event = ev.trim().to_string();
        } else if let Some(data) = line.strip_prefix("data:") {
            let payload = data.trim();
            if let Ok(v) = serde_json::from_str::<Value>(payload) {
                match cur_event.as_str() {
                    "delta" => {
                        if let Some(t) = v["text"].as_str().or_else(|| v.as_str()) {
                            reply.push_str(t);
                        }
                    }
                    "open" => open = Some(v),
                    "opened" => opened = Some(v),
                    "error" => {
                        let msg = v["error"].as_str().or_else(|| v["message"].as_str()).unwrap_or("L-Echo 發生錯誤");
                        return Err(ApiError::unavailable(msg.to_string()));
                    }
                    _ => {}
                }
            }
        }
    }
    let trimmed = reply.trim().to_string();
    let mut out = serde_json::Map::new();
    out.insert("reply".into(), Value::String(trimmed.clone()));
    if let Some(o) = open {
        out.insert("open".into(), o);
    }
    if let Some(o) = opened {
        out.insert("opened".into(), o);
    }
    if meeting_id.is_some() && wants_share && !trimmed.is_empty() {
        out.insert(
            "share".into(),
            serde_json::json!({
                "kind": if wants_file { "file_or_text" } else { "text" },
                "title": "Echo 整理",
                "text": trimmed,
            }),
        );
    }
    Ok(Json(Value::Object(out)))
}
