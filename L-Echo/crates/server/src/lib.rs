//! le-server: L-Echo's local server (127.0.0.1 only). Serves `web/`, the shared theme and
//! shell, the shared 模型 settings (lore-engines) and the API below. Handlers are plain async
//! fns over [`Shared`]; the desktop app runs this server in-process and listens to
//! [`DesktopEvent`]s (window size, global shortcut) through a [`DesktopHook`].
//!
//! | method | path | what |
//! |---|---|---|
//! | GET | /api/health | `{ ok, app, character, desktop }` |
//! | GET | /theme.css, /theme.js, /prefs.css | the shared theme (lore-home), the author's fonts |
//! | GET/PUT | /api/theme | the theme every app shows (`private/shared/ui.toml`) |
//! | GET | /icons.js, /base.css, /shell.js | the shared shell (lore-shell) |
//! | GET/PUT | /api/engines, GET /api/links/ports, POST /api/links/open | lore-engines (the 模型 tab) |
//! | GET/PUT | /api/window | `{ x?, y?, expanded }`: the bubble's place, panel open or not (`state.toml`) |
//! | GET/PUT | /api/settings | `{ character?, shortcut }` (`settings.toml`) |
//! | GET/POST | /api/characters | GET `{ characters: [{ id, name, voice, language, avatars, full, figure }], current, states, chains }` (`full` = states with a full-body picture; `chains` = fallback order per state); POST `{ name }` = a new character, a copy of the example |
//! | POST | /api/characters/import | a zip (body) → a new character; GET /api/characters/{id}/export = that zip |
//! | GET/PUT | /api/characters/{id} | `{ id, name, persona, voice, voice_rate, language, theme, profile, background_limit }` / `{ name?, persona?, voice?, voice_rate?, theme_loop?, theme_volume?, profile? }` |
//! | GET/PUT/DELETE | /api/characters/{id}/theme | the theme song (GET with byte ranges; PUT = mp3 m4a aac wav ogg opus flac, ≤ 30 MB) |
//! | GET/PUT/DELETE | /api/characters/{id}/{avatar\|full}/{state} | the picture (GET follows the state's fallback chain, `full` then the portrait); PUT = the picture bytes (png, jpg, webp, svg, ≤ 10 MB); DELETE = empty the slot |
//! | POST | /api/chat | `{ messages, character?, engine?, kb?, speak? }` → the reply as server-sent events ([`chat`]) |
//! | POST | /api/kb/recall | `{ id, outcome }` → a review outcome through L-Brain's API while it runs ([`kbctx`]) |
//! | POST | /api/actions/{note,cards}/… | 功能列表: drafts (tasks `le-note`, `le-cards`) and the confirmed saves to L-Paper / L-Brain ([`actions`]) |
//! | POST | /api/actions/know/{figure,edit,propose} | 知識中樞: a figure picture or an instruction drafted as a proposal for L-Brain's hub, and the confirmed post ([`know`]) |
//! | GET/PUT/POST | /api/collect, /api/collect/selection | 收件: spoken or selected English sentences handed to L-Brain's inbox at once; the remembered category and own flag, the targets and the waiting count ([`collect`]) |
//! | POST/GET | /api/find, /api/find/{search,thumb/{id},pick,end} | 搜尋檔案 for another app: find mode ([`find`], `lore_shell::findfile`) |
//! | POST/GET | /api/selection, /api/selection/{end,apply,polish…,lore/card} | text selected in another app: kept in memory, results sent back, the app's 語句潤飾 and 加入知識庫 proxied ([`selection`], `lore_shell::selection`) |
//! | POST/GET | /api/page, /api/page/{end,edit,edit/{id}/{revise,apply,undo,image/{which}}} | one or two pages of a deck from another app: kept in memory, the app's page-edit routes proxied ([`page`], `lore_shell::pageedit`) |
//! | POST/GET | /api/focus, /api/focus/{events,act} | the Lore app in front and its functions ([`focus`], `lore_shell::focus`); a chat turn with `app` talks from that app's brief and hands the finished turn back |
//! | POST/GET | /api/chron/{intent,quick,commit,today} | 記到 Chron / 加里程碑 written straight into L-Chron's files through lore-chron (no L-Chron needed, no inbox), the bell and today's numbers ([`chronctx`]) |
//! | POST | /api/open | `{ app, url? }`: open another Lore app, after the author said yes to L-Echo's question ([`open`]; the question comes with a chat turn, SSE `open`) |
//! | … | /api/voice… | listening and speaking ([`voice`]) |
//! | GET/POST | /api/permissions, /request, /open | microphone, speech, Personal Voice (lore-shell; asked at the desktop app's first launch) |

