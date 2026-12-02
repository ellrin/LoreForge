//! Model calls through lore-llm for the tasks of `tasks.toml`. FROZEN signatures: the CLI (P8)
//! uses [`Models`] too. Build with `lore_chron::llm::*_prompt`, send with [`Models::complete`],
//! parse with `*_parse`.
//!
//! Wiring follows L-Reader: the task table is lore-llm's bundled tasks + this app's
//! `tasks.toml` + the author's `private/LoreChron/tasks.toml`; the engine is the task's own
//! order (Claude subscription or key, the shared local model, `agy` for tasks that allow it).
//! A call that fails once it runs is tried once more on the other kind of engine.

use async_trait::async_trait;
use lore_chron::llm::{self, Prompt, RawItem, task};
use lore_chron::types::ExtractRule;
use lore_llm::catalog::Catalog;
use lore_llm::claude_code::{Cache, Cli};
use lore_llm::router::{ApiAccess, LocalAccess, StandardFactory, SubscriptionAccess};
use lore_llm::secrets::{Account, SharedKeys};
use lore_llm::shared_runtime::SharedRuntime;
use lore_llm::{Image, LlmProvider, LlmRequest, ModelRef, ProviderFactory, RouteOptions, Router, TaskTable};
use std::path::Path;
use std::sync::Arc;

/// Keychain service of the data id `LoreChron`.
pub const SERVICE: &str = "LoreChron";
/// Short name in `ports.json` and the shared local-model registry.
pub const APP: &str = "ch";
/// Local engines: a little randomness, never wild.
pub const LOCAL_TEMPERATURE: f32 = 0.2;
/// What [`Models::image`] says until lore-llm has picture output.
pub const IMAGE_NOT_WIRED: &str = "生圖尚未接上（等 lore-llm 的圖像輸出）";

/// Tests: a provider by task id (`None` = nothing can run that task).
pub type FakeProviders = Arc<dyn Fn(&str) -> Option<Arc<dyn LlmProvider>> + Send + Sync>;

enum Backend {
    /// Real engines (keychain, `claude` CLI, shared local model).
    Real(Box<Real>),
    /// Canned providers; no router (tests).
    Fake(FakeProviders),
    /// Nothing can run (tests, a machine without models).
    Offline,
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
}

/// The tasks of this app over lore-llm's shared ones, then the author's file.
fn task_table(user_file: Option<&Path>) -> Result<TaskTable, String> {
    let base = TaskTable::bundled().merge(TaskTable::parse(crate::TASKS)?);
    TaskTable::load(base, user_file.filter(|p| p.is_file()))
}

/// A factory the router can own: the real one is rebuilt per call (keys and the shared model
/// choice are re-read each time, as L-Reader does).
struct Factory(StandardFactory);

#[async_trait]
impl ProviderFactory for Factory {
    async fn make(&self, model: &ModelRef, task: &lore_llm::TaskSpec) -> Result<Arc<dyn LlmProvider>, String> {
        self.0.make(model, task).await
    }
    async fn check(&self, model: &ModelRef, task: &lore_llm::TaskSpec) -> Result<(), String> {
        self.0.check(model, task).await
    }
}

impl Real {
    fn factory(&self) -> Factory {
        let mut f = StandardFactory::new(self.catalog.clone());
        f.prefer_subscription = true;
        f.selected_claude = Some(self.catalog.cloud.default.clone());
        f.api = self.keys.get(None, &Account::Single).map(|(k, _)| ApiAccess { base_url: self.base_url.clone(), api_key: k, fallbacks: true });
        f.subscription = Some(SubscriptionAccess { cli: self.cli.clone(), cache: self.cc.clone(), allow_web: true, temp_prefix: "lorechron-claude".into() });
        let e = self.home.as_ref().and_then(|h| h.engine()).unwrap_or_default();
        f.local = Some(LocalAccess {
            external: None,
            shared: self.local_rt.clone(),
            default_model: e.model,
            fallback_home: self.home.as_ref().and_then(|h| h.local_home()),
            vision_model: e.vision_model,
            zh_tw: true,
            ..Default::default()
        });
        Factory(f)
    }
}

impl Models {
    /// Task table = lore-llm's bundled tasks + `tasks.toml` + `private/LoreChron/tasks.toml`.
    pub fn new(home: Option<lore_home::Home>, data: &Path) -> Models {
        let tasks = task_table(Some(&data.join("tasks.toml"))).unwrap_or_else(|e| {
            eprintln!("ch-server: tasks.toml: {e} (using the built-in tasks)");
            task_table(None).expect("built-in tasks")
        });
        let catalog = Catalog::bundled();
        let real = Real {
            keys: SharedKeys::for_app(SERVICE, None),
            cli: Cli::default(),
            cc: Arc::new(Cache::default()),
            local_rt: SharedRuntime::process(APP),
            base_url: std::env::var("LORECHRON_CLAUDE_BASE_URL").unwrap_or_else(|_| lore_llm::claude_api::DEFAULT_BASE_URL.into()),
            catalog,
            home,
        };
        Models { tasks, backend: Backend::Real(Box::new(real)) }
    }

