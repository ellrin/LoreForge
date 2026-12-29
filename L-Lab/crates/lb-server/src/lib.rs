//! Local HTTP server for L-Lab (`127.0.0.1:7920`, or free port in desktop mode
//! registered in `ports.json` as `lb`). Serves `web/`, shared LoreForge shell/theme
//! assets, and all L-Lab JSON endpoints.

use axum::extract::{Path as AxPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use lb_agent::build_context_bundle;
use lb_core::chron_bridge::sync_study_to_chron;
use lb_core::fake::{FakeAgentBackend, FakeHostBackend, seed_demo_store};
use lb_core::lore_json::export_study;
use lb_core::stats::summarize_study;
use lb_core::store::LabStore;
use lb_core::traits::{AgentBackend, HostBackend};
use lb_core::types::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

mod chat;
mod clis;
mod cors;
mod council;
mod folder_study;
mod research;
mod results;
mod sources;
pub mod term;
pub mod uploads;
use sources::{EchoDraftState, LabEchoHost};
pub use uploads::PICK_LOCAL_DIALOG;

pub const APP_ID: &str = "lb";
pub const SERVICE: &str = "LoreLab";
pub const DEFAULT_PORT: u16 = 7920;
pub const TASKS: &str = include_str!("../tasks.toml");

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LaunchFlags {
    pub mock: bool,
    pub background: bool,
}

/// Parse desktop CLI flags (`--mock`, `--demo`, `--background`) alongside `LORELAB_MOCK`.
pub fn parse_launch_flags<I, S>(args: I, mock_env: Option<&str>) -> LaunchFlags
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut flags = LaunchFlags {
        mock: mock_env.is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")),
        background: false,
    };
    for arg in args {
        match arg.as_ref() {
            "--mock" | "--demo" => flags.mock = true,
            "--background" => flags.background = true,
            _ => {}
        }
    }
    flags
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalEntry {
    pub id: String,
    pub host_id: String,
    pub title: String,
    pub cwd: String,
    pub tmux_session: Option<String>,
    pub lines: Vec<String>,
}

pub struct AppState {
    pub home: Option<lore_home::Home>,
    pub store: LabStore,
    pub web: PathBuf,
    pub hosts_backend: Arc<dyn HostBackend>,
    pub agents_backend: Arc<dyn AgentBackend>,
    pub chron_dir: Option<PathBuf>,
    pub mock_mode: bool,
    pub isolated: bool,
    pub terminals: Mutex<BTreeMap<String, TerminalEntry>>,
    pub echo_draft: Mutex<EchoDraftState>,
    pub terms: term::Terms,
    pub uploads: uploads::UploadQueue,
}

pub type Shared = Arc<AppState>;

pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    pub(crate) fn bad(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: msg.into(),
        }
    }
    pub(crate) fn forbidden(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            message: msg.into(),
        }
    }
    pub(crate) fn not_found(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: msg.into(),
        }
    }
    pub(crate) fn internal(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: msg.into(),
        }
    }
}

impl From<lb_core::StoreError> for ApiError {
    fn from(e: lb_core::StoreError) -> Self {
        match e {
            lb_core::StoreError::NotFound(m) => Self::not_found(m),
            lb_core::StoreError::Guard(m) | lb_core::StoreError::Format(m) => Self::bad(m),
            lb_core::StoreError::Io(e) => Self::internal(e.to_string()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

pub(crate) type Res<T> = Result<Json<T>, ApiError>;

pub fn live_state(
    home: Option<lore_home::Home>,
    data_dir: PathBuf,
    local_dir: PathBuf,
    web: PathBuf,
) -> Result<Shared, lb_core::StoreError> {
    let uploads = uploads::UploadQueue::open(local_dir.clone());
    let store = LabStore::open(data_dir, local_dir)?;
    let _ = store.ensure_local_mac_host();
    let chron_dir = home
        .as_ref()
        .and_then(|h| h.seed_app("LoreChron").ok().flatten());
    let hosts_backend: Arc<dyn HostBackend> = Arc::new(lb_ssh::SystemHostBackend::default());
    let agents_backend: Arc<dyn AgentBackend> =
        Arc::new(lb_agent::SystemAgentBackend::new(hosts_backend.clone()));
    Ok(Arc::new(AppState {
        home,
        store,
        web,
        hosts_backend,
        agents_backend,
        chron_dir,
        mock_mode: false,
        isolated: false,
        terminals: Mutex::new(BTreeMap::new()),
        echo_draft: Mutex::new(EchoDraftState::default()),
        terms: Default::default(),
        uploads,
    }))
}

pub fn mock_state(
    home: Option<lore_home::Home>,
    data_dir: PathBuf,
    local_dir: PathBuf,
    web: PathBuf,
    chron_dir: Option<PathBuf>,
) -> Result<Shared, lb_core::StoreError> {
    let uploads = uploads::UploadQueue::open(local_dir.clone());
    let store = LabStore::open(data_dir, local_dir)?;
    seed_demo_store(&store)?;
    let mut terms = BTreeMap::new();
    terms.insert(
        "term_default".into(),
        TerminalEntry {
            id: "term_default".into(),
            host_id: "gpu-01".into(),
            title: "主力訓練伺服器 · tmux".into(),
            cwd: "/workspace/ellrin/seg-bench".into(),
            tmux_session: Some("eval-prep".into()),
            lines: vec![
                "$ tmux attach -t eval-prep".into(),
                "$ nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu".into(),
                "GPU 0 · RTX 4090  |  84%  |  19.2 / 24.0 GB  |  67°C".into(),
                "GPU 1 · RTX 4090  |   6%  |   1.4 / 24.0 GB  |  38°C".into(),
            ],
        },
    );
    Ok(Arc::new(AppState {
        home,
        store,
        web,
        hosts_backend: Arc::new(FakeHostBackend::default()),
        agents_backend: Arc::new(FakeAgentBackend),
        chron_dir,
        mock_mode: true,
        isolated: true,
        terminals: Mutex::new(terms),
        echo_draft: Mutex::new(EchoDraftState::default()),
        terms: Default::default(),
        uploads,
    }))
}

fn shell_files(mut r: Router<Shared>) -> Router<Shared> {
    for (path, mime, body) in lore_shell::FILES {
        r = r.route(
            path,
            get(move || async move {
                (
                    [
                        (header::CONTENT_TYPE, *mime),
                        (header::CACHE_CONTROL, "no-cache"),
                    ],
                    *body,
                )
            }),
        );
    }
    r
}

pub fn router(shared: Shared) -> Router {
    let web = tower::ServiceBuilder::new()
        .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-cache"),
        ))
        .service(
            tower_http::services::ServeDir::new(&shared.web).append_index_html_on_directories(true),
        );

    let api = Router::new()
        .route("/api/overview", get(overview))
        .route("/api/deck/summary", get(deck_summary))
        // Hosts & Telemetry
        .route("/api/hosts", get(hosts_list).post(hosts_upsert))
        .route("/api/hosts/{id}", delete(hosts_delete))
        .route("/api/hosts/{id}/diagnose", post(hosts_diagnose))
        .route("/api/hosts/{id}/metrics", get(hosts_metrics))
        // Guided Setup Wizards
        .route("/api/wizards/ssh/keys", get(wizard_ssh_keys))
        .route("/api/wizards/ssh/keygen", post(wizard_ssh_keygen))
        .route("/api/wizards/ssh/config-hosts", get(wizard_ssh_config_hosts))
        .route("/api/wizards/ssh/config-sync", post(wizard_ssh_config_sync))
        .route("/api/wizards/github/status", get(wizard_github_status))
        .route("/api/wizards/github/accounts", get(wizard_github_accounts))
        .route("/api/wizards/github/login", post(wizard_github_login))
        .route("/api/wizards/github/repos", get(wizard_github_repos))
        .route("/api/wizards/github/clone", post(wizard_github_clone))
        .route("/api/wizards/agents", get(wizard_agents))
        .route("/api/wizards/agents/login", post(wizard_agent_login))
        // Datasets (Non-destructive)
        .route("/api/datasets", get(datasets_list).post(datasets_upsert))
        .route("/api/datasets/{id}/locations", post(dataset_add_location))
        .route("/api/datasets/locations/{loc_id}/verify", post(dataset_verify_location))
        .route("/api/datasets/{id}/sync-preview", post(dataset_sync_preview))
        .route("/api/datasets/{id}/sync-run", post(dataset_sync_run))
        .route("/api/datasets/locations/{loc_id}/cleanup-check", get(dataset_cleanup_check))
        // Studies, Plans, Experiments, Stats, Export, L-Chron
        .route("/api/studies", get(studies_list).post(studies_create))
        .route("/api/studies/{sid}", get(studies_get).put(studies_update).delete(studies_delete))
        .route("/api/studies/{sid}/plans", post(study_add_plan))
        .route("/api/studies/{sid}/experiments", post(study_add_experiment))
        .route("/api/studies/{sid}/experiments/{eid}/fork", post(study_fork_experiment))
        .route("/api/studies/{sid}/experiments/{eid}/runs", post(study_add_run))
        .route("/api/studies/{sid}/thoughts", post(study_add_thought))
        .route("/api/studies/{sid}/tables", put(study_put_tables))
        .route("/api/studies/{sid}/blocks", put(study_put_blocks))
        .route("/api/studies/{sid}/timeline", post(study_add_step))
        .route("/api/studies/{sid}/timeline/{step}", put(study_step_why))
        .route("/api/studies/{sid}/stats", get(study_stats))
        .route("/api/studies/{sid}/export/lore-json", get(study_export_lore_json))
        .route("/api/studies/{sid}/sync-chron", post(study_sync_chron))
        .route("/api/studies/{sid}/chron-bind", post(study_chron_bind))
        .route("/api/studies/{sid}/repo/create-private", post(study_create_private_repo))
        // IDE Workbench
        .route("/api/ide/tree", get(ide_tree))
        .route("/api/ide/browse", get(ide_browse))
        .route("/api/ide/mkdir", post(ide_mkdir))
        .route("/api/ide/file", get(ide_read_file).put(ide_write_file))
        .route("/api/ide/search", get(ide_search))
        .route("/api/ide/git/status", get(ide_git_status))
        .route("/api/ide/git/diff", get(ide_git_diff))
        .route("/api/ide/git/commit", post(ide_git_commit))
        .route("/api/ide/git/push", post(ide_git_push))
        // Terminal & Agent
        .route("/api/terminal/sessions", get(term_list).post(term_create))
        .route("/api/terminal/sessions/{tid}/exec", post(term_exec))
        .route("/api/agent/run", post(agent_run))
        // Multi-source Study Creation (L-Echo, L-Council, L-Chron)
        .route("/api/sources/council", get(sources_council))
        .route("/api/sources/chron", get(sources_chron))
        .route("/api/sources/echo-draft", get(sources_echo_draft_get).post(sources_echo_draft_set))
        .route("/api/sources/open-app", post(sources_open_app));

    let theme = Router::new()
        .route("/prefs.css", get(prefs_css))
        .route("/prefs.js", get(prefs_js))
        .route("/theme.css", get(theme_css))
        .route("/theme.js", get(theme_js))
        .route("/api/theme", get(theme_get).put(theme_put));

    let mut focus = lore_shell::focus::Focus::new(APP_ID, "L-Lab")
        .with_host(LabEchoHost::new(shared.clone()));
    if shared.isolated {
        focus = focus.with_echo(Arc::new(|| None));
    }
    let home = shared.home.clone().unwrap_or_default();
    let mut engines = lore_engines::Engines::new(home, SERVICE, TASKS);
    if shared.isolated {
        engines = engines.isolated();
        engines.install_routing = false;
    }

    uploads::ensure_ticker(shared.clone());
    let at = shared.chron_dir.as_ref().map_or_else(lore_chron::research_http::At::none, lore_chron::research_http::At::dir);
    shell_files(api)
        .merge(lore_chron::research_http::router(at.clone()))
        .merge(research::routes().layer(axum::Extension(at)))
        .merge(
            chat::routes()
                .merge(clis::routes())
                .merge(term::routes())
                .merge(uploads::routes())
                .merge(folder_study::inspect_routes())
                .layer(axum::middleware::from_fn(cors::own_page)),
        )
        .merge(folder_study::routes())
        .merge(council::routes())
        .merge(results::routes())
        .merge(theme)
        .merge(lore_engines::router(engines))
        .merge(lore_shell::focus::router(focus))
        .with_state(shared)
        .fallback_service(web)
        .layer(axum::middleware::from_fn(cors::origins))
}

pub async fn bind(
    shared: Shared,
    port: u16,
) -> std::io::Result<(
    std::net::SocketAddr,
    impl std::future::Future<Output = std::io::Result<()>>,
)> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    if !shared.isolated {
        lore_home::ports::register(APP_ID, addr.port());
    }
    let app = router(shared);
    Ok((addr, async move { axum::serve(listener, lore_shell::guard::this_machine_only(app)).await }))
}

// ───────────────────────────── Shared Theme Routes ─────────────────────────────

async fn prefs_css(State(s): State<Shared>) -> impl IntoResponse {
    let css = s
        .home
        .as_ref()
        .map(|h| h.prefs().fonts.css())
        .unwrap_or_default();
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        css,
    )
}