pub mod actions;
pub mod api;
pub mod characters;
pub mod chat;
pub mod chronctx;
pub mod collect;
pub mod config;
pub mod find;
pub mod fix;
pub mod focus;
pub mod kbctx;
pub mod know;
pub mod llm;
pub mod open;
pub mod page;
pub mod planner;
pub mod research;
mod paper;
pub mod selection;
pub mod shelfctx;
pub mod store;
pub mod tasks;
pub mod voice;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{HeaderValue, Method, header};
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;

pub use config::Config;

/// What the page asked the desktop window to do.
#[derive(Debug, Clone, PartialEq)]
pub enum DesktopEvent {
    /// Open the panel (true) or go back to the bubble (false).
    Expanded(bool),
    /// The page dragged the open window's edge: the new size (already inside the limits).
    Size(f64, f64),
    /// The open window's saved place or size changed from the server ([`focus::seat`]): move it there, without taking the focus.
    Place,
    /// The global shortcut changed ("" = none).
    Shortcut(String),
}

pub type DesktopHook = Arc<dyn Fn(DesktopEvent) + Send + Sync>;

pub struct AppState {
    pub home: lore_home::Home,
    /// `private/LoreEcho` (`None`: no LoreForge folder, nothing is kept).
    pub dir: Option<PathBuf>,
    pub web: PathBuf,
    pub llm: llm::Llm,
    /// The desktop app, when there is one.
    pub hook: Option<DesktopHook>,
    /// The author's L-Brain, read-only ([`kbctx`]).
    pub kb: kbctx::Kb,
    /// Ask the running L-Shelf about the author's files ([`shelfctx`]); only the real app does.
    pub shelf: std::sync::atomic::AtomicBool,
    /// 搜尋檔案 for another app ([`find`]).
    pub find: find::Finder,
    /// Text selected in another app, in memory only ([`selection`]).
    pub selection: selection::Selector,
    /// One or two pages of a deck from another app, in memory only ([`page`]).
    pub page: page::Pager,
    /// The Lore app in front and its functions, in memory only ([`focus`]).
    pub focus: focus::Focuser,
    /// L-Chron: 記到 Chron / 加里程碑, the bell and today's numbers ([`chronctx`]).
    pub chron: chronctx::Chron,
    /// Opening the other Lore apps, and L-Paper's list of papers ([`open`]).
    pub opening: open::Opening,
    /// Multi-step task persistence and execution (`dirs::data_dir()/LoreEcho/tasks/`, [`tasks`]).
    pub tasks: tasks::TaskManager,
    /// L-Paper, for 整理成筆記 / 記下靈感 ([`actions`]).
    pub pc: actions::Pc,
    /// Listening and speaking (lore-voice; unavailable in tests unless a fake is given).
    pub voice: lore_voice::Voice,
    /// One writer of the two settings files at a time.
    pub(crate) write: Mutex<()>,
}

pub type Shared = Arc<AppState>;

impl AppState {
    /// `home`'s `private/LoreEcho`, seeded from `private-example/LoreEcho` the first time.
    pub fn new(home: lore_home::Home, web: PathBuf, llm: llm::Llm, hook: Option<DesktopHook>) -> Shared {
        AppState::with_voice(home, web, llm, hook, lore_voice::Voice::unavailable("這裡沒有語音"))
    }

