//! Writing engines, through lore-llm.
//!
//! Every model call is a task from `tasks.toml` (compose, soft check,
//! decompose, outline, caption, reference search and notes, citation
//! extraction). The engine switch in the UI picks one of three engines:
//!
//! - local: an OpenAI-compatible server — the `[engine] url` in config.toml
//!   (or PAPERCOMPOSER_LLM_URL), or the llama-server started for a downloaded
//!   model. Replies are rewritten in Taiwan usage (local models write
//!   mainland vocabulary even when asked for Traditional Chinese).
//! - subscription: Claude Code on the user's claude.ai login.
//! - api: the Anthropic API with the key from the OS keychain.
//!
//! With no choice the task's own order applies (local first, then Claude);
//! a choice is that engine or an error, never a silent fallback.
//! `local:current` and `claude:selected` in tasks.toml are lore-llm's refs for
//! "the local engine that is connected" and "the Claude model picked in
//! settings". Local engines write at temperature 0.2 (Claude takes no
//! sampling parameters). The API key never touches a file: it comes from ANTHROPIC_API_KEY or the
//! keychain (service `PaperComposer`, one key for the app).

use pc_core::compose::Prompt;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, RwLock};
use lore_llm::catalog::Catalog;
use lore_llm::claude_code::{Cache, Cli};
use lore_llm::local::Layout;
use lore_llm::shared_runtime::{LocalStatus, Priority, SharedRuntime};
use lore_llm::router::{ApiAccess, CLAUDE_SELECTED, ExternalServer, LOCAL_CURRENT, LocalAccess, ProviderFactory, StandardFactory, SubscriptionAccess};
use lore_llm::secrets::{Account, KeySource, SharedKeys};
use lore_llm::image::{ImageRequest, ImageResult};
use lore_llm::{Capabilities, LlmError, LlmProvider, LlmRequest, LlmResponse, OnEvent, Route, RouteOptions, Router, TaskTable};
use std::sync::atomic::{AtomicUsize, Ordering};

const TASKS: &str = include_str!("../tasks.toml");
/// Keychain service: the name the first versions stored the key under.
pub const SERVICE: &str = "PaperComposer";
/// Sampling temperature for local engines (what L-Paper always used;
/// lore-llm leaves it out for Claude, whose API rejects it).
pub const LOCAL_TEMPERATURE: f32 = 0.2;

/// Which engine writes. None = automatic: the task's order (local first).
#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum EngineChoice {
    Local,
    /// Claude Code CLI on the claude.ai subscription.
    Subscription,
    /// Anthropic API with a key (billed per use).
    #[serde(alias = "claude")]
    Api,
}

impl EngineChoice {
    /// The model ref the choice puts in front of a task's candidates.
    pub(crate) fn model_ref(self) -> String {
        match self {
            EngineChoice::Local => format!("local:{LOCAL_CURRENT}"),
            EngineChoice::Subscription => format!("claude-code:{CLAUDE_SELECTED}"),
            EngineChoice::Api => format!("claude-api:{CLAUDE_SELECTED}"),
        }
    }

    /// A request's `engine` word; empty, `auto` or anything else = automatic.
    pub(crate) fn parse(engine: Option<&str>) -> Option<EngineChoice> {
        engine.filter(|e| !e.is_empty() && *e != "auto").and_then(|e| serde_json::from_value(serde_json::json!(e)).ok())
    }
}

/// `claude:<alias>`, `local:<catalog id>`, `agy:<model id>`, `codex:<model>` or `key:<model>`.
fn named_model(m: &str) -> bool {
    ["claude:", "local:", "agy:", "codex:", "key:"].iter().any(|p| m.strip_prefix(p).is_some_and(|id| !id.trim().is_empty()))
}

/// `[engine]` in config.toml: an OpenAI-compatible server someone else runs
/// (llama.cpp server, Ollama, LM Studio).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct EngineConfig {
    /// Base URL ending in /v1, e.g. http://127.0.0.1:8080/v1
    pub url: Option<String>,
    pub model: Option<String>,
}

impl EngineConfig {
    /// Environment overrides the config file.
    pub fn resolve(file: Option<EngineConfig>) -> EngineConfig {
        let file = file.unwrap_or_default();
        EngineConfig {
            url: std::env::var("PAPERCOMPOSER_LLM_URL").ok().or(file.url),
            model: std::env::var("PAPERCOMPOSER_LLM_MODEL").ok().or(file.model),
        }
    }
}

#[derive(Serialize)]
pub struct EngineStatus {
    pub connected: bool,
    pub name: String,
}

#[derive(Serialize)]
pub struct ClaudeStatus {
    pub configured: bool,
    pub source: Option<KeySource>,
    /// The key with all but the last four characters hidden.
    pub masked: Option<String>,
    pub model: String,
    pub models: Vec<String>,
}

/// The most real model calls one run of the program may make (`PAPERCOMPOSER_CALL_LIMIT`;
/// no variable = no ceiling). Retries and checks count; scripted replies are no real calls.
// Without a ceiling one looping check can spend the whole quota of a real run before anyone looks.
pub struct CallLimit {
    max: Option<usize>,
    used: AtomicUsize,
    /// The tasks of the calls that were not made, one entry each.
    refused: std::sync::Mutex<Vec<String>>,
    shares: std::sync::Mutex<Shares>,
}

/// What a run with a ceiling keeps for particular work. Without a ceiling nothing here counts.
// amend11: hand-overs used a ceiling up and two tables stood sideways with no call left to rescue them.
#[derive(Default)]
struct Shares {
    /// Rescue calls made, by table.
    rescue: std::collections::BTreeMap<String, usize>,
    rewrites: usize,
    questions: usize,
    tables_settled: bool,
}

/// Calls that may go into rescuing tables, and into one table.
const RESCUE_CALLS: usize = 4;
const RESCUE_PER_TABLE: usize = 2;
/// Paragraphs that may be written again to take over a table's notes.
const REWRITES: usize = 3;
/// Questions about what a paragraph states of the tables' notes.
const QUESTIONS: usize = 4;

/// In the error of every refused call.
pub(crate) const CALL_LIMIT_SAID: &str = "模型呼叫已達上限";

impl CallLimit {
    pub fn new(max: Option<usize>) -> CallLimit {
        CallLimit { max, used: AtomicUsize::new(0), refused: Default::default(), shares: Default::default() }
    }