async fn prefs_js(State(s): State<Shared>) -> impl IntoResponse {
    let theme = s.home.as_ref().and_then(|h| h.theme());
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        format!("window.LORE_PREFS = {};\n", json!({ "theme": theme })),
    )
}

async fn theme_css() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        lore_home::theme::CSS,
    )
}

async fn theme_js(State(s): State<Shared>) -> impl IntoResponse {
    let body = s
        .home
        .as_ref()
        .map(lore_home::theme::script)
        .unwrap_or_else(|| {
            // Standalone fallback when running without LoreForge home (e.g. isolated test)
            "(()=>{const t=localStorage.getItem('lore.theme')||'ice';document.documentElement.setAttribute('data-theme',t);})();".into()
        });
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
}

async fn theme_get(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "theme": s.home.as_ref().and_then(|h| h.theme()) }))
}

async fn theme_put(State(s): State<Shared>, Json(b): Json<Value>) -> Res<Value> {
    let Some(home) = &s.home else {
        return Err(ApiError::internal("找不到 LoreForge 資料夾，主題沒有儲存"));
    };
    let t = home
        .set_theme(b["theme"].as_str().unwrap_or_default())
        .map_err(|e| ApiError::bad(e.to_string()))?;
    Ok(Json(json!({ "theme": t })))
}

// ───────────────────────────── Overview & Deck ─────────────────────────────

async fn overview(State(s): State<Shared>) -> Res<Value> {
    let hosts = s.store.list_hosts()?;
    let mut metrics = vec![None; hosts.len()];
    let mut set = tokio::task::JoinSet::new();
    for (idx, h) in hosts.iter().cloned().enumerate() {
        let backend = s.hosts_backend.clone();
        set.spawn(async move {
            let m = tokio::time::timeout(
                std::time::Duration::from_secs(4),
                backend.probe_metrics(&h),
            )
            .await
            .unwrap_or_else(|_| HostMetrics {
                host_id: h.id.clone(),
                online: false,
                checked_at: chrono::Utc::now().to_rfc3339(),
                cpu_pct: None,
                ram_used_gb: None,
                ram_total_gb: None,
                disk_used_gb: None,
                disk_total_gb: None,
                disk_mount: String::new(),
                gpus: vec![],
                active_tmux: vec![],
                error: Some("連線逾時（>4s）".into()),
            });
            (idx, m)
        });
    }
    while let Some(res) = set.join_next().await {
        if let Ok((idx, m)) = res {
            metrics[idx] = Some(m);
        }
    }
    let metrics: Vec<HostMetrics> = metrics.into_iter().flatten().collect();

    let studies = s.store.list_studies()?;
    let mut study_cards = Vec::new();
    for st in &studies {
        if let Ok(bundle) = s.store.load_study(&st.id) {
            let stats = summarize_study(&bundle, None);
            let done = bundle
                .experiments
                .iter()
                .filter(|e| e.status == RunStatus::Done)
                .count();
            let pending = bundle
                .experiments
                .iter()
                .filter(|e| matches!(e.status, RunStatus::Planned | RunStatus::Running))
                .count();
            study_cards.push(json!({
                "study": st,
                "exp_total": bundle.experiments.len(),
                "exp_done": done,
                "exp_pending": pending,
                "latest_plan_version": bundle.plans.last().map(|p| p.version).unwrap_or(0),
                "stats": stats,
            }));
        }
    }
    let datasets = s.store.list_datasets()?;
    let locations = s.store.list_locations()?;
    // Keep initial live-mode overview instant (<150ms): GitHub & AI CLI status
    // load on demand inside Gear -> 連線 so startup never stalls on network/CLI probes.
    let (gh, agents) = if s.mock_mode {
        let gh = s.agents_backend.github_status().await;
        let local_host = hosts
            .iter()
            .find(|h| h.kind == HostKind::LocalMac)
            .cloned()
            .unwrap_or_else(|| lb_core::fake::sample_hosts()[0].clone());
        let agents = s.agents_backend.detect_agents(&local_host).await;
        (gh, agents)
    } else {
        (
            GithubStatus {
                gh_installed: false,
                authenticated: false,
                username: None,
                ssh_ok: false,
                detail: "點「設定 → 連線 → GitHub」檢查狀態".into(),
                next_step: None,
            },
            vec![],
        )
    };
    let ssh_keys = s.hosts_backend.list_ssh_keys().await.unwrap_or_default();

    let remote_ready = hosts.iter().any(|h| h.kind != HostKind::LocalMac);
    let agent_ready = agents.iter().any(|a| a.installed && a.logged_in);

    Ok(Json(json!({
        "mock_mode": s.mock_mode,
        "hosts": hosts,
        "metrics": metrics,
        "studies": study_cards,
        "dataset_count": datasets.len(),
        "location_count": locations.len(),
        "setup": {
            "ssh_ready": !ssh_keys.is_empty(),
            "remote_host_ready": remote_ready,
            "github_ready": gh.authenticated || gh.ssh_ok,
            "agent_ready": agent_ready,
        },
        "github": gh,
        "agents": agents,
    })))
}

async fn deck_summary(State(s): State<Shared>) -> Res<DeckSummary> {
    // what ended while the app was closed is not shown as running
    research::refresh_all(&s, &research::at(s.chron_dir.as_deref())).await?;
    let hosts = s.store.list_hosts()?;
    let mut hosts_online = 0usize;
    for h in &hosts {
        if s.hosts_backend.probe_metrics(h).await.online {
            hosts_online += 1;
        }
    }
    let studies = s.store.list_studies()?;
    let mut active_runs = Vec::new();
    let mut alert_count = 0usize;
    for st in &studies {
        let loaded = s.store.load_study(&st.id);
        // a study nobody can read may hold a failed run
        alert_count += usize::from(loaded.is_err());
        if let Ok(bundle) = loaded {
            for exp in &bundle.experiments {
                for r in &exp.runs {
                    if r.anomaly.is_some() || r.status == RunStatus::Failed {
                        alert_count += 1;
                    }
                    if r.status == RunStatus::Running {
                        let host_name = hosts
                            .iter()
                            .find(|h| h.id == r.host_id)
                            .map(|h| h.name.clone())
                            .unwrap_or_else(|| r.host_id.clone());
                        active_runs.push(DeckRunItem {
                            study_id: st.id.clone(),
                            study_name: st.name.clone(),
                            exp_id: exp.id.clone(),
                            exp_title: exp.title.clone(),
                            host_name,
                            latest_metric: r
                                .final_metrics
                                .get(&exp.primary_metric)
                                .map(|v| format!("{v:.2}"))
                                .unwrap_or_else(|| "?".into()),
                            anomaly: r.anomaly.clone(),
                        });
                    }
                }
            }
        }
    }
    Ok(Json(DeckSummary {
        running_count: active_runs.len(),
        alert_count,
        hosts_online,
        hosts_total: hosts.len(),
        active_runs,
    }))
}

// ───────────────────────────── Hosts ─────────────────────────────

async fn hosts_list(State(s): State<Shared>) -> Res<Value> {
    let hosts = s.store.list_hosts()?;
    let mut metrics = Vec::with_capacity(hosts.len());
    for h in &hosts {
        metrics.push(s.hosts_backend.probe_metrics(h).await);
    }
    Ok(Json(json!({ "hosts": hosts, "metrics": metrics })))
}

async fn hosts_upsert(State(s): State<Shared>, Json(mut host): Json<HostConfig>) -> Res<HostConfig> {
    if host.id.trim().is_empty() {
        host.id = format!("host-{}", chrono::Utc::now().timestamp() % 100000);
    }
    if host.name.trim().is_empty() {
        return Err(ApiError::bad("請輸入主機名稱"));
    }
    Ok(Json(s.store.upsert_host(host)?))
}

async fn hosts_delete(State(s): State<Shared>, AxPath(id): AxPath<String>) -> Res<Value> {
    s.store.delete_host(&id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn hosts_diagnose(State(s): State<Shared>, AxPath(id): AxPath<String>) -> Res<DiagnosticReport> {
    let host = find_host(&s, &id)?;
    Ok(Json(s.hosts_backend.diagnose_host(&host).await))
}

async fn hosts_metrics(State(s): State<Shared>, AxPath(id): AxPath<String>) -> Res<HostMetrics> {
    let host = find_host(&s, &id)?;
    Ok(Json(s.hosts_backend.probe_metrics(&host).await))
}

fn find_host(s: &AppState, id: &str) -> Result<HostConfig, ApiError> {
    s.store
        .list_hosts()?
        .into_iter()
        .find(|h| h.id == id)
        .ok_or_else(|| ApiError::not_found(format!("找不到主機 {id}")))
}

// ───────────────────────────── Guided Wizards ─────────────────────────────

async fn wizard_ssh_keys(State(s): State<Shared>) -> Res<Vec<SshKeyInfo>> {
    let keys = s
        .hosts_backend
        .list_ssh_keys()
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(keys))
}

#[derive(Deserialize)]
struct KeygenReq {
    name: String,
    #[serde(default)]
    comment: String,
}

async fn wizard_ssh_keygen(State(s): State<Shared>, Json(req): Json<KeygenReq>) -> Res<SshKeyInfo> {
    let comment = if req.comment.trim().is_empty() {
        "lorelab".into()
    } else {
        req.comment
    };
    let key = s
        .hosts_backend
        .generate_ssh_key(&req.name, &comment)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(key))
}

async fn wizard_ssh_config_hosts(State(s): State<Shared>) -> Res<Vec<SshConfigEntry>> {
    if s.mock_mode {
        return Ok(Json(Vec::new()));
    }
    Ok(Json(lb_ssh::read_local_ssh_config_entries().map_err(ApiError::internal)?))
}

async fn wizard_ssh_config_sync(State(s): State<Shared>) -> Res<Value> {
    let hosts = s.store.list_hosts()?;
    let msg = s
        .hosts_backend
        .sync_ssh_config(&hosts)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "message": msg })))
}

async fn wizard_github_status(State(s): State<Shared>) -> Res<GithubStatus> {
    Ok(Json(s.agents_backend.github_status().await))
}

async fn wizard_github_accounts(State(s): State<Shared>) -> Res<Value> {
    if s.mock_mode {
        return Ok(Json(json!({ "accounts": ["ellrin"] })));
    }
    let accounts = lore_gitsync::Gh::default().accounts().await;
    Ok(Json(json!({ "accounts": accounts })))
}

async fn wizard_github_login(State(s): State<Shared>) -> Res<LoginGuidance> {
    Ok(Json(s.agents_backend.start_github_login().await))
}

async fn wizard_github_repos(State(s): State<Shared>) -> Res<Vec<GithubRepoItem>> {
    let repos = s
        .agents_backend
        .list_github_repos()
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(repos))
}

#[derive(Deserialize)]
struct CloneReq {
    host_id: String,
    ssh_url: String,
    dest_dir: String,
}

async fn wizard_github_clone(State(s): State<Shared>, Json(req): Json<CloneReq>) -> Res<Value> {
    let host = find_host(&s, &req.host_id)?;
    let msg = s
        .agents_backend
        .clone_github_repo(&host, &req.ssh_url, &req.dest_dir)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "message": msg })))
}

#[derive(Deserialize)]
struct HostQuery {
    #[serde(default)]
    host_id: String,
}

async fn wizard_agents(State(s): State<Shared>, Query(q): Query<HostQuery>) -> Res<Vec<AgentStatus>> {
    let hosts = s.store.list_hosts()?;
    let host = if q.host_id.is_empty() {
        hosts
            .into_iter()
            .next()
            .ok_or_else(|| ApiError::not_found("沒有可用主機"))?
    } else {
        find_host(&s, &q.host_id)?
    };
    Ok(Json(s.agents_backend.detect_agents(&host).await))
}

#[derive(Deserialize)]
struct AgentLoginReq {
    host_id: String,
    kind: AgentKind,
}

async fn wizard_agent_login(
    State(s): State<Shared>,
    Json(req): Json<AgentLoginReq>,
) -> Res<LoginGuidance> {
    let host = find_host(&s, &req.host_id)?;
    Ok(Json(s.agents_backend.start_agent_login(&host, req.kind).await))
}

// ───────────────────────────── Datasets ─────────────────────────────

