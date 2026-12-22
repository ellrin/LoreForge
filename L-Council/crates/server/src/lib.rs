//! L-Council's local server (docs/l-council.md §5): the state, every route, the shared ones.
//!
//! Owned by the main line: this file, `api.rs`, `llm.rs`, `main.rs`, `routes/mod.rs`,
//! `routes/shared.rs`, `roles/mod.rs`, `testkit.rs`, `tasks.toml`, both `Cargo.toml`. Every other
//! file belongs to one package (its header says which). A package fills in its own file and never
//! edits these: what it needs from here that is missing, it reports.

pub mod api;
pub mod conductor;
pub mod contents;
pub mod desk;
pub mod events;
pub mod focus;
pub mod llm;
pub mod paper;
pub mod prep;
pub mod roles;
pub mod routes;
pub mod testkit;
pub mod voice;

#[cfg(test)]
mod joined;

use lore_chron::research_http::At;
use axum::Router;
use axum::http::header;
use axum::routing::get;
use lc_core::{Ctx, Room};
use std::path::PathBuf;
use std::sync::Arc;

/// This app's model tasks (`tasks.toml`).
pub const TASKS: &str = include_str!("../tasks.toml");

pub struct AppState {
    pub home: Option<lore_home::Home>,
    /// `private/LoreCouncil`.
    pub data: PathBuf,
    /// `~/Library/Application Support/LoreCouncil`: job checkpoints, nothing the author wrote.
    pub cache: PathBuf,
    pub web: PathBuf,
    /// A test or a trial server: no ports.json, no keychain, no L-Echo, no real voice.
    pub isolated: bool,
    pub models: Arc<llm::Models>,
    /// The seams, as the conductor and the desk use them.
    pub cx: Ctx,
    /// The meeting as the routes use it.
    pub room: Arc<dyn Room>,
    /// The pushed events of every meeting.
    pub hub: Arc<events::Hub>,
    /// 會前閱讀 (`cache/jobs`).
    pub jobs: Arc<lore_jobs::Jobs>,
    pub voice: lore_voice::Voice,
    /// The native file dialog of the desktop shell (「加入檔案」); not set = a browser or a test,
    /// and `POST /api/shell/dialog` answers 501. The shell sets it once, before the window opens.
    pub dialog: std::sync::OnceLock<Dialog>,
}

/// What the page asks a native dialog for. `kind`: `files` = one or more files a meeting can read
/// ([`contents::EXTENSIONS`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogReq {
    pub kind: String,
}

/// A native dialog: blocks until the author chose (empty = cancelled). Called off the async threads.
pub type Dialog = Arc<dyn Fn(DialogReq) -> Vec<PathBuf> + Send + Sync>;

/// What the desktop shell runs in the page when files are dropped on the window:
/// `window.LCDrop(["/path/a.pdf", …])` (the page has no Tauri IPC). The page defines it while the
/// entrance's template is open.
pub const DROP_CALL: &str = "LCDrop";

pub type Shared = Arc<AppState>;

/// What 會前閱讀 works with ([`prep::pipeline`]). A job's params are `{"meeting": "<id>"}`; what it
/// reads ends up as `Prep` parts in the buffers of the expert seats (what each seat's 背後靈 reads
/// besides the paper, which it is given whole), and its last stage has every 背後靈 write the seat's
/// 文案 for each section.
#[derive(Clone)]
pub struct PrepDeps {
    pub models: Arc<llm::Models>,
    pub store: Arc<dyn lc_core::Store>,
    pub paper: Arc<dyn lc_core::Paper>,
    /// The seats' 背後靈: the last stage has it write every seat's 文案 for every section.
    pub ghost: Arc<dyn lc_core::Ghost>,
    /// The web (paper search and download); tests give `lore_research::MockHttp`.
    pub http: Arc<dyn lore_research::Http>,
    /// L-Reader's address while it runs (`http://127.0.0.1:<port>`); `None` = not running, and
    /// the downloaded papers stay listed as waiting.
    pub reader: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// Where downloads go (`cache/prep`).
    pub downloads: PathBuf,
    /// The whole text of a downloaded PDF, page after page; `Err` = why there is none (too large,
    /// unreadable, a scan without text). Blocking: call it off the async threads.
    pub fulltext: Arc<dyn Fn(&std::path::Path) -> Result<String, String> + Send + Sync>,
    /// The whole text of a file the author added to the meeting ([`contents::text`]); `Err` = why
    /// there is none, one line for the author. Blocking: call it off the async threads.
    pub content_text: Arc<dyn Fn(&lc_core::Content) -> Result<String, String> + Send + Sync>,
}

