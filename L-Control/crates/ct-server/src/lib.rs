//! ct-server — L-Control: the settings of every Lore app in one place (localhost only, `ct` in ports.json).
//!
//! It writes what the apps read, through the same code (`lore_engines`, `lore_home`), and has no settings file
//! of its own: an app of an older version follows a choice made here.
//! - `/api/engines*` (lore-engines): the connections, the four levels, one model per step, for all apps' steps.
//! - `GET /api/apps`: which app has which steps ([`steps`]).
//! - `GET /api/backup`, `POST /api/backup/{id}` ([`backup`]).
//! - `GET|PUT /api/echo`: L-Echo's own settings, asked of the running L-Echo.
//! - `/theme.js`, `/api/theme`: the shared colours.

pub mod backup;
pub mod focus;
pub mod steps;

use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use lore_home::Home;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub const APP_ID: &str = "ct";
pub const SERVICE: &str = "LoreControl";
pub const DEFAULT_PORT: u16 = 7950;

pub struct App {
    pub home: Home,
    pub web: PathBuf,
    /// Tests: no keychain, no CLI, no network, no other app.
    pub isolated: bool,
    pub gh: backup::Gh,
}
type Shared = Arc<App>;

fn bad(m: impl std::fmt::Display) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "error": m.to_string() }))).into_response()
}
fn text(mime: &'static str, body: impl IntoResponse) -> Response {
    ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-cache")], body).into_response()
}
const JS: &str = "text/javascript; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";

pub fn router(s: Shared) -> Router {
    let mut e = lore_engines::Engines::new(s.home.clone(), SERVICE, "");
    e.tasks = steps::table();
    if s.isolated {
        e = e.isolated();
        e.install_routing = false;
    }
    let web = tower::ServiceBuilder::new()
        .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, HeaderValue::from_static("no-cache")))
        .service(tower_http::services::ServeDir::new(&s.web).append_index_html_on_directories(true));
    let mut r = Router::new()
        .route("/api/apps", get(|| async { Json(steps::list()) }))
        .route("/api/apps/{id}/open", post(app_open))
        .route("/api/backup", get(backup_get))
        .route("/api/backup/login", post(backup_login))
        .route("/api/backup/login/page", post(login_page))
        .route("/api/backup/{id}", post(backup_run).put(backup_bind))
        .route("/api/echo", get(echo_get).put(echo_put))
        .route("/prefs.css", get(|State(s): State<Shared>| async move { text(CSS, s.home.prefs().fonts.css()) }))
        .route("/theme.css", get(|| async { text(CSS, lore_home::theme::CSS) }))
        .route("/theme.js", get(|State(s): State<Shared>| async move { text(JS, lore_home::theme::script(&s.home)) }))
        .route("/api/theme", get(|State(s): State<Shared>| async move { Json(json!({ "theme": s.home.theme() })) }).put(theme_put));
    for (path, mime, body) in lore_shell::FILES {
        r = r.route(path, get(move || async move { text(mime, *body) }));
    }
    let mut fx = lore_shell::focus::Focus::new(APP_ID, "L-Control").with_host(focus::ControlHost::new(s.clone()));
    if s.isolated {
        fx = fx.with_echo(Arc::new(|| None));
    }
    r.merge(lore_engines::router(e)).merge(lore_shell::focus::router(fx)).with_state(s).fallback_service(web)
}

pub async fn bind(s: Shared, port: u16) -> std::io::Result<(std::net::SocketAddr, impl Future<Output = std::io::Result<()>>)> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    if !s.isolated {
        lore_home::ports::register(APP_ID, addr.port());
    }
    let app = router(s);
    Ok((addr, async move { axum::serve(listener, lore_shell::guard::this_machine_only(app)).await }))
}

async fn theme_put(State(s): State<Shared>, Json(b): Json<Value>) -> Response {
    match s.home.set_theme(b["theme"].as_str().unwrap_or_default()) {
        Ok(t) => Json(json!({ "theme": t })).into_response(),
        Err(e) => bad(e),
    }
}

async fn backup_get(State(s): State<Shared>) -> Json<Value> {
    let who = async { if s.isolated { vec![] } else { s.gh.accounts().await } };
    let (accounts, repos) = tokio::join!(who, backup::list(&s.home));
    Json(json!({ "accounts": accounts, "repos": repos }))
}