async fn datasets_list(State(s): State<Shared>) -> Res<Value> {
    let datasets = s.store.list_datasets()?;
    let locations = s.store.list_locations()?;
    let hosts = s.store.list_hosts()?;
    Ok(Json(json!({
        "datasets": datasets,
        "locations": locations,
        "hosts": hosts,
    })))
}

pub(crate) async fn datasets_upsert(State(s): State<Shared>, Json(mut ds): Json<Dataset>) -> Res<Dataset> {
    if ds.id.trim().is_empty() {
        ds.id = format!("ds_{}", chrono::Utc::now().timestamp() % 100000);
    }
    if ds.name.trim().is_empty() {
        return Err(ApiError::bad("請輸入資料集名稱"));
    }
    Ok(Json(s.store.upsert_dataset(ds)?))
}

pub(crate) async fn dataset_add_location(
    State(s): State<Shared>,
    AxPath(dataset_id): AxPath<String>,
    Json(mut loc): Json<DatasetLocation>,
) -> Res<DatasetLocation> {
    loc.dataset_id = dataset_id;
    if loc.id.trim().is_empty() {
        loc.id = format!("loc_{}", chrono::Utc::now().timestamp() % 100000);
    }
    if loc.path.trim().is_empty() {
        return Err(ApiError::bad("請填寫該主機上的原始路徑"));
    }
    // only 「驗證」 looks at the folder: what was seen is never taken from the request
    let seen = s
        .store
        .list_locations()?
        .into_iter()
        .find(|l| l.id == loc.id && l.host_id == loc.host_id && l.path == loc.path);
    (loc.status, loc.verified_at, loc.file_count, loc.bytes, loc.fingerprint) = match seen {
        Some(l) => (l.status, l.verified_at, l.file_count, l.bytes, l.fingerprint),
        None => (LocationStatus::Unchecked, None, None, None, String::new()),
    };
    Ok(Json(s.store.upsert_location(loc)?))
}

async fn dataset_verify_location(
    State(s): State<Shared>,
    AxPath(loc_id): AxPath<String>,
) -> Res<DatasetLocation> {
    let locs = s.store.list_locations()?;
    let mut loc = locs
        .into_iter()
        .find(|l| l.id == loc_id)
        .ok_or_else(|| ApiError::not_found("找不到此資料位置"))?;
    let host = find_host(&s, &loc.host_id)?;
    match s.hosts_backend.verify_dataset_path(&host, &loc.path).await {
        Ok((cnt, bytes, fp)) => {
            loc.file_count = Some(cnt);
            loc.bytes = Some(bytes);
            loc.fingerprint = fp;
            loc.status = LocationStatus::Verified;
            loc.verified_at = Some(chrono::Utc::now().to_rfc3339());
        }
        // the screen says 「驗證通過」 for every success answer, so a missing folder is an error
        Err(e) if e.starts_with("找不到資料集路徑") => {
            loc.status = LocationStatus::Missing;
            loc.verified_at = Some(chrono::Utc::now().to_rfc3339());
            s.store.upsert_location(loc)?;
            return Err(ApiError::not_found(format!("{e}。已標為缺漏，請確認路徑或重新同步")));
        }
        // not looked at: the record stays as it was
        Err(e) => return Err(ApiError { status: StatusCode::BAD_GATEWAY, message: e }),
    }
    Ok(Json(s.store.upsert_location(loc)?))
}

#[derive(Deserialize)]
struct SyncReq {
    from_location_id: String,
    to_host_id: String,
    to_path: String,
}

async fn dataset_sync_preview(
    State(s): State<Shared>,
    AxPath(dataset_id): AxPath<String>,
    Json(req): Json<SyncReq>,
) -> Res<SyncPreview> {
    let locs = s.store.list_locations()?;
    let src_loc = locs
        .into_iter()
        .find(|l| l.id == req.from_location_id && l.dataset_id == dataset_id)
        .ok_or_else(|| ApiError::not_found("找不到來源資料位置"))?;
    let from_host = find_host(&s, &src_loc.host_id)?;
    let to_host = find_host(&s, &req.to_host_id)?;
    let preview = s
        .hosts_backend
        .preview_sync(&dataset_id, &from_host, &src_loc.path, &to_host, &req.to_path)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(preview))
}

async fn dataset_sync_run(
    State(s): State<Shared>,
    AxPath(dataset_id): AxPath<String>,
    Json(req): Json<SyncReq>,
) -> Res<Value> {
    let locs = s.store.list_locations()?;
    let src_loc = locs
        .into_iter()
        .find(|l| l.id == req.from_location_id && l.dataset_id == dataset_id)
        .ok_or_else(|| ApiError::not_found("找不到來源資料位置"))?;
    let from_host = find_host(&s, &src_loc.host_id)?;
    let to_host = find_host(&s, &req.to_host_id)?;
    let message = s
        .hosts_backend
        .run_sync(&from_host, &src_loc.path, &to_host, &req.to_path)
        .await
        .map_err(ApiError::bad)?;

    // rsync ending well is not yet the copy being there: look at both ends
    let there = s.hosts_backend.verify_dataset_path(&to_host, &req.to_path).await;
    let here = s.hosts_backend.verify_dataset_path(&from_host, &src_loc.path).await;
    let problem = match (&here, &there) {
        (_, Err(e)) => Some(format!("傳完了，但無法確認目標：{e}。請到資料集按「驗證」")),
        (Err(e), _) => Some(format!("傳完了，但無法確認來源：{e}。請到資料集按「驗證」")),
        // the mock's fingerprint depends on the path, not on the files
        (Ok(a), Ok(b)) if a.0 != b.0 || (!s.mock_mode && a.2 != b.2) => {
            Some(format!("目標和來源不一樣（來源 {} 個檔案、目標 {} 個），請檢查目標資料夾後再同步一次", a.0, b.0))
        }
        _ => None,
    };
    // a place already on record keeps its id, role and protection
    let mut loc = s
        .store
        .list_locations()?
        .into_iter()
        .find(|l| l.dataset_id == dataset_id && l.host_id == to_host.id && l.path == req.to_path)
        .unwrap_or_else(|| DatasetLocation {
            id: format!("loc_{}", chrono::Utc::now().timestamp_millis()),
            dataset_id,
            host_id: to_host.id,
            path: req.to_path,
            role: LocationRole::HotCache,
            file_count: None,
            bytes: None,
            fingerprint: String::new(),
            verified_at: None,
            status: LocationStatus::Unchecked,
            protected: false,
        });
    match there {
        Ok((count, bytes, fingerprint)) => {
            (loc.file_count, loc.bytes, loc.fingerprint) = (Some(count), Some(bytes), fingerprint);
            loc.verified_at = Some(chrono::Utc::now().to_rfc3339());
            loc.status = if problem.is_none() { LocationStatus::Verified } else { LocationStatus::Stale };
        }
        Err(_) => loc.status = LocationStatus::Unchecked,
    }
    let new_loc = s.store.upsert_location(loc)?;
    if let Some(problem) = problem {
        return Err(ApiError { status: StatusCode::BAD_GATEWAY, message: problem });
    }
    Ok(Json(json!({ "message": message, "location": new_loc })))
}

async fn dataset_cleanup_check(
    State(s): State<Shared>,
    AxPath(loc_id): AxPath<String>,
) -> Res<CleanupCheck> {
    Ok(Json(s.store.check_cleanup(&loc_id)?))
}

// ───────────────────────────── Studies & Experiments ─────────────────────────────

async fn studies_list(State(s): State<Shared>) -> Res<Vec<Study>> {
    Ok(Json(s.store.list_studies()?))
}

#[derive(Deserialize)]
pub(crate) struct CreateStudyReq {
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub default_host_id: Option<String>,
    #[serde(default)]
    pub work_dir: Option<String>,
    #[serde(default)]
    pub paper_name: Option<String>,
    #[serde(default)]
    pub chron_project_id: Option<String>,
    #[serde(default)]
    pub notes_markdown: Option<String>,
    #[serde(default)]
    pub initial_exp_title: Option<String>,
    #[serde(default)]
    pub initial_experiments: Option<Vec<String>>,
    #[serde(default)]
    pub primary_metric: Option<String>,
    #[serde(default)]
    pub primary_unit: Option<String>,
}

/// `study_<seconds>`, moved on when that one is taken: a second study must not overwrite the first.
fn new_study_id(s: &AppState) -> String {
    let mut n = chrono::Utc::now().timestamp();
    while s.store.data_dir.join("studies").join(format!("study_{n}")).exists() {
        n += 1;
    }
    format!("study_{n}")
}

pub(crate) async fn studies_create(State(s): State<Shared>, Json(req): Json<CreateStudyReq>) -> Res<StudyBundle> {
    if req.name.trim().is_empty() {
        return Err(ApiError::bad("請輸入研究名稱"));
    }
    let now = chrono::Utc::now().to_rfc3339();
    let id = new_study_id(&s);
    let summary = req.summary.trim().to_string();
    let metric = req
        .primary_metric
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or("")
        .to_string();
    let unit = req
        .primary_unit
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .unwrap_or("")
        .to_string();
    let initial_metrics_plan = if metric.is_empty() {
        vec![]
    } else if unit.is_empty() {
        vec![metric.clone()]
    } else {
        vec![format!("{metric} ({unit})")]
    };
    let custom_md = req
        .notes_markdown
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(ToString::to_string);
    let plans = if let Some(md) = custom_md {
        vec![PlanVersion {
            version: 1,
            created_at: now.clone(),
            title: format!("{} 筆記 v1", req.name.trim()),
            hypothesis: summary.clone(),
            variables: vec![],
            metrics_plan: initial_metrics_plan.clone(),
            markdown: md,
            synced_hosts: vec![],
        }]
    } else if summary.is_empty() {
        vec![]
    } else {
        vec![PlanVersion {
            version: 1,
            created_at: now.clone(),
            title: format!("{} 筆記 v1", req.name.trim()),
            hypothesis: summary.clone(),
            variables: vec![],
            metrics_plan: initial_metrics_plan,
            markdown: format!("# {}\n\n{}\n", req.name.trim(), summary),
            synced_hosts: vec![],
        }]
    };
    let mut exp_titles: Vec<String> = req
        .initial_experiments
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if exp_titles.is_empty() {
        if let Some(title) = req
            .initial_exp_title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            exp_titles.push(title.to_string());
        }
    }
    let experiments: Vec<Experiment> = exp_titles
        .into_iter()
        .enumerate()
        .map(|(i, title)| Experiment {
            id: format!("E{}", i + 1),
            title,
            change: if i == 0 { "初始基準設定".into() } else { "對照改進組".into() },
            purpose: summary.clone(),
            purpose_sure: true,
            mode: None,
            parent_id: if i == 0 { None } else { Some(format!("E{i}")) },
            primary_metric: metric.clone(),
            primary_unit: unit.clone(),
            decimals: 2,
            higher_is_better: true,
            status: RunStatus::Planned,
            runs: vec![],
            manual_result: None,
        })
        .collect();
    let bundle = StudyBundle {
        study: Study {
            id,
            name: req.name.trim().to_string(),
            summary,
            created_at: now.clone(),
            updated_at: now,
            chron_project_id: req.chron_project_id.filter(|x| !x.trim().is_empty()),
            paper_name: req.paper_name,
            repo_url: None,
            repo_branch: None,
            default_host_id: req.default_host_id,
            work_dir: req.work_dir,
            dataset_bindings: BTreeMap::new(),
            chron_auto_sync: true,
        },
        plans,
        experiments,
        timeline: vec![],
        thoughts: vec![],
        tables: vec![],
        blocks: default_blocks(),
    };
    s.store.save_study(&bundle)?;
    Ok(Json(bundle))
}

async fn studies_get(State(s): State<Shared>, AxPath(sid): AxPath<String>) -> Res<Value> {
    let mut bundle = s.store.load_study(&sid)?;
    show_size(&s, &mut bundle)?;
    let stats = summarize_study(&bundle, None);
    let host_id = bundle
        .study
        .default_host_id
        .as_deref()
        .unwrap_or("mac-local");
    let resolved_paths = s.store.resolve_study_paths(&bundle.study, host_id)?;
    let paths_json: Vec<Value> = resolved_paths
        .into_iter()
        .map(|(alias, ds, loc)| {
            json!({
                "alias": alias,
                "dataset": ds,
                "location": loc,
            })
        })
        .collect();
    Ok(Json(json!({
        "experiments": &bundle.experiments,
        "bundle": &bundle,
        "stats": stats,
        "resolved_paths": paths_json,
    })))
}

#[derive(Deserialize)]
struct UpdateStudyReq {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    default_host_id: Option<String>,
    #[serde(default)]
    work_dir: Option<String>,
    #[serde(default)]
    chron_project_id: Option<String>,
    #[serde(default)]
    dataset_bindings: Option<BTreeMap<String, String>>,
}