/// [`PrepDeps::fulltext`] with the shared reader (poppler when it is installed, else lopdf).
pub fn pdf_fulltext(path: &std::path::Path) -> Result<String, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("讀不到檔案（{e}）"))?.len();
    let read = lore_catalog::fulltext::read(path, "pdf", size);
    match read.note.as_deref() {
        Some("too large") => Err("檔案太大".into()),
        Some("no text") => Err("沒有文字（可能是掃描檔）".into()),
        Some(_) => Err("讀不懂這個 PDF".into()),
        None => Ok(read.parts.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n\n")),
    }
}

/// What a state is built from besides the folders (tests give fakes).
pub struct Deps {
    pub models: Arc<llm::Models>,
    pub cx: Ctx,
    pub room: Arc<dyn Room>,
    pub hub: Arc<events::Hub>,
    pub http: Arc<dyn lore_research::Http>,
    pub voice: lore_voice::Voice,
    pub isolated: bool,
}

/// The state of a normal run: every seam is its real part.
pub fn state(home: Option<lore_home::Home>, data: PathBuf, cache: PathBuf, web: PathBuf) -> Shared {
    build(home, data, cache, web, false)
}

/// The state of a trial server (`LORECOUNCIL_ALONE=1`, main.rs) that reaches the real models and the
/// network but no other app: no L-Reader import, no L-Paper (it is never found or started), no
/// L-Brain card save, no voice, no L-Echo, no port in ports.json. `data` and `cache` are the
/// caller's own folders.
pub fn state_alone(home: Option<lore_home::Home>, data: PathBuf, cache: PathBuf, web: PathBuf) -> Shared {
    build(home, data, cache, web, true)
}

fn build(home: Option<lore_home::Home>, data: PathBuf, cache: PathBuf, web: PathBuf, alone: bool) -> Shared {
    use std::time::Duration;
    let models = Arc::new(llm::Models::new(home.clone(), &data));
    let http: Arc<dyn lore_research::Http> = Arc::new(lore_research::ReqwestHttp::new("LoreForge-L-Council", Duration::from_secs(60)));
    // L-Paper's 潤飾 is a model call (two with a repair): its answers may take minutes
    let to_paper: Arc<dyn lore_research::Http> = Arc::new(lore_research::ReqwestHttp::new("LoreForge-L-Council", Duration::from_secs(240)));
    let voice = if alone { lore_voice::Voice::unavailable("這個伺服器單獨運作，沒有語音") } else { lore_voice::Voice::system() };
    let hub = Arc::new(events::Hub::new());
    // L-Paper is found while it runs, and started in the background when it does not (the shared
    // rule of lore-home: what the author asks for never stops at "please open it first")
    let at = |port: u16| format!("http://127.0.0.1:{port}");
    let paper: Arc<dyn lc_core::Paper> = if alone {
        // never found, never started: a meeting without a document does not read it
        Arc::new(paper::LPaper::new(to_paper, Arc::new(|| None)))
    } else {
        Arc::new(
            paper::LPaper::new(to_paper, Arc::new(move || lore_home::ports::live().get("pc").copied().map(at))).opening(Arc::new(move || lore_home::ports::ensure("pc", None).map(at))),
        )
    };
    let mouth = Arc::new(voice::VoiceMouth::new(voice.clone()));
    lc_core::Mouth::set_on(mouth.as_ref(), !alone && voice::aloud_kept(&cache));
    // every meeting reads what lies on its table through one seam: L-Paper's paper, or its own 議題
    let store: Arc<dyn lc_core::Store> = Arc::new(lc_core::store::FileStore::open(&data));
    let paper: Arc<dyn lc_core::Paper> = Arc::new(lc_core::table::Table::new(paper, store.clone()));
    let cx = Ctx {
        store,
        emit: hub.clone(),
        turns: Arc::new(|seats| Box::new(lc_core::turns::Machine::new(seats))),
        speaker: Arc::new(roles::speaker::ModelSpeaker::new(models.clone())),
        ghost: Arc::new(roles::ghost::CloudGhost::new(models.clone())),
        search: Arc::new(roles::search::WebSearcher::with_http(models.clone(), http.clone())),
        terms: Arc::new(roles::terms::BrainTerms::new(models.clone(), home.clone())),
        // alone: no home, so a card can never be saved into L-Brain
        cards: Arc::new(roles::cards::BrainCards::new(if alone { None } else { home.clone() })),
        scribe: Arc::new(roles::scribe::ModelScribe::new(models.clone())),
        editor: Arc::new(roles::echo::Echo::new(paper.clone())),
        stylist: Arc::new(roles::user::UserExpert::new(paper.clone())),
        paper,
        mouth,
    };
    let room = conductor::Conductor::with_foreground(cx.clone(), models.foreground());
    state_with(home, data, cache, web, Deps { models, cx, room, hub, http, voice, isolated: alone })
}

