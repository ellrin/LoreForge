//! L-Chron's server: every route of `docs/l-chron-api.md` over [`Shared`], plus the shared
//! routes (`lore_engines`, `lore_shell::FILES`, `/api/voice*`, focus as `ch`). Registers itself
//! in `ports.json` as `ch`.
//!
//! Layout: `api` (errors, extractors), `rounds` (layout generation job), `timeline` (cells),
//! `work` (due work shared with the CLI, what the crawler writes through), `starters`,
//! `routes/*` (handlers by area). Nothing runs on a timer here: launchd runs `lorechron-cli due`. Writes go through [`AppState::write`]: one writer at a time, 2 s wait
//! for the lock then 409, the index brought up to date afterwards.

use std::path::PathBuf;
use ch_crawl::Crawler;
use std::sync::{Arc, Mutex, OnceLock};

use axum::Router;
use axum::http::header;
use axum::routing::get;
use lore_chron::index::Index;
use lore_chron::lore::{LocalLore, LoreRead};
use lore_chron::store::Store;

pub mod api;
pub mod echo;
pub mod llm;
pub mod rounds;
pub mod reminders;
pub mod routes;
pub mod schedule;
pub mod starters;
pub mod timeline;
pub mod work;

use api::{ApiError, Res};

pub const TASKS: &str = include_str!("../tasks.toml");

/// Wait for the write lock this long, then answer 409.
pub const LOCK_WAIT_MS: u64 = 2000;
/// The LaunchAgent `scripts/install-chron-schedule.sh` installs (`GET /api/settings` reports it).
pub const SCHEDULE_PLIST: &str = "com.loreforge.lorechron.due.plist";

/// Optional native file/folder picker callback registered by the Tauri desktop shell.
/// Takes `"folder"` or `"files"` and returns picked filesystem paths.
pub static PICK_DIALOG: OnceLock<Arc<dyn Fn(&str) -> Vec<PathBuf> + Send + Sync>> = OnceLock::new();

pub struct AppState {
    pub home: Option<lore_home::Home>,
    /// `private/LoreChron`.
    pub data: PathBuf,
    /// `Application Support/LoreChron` (index, crawl cache).
    pub cache: PathBuf,
    pub web: PathBuf,
    pub models: Arc<llm::Models>,
    /// Polite fetching for source runs and rule proposals (one spacing table for both).
    pub crawler: Crawler,
    /// `~/Library/LaunchAgents` on macOS, else `None` (the schedule then reads as missing).
    pub launch_agents: Option<PathBuf>,
    /// Runs `launchctl` for background schedule install/uninstall (isolated no-op in tests).
    pub schedule_runner: Arc<dyn schedule::Runner>,
    /// Multi-account `gh` wrapper (nonexistent stub in isolated tests unless overridden).
    pub gh: lore_gitsync::Gh,
    /// Serializes concurrent Git rollup runs (startup auto-sync + manual「整理」).
    pub sync_lock: tokio::sync::Mutex<()>,
    /// Tests: no keychain, CLI, OS opener, voice, L-Echo.
    pub isolated: bool,
    /// The layout rounds running or finished (`cache/jobs`).
    pub jobs: Arc<lore_jobs::Jobs>,
    index: Mutex<Option<Index>>,
    lore: OnceLock<Box<dyn LoreRead>>,
}

pub type Shared = Arc<AppState>;

/// What the server is built from besides its folders.
pub struct Deps {
    pub models: Arc<llm::Models>,
    /// `None` = discover Lore from `home`; tests give [`lore_chron::lore::NoLore`].
    pub lore: Option<Box<dyn LoreRead>>,
    pub crawler: Crawler,
    pub launch_agents: Option<PathBuf>,
    pub isolated: bool,
}

/// The state of a normal run: real models, real HTTP, Lore discovered from `home`.
pub fn state(home: Option<lore_home::Home>, data: PathBuf, cache: PathBuf, web: PathBuf) -> Shared {
    let models = Arc::new(llm::Models::new(home.clone(), &data));
    let launch_agents = if cfg!(target_os = "macos") { dirs::home_dir().map(|h| h.join("Library/LaunchAgents")) } else { None };
    let crawler = work::crawler(&cache);
    state_with(home, data, cache, web, Deps { models, lore: None, crawler, launch_agents, isolated: false })
}

