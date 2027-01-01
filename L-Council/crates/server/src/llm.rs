//! Model calls through lore-llm for the tasks of `tasks.toml` (docs/l-council.md §5.4). Owned by
//! the main line; a package builds an [`Ask`] and sends it with one of the four calls of
//! [`Models`]. Tests use [`Models::scripted`]: never a real engine.
//!
//! Wiring follows L-Chron: the task table is lore-llm's bundled tasks + this app's `tasks.toml` +
//! the author's `private/LoreCouncil/tasks.toml`; the engine is the task's own order (Claude
//! subscription or key, the shared local model, `agy` for tasks that allow it). A call that fails
//! once it runs is tried once more on the other kind of engine.

use async_trait::async_trait;
use lc_core::{Cloud, Error, OnPiece, Picture, Result, Source};
use lore_llm::catalog::Catalog;
use lore_llm::claude_code::{Cache, Cli};
use lore_llm::router::{ApiAccess, LocalAccess, StandardFactory, SubscriptionAccess};
use lore_llm::secrets::{Account, SharedKeys};
use lore_llm::shared_runtime::SharedRuntime;
use lore_llm::{LlmError, LlmProvider, LlmRequest, ModelRef, ProviderFactory, RouteOptions, Router, StreamEvent, TaskTable};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Keychain service of the data id `LoreCouncil`.
pub const SERVICE: &str = "LoreCouncil";
/// Short name in `ports.json` and the shared local-model registry.
pub const APP: &str = "lc";

/// The task ids of `tasks.toml`.
pub mod task {
    pub const HAND: &str = "lc-hand";
    pub const SPEAK: &str = "lc-speak";
    pub const GHOST: &str = "lc-ghost";
    pub const SEARCH: &str = "lc-search";
    pub const SCRIBE: &str = "lc-scribe";
    pub const SUGGEST: &str = "lc-suggest";
    pub const PREP_QUERIES: &str = "lc-prep-queries";
    pub const PREP_RANK: &str = "lc-prep-rank";
    pub const PREP_NOTES: &str = "lc-prep-notes";
    pub const ALL: [&str; 9] = [HAND, SPEAK, GHOST, SEARCH, SCRIBE, SUGGEST, PREP_QUERIES, PREP_RANK, PREP_NOTES];
}

/// How long the cloud is left alone after it refused a call (and the first call after that is the
/// probe); each refusal right after a pause doubles it, up to [`CLOUD_PAUSE_CAP_SECONDS`].
pub const CLOUD_PAUSE_SECONDS: u64 = 120;
pub const CLOUD_PAUSE_CAP_SECONDS: u64 = 900;
/// What a cloud error that retrying at once cannot fix holds (case-folded): a spend limit, a quota,
/// credit, a rate limit, an overloaded service, a login that is gone. A timeout or a reset
/// connection (an unstable network) is not among them. (A bare "rate" would match "generate" and
/// "accurate", so the rate words are spelled out.)
const REFUSAL_WORDS: [&str; 14] = ["limit", "quota", "credit", "429", "rate limit", "rate_limit", "rate-limit", "ratelimit", "overloaded", "401", "403", "login", "log in", "not logged in"];
/// A scribe call that failed (not refused) is tried on the cloud once more after this long, before
/// the local model takes it.
const SCRIBE_RETRY: Duration = Duration::from_secs(2);
/// How often a local run of a background task looks whether a seat has begun to speak.
const POLITE_POLL: Duration = Duration::from_millis(25);
/// The words every message of a paused cloud begins with ([`paused_in`]).
pub const PAUSED_MARK: &str = "雲端現在不能用";

/// Whether the text of an error is a refusal that comes again at once if asked again ([`REFUSAL_WORDS`]).
pub fn is_refusal(message: &str) -> bool {
    let low = message.to_lowercase();
    REFUSAL_WORDS.iter().any(|w| low.contains(w))
}

/// What a message of a paused cloud says: the provider's own words and the minutes until the next try.
#[derive(Debug, Clone, PartialEq)]
pub struct Paused {
    pub reason: String,
    pub minutes: u64,
}

/// The typed error of a call that was not made because the cloud is paused (the error type of the
/// app has no variant for it: it is an `Unavailable` with this shape, read back by [`paused_in`]).
pub fn paused_message(reason: &str, wait: Duration) -> String {
    let minutes = wait.as_secs().div_ceil(60).max(1);
    format!("{PAUSED_MARK}（{}）。約 {minutes} 分鐘後會再試。", reason.trim())
}

/// `Some` when `message` is [`paused_message`]'s.
pub fn paused_in(message: &str) -> Option<Paused> {
    let rest = message.trim().strip_prefix(PAUSED_MARK)?.strip_prefix('（')?;
    let (reason, tail) = rest.rsplit_once("）。約 ")?;
    let minutes = tail.chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()?;
    Some(Paused { reason: reason.to_string(), minutes })
}

/// [`paused_in`] of an error.
pub fn paused_of(e: &Error) -> Option<Paused> {
    paused_in(&e.to_string())
}

/// The tasks whose engine is the cloud by default: a refusal of the cloud pauses them all.
fn cloud_task(task: &str) -> bool {
    !matches!(task, task::HAND | task::SPEAK)
}

/// One request: what the model is told once, what it is asked, and (for JSON) the shape wanted.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub system: String,
    pub user: String,
    pub schema: Option<Value>,
    pub temperature: f32,
    /// The cloud model of the role that asks (its seat's choice); `None` = the task's own.
    pub cloud: Option<Cloud>,
    /// Pictures for the model to look at (PNG, JPEG, WebP or GIF; anything else is not sent:
    /// [`Ask::picture`] says so).
    pub pictures: Vec<Picture>,
}

impl Ask {
    pub fn new(system: impl Into<String>, user: impl Into<String>) -> Ask {
        Ask { system: system.into(), user: user.into(), schema: None, temperature: 0.2, cloud: None, pictures: Vec::new() }
    }
    /// A seat's request: `system`, then the scene and the ask as the one user message, so that
    /// the request of one turn is the beginning of the next ([`lc_core::prompt`]).
    pub fn of(c: &lc_core::prompt::Context) -> Ask {
        Ask::new(c.system.clone(), c.user()).temperature(0.5)
    }
    pub fn json(mut self, schema: Value) -> Ask {
        self.schema = Some(schema);
        self
    }
    pub fn temperature(mut self, t: f32) -> Ask {
        self.temperature = t;
        self
    }
    /// Asked with this role's cloud model and effort (tried first; the task's own order after it).
    pub fn cloud(mut self, c: &Cloud) -> Ask {
        self.cloud = Some(c.clone());
        self
    }
    /// Whether the seat's model is another service than Claude, and that service is on this machine.
    async fn outside(&self) -> bool {
        match self.cloud.as_ref().filter(|c| c.not_claude()) {
            Some(c) => lore_llm::shared::outside_ready(&c.model_ref()).await == Some(true),
            None => false,
        }
    }
    /// A picture a model can look at. `false` (and nothing added) for a kind no engine takes,
    /// such as a PDF: the caller says so in its warnings.
    pub fn picture(&mut self, p: &Picture) -> bool {
        let ok = matches!(p.mime.as_str(), "image/png" | "image/jpeg" | "image/webp" | "image/gif");
        if ok {
            self.pictures.push(p.clone());
        }
        ok
    }
    fn request(&self) -> LlmRequest {
        let mut req = LlmRequest::prompt(self.system.clone(), self.user.clone()).temperature(self.temperature);
        if let Some(s) = &self.schema {
            req = req.json(s.clone());
        }
        if let Some(c) = &self.cloud {
            req = req.effort(c.effort.clone());
        }
        for p in &self.pictures {
            req = req.image(lore_llm::Image::from_bytes(p.mime.clone(), &p.bytes));
        }
        req
    }
    /// How the router is asked: a seat's Antigravity, Codex or own-key model never silently becomes
    /// Claude (`only`); a Claude model is preferred. A seat still on the default of a service this
    /// machine does not have (`outside` = false) takes the task's own order: the meeting runs on
    /// whatever engine is set up.
    fn route(&self, outside: bool) -> RouteOptions {
        match &self.cloud {
            Some(c) if c.valid() && c.not_claude() && !outside => RouteOptions::default(),
            Some(c) if c.valid() && c.not_claude() => RouteOptions::only(c.model_ref()),
            Some(c) if c.valid() => RouteOptions::prefer(c.model_ref()),
            _ => RouteOptions::default(),
        }
    }
}

