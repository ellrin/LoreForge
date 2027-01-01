//! Model calls through lore-llm for the tasks of `tasks.toml` (wired as in L-Chron): lore-llm's
//! bundled tasks + this app's + the author's `private/LoreCourse/tasks.toml`. A call that fails
//! once it runs is tried once more on the other kind of engine.

use async_trait::async_trait;
use lore_llm::catalog::Catalog;
use lore_llm::claude_code::{Cache, Cli};
use lore_llm::router::{ApiAccess, LocalAccess, StandardFactory, SubscriptionAccess};
use lore_llm::secrets::{Account, SharedKeys};
use lore_llm::shared_runtime::SharedRuntime;
use lore_llm::{LlmProvider, LlmRequest, ModelRef, ProviderFactory, RouteOptions, Router, TaskTable};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// Keychain service of the data id `LoreCourse`.
pub(crate) const SERVICE: &str = "LoreCourse";
const APP: &str = "crs";
pub(crate) const TASKS: &str = include_str!("tasks.toml");
const TEMPERATURE: f32 = 0.2;

pub const SYLLABUS: &str = "crs-syllabus";
pub const LESSON: &str = "crs-lesson";
pub const CLASSIFY: &str = "crs-classify";
pub const LINEAGE: &str = "crs-lineage";
pub const TEACHBACK: &str = "crs-teachback";
pub const ASK: &str = "crs-ask";
pub const LOOK: &str = "crs-look";

/// What to do when no model can answer, after the reason.
pub const NO_MODEL: &str = "沒有可用的模型。到任一 Lore App 的設定選一個模型，再試一次";

enum Backend {
    Real(Box<Real>),
    /// One canned provider per task id; any other task cannot run (tests, `--mock`).
    Scripted(BTreeMap<String, Arc<dyn LlmProvider>>),
}

struct Real {
    catalog: Catalog,
    keys: SharedKeys,
    cli: Cli,
    cc: Arc<Cache>,
    local_rt: Option<Arc<SharedRuntime>>,
    home: lore_home::Home,
}

pub struct Models {
    tasks: TaskTable,
    backend: Backend,
}

fn task_table(user_file: Option<&Path>) -> Result<TaskTable, String> {
    let base = TaskTable::bundled().merge(TaskTable::parse(TASKS)?);
    TaskTable::load(base, user_file.filter(|p| p.is_file()))
}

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
        f.api = self.keys.get(None, &Account::Single).map(|(k, _)| ApiAccess { base_url: lore_llm::claude_api::DEFAULT_BASE_URL.into(), api_key: k, fallbacks: true });
        f.subscription = Some(SubscriptionAccess { cli: self.cli.clone(), cache: self.cc.clone(), allow_web: false, temp_prefix: "lorecourse-claude".into() });
        let e = self.home.engine().unwrap_or_default();
        f.local = Some(LocalAccess {
            external: None,
            shared: self.local_rt.clone(),
            default_model: e.model,
            fallback_home: self.home.local_home(),
            vision_model: e.vision_model,
            zh_tw: lore_llm::zhtw::from_home(Some(&self.home)),
            ..Default::default()
        });
        Factory(f)
    }
}

impl Models {
    pub fn system(home: lore_home::Home, data: &Path) -> Models {
        let tasks = task_table(Some(&data.join("tasks.toml"))).unwrap_or_else(|e| {
            eprintln!("crs-server: tasks.toml: {e} (using the built-in tasks)");
            task_table(None).expect("built-in tasks")
        });
        let catalog = Catalog::for_local_home(home.local_home().as_deref());
        let real = Real { keys: SharedKeys::for_app(SERVICE, None), cli: Cli::default(), cc: Arc::new(Cache::default()), local_rt: SharedRuntime::process(APP), catalog, home };
        Models { tasks, backend: Backend::Real(Box::new(real)) }
    }

    /// Queued replies per task (the last repeats). `scripted(&[])` = a machine without models.
    pub fn scripted(script: &[(&str, &[&str])]) -> Models {
        let map = script
            .iter()
            .map(|(t, replies)| {
                let p: Arc<dyn LlmProvider> = Arc::new(lore_llm::MockProvider::new(replies.iter().map(|r| r.to_string()).collect()).named(format!("mock-{t}")));
                (t.to_string(), p)
            })
            .collect();
        Models { tasks: task_table(None).expect("built-in tasks"), backend: Backend::Scripted(map) }
    }