/// [`state`] with the model side and the seams given.
pub fn state_with(home: Option<lore_home::Home>, data: PathBuf, cache: PathBuf, web: PathBuf, deps: Deps) -> Shared {
    let Deps { models, cx, room, hub, http, voice, isolated } = deps;
    let reader: Arc<dyn Fn() -> Option<String> + Send + Sync> =
        if isolated { Arc::new(|| None) } else { Arc::new(|| lore_home::ports::live().get("lr").map(|p| format!("http://127.0.0.1:{p}"))) };
    let pipeline = prep::pipeline(PrepDeps { models: models.clone(), store: cx.store.clone(), paper: cx.paper.clone(), ghost: cx.ghost.clone(), http, reader, downloads: cache.join("prep"), fulltext: Arc::new(pdf_fulltext), content_text: { let cache = cache.clone(); Arc::new(move |c| contents::text(&cache, c)) } });
    let jobs = lore_jobs::Jobs::open(cache.join("jobs"), pipeline);
    Arc::new(AppState { home, data, cache, web, isolated, models, cx, room, hub, jobs, voice, dialog: std::sync::OnceLock::new() })
}

type Listed = Vec<(&'static str, &'static str)>;

macro_rules! reg {
    ($r:ident, $l:ident, $m:ident, $p:literal, $h:expr, $limit:expr) => {
        $l.push((stringify!($m), $p));
        $r = $r.route($p, axum::routing::$m($h).layer($limit));
    };
    ($r:ident, $l:ident, $m:ident, $p:literal, $h:expr) => {
        $l.push((stringify!($m), $p));
        $r = $r.route($p, axum::routing::$m($h));
    };
}