async fn studies_update(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(req): Json<UpdateStudyReq>,
) -> Res<StudyBundle> {
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    if let Some(n) = req.name {
        let t = n.trim();
        if !t.is_empty() {
            bundle.study.name = t.to_string();
        }
    }
    if let Some(sum) = req.summary {
        bundle.study.summary = sum.trim().to_string();
    }
    if let Some(hid) = req.default_host_id {
        let t = hid.trim();
        bundle.study.default_host_id = if t.is_empty() { None } else { Some(t.to_string()) };
    }
    if let Some(wd) = req.work_dir {
        let t = wd.trim();
        bundle.study.work_dir = if t.is_empty() { None } else { Some(t.to_string()) };
    }
    if let Some(pid) = req.chron_project_id {
        let t = pid.trim();
        bundle.study.chron_project_id = if t.is_empty() { None } else { Some(t.to_string()) };
    }
    if let Some(bindings) = req.dataset_bindings {
        bundle.study.dataset_bindings = bindings;
    }
    bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
    s.store.save_study(&bundle)?;
    Ok(Json(bundle))
}

async fn studies_delete(State(s): State<Shared>, AxPath(sid): AxPath<String>) -> Res<Value> {
    let _w = research::WRITE.lock().await;
    s.store.delete_study(&sid)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AddPlanReq {
    title: String,
    #[serde(default)]
    hypothesis: String,
    #[serde(default)]
    variables: Vec<String>,
    #[serde(default)]
    metrics_plan: Vec<String>,
    markdown: String,
    #[serde(default)]
    sync_host_id: Option<String>,
}

async fn study_add_plan(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(req): Json<AddPlanReq>,
) -> Res<Value> {
    let bundle = s.store.load_study(&sid)?;
    let mut synced_hosts = Vec::new();
    let mut sync_note: Option<String> = None;

    if let Some(hid) = req.sync_host_id.as_deref().map(str::trim).filter(|x| !x.is_empty()) {
        let found = find_host(&s, hid);
        if found.is_err() {
            sync_note = Some(format!("只存在本機，沒有同步：找不到主機 {hid}，請重新選主機"));
        }
        if let Ok(host) = found {
            let base = bundle
                .study
                .work_dir
                .as_deref()
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| host.work_root.as_str());
            let target = format!("{}/L-LAB-NOTES.md", base.trim_end_matches('/'));
            match s.hosts_backend.write_file(&host, &target, &req.markdown).await {
                Ok(()) => {
                    synced_hosts.push(host.id.clone());
                    sync_note = Some(format!("已存本機並同步至 {}:{target}", host.name));
                }
                Err(e) => {
                    sync_note = Some(format!("只存在本機，沒有同步到 {}：{e}。連上後再按一次", host.name));
                }
            }
        }
    }

    // read again: a run may have been written while the host was being reached
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    let version = bundle.plans.last().map(|p| p.version + 1).unwrap_or(1);
    let plan = PlanVersion {
        version,
        created_at: chrono::Utc::now().to_rfc3339(),
        title: req.title.trim().to_string(),
        hypothesis: req.hypothesis.trim().to_string(),
        variables: req.variables,
        metrics_plan: req.metrics_plan,
        markdown: req.markdown,
        synced_hosts,
    };
    if !plan.hypothesis.is_empty() {
        bundle.study.summary = plan.hypothesis.clone();
    }
    bundle.plans.push(plan.clone());
    bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
    s.store.save_study(&bundle)?;
    Ok(Json(json!({
        "plan": plan,
        "message": sync_note.unwrap_or_else(|| format!("已存本機（筆記 v{}）", plan.version)),
    })))
}

#[derive(Deserialize)]
struct AddExpReq {
    title: String,
    #[serde(default)]
    change: String,
    #[serde(default)]
    purpose: String,
    #[serde(default)]
    parent_id: Option<String>,
    #[serde(default)]
    primary_metric: String,
    #[serde(default)]
    primary_unit: String,
}

async fn study_add_experiment(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(req): Json<AddExpReq>,
) -> Res<Experiment> {
    if req.title.trim().is_empty() {
        return Err(ApiError::bad("請填寫實驗標題"));
    }
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    let inherited = bundle
        .experiments
        .iter()
        .find(|e| !e.primary_metric.trim().is_empty());
    let primary_metric = if !req.primary_metric.trim().is_empty() {
        req.primary_metric.trim().to_string()
    } else {
        inherited
            .map(|e| e.primary_metric.clone())
            .unwrap_or_default()
    };
    let primary_unit = if !req.primary_unit.trim().is_empty() {
        req.primary_unit.trim().to_string()
    } else if req.primary_metric.trim().is_empty() {
        inherited
            .map(|e| e.primary_unit.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let next_num = bundle.experiments.len() + 1;
    let exp = Experiment {
        id: format!("E{next_num}"),
        title: req.title.trim().to_string(),
        change: req.change.trim().to_string(),
        purpose: req.purpose.trim().to_string(),
        purpose_sure: !req.purpose.trim().is_empty(),
        mode: None,
        parent_id: req.parent_id,
        primary_metric,
        primary_unit,
        decimals: 2,
        higher_is_better: true,
        status: RunStatus::Planned,
        runs: vec![],
        manual_result: None,
    };
    bundle.experiments.push(exp.clone());
    bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
    s.store.save_study(&bundle)?;
    Ok(Json(exp))
}

#[derive(Deserialize)]
struct ForkReq {
    title: String,
    change: String,
    #[serde(default)]
    purpose: String,
}

async fn study_fork_experiment(
    State(s): State<Shared>,
    AxPath((sid, eid)): AxPath<(String, String)>,
    Json(req): Json<ForkReq>,
) -> Res<Experiment> {
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    let parent = bundle
        .experiments
        .iter()
        .find(|e| e.id == eid)
        .cloned()
        .ok_or_else(|| ApiError::not_found(format!("找不到父實驗 {eid}")))?;
    let next_id = format!("E{}", bundle.experiments.len() + 1);
    let forked = Experiment {
        id: next_id.clone(),
        title: if req.title.trim().is_empty() {
            format!("{}（延伸）", parent.title)
        } else {
            req.title.trim().to_string()
        },
        change: req.change.trim().to_string(),
        purpose: if req.purpose.trim().is_empty() {
            parent.purpose.clone()
        } else {
            req.purpose.trim().to_string()
        },
        purpose_sure: true,
        mode: parent.mode.clone(),
        parent_id: Some(parent.id.clone()),
        primary_metric: parent.primary_metric.clone(),
        primary_unit: parent.primary_unit.clone(),
        decimals: parent.decimals,
        higher_is_better: parent.higher_is_better,
        status: RunStatus::Planned,
        runs: vec![],
        manual_result: None,
    };
    bundle.experiments.push(forked.clone());
    let next_step = bundle.timeline.len() + 1;
    bundle.timeline.push(TimelineRecord {
        step: next_step,
        what: format!("從 {} 分支出 {}「{}」", parent.id, next_id, forked.title),
        observed: "建立新對照輪次（待執行）".into(),
        changed: forked.change.clone(),
        exp_id: Some(next_id),
        at: chrono::Utc::now().to_rfc3339(),
        why: forked.purpose.trim().to_string(),
        about: "experiments".into(),
        by: "author".into(),
        ..Default::default()
    });
    bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
    s.store.save_study(&bundle)?;
    Ok(Json(forked))
}

async fn study_add_run(
    State(s): State<Shared>,
    AxPath((sid, eid)): AxPath<(String, String)>,
    Json(mut run): Json<RunRecord>,
) -> Res<RunRecord> {
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    let exp = bundle
        .experiments
        .iter_mut()
        .find(|e| e.id == eid)
        .ok_or_else(|| ApiError::not_found(format!("找不到實驗 {eid}")))?;
    if run.id.trim().is_empty() {
        run.id = format!("run_{}_{}", eid.to_lowercase(), exp.runs.len() + 1);
    }
    run.exp_id = eid;
    if run.status == RunStatus::Done {
        exp.status = RunStatus::Done;
    } else if run.status == RunStatus::Running {
        exp.status = RunStatus::Running;
    }
    exp.runs.push(run.clone());
    bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
    s.store.save_study(&bundle)?;
    Ok(Json(run))
}

#[derive(Deserialize)]
struct AddThoughtReq {
    text: String,
    #[serde(default)]
    about: Vec<String>,
}

async fn study_add_thought(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(req): Json<AddThoughtReq>,
) -> Res<ThoughtRecord> {
    if req.text.trim().is_empty() {
        return Err(ApiError::bad("請填寫觀察與反思內容"));
    }
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    let th = ThoughtRecord {
        id: format!("th_{}", bundle.thoughts.len() + 1),
        created_at: chrono::Utc::now().to_rfc3339(),
        text: req.text.trim().to_string(),
        about: req.about,
        author: "author".into(),
    };
    bundle.thoughts.push(th.clone());
    bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
    s.store.save_study(&bundle)?;
    Ok(Json(th))
}

async fn study_put_blocks(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(blocks): Json<Vec<Block>>,
) -> Res<Vec<Block>> {
    let mut seen = std::collections::BTreeSet::new();
    if blocks.iter().any(|b| b.id.trim().is_empty() || b.title.trim().is_empty() || !seen.insert(b.id.as_str())) {
        return Err(ApiError::bad("每個區塊都要有名稱，且不能重複"));
    }
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    bundle.blocks = blocks;
    // the page sends back the count it was shown: kept, it would no longer follow the datasets
    let size = known_size(&s, &bundle.study)?;
    for f in bundle.blocks.iter_mut().filter(|b| b.kind == "data").flat_map(|b| &mut b.fields).filter(|f| f.label == "數量" && f.value == size) {
        f.value.clear();
    }
    bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
    s.store.save_study(&bundle)?;
    Ok(Json(bundle.blocks))
}

/// One entry of the timeline: by the author, or by an agent that says so. An empty reason is kept empty.
async fn study_add_step(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(mut step): Json<TimelineRecord>,
) -> Res<TimelineRecord> {
    if step.what.trim().is_empty() {
        return Err(ApiError::bad("請寫做了什麼"));
    }
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    step.step = bundle.timeline.iter().map(|t| t.step).max().unwrap_or(0) + 1;
    if step.at.trim().is_empty() {
        step.at = chrono::Utc::now().to_rfc3339();
    }
    if step.by.trim().is_empty() {
        step.by = "author".into();
    }
    bundle.timeline.push(step.clone());
    bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
    s.store.save_study(&bundle)?;
    Ok(Json(step))
}

#[derive(Deserialize)]
struct StepWhy {
    why: String,
}

/// The author gives a reason that was missing.
async fn study_step_why(State(s): State<Shared>, AxPath((sid, step)): AxPath<(String, usize)>, Json(b): Json<StepWhy>) -> Res<TimelineRecord> {
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    let t = bundle.timeline.iter_mut().find(|t| t.step == step).ok_or_else(|| ApiError::not_found("找不到這一筆"))?;
    t.why = b.why.trim().to_string();
    let t = t.clone();
    s.store.save_study(&bundle)?;
    Ok(Json(t))
}

fn grouped(n: impl ToString) -> String {
    let raw = n.to_string();
    raw.char_indices().flat_map(|(i, c)| (i > 0 && (raw.len() - i) % 3 == 0).then_some(',').into_iter().chain([c])).collect()
}

/// At quit: this process's hold on the shared local model goes.
pub fn quit() {
    lore_llm::shared_runtime::SharedRuntime::shutdown_process();
}

/// 數量 of the data block from the datasets that are registered, when nobody typed one: without it the
/// paper got 999 for a number L-Lab knows. Shown and exported, never saved.
fn known_size(s: &Shared, study: &Study) -> Result<String, ApiError> {
    let bound: std::collections::BTreeSet<&String> = study.dataset_bindings.values().collect();
    let (all, places) = (s.store.list_datasets()?, s.store.list_locations()?);
    let sizes: Vec<String> = all
        .iter()
        .filter(|d| bound.contains(&d.id))
        .filter_map(|d| Some(format!("{} {} 檔", d.name, grouped(places.iter().filter(|l| l.dataset_id == d.id).filter_map(|l| l.file_count).max()?))))
        .collect();
    Ok(sizes.join("、"))
}

fn show_size(s: &Shared, bundle: &mut StudyBundle) -> Result<(), ApiError> {
    let size = known_size(s, &bundle.study)?;
    if let Some(f) = bundle.blocks.iter_mut().filter(|b| b.kind == "data" && b.state.is_empty()).flat_map(|b| &mut b.fields).find(|f| f.label == "數量" && f.value.trim().is_empty()) {
        f.value = size;
    }
    Ok(())
}

async fn study_put_tables(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(tables): Json<Vec<TableSpec>>,
) -> Res<Vec<TableSpec>> {
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    bundle.tables = tables.clone();
    bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
    s.store.save_study(&bundle)?;
    Ok(Json(tables))
}

async fn study_stats(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
) -> Res<lb_core::stats::StudyStatsReport> {
    let bundle = s.store.load_study(&sid)?;
    Ok(Json(summarize_study(&bundle, None)))
}

async fn study_export_lore_json(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
) -> Res<lb_core::lore_json::LoreExportBundle> {
    let mut bundle = s.store.load_study(&sid)?;
    show_size(&s, &mut bundle)?;
    let exported = export_study(&bundle).map_err(ApiError::bad)?;
    Ok(Json(exported))
}

#[derive(Deserialize)]
struct SyncChronReq {
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

async fn study_sync_chron(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(req): Json<SyncChronReq>,
) -> Res<Value> {
    let bundle = s.store.load_study(&sid)?;
    let Some(chron_dir) = &s.chron_dir else {
        if !s.mock_mode {
            return Err(ApiError { status: StatusCode::SERVICE_UNAVAILABLE, message: "沒有同步：找不到 L-Chron 的資料夾，請先開一次 L-Chron".into() });
        }
        return Ok(Json(json!({
            "synced": false,
            "message": "範例模式：沒有寫入 L-Chron",
            "preview_text": format!("【L-Lab】{} 實驗進度更新", bundle.study.name),
        })));
    };
    let pid = req
        .project_id
        .filter(|p| !p.trim().is_empty())
        .or_else(|| bundle.study.chron_project_id.clone())
        .ok_or_else(|| ApiError::bad("請先指定要同步的 L-Chron 專案"))?;
    let report = sync_study_to_chron(chron_dir, &pid, &bundle, req.note.as_deref())
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "synced": true, "report": report })))
}