    /// Why this task cannot run now, without calling anything; `None` = it can.
    pub async fn blocked(&self, task: &str) -> Option<String> {
        match &self.backend {
            Backend::Scripted(m) => (!m.contains_key(task)).then(|| NO_MODEL.to_string()),
            Backend::Real(real) => {
                let router = Router::new(self.tasks.clone(), real.factory());
                router.provider_for_with(task, &RouteOptions::default()).await.err().map(|_| NO_MODEL.to_string())
            }
        }
    }

    pub async fn text(&self, task: &str, system: &str, user: &str) -> Result<String, String> {
        self.run(task, LlmRequest::prompt(system.to_string(), user.to_string()).temperature(TEMPERATURE)).await.map(|t| t.trim().to_string())
    }

    /// The reply as JSON that matches `schema`; asked once more when it does not.
    pub async fn json(&self, task: &str, system: &str, user: &str, schema: &Value) -> Result<Value, String> {
        let req = LlmRequest::prompt(system.to_string(), user.to_string()).temperature(TEMPERATURE).json(schema.clone());
        let check = |t: &str| match lore_llm::json::extract_json(t) {
            Some(v) => lore_llm::json::validate(&v, schema).map(|()| v),
            None => Err("不是 JSON".to_string()),
        };
        let why = match check(&self.run(task, req.clone()).await?) {
            Ok(v) => return Ok(v),
            Err(e) => e,
        };
        let mut again = req;
        again.system.push_str(&format!("\n\nYour last reply was not usable ({why}). Reply with exactly one JSON value that matches the given schema, and nothing else."));
        check(&self.run(task, again).await?).map_err(|e| format!("模型的回覆格式不對（{e}），請再試一次"))
    }

    async fn run(&self, task: &str, req: LlmRequest) -> Result<String, String> {
        match &self.backend {
            Backend::Scripted(map) => {
                let p = map.get(task).ok_or(NO_MODEL)?;
                p.complete(&req).await.map_err(|e| e.to_string())
            }
            Backend::Real(real) => {
                let router = Router::new(self.tasks.clone(), real.factory());
                let opts = RouteOptions::default();
                let route = router.provider_for_with(task, &opts).await.map_err(|_| NO_MODEL.to_string())?;
                let failed = match route.provider.complete(&route.apply(req.clone())).await {
                    Ok(text) => return Ok(text),
                    Err(e) => e.to_string(),
                };
                if router.plan(task, &opts).is_none_or(|p| p.only.is_some()) {
                    return Err(failed);
                }
                let other = if route.model.needs_network() { "local:current" } else { "claude:selected" };
                let Ok(second) = router.provider_for_with(task, &RouteOptions::prefer(other)).await else { return Err(failed) };
                if second.provider.id() == route.provider.id() {
                    return Err(failed);
                }
                second.provider.complete(&second.apply(req)).await.map_err(|e| format!("{failed}；改用另一個模型也失敗：{e}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_task_is_in_the_table() {
        let t = task_table(None).unwrap();
        for id in [SYLLABUS, LESSON, CLASSIFY, LINEAGE, TEACHBACK, ASK, LOOK] {
            assert!(t.task.contains_key(id), "missing task {id}");
        }
    }

    #[tokio::test]
    async fn json_is_checked_and_asked_once_more() {
        let schema = json!({ "type": "object", "required": ["a"], "properties": { "a": { "type": "integer" } } });
        let m = Models::scripted(&[(CLASSIFY, &["不是", "{\"a\": 3}"][..]), (LESSON, &["{\"a\": \"x\"}"][..])]);
        assert_eq!(m.json(CLASSIFY, "s", "u", &schema).await.unwrap()["a"], 3);
        assert!(m.json(LESSON, "s", "u", &schema).await.unwrap_err().contains("格式不對"));
        assert_eq!(m.text(ASK, "s", "u").await.unwrap_err(), NO_MODEL);
        assert!(m.blocked(ASK).await.is_some() && m.blocked(LESSON).await.is_none());
    }
}