    /// [`AppState::new`] with a voice (the system's, or a fake in tests).
    pub fn with_voice(home: lore_home::Home, web: PathBuf, llm: llm::Llm, hook: Option<DesktopHook>, voice: lore_voice::Voice) -> Shared {
        let dir = match home.seed_app(config::APP) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("le-server: private/{}: {e}", config::APP);
                None
            }
        };
        Arc::new(AppState { home, dir, web, llm, hook, kb: kbctx::Kb::default(), shelf: std::sync::atomic::AtomicBool::new(false), find: find::Finder::default(), selection: selection::Selector::default(), page: page::Pager::default(), focus: focus::Focuser::default(), pc: actions::Pc::default(), opening: open::Opening::default(), tasks: tasks::TaskManager::default(), chron: chronctx::Chron::default(), voice, write: Mutex::new(()) })
    }

    /// The real engines (`private/LoreEcho/tasks.toml` may override the task's model) and the
    /// system's voice.
    pub fn system(home: lore_home::Home, web: PathBuf, hook: Option<DesktopHook>) -> Shared {
        let user_tasks = home.app_dir(config::APP).map(|d| d.join("tasks.toml"));
        let llm = llm::Llm::new(Some(home.clone()), user_tasks.as_deref());
        let s = AppState::with_voice(home, web, llm, hook, lore_voice::Voice::system());
        s.kb.use_system();
        s.pc.use_system();
        s.chron.use_system();
        s.opening.use_system();
        s.tasks.use_system();
        s.shelf.store(true, std::sync::atomic::Ordering::Relaxed);
        s
    }

    pub(crate) fn tell(&self, e: DesktopEvent) {
        if let Some(h) = &self.hook {
            h(e);
        }
    }
}

/// Origins allowed to call the API: this machine's pages only.
pub fn allowed_origin(origin: &HeaderValue) -> bool {
    let Ok(o) = origin.to_str() else { return false };
    if o == "null" || o.starts_with("file://") || o == "tauri://localhost" || o.starts_with("deck://") {
        return true;
    }
    let local_host = |rest: &str| {
        let host = rest.split(['/', ':']).next().unwrap_or("");
        host == "127.0.0.1" || host == "localhost" || host == "[::1]" || host == "tauri.localhost"
    };
    o.strip_prefix("http://").is_some_and(local_host) || o.strip_prefix("https://").is_some_and(local_host)
}

/// The settings behind the 模型 tab: the shared engine file, with this app's tasks.
fn engines(shared: &Shared) -> lore_engines::Engines {
    let mut e = lore_engines::Engines::new(shared.home.clone(), config::APP, llm::TASKS);
    // the model menu's 無審查 switch picks the abliterated variant of a local model: list them
    e.include_uncensored = true;
    e
}

pub fn router(shared: Shared) -> Router {
    let mut e = engines(&shared);
    if let Some(rt) = shared.llm.local_rt.clone() {
        e = e.shared(rt); // 本機 status, 釋放, and this app's share of the idle checks
    }
    let perms = permissions(&shared);
    router_with(shared, e, perms)
}

/// What L-Echo asks for at its first launch (設定 → 一般 → 權限 afterwards): the voice's three.
fn permissions(shared: &Shared) -> lore_shell::permissions::Permissions {
    use lore_shell::permissions::{Permission, Permissions};
    Permissions::new(&[Permission::Microphone, Permission::Speech, Permission::PersonalVoice]).with(Arc::new(shared.voice.clone()))
}

/// Tests: never the keychain, the `claude` CLI, the network, the OS opener or the process routing.
pub fn router_isolated(shared: Shared) -> Router {
    let mut e = engines(&shared).isolated();
    e.install_routing = false;
    let perms = permissions(&shared).isolated();
    router_with(shared, e, perms)
}

fn router_with(shared: Shared, engines: lore_engines::Engines, perms: lore_shell::permissions::Permissions) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|o, _| allowed_origin(o)))
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE, Method::OPTIONS])
        .allow_headers([header::CONTENT_TYPE]);
    // `no-cache`: the desktop WebView revalidates and picks up new web/ files.
    let web = Router::new()
        .fallback_service(ServeDir::new(&shared.web).append_index_html_on_directories(true))
        .layer(SetResponseHeaderLayer::if_not_present(header::CACHE_CONTROL, HeaderValue::from_static("no-cache")));
    let mut kit = Router::new();
    for (path, mime, body) in lore_shell::FILES {
        kit = kit.route(path, axum::routing::get(move || async move { ([(header::CONTENT_TYPE, *mime), (header::CACHE_CONTROL, "no-cache")], *body) }));
    }
    let voice = voice::routes(&shared);
    let at = lore_chron::research_http::At::home(&shared.home);
    lore_chron::research_http::router(at.clone()).merge(research::routes().layer(axum::Extension(at))).merge(api::routes()).merge(actions::routes()).merge(fix::routes()).merge(know::routes()).merge(collect::routes()).merge(find::routes()).merge(selection::routes()).merge(page::routes()).merge(focus::routes()).merge(chronctx::routes()).merge(open::routes()).merge(tasks::routes()).merge(planner::routes()).route("/api/kb/recall", axum::routing::post(kbctx::recall_post)).route("/api/shelf/focus", axum::routing::post(shelfctx::focus_post)).with_state(shared).merge(voice).merge(lore_shell::permissions::router(perms)).merge(lore_engines::router(engines)).merge(kit).fallback_service(web).layer(axum::middleware::from_fn(log_http_errors)).layer(cors)
}