#[derive(Deserialize)]
pub(crate) struct ChronBindReq {
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub create_name: Option<String>,
    #[serde(default)]
    pub sync: Option<bool>,
}

fn chron_bindings(s: &AppState) -> Option<lore_chron::bindings::Bindings> {
    let chron_dir = s.chron_dir.as_deref()?;
    let local_path = if s.isolated {
        s.store.local_dir.join("chron-local-bindings.json")
    } else {
        lore_chron::bindings::default_local_bindings_path()
            .unwrap_or_else(|| s.store.local_dir.join("chron-local-bindings.json"))
    };
    lore_chron::bindings::Bindings::at(chron_dir, local_path).ok()
}

/// Upsert a `PrivateWork` `RepoBinding` for a study folder, reusing any existing `PrivateWork`
/// `rb_...` id with the same `git_common_dir` / canonical path so repeated binds never create
/// duplicate entries, and surfacing role-isolation errors (e.g. conflict with `PublicDemo`).
fn upsert_study_repo_binding(
    bindings: &lore_chron::bindings::Bindings,
    pid: &str,
    label: &str,
    remote_slug: Option<String>,
    account: Option<String>,
    local_path: &std::path::Path,
) -> Result<(), ApiError> {
    let canon = std::fs::canonicalize(local_path).unwrap_or_else(|_| local_path.to_path_buf());
    let target_common = lore_chron::bindings::git_common_dir_of(&canon);
    let existing_id = bindings
        .view(pid)
        .ok()
        .and_then(|v| {
            v.repos.into_iter().find(|r| {
                r.binding.role == lore_chron::bindings::RepoRole::PrivateWork
                    && r.local.as_ref().is_some_and(|loc| {
                        let loc_canon = std::fs::canonicalize(&loc.path).unwrap_or_else(|_| loc.path.clone());
                        loc_canon == canon
                            || (target_common.is_some()
                                && lore_chron::bindings::git_common_dir_of(&loc_canon) == target_common)
                    })
            })
        })
        .map(|r| r.binding.id)
        .unwrap_or_default();

    let rb = lore_chron::bindings::RepoBinding {
        id: existing_id,
        label: label.to_string(),
        role: lore_chron::bindings::RepoRole::PrivateWork,
        remote_slug,
        account,
        auto_rollup: true,
    };
    bindings
        .upsert_repo(pid, rb, Some(&canon))
        .map(|_| ())
        .map_err(|e| ApiError::bad(format!("無法綁定研究版本庫至 L-Chron：{e}")))
}

/// Bind a study to ANY L-Chron project (existing or newly created) in both `Study.chron_project_id`
/// and `projects/<pid>/bindings.json` (`lore_chron::bindings`), and optionally sync immediately.
/// Fixes LB-5 by providing a single clean flow from the inline picker.
pub(crate) async fn study_chron_bind(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(req): Json<ChronBindReq>,
) -> Res<Value> {
    let _lock = research::WRITE.lock().await;
    let mut bundle = s.store.load_study(&sid)?;
    let prev_pid = bundle.study.chron_project_id.clone();

    let create_name = req.create_name.as_deref().map(str::trim).filter(|n| !n.is_empty());
    let req_pid = req.project_id.as_deref().map(str::trim).filter(|p| !p.is_empty());

    let resolved_pid = if let Some(name) = create_name {
        if let Some(chron_dir) = &s.chron_dir {
            let store = lore_chron::store::Store::open(chron_dir)
                .map_err(|e| ApiError::bad(format!("打不開 L-Chron 資料夾：{e}")))?;
            let _glock = store
                .lock(2000)
                .map_err(|e| ApiError::bad(format!("L-Chron 正被別的程式寫入，請稍後再試（{e}）")))?;
            let pid = lore_chron::ids::new(lore_chron::ids::PROJECT);
            let proj = lore_chron::types::Project {
                id: pid.clone(),
                name: name.to_string(),
                description: bundle.study.summary.clone(),
                tags: vec!["lab".into()],
                created: chrono::Local::now().date_naive(),
                archived: false,
                order: store.projects().map(|l| l.len() as i64).unwrap_or(0),
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            };
            store
                .put_project(&proj)
                .map_err(|e| ApiError::bad(format!("建立 L-Chron 專案失敗：{e}")))?;
            Some(pid)
        } else if s.mock_mode {
            Some(format!("p_mock_{}", chrono::Utc::now().timestamp() % 100000))
        } else {
            return Err(ApiError {
                status: StatusCode::SERVICE_UNAVAILABLE,
                message: "找不到 L-Chron 的資料夾，請先開一次 L-Chron".into(),
            });
        }
    } else if let Some(pid) = req_pid {
        if let Some(chron_dir) = &s.chron_dir {
            let store = lore_chron::store::Store::open(chron_dir)
                .map_err(|e| ApiError::bad(format!("打不開 L-Chron 資料夾：{e}")))?;
            store
                .project(pid)
                .map_err(|_| ApiError::not_found(format!("找不到 L-Chron 專案 {pid}")))?;
        }
        Some(pid.to_string())
    } else {
        None
    };

    // Enforce Private-only guard if the study's local work_dir is a git repo being linked to L-Chron.
    let mut verified_repo: Option<(PathBuf, Option<String>, Option<String>)> = None;
    if resolved_pid.is_some() && !s.mock_mode {
        if let Some(wd) = bundle.study.work_dir.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            let is_local = bundle.study.default_host_id.as_deref().unwrap_or("mac-local") == "mac-local";
            if is_local {
                let expanded = expand_local_path(wd);
                if expanded.is_dir() && lore_gitsync::is_own_repo(&expanded) {
                    let access = lore_gitsync::ensure_private_writable(&expanded, None)
                        .await
                        .map_err(|e| ApiError::bad(e.message))?;
                    let acct = tokio::process::Command::new("git")
                        .args(["-C", &expanded.to_string_lossy(), "config", "--local", "--get", lore_gitsync::ACCOUNT_CONFIG_KEY])
                        .output()
                        .await
                        .ok()
                        .filter(|o| o.status.success())
                        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                        .filter(|s| !s.is_empty());
                    verified_repo = Some((expanded, access.slug, acct));
                }
            }
        }
    }

    // Keep `private/LoreChron/projects/<pid>/bindings.json` synchronized (zero machine-local paths in bindings.json).
    // Validate and upsert repo binding BEFORE persisting Study.chron_project_id so a PrivateWork/PublicDemo
    // git_common_dir conflict is surfaced clearly and never silently swallowed.
    if let Some(bindings) = chron_bindings(&s) {
        if let Some(pid) = resolved_pid.as_deref() {
            if let Some((local_path, slug, account)) = verified_repo {
                upsert_study_repo_binding(&bindings, pid, &bundle.study.name, slug, account, &local_path)?;
            }
            let app_binding = lore_chron::bindings::AppBinding {
                app: crate::APP_ID.into(),
                key: bundle.study.id.clone(),
                title: bundle.study.name.clone(),
                subtitle: None,
                url: format!("lore-lb://study/{}", bundle.study.id),
                added: chrono::Local::now().date_naive(),
            };
            bindings
                .upsert_app(pid, app_binding)
                .map_err(|e| ApiError::bad(format!("無法寫入 L-Chron 綁定：{e}")))?;
        }
        if let Some(old) = prev_pid.as_deref() {
            if resolved_pid.as_deref() != Some(old) {
                let _ = bindings.remove_app(old, crate::APP_ID, &bundle.study.id);
            }
        }
    }

    bundle.study.chron_project_id = resolved_pid.clone();
    bundle.study.updated_at = chrono::Utc::now().to_rfc3339();
    s.store.save_study(&bundle)?;

    let do_sync = req.sync.unwrap_or(true);
    let mut synced = false;
    let mut report = None;
    let mut message = if resolved_pid.is_some() {
        "已綁定 L-Chron 專案".to_string()
    } else {
        "已解除 L-Chron 專案綁定".to_string()
    };

    if do_sync {
        if let Some(pid) = &resolved_pid {
            if let Some(chron_dir) = &s.chron_dir {
                let rep = sync_study_to_chron(chron_dir, pid, &bundle, None).map_err(ApiError::bad)?;
                message = rep.message.clone();
                report = Some(rep);
                synced = true;
            } else if s.mock_mode {
                message = "範例模式：已綁定 L-Chron 專案（未寫入真實資料）".into();
            }
        }
    }

    Ok(Json(json!({
        "study": bundle.study,
        "synced": synced,
        "report": report,
        "message": message,
    })))
}

pub(crate) fn expand_local_path(p: &str) -> PathBuf {
    if p == "~" {
        dirs::home_dir().unwrap_or_else(|| PathBuf::from("~"))
    } else if let Some(rest) = p.strip_prefix("~/") {
        dirs::home_dir().unwrap_or_else(|| PathBuf::from("~")).join(rest)
    } else {
        PathBuf::from(p)
    }
}

#[derive(Deserialize)]
struct CreatePrivateRepoReq {
    #[serde(default)]
    owner_repo: Option<String>,
    #[serde(default)]
    account: Option<String>,
    #[serde(default)]
    local_only: bool,
}

/// One-click local or GitHub Private repository creation for a study's single `work_dir`
/// via `lore_gitsync::Gh::create_private_repo`. Enforces single-folder isolation (never
/// initializes nested inside an ancestor git repo) and re-verifies `PRIVATE`.
async fn study_create_private_repo(
    State(s): State<Shared>,
    AxPath(sid): AxPath<String>,
    Json(req): Json<CreatePrivateRepoReq>,
) -> Res<Value> {
    let bundle = s.store.load_study(&sid)?;
    let work_dir = bundle
        .study
        .work_dir
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .ok_or_else(|| ApiError::bad("請先為這項研究設定工作資料夾"))?;
    let host_id = bundle
        .study
        .default_host_id
        .as_deref()
        .unwrap_or("mac-local");
    let host = find_host(&s, host_id)?;
    if host.kind != HostKind::LocalMac {
        return Err(ApiError::bad("一鍵建立私人版本庫目前僅支援本機 Mac 資料夾"));
    }

    if s.mock_mode {
        return Ok(Json(json!({
            "ok": true,
            "visibility": if req.local_only || req.owner_repo.as_deref().unwrap_or("").trim().is_empty() { "local_only" } else { "private" },
            "message": "範例模式：已建立獨立私人版本庫",
        })));
    }

    let expanded = expand_local_path(work_dir);
    if !expanded.is_dir() {
        return Err(ApiError::bad(format!("找不到研究資料夾：{}", expanded.display())));
    }
    if lb_core::repo_guard::is_inside_parent_repo(&expanded) {
        return Err(ApiError::bad(
            "安全防護：此研究資料夾位於上層 Git 儲存庫內，L-Lab 禁止在父層版本庫中巢狀建庫。請先改選獨立資料夾。",
        ));
    }

    let slug = req.owner_repo.as_deref().map(str::trim).filter(|x| !x.is_empty());
    if req.local_only || slug.is_none() {
        if !lore_gitsync::is_own_repo(&expanded) {
            let mut cmd = tokio::process::Command::new("git");
            for k in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"] {
                cmd.env_remove(k);
            }
            let out = cmd
                .args(["init", "-q", "-b", "main"])
                .current_dir(&expanded)
                .output()
                .await
                .map_err(|e| ApiError::internal(format!("執行 git init 失敗：{e}")))?;
            if !out.status.success() {
                return Err(ApiError::bad(format!(
                    "建立本機版本庫失敗：{}",
                    String::from_utf8_lossy(&out.stderr).trim()
                )));
            }
        }
        if let (Some(pid), Some(bindings)) = (bundle.study.chron_project_id.as_deref(), chron_bindings(&s)) {
            upsert_study_repo_binding(&bindings, pid, &bundle.study.name, None, None, &expanded)?;
        }
        return Ok(Json(json!({
            "ok": true,
            "visibility": "local_only",
            "message": "已建立本機獨立版本庫（純本機，無遠端）",
        })));
    }

    let slug = slug.unwrap();
    let gh = lore_gitsync::Gh::default();
    let account = match req.account.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
        Some(a) => a.to_string(),
        None => gh
            .accounts()
            .await
            .into_iter()
            .next()
            .or_else(|| slug.split_once('/').map(|(o, _)| o.to_string()))
            .ok_or_else(|| ApiError::bad("找不到已登入的 GitHub 帳號，請先在設定登入 gh CLI"))?,
    };
    let created = gh
        .create_private_repo(&account, slug, &expanded)
        .await
        .map_err(|e| ApiError::bad(e.message))?;

    if let (Some(pid), Some(bindings)) = (bundle.study.chron_project_id.as_deref(), chron_bindings(&s)) {
        upsert_study_repo_binding(
            &bindings,
            pid,
            &bundle.study.name,
            Some(created.slug.clone()),
            Some(created.account.clone()),
            &expanded,
        )?;
    }

    Ok(Json(json!({
        "ok": true,
        "slug": created.slug,
        "account": created.account,
        "visibility": "private",
        "message": format!("已建立並驗證私人儲存庫 {}", created.slug),
    })))
}