/// The routes of docs/l-council.md §5.3 with the methods they answer (lower case), and the
/// router over them. Each handler lives in the file of the package that owns it.
pub fn api_routes() -> (Router<Shared>, Listed) {
    use routes::*;
    let mut r: Router<Shared> = Router::new();
    let mut l: Listed = Vec::new();
    // setting up a meeting (package K)
    reg!(r, l, get, "/api/topics", setup::topics);
    reg!(r, l, post, "/api/suggest", setup::suggest);
    reg!(r, l, get, "/api/roles", setup::roles);
    reg!(r, l, get, "/api/roles/{id}/picture", setup::picture);
    reg!(r, l, post, "/api/meetings", setup::create);
    reg!(r, l, get, "/api/portraits", portraits::list);
    reg!(r, l, get, "/api/portraits/{id}", portraits::get);
    reg!(r, l, delete, "/api/portraits/{id}", portraits::remove);
    let picture_limit = axum::extract::DefaultBodyLimit::max(7 * 1024 * 1024);
    reg!(r, l, post, "/api/portraits", portraits::add, picture_limit.clone());
    // the files a meeting reads, and the native dialog that picks them (package N3)
    reg!(r, l, post, "/api/contents", files::add);
    reg!(r, l, post, "/api/folder", files::scan_folder);
    reg!(r, l, post, "/api/shell/dialog", files::dialog);
    reg!(r, l, get, "/api/meetings/{id}/contents/{cid}", files::text);
    // the meeting (package B3)
    reg!(r, l, get, "/api/meetings", meeting::list);
    reg!(r, l, get, "/api/meetings/{id}", meeting::view);
    reg!(r, l, delete, "/api/meetings/{id}", meeting::remove);
    reg!(r, l, post, "/api/meetings/{id}/say", meeting::say);
    reg!(r, l, post, "/api/meetings/{id}/hands/{seat}", meeting::pick);
    reg!(r, l, post, "/api/meetings/{id}/interrupt", meeting::interrupt);
    reg!(r, l, get, "/api/meetings/{id}/paper", meeting::paper);
    reg!(r, l, get, "/api/meetings/{id}/figure", meeting::figure);
    reg!(r, l, post, "/api/meetings/{id}/view", meeting::look);
    reg!(r, l, post, "/api/meetings/{id}/search", meeting::search);
    reg!(r, l, post, "/api/meetings/{id}/proposals/{pid}", meeting::proposal);
    reg!(r, l, post, "/api/meetings/{id}/parked/{term}", meeting::parked);
    reg!(r, l, put, "/api/meetings/{id}/seats/{seat}/cloud", meeting::seat_cloud);
    reg!(r, l, get, "/api/meetings/{id}/seats/{seat}/picture", meeting::seat_picture_get);
    reg!(r, l, post, "/api/meetings/{id}/seats/{seat}/picture", meeting::seat_picture_put, picture_limit);
    reg!(r, l, post, "/api/meetings/{id}/share", meeting::share);
    reg!(r, l, get, "/api/meetings/{id}/references", meeting::references);
    reg!(r, l, get, "/api/meetings/{id}/references.bib", meeting::references_bib);
    reg!(r, l, get, "/api/meetings/{id}/minutes.md", meeting::minutes_md);
    reg!(r, l, get, "/api/meetings/{id}/events", crate::events::stream);
    // the 「出聲」 switch (package V)
    reg!(r, l, get, "/api/aloud", crate::voice::aloud_get);
    reg!(r, l, put, "/api/aloud", crate::voice::aloud_put);
    // 會前閱讀's progress
    reg!(r, l, get, "/api/jobs/{id}", shared::job);
    reg!(r, l, post, "/api/jobs/{id}/resume", shared::job_resume);
    // inline Echo companion popover
    reg!(r, l, post, "/api/echo/chat", shared::echo_chat);
    (r, l)
}

/// The shared shell (commons/ui icons.js, base.css, shell.js …) through lore-shell.
fn shell_files(mut r: Router<Shared>) -> Router<Shared> {
    for (path, mime, body) in lore_shell::FILES {
        r = r.route(path, get(move || async move { ([(header::CONTENT_TYPE, *mime), (header::CACHE_CONTROL, "no-cache")], *body) }));
    }
    r
}

/// Every route of this app and the shared ones; `web/` as the fallback.
pub fn router(shared: Shared) -> Router {
    // the research a meeting belongs to; a server without the author's home has none
    let at = shared.home.as_ref().map_or_else(At::none, At::home);
    router_with(shared, at)
}