/// In its own task: a page closed in the middle must not stop git between commit and push.
async fn finish(work: impl Future<Output = Result<Value, String>> + Send + 'static) -> Response {
    match tokio::spawn(work).await {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => bad(e),
        Err(e) => bad(e),
    }
}

async fn backup_run(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    finish(async move { backup::run(&s.home, &s.gh, &id).await }).await
}

async fn backup_bind(State(s): State<Shared>, Path(id): Path<String>, Json(b): Json<Value>) -> Response {
    let of = |k: &str| b[k].as_str().unwrap_or_default().to_string();
    let (account, repo) = (of("account"), of("repo"));
    finish(async move { backup::bind(&s.home, &s.gh, &id, &account, &repo).await }).await
}

async fn backup_login(State(s): State<Shared>) -> Response {
    finish(async move { s.gh.login().await }).await
}

/// Open any Lore app by bundle name on macOS (`open -a` works for L-Echo and L-Shelf too, which have no URL scheme),
/// or return its live localhost URL when running from a dev build.
async fn app_open(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    let Some(app) = steps::APPS.iter().find(|a| a.id == id) else { return bad("沒有這個 app") };
    if cfg!(target_os = "macos")
        && !s.isolated
        && std::process::Command::new("/usr/bin/open").args(["-a", app.name]).stdin(std::process::Stdio::null()).status().is_ok_and(|st| st.success())
    {
        return Json(json!({ "ok": true })).into_response();
    }
    let port = if s.isolated { None } else { lore_home::ports::live().get(app.id).copied() };
    match port {
        Some(p) => Json(json!({ "ok": true, "url": format!("http://127.0.0.1:{p}/") })).into_response(),
        None => bad(format!("{} 沒有開", app.name)),
    }
}

/// The page the code is typed on, in the user's browser (the app's own window opens no other site).
async fn login_page() -> Response {
    let ok = cfg!(target_os = "macos") && std::process::Command::new("/usr/bin/open").arg(backup::LOGIN_PAGE).status().is_ok_and(|s| s.success());
    if ok { Json(json!({ "ok": true })).into_response() } else { bad("打不開瀏覽器") }
}

/// L-Echo's answer; its settings stay in L-Echo, so it has to be running.
async fn echo(s: &App, method: reqwest::Method, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let port = if s.isolated { None } else { lore_home::ports::live().get("le").copied() }.ok_or("L-Echo 沒有開")?;
    let mut r = reqwest::Client::new().request(method, format!("http://127.0.0.1:{port}{path}")).timeout(Duration::from_secs(5));
    if let Some(b) = body {
        r = r.json(b);
    }
    let r = r.send().await.map_err(|_| "L-Echo 沒有回應")?;
    let ok = r.status().is_success();
    let v: Value = r.json().await.map_err(|_| "L-Echo 沒有回應")?;
    if ok { Ok(v) } else { Err(v["error"].as_str().unwrap_or("L-Echo 沒有存").to_string()) }
}

async fn echo_get(State(s): State<Shared>) -> Json<Value> {
    let (set, who) = tokio::join!(echo(&s, reqwest::Method::GET, "/api/settings", None), echo(&s, reqwest::Method::GET, "/api/characters", None));
    let (Ok(set), Ok(who)) = (set, who) else { return Json(json!({ "running": false })) };
    let list: Vec<Value> = who["characters"].as_array().into_iter().flatten().map(|c| json!({ "id": c["id"], "name": c["name"] })).collect();
    Json(json!({ "running": true, "read_aloud": set["read_aloud"], "current": who["current"], "characters": list }))
}

/// `{ character }` or `{ read_aloud }`, nothing else of L-Echo's.
async fn echo_put(State(s): State<Shared>, Json(b): Json<Value>) -> Response {
    let mut p = serde_json::Map::new();
    if let Some(c) = b["character"].as_str() {
        p.insert("character".into(), c.into());
    }
    if let Some(r) = b["read_aloud"].as_bool() {
        p.insert("read_aloud".into(), r.into());
    }
    match echo(&s, reqwest::Method::PUT, "/api/settings", Some(&Value::Object(p))).await {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(e) => bad(e),
    }
}