// ───────────────────────────── IDE Workbench ─────────────────────────────

#[derive(Deserialize)]
struct IdePathQuery {
    host_id: String,
    #[serde(default)]
    path: String,
}

async fn ide_tree(State(s): State<Shared>, Query(q): Query<IdePathQuery>) -> Res<Vec<FileEntry>> {
    let host = find_host(&s, &q.host_id)?;
    let root = if q.path.trim().is_empty() {
        if host.work_root.trim().is_empty() {
            "~".to_string()
        } else {
            host.work_root.clone()
        }
    } else {
        q.path.clone()
    };
    let entries = match s.hosts_backend.list_dir(&host, &root).await {
        Ok(list) => list,
        Err(_) if q.path.trim().is_empty() && root != "~" => s
            .hosts_backend
            .list_dir(&host, "~")
            .await
            .map_err(ApiError::bad)?,
        Err(e) => return Err(ApiError::bad(e)),
    };
    Ok(Json(entries))
}

fn parent_path_of(p: &str) -> Option<String> {
    let trimmed = p.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "/" || trimmed == "~" {
        return None;
    }
    if let Some((parent, _)) = trimmed.rsplit_once('/') {
        if parent.is_empty() {
            return Some("/".into());
        }
        return Some(parent.to_string());
    }
    None
}

async fn ide_browse(State(s): State<Shared>, Query(q): Query<IdePathQuery>) -> Res<Value> {
    let host = find_host(&s, &q.host_id)?;
    if s.mock_mode {
        let cur = if q.path.trim().is_empty() {
            "~".to_string()
        } else {
            q.path.trim().trim_end_matches('/').to_string()
        };
        let dirs = if cur == "~" {
            vec![
                FileEntry { name: "projects".into(), path: "~/projects".into(), is_dir: true, size: 0, modified: None },
                FileEntry { name: "experiments".into(), path: "~/experiments".into(), is_dir: true, size: 0, modified: None },
                FileEntry { name: "datasets".into(), path: "~/datasets".into(), is_dir: true, size: 0, modified: None },
            ]
        } else if cur == "~/projects" {
            vec![
                FileEntry { name: "seg-bench".into(), path: "~/projects/seg-bench".into(), is_dir: true, size: 0, modified: None },
                FileEntry { name: "robot-grasp".into(), path: "~/projects/robot-grasp".into(), is_dir: true, size: 0, modified: None },
            ]
        } else {
            vec![]
        };
        return Ok(Json(json!({
            "connected": true,
            "path": cur,
            "parent": parent_path_of(&cur),
            "entries": dirs,
            "error": null,
        })));
    }

    let req_path = q.path.trim();
    let mut cur = if req_path.is_empty() {
        if host.kind == HostKind::LocalMac {
            dirs::home_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "~".to_string())
        } else {
            "~".to_string()
        }
    } else if host.kind == HostKind::LocalMac && req_path == "~" {
        dirs::home_dir()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "~".to_string())
    } else {
        req_path.to_string()
    };
    let entries = match s.hosts_backend.list_dir(&host, &cur).await {
        Ok(list) => list,
        Err(_) if cur != "~" && req_path.is_empty() => {
            cur = "~".to_string();
            match s.hosts_backend.list_dir(&host, "~").await {
                Ok(list) => list,
                Err(e) => {
                    return Ok(Json(json!({
                        "connected": false,
                        "path": cur,
                        "parent": null,
                        "entries": [],
                        "error": e,
                    })));
                }
            }
        }
        Err(e) => {
            return Ok(Json(json!({
                "connected": false,
                "path": cur,
                "parent": null,
                "entries": [],
                "error": e,
            })));
        }
    };
    let normalized = if cur.len() > 1 {
        cur.trim_end_matches('/').to_string()
    } else {
        cur
    };
    let dirs: Vec<FileEntry> = entries
        .into_iter()
        .filter(|e| e.is_dir && !e.name.starts_with('.'))
        .collect();
    Ok(Json(json!({
        "connected": true,
        "path": normalized,
        "parent": parent_path_of(&normalized),
        "entries": dirs,
        "error": null,
    })))
}

#[derive(Deserialize)]
struct IdeMkdirReq {
    host_id: String,
    path: String,
}

async fn ide_mkdir(State(s): State<Shared>, Json(req): Json<IdeMkdirReq>) -> Res<Value> {
    let host = find_host(&s, &req.host_id)?;
    let p = req.path.trim();
    if p.is_empty() {
        return Err(ApiError::bad("請輸入資料夾名稱"));
    }
    if s.mock_mode {
        return Ok(Json(json!({ "ok": true, "path": p })));
    }
    if host.kind == HostKind::LocalMac {
        let expanded = if p == "~" {
            dirs::home_dir().unwrap_or_else(|| PathBuf::from("~"))
        } else if let Some(rest) = p.strip_prefix("~/") {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("~"))
                .join(rest)
        } else {
            PathBuf::from(p)
        };
        std::fs::create_dir_all(&expanded).map_err(|e| ApiError::bad(format!("建立失敗：{e}")))?;
    } else {
        let cmd = format!("mkdir -p {}", lb_ssh::shell_quote_path(p));
        let (code, _, err) = s
            .hosts_backend
            .exec_command(&host, None, &cmd)
            .await
            .map_err(ApiError::bad)?;
        if code != 0 {
            return Err(ApiError::bad(format!("遠端建立資料夾失敗：{err}")));
        }
    }
    Ok(Json(json!({ "ok": true, "path": p })))
}

async fn ide_read_file(State(s): State<Shared>, Query(q): Query<IdePathQuery>) -> Res<Value> {
    let host = find_host(&s, &q.host_id)?;
    let content = s
        .hosts_backend
        .read_file(&host, &q.path)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "path": q.path, "content": content })))
}

#[derive(Deserialize)]
struct IdeWriteReq {
    host_id: String,
    path: String,
    content: String,
}

async fn ide_write_file(State(s): State<Shared>, Json(req): Json<IdeWriteReq>) -> Res<Value> {
    let host = find_host(&s, &req.host_id)?;
    s.hosts_backend
        .write_file(&host, &req.path, &req.content)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "ok": true, "path": req.path })))
}

#[derive(Deserialize)]
struct IdeSearchQuery {
    host_id: String,
    #[serde(default)]
    root: String,
    q: String,
}

async fn ide_search(State(s): State<Shared>, Query(q): Query<IdeSearchQuery>) -> Res<Vec<SearchHit>> {
    let host = find_host(&s, &q.host_id)?;
    let root = if q.root.trim().is_empty() {
        host.work_root.clone()
    } else {
        q.root
    };
    let hits = s
        .hosts_backend
        .search_files(&host, &root, &q.q)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(hits))
}

async fn ide_git_status(
    State(s): State<Shared>,
    Query(q): Query<IdePathQuery>,
) -> Res<GitStatusReport> {
    let host = find_host(&s, &q.host_id)?;
    let dir = if q.path.trim().is_empty() {
        host.work_root.clone()
    } else {
        q.path
    };
    let rep = s
        .hosts_backend
        .git_status(&host, &dir)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(rep))
}

async fn ide_git_diff(State(s): State<Shared>, Query(q): Query<IdePathQuery>) -> Res<Value> {
    let host = find_host(&s, &q.host_id)?;
    let dir = if q.path.trim().is_empty() {
        host.work_root.clone()
    } else {
        q.path
    };
    let diff = s
        .hosts_backend
        .git_diff(&host, &dir)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "diff": diff })))
}

#[derive(Deserialize)]
struct GitCommitReq {
    host_id: String,
    #[serde(default)]
    path: String,
    message: String,
}

async fn ide_git_commit(State(s): State<Shared>, Json(req): Json<GitCommitReq>) -> Res<Value> {
    let host = find_host(&s, &req.host_id)?;
    let dir = if req.path.trim().is_empty() {
        host.work_root.clone()
    } else {
        req.path
    };
    let msg = s
        .hosts_backend
        .git_commit(&host, &dir, &req.message)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "message": msg })))
}

#[derive(Deserialize)]
struct GitPushReq {
    host_id: String,
    #[serde(default)]
    path: String,
}

async fn ide_git_push(State(s): State<Shared>, Json(req): Json<GitPushReq>) -> Res<Value> {
    let host = find_host(&s, &req.host_id)?;
    let dir = if req.path.trim().is_empty() {
        host.work_root.clone()
    } else {
        req.path
    };
    let msg = s
        .hosts_backend
        .git_push(&host, &dir)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(json!({ "message": msg })))
}

// ───────────────────────────── Terminal & Agent ─────────────────────────────

async fn term_list(State(s): State<Shared>) -> Res<Vec<TerminalEntry>> {
    let map = s.terminals.lock().unwrap();
    Ok(Json(map.values().cloned().collect()))
}

#[derive(Deserialize)]
struct CreateTermReq {
    host_id: String,
    #[serde(default)]
    cwd: String,
}

async fn term_create(State(s): State<Shared>, Json(req): Json<CreateTermReq>) -> Res<TerminalEntry> {
    let host = find_host(&s, &req.host_id)?;
    let tid = format!("term_{}", chrono::Utc::now().timestamp_millis() % 1_000_000);
    let cwd = if req.cwd.trim().is_empty() {
        host.work_root.clone()
    } else {
        req.cwd
    };
    let entry = TerminalEntry {
        id: tid.clone(),
        host_id: host.id,
        title: format!("{} · 終端", host.name),
        cwd,
        // `term_exec` runs each command by itself: nothing here lives in tmux
        tmux_session: None,
        lines: vec![format!("「{}」終端：輸入指令後按 Enter 執行。", host.name)],
    };
    s.terminals.lock().unwrap().insert(tid, entry.clone());
    Ok(Json(entry))
}

#[derive(Deserialize)]
struct ExecTermReq {
    command: String,
}

async fn term_exec(
    State(s): State<Shared>,
    AxPath(tid): AxPath<String>,
    Json(req): Json<ExecTermReq>,
) -> Res<TerminalEntry> {
    let (host_id, cwd) = {
        let map = s.terminals.lock().unwrap();
        let t = map
            .get(&tid)
            .ok_or_else(|| ApiError::not_found("找不到終端分頁"))?;
        (t.host_id.clone(), t.cwd.clone())
    };
    let host = find_host(&s, &host_id)?;
    let (code, stdout, stderr) = s
        .hosts_backend
        .exec_command(&host, Some(&cwd), &req.command)
        .await
        .map_err(ApiError::bad)?;

    let mut map = s.terminals.lock().unwrap();
    let entry = map
        .get_mut(&tid)
        .ok_or_else(|| ApiError::not_found("找不到終端分頁"))?;
    entry.lines.push(format!("$ {}", req.command.trim()));
    for l in stdout.lines() {
        entry.lines.push(l.to_string());
    }
    for l in stderr.lines() {
        entry.lines.push(format!("[stderr] {l}"));
    }
    if code != 0 {
        entry.lines.push(format!("[exit {code}]"));
    }
    if entry.lines.len() > 200 {
        let drop_n = entry.lines.len() - 200;
        entry.lines.drain(0..drop_n);
    }
    Ok(Json(entry.clone()))
}