fn format_http_error(method: &Method, path: &str, status: axum::http::StatusCode, ms: u128, body: Option<&[u8]>) -> String {
    let detail = body.and_then(|b| {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(b) {
            if let Some(s) = v.get("error").or_else(|| v.get("message")).and_then(|x| x.as_str()) {
                let s = s.trim();
                if !s.is_empty() {
                    return Some(s.chars().take(200).collect::<String>());
                }
            }
        }
        let text = std::str::from_utf8(b).ok()?.trim().replace(['\r', '\n'], " ");
        (!text.is_empty()).then(|| text.chars().take(200).collect())
    });
    match detail {
        Some(d) => format!("[le-server] {method} {path} -> {} ({ms}ms) · {d}", status.as_u16()),
        None => format!("[le-server] {method} {path} -> {} ({ms}ms)", status.as_u16()),
    }
}

/// Log real 4xx/5xx server errors to stderr (`le.log`) without touching 2xx/3xx or streaming bodies.
async fn log_http_errors(req: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let t0 = std::time::Instant::now();
    let resp = next.run(req).await;
    let status = resp.status();
    if status.is_client_error() || status.is_server_error() {
        let ms = t0.elapsed().as_millis();
        let small_text = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| (ct.contains("json") || ct.starts_with("text/")) && !ct.contains("event-stream"))
            && axum::body::HttpBody::size_hint(resp.body()).upper().is_some_and(|n| n <= 4096);
        if small_text {
            let (parts, body) = resp.into_parts();
            if let Ok(bytes) = axum::body::to_bytes(body, 4096).await {
                eprintln!("{}", format_http_error(&method, &path, status, ms, Some(&bytes)));
                return axum::response::Response::from_parts(parts, axum::body::Body::from(bytes));
            }
            eprintln!("{}", format_http_error(&method, &path, status, ms, None));
            return axum::response::Response::from_parts(parts, axum::body::Body::empty());
        }
        eprintln!("{}", format_http_error(&method, &path, status, ms, None));
    }
    resp
}

/// Bind 127.0.0.1:`config.port` (0 = any free port); the address, the state and the server.
pub async fn bind(config: Config, hook: Option<DesktopHook>) -> std::io::Result<(SocketAddr, Shared, impl std::future::Future<Output = std::io::Result<()>>)> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", config.port)).await?;
    let addr = listener.local_addr()?;
    let shared = AppState::system(config.home.clone(), config.web.clone(), hook);
    let app = router(shared.clone());
    Ok((addr, shared, async move { axum::serve(listener, lore_shell::guard::this_machine_only(app)).await }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        for ok in ["null", "http://127.0.0.1:7860", "http://localhost:7979", "tauri://localhost"] {
            assert!(allowed_origin(&HeaderValue::from_static(ok)), "{ok}");
        }
        for bad in ["https://example.com", "http://127.0.0.1.evil.com"] {
            assert!(!allowed_origin(&HeaderValue::from_static(bad)), "{bad}");
        }
    }

    #[test]
    fn format_http_error_records_status_and_error_detail() {
        let line = format_http_error(
            &Method::POST,
            "/api/chat",
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            15,
            Some(r#"{"error":"沒有可用的模型"}"#.as_bytes()),
        );
        assert_eq!(line, "[le-server] POST /api/chat -> 503 (15ms) · 沒有可用的模型");
    }
}