    fn refuse(&self, what: &str) {
        self.refused.lock().unwrap_or_else(|e| e.into_inner()).push(what.to_string());
    }

    /// Whether `table` may be asked about once more; the call itself still counts towards the ceiling.
    pub(crate) fn take_rescue(&self, table: &str) -> Result<(), String> {
        if self.max.is_none() {
            return Ok(());
        }
        let mut shares = self.shares.lock().unwrap_or_else(|e| e.into_inner());
        let all: usize = shares.rescue.values().sum();
        let own = shares.rescue.entry(table.to_string()).or_default();
        if all < RESCUE_CALLS && *own < RESCUE_PER_TABLE {
            *own += 1;
            return Ok(());
        }
        drop(shares);
        self.refuse(&format!("表格救援 {table}"));
        Err(format!("{CALL_LIMIT_SAID}（表格救援最多 {RESCUE_CALLS} 次，每張 {RESCUE_PER_TABLE} 次）"))
    }

    /// Whether one more paragraph may be written again. Until the tables are settled, what their
    /// rescue may still need is left alone.
    pub(crate) fn take_rewrite(&self) -> bool {
        let Some(max) = self.max else { return true };
        let mut shares = self.shares.lock().unwrap_or_else(|e| e.into_inner());
        let kept = if shares.tables_settled { 0 } else { RESCUE_CALLS.saturating_sub(shares.rescue.values().sum()) };
        if shares.rewrites < REWRITES && self.used.load(Ordering::SeqCst) + kept < max {
            shares.rewrites += 1;
            return true;
        }
        drop(shares);
        self.refuse("表註補寫");
        false
    }

    /// Whether one more question about a table note may be asked. A note that stays is no unfinished
    /// check: a refusal here is not listed with the calls that were left.
    pub(crate) fn take_question(&self) -> bool {
        let Some(max) = self.max else { return true };
        let mut shares = self.shares.lock().unwrap_or_else(|e| e.into_inner());
        let kept = if shares.tables_settled { 0 } else { RESCUE_CALLS.saturating_sub(shares.rescue.values().sum()) };
        let may = shares.questions < QUESTIONS && self.used.load(Ordering::SeqCst) + kept < max;
        shares.questions += usize::from(may);
        may
    }

    /// Every table has had its rescue: what is left of its share goes back to the prose.
    pub(crate) fn tables_settled(&self) {
        self.shares.lock().unwrap_or_else(|e| e.into_inner()).tables_settled = true;
    }

    // A ceiling that cannot be read is none left: a typing slip must not lift it.
    fn from_value(v: Option<&str>) -> CallLimit {
        CallLimit::new(v.map(str::trim).filter(|v| !v.is_empty()).map(|v| v.parse().unwrap_or(0)))
    }

    /// The one ceiling of this process.
    fn process() -> Arc<CallLimit> {
        static ALL: std::sync::OnceLock<Arc<CallLimit>> = std::sync::OnceLock::new();
        ALL.get_or_init(|| Arc::new(CallLimit::from_value(std::env::var("PAPERCOMPOSER_CALL_LIMIT").ok().as_deref()))).clone()
    }

    fn take(&self, task: &str) -> Result<(), LlmError> {
        let Some(max) = self.max else { return Ok(()) };
        if self.used.fetch_add(1, Ordering::SeqCst) < max {
            return Ok(());
        }
        self.refuse(task);
        Err(LlmError::Refused(format!("{CALL_LIMIT_SAID}（PAPERCOMPOSER_CALL_LIMIT={max}）"), "這次沒有呼叫模型".into()))
    }

    /// How many calls were refused so far.
    pub(crate) fn refused(&self) -> usize {
        self.refused.lock().map_or(0, |r| r.len())
    }

    /// What was not asked since `before`, for a job's warnings: a check that never ran is not a pass.
    pub(crate) fn left_since(&self, before: usize) -> Option<String> {
        let refused = self.refused.lock().unwrap_or_else(|e| e.into_inner());
        let mut tasks = std::collections::BTreeMap::new();
        for t in refused.iter().skip(before) {
            *tasks.entry(t.as_str()).or_insert(0) += 1;
        }
        if tasks.is_empty() {
            return None;
        }
        let tasks: Vec<String> = tasks.iter().map(|(t, n)| format!("{t} ×{n}")).collect();
        Some(format!("{CALL_LIMIT_SAID}，沒有做完、不算通過：{}", tasks.join("、")))
    }
}

/// A real engine behind the ceiling.
struct Limited {
    task: String,
    limit: Arc<CallLimit>,
    inner: Arc<dyn LlmProvider>,
}

#[async_trait::async_trait]
impl LlmProvider for Limited {
    fn id(&self) -> String {
        self.inner.id()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }
    fn managed_local(&self) -> bool {
        self.inner.managed_local()
    }
    async fn send(&self, req: &LlmRequest) -> Result<LlmResponse, LlmError> {
        self.limit.take(&self.task)?;
        self.inner.send(req).await
    }
    async fn stream(&self, req: &LlmRequest, on: OnEvent<'_>) -> Result<LlmResponse, LlmError> {
        self.limit.take(&self.task)?;
        self.inner.stream(req, on).await
    }
    async fn generate_image(&self, req: &ImageRequest) -> Result<ImageResult, LlmError> {
        self.limit.take(&self.task)?;
        self.inner.generate_image(req).await
    }
}

const LOCAL_LOCK: &str = "目前只允許受管理的本機模型，請選擇本機模型或自動";

pub struct Llm {
    /// Fixed for the server lifetime. Jobs, retries and UI calls share this policy.
    pub(crate) local_only: bool,
    pub catalog: Catalog,
    tasks: TaskTable,
    pub keys: SharedKeys,
    pub cli: Cli,
    /// Claude Code login status, refreshed at most once a minute.
    pub cc: Arc<Cache>,
    /// The machine's shared llama-server (lore-llm `shared_runtime`; `None` in tests).
    pub local_rt: Option<Arc<SharedRuntime>>,
    /// Where the shared model choice is kept (`private/shared/engine.toml` `[engine] model`).
    shared: RwLock<Option<lore_home::Home>>,
    /// Where models and llama.cpp live (LOCAL_LLM_HOME, or the app's own folders).
    pub layout: Layout,
    /// An external server from config.toml or the environment.
    external: RwLock<EngineConfig>,
    /// Claude model id picked in settings.
    model: RwLock<String>,
    /// PAPERCOMPOSER_CLAUDE_BASE_URL (a local stub in tests).
    base_url: String,
    /// `PAPERCOMPOSER_LLM_MOCK` (the isolated example's `--mock`, the skeleton tests): every
    /// call answered from a file of scripted replies; never the network, the CLI or a local model.
    pub mock: Option<Arc<Scripted>>,
    /// The process's ceiling on real calls; every provider made here goes through it.
    pub(crate) limit: Arc<CallLimit>,
}