async fn agent_run(
    State(s): State<Shared>,
    Json(req): Json<AgentRunRequest>,
) -> Res<AgentRunResponse> {
    if req.prompt.trim().is_empty() {
        return Err(ApiError::bad("請輸入要交給 AI 幫手的指示"));
    }
    let host = find_host(&s, &req.host_id)?;
    // running without the plan and paths he asked for would look like running with them
    let bundle = req
        .study_id
        .as_deref()
        .filter(|sid| !sid.is_empty())
        .map(|sid| s.store.load_study(sid))
        .transpose()?;
    let resolved = bundle
        .as_ref()
        .map(|b| s.store.resolve_study_paths(&b.study, &host.id))
        .transpose()?
        .unwrap_or_default();
    let (ctx, labels) = build_context_bundle(bundle.as_ref(), &resolved, &req);
    let resp = s
        .agents_backend
        .run_agent(&host, &req, &ctx, labels)
        .await
        .map_err(ApiError::bad)?;
    Ok(Json(resp))
}

// ───────────────────────────── Multi-Source Creation (Echo / Council / Chron) ─────────────────────────────

async fn sources_council(State(s): State<Shared>) -> Res<Vec<sources::CouncilMeetingSummary>> {
    Ok(Json(sources::list_council_meetings(s.home.as_ref(), s.mock_mode).map_err(ApiError::internal)?))
}

async fn sources_chron(State(s): State<Shared>) -> Res<Vec<sources::ChronProjectSummary>> {
    Ok(Json(sources::list_chron_projects(s.chron_dir.as_deref(), s.mock_mode).map_err(ApiError::internal)?))
}

async fn sources_echo_draft_get(State(s): State<Shared>) -> Res<Value> {
    let echo_running = if s.isolated {
        false
    } else {
        lore_home::ports::live().contains_key("le")
    };
    let st = s.echo_draft.lock().map(|g| g.clone()).unwrap_or_default();
    Ok(Json(json!({
        "echo_running": echo_running,
        "topic": st.topic,
        "turns": st.turns,
        "draft_markdown": st.draft_markdown,
        "updated_at": st.updated_at,
    })))
}

#[derive(Deserialize)]
struct EchoDraftSetReq {
    #[serde(default)]
    topic: Option<String>,
    #[serde(default)]
    reset: bool,
}

async fn sources_echo_draft_set(
    State(s): State<Shared>,
    Json(req): Json<EchoDraftSetReq>,
) -> Res<Value> {
    if let Ok(mut g) = s.echo_draft.lock() {
        if req.reset {
            *g = EchoDraftState::default();
        }
        if let Some(t) = req.topic {
            g.topic = t.trim().to_string();
            g.updated_at = chrono::Utc::now().to_rfc3339();
        }
    }
    sources_echo_draft_get(State(s)).await
}

#[derive(Deserialize)]
struct OpenAppReq {
    app: String,
}

