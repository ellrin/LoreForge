//! The routes every LoreForge app has: theme and fonts, the 模型 tab (`/api/engines*`), and the
//! focus host that tells L-Echo which project is in front.

use crate::{AppState, Shared, llm};
use axum::Json;
use axum::extract::State;
use axum::http::header;
use axum::response::IntoResponse;
use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, TurnDone};
use serde_json::{Value, json};
use std::sync::Arc;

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
    let body = s.home.as_ref().map(lore_home::theme::script).unwrap_or_default();
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, NO_CACHE)], body)
}

pub async fn theme_get(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "theme": s.home.as_ref().and_then(|h| h.theme()) }))
}

pub async fn theme_put(State(s): State<Shared>, Json(b): Json<Value>) -> Result<Json<Value>, crate::api::ApiError> {
    let home = s.home.as_ref().ok_or_else(|| crate::api::ApiError::unavailable("找不到 LoreForge 資料夾"))?;
    let t = home.set_theme(b["theme"].as_str().unwrap_or_default()).map_err(|e| crate::api::ApiError::bad(e.to_string()))?;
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

/// What L-Echo knows about L-Chron: the page reports `doc = lore-ch://project/<pid>` and a
/// title through the focus route; L-Chron offers no talk functions of its own yet.
pub struct ChronHost;

impl ChronHost {
    pub fn new() -> Arc<ChronHost> {
        Arc::new(ChronHost)
    }
}

impl Host for ChronHost {
    fn functions(&self, _doc: &str, _state: &Value) -> Vec<Function> {
        vec![]
    }
    fn brief(&self, _req: BriefRequest) -> Fut<Brief> {
        Box::pin(async { Err((404, "L-Chron 目前沒有可以和 L-Echo 談的功能".to_string())) })
    }
    fn turn(&self, _done: TurnDone) -> Fut<()> {
        Box::pin(async { Ok(()) })
    }
}