/// Scripted replies per task id, in order; the last one repeats. The file is JSON:
/// `{ "pc-draft-skeleton": [ {…}, … ], "pc-draft-fill": [ … ] }` (a reply may be a JSON value or a
/// string). The tasks asked, in order, are kept for tests.
pub struct Scripted {
    replies: std::sync::Mutex<std::collections::BTreeMap<String, std::collections::VecDeque<String>>>,
    pub asked: std::sync::Mutex<Vec<(String, String)>>,
    /// `"_delay_ms": { "pc-draft-fill": 300 }`: a reply that takes time (to test edits made meanwhile).
    delays: std::collections::BTreeMap<String, u64>,
    /// `"_when": { task: [{ "has": "…" or ["…"], "reply": …, "fail": "…", "ms": 300 }] }`: answered by what
    /// the prompt holds, for calls that run side by side (the first that matches).
    when: std::collections::BTreeMap<String, Vec<serde_json::Value>>,
}

impl Scripted {
    pub fn parse(json: &str) -> Result<Scripted, String> {
        let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("mock 檔：{e}"))?;
        let obj = v.as_object().ok_or("mock 檔要是物件：{ 任務: [回覆…] }")?;
        let mut replies = std::collections::BTreeMap::new();
        let delays = obj.get("_delay_ms").and_then(|d| d.as_object()).map(|d| d.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64()?))).collect()).unwrap_or_default();
        let when = obj.get("_when").and_then(|d| d.as_object()).map(|d| d.iter().filter_map(|(k, v)| Some((k.clone(), v.as_array()?.clone()))).collect()).unwrap_or_default();
        for (task, list) in obj.iter().filter(|(k, _)| !k.starts_with('_')) {
            let list = match list {
                serde_json::Value::Array(a) => a.clone(),
                other => vec![other.clone()],
            };
            let q: std::collections::VecDeque<String> = list.into_iter().map(|r| match r {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            }).collect();
            replies.insert(task.clone(), q);
        }
        Ok(Scripted { replies: std::sync::Mutex::new(replies), asked: std::sync::Mutex::new(vec![]), delays, when })
    }

    pub fn load(path: &std::path::Path) -> Result<Scripted, String> {
        Scripted::parse(&std::fs::read_to_string(path).map_err(|e| format!("{}：{e}", path.display()))?)
    }

    /// The reply for `task` after its scripted delay.
    pub async fn answer(&self, task: &str, prompt: &Prompt) -> Result<String, String> {
        if let Some(x) = self.when.get(task).into_iter().flatten().find(|x| {
            // one string, or several that must all be there
            let all = x["has"].as_array().cloned().unwrap_or_else(|| vec![x["has"].clone()]);
            all.iter().all(|h| h.as_str().is_some_and(|h| prompt.user.contains(h)))
        }) {
            if let Ok(mut a) = self.asked.lock() {
                a.push((task.to_string(), prompt.user.clone()));
            }
            tokio::time::sleep(std::time::Duration::from_millis(x["ms"].as_u64().unwrap_or(0))).await;
            return match (x["fail"].as_str(), &x["reply"]) {
                (Some(e), _) => Err(e.to_string()),
                (None, serde_json::Value::String(s)) => Ok(s.clone()),
                (None, v) => Ok(v.to_string()),
            };
        }
        if let Some(ms) = self.delays.get(task) {
            tokio::time::sleep(std::time::Duration::from_millis(*ms)).await;
        }
        self.reply(task, prompt)
    }

    /// The next reply for `task` (the last one again when only one is left).
    pub fn reply(&self, task: &str, prompt: &Prompt) -> Result<String, String> {
        if let Ok(mut a) = self.asked.lock() {
            a.push((task.to_string(), prompt.user.clone()));
        }
        let mut r = self.replies.lock().map_err(|_| "mock".to_string())?;
        let q = r.get_mut(task).ok_or_else(|| format!("mock 沒有 {task} 的回覆"))?;
        match q.len() {
            0 => Err(format!("mock 沒有 {task} 的回覆")),
            1 => Ok(q[0].clone()),
            _ => Ok(q.pop_front().unwrap_or_default()),
        }
    }
}

impl Llm {
    pub fn new(catalog: Catalog, tasks: TaskTable, local_rt: Option<Arc<SharedRuntime>>, layout: Layout, external: EngineConfig, model: Option<String>) -> Llm {
        let model = model.filter(|m| !m.trim().is_empty()).unwrap_or_else(|| catalog.cloud.default.clone());
        Llm {
            local_only: std::env::var_os("PAPERCOMPOSER_LOCAL_MODELS_ONLY").is_some(),
            catalog,
            tasks,
            keys: SharedKeys::for_app(SERVICE, None),
            cli: Cli::default(),
            cc: Arc::new(Cache::default()),
            local_rt,
            shared: RwLock::new(None),
            layout,
            external: RwLock::new(external),
            model: RwLock::new(model),
            base_url: std::env::var("PAPERCOMPOSER_CLAUDE_BASE_URL").unwrap_or_else(|_| lore_llm::claude_api::DEFAULT_BASE_URL.into()),
            mock: std::env::var_os("PAPERCOMPOSER_LLM_MOCK").map(|p| Arc::new(Scripted::load(std::path::Path::new(&p)).unwrap_or_else(|e| panic!("{e}")))),
            limit: CallLimit::process(),
        }
    }

    /// The app's tasks over lore-llm's shared ones, then the user's file.
    pub fn task_table(user_file: Option<&std::path::Path>) -> Result<TaskTable, String> {
        let base = TaskTable::bundled().merge(TaskTable::parse(TASKS)?).merge(lore_plot::propose::task_table()).merge(lore_flow::llm::task_table()).merge(lore_polish::task_table()).merge(lore_cards::search::task_table());
        TaskTable::load(base, user_file)
    }