async fn sources_open_app(State(s): State<Shared>, Json(req): Json<OpenAppReq>) -> Res<Value> {
    let msg = sources::open_sibling_app(req.app.trim(), s.isolated).map_err(ApiError::bad)?;
    Ok(Json(json!({ "ok": true, "message": msg })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn json_req(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        let req = if let Some(b) = body {
            builder = builder.header("content-type", "application/json");
            builder.body(Body::from(b.to_string())).unwrap()
        } else {
            builder.body(Body::empty()).unwrap()
        };
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let val = serde_json::from_slice(&bytes).unwrap_or(json!({}));
        (status, val)
    }

    #[tokio::test]
    async fn blocks_and_reasons_are_kept_whole() {
        let dir = tempfile::tempdir().unwrap();
        let store = LabStore::open(dir.path().join("data"), dir.path().join("local")).unwrap();
        let mut b = lb_core::fake::sample_study_bundle();
        b.study.id = "s1".into();
        store.save_study(&b).unwrap();
        // a study from before there were blocks gets the built-in page
        std::fs::remove_file(dir.path().join("data/studies/s1/blocks.json")).unwrap();
        assert_eq!(store.load_study("s1").unwrap().blocks, default_blocks());
        // a kind and a field nobody planned for come back as they were written
        let odd = json!([{ "id": "b9", "kind": "cost", "title": "運算成本", "fields": [{ "label": "GPU", "value": "12", "unit": "h" }], "chart": { "kind": "bar" } }]);
        b.blocks = serde_json::from_value(odd).unwrap();
        b.timeline.push(serde_json::from_value(json!({ "step": 9, "what": "x", "later": 1 })).unwrap());
        store.save_study(&b).unwrap();
        let back = serde_json::to_value(store.load_study("s1").unwrap()).unwrap();
        assert_eq!((&back["blocks"][0]["chart"]["kind"], &back["blocks"][0]["fields"][0]["unit"]), (&json!("bar"), &json!("h")));
        assert_eq!(back["timeline"].as_array().unwrap().last().unwrap()["later"], json!(1));
    }

    #[tokio::test]
    async fn a_count_from_the_datasets_is_shown_and_never_written_down() {
        let d = tempfile::tempdir().unwrap();
        let s = mock_state(None, d.path().join("p"), d.path().join("l"), d.path().join("w"), None).unwrap();
        let app = router(s.clone());
        let sid = s.store.list_studies().unwrap()[0].id.clone();
        let stored = |s: &Shared| s.store.load_study(&sid).unwrap().blocks.iter().find(|b| b.kind == "data").unwrap().fields.iter().find(|f| f.label == "數量").unwrap().value.clone();
        assert_eq!(stored(&s), "");
        let (_, seen) = json_req(&app, "GET", &format!("/api/studies/{sid}"), None).await;
        let blocks = seen["bundle"]["blocks"].clone();
        assert!(blocks.to_string().contains("12,480 檔"), "{blocks}");
        let (st, _) = json_req(&app, "PUT", &format!("/api/studies/{sid}/blocks"), Some(blocks.clone())).await;
        assert_eq!((st, stored(&s).as_str()), (StatusCode::OK, ""));
        // what the author typed stays
        let typed: Value = serde_json::from_str(&blocks.to_string().replace("合成影像基準集 12,480 檔、外部泛化測試集 3,600 檔", "一萬張")).unwrap();
        json_req(&app, "PUT", &format!("/api/studies/{sid}/blocks"), Some(typed)).await;
        assert_eq!(stored(&s), "一萬張");
        let (st, t) = json_req(&app, "PUT", &format!("/api/studies/{sid}/timeline/2"), Some(json!({ "why": " 顯示記憶體不夠 " }))).await;
        assert_eq!((st, t["why"].as_str()), (StatusCode::OK, Some("顯示記憶體不夠")));
    }

    #[tokio::test]
    async fn end_to_end_mock_api_flow_passes() {
        let dir = tempfile::tempdir().unwrap();
        let web = dir.path().join("web");
        std::fs::create_dir_all(&web).unwrap();
        let chron_dir = dir.path().join("chron");
        let chron = lore_chron::store::Store::open(&chron_dir).unwrap();
        let pid = lore_chron::ids::new("p");
        chron
            .put_project(&lore_chron::types::Project {
                id: pid.clone(),
                name: "測試研究".into(),
                description: String::new(),
                tags: vec![],
                created: chrono::Local::now().date_naive(),
                archived: false,
                order: 0,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            })
            .unwrap();

        let shared = mock_state(
            None,
            dir.path().join("private"),
            dir.path().join("local"),
            web,
            Some(chron_dir),
        )
        .unwrap();
        let app = router(shared);

        // 1. Overview
        let (st, ov) = json_req(&app, "GET", "/api/overview", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(ov["hosts"].as_array().unwrap().len(), 3);

        // 2. Strict .lore.json export
        let (st, exp) = json_req(&app, "GET", "/api/studies/study_seg_bench/export/lore-json", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(exp["record"]["experiments"][2]["result"], "999");

        // 3. Deterministic stats
        let (st, stats) = json_req(&app, "GET", "/api/studies/study_seg_bench/stats", None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(stats["experiments"][1]["vs_baseline"]["significant_005"].as_bool().unwrap());

        // 4. Dataset sync preview & cleanup guard
        let (st, prev) = json_req(
            &app,
            "POST",
            "/api/datasets/ds_ext_val/sync-preview",
            Some(json!({
                "from_location_id": "loc_nas_ext",
                "to_host_id": "gpu-01",
                "to_path": "/fastdata/cache/ext_val_v1"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(prev["fits"].as_bool().unwrap());

        let (st, guard) = json_req(&app, "GET", "/api/datasets/locations/loc_nas_img/cleanup-check", None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(!guard["can_cleanup"].as_bool().unwrap());

        // 5. Agent run with zero-copy context injection
        let (st, agt) = json_req(
            &app,
            "POST",
            "/api/agent/run",
            Some(json!({
                "kind": "claude",
                "host_id": "gpu-01",
                "study_id": "study_seg_bench",
                "work_dir": "/workspace/ellrin/seg-bench",
                "prompt": "檢查外部評測參數",
                "safety_mode": "workspace_edit",
                "include_plan": true,
                "include_data_paths": true,
                "include_prev_delta": true
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(agt["injected_context"].as_array().unwrap().len(), 3);

        // 6. Sync directly to L-Chron
        let (st, ch_res) = json_req(
            &app,
            "POST",
            "/api/studies/study_seg_bench/sync-chron",
            Some(json!({ "project_id": pid })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(ch_res["synced"].as_bool().unwrap());
    }

    #[tokio::test]
    async fn dump_ui_snapshot_when_requested() {
        let Ok(out_dir) = std::env::var("LLAB_DUMP_SNAP") else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web");
        let shared = mock_state(
            None,
            dir.path().join("private"),
            dir.path().join("local"),
            web,
            None,
        )
        .unwrap();
        let app = router(shared);

        let routes = [
            ("GET", "/prefs.css"),
            ("GET", "/prefs.js"),
            ("GET", "/theme.css"),
            ("GET", "/theme.js"),
            ("GET", "/base.css"),
            ("GET", "/icons.js"),
            ("GET", "/shell.js"),
            ("GET", "/api/links/ports"),
            ("GET", "/api/overview"),
            ("GET", "/api/studies/study_seg_bench"),
            ("GET", "/api/datasets"),
            ("GET", "/api/ide/tree?host_id=gpu-01&path="),
            ("GET", "/api/ide/file?host_id=gpu-01&path=configs%2Fe3_ext_val.yaml"),
            ("GET", "/api/ide/file?host_id=gpu-01&path=configs%2Fe2_boundary.yaml"),
            ("GET", "/api/ide/file?host_id=gpu-01&path=train.py"),
            ("GET", "/api/ide/git/status?host_id=gpu-01&path="),
            ("GET", "/api/terminal/sessions"),
            ("GET", "/api/wizards/ssh/keys"),
            ("GET", "/api/wizards/agents?host_id=mac-local"),
            ("GET", "/api/wizards/agents?host_id=gpu-01"),
            ("GET", "/api/wizards/github/repos"),
            ("POST", "/api/hosts/mac-local/diagnose"),
            ("POST", "/api/hosts/gpu-01/diagnose"),
            ("POST", "/api/hosts/nas-01/diagnose"),
            ("GET", "/api/studies/study_seg_bench/export/lore-json"),
            ("GET", "/api/sources/council"),
            ("GET", "/api/sources/chron"),
            ("GET", "/api/sources/echo-draft"),
            ("GET", "/api/ide/browse?host_id=gpu-01&path=~"),
        ];

        let mut map = serde_json::Map::new();
        for (method, uri) in routes {
            let req = Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::empty())
                .unwrap();
            let resp = app.clone().oneshot(req).await.unwrap();
            let ct = resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("application/json")
                .to_string();
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let body = String::from_utf8_lossy(&bytes).into_owned();
            map.insert(format!("{method} {uri}"), json!({ "ct": ct, "body": body }));
        }
        std::fs::create_dir_all(&out_dir).unwrap();
        std::fs::write(
            std::path::Path::new(&out_dir).join("snapshot.json"),
            serde_json::to_vec(&Value::Object(map)).unwrap(),
        )
        .unwrap();
    }

    fn fake() -> (tempfile::TempDir, Shared, Router) {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let shared = mock_state(None, d.join("p"), d.join("l"), d.join("w"), None).unwrap();
        (dir, shared.clone(), router(shared))
    }

    /// The real backend on folders of this Mac, and a host nobody can reach.
    fn real() -> (tempfile::TempDir, Shared, Router) {
        let (dir, shared, _) = fake();
        let mut st = Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("one owner"));
        st.hosts_backend = Arc::new(lb_ssh::SystemHostBackend::with_ssh_dir(dir.path().join("ssh")));
        st.mock_mode = false;
        let shared = Arc::new(st);
        let mut gone = shared.store.list_hosts().unwrap()[1].clone();
        gone.address = String::new();
        shared.store.upsert_host(gone).unwrap();
        (dir, shared.clone(), router(shared))
    }

    #[tokio::test]
    async fn every_change_of_a_study_waits_for_the_one_being_written() {
        let (_d, _s, app) = fake();
        let sid = "/api/studies/study_seg_bench";
        let writes = [
            ("PUT", sid.to_string(), json!({ "name": "n" })),
            ("POST", format!("{sid}/plans"), json!({ "title": "t", "hypothesis": "h", "markdown": "m" })),
            ("POST", format!("{sid}/experiments"), json!({ "title": "t" })),
            ("POST", format!("{sid}/experiments/E1/fork"), json!({ "title": "t", "change": "c" })),
            ("POST", format!("{sid}/experiments/E1/runs"), serde_json::to_value(&lb_core::fake::sample_study_bundle().experiments[0].runs[0]).unwrap()),
            ("POST", format!("{sid}/thoughts"), json!({ "text": "t" })),
            ("PUT", format!("{sid}/tables"), json!([])),
        ];
        for (method, uri, body) in writes {
            let lock = research::WRITE.lock().await;
            let request = json_req(&app, method, &uri, Some(body));
            tokio::pin!(request);
            let early = tokio::time::timeout(std::time::Duration::from_millis(100), &mut request).await;
            assert!(early.is_err(), "{method} {uri} did not wait: {early:?}");
            drop(lock);
            let (status, v) = request.await;
            assert_eq!(status, StatusCode::OK, "{method} {uri}: {v}");
        }
    }

    #[tokio::test]
    async fn a_place_is_verified_only_after_somebody_looked() {
        let (dir, s, app) = real();
        let path = |n: &str| dir.path().join(n).to_string_lossy().into_owned();
        std::fs::create_dir_all(path("src")).unwrap();
        std::fs::write(path("src/a"), "a").unwrap();
        let add = |id: &str, host: &str, p: String| json!({ "id": id, "dataset_id": "", "host_id": host, "path": p, "role": "dev_subset", "status": "verified", "file_count": 9 });
        let (_, l) = json_req(&app, "POST", "/api/datasets/ds_x/locations", Some(add("src", "mac-local", path("src")))).await;
        assert_eq!((&l["status"], &l["file_count"]), (&json!("unchecked"), &Value::Null), "{l}");

        // copied and looked at
        let body = json!({ "from_location_id": "src", "to_host_id": "mac-local", "to_path": path("dst") });
        let (st, v) = json_req(&app, "POST", "/api/datasets/ds_x/sync-run", Some(body.clone())).await;
        assert_eq!((st, &v["location"]["status"], &v["location"]["file_count"]), (StatusCode::OK, &json!("verified"), &json!(1)), "{v}");
        // something else in the target: not the same data
        std::fs::write(path("dst/extra"), "x").unwrap();
        let (st, v) = json_req(&app, "POST", "/api/datasets/ds_x/sync-run", Some(body)).await;
        assert_eq!(st, StatusCode::BAD_GATEWAY, "{v}");
        let made: Vec<_> = s.store.list_locations().unwrap().into_iter().filter(|l| l.path == path("dst")).collect();
        assert_eq!((made.len(), made[0].status), (1, LocationStatus::Stale));

        // unreachable is not missing; missing is not a success
        json_req(&app, "POST", "/api/datasets/ds_x/locations", Some(add("far", "gpu-01", "/d".into()))).await;
        let (st, _) = json_req(&app, "POST", "/api/datasets/locations/far/verify", None).await;
        assert_eq!(st, StatusCode::BAD_GATEWAY);
        json_req(&app, "POST", "/api/datasets/ds_x/locations", Some(add("none", "mac-local", path("nowhere")))).await;
        let (st, _) = json_req(&app, "POST", "/api/datasets/locations/none/verify", None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let status = |id: &str| s.store.list_locations().unwrap().into_iter().find(|l| l.id == id).unwrap().status;
        assert_eq!((status("far"), status("none")), (LocationStatus::Unchecked, LocationStatus::Missing));
    }

    #[tokio::test]
    async fn what_was_not_sent_or_saved_says_so() {
        let (_d, s, app) = real();
        let body = json!({ "title": "t", "markdown": "m", "sync_host_id": "gpu-01" });
        let (_, v) = json_req(&app, "POST", "/api/studies/study_seg_bench/plans", Some(body)).await;
        assert!(v["message"].as_str().unwrap().contains("沒有同步到"), "{v}");
        let body = json!({ "title": "t", "markdown": "m", "sync_host_id": "gone" });
        let (_, v) = json_req(&app, "POST", "/api/studies/study_seg_bench/plans", Some(body)).await;
        assert!(v["message"].as_str().unwrap().contains("沒有同步"), "{v}");
        let (st, _) = json_req(&app, "POST", "/api/studies/study_seg_bench/sync-chron", Some(json!({}))).await;
        assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
        let (st, _) = json_req(&app, "PUT", "/api/theme", Some(json!({ "theme": "ice" }))).await;
        assert_eq!(st, StatusCode::INTERNAL_SERVER_ERROR);
        let (_, t) = json_req(&app, "POST", "/api/terminal/sessions", Some(json!({ "host_id": "mac-local", "tmux_session": "x" }))).await;
        assert_eq!(t["tmux_session"], Value::Null);
        let req = json!({ "kind": "claude", "host_id": "mac-local", "study_id": "nope", "work_dir": "/w", "prompt": "p", "safety_mode": "plan_read_only" });
        let (st, _) = json_req(&app, "POST", "/api/agent/run", Some(req)).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let n = s.store.list_studies().unwrap().len();
        for _ in 0..2 {
            json_req(&app, "POST", "/api/studies", Some(json!({ "name": "同一秒" }))).await;
        }
        assert_eq!(s.store.list_studies().unwrap().len(), n + 2);
    }

    #[tokio::test]
    async fn a_stranger_cannot_even_send_and_a_preflight_is_answered() {
        let (_d, _s, app) = fake();
        let send = |method: &str, origin: &str| {
            let req = Request::builder().method(method).uri("/api/wizards/ssh/config-sync").header("origin", origin).header("access-control-request-method", "POST").body(Body::empty()).unwrap();
            app.clone().oneshot(req)
        };
        assert_eq!(send("POST", "https://example.com").await.unwrap().status(), StatusCode::FORBIDDEN);
        let ok = send("OPTIONS", "deck://app").await.unwrap();
        assert_eq!((ok.status(), ok.headers()["access-control-allow-origin"].to_str().unwrap()), (StatusCode::NO_CONTENT, "deck://app"));
    }

    #[tokio::test]
    async fn chron_bind_supports_any_project_and_private_repo_blocks_parent_fallthrough() {
        let dir = tempfile::tempdir().unwrap();
        let chron_dir = dir.path().join("chron");
        let chron = lore_chron::store::Store::open(&chron_dir).unwrap();
        let pid = lore_chron::ids::new(lore_chron::ids::PROJECT);
        chron
            .put_project(&lore_chron::types::Project {
                id: pid.clone(),
                name: "一般專案（非研究）".into(),
                description: String::new(),
                tags: vec!["work".into()],
                created: chrono::Local::now().date_naive(),
                archived: false,
                order: 0,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            })
            .unwrap();

        let shared = mock_state(
            None,
            dir.path().join("p"),
            dir.path().join("l"),
            dir.path().join("w"),
            Some(chron_dir.clone()),
        )
        .unwrap();
        let mut st = Arc::try_unwrap(shared).unwrap_or_else(|_| panic!("one owner"));
        st.hosts_backend = Arc::new(lb_ssh::SystemHostBackend::with_ssh_dir(dir.path().join("ssh")));
        st.mock_mode = false;
        let shared = Arc::new(st);
        let app = router(shared.clone());

        // 1. Bind study to existing general L-Chron project & auto-sync (LB-5 flow).
        let (code, res) = json_req(
            &app,
            "POST",
            "/api/studies/study_seg_bench/chron-bind",
            Some(json!({ "project_id": pid, "sync": true })),
        )
        .await;
        assert_eq!(code, StatusCode::OK, "{res}");
        assert_eq!(res["synced"], json!(true));
        assert_eq!(res["study"]["chron_project_id"], json!(pid));
        // Verify portable AppBinding was written to bindings.json with zero machine-local paths.
        let bjson = std::fs::read_to_string(chron_dir.join("projects").join(&pid).join("bindings.json")).unwrap();
        assert!(bjson.contains("study_seg_bench") && !bjson.contains("/Users/"), "{bjson}");

        // 2. Create a brand new general L-Chron project from the inline picker.
        let (code, res) = json_req(
            &app,
            "POST",
            "/api/studies/study_seg_bench/chron-bind",
            Some(json!({ "create_name": "新建實驗專案", "sync": true })),
        )
        .await;
        assert_eq!(code, StatusCode::OK, "{res}");
        let new_pid = res["study"]["chron_project_id"].as_str().unwrap().to_string();
        assert_ne!(new_pid, pid);
        assert!(chron.project(&new_pid).is_ok());

        // 3. Single-folder private repo creation: refuses folder inside a parent git repo.
        let parent_repo = dir.path().join("parent_pub");
        let nested_study = parent_repo.join("nested");
        std::fs::create_dir_all(&nested_study).unwrap();
        let out = std::process::Command::new("git").args(["init", "-q", "-b", "main"]).current_dir(&parent_repo).output().unwrap();
        assert!(out.status.success());

        json_req(
            &app,
            "PUT",
            "/api/studies/study_seg_bench",
            Some(json!({ "default_host_id": "mac-local", "work_dir": nested_study.to_str().unwrap() })),
        )
        .await;
        let (code, err) = json_req(
            &app,
            "POST",
            "/api/studies/study_seg_bench/repo/create-private",
            Some(json!({ "local_only": true })),
        )
        .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{err}");
        assert!(err["error"].as_str().unwrap().contains("上層 Git 儲存庫"), "{err}");

        // 4. Standalone study folder -> local-only init succeeds and is_own_repo becomes true.
        let clean_dir = dir.path().join("clean_study");
        std::fs::create_dir_all(&clean_dir).unwrap();
        json_req(
            &app,
            "PUT",
            "/api/studies/study_seg_bench",
            Some(json!({ "default_host_id": "mac-local", "work_dir": clean_dir.to_str().unwrap() })),
        )
        .await;
        let (code, ok) = json_req(
            &app,
            "POST",
            "/api/studies/study_seg_bench/repo/create-private",
            Some(json!({ "local_only": true })),
        )
        .await;
        assert_eq!(code, StatusCode::OK, "{ok}");
        assert!(lb_core::repo_guard::is_own_repo(&clean_dir));

        // 5. Re-binding the same study folder twice reuses the same rb_... id (no duplicate RepoBinding).
        let (code, _) = json_req(
            &app,
            "POST",
            "/api/studies/study_seg_bench/chron-bind",
            Some(json!({ "project_id": new_pid, "sync": false })),
        )
        .await;
        assert_eq!(code, StatusCode::OK);
        let bindings = chron_bindings(&shared).unwrap();
        assert_eq!(bindings.view(&new_pid).unwrap().repos.len(), 1);

        // 6. Role-isolation conflict: if a project already binds clean_dir as PublicDemo,
        // binding this study as PrivateWork surfaces an error instead of silently ignoring it.
        let conflict_pid = lore_chron::ids::new(lore_chron::ids::PROJECT);
        chron
            .put_project(&lore_chron::types::Project {
                id: conflict_pid.clone(),
                name: "公開展示衝突測試".into(),
                description: String::new(),
                tags: vec![],
                created: chrono::Local::now().date_naive(),
                archived: false,
                order: 2,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            })
            .unwrap();
        bindings
            .upsert_repo(
                &conflict_pid,
                lore_chron::bindings::RepoBinding {
                    id: String::new(),
                    label: "public-demo".into(),
                    role: lore_chron::bindings::RepoRole::PublicDemo,
                    remote_slug: None,
                    account: None,
                    auto_rollup: true,
                },
                Some(&clean_dir),
            )
            .unwrap();
        let (code, err) = json_req(
            &app,
            "POST",
            "/api/studies/study_seg_bench/chron-bind",
            Some(json!({ "project_id": conflict_pid, "sync": false })),
        )
        .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{err}");
        assert!(err["error"].as_str().unwrap().contains("git_common_dir") || err["error"].as_str().unwrap().contains("不可共用"), "{err}");
    }
}