enum Backend {
    /// Real engines (keychain, `claude` CLI, shared local model).
    Real(Box<Real>),
    /// One canned provider per task id; any other task cannot run (tests).
    Scripted(BTreeMap<String, Arc<dyn LlmProvider>>),
}

struct Real {
    catalog: Catalog,
    keys: SharedKeys,
    cli: Cli,
    cc: Arc<Cache>,
    local_rt: Option<Arc<SharedRuntime>>,
    home: Option<lore_home::Home>,
    base_url: String,
}

pub struct Models {
    tasks: TaskTable,
    backend: Backend,
    /// With a scripted backend: every request sent, `(task, ask)`, in order.
    sent: Mutex<Vec<(String, Ask)>>,
    /// The author's choice in the shared profile (`chinese = "taiwan"`): every answer is
    /// rewritten in Traditional characters and Taiwan's words. Scripted models always are.
    taiwan: bool,
    /// `LORECOUNCIL_TRACE=<dir>` (or [`Models::traced`]): every call is written there, one JSON file
    /// each ([`write_trace`]). Off by default.
    trace: Option<std::path::PathBuf>,
    /// The cloud, left alone for a while after it refused ([`Models::open_pause`]).
    pause: Mutex<PauseState>,
    pause_base: Duration,
    pause_cap: Duration,
    /// Seats speaking or being asked for their hand, counted by the conductor: a local run of a
    /// background task (the scribe on the local model) waits for zero and stands aside when it rises.
    foreground: Arc<AtomicUsize>,
    scribe_retry: Duration,
    /// Scripted: the local model of a task, for when the cloud is paused or has failed.
    local: BTreeMap<String, Arc<dyn LlmProvider>>,
}

#[derive(Default)]
struct PauseState {
    until: Option<Instant>,
    /// Refusals in a row without a call that worked: the pause doubles with each.
    streak: u32,
    reason: String,
}

/// A call that failed: the text of the error, and the message of the paused cloud when the cloud
/// refused it (that is what the caller gets, not the provider's own words).
struct Failed {
    text: String,
    refused: Option<String>,
}

/// Which engine answered, as far as it is known (for the trace).
#[derive(Debug, Clone, Default)]
struct Used {
    model: String,
    local: Option<bool>,
    effort: Option<String>,
}

/// The tasks of this app and lore-cards' card task (the search person drafts cards with it) over
/// lore-llm's shared ones, then the author's file.
fn task_table(user_file: Option<&Path>) -> std::result::Result<TaskTable, String> {
    let base = TaskTable::bundled().merge(TaskTable::parse(crate::TASKS)?).merge(lore_cards::search::task_table());
    TaskTable::load(base, user_file.filter(|p| p.is_file()))
}

/// A factory the router can own: the real one is rebuilt per call (keys and the shared model
/// choice are re-read each time).
struct Factory(StandardFactory);

#[async_trait]
impl ProviderFactory for Factory {
    async fn make(&self, model: &ModelRef, task: &lore_llm::TaskSpec) -> std::result::Result<Arc<dyn LlmProvider>, String> {
        self.0.make(model, task).await
    }
    async fn check(&self, model: &ModelRef, task: &lore_llm::TaskSpec) -> std::result::Result<(), String> {
        self.0.check(model, task).await
    }
}

impl Real {
    fn factory(&self) -> Factory {
        let mut f = StandardFactory::new(self.catalog.clone());
        f.prefer_subscription = true;
        f.selected_claude = Some(self.catalog.cloud.default.clone());
        f.api = self.keys.get(None, &Account::Single).map(|(k, _)| ApiAccess { base_url: self.base_url.clone(), api_key: k, fallbacks: true });
        f.subscription = Some(SubscriptionAccess { cli: self.cli.clone(), cache: self.cc.clone(), allow_web: true, temp_prefix: "lorecouncil-claude".into() });
        let e = self.home.as_ref().and_then(|h| h.engine()).unwrap_or_default();
        f.local = Some(LocalAccess {
            external: None,
            shared: self.local_rt.clone(),
            default_model: e.model,
            fallback_home: self.home.as_ref().and_then(|h| h.local_home()),
            vision_model: e.vision_model,
            // `Models::run` converts every answer, local or cloud, once and in whole clauses
            zh_tw: false,
            ..Default::default()
        });
        Factory(f)
    }
}

/// The words lore-llm shows for the shared local model when this app has to wait for it (another app
/// holds it, a model is being loaded or swapped): `LocalStatus::text`, e.g. 「切換模型中 · 49 秒」 or
/// 「等待 L-Shelf 用完模型」. `None` when the model is loaded and free (the call is only slow), when no shared
/// runtime was started in this process (tests, a cloud-only setup) or when the registry cannot be read.
/// `Models::run` cannot see this wait itself: it is inside the provider (`SharedRuntime::acquire`), so the
/// conductor asks here when a local call has produced nothing for a few seconds.
pub async fn local_wait_text() -> Option<String> {
    use lore_llm::shared_runtime::LocalStatus;
    let rt = SharedRuntime::current_process()?;
    let status = rt.snapshot().await.status;
    match status {
        LocalStatus::Loading { .. } | LocalStatus::Switching { .. } | LocalStatus::Waiting { .. } => Some(status.text(&Catalog::bundled())),
        LocalStatus::Off | LocalStatus::Loaded { .. } => None,
    }
}

/// What kind of call, and what came back.
enum Call<'a> {
    Text,
    Json,
    Web,
    Stream(OnPiece<'a>),
}

enum Out {
    Text(String),
    Json(Value),
    Web(Value, Vec<Source>),
}

/// Chinese in Traditional characters and Taiwan's words (`lore_llm::zhtw`: 不够 → 不夠,
/// 数据 → 資料, 網絡 → 網路, 信息 → 資訊); what is already Taiwan's writing, English, LaTeX and
/// numbers stay.
pub fn taiwan(text: &str) -> String {
    lore_llm::zhtw::to_taiwan(text)
}

/// Every string of a JSON answer through [`taiwan`]; the keys stay as they are.
fn taiwan_json(v: Value) -> Value {
    match v {
        Value::String(s) => Value::String(taiwan(&s)),
        Value::Array(a) => Value::Array(a.into_iter().map(taiwan_json).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, taiwan_json(v))).collect()),
        other => other,
    }
}

fn taiwan_out(out: Out) -> Out {
    match out {
        Out::Text(t) => Out::Text(taiwan(&t)),
        Out::Json(v) => Out::Json(taiwan_json(v)),
        Out::Web(v, sources) => Out::Web(taiwan_json(v), sources),
    }
}