/// [`state`] with the model side, Lore readers and crawler given (tests).
pub fn state_with(home: Option<lore_home::Home>, data: PathBuf, cache: PathBuf, web: PathBuf, deps: Deps) -> Shared {
    let Deps { models, lore, crawler, launch_agents, isolated } = deps;
    let pipeline = Arc::new(rounds::RoundPipeline { data: data.clone(), models: models.clone(), home: home.clone() });
    let jobs = lore_jobs::Jobs::open(cache.join("jobs"), pipeline);
    let cell = OnceLock::new();
    if let Some(l) = lore {
        let _ = cell.set(l);
    }
    let schedule_runner: Arc<dyn schedule::Runner> = if isolated {
        Arc::new(schedule::IsolatedRunner)
    } else {
        Arc::new(schedule::Launchctl)
    };
    let gh = if isolated {
        lore_gitsync::Gh { bin: PathBuf::from("/nonexistent-lore-gh"), ..lore_gitsync::Gh::default() }
    } else {
        lore_gitsync::Gh::default()
    };
    Arc::new(AppState {
        home,
        data,
        cache,
        web,
        models,
        crawler,
        launch_agents,
        schedule_runner,
        gh,
        sync_lock: tokio::sync::Mutex::new(()),
        isolated,
        jobs,
        index: Mutex::new(None),
        lore: cell,
    })
}

/// [`state_with`] with a custom [`lore_gitsync::Gh`] (offline tests using a fake `gh` binary).
pub fn state_with_gh(home: Option<lore_home::Home>, data: PathBuf, cache: PathBuf, web: PathBuf, deps: Deps, gh: lore_gitsync::Gh) -> Shared {
    let Deps { models, lore, crawler, launch_agents, isolated } = deps;
    let pipeline = Arc::new(rounds::RoundPipeline { data: data.clone(), models: models.clone(), home: home.clone() });
    let jobs = lore_jobs::Jobs::open(cache.join("jobs"), pipeline);
    let cell = OnceLock::new();
    if let Some(l) = lore {
        let _ = cell.set(l);
    }
    let schedule_runner: Arc<dyn schedule::Runner> = if isolated {
        Arc::new(schedule::IsolatedRunner)
    } else {
        Arc::new(schedule::Launchctl)
    };
    Arc::new(AppState {
        home,
        data,
        cache,
        web,
        models,
        crawler,
        launch_agents,
        schedule_runner,
        gh,
        sync_lock: tokio::sync::Mutex::new(()),
        isolated,
        jobs,
        index: Mutex::new(None),
        lore: cell,
    })
}

impl AppState {
    /// The data folder. `Store` holds only its path, so it is opened per use.
    pub fn store(&self) -> Res<Store> {
        Ok(Store::open(&self.data)?)
    }

    /// Project bindings (`private/LoreChron/projects/<pid>/bindings.json` + machine-local `cache/local-bindings.json`).
    pub fn bindings(&self) -> Res<lore_chron::bindings::Bindings> {
        Ok(lore_chron::bindings::Bindings::at(&self.data, self.cache.join("local-bindings.json"))?)
    }

    /// Read-only Lore (discovered on first use).
    pub fn lore(&self) -> &dyn LoreRead {
        self.lore.get_or_init(|| Box::new(LocalLore::discover(self.home.clone()))).as_ref()
    }

    /// Run `f` on the index, opening `cache/index.sqlite` first when needed.
    pub fn with_index<T>(&self, f: impl FnOnce(&Index) -> lore_chron::Result<T>) -> Res<T> {
        let mut g = self.index.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_none() {
            std::fs::create_dir_all(&self.cache).map_err(lore_chron::Error::from)?;
            *g = Some(Index::open(&self.cache.join("index.sqlite"))?);
        }
        let ix = g.as_ref().ok_or_else(|| ApiError::internal("索引打不開"))?;
        Ok(f(ix)?)
    }

    /// Run `f` on the index after bringing it up to date: other apps (L-Echo) write month files
    /// while the server runs, and `sync` re-reads only the files that changed.
    pub fn with_synced_index<T>(&self, f: impl FnOnce(&Index) -> lore_chron::Result<T>) -> Res<T> {
        let store = self.store()?;
        self.with_index(|ix| {
            if let Err(e) = ix.sync(&store) {
                eprintln!("ch-server: index: {e}");
            }
            f(ix)
        })
    }