    pub fn model(&self) -> String {
        self.model.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_model(&self, m: String) {
        *self.model.write().unwrap_or_else(|e| e.into_inner()) = m;
    }

    pub fn cloud_models(&self) -> Vec<String> {
        self.catalog.cloud.models.iter().map(|m| m.id.clone()).collect()
    }

    pub fn set_external(&self, e: EngineConfig) {
        *self.external.write().unwrap_or_else(|e| e.into_inner()) = e;
    }

    fn external(&self) -> Option<ExternalServer> {
        if self.local_only { return None; }
        let e = self.external.read().unwrap_or_else(|e| e.into_inner());
        e.url.clone().map(|url| ExternalServer { url, model: e.model.clone() })
    }

    pub fn key(&self) -> Option<(String, KeySource)> {
        self.keys.get(None, &Account::Single)
    }

    /// Store (or with an empty string, remove) the key in the OS keychain.
    pub fn save_key(&self, k: &str) -> Result<(), String> {
        self.keys.save(k, &Account::Single).map(|_| ())
    }

    pub fn claude_status(&self) -> ClaudeStatus {
        let k = self.key();
        ClaudeStatus {
            configured: k.is_some(),
            masked: k.as_ref().map(|(k, _)| lore_llm::secrets::mask(k)),
            source: k.map(|(_, s)| s),
            model: self.model(),
            models: self.cloud_models(),
        }
    }

    /// Read the shared model choice from `home` (re-read on every call).
    pub fn share_engine(&self, home: lore_home::Home) {
        *self.shared.write().unwrap_or_else(|e| e.into_inner()) = Some(home);
    }

    /// `engine.toml` `[engine]`: the shared default model ids.
    pub fn shared_engine(&self) -> lore_home::engine::SharedEngine {
        self.shared.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|h| h.engine()).unwrap_or_default()
    }

    /// A local engine to ask: an external server, or a chosen model on the shared llama-server.
    pub async fn local_configured(&self) -> bool {
        self.external().is_some() || (self.local_rt.is_some() && self.shared_engine().model.is_some())
    }

    pub async fn ready(&self, e: EngineChoice) -> bool {
        if self.local_only && e != EngineChoice::Local { return false; }
        if self.mock.is_some() {
            return true;
        }
        match e {
            EngineChoice::Local => self.local_configured().await,
            EngineChoice::Subscription => self.cc.get(&self.cli, false).await.ready,
            EngineChoice::Api => self.key().is_some(),
        }
    }

    /// Local engines: the external server or the runtime (`local:current`),
    /// catalog models from the model folder; Taiwan usage, abliterated
    /// models allowed.
    fn local_access(&self) -> LocalAccess {
        let e = self.shared_engine();
        LocalAccess {
            layout: Some(self.layout.clone()),
            external: self.external(),
            shared: self.local_rt.clone(),
            default_model: e.model,
            fallback_home: crate::loreforge_home().local_home(),
            vision_model: e.vision_model,
            zh_tw: lore_llm::zhtw::from_home(Some(&crate::loreforge_home())),
            include_uncensored: true,
            ..Default::default()
        }
    }

    /// Status light for the local engine.
    pub async fn local_status(&self) -> EngineStatus {
        let label = |id: &str| self.catalog.get(id).map(|m| format!("{} {}", m.name, m.variant)).unwrap_or_else(|| id.to_string());
        if let Some(ext) = self.external() {
            let connected = match self.local_access().current(&self.catalog).await {
                Ok(p) => p.ping().await,
                Err(_) => false,
            };
            return EngineStatus { connected, name: ext.model.unwrap_or_else(|| "本機模型".into()) };
        }
        let chosen = self.shared_engine().model;
        let Some(rt) = &self.local_rt else { return EngineStatus { connected: false, name: "未連接模型".into() } };
        let snap = rt.snapshot().await;
        match (&snap.status, chosen) {
            // loaded (by any app): ready to answer
            (LocalStatus::Loaded { model }, _) => EngineStatus { connected: true, name: label(model) },
            // chosen, loads on the first request (or waits / loads now): the same words as every app
            (st, Some(m)) => EngineStatus { connected: false, name: format!("{} · {}", label(&m), st.text(&self.catalog)) },
            (_, None) => EngineStatus { connected: false, name: "未連接模型".into() },
        }
    }

    /// Engines for the current settings.
    fn factory(&self) -> StandardFactory {
        let mut f = StandardFactory::new(self.catalog.clone());
        // As in Reader, disable host CLI discovery for unit tests. Isolating
        // keys alone cannot keep automatic routing from opening a login tab.
        #[cfg(test)]
        { f.agy_bin = Some(Default::default()); }
        f.prefer_subscription = true;
        f.selected_claude = Some(self.model());
        f.api = self.key().map(|(k, _)| ApiAccess { base_url: self.base_url.clone(), api_key: k, fallbacks: true });
        f.subscription = Some(SubscriptionAccess { cli: self.cli.clone(), cache: self.cc.clone(), allow_web: true, temp_prefix: "papercomposer-claude".into() });
        f.local = Some(self.local_access());
        f
    }

    /// Bypass saved task choices, API keys, subscription and external compatibility servers.
    async fn managed_route(&self, task: &str, picked: &str) -> Result<Route, String> {
        let model = match picked {
            "" | "auto" | "local" | "local:managed" => "local:current",
            m if m.starts_with("local:") => m,
            _ => return Err(LOCAL_LOCK.into()),
        };
        let mut f = StandardFactory::new(self.catalog.clone());
        let mut local = self.local_access();
        local.external = None;
        f.local = Some(local);
        let opts = RouteOptions::only(model).with_priority(Priority::Interactive);
        let route = Router::new(self.tasks.clone(), f).provider_for_with(task, &opts).await
            .map_err(|_| "這個任務沒有可用的受管理本機模型，請檢查本機設定".to_owned())?;
        if !route.provider.managed_local() { return Err(LOCAL_LOCK.into()); }
        Ok(self.limited(route))
    }

    /// The engine for a task. A choice from the engine switch is that
    /// engine or nothing (the reason); without one the task's order decides.
    /// Every call here answers an open request (a generate button, a draft step), so a local
    /// model is asked at interactive priority.
    pub async fn route(&self, task: &str, choice: Option<EngineChoice>) -> Result<Route, String> {
        // scripted replies only: a feature without a script never reaches a real engine
        if self.mock.is_some() {
            return Err(format!("假模型模式：{task} 沒有腳本"));
        }
        if self.local_only {
            if choice.is_some_and(|c| c != EngineChoice::Local) { return Err(LOCAL_LOCK.into()); }
            return self.managed_route(task, "local:managed").await;
        }
        let opts = choice.map(|c| RouteOptions::only(c.model_ref())).unwrap_or_default().with_priority(Priority::Interactive);
        let router = Router::new(self.tasks.clone(), self.factory());
        router.provider_for_with(task, &opts).await.map(|r| self.limited(r)).map_err(|e| route_error(&e, choice.is_some()))
    }