async fn call_on(p: &dyn LlmProvider, req: &LlmRequest, call: &Call<'_>, began: &AtomicBool) -> std::result::Result<Out, LlmError> {
    match call {
        Call::Text => p.complete(req).await.map(|t| Out::Text(t.trim().to_string())),
        Call::Json => lore_llm::complete_json(p, req).await.map(Out::Json),
        Call::Web => lore_llm::complete_json_web(p, req).await.map(|(v, s)| Out::Web(v, s.into_iter().map(|x| Source { url: x.url, title: x.title }).collect())),
        Call::Stream(on) => {
            let each = |e: StreamEvent| {
                if let StreamEvent::Text { text } = e
                    && !text.is_empty()
                {
                    began.store(true, Ordering::Relaxed);
                    on(&text);
                }
            };
            p.stream(req, &each).await.map(|r| Out::Text(r.text.trim().to_string()))
        }
    }
}

static TRACE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// One call as the trace file holds it: `{task, engine, model, effort, system, user, answer, error,
/// seconds}`. `answer` is what the caller got (after the conversion to Taiwan's words), text or JSON.
/// A trace that cannot be written is dropped without a word: it never changes a call.
fn write_trace(dir: &Path, task: &str, ask: &Ask, used: &Used, done: &std::result::Result<Out, String>, seconds: f64) {
    let engine = match used.local {
        Some(true) => "local",
        Some(false) => "cloud",
        None => "unknown",
    };
    let (answer, error) = match done {
        Ok(Out::Text(t)) => (Value::String(t.clone()), Value::Null),
        Ok(Out::Json(v)) => (v.clone(), Value::Null),
        Ok(Out::Web(v, sources)) => (serde_json::json!({"answer": v, "sources": sources.iter().map(|s| serde_json::json!({"url": s.url, "title": s.title})).collect::<Vec<_>>()}), Value::Null),
        Err(e) => (Value::Null, Value::String(e.clone())),
    };
    let doc = serde_json::json!({
        "task": task, "engine": engine, "model": used.model, "effort": used.effort,
        "system": ask.system, "user": ask.user, "schema": ask.schema, "temperature": ask.temperature,
        "pictures": ask.pictures.len(), "answer": answer, "error": error, "seconds": (seconds * 100.0).round() / 100.0,
    });
    let n = TRACE_SEQ.fetch_add(1, Ordering::Relaxed);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let _ = std::fs::create_dir_all(dir);
    let name = format!("{at}-{n:04}-{}.json", task.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_"));
    if let Ok(text) = serde_json::to_string_pretty(&doc) {
        let _ = std::fs::write(dir.join(name), text);
    }
}

impl Models {
    fn build(tasks: TaskTable, backend: Backend, taiwan: bool, trace: Option<std::path::PathBuf>) -> Models {
        Models {
            tasks,
            backend,
            sent: Mutex::new(Vec::new()),
            taiwan,
            trace,
            pause: Mutex::new(PauseState::default()),
            pause_base: Duration::from_secs(CLOUD_PAUSE_SECONDS),
            pause_cap: Duration::from_secs(CLOUD_PAUSE_CAP_SECONDS),
            foreground: Arc::new(AtomicUsize::new(0)),
            scribe_retry: SCRIBE_RETRY,
            local: BTreeMap::new(),
        }
    }

    /// The count of seats that speak or are asked for a hand, which the conductor keeps.
    pub fn foreground(&self) -> Arc<AtomicUsize> {
        self.foreground.clone()
    }

    /// Tests: the pause and the wait before the scribe's second try are this long.
    pub fn with_waits(mut self, pause: Duration, cap: Duration, scribe_retry: Duration) -> Models {
        self.pause_base = pause;
        self.pause_cap = cap;
        self.scribe_retry = scribe_retry;
        self
    }

    /// Scripted: `provider` is the local model of `task` (what a paused or failing cloud falls back to).
    pub fn with_local(mut self, task: &str, provider: Arc<dyn LlmProvider>) -> Models {
        self.local.insert(task.to_string(), provider);
        self
    }

    /// How long the cloud is paused still, and why.
    pub fn paused(&self) -> Option<(Duration, String)> {
        let st = self.pause.lock().unwrap_or_else(|e| e.into_inner());
        let left = st.until?.checked_duration_since(Instant::now())?;
        Some((left, st.reason.clone()))
    }

    /// The cloud refused a call: it is left alone for [`CLOUD_PAUSE_SECONDS`] (doubled for each
    /// refusal right after a pause, at most [`CLOUD_PAUSE_CAP_SECONDS`]). Returns the message of the
    /// call that was refused.
    fn open_pause(&self, reason: &str) -> String {
        let mut st = self.pause.lock().unwrap_or_else(|e| e.into_inner());
        let wait = self.pause_base.saturating_mul(1u32 << st.streak.min(10)).min(self.pause_cap);
        st.streak += 1;
        st.until = Some(Instant::now() + wait);
        st.reason = reason.to_string();
        paused_message(reason, wait)
    }

    /// A cloud call worked: no pause, and the next refusal starts at the shortest one again.
    fn cloud_worked(&self) {
        let mut st = self.pause.lock().unwrap_or_else(|e| e.into_inner());
        st.until = None;
        st.streak = 0;
    }

    /// `Some(message)` while the cloud is paused.
    fn pause_message(&self) -> Option<String> {
        let (left, reason) = self.paused()?;
        Some(paused_message(&reason, left))
    }

    /// A call of the local model for a background task: it starts when no seat is speaking, and when a
    /// seat begins to speak meanwhile the call is dropped (the model is free for the seat) and made
    /// again once the seat is done. Anything else is called at once.
    async fn call_politely(&self, task_id: &str, p: &dyn LlmProvider, req: &LlmRequest, call: &Call<'_>, began: &AtomicBool) -> std::result::Result<Out, LlmError> {
        if !cloud_task(task_id) {
            return call_on(p, req, call, began).await;
        }
        loop {
            while self.foreground.load(Ordering::SeqCst) > 0 {
                tokio::time::sleep(POLITE_POLL).await;
            }
            let aside = async {
                while self.foreground.load(Ordering::SeqCst) == 0 {
                    tokio::time::sleep(POLITE_POLL).await;
                }
            };
            tokio::select! {
                done = call_on(p, req, call, began) => return done,
                _ = aside => {}
            }
        }
    }

    /// Task table = lore-llm's bundled tasks + `tasks.toml` + `private/LoreCouncil/tasks.toml`.
    pub fn new(home: Option<lore_home::Home>, data: &Path) -> Models {
        let tasks = task_table(Some(&data.join("tasks.toml"))).unwrap_or_else(|e| {
            eprintln!("lc-server: tasks.toml: {e} (using the built-in tasks)");
            task_table(None).expect("built-in tasks")
        });
        let catalog = Catalog::for_local_home(home.as_ref().and_then(|h| h.local_home()).as_deref());
        let taiwan = lore_llm::zhtw::from_home(home.as_ref());
        if !taiwan {
            eprintln!("lc-server: 模型的回答不會轉成繁體與台灣用詞（private/shared/profile.toml 沒有 chinese = \"taiwan\"，或找不到 LoreForge 資料夾）");
        }
        let real = Real {
            keys: SharedKeys::for_app(SERVICE, None),
            cli: Cli::default(),
            cc: Arc::new(Cache::default()),
            local_rt: SharedRuntime::process(APP),
            base_url: std::env::var("LORECOUNCIL_CLAUDE_BASE_URL").unwrap_or_else(|_| lore_llm::claude_api::DEFAULT_BASE_URL.into()),
            catalog,
            home,
        };
        let trace = std::env::var_os("LORECOUNCIL_TRACE").map(std::path::PathBuf::from).filter(|p| !p.as_os_str().is_empty());
        Models::build(tasks, Backend::Real(Box::new(real)), taiwan, trace)
    }

    /// Every call from now on is written into `dir` ([`Models::run`]); what `LORECOUNCIL_TRACE`
    /// does for the real models.
    pub fn traced(mut self, dir: impl Into<std::path::PathBuf>) -> Models {
        self.trace = Some(dir.into());
        self
    }

    /// One [`lore_llm::MockProvider`] per task id with its queued replies (the last repeats
    /// forever); every other task cannot run. `scripted(&[])` is a machine without models.
    pub fn scripted(script: &[(&str, &[&str])]) -> Models {
        Models::with_providers(
            script
                .iter()
                .map(|(t, replies)| {
                    let p: Arc<dyn LlmProvider> = Arc::new(lore_llm::MockProvider::new(replies.iter().map(|r| r.to_string()).collect()).named(format!("mock-{t}")));
                    (*t, p)
                })
                .collect(),
        )
    }

    /// [`Models::scripted`] with the providers given (a `MockProvider::with_sources` for a web
    /// search, a provider that fails or waits).
    pub fn with_providers(providers: Vec<(&str, Arc<dyn LlmProvider>)>) -> Models {
        let map = providers.into_iter().map(|(t, p)| (t.to_string(), p)).collect();
        // scripted models do not wait two seconds before the scribe's second try (tests ask for it with `with_waits`)
        let mut models = Models::build(task_table(None).expect("built-in tasks"), Backend::Scripted(map), true, None);
        models.scribe_retry = Duration::ZERO;
        models
    }

    /// With a scripted backend: every request sent so far, `(task, ask)`, in order.
    pub fn sent(&self) -> Vec<(String, Ask)> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// At quit: this app's hold on the shared local model goes.
    pub fn quit() {
        SharedRuntime::shutdown_process();
    }

    /// One call of a model. Whatever comes back, from a local model or a cloud one, as text, as
    /// JSON or piece by piece, goes through [`taiwan`] before anything else sees it: Traditional
    /// characters and Taiwan's words, always (the author: 「輸出要絕對做簡體轉繁體，還有慣用字詞對照轉換」).
    /// It is his own habit, so it is on where his shared profile says so, with his own words
    /// (`private/shared/zhtw-words.txt`); the conversion runs on this machine.
    async fn run(&self, task_id: &str, ask: &Ask, call: Call<'_>) -> std::result::Result<Out, String> {
        let began = std::time::Instant::now();
        let used = Mutex::new(Used::default());
        let done = self.run_converted(task_id, ask, call, &used).await;
        if let Some(dir) = &self.trace {
            let used = used.lock().unwrap_or_else(|e| e.into_inner()).clone();
            write_trace(dir, task_id, ask, &used, &done, began.elapsed().as_secs_f64());
        }
        done
    }

    async fn run_converted(&self, task_id: &str, ask: &Ask, call: Call<'_>, used: &Mutex<Used>) -> std::result::Result<Out, String> {
        if !self.taiwan {
            return self.run_raw(task_id, ask, call, used).await;
        }
        let Call::Stream(on) = call else {
            return self.run_raw(task_id, ask, call, used).await.map(taiwan_out);
        };
        let clauses = Mutex::new(lore_llm::zhtw::Clauses::default());
        let relay = |piece: &str| {
            let out = clauses.lock().unwrap_or_else(|e| e.into_inner()).push(piece);
            if !out.is_empty() {
                on(&out);
            }
        };
        let done = self.run_raw(task_id, ask, Call::Stream(&relay), used).await;
        // what was held back is said too, also when the call broke off midway
        let (rest, all) = clauses.lock().unwrap_or_else(|e| e.into_inner()).finish();
        if !rest.is_empty() {
            on(&rest);
        }
        done.map(|out| if all.trim().is_empty() { taiwan_out(out) } else { Out::Text(all.trim().to_string()) })
    }

    /// The first engine of a call. A cloud call the cloud refused opens the pause; a scribe call
    /// that failed in another way is made once more after [`SCRIBE_RETRY`] (the network may have
    /// blinked); a local call of a background task stands aside for a speaking seat.
    async fn try_engine(&self, task_id: &str, p: &dyn LlmProvider, req: &LlmRequest, cloud: bool, call: &Call<'_>, began: &AtomicBool) -> std::result::Result<Out, Failed> {
        let first = if cloud { call_on(p, req, call, began).await } else { self.call_politely(task_id, p, req, call, began).await };
        let err = match first {
            Ok(out) => {
                if cloud {
                    self.cloud_worked();
                }
                return Ok(out);
            }
            Err(e) => e,
        };
        let text = err.to_string();
        if cloud && is_refusal(&text) {
            return Err(Failed { refused: Some(self.open_pause(&text)), text });
        }
        if cloud && task_id == task::SCRIBE && !began.load(Ordering::Relaxed) {
            tokio::time::sleep(self.scribe_retry).await;
            return match call_on(p, req, call, began).await {
                Ok(out) => {
                    self.cloud_worked();
                    Ok(out)
                }
                Err(e) => {
                    let text = e.to_string();
                    Err(Failed { refused: is_refusal(&text).then(|| self.open_pause(&text)), text })
                }
            };
        }
        Err(Failed { text, refused: None })
    }

    async fn run_raw(&self, task_id: &str, ask: &Ask, call: Call<'_>, used: &Mutex<Used>) -> std::result::Result<Out, String> {
        let req = ask.request();
        let began = AtomicBool::new(false);
        let set_used = |u: Used| *used.lock().unwrap_or_else(|e| e.into_inner()) = u;
        match &self.backend {
            Backend::Scripted(map) => {
                self.sent.lock().unwrap_or_else(|e| e.into_inner()).push((task_id.to_string(), ask.clone()));
                let local = self.local.get(task_id);
                let effort = ask.cloud.as_ref().map(|c| c.effort.clone());
                // the cloud is paused: no call is made; a task with a local model runs there
                if cloud_task(task_id)
                    && let Some(msg) = self.pause_message()
                {
                    let Some(l) = local else { return Err(msg) };
                    set_used(Used { model: l.id(), local: Some(true), effort });
                    return self.call_politely(task_id, &**l, &req, &call, &began).await.map_err(|e| e.to_string());
                }
                let p = map.get(task_id).ok_or_else(|| format!("沒有可用的模型（{task_id}）"))?;
                set_used(Used { model: p.id(), local: None, effort: effort.clone() });
                let failed = match self.try_engine(task_id, &**p, &req, cloud_task(task_id), &call, &began).await {
                    Ok(out) => return Ok(out),
                    Err(f) => f,
                };
                let Some(l) = local.filter(|_| !began.load(Ordering::Relaxed)) else { return Err(failed.refused.unwrap_or(failed.text)) };
                set_used(Used { model: l.id(), local: Some(true), effort });
                match self.call_politely(task_id, &**l, &req, &call, &began).await {
                    Ok(out) => Ok(out),
                    Err(e) => Err(failed.refused.unwrap_or_else(|| format!("{}；改用 {} 也失敗：{e}", failed.text, l.id()))),
                }
            }
            Backend::Real(real) => {
                let router = Router::new(self.tasks.clone(), real.factory());
                let outside = ask.outside().await;
                let opts = ask.route(outside);
                // the cloud (Claude) is paused: still allow seats explicitly switched to another service
                if cloud_task(task_id)
                    && !outside
                    && let Some(msg) = self.pause_message()
                {
                    return match router.provider_for_with(task_id, &RouteOptions::prefer("local:current")).await {
                        Ok(r) if !r.model.needs_network() => {
                            set_used(Used { model: r.provider.id(), local: Some(true), effort: r.effort.clone() });
                            self.call_politely(task_id, &*r.provider, &r.apply(req), &call, &began).await.map_err(|e| e.to_string())
                        }
                        _ => Err(msg),
                    };
                }
                let route = router.provider_for_with(task_id, &opts).await.map_err(|e| e.payload(false)["error"].as_str().unwrap_or("模型不能用").to_string())?;
                let cloud = route.model.needs_network();
                set_used(Used { model: route.provider.id(), local: Some(!cloud), effort: ask.cloud.as_ref().map(|c| c.effort.clone()).or_else(|| route.effort.clone()) });
                let failed = match self.try_engine(task_id, &*route.provider, &route.apply(req.clone()), cloud && cloud_task(task_id), &call, &began).await {
                    Ok(out) => return Ok(out),
                    Err(f) => f,
                };
                let fail = |f: Failed| f.refused.unwrap_or(f.text);
                // the call itself failed: the other kind of engine, once; never after a speech
                // has begun to reach the page (it would be said twice)
                let one_kind = router.plan(task_id, &opts).is_none_or(|p| p.only.is_some());
                if one_kind || began.load(Ordering::Relaxed) {
                    return Err(fail(failed));
                }
                let other = if cloud { "local:current" } else { "claude:selected" };
                let Ok(second) = router.provider_for_with(task_id, &RouteOptions::prefer(other)).await else {
                    return Err(fail(failed));
                };
                if second.provider.id() == route.provider.id() {
                    return Err(fail(failed));
                }
                let local = !second.model.needs_network();
                set_used(Used { model: second.provider.id(), local: Some(local), effort: ask.cloud.as_ref().map(|c| c.effort.clone()).or_else(|| second.effort.clone()) });
                let second_req = second.apply(req);
                let done = if local { self.call_politely(task_id, &*second.provider, &second_req, &call, &began).await } else { call_on(&*second.provider, &second_req, &call, &began).await };
                match done {
                    Ok(out) => {
                        if !local {
                            self.cloud_worked();
                        }
                        Ok(out)
                    }
                    Err(e) => {
                        if !local && is_refusal(&e.to_string()) {
                            return Err(self.open_pause(&e.to_string()));
                        }
                        Err(failed.refused.unwrap_or_else(|| format!("{}；改用 {} 也失敗：{e}", failed.text, second.provider.id())))
                    }
                }
            }
        }
    }

    /// Has the local model that answers `task` read `ask` and say nothing (one token): what it
    /// read stays with it, so the next request that begins the same way reads only its end.
    /// `Ok(false)` = nothing was read, because a cloud model answers this task now (it keeps
    /// nothing between calls: reading ahead there would only cost). Never tries another engine.
    /// Scripted models take no answer for it; it is listed in [`Models::sent`] as `<task>:read`.
    pub async fn read(&self, task_id: &str, ask: &Ask) -> Result<bool> {
        match &self.backend {
            Backend::Scripted(_) => {
                self.sent.lock().unwrap_or_else(|e| e.into_inner()).push((format!("{task_id}:read"), ask.clone()));
                Ok(true)
            }
            Backend::Real(real) => {
                let router = Router::new(self.tasks.clone(), real.factory());
                let route = router.provider_for_with(task_id, &ask.route(ask.outside().await)).await.map_err(|e| Error::Unavailable(e.payload(false)["error"].as_str().unwrap_or("模型不能用").to_string()))?;
                if route.model.needs_network() {
                    return Ok(false);
                }
                let req = route.apply(ask.request()).max_tokens(1);
                route.provider.complete(&req).await.map_err(|e| Error::Unavailable(e.to_string()))?;
                Ok(true)
            }
        }
    }

    /// The answer as text.
    pub async fn text(&self, task: &str, ask: &Ask) -> Result<String> {
        match self.run(task, ask, Call::Text).await.map_err(Error::Unavailable)? {
            Out::Text(t) => Ok(t),
            _ => Err(Error::Unavailable("模型的回答不是文字".into())),
        }
    }

    /// The answer as JSON of `ask.schema` (asked again once when it does not fit).
    pub async fn json(&self, task: &str, ask: &Ask) -> Result<Value> {
        match self.run(task, ask, Call::Json).await.map_err(Error::Unavailable)? {
            Out::Json(v) => Ok(v),
            _ => Err(Error::Unavailable("模型的回答不是 JSON".into())),
        }
    }

    /// A web search: JSON of `ask.schema` and the pages read. The caller refuses an answer with
    /// no page.
    pub async fn web_json(&self, task: &str, ask: &Ask) -> Result<(Value, Vec<Source>)> {
        match self.run(task, ask, Call::Web).await.map_err(Error::Unavailable)? {
            Out::Web(v, s) => Ok((v, s)),
            _ => Err(Error::Unavailable("模型的回答不是 JSON".into())),
        }
    }

    /// The answer piece by piece (`on`), and whole at the end. An engine that cannot stream
    /// hands it over in one piece.
    pub async fn stream(&self, task: &str, ask: &Ask, on: OnPiece<'_>) -> Result<String> {
        match self.run(task, ask, Call::Stream(on)).await.map_err(Error::Unavailable)? {
            Out::Text(t) => Ok(t),
            _ => Err(Error::Unavailable("模型的回答不是文字".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_a_seat_holds_fits_the_request_its_model_is_given() {
        let t = task_table(None).unwrap();
        for id in [task::HAND, task::SPEAK] {
            let spec = &t.task[id];
            let context = spec.needs.context.unwrap_or(0) as usize;
            let answer = spec.max_tokens.unwrap_or(0) as usize;
            // the estimate assumes four characters a token; English and LaTeX can take a quarter more
            assert!(lc_core::SEAT_ROOM * 5 / 4 + answer + 500 <= context, "{id}: a seat of {} does not fit a request of {context}", lc_core::SEAT_ROOM);
        }
        assert!(lc_core::SEAT_ROOM <= lc_core::SEAT_TOKENS);
        // what a seat reads is far below what one request can hold: there is room to spare when
        // the estimate runs low
        assert!(lc_core::SCENE_TOKENS * 2 <= lc_core::SEAT_ROOM);
    }

    #[test]
    fn a_role_s_own_cloud_model_and_effort_go_into_its_request() {
        let cloud = lc_core::Cloud { model: "opus".into(), effort: "medium".into() };
        let ask = Ask::new("s", "u").cloud(&cloud);
        assert_eq!(ask.request().effort.as_deref(), Some("medium"));
        assert_eq!(ask.route(false).override_ref.as_deref(), Some("claude:opus"));
        assert!(!ask.route(false).strict, "the task's own models are still tried after it");
        // no choice: the task decides; a name that is no model name is not sent on
        assert_eq!((Ask::new("s", "u").request().effort, Ask::new("s", "u").route(false).override_ref), (None, None));
        let odd = lc_core::Cloud { model: "son net:x".into(), effort: "high".into() };
        assert_eq!(Ask::new("s", "u").cloud(&odd).route(false).override_ref, None);
        // a seat on another service: that service only; without it on this machine, the task's own order
        for model in ["agy:gemini-4-hydrogen-medium", "codex:m-1", "key:vendor/m-1:free"] {
            let ask = Ask::new("s", "u").cloud(&lc_core::Cloud { model: model.into(), effort: "medium".into() });
            assert_eq!((ask.route(true).override_ref.as_deref(), ask.route(true).strict), (Some(model), true));
            assert_eq!(ask.route(false).override_ref, None, "{model}");
        }
        // the default is the author's: AGY Gemini 4 Hydrogen (Medium), medium effort
        let d = lc_core::Cloud::default();
        assert_eq!((d.model_ref().as_str(), d.effort.as_str(), d.valid()), ("agy:gemini-4-hydrogen-medium", "medium", true));
        // a picture a model can look at is sent; a PDF is not, and the caller is told
        let mut ask = Ask::new("s", "u");
        assert!(ask.picture(&lc_core::Picture { mime: "image/png".into(), bytes: vec![1, 2, 3] }));
        assert!(!ask.picture(&lc_core::Picture { mime: "application/pdf".into(), bytes: vec![1] }));
        assert_eq!(ask.pictures.len(), 1);
        assert!(ask.request().has_images());
    }

    #[test]
    fn the_task_table_has_every_task_of_this_app() {
        let t = task_table(None).unwrap();
        for id in task::ALL {
            let spec = t.task.get(id).unwrap_or_else(|| panic!("missing task {id}"));
            assert!(!spec.default.is_empty() && spec.label.is_some() && spec.purpose.is_some(), "{id}");
        }
        assert!(t.task[task::SEARCH].needs.web && t.task[task::SEARCH].offline == Some(false));
        assert!(t.task[task::SPEAK].default.starts_with("local:") && t.task[task::GHOST].default == "tier:balanced");
        // the author's file adds to the table; a broken one is an error, not a panic
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("tasks.toml");
        std::fs::write(&f, "[task.lc-extra]\nlabel = \"x\"\ndefault = \"claude:selected\"\n").unwrap();
        assert!(task_table(Some(&f)).unwrap().task.contains_key("lc-extra"));
        std::fs::write(&f, "[task.lc-extra\n").unwrap();
        assert!(task_table(Some(&f)).is_err());
    }

    /// The author: 「輸出要絕對做簡體轉繁體，還有慣用字詞對照轉換」. Every way an answer comes back.
    #[tokio::test]
    async fn every_answer_comes_back_in_traditional_characters_and_taiwan_s_words() {
        let simplified = "我们用开源软件处理视频信息，代码放在服务器上。这个数据不够。";
        let want = "我們用開源軟體處理影片資訊，程式碼放在伺服器上。這個資料不夠。";
        // traditional characters with the mainland's words are changed too; English, LaTeX and numbers are not
        let mixed = "生成對抗網絡降低對標註數據的依賴，見 Fig. 2 與 $\\alpha=0.1$ \\cite{he2016}，canopy cover 每增加 10\\% 降 0.4 °C。";
        let mixed_want = "生成對抗網路降低對標註資料的依賴，見 Fig. 2 與 $\\alpha=0.1$ \\cite{he2016}，canopy cover 每增加 10\\% 降 0.4 °C。";
        let json_reply = format!(r#"{{"brief":"{simplified}","queries":["{simplified}","canopy cover"],"数据":{{"note":"信息"}},"n":3}}"#);
        let web: Arc<dyn LlmProvider> = Arc::new(lore_llm::MockProvider::new(vec![format!(r#"{{"answer":"{simplified}"}}"#)]).with_sources(&["https://example.org/a"]));
        let any = json!({"type": "object"});
        let m = Models::with_providers(vec![
            (task::HAND, Arc::new(lore_llm::MockProvider::new(vec![simplified.into(), mixed.into()])) as Arc<dyn LlmProvider>),
            (task::SPEAK, Arc::new(lore_llm::MockProvider::new(vec![simplified.into()]))),
            (task::GHOST, Arc::new(lore_llm::MockProvider::new(vec![json_reply]))),
            (task::SEARCH, web),
        ]);
        // text
        assert_eq!(m.text(task::HAND, &Ask::new("s", "u")).await.unwrap(), want);
        assert_eq!(m.text(task::HAND, &Ask::new("s", "u")).await.unwrap(), mixed_want);
        // piece by piece: what was shown and what is returned are the same converted text
        let shown = Mutex::new(String::new());
        let whole = m.stream(task::SPEAK, &Ask::new("s", "u"), &|p| shown.lock().unwrap().push_str(p)).await.unwrap();
        assert_eq!((whole.as_str(), shown.lock().unwrap().as_str()), (want, want));
        // JSON: every string, at any depth; the keys and the numbers stay
        let v = m.json(task::GHOST, &Ask::new("s", "u").json(any.clone())).await.unwrap();
        assert_eq!(v, json!({"brief": want, "queries": [want, "canopy cover"], "数据": {"note": "資訊"}, "n": 3}));
        // a web search
        let (v, sources) = m.web_json(task::SEARCH, &Ask::new("s", "u").json(any)).await.unwrap();
        assert_eq!((v["answer"].as_str(), sources.len()), (Some(want), 1));
    }

    /// A word may come in two pieces: it is converted as the whole word, never character by character.
    #[test]
    fn a_speech_is_converted_clause_by_clause_however_it_is_cut() {
        let text = "这个数据的网络很好，我们用软件处理视频。Then canopy cover 的信息";
        let want = "這個資料的網路很好，我們用軟體處理影片。Then canopy cover 的資訊";
        let chars: Vec<char> = text.chars().collect();
        for size in [1, 2, 3, 5, 100] {
            let mut c = lore_llm::zhtw::Clauses::default();
            let mut shown = String::new();
            let mut steps = Vec::new();
            for piece in chars.chunks(size) {
                let out = c.push(&piece.iter().collect::<String>());
                steps.push(out.clone());
                shown.push_str(&out);
            }
            let (rest, all) = c.finish();
            shown.push_str(&rest);
            assert_eq!((shown.as_str(), all.as_str()), (want, want), "pieces of {size}");
            if size == 1 {
                // nothing of 「这个数据的网络很好，」 is shown before its comma came
                assert!(steps[..9].iter().all(String::is_empty), "{steps:?}");
                assert_eq!(steps[9], "這個資料的網路很好，");
                assert_eq!(rest, "的資訊", "the end of the speech is said too");
            }
        }
        // a clause with no mark at all is not held for ever
        let mut c = lore_llm::zhtw::Clauses::default();
        let long = "数".repeat(60);
        let out: String = long.chars().map(|ch| c.push(&ch.to_string())).collect();
        assert!(out.chars().count() >= 49, "{}", out.chars().count());
    }

    #[tokio::test]
    async fn scripted_models_answer_per_task_and_keep_what_was_sent() {
        let web: Arc<dyn LlmProvider> = Arc::new(lore_llm::MockProvider::new(vec![r#"{"answer":"查到了"}"#.into()]).with_sources(&["https://example.org/a"]));
        let m = Models::with_providers(vec![(task::SEARCH, web)]);
        let schema = json!({"type": "object", "properties": {"answer": {"type": "string"}}, "required": ["answer"]});
        let (v, sources) = m.web_json(task::SEARCH, &Ask::new("s", "u").json(schema.clone())).await.unwrap();
        assert_eq!((v["answer"].as_str(), sources.len()), (Some("查到了"), 1));

        let m = Models::scripted(&[(task::SPEAK, &["第一句。第二句。第三句。"][..]), (task::GHOST, &[r#"{"answer":"好"}"#][..])]);
        let pieces = Mutex::new(String::new());
        let whole = m.stream(task::SPEAK, &Ask::new("你是專家", "請發言"), &|p| pieces.lock().unwrap().push_str(p)).await.unwrap();
        assert_eq!(whole, "第一句。第二句。第三句。");
        assert_eq!(*pieces.lock().unwrap(), whole);
        assert_eq!(m.json(task::GHOST, &Ask::new("s", "u").json(schema)).await.unwrap()["answer"], "好");
        assert!(m.text(task::HAND, &Ask::new("s", "u")).await.is_err(), "a task without a script cannot run");
        let sent = m.sent();
        assert_eq!(sent.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), [task::SPEAK, task::GHOST, task::HAND]);
        assert_eq!(sent[0].1.user, "請發言");
    }

    #[tokio::test]
    async fn a_trace_is_written_only_when_asked_for() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("trace");
        let script: &[(&str, &[&str])] = &[(task::SPEAK, &["这个数据不够。"][..]), (task::GHOST, &[r#"{"brief":"信息"}"#][..])];
        // nothing asked for: nothing written, not even the folder
        let quiet = Models::scripted(script);
        quiet.text(task::SPEAK, &Ask::new("s", "u")).await.unwrap();
        assert!(!dir.exists());
        // asked for: one file per call, text and JSON, the failure too; the answer is the converted one
        let m = Models::scripted(script).traced(&dir);
        m.text(task::SPEAK, &Ask::new("系統", "使用者")).await.unwrap();
        m.json(task::GHOST, &Ask::new("s", "u").json(json!({"type": "object"})).cloud(&lc_core::Cloud { model: "opus".into(), effort: "medium".into() })).await.unwrap();
        assert!(m.text(task::HAND, &Ask::new("s", "u")).await.is_err());
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        assert_eq!(files.len(), 3, "{files:?}");
        let read = |i: usize| -> Value { serde_json::from_str(&std::fs::read_to_string(&files[i]).unwrap()).unwrap() };
        let first = read(0);
        assert_eq!((first["task"].as_str(), first["system"].as_str(), first["user"].as_str(), first["answer"].as_str()), (Some("lc-speak"), Some("系統"), Some("使用者"), Some("這個資料不夠。")));
        assert!(first["seconds"].is_number() && first["model"].as_str().is_some_and(|m| m.contains("lc-speak")) && first["error"].is_null());
        let second = read(1);
        assert_eq!((second["task"].as_str(), second["effort"].as_str(), second["answer"]["brief"].as_str()), (Some("lc-ghost"), Some("medium"), Some("資訊")));
        let failed = read(2);
        assert!(failed["answer"].is_null() && failed["error"].as_str().is_some_and(|e| e.contains("lc-hand")));
    }

    #[test]
    fn a_seat_request_is_the_scene_then_the_ask() {
        let m = lc_core::sample::meeting();
        let seat = m.seat("expert-1").unwrap();
        let scene = lc_core::prompt::Scene { recent: lc_core::sample::log(&m, 3), ..Default::default() };
        let c = lc_core::prompt::scene_context(seat, &m, &scene, lc_core::prompt::hand_ask());
        let a = Ask::of(&c);
        assert_eq!(a.system, c.system);
        assert!(a.user.starts_with(&c.stream) && a.user.ends_with(&c.ask) && a.schema.is_none());
    }

    // ── a refused cloud is left alone, a local run stands aside for a speech ──

    use async_trait::async_trait;
    use lore_llm::{Capabilities, LlmResponse};
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicUsize as Count;

    enum Reply {
        Text(&'static str),
        Refused,
        Network,
    }

    /// A provider that answers from a list (the last one repeats), counts what it was asked and what it finished.
    struct Probe {
        name: &'static str,
        script: Mutex<VecDeque<Reply>>,
        started: Count,
        finished: Count,
        delay: Duration,
    }

    impl Probe {
        fn new(name: &'static str, script: Vec<Reply>, delay: Duration) -> Arc<Probe> {
            Arc::new(Probe { name, script: Mutex::new(script.into()), started: Count::new(0), finished: Count::new(0), delay })
        }
        fn started(&self) -> usize {
            self.started.load(Ordering::SeqCst)
        }
        fn finished(&self) -> usize {
            self.finished.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl LlmProvider for Probe {
        fn id(&self) -> String {
            self.name.into()
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities { json: true, vision: false, web: false, streaming: false, context: 100_000, needs_network: false }
        }
        async fn send(&self, _req: &LlmRequest) -> std::result::Result<LlmResponse, LlmError> {
            self.started.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(self.delay).await;
            let next = {
                let mut q = self.script.lock().unwrap();
                if q.len() > 1 { q.pop_front() } else { q.front().map(|r| match r { Reply::Text(t) => Reply::Text(t), Reply::Refused => Reply::Refused, Reply::Network => Reply::Network }) }
            };
            self.finished.fetch_add(1, Ordering::SeqCst);
            match next {
                Some(Reply::Text(t)) => Ok(LlmResponse { text: t.into(), provider: self.id(), sources: vec![], usage: None }),
                Some(Reply::Refused) => Err(LlmError::Api("claude".into(), 429, "You've hit your monthly spend limit".into())),
                _ => Err(LlmError::Network(self.id(), "connection reset".into())),
            }
        }
    }

    fn ask() -> Ask {
        Ask::new("系統", "問題")
    }

    fn quick(cloud: Arc<Probe>, task_id: &str) -> Models {
        Models::with_providers(vec![(task_id, cloud as Arc<dyn LlmProvider>)]).with_waits(Duration::from_millis(80), Duration::from_millis(320), Duration::from_millis(5))
    }

    #[test]
    fn what_a_refusal_is() {
        for yes in ["You've hit your monthly spend limit", "HTTP 429 Too Many Requests", "rate limit reached", "Credit balance is too low", "quota exceeded", "API overloaded", "401 unauthorized", "403", "Not logged in · Please run /login"] {
            assert!(is_refusal(yes), "{yes}");
        }
        for no in ["無法連線到 claude：timed out", "connection reset by peer", "回覆無法解析", "we generate an accurate answer"] {
            assert!(!is_refusal(no), "{no}");
        }
        let msg = paused_message("You've hit your monthly spend limit", Duration::from_secs(120));
        assert_eq!(paused_in(&msg), Some(Paused { reason: "You've hit your monthly spend limit".into(), minutes: 2 }));
        assert_eq!(paused_in("無法連線"), None);
    }

    #[tokio::test]
    async fn a_refused_cloud_is_paused_and_said_once() {
        let cloud = Probe::new("cloud", vec![Reply::Refused], Duration::ZERO);
        let models = quick(cloud.clone(), task::GHOST);
        let first = models.text(task::GHOST, &ask()).await.unwrap_err().to_string();
        let p = paused_in(&first).expect("the refusal is the typed error");
        assert!(p.reason.contains("spend limit"));
        // every call after it returns at once, without a request
        for _ in 0..5 {
            let e = models.text(task::GHOST, &ask()).await.unwrap_err().to_string();
            assert_eq!(paused_in(&e).map(|p| p.reason), Some(p.reason.clone()));
        }
        assert_eq!(cloud.started(), 1, "one request in all");
        assert!(models.paused().is_some());
        // a task that runs on the local model is not touched
        let local = Probe::new("local", vec![Reply::Text("好。")], Duration::ZERO);
        let models = Models::with_providers(vec![(task::GHOST, Probe::new("cloud", vec![Reply::Refused], Duration::ZERO) as Arc<dyn LlmProvider>), (task::SPEAK, local.clone() as Arc<dyn LlmProvider>)]);
        models.text(task::GHOST, &ask()).await.unwrap_err();
        assert_eq!(models.text(task::SPEAK, &ask()).await.unwrap(), "好。");
    }

    #[tokio::test]
    async fn a_timeout_does_not_pause_the_cloud() {
        let cloud = Probe::new("cloud", vec![Reply::Network, Reply::Network, Reply::Text("好。")], Duration::ZERO);
        let models = quick(cloud.clone(), task::GHOST);
        for _ in 0..2 {
            let e = models.text(task::GHOST, &ask()).await.unwrap_err().to_string();
            assert!(paused_in(&e).is_none() && e.contains("connection reset"), "{e}");
            assert!(models.paused().is_none());
        }
        assert_eq!(models.text(task::GHOST, &ask()).await.unwrap(), "好。");
        assert_eq!(cloud.started(), 3, "every call was made");
    }

    #[tokio::test]
    async fn the_pause_ends_with_a_probe_and_says_so() {
        let cloud = Probe::new("cloud", vec![Reply::Refused, Reply::Refused, Reply::Text("好。")], Duration::ZERO);
        let models = quick(cloud.clone(), task::GHOST);
        models.text(task::GHOST, &ask()).await.unwrap_err();
        let (first_wait, _) = models.paused().unwrap();
        assert!(first_wait <= Duration::from_millis(80));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(models.paused().is_none(), "the pause is over: the next call is the probe");
        // the probe is refused again: the pause is twice as long
        let e = models.text(task::GHOST, &ask()).await.unwrap_err().to_string();
        assert!(paused_in(&e).is_some() && cloud.started() == 2);
        let (second_wait, _) = models.paused().unwrap();
        assert!(second_wait > Duration::from_millis(80) && second_wait <= Duration::from_millis(160), "{second_wait:?}");
        tokio::time::sleep(Duration::from_millis(180)).await;
        // the probe works: no pause, and the next refusal starts at the short one again
        assert_eq!(models.text(task::GHOST, &ask()).await.unwrap(), "好。");
        assert!(models.paused().is_none() && cloud.started() == 3);
    }

    #[tokio::test]
    async fn the_scribe_retries_the_cloud_once_before_going_local() {
        let cloud = Probe::new("cloud", vec![Reply::Network, Reply::Text("雲端好。")], Duration::ZERO);
        let local = Probe::new("local", vec![Reply::Text("本機好。")], Duration::ZERO);
        let models = quick(cloud.clone(), task::SCRIBE).with_local(task::SCRIBE, local.clone());
        assert_eq!(models.text(task::SCRIBE, &ask()).await.unwrap(), "雲端好。");
        assert_eq!((cloud.started(), local.started()), (2, 0), "the second try was the cloud's");
        // twice in a row: the local model takes it, and the cloud is not paused (a network failure)
        let cloud = Probe::new("cloud", vec![Reply::Network], Duration::ZERO);
        let local = Probe::new("local", vec![Reply::Text("本機好。")], Duration::ZERO);
        let models = quick(cloud.clone(), task::SCRIBE).with_local(task::SCRIBE, local.clone());
        let began = Instant::now();
        assert_eq!(models.text(task::SCRIBE, &ask()).await.unwrap(), "本機好。");
        assert_eq!((cloud.started(), local.started()), (2, 1));
        assert!(models.paused().is_none() && began.elapsed() >= Duration::from_millis(5));
        // another task is not tried twice
        let cloud = Probe::new("cloud", vec![Reply::Network], Duration::ZERO);
        let models = quick(cloud.clone(), task::GHOST);
        models.text(task::GHOST, &ask()).await.unwrap_err();
        assert_eq!(cloud.started(), 1);
    }

    #[tokio::test]
    async fn a_closing_request_is_served_locally_when_the_cloud_is_paused() {
        use lc_core::{Scribe, Utterance, UtteranceKind, Minutes, sample};
        let cloud = Probe::new("cloud", vec![Reply::Refused], Duration::ZERO);
        let closing = r#"{"items":[{"text":"結論：空照和現場調查要先分開。","refs":[],"closing":true},{"text":"待辦（作者）：把空照列成一張表。","refs":[1002],"closing":true}],"contradictions":[]}"#;
        let local = Probe::new("local", vec![Reply::Text(closing)], Duration::ZERO);
        let models = Arc::new(
            Models::with_providers(vec![(task::SCRIBE, cloud.clone() as Arc<dyn LlmProvider>)])
                .with_waits(Duration::from_secs(30), Duration::from_secs(60), Duration::from_millis(5))
                .with_local(task::SCRIBE, local.clone()),
        );
        let scribe = crate::roles::scribe::ModelScribe::new(models.clone());
        let at = |seq: u64, seat: &str, text: &str| Utterance { seq, at: format!("2026-12-06T09:{:02}:00Z", seq % 60), ..Utterance::new(seat, UtteranceKind::Say, text) };
        let log = vec![at(1001, "expert-1", "空照和現場調查要先分開。"), at(1002, "author", "先到這裡，把結論和待辦整理出來。")];
        let out = scribe.note(&sample::talk(), &log, &log[1..], &Minutes::default()).await.unwrap();
        assert_eq!(out.items.len(), 2);
        assert!(out.items.iter().all(|i| i.text.starts_with(lc_core::export::CLOSING_MARK)), "the closing is the local model's, marked as one: {:?}", out.items);
        assert_eq!((cloud.started(), local.started()), (1, 1), "the refused cloud is asked once; the local model wrote it");
        assert!(models.paused().is_some(), "the cloud stays paused");
        // the next request goes straight to the local model: the paused cloud is not asked
        scribe.note(&sample::talk(), &log, &log[1..], &Minutes::default()).await.unwrap();
        assert_eq!((cloud.started(), local.started()), (1, 2));
    }

    #[tokio::test]
    async fn a_local_scribe_run_waits_for_the_speech_to_end() {
        let cloud = Probe::new("cloud", vec![Reply::Refused], Duration::ZERO);
        let local = Probe::new("local", vec![Reply::Text("本機好。")], Duration::ZERO);
        let models = Arc::new(quick(cloud, task::SCRIBE).with_local(task::SCRIBE, local.clone()));
        let speaking = models.foreground();
        speaking.fetch_add(1, Ordering::SeqCst);
        let run = { let m = models.clone(); tokio::spawn(async move { m.text(task::SCRIBE, &ask()).await }) };
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(local.started(), 0, "a seat is speaking: the local model is left to it");
        speaking.fetch_sub(1, Ordering::SeqCst);
        assert_eq!(run.await.unwrap().unwrap(), "本機好。");
        assert_eq!(local.started(), 1);
    }

    #[tokio::test]
    async fn a_speech_cancels_a_local_scribe_run_and_it_is_done_again() {
        let cloud = Probe::new("cloud", vec![Reply::Refused], Duration::ZERO);
        let local = Probe::new("local", vec![Reply::Text("本機好。")], Duration::from_millis(250));
        let models = Arc::new(quick(cloud, task::SCRIBE).with_local(task::SCRIBE, local.clone()));
        let speaking = models.foreground();
        let run = { let m = models.clone(); tokio::spawn(async move { m.text(task::SCRIBE, &ask()).await }) };
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!((local.started(), local.finished()), (1, 0), "the run is under way");
        // a seat begins to speak: the run is dropped at once
        speaking.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!((local.started(), local.finished()), (1, 0), "dropped, never finished, not started again while the seat speaks");
        speaking.fetch_sub(1, Ordering::SeqCst);
        assert_eq!(run.await.unwrap().unwrap(), "本機好。");
        assert_eq!((local.started(), local.finished()), (2, 1), "done again once the seat was done");
    }
}