    /// Bring the index up to date (only month files that changed are read). Best effort.
    pub fn sync_index(&self) {
        let Ok(store) = self.store() else { return };
        if let Err(e) = self.with_index(|ix| ix.sync(&store)) {
            eprintln!("ch-server: index: {}", e.body["error"].as_str().unwrap_or("?"));
        }
    }

    /// One write: take the write lock (2 s, else 409), run `f`, release, sync the index.
    pub async fn write<T: Send + 'static>(self: &Arc<Self>, f: impl FnOnce(&Store) -> lore_chron::Result<T> + Send + 'static) -> Res<T> {
        self.write_with(true, f).await
    }

    /// [`AppState::write`]; `sync` = false for writes the index does not hold (layouts, settings).
    pub async fn write_with<T: Send + 'static>(self: &Arc<Self>, sync: bool, f: impl FnOnce(&Store) -> lore_chron::Result<T> + Send + 'static) -> Res<T> {
        let me = self.clone();
        let out = tokio::task::spawn_blocking(move || -> Res<T> {
            let store = Store::open(&me.data)?;
            let lock = store.lock(LOCK_WAIT_MS).map_err(|e| ApiError::conflict(format!("資料正被別的程式寫入，請稍後再試（{e}）")))?;
            let r = f(&store);
            drop(lock);
            let v = r?;
            if sync {
                me.sync_index();
            }
            Ok(v)
        })
        .await
        .map_err(|e| ApiError::internal(format!("寫入中斷：{e}")))?;
        out
    }

}

type Listed = Vec<(&'static str, &'static str)>;

macro_rules! reg {
    ($r:ident, $l:ident, $m:ident, $p:literal, $h:expr) => {
        $l.push((stringify!($m), $p));
        $r = $r.route($p, axum::routing::$m($h));
    };
}

/// The routes of docs/l-chron-api.md with the methods they answer (lower case), and the router over them.
pub fn api_routes() -> (Router<Shared>, Listed) {
    use routes::*;
    let mut r: Router<Shared> = Router::new();
    let mut l: Listed = Vec::new();
    // projects
    reg!(r, l, get, "/api/projects", projects::list);
    reg!(r, l, post, "/api/projects", projects::create);
    reg!(r, l, get, "/api/projects/{pid}", projects::get_one);
    reg!(r, l, put, "/api/projects/{pid}", projects::put);
    reg!(r, l, delete, "/api/projects/{pid}", projects::delete);
    reg!(r, l, get, "/api/starters", projects::starters);
    // entries
    reg!(r, l, get, "/api/projects/{pid}/entries", entries::list);
    reg!(r, l, post, "/api/projects/{pid}/entries", entries::create);
    reg!(r, l, put, "/api/projects/{pid}/entries/{eid}", entries::put);
    reg!(r, l, delete, "/api/projects/{pid}/entries/{eid}", entries::delete);
    reg!(r, l, post, "/api/suggest", entries::suggest);
    // series
    reg!(r, l, put, "/api/projects/{pid}/series", series::put_defs);
    reg!(r, l, post, "/api/projects/{pid}/series/{sid}/points", series::add_point);
    reg!(r, l, get, "/api/projects/{pid}/series/{sid}/buckets", series::buckets);
    // milestones and progress
    reg!(r, l, put, "/api/projects/{pid}/milestones", milestones::put_all);
    reg!(r, l, get, "/api/projects/{pid}/progress", milestones::progress);
    reg!(r, l, post, "/api/projects/{pid}/progress/preview", milestones::preview);
    reg!(r, l, put, "/api/projects/{pid}/anchors", milestones::anchors);
    // timeline, digests, feed
    reg!(r, l, get, "/api/projects/{pid}/timeline", timeline::timeline);
    reg!(r, l, get, "/api/projects/{pid}/digests", timeline::digests);
    reg!(r, l, post, "/api/projects/{pid}/digests/rebuild", timeline::digest_rebuild);
    reg!(r, l, get, "/api/projects/{pid}/feed", timeline::feed);
    reg!(r, l, get, "/api/projects/{pid}/feed/folders", timeline::feed_folders);
    // sources
    reg!(r, l, get, "/api/projects/{pid}/sources", sources::list);
    reg!(r, l, put, "/api/projects/{pid}/sources", sources::put);
    reg!(r, l, post, "/api/projects/{pid}/sources/{sid}/run", sources::run);
    reg!(r, l, post, "/api/projects/{pid}/sources/{sid}/forget", sources::forget);
    reg!(r, l, post, "/api/sources/extract", sources::extract);
    reg!(r, l, get, "/api/cache", sources::cache);
    reg!(r, l, post, "/api/cache/purge", sources::purge);
    // layouts
    reg!(r, l, get, "/api/projects/{pid}/layouts", layouts::list);
    reg!(r, l, get, "/api/projects/{pid}/layouts/current", layouts::get_current);
    reg!(r, l, put, "/api/projects/{pid}/layouts/current", layouts::current);
    reg!(r, l, post, "/api/projects/{pid}/layouts/round", layouts::round);
    reg!(r, l, get, "/api/projects/{pid}/layouts/{lid}", layouts::get_one);
    reg!(r, l, get, "/api/projects/{pid}/layouts/{lid}/hero", layouts::hero);
    // intake, one sentence
    reg!(r, l, post, "/api/intake/questions", intake::questions);
    reg!(r, l, post, "/api/intake/draft", intake::draft);
    reg!(r, l, post, "/api/quick", intake::quick);
    reg!(r, l, post, "/api/quick/commit", intake::commit);
    // for the other apps
    reg!(r, l, get, "/api/today", misc::today_page);
    reg!(r, l, get, "/api/jobs/{id}", misc::job);
    reg!(r, l, get, "/api/settings", misc::settings_get);
    reg!(r, l, put, "/api/settings", misc::settings_put);
    (r, l)
}