/// [`router`] with the research files in a given folder (tests).
pub fn router_with(shared: Shared, at: At) -> Router {
    // static files: always revalidate (no build step; a WebView keeps old copies otherwise)
    let web = tower::ServiceBuilder::new()
        .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-cache")))
        .service(tower_http::services::ServeDir::new(&shared.web).append_index_html_on_directories(true));
    let (api, _) = api_routes();
    let mut focus = lore_shell::focus::Focus::new(llm::APP, "L-Council")
        .with_host(focus::host(shared.cx.store.clone(), shared.room.clone()));
    if shared.isolated {
        focus = focus.with_echo(Arc::new(|| None));
    }
    let speak = lore_voice::SpeakRequest { language: "zh-TW".into(), ..Default::default() };
    let theme = Router::new()
        .route("/prefs.css", get(routes::shared::prefs_css))
        .route("/prefs.js", get(routes::shared::prefs_js))
        .route("/theme.css", get(routes::shared::theme_css))
        .route("/theme.js", get(routes::shared::theme_js))
        .route("/api/theme", get(routes::shared::theme_get).put(routes::shared::theme_put));
    shell_files(api)
        .merge(lore_chron::research_http::router(at.clone()))
        .merge(routes::research::routes().layer(axum::Extension(at)))
        .merge(theme)
        .merge(lore_engines::router(routes::shared::engines(&shared)))
        .merge(lore_voice::web::router(shared.voice.clone(), Arc::new(speak)))
        .merge(lore_shell::permissions::router(routes::shared::permissions(&shared)))
        .merge(lore_shell::focus::router(focus))
        .with_state(shared)
        .fallback_service(web)
}

/// Bind 127.0.0.1:`port` (0 = free), register `lc` in ports.json, return the address and the
/// serving future.
pub async fn bind(shared: Shared, port: u16) -> std::io::Result<(std::net::SocketAddr, impl std::future::Future<Output = std::io::Result<()>>)> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    if !shared.isolated {
        lore_home::ports::register(llm::APP, addr.port());
    }
    let app = router(shared);
    Ok((addr, async move { axum::serve(listener, lore_shell::guard::this_machine_only(app)).await }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    #[tokio::test]
    async fn every_route_of_the_plan_is_in_the_table_and_the_shared_ones_answer() {
        let (_, listed) = api_routes();
        for want in [
            ("get", "/api/topics"),
            ("post", "/api/suggest"),
            ("post", "/api/meetings"),
            ("get", "/api/meetings"),
            ("get", "/api/meetings/{id}"),
            ("post", "/api/meetings/{id}/say"),
            ("post", "/api/meetings/{id}/hands/{seat}"),
            ("post", "/api/meetings/{id}/search"),
            ("post", "/api/meetings/{id}/proposals/{pid}"),
            ("post", "/api/meetings/{id}/parked/{term}"),
            ("get", "/api/meetings/{id}/events"),
            ("get", "/api/meetings/{id}/minutes.md"),
            ("get", "/api/jobs/{id}"),
            ("get", "/api/roles/{id}/picture"),
        ] {
            assert!(listed.contains(&want), "missing {want:?}");
        }
        let t = testkit::Kit::new();
        let app = router(t.shared.clone());
        for (uri, status) in [("/theme.css", StatusCode::OK), ("/shell.js", StatusCode::OK), ("/api/engines", StatusCode::OK), ("/api/theme", StatusCode::OK), ("/api/jobs/nope", StatusCode::NOT_FOUND)] {
            let res = app.clone().oneshot(Request::get(uri).body(Body::empty()).unwrap()).await.unwrap();
            assert_eq!(res.status(), status, "{uri}");
        }
        // the page's scripts are never empty, also without a LoreForge folder (an empty theme.js
        // left the page without its themes: no dark picture could be taken of the walk)
        for uri in ["/theme.js", "/shell.js", "/icons.js"] {
            let res = app.clone().oneshot(Request::get(uri).body(Body::empty()).unwrap()).await.unwrap();
            let body = axum::body::to_bytes(res.into_body(), 1 << 22).await.unwrap();
            assert!(body.len() > 1000, "{uri} is {} bytes", body.len());
        }
        let theme = app.clone().oneshot(Request::get("/theme.js").body(Body::empty()).unwrap()).await.unwrap();
        assert!(String::from_utf8_lossy(&axum::body::to_bytes(theme.into_body(), 1 << 22).await.unwrap()).contains("window.LoreTheme"));
    }
}