    /// Nothing can run: every call is an error, `available` is false, no keychain or CLI is
    /// touched (tests).
    pub fn offline() -> Models {
        Models { tasks: task_table(None).expect("built-in tasks"), backend: Backend::Offline }
    }

    /// Canned providers by task id, no routing (tests).
    pub fn with_providers(f: impl Fn(&str) -> Option<Arc<dyn LlmProvider>> + Send + Sync + 'static) -> Models {
        Models { tasks: task_table(None).expect("built-in tasks"), backend: Backend::Fake(Arc::new(f)) }
    }

    /// One [`lore_llm::MockProvider`] per task id with its queued replies (the last repeats
    /// forever); other tasks cannot run (tests).
    pub fn scripted(script: &[(&str, &[&str])]) -> Models {
        let map: std::collections::BTreeMap<String, Arc<dyn LlmProvider>> = script
            .iter()
            .map(|(t, replies)| {
                let p: Arc<dyn LlmProvider> = Arc::new(lore_llm::MockProvider::new(replies.iter().map(|r| r.to_string()).collect()).named(format!("mock-{t}")));
                (t.to_string(), p)
            })
            .collect();
        Models::with_providers(move |t| map.get(t).cloned())
    }

    /// The task table in force (tests, the 模型 tab).
    pub fn tasks(&self) -> &TaskTable {
        &self.tasks
    }

    /// At quit: this app's hold on the shared local model goes.
    pub fn quit() {
        SharedRuntime::shutdown_process();
    }

    fn request(&self, task_id: &str, prompt: &Prompt) -> LlmRequest {
        let mut req = LlmRequest::prompt(prompt.system.clone(), prompt.user.clone()).temperature(LOCAL_TEMPERATURE);
        if let Some(schema) = &prompt.schema {
            req = req.json(schema.clone());
        }
        if task_id == task::SEARCH {
            req = req.web(true);
        }
        req
    }

    async fn run(&self, task_id: &str, req: LlmRequest) -> Result<String, String> {
        match &self.backend {
            Backend::Offline => Err(format!("沒有可用的模型（{task_id}）")),
            Backend::Fake(f) => {
                let p = f(task_id).ok_or_else(|| format!("沒有可用的模型（{task_id}）"))?;
                p.complete(&req).await.map(|t| t.trim().to_string()).map_err(|e| e.to_string())
            }
            Backend::Real(real) => {
                let router = Router::new(self.tasks.clone(), real.factory());
                let opts = RouteOptions::default();
                let route = router.provider_for_with(task_id, &opts).await.map_err(|e| e.payload(false)["error"].as_str().unwrap_or("模型不能用").to_string())?;
                let failed = match route.provider.complete(&route.apply(req.clone())).await {
                    Ok(text) => return Ok(text.trim().to_string()),
                    Err(e) => e,
                };
                // the call itself failed: the other kind of engine, once
                let one_kind = router.plan(task_id, &opts).is_none_or(|p| p.only.is_some());
                if one_kind {
                    return Err(failed.to_string());
                }
                let other = if route.model.needs_network() { "local:current" } else { "claude:selected" };
                let Ok(second) = router.provider_for_with(task_id, &RouteOptions::prefer(other)).await else {
                    return Err(failed.to_string());
                };
                if second.provider.id() == route.provider.id() {
                    return Err(failed.to_string());
                }
                second
                    .provider
                    .complete(&second.apply(req))
                    .await
                    .map(|t| t.trim().to_string())
                    .map_err(|e| format!("{failed}；改用 {} 也失敗：{e}", second.provider.id()))
            }
        }
    }

    /// One call of `task`; returns the answer text. Errors are Traditional Chinese messages.
    pub async fn complete(&self, task: &str, prompt: &Prompt) -> Result<String, String> {
        self.run(task, self.request(task, prompt)).await
    }

    /// Same with pictures attached (ch-anchors).
    pub async fn complete_with_images(&self, task: &str, prompt: &Prompt, images: &[&Path]) -> Result<String, String> {
        let mut req = self.request(task, prompt);
        for p in images {
            let img = Image::from_file(p).map_err(|e| format!("讀不到圖片 {}：{e}", p.display()))?;
            req = req.image(img);
        }
        self.run(task, req).await
    }