/// The shared shell (commons/ui icons.js, base.css, shell.js …) through lore-shell.
fn shell_files(mut r: Router<Shared>) -> Router<Shared> {
    for (path, mime, body) in lore_shell::FILES {
        r = r.route(path, get(move || async move { ([(header::CONTENT_TYPE, *mime), (header::CACHE_CONTROL, "no-cache")], *body) }));
    }
    r
}

/// Every route (docs/l-chron-api.md) and the shared ones; `web/` as the fallback.
pub fn router(shared: Shared) -> Router {
    // static files: always revalidate (no build step; a WebView keeps old copies otherwise)
    let web = tower::ServiceBuilder::new()
        .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-cache")))
        .service(tower_http::services::ServeDir::new(&shared.web).append_index_html_on_directories(true));
    let (api, _) = api_routes();
    let mut focus = lore_shell::focus::Focus::new("ch", "L-Chron")
        .with_host(echo::ChronEchoHost::new(shared.clone()));
    if shared.isolated {
        focus = focus.with_echo(Arc::new(|| None));
    }
    let voice = if shared.isolated { lore_voice::Voice::unavailable("這裡沒有語音") } else { lore_voice::Voice::system() };
    let speak = lore_voice::SpeakRequest { language: "zh-TW".into(), ..Default::default() };
    let theme = Router::new()
        .route("/prefs.css", get(routes::shared::prefs_css))
        .route("/prefs.js", get(routes::shared::prefs_js))
        .route("/theme.css", get(routes::shared::theme_css))
        .route("/theme.js", get(routes::shared::theme_js))
        .route("/api/theme", get(routes::shared::theme_get).put(routes::shared::theme_put))
        .route("/api/pick", axum::routing::post(routes::misc::pick))
        .route("/api/settings/schedule/install", axum::routing::post(routes::misc::schedule_install))
        .route("/api/settings/schedule/uninstall", axum::routing::post(routes::misc::schedule_uninstall));
    let at = lore_chron::research_http::At::dir(&shared.data);
    shell_files(api)
        .merge(lore_chron::research_http::router(at.clone()))
        .merge(routes::research::routes().layer(axum::Extension(at)))
        .merge(routes::bindings::routes())
        .merge(theme)
        .merge(lore_engines::router(routes::shared::engines(&shared)))
        .merge(lore_voice::web::router(voice, Arc::new(speak)))
        .merge(lore_shell::focus::router(focus))
        .with_state(shared)
        .fallback_service(web)
}

/// Bind 127.0.0.1:`port` (0 = free), register `ch` in ports.json, bring the index up to date in
/// the background, return the address and the serving future.
pub async fn bind(shared: Shared, port: u16) -> std::io::Result<(std::net::SocketAddr, impl std::future::Future<Output = std::io::Result<()>>)> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    if !shared.isolated {
        lore_home::ports::register(llm::APP, addr.port());
        let s = shared.clone();
        tokio::task::spawn_blocking(move || s.sync_index());
    }
    let app = router(shared);
    Ok((addr, async move { axum::serve(listener, lore_shell::guard::this_machine_only(app)).await }))
}