    /// Every engine this server calls comes out of here, so no path walks around the ceiling.
    fn limited(&self, mut route: Route) -> Route {
        route.provider = Arc::new(Limited { task: route.task.clone(), limit: self.limit.clone(), inner: route.provider });
        route
    }

    /// The engine for a task from a request's `engine` word (`local`, `subscription`, `api` /
    /// `claude`; empty or `auto` = the task's order). 語句潤飾 alone may also name its model
    /// (`claude:<alias>`, `local:<catalog id>`, `agy:<model id>`: L-Echo's model menu): that
    /// model or an error, never another one; every other task ignores a name.
    pub async fn route_engine(&self, task: &str, engine: Option<&str>) -> Result<Route, String> {
        if self.mock.is_some() {
            return Err(format!("假模型模式：{task} 沒有腳本"));
        }
        if self.local_only { return self.managed_route(task, engine.unwrap_or_default()).await; }
        self.route_engine_with(self.factory(), task, engine).await
    }

    async fn route_engine_with<F: ProviderFactory>(&self, factory: F, task: &str, engine: Option<&str>) -> Result<Route, String> {
        let named = engine.filter(|m| task == lore_polish::TASK && named_model(m));
        let choice = if named.is_some() { None } else { EngineChoice::parse(engine) };
        let opts = match (named, choice) {
            (Some(m), _) => RouteOptions::only(m),
            (None, Some(c)) => RouteOptions::only(c.model_ref()),
            (None, None) => RouteOptions::default(),
        }
        .with_priority(Priority::Interactive);
        Router::new(self.tasks.clone(), factory).provider_for_with(task, &opts).await.map(|r| self.limited(r)).map_err(|e| route_error(&e, named.is_some() || choice.is_some()))
    }

    fn task_request(&self, route: &Route, prompt: &Prompt, extra: Option<&str>, schema: Option<serde_json::Value>) -> Result<LlmRequest, String> {
        let mut req = request(route, prompt, extra, schema);
        if route.provider.managed_local() {
            let home = self.shared.read().unwrap_or_else(|e| e.into_inner());
            if let Some(dir) = home.as_ref().and_then(|h| h.app_dir("PaperComposer")) {
                local_rules(&dir, &route.task, &mut req)?;
            }
        }
        Ok(req)
    }

    /// Run `task` on one exact model ref ("claude:haiku", "local:current"),
    /// no fallback: the draft window's model picker.
    pub async fn complete_on(&self, task: &str, model_ref: &str, prompt: &Prompt, extra: Option<&str>, schema: Option<serde_json::Value>) -> Result<String, String> {
        if let Some(m) = &self.mock {
            return m.answer(task, &as_sent(prompt, extra)).await;
        }
        let route = if self.local_only || model_ref == "local:managed" {
            self.managed_route(task, model_ref).await?
        } else {
            let router = Router::new(self.tasks.clone(), self.factory());
            router.provider_for_with(task, &RouteOptions::only(model_ref).with_priority(Priority::Interactive)).await.map(|r| self.limited(r)).map_err(|e| route_error(&e, true))?
        };
        let req = self.task_request(&route, prompt, extra, schema)?;
        route.provider.complete(&req).await.map_err(|e| e.to_string())
    }

    /// Run one prompt as `task`. `extra` is appended to the user prompt (the
    /// retry feedback); `schema` asks for JSON of that shape.
    pub async fn complete(&self, task: &str, choice: Option<EngineChoice>, prompt: &Prompt, extra: Option<&str>, schema: Option<serde_json::Value>) -> Result<String, String> {
        if let Some(m) = &self.mock {
            return m.answer(task, &as_sent(prompt, extra)).await;
        }
        let route = self.route(task, choice).await?;
        let req = self.task_request(&route, prompt, extra, schema)?;
        route.provider.complete(&req).await.map_err(|e| e.to_string())
    }
}

/// The prompt as a real call reads it (`extra` is appended to the user part), for the mock's log.
fn as_sent(prompt: &Prompt, extra: Option<&str>) -> Prompt {
    match extra {
        Some(x) => Prompt { system: prompt.system.clone(), user: format!("{}\n{x}", prompt.user) },
        None => prompt.clone(),
    }
}

/// Never attach a local rule to a reusable prompt. Each attempt gets its own request.
// Cloud engines never read these files, so a rule moved here vanishes for them.
fn local_rules(dir: &std::path::Path, task: &str, req: &mut LlmRequest) -> Result<(), String> {
    if !task.starts_with("pc-") || !task.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Ok(());
    }
    let file = dir.join("prompts/local").join(format!("{task}.md"));
    let err = || format!("請檢查本機規則 prompts/local/{task}.md");
    let path = match file.canonicalize() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(err()),
        Ok(p) => p,
    };
    if !path.starts_with(dir.canonicalize().map_err(|_| err())?.join("prompts/local")) {
        return Err(err());
    }
    let rules = std::fs::read_to_string(path).map_err(|_| err())?;
    if !rules.trim().is_empty() {
        req.system.push_str("\nAuthor preferences (only where consistent with evidence and the target venue):\n");
        req.system.push_str(rules.trim());
    }
    Ok(())
}

/// A routing failure as the error text the UI gets: the message, or — when the other
/// engine could run (「改用本機」／「改用 Claude」) — `RouteError::payload` as JSON, which
/// the page's api() reads back into the message and that one-click choice.
pub fn route_error(e: &lore_llm::RouteError, reason: bool) -> String {
    if e.alternative().is_some() { e.payload(reason).to_string() } else if reason { e.reason() } else { e.to_string() }
}