    /// A picture for `prompt` (ch-image): PNG bytes. Wired by the main model once lore-llm has
    /// picture output (P7); until then an error saying so.
    // TODO(main): P7 — send `prompt` as task `ch-image` and return the picture bytes.
    pub async fn image(&self, prompt: &str) -> Result<Vec<u8>, String> {
        match &self.backend {
            Backend::Real(real) => {
                let router = Router::new(self.tasks.clone(), real.factory());
                let req = lore_llm::image::ImageRequest::new(prompt);
                let out = lore_llm::image::generate(&router, lore_chron::llm::task::IMAGE, &req).await.map_err(|e| e.to_string())?;
                Ok(out.bytes)
            }
            // Tests and machines without engines: the SVG fallback takes over.
            Backend::Fake(_) | Backend::Offline => Err(IMAGE_NOT_WIRED.to_string()),
        }
    }

    /// Is any engine usable for `task` right now (for greying out buttons)? Starts nothing.
    pub async fn available(&self, task: &str) -> bool {
        match &self.backend {
            Backend::Offline => false,
            Backend::Fake(f) => f(task).is_some(),
            Backend::Real(real) => {
                let router = Router::new(self.tasks.clone(), real.factory());
                let (Some(spec), Some(plan)) = (router.task(task).cloned(), router.plan(task, &RouteOptions::default())) else { return false };
                for c in &plan.candidates {
                    let Ok(m) = ModelRef::parse(c) else { continue };
                    if matches!(m, ModelRef::Agy(_)) && !spec.agy {
                        continue;
                    }
                    if router.factory.check(&m, &spec).await.is_ok() {
                        return true;
                    }
                }
                false
            }
        }
    }
}

#[async_trait]
impl ch_crawl::Summarize for Models {
    async fn summarize(&self, items: &[RawItem], topic: &str) -> Result<Vec<String>, String> {
        let answer = self.complete(task::FEED, &llm::feed_prompt(items, topic)).await?;
        llm::feed_parse(&answer, items.len()).map_err(|e| e.to_string())
    }
    async fn search(&self, query: &str, max_items: u32) -> Result<Vec<(String, String, String)>, String> {
        let today = chrono::Local::now().date_naive();
        let answer = self.complete(task::SEARCH, &llm::search_prompt(query, max_items, today)).await?;
        llm::search_parse(&answer, max_items).map_err(|e| e.to_string())
    }
    async fn extract(&self, page_text: &str, want: &str) -> Result<(ExtractRule, String), String> {
        let answer = self.complete(task::EXTRACT, &llm::extract_prompt(page_text, want)).await?;
        llm::extract_parse(&answer).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_task_table_parses() {
        let t = task_table(None).unwrap();
        for id in [task::INTAKE, task::DRAFT, task::LAYOUT, task::ANCHORS, task::SVG, task::QUICK, task::DIGEST, task::FEED, task::SEARCH, task::EXTRACT] {
            assert!(t.task.contains_key(id), "missing task {id}");
        }
        // ch-image arrives with lore-llm's picture output (P7); until then it may be absent
        assert!(t.task[task::SEARCH].needs.web, "the model searches the web itself");
        assert!(t.task[task::ANCHORS].needs.vision);
        assert!(t.task[task::QUICK].agy && !t.task[task::LAYOUT].default.is_empty());
        // the author's file adds to the table
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("tasks.toml");
        std::fs::write(&f, "[task.ch-extra]\nlabel = \"x\"\ndefault = \"claude:selected\"\n").unwrap();
        assert!(task_table(Some(&f)).unwrap().task.contains_key("ch-extra"));
        // a broken one is an error the caller reports, not a panic
        std::fs::write(&f, "[task.ch-extra\n").unwrap();
        assert!(task_table(Some(&f)).is_err());
    }

    #[tokio::test]
    async fn image_not_wired_error_message() {
        let m = Models::offline();
        let e = m.image("a mountain").await.unwrap_err();
        assert_eq!(e, "生圖尚未接上（等 lore-llm 的圖像輸出）");
        assert!(!m.available(task::QUICK).await);
        assert!(m.complete(task::QUICK, &Prompt { system: "s".into(), user: "u".into(), schema: None }).await.is_err());
    }

    #[tokio::test]
    async fn scripted_models_answer_per_task_and_send_json_mode() {
        let m = Models::scripted(&[(task::DIGEST, &["今天做了三件事。"][..])]);
        assert!(m.available(task::DIGEST).await && !m.available(task::QUICK).await);
        let p = Prompt { system: "s".into(), user: "u".into(), schema: Some(serde_json::json!({"type": "object"})) };
        assert_eq!(m.complete(task::DIGEST, &p).await.unwrap(), "今天做了三件事。");
        let d = tempfile::tempdir().unwrap();
        assert!(m.complete_with_images(task::DIGEST, &p, &[&d.path().join("nope.png")]).await.unwrap_err().contains("讀不到圖片"));
    }
}