/// The page folder and the private data of a checkout or an installed app.
pub fn app(home: Home, web: PathBuf) -> Shared {
    let mut gh = backup::Gh::default();
    // a walk through the pages with a stand-in for GitHub
    if let (Some(bin), Some(hub)) = (std::env::var_os("LOREFORGE_TEST_GH"), std::env::var_os("LOREFORGE_TEST_HUB")) {
        gh = backup::Gh { bin: bin.into(), git: vec![(format!("url.{}/.insteadOf", hub.to_string_lossy()), "https://github.com/".into())] };
    }
    Arc::new(App { home, web, isolated: false, gh })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    async fn ask(r: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let b = body.map_or(Body::empty(), |b| Body::from(b.to_string()));
        let res = r.clone().oneshot(Request::builder().method(method).uri(uri).header("content-type", "application/json").body(b).unwrap()).await.unwrap();
        let code = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 24).await.unwrap();
        (code, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// The file as the author's apps left it: a choice made here changes its own line, every other line stays,
    /// also a table this version does not know.
    #[tokio::test]
    async fn a_choice_changes_its_own_line_only() {
        let d = tempfile::tempdir().unwrap();
        let home = Home::at(d.path());
        let file = d.path().join("private/shared/engine.toml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let before = "[engine]\nmodel = \"m-1\"\n\n[later]\nx = 1\n\n[local]\nhome = \"/tmp/models\"\nidle_minutes = 5\n\n[overrides]\nflow-assist = \"agy:m-2\"\nle-chat = \"local\"\nnobody-knows = \"claude:opus\"\n\n[tiers]\ndeep = \"agy:m-3\"\nfast = \"agy:m-4\"\n";
        std::fs::write(&file, before).unwrap();
        let read = || std::fs::read_to_string(&file).unwrap().parse::<toml::Table>().unwrap();
        let mut want = read();
        let r = router(Arc::new(App { home: home.clone(), web: d.path().into(), isolated: true, gh: Default::default() }));

        let (c, v) = ask(&r, "GET", "/api/engines", None).await;
        assert_eq!(c, StatusCode::OK);
        assert_eq!(v["tiers"][0]["model"], "agy:m-4");
        assert_eq!(v["overrides"]["flow-assist"], "agy:m-2");
        assert_eq!(read(), want, "looking changes nothing");

        assert_eq!(ask(&r, "PUT", "/api/engines", Some(json!({ "tiers": { "strong": "claude:opus" } }))).await.0, StatusCode::OK);
        want["tiers"].as_table_mut().unwrap().insert("strong".into(), "claude:opus".into());
        assert_eq!(read(), want);
        // a step of any app, and back to its level
        assert_eq!(ask(&r, "PUT", "/api/engines", Some(json!({ "overrides": { "crs-lesson": "claude:sonnet" } }))).await.0, StatusCode::OK);
        assert_eq!(home.engine_settings().overrides["crs-lesson"], "claude:sonnet");
        assert_eq!(ask(&r, "PUT", "/api/engines", Some(json!({ "overrides": { "crs-lesson": "auto" } }))).await.0, StatusCode::OK);
        assert_eq!(read(), want);
        // refused: nothing written
        assert_eq!(ask(&r, "PUT", "/api/engines", Some(json!({ "overrides": { "no-such-step": "local" } }))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(read(), want);
    }

    #[tokio::test]
    async fn the_pages_routes_answer() {
        let d = tempfile::tempdir().unwrap();
        let r = router(Arc::new(App { home: Home::at(d.path()), web: d.path().into(), isolated: true, gh: Default::default() }));
        for u in ["/theme.css", "/theme.js", "/prefs.css", "/shell.js", "/focus.js", "/base.css", "/icons.js", "/api/apps", "/api/backup", "/api/echo", "/api/theme"] {
            assert_eq!(ask(&r, "GET", u, None).await.0, StatusCode::OK, "{u}");
        }
        assert_eq!(ask(&r, "GET", "/api/echo", None).await.1["running"], false);
        assert_eq!(ask(&r, "PUT", "/api/theme", Some(json!({ "theme": "mint" }))).await.1["theme"], "mint");
        assert_eq!(ask(&r, "PUT", "/api/theme", Some(json!({ "theme": "nope" }))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(ask(&r, "POST", "/api/apps/le/open", None).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(ask(&r, "POST", "/api/apps/nope/open", None).await.0, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn focus_and_control_host_are_isolated_and_read_only() {
        let d = tempfile::tempdir().unwrap();
        let home = Home::at(d.path());
        let engine_file = d.path().join("private/shared/engine.toml");
        std::fs::create_dir_all(engine_file.parent().unwrap()).unwrap();
        let initial_engine = "[engine]\nmodel = \"qwen3.5-9b-q8\"\n\n[tiers]\nfast = \"agy:m-fast\"\nstrong = \"claude:opus\"\n\n[overrides]\ncrs-lesson = \"local\"\n";
        std::fs::write(&engine_file, initial_engine).unwrap();
        home.set_theme("mint").unwrap();

        // Create a local-only private folder (no remote) so backup snapshot sees real folder state.
        let kb_dir = d.path().join("private/KnowledgeBase");
        std::fs::create_dir_all(&kb_dir).unwrap();

        let r = router(Arc::new(App { home: home.clone(), web: d.path().into(), isolated: true, gh: Default::default() }));

        // Isolated focus report never probes real L-Echo.
        let (c, v) = ask(&r, "POST", "/api/lore/focus", Some(json!({ "doc": "apps/pc", "title": "L-Paper 設定", "state": { "page": "apps", "app": "pc" } }))).await;
        assert_eq!((c, v), (StatusCode::OK, json!({ "ok": true, "echo": false })));

        // Isolated invoke never launches real L-Echo.
        let (c, _) = ask(&r, "POST", "/api/lore/invoke", Some(json!({ "doc": "backup", "title": "備份", "state": { "page": "backup" }, "launch": true }))).await;
        assert_eq!(c, StatusCode::SERVICE_UNAVAILABLE);

        // Brief for models explains tiers, overrides, and focused app steps without mutating anything.
        let (c, v) = ask(&r, "POST", "/api/lore/brief", Some(json!({
            "function": "models",
            "doc": "apps/crs",
            "state": { "page": "apps", "app": "crs" },
            "question": "為什麼課程生成用本機模型？"
        }))).await;
        assert_eq!(c, StatusCode::OK);
        let brief: lore_shell::focus::Brief = serde_json::from_value(v).unwrap();
        assert!(!brief.draft, "ControlHost must remain read-only");
        assert!(brief.context.contains("agy:m-fast"));
        assert!(brief.context.contains("claude:opus"));
        assert!(brief.context.contains("qwen3.5-9b-q8"));
        assert!(brief.context.contains("L-Course"));
        assert!(brief.context.contains("指定：local"));
        assert_eq!(brief.message, "為什麼課程生成用本機模型？");

        // Brief for backup reports local folder state cleanly.
        let (c, v) = ask(&r, "POST", "/api/lore/brief", Some(json!({
            "function": "backup",
            "doc": "backup",
            "state": { "page": "backup" }
        }))).await;
        assert_eq!(c, StatusCode::OK);
        let brief: lore_shell::focus::Brief = serde_json::from_value(v).unwrap();
        assert!(!brief.draft);
        assert!(brief.context.contains("知識卡（KnowledgeBase）"));
        assert!(brief.context.contains("只在這台電腦"));
        assert!(brief.context.contains("L-Echo"));

        // Unknown function returns 404.
        let (c, _) = ask(&r, "POST", "/api/lore/brief", Some(json!({ "function": "mutate-all" }))).await;
        assert_eq!(c, StatusCode::NOT_FOUND);

        // Turn callback succeeds as a no-op and never mutates engine.toml or theme.
        let (c, v) = ask(&r, "POST", "/api/lore/turn", Some(json!({
            "function": "explain",
            "doc": "apps",
            "question": "目前主題是什麼？",
            "answer": "目前是 mint。",
            "engine": "test"
        }))).await;
        assert_eq!((c, v), (StatusCode::OK, json!({ "ok": true })));
        assert_eq!(std::fs::read_to_string(&engine_file).unwrap(), initial_engine, "ControlHost must never modify engine.toml");
        assert_eq!(home.theme(), Some("mint"), "ControlHost must never modify theme");
    }
}