/// The request for a prompt: max 4096 tokens unless the task says otherwise,
/// temperature 0.2 on local engines.
pub fn request(route: &Route, prompt: &Prompt, extra: Option<&str>, schema: Option<serde_json::Value>) -> LlmRequest {
    let mut user = prompt.user.clone();
    if let Some(e) = extra {
        user += "\n";
        user += e;
    }
    let mut req = LlmRequest::prompt(prompt.system.clone(), user).temperature(LOCAL_TEMPERATURE);
    if let Some(s) = schema {
        req = req.json(s);
    }
    route.apply(req)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn no_call_is_made_over_the_limit() {
        use lore_llm::MockProvider;
        use lore_llm::router::MockFactory;
        let mock = |name: &str| -> Arc<dyn lore_llm::LlmProvider> { Arc::new(MockProvider::new(vec![]).named(name)) };
        let mut l = llm(None);
        let ceiling = Arc::new(CallLimit::new(Some(2)));
        Arc::get_mut(&mut l).unwrap().limit = ceiling.clone();
        let engine = Arc::new(MockProvider::new(["not json", "{}", "third"].map(String::from).to_vec()).named("demo"));
        let f = MockFactory::default().with("claude:haiku", engine.clone() as Arc<dyn lore_llm::LlmProvider>).with("local:current", mock("other"));
        let route = l.route_engine_with(&f, lore_polish::TASK, Some("claude:haiku")).await.unwrap();
        let req = LlmRequest::prompt("generic", "Zorp").json(serde_json::json!({"type": "object"}));
        // the retry of a bad reply is a call like any other
        lore_llm::complete_json(route.provider.as_ref(), &req).await.unwrap();
        assert_eq!(ceiling.refused(), 0);
        let err = route.provider.complete(&req).await.unwrap_err().to_string();
        assert!(err.contains(CALL_LIMIT_SAID) && err.contains("PAPERCOMPOSER_CALL_LIMIT=2"), "{err}");
        let again = l.route_engine_with(&f, lore_polish::TASK, Some("claude:haiku")).await.unwrap();
        assert!(again.provider.stream(&req, &|_| {}).await.is_err(), "a new route has no new allowance");
        assert_eq!(engine.seen.lock().unwrap().len(), 2);
        let left = ceiling.left_since(0).unwrap();
        assert!(left.contains("不算通過") && left.contains(&format!("{} ×2", lore_polish::TASK)), "{left}");
        assert!(ceiling.left_since(2).is_none());
    }

    // a ceiling used up on rewriting left a table sideways that one call would have set upright
    #[test]
    fn handover_cannot_starve_table_rescue() {
        let run = CallLimit::new(Some(16));
        // nine paragraphs written and checked, and three more calls since
        for _ in 0..12 {
            run.take("pc-compose-paragraph").unwrap();
        }
        assert!(!run.take_rewrite(), "the last four calls are the tables'");
        for table in ["tab:zorp", "tab:wug"] {
            assert!(run.take_rescue(table).is_ok() && run.take_rescue(table).is_ok());
        }
        assert!(run.take_rescue("tab:blicket").is_err(), "four rescue calls in all");
        assert!(run.take_rewrite() && run.take_rewrite() && run.take_rewrite(), "nothing is owed to the tables any more");
        assert!(!run.take_rewrite(), "three rewrites in all");

        let run = CallLimit::new(Some(16));
        assert!(run.take_rescue("tab:zorp").is_ok() && run.take_rescue("tab:zorp").is_ok() && run.take_rescue("tab:zorp").is_err(), "two a table");
        for _ in 0..14 {
            run.take("pc-compose-paragraph").unwrap();
        }
        assert!(!run.take_rewrite());
        // tables that needed less give the rest back
        run.tables_settled();
        assert!(run.take_rewrite());
        assert!(run.left_since(0).unwrap().contains("表格救援 tab:zorp ×1"), "{:?}", run.left_since(0));

        let free = CallLimit::new(None);
        assert!((0..20).all(|_| free.take_rewrite() && free.take_rescue("tab:zorp").is_ok()));
    }

    #[test]
    fn questions_never_take_the_rescue_share() {
        let run = CallLimit::new(Some(5));
        run.take("pc-compose-paragraph").unwrap();
        assert!(!run.take_question(), "the four calls left are the tables'");
        run.tables_settled();
        assert!((0..4).all(|_| run.take_question()) && !run.take_question(), "four a run");
        assert_eq!(run.refused(), 0, "a note that stays is no unfinished job");
        let spent = CallLimit::new(Some(1));
        spent.tables_settled();
        spent.take("pc-compose-paragraph").unwrap();
        assert!(!spent.take_question());
        assert!((0..9).all(|_| CallLimit::new(None).take_question()));
    }

    #[test]
    fn no_variable_means_no_limit_and_a_bad_one_allows_nothing() {
        for unset in [None, Some(""), Some("  ")] {
            let free = CallLimit::from_value(unset);
            assert!((0..1000).all(|_| free.take("pc-draft-fill").is_ok()));
        }
        assert!(CallLimit::from_value(Some("many")).take("pc-draft-fill").is_err());
        let one = CallLimit::from_value(Some(" 1 "));
        assert!(one.take("pc-draft-fill").is_ok() && one.take("pc-draft-fill").is_err());
    }

    #[test]
    fn local_rule_is_per_request_and_task() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prompts/local");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("pc-draft-record.md"), "synthetic preference").unwrap();
        let base = LlmRequest::prompt("generic", "test");
        let mut local = base.clone();
        local_rules(dir.path(), "pc-draft-record", &mut local).unwrap();
        assert!(local.system.contains("synthetic preference"));
        let mut other = base.clone();
        local_rules(dir.path(), "pc-draft-outline", &mut other).unwrap();
        assert_eq!(other.system, base.system);
        assert_eq!(base.system, "generic");
    }

    #[tokio::test]
    async fn managed_pick_cannot_use_the_configured_external_server() {
        let l = llm(Some("http://127.0.0.1:1/v1".into()));
        let prompt = Prompt { user: "demo".into(), system: "generic".into() };
        let err = l.complete_on("pc-draft-figures", "local:managed", &prompt, None, None).await.unwrap_err();
        assert!(!err.is_empty());
        assert!(!err.contains("127.0.0.1:1"));
    }

    #[tokio::test]
    async fn locked_server_refuses_cloud_and_external_even_on_retry() {
        let mut l = llm(Some("http://127.0.0.1:1/v1".into()));
        Arc::get_mut(&mut l).unwrap().local_only = true;
        assert!(l.external().is_none());
        assert!(!l.ready(EngineChoice::Subscription).await);
        assert!(!l.ready(EngineChoice::Local).await);
        let prompt = Prompt { user: "synthetic".into(), system: "demo".into() };
        for choice in [EngineChoice::Subscription, EngineChoice::Api] {
            assert_eq!(l.route("pc-draft-skeleton", Some(choice)).await.err().unwrap(), LOCAL_LOCK);
        }
        for picked in ["agy:example", "claude:sonnet", "claude-api:selected", "unknown"] {
            assert_eq!(l.route_engine(lore_polish::TASK, Some(picked)).await.err().unwrap(), LOCAL_LOCK);
            assert_eq!(l.complete_on("pc-draft-fill", picked, &prompt, Some("retry"), None).await.unwrap_err(), LOCAL_LOCK);
        }
        let live = crate::draft::engine::Live { llm: &l, table: Llm::task_table(None).unwrap() };
        use crate::draft::engine::Engines;
        assert_eq!(live.candidates("pc-draft-skeleton", None), ["local:managed"]);
        assert!(l.route("pc-draft-skeleton", None).await.is_err());
    }

    fn first_candidates(task: &str) -> Vec<String> {
        let t = Llm::task_table(None).unwrap();
        let spec = t.task.get(task).unwrap();
        let s = lore_llm::shared::EngineSettings::default();
        lore_llm::router::plan(task, spec, None, &Default::default(), Some(&s)).candidates
    }

    /// 排骨架 lays out the whole paper: cloud only (no class: the local model is never a candidate).
    #[test]
    fn skeleton_plan_never_routes_to_the_local_model() {
        assert_eq!(first_candidates("pc-draft-skeleton"), vec!["agy:gemini-4-neon-medium".to_string(), "claude:opus".to_string()]);
    }

    /// 暫存's repair: fast cloud first, the local model after it.
    #[test]
    fn skeleton_repair_routes_claude_first() {
        assert_eq!(first_candidates("pc-draft-skeleton-repair"), vec!["agy:gemini-4-hydrogen-low".to_string(), "claude:haiku".to_string(), "local:current".to_string()]);
    }

    /// 補肉: fast cloud first (cloud first, local as fallback); an explicit `local` route puts local first.
    #[test]
    fn skeleton_fill_routes_claude_first() {
        assert_eq!(first_candidates("pc-draft-fill"), vec!["agy:gemini-4-hydrogen-low".to_string(), "claude:haiku".to_string(), "local:current".to_string()]);
        let t = Llm::task_table(None).unwrap();
        let spec = t.task.get("pc-draft-fill").unwrap();
        let mut local_only = lore_llm::shared::EngineSettings::default();
        local_only.overrides.insert("pc-draft-fill".into(), lore_llm::shared::RouteMode::Local);
        let other = lore_llm::router::plan("pc-draft-fill", spec, None, &Default::default(), Some(&local_only)).candidates;
        assert_eq!(other.first().map(String::as_str), Some("local:current"), "an explicit local route puts local first");
    }

    #[test]
    fn scripted_replies_per_task_in_order_the_last_repeats() {
        let m = Scripted::parse(r#"{ "a": [{"x":1}, "two"], "b": "only" }"#).unwrap();
        let p = Prompt { system: String::new(), user: "u".into() };
        assert_eq!(m.reply("a", &p).unwrap(), r#"{"x":1}"#);
        assert_eq!(m.reply("a", &p).unwrap(), "two");
        assert_eq!(m.reply("a", &p).unwrap(), "two");
        assert_eq!(m.reply("b", &p).unwrap(), "only");
        assert!(m.reply("c", &p).unwrap_err().contains("c"));
        assert_eq!(m.asked.lock().unwrap().len(), 5);
    }

    /// 深度討論 is cloud only: with the shared settings installed (any class routes), the local
    /// model is never a candidate (a class on the task let `ask` put it first: 70 s+ replies).
    #[test]
    fn discuss_never_routes_to_the_local_model() {
        let t = Llm::task_table(None).unwrap();
        let spec = t.task.get("pc-draft-discuss").unwrap();
        let s = lore_llm::shared::EngineSettings::default();
        let p = lore_llm::router::plan("pc-draft-discuss", spec, None, &Default::default(), Some(&s));
        assert!(p.candidates.iter().all(|c| !c.starts_with("local:")), "cloud-only: {:?}", p.candidates);
        assert_eq!(p.candidates.first().map(String::as_str), Some("agy:gemini-4-hydrogen-medium"));
    }
    use std::path::PathBuf;
    use lore_llm::{OpenAiCompat, OpenAiCompatConfig};
    use lore_llm::secrets::KeyStore;

    #[tokio::test]
    async fn test_factory_never_discovers_google_cli() {
        let f = llm(None).factory();
        assert!(f.agy_bin.as_ref().is_some_and(|p| p.as_os_str().is_empty()));
    }

    fn llm(external: Option<String>) -> Arc<Llm> {
        let tasks = Llm::task_table(None).unwrap();
        let home = std::env::temp_dir().join(format!("pc-llm-{}", std::process::id()));
        let mut l = Llm::new(Catalog::bundled(), tasks, None, Layout::shared(&home), EngineConfig { url: external, model: None }, Some("claude-haiku-5-5".into()));
        l.keys.isolate(); // never the real keychain in tests
        l.cli = Cli { bin: Some(std::env::temp_dir().join("pc-no-such-claude")), config_dir: None };
        Arc::new(l)
    }

    #[test]
    fn app_tasks_parse_and_cover_every_use() {
        let t = Llm::task_table(None).unwrap();
        for id in ["pc-compose-paragraph", "pc-soft-check", "pc-decompose", "pc-outline", "pc-caption", "pc-thesis-check", "pc-ref-queries", "pc-ref-rank", "pc-ref-notes", "pc-cite-extract", "pc-engine-test", "pc-book-plan", "pc-book-suggest", "pc-book-chapter"] {
            assert!(t.task.contains_key(id), "{id}");
        }
        // Keep the aliases until planning so shared tier overrides apply at request time.
        for id in ["pc-outline", "pc-ref-queries", "pc-ref-rank", "pc-cite-extract", "pc-book-plan", "pc-book-suggest", "pc-book-chapter", "pc-compose-paragraph"] {
            assert_eq!(t.task[id].default, "tier:balanced", "{id}");
            assert_eq!(t.task[id].fallback.as_deref(), Some("tier:fallback-balanced"), "{id}");
            let mut settings = lore_llm::shared::EngineSettings::default();
            settings.tiers.insert("balanced".into(), "agy:primary-test".into());
            settings.tiers.insert("fallback-balanced".into(), "claude:sonnet".into());
            let plan = lore_llm::router::plan(id, &t.task[id], None, &RouteOptions::default(), Some(&settings));
            assert_eq!(plan.candidates.first().map(String::as_str), Some("agy:primary-test"), "{id}");
            assert!(plan.candidates.iter().any(|c| c == "claude:sonnet"), "{id}");
        }
    }

    #[tokio::test]
    async fn choices_map_to_strict_overrides() {
        // Nothing set up: no local/Claude engine, and a choice says why.
        let l = llm(None);
        assert!(!l.ready(EngineChoice::Local).await && !l.ready(EngineChoice::Api).await);
        let e = l.route("pc-compose-paragraph", Some(EngineChoice::Local)).await.unwrap_err();
        assert!(e.contains("本機"), "{e}");
        assert!(l.route("pc-caption", None).await.is_err());

        // An external server is the local engine; local-first tasks pick it without fallback.
        let l = llm(Some("http://127.0.0.1:9/v1".into()));
        assert!(l.ready(EngineChoice::Local).await);
        let r = l.route("pc-caption", None).await.unwrap();
        assert_eq!(r.provider.id(), "llama-server:local");
        assert!(!r.fallback_used);
        let r = l.route("pc-compose-paragraph", Some(EngineChoice::Local)).await.unwrap();
        assert_eq!(r.provider.id(), "llama-server:local");
        assert!(!r.fallback_used);
        // Asking for the API without a key does not fall back to local.
        let e = l.route("pc-compose-paragraph", Some(EngineChoice::Api)).await.unwrap_err();
        assert!(e.contains("API key"), "{e}");
        // Local-first task with external server routes directly to local.
        assert_eq!(l.route("pc-decompose", None).await.unwrap().provider.id(), "llama-server:local");
    }

    #[tokio::test]
    async fn only_sentence_polish_can_name_its_model() {
        use lore_llm::MockProvider;
        use lore_llm::router::MockFactory;
        let mock = |name: &str| -> Arc<dyn lore_llm::LlmProvider> { Arc::new(MockProvider::new(vec![]).named(name)) };
        let f = MockFactory::default()
            .with("claude:selected", mock("mock:selected"))
            .with("claude-code:selected", mock("mock:subscription"))
            .with("local:current", mock("mock:current"))
            .with("local:qwen3.5-9b-q8", mock("mock:qwen"))
            .with("claude:haiku", mock("mock:haiku"))
            .with("agy:m-1", mock("mock:google"))
            .with("agy:gemini-4-hydrogen-medium", mock("mock:agy-med"));
        let l = llm(None);
        let polish = lore_polish::TASK;
        assert!(Llm::task_table(None).unwrap().task[polish].agy, "the polish task may name agy: models");
        let id = |r: Result<Route, String>| r.unwrap().provider.id();
        // as before: the task's order, and the engine switch's words
        let auto = id(l.route_engine_with(&f, polish, None).await);
        assert_eq!(auto, "mock:agy-med", "the polish task uses tier:balanced");
        assert_eq!(id(l.route_engine_with(&f, polish, Some("auto")).await), auto);
        assert_eq!(id(l.route_engine_with(&f, polish, Some("local")).await), "mock:current");
        assert_eq!(id(l.route_engine_with(&f, polish, Some("subscription")).await), "mock:subscription");
        // a named model: that one
        assert_eq!(id(l.route_engine_with(&f, polish, Some("agy:m-1")).await), "mock:google");
        assert_eq!(id(l.route_engine_with(&f, polish, Some("claude:haiku")).await), "mock:haiku");
        assert_eq!(id(l.route_engine_with(&f, polish, Some("local:qwen3.5-9b-q8")).await), "mock:qwen");
        // a model that is not there: an error in one line, never another model
        let e = l.route_engine_with(&f, polish, Some("claude:sonnet")).await.err().unwrap();
        assert!(!e.is_empty() && !e.contains('\n'), "{e}");
        assert!(l.route_engine_with(&f, polish, Some("agy:m-2")).await.is_err());
        // half a name is no name
        assert_eq!(id(l.route_engine_with(&f, polish, Some("claude:")).await), auto);
        // every other task ignores a named model, Google included
        let outline = id(l.route_engine_with(&f, "pc-outline", None).await);
        for name in ["agy:m-1", "claude:haiku", "local:qwen3.5-9b-q8"] {
            assert_eq!(id(l.route_engine_with(&f, "pc-outline", Some(name)).await), outline, "{name}");
        }
    }

    #[tokio::test]
    async fn api_choice_uses_the_model_from_settings() {
        let l = llm(Some("http://127.0.0.1:9/v1".into()));
        let dir = tempfile_dir("pc-llm-key");
        let mut ks = KeyStore::anthropic("pc-test", Some(dir.clone()));
        ks.use_keychain = false;
        ks.env_var = None;
        ks.save("test-key", &Account::Single).unwrap();
        let mut inner = Arc::try_unwrap(l).ok().unwrap();
        inner.keys = SharedKeys { main: ks, old: vec![] };
        let l = Arc::new(inner);
        let r = l.route("pc-outline", Some(EngineChoice::Api)).await.unwrap();
        assert_eq!(r.provider.id(), "claude:claude-haiku-5-5");
        let r = l.route("pc-caption", None).await.unwrap();
        assert_eq!(r.provider.id(), "llama-server:local", "auto: local before Claude");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn local_requests_carry_the_schema() {
        let l = llm(Some("http://127.0.0.1:9/v1".into()));
        let route = l.route("pc-soft-check", Some(EngineChoice::Local)).await.unwrap();
        let schema = pc_core::softcheck::reply_schema();
        let req = request(&route, &Prompt { system: "s".into(), user: "u".into() }, Some("again"), Some(schema.clone()));
        assert_eq!(req.json_schema.as_ref(), Some(&schema));
        assert_eq!(req.messages[0].text(), "u\nagain");
        let body = OpenAiCompat::new(OpenAiCompatConfig::llama_server("http://x/v1", "local")).body(&req);
        assert_eq!(body["response_format"]["type"], "json_schema");
        assert_eq!(body["response_format"]["json_schema"]["schema"], schema);
        assert!((body["temperature"].as_f64().unwrap() - 0.2).abs() < 1e-6, "local engines write at 0.2");
        // Claude gets the same request without sampling parameters.
        let claude = lore_llm::ClaudeApi::new(lore_llm::ClaudeApiConfig::new("claude-haiku-5-5"), "test-key").body(&req);
        assert!(claude.get("temperature").is_none());
    }

    fn tempfile_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
