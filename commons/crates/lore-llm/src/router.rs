//! Task routing (design §9): every LLM job is a task declared in
//! `tasks.toml` with what it needs; [`Router::provider_for`] picks the first
//! model (user override, default, fallback) that is available and satisfies
//! the needs, and says clearly why when none is (offline, not signed in, not
//! downloaded, cannot read images…).
//!
//! The router does not know how to build engines: a [`ProviderFactory`] does.
//! [`StandardFactory`] covers Claude (API key / subscription) and local
//! llama-server; tests use [`MockFactory`].
//!
//! Two refs mean "what the user set up in the app" rather than a catalog
//! entry: `local:current` ([`LOCAL_CURRENT`]: the external server, or the
//! shared default model of `engine.toml`, acquired from the machine's one
//! llama-server, [`crate::shared_runtime`]) and `claude:selected`
//! ([`CLAUDE_SELECTED`]: [`StandardFactory::selected_claude`]). A per-call
//! engine choice goes through [`Router::provider_for_with`] and
//! [`RouteOptions`] (`strict`: that engine or an error, never a fallback).

use crate::catalog::{Catalog, CloudModel};
use crate::agy::Agy;
use crate::claude_api::{ClaudeApi, ClaudeApiConfig};
use crate::claude_code::{Cache, ClaudeCode, Cli};
use crate::local::{self, Layout};
use crate::openai::{OpenAiCompat, OpenAiCompatConfig};
use crate::provider::LlmProvider;
use crate::shared::{self, Alternative, EngineKind, EngineSettings, RouteMode, TaskClass};
use crate::shared_runtime::{Priority, SharedLocal, SharedRuntime};
use crate::types::{LlmRequest, Needs};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

const BUNDLED: &str = include_str!("../tasks.toml");

/// `local:current`: the external server when the app has one, else the shared default
/// local model (`engine.toml` `[engine] model`; `vision_model` for a task that reads images).
pub const LOCAL_CURRENT: &str = "current";
/// `claude:selected` (also `claude-api:selected`, `claude-code:selected`):
/// the Claude model the app's settings picked ([`StandardFactory::selected_claude`]).
pub const CLAUDE_SELECTED: &str = "selected";
/// `agy:selected`: the Google model 模型 settings picked (else the first one `agy models` lists).
pub const AGY_SELECTED: &str = crate::agy::SELECTED;
/// `codex:selected` (the pick, else the CLI's own default) and `key:selected` (the pick).
pub const SELECTED: &str = "selected";
/// Context assumed for a selected Claude model that is not in the catalog.
const UNKNOWN_CLOUD_CONTEXT: u32 = 200_000;

// ── model refs ──────────────────────────────────────────

/// Which way into Claude.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ClaudeVia {
    /// Whatever the app has set up (subscription first when preferred).
    Auto,
    Api,
    Subscription,
}

/// A model reference as written in tasks.toml: `claude:sonnet`,
/// `claude-api:…`, `claude-code:…`, `local:<catalog id or prefix>`, `mock:<name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelRef {
    Claude { model: String, via: ClaudeVia },
    Local(String),
    Mock(String),
    /// Google through the Antigravity CLI; only for tasks with `agy = true`.
    Agy(String),
    /// OpenAI through the Codex CLI on the author's ChatGPT sign-in.
    Codex(String),
    /// The author's own OpenAI-compatible service and key ([`crate::own_key`]).
    Key(String),
}

impl ModelRef {
    pub fn parse(s: &str) -> Result<ModelRef, String> {
        let resolved = crate::model_tiers::resolve(s)?;
        let (kind, name) = resolved.trim().split_once(':').ok_or_else(|| format!("模型設定「{s}」少了種類（例如 claude:sonnet、local:qwen3.5-9b-q8）"))?;
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err(format!("模型設定「{s}」少了模型名稱"));
        }
        Ok(match kind.trim() {
            "claude" => ModelRef::Claude { model: name, via: ClaudeVia::Auto },
            "claude-api" => ModelRef::Claude { model: name, via: ClaudeVia::Api },
            "claude-code" | "claude-subscription" => ModelRef::Claude { model: name, via: ClaudeVia::Subscription },
            "local" => ModelRef::Local(name),
            "mock" => ModelRef::Mock(name),
            "agy" => ModelRef::Agy(name),
            "codex" => ModelRef::Codex(name),
            "key" => ModelRef::Key(name),
            other => return Err(format!("不認得的模型種類「{other}」")),
        })
    }

    /// Cloud models need the internet; local ones and mocks do not.
    pub fn needs_network(&self) -> bool {
        matches!(self, ModelRef::Claude { .. } | ModelRef::Agy(_) | ModelRef::Codex(_) | ModelRef::Key(_))
    }
}

impl fmt::Display for ModelRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModelRef::Claude { model, via: ClaudeVia::Auto } => write!(f, "claude:{model}"),
            ModelRef::Claude { model, via: ClaudeVia::Api } => write!(f, "claude-api:{model}"),
            ModelRef::Claude { model, via: ClaudeVia::Subscription } => write!(f, "claude-code:{model}"),
            ModelRef::Local(m) => write!(f, "local:{m}"),
            ModelRef::Mock(m) => write!(f, "mock:{m}"),
            ModelRef::Agy(m) => write!(f, "agy:{m}"),
            ModelRef::Codex(m) => write!(f, "codex:{m}"),
            ModelRef::Key(m) => write!(f, "key:{m}"),
        }
    }
}

// ── tasks.toml ──────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskSpec {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub needs: Needs,
    pub default: String,
    #[serde(default)]
    pub fallback: Option<String>,
    /// `Some(false)`: disabled offline. `None`: runs offline when a candidate is local.
    #[serde(default)]
    pub offline: Option<bool>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// `create` | `tidy` | `ask`: which engine `auto` tries first once shared settings
    /// are installed ([`crate::shared`]). Unset = the task's own order.
    #[serde(default)]
    pub class: Option<TaskClass>,
    /// Local-model priority; unset = the class default ([`Priority::for_class`]). The
    /// router passes the effective one (a call's [`RouteOptions::priority`] first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// What the step is for, when its class does not say: `plan` (規劃設計) or `chat` (對話理解).
    /// See [`TaskSpec::purpose_id`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    /// Opt-in to `agy:<model>` refs (Google through the Antigravity CLI). Any other task
    /// refuses them, whoever names them ([`RouteError::AgyNotAllowed`]). With `needs.vision`
    /// the model also reads the request's images (web is still refused).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agy: bool,
    /// Opt-in to picture output ([`crate::image`]): the task draws, served by `agy:` refs only
    /// (it implies `agy = true`). Any other task refuses [`Router::image_provider_for`]
    /// ([`RouteError::ImageNotAllowed`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub image: bool,
}

/// A tasks.toml file: task definitions and user overrides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskTable {
    #[serde(default)]
    pub task: BTreeMap<String, TaskSpec>,
    /// Task id → model ref chosen by the user (the per-task model picker).
    #[serde(default, rename = "override")]
    pub overrides: BTreeMap<String, String>,
}

impl TaskSpec {
    /// The step's purpose, shared by every Lore app so one choice of model covers them all:
    /// a step that searches the web is `web`, one that looks at pictures `see` (those two follow
    /// from what it needs); else what the task says (`purpose`), else its class (`create` →
    /// `write`, `ask` → `chat`, `tidy` → `tidy`), else `write`.
    pub fn purpose_id(&self) -> &str {
        if self.needs.web {
            return "web";
        }
        if self.needs.vision {
            return "see";
        }
        if let Some(p) = self.purpose.as_deref().filter(|p| crate::shared::PURPOSES.iter().any(|(id, _)| id == p)) {
            return p;
        }
        match self.class {
            Some(TaskClass::Ask) => "chat",
            Some(TaskClass::Tidy) => "tidy",
            _ => "write",
        }
    }

    /// Semantic tier id when `default` is `tier:<name>` (e.g. `fast`, `balanced`, `strong`, `deep`).
    pub fn tier_id(&self) -> Option<&str> {
        self.default.trim().strip_prefix(crate::model_tiers::PREFIX).map(str::trim).filter(|s| !s.is_empty())
    }

    /// May this named model answer the step at all? An Antigravity model needs the task's
    /// leave (`agy = true`); a picture task takes nothing else.
    pub fn takes(&self, model_ref: &str) -> bool {
        let resolved = crate::model_tiers::resolve(model_ref).unwrap_or_else(|_| model_ref.trim().to_string());
        let agy = resolved.trim_start().starts_with("agy:");
        if agy { self.agy } else { !self.image }
    }
}

impl TaskTable {
    /// The shared sample (tasks of design §9 and the current apps).
    pub fn bundled() -> TaskTable {
        TaskTable::parse(BUNDLED).expect("lore-llm tasks.toml is valid")
    }

    pub fn parse(s: &str) -> Result<TaskTable, String> {
        let mut t: TaskTable = toml::from_str(s).map_err(|e| format!("tasks.toml：{e}"))?;
        for (id, spec) in &mut t.task {
            spec.agy |= spec.image; // a picture task is an Antigravity task
            // Validate tier aliases now without erasing `tier:<name>` so runtime `[tiers]`
            // edits in `private/shared/engine.toml` take effect immediately on the next call.
            crate::model_tiers::resolve(&spec.default)
                .map_err(|e| format!("[task.{id}] default：{e}"))?;
            if let Some(fb) = spec.fallback.as_deref() {
                crate::model_tiers::resolve(fb)
                    .map_err(|e| format!("[task.{id}] fallback：{e}"))?;
            }
        }
        for (id, r) in &t.overrides {
            crate::model_tiers::resolve(r)
                .map_err(|e| format!("[override] {id}：{e}"))?;
        }
        t.check()?;
        Ok(t)
    }

    /// Every model ref parses and every override names a known task.
    pub fn check(&self) -> Result<(), String> {
        for (id, t) in &self.task {
            for (what, r) in [("default", Some(&t.default)), ("fallback", t.fallback.as_ref())] {
                let Some(r) = r else { continue };
                let resolved = crate::model_tiers::resolve(r).map_err(|e| format!("[task.{id}] {what}：{e}"))?;
                let m = ModelRef::parse(&resolved).map_err(|e| format!("[task.{id}] {what}：{e}"))?;
                if matches!(m, ModelRef::Agy(_)) && !t.agy {
                    return Err(format!("[task.{id}] {what}：這個任務不能使用 Google 模型"));
                }
            }
        }
        for (id, r) in &self.overrides {
            let resolved = crate::model_tiers::resolve(r).map_err(|e| format!("[override] {id}：{e}"))?;
            ModelRef::parse(&resolved).map_err(|e| format!("[override] {id}：{e}"))?;
        }
        Ok(())
    }

    /// Layer `other` (an app's or the user's file) on top: its tasks replace
    /// same-named ones, its overrides win.
    pub fn merge(mut self, other: TaskTable) -> TaskTable {
        self.task.extend(other.task);
        self.overrides.extend(other.overrides);
        self
    }

    /// [`plan`]'s candidates from this table, with the installed shared settings (what a
    /// [`Router`] over this table would try; for callers that walk candidates themselves).
    pub fn candidates_for(&self, task: &str, opts: &RouteOptions) -> Vec<String> {
        let Some(t) = self.task.get(task) else { return vec![] };
        plan(task, t, self.overrides.get(task).cloned(), opts, shared::installed().as_ref()).candidates
    }

    /// `base` plus the user's file when it exists and parses (a broken user
    /// file is reported, not silently ignored).
    pub fn load(base: TaskTable, user_file: Option<&Path>) -> Result<TaskTable, String> {
        match user_file.filter(|p| p.exists()) {
            Some(p) => {
                let s = std::fs::read_to_string(p).map_err(|e| format!("{}：{e}", p.display()))?;
                Ok(base.merge(TaskTable::parse(&s)?))
            }
            None => Ok(base),
        }
    }
}

// ── factories ───────────────────────────────────────────

/// Builds engines for model refs. `Err` = why that model is unavailable now,
/// in the user's words. Implementations should check `task.needs` before
/// doing anything expensive (starting a local server).
#[async_trait]
pub trait ProviderFactory: Send + Sync {
    async fn make(&self, model: &ModelRef, task: &TaskSpec) -> Result<Arc<dyn LlmProvider>, String>;

    /// Could `model` run `task` now, without starting anything? Decides whether a
    /// one-click [`Alternative`] is offered. Default: yes.
    async fn check(&self, _model: &ModelRef, _task: &TaskSpec) -> Result<(), String> {
        Ok(())
    }
}

/// Fixed providers by ref string (`"mock:a"`, `"claude:sonnet"`…), for tests.
#[derive(Default, Clone)]
pub struct MockFactory(pub BTreeMap<String, Arc<dyn LlmProvider>>);

impl MockFactory {
    pub fn with(mut self, r: &str, p: Arc<dyn LlmProvider>) -> Self {
        self.0.insert(r.to_string(), p);
        self
    }
}

#[async_trait]
impl<F: ProviderFactory + ?Sized> ProviderFactory for Arc<F> {
    async fn make(&self, model: &ModelRef, task: &TaskSpec) -> Result<Arc<dyn LlmProvider>, String> {
        (**self).make(model, task).await
    }
    async fn check(&self, model: &ModelRef, task: &TaskSpec) -> Result<(), String> {
        (**self).check(model, task).await
    }
}

#[async_trait]
impl<F: ProviderFactory + ?Sized> ProviderFactory for &F {
    async fn make(&self, model: &ModelRef, task: &TaskSpec) -> Result<Arc<dyn LlmProvider>, String> {
        (**self).make(model, task).await
    }
    async fn check(&self, model: &ModelRef, task: &TaskSpec) -> Result<(), String> {
        (**self).check(model, task).await
    }
}

#[async_trait]
impl ProviderFactory for MockFactory {
    async fn make(&self, model: &ModelRef, _task: &TaskSpec) -> Result<Arc<dyn LlmProvider>, String> {
        self.0.get(&model.to_string()).cloned().ok_or_else(|| "沒有設定".to_string())
    }
    async fn check(&self, model: &ModelRef, _task: &TaskSpec) -> Result<(), String> {
        self.0.get(&model.to_string()).map(|_| ()).ok_or_else(|| "沒有設定".to_string())
    }
}

// ── router ──────────────────────────────────────────────

/// A candidate that was passed over, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skip {
    pub model: String,
    pub reason: String,
}

/// The chosen engine for one task.
#[derive(Clone)]
pub struct Route {
    pub task: String,
    pub model: ModelRef,
    pub provider: Arc<dyn LlmProvider>,
    /// Not the first choice (override or default).
    pub fallback_used: bool,
    /// Earlier candidates and why they were skipped (for a UI note).
    pub skipped: Vec<Skip>,
    pub effort: Option<String>,
    pub max_tokens: Option<u32>,
    /// After a `cloud` / `local` route or a strict choice: the other engine, for a call
    /// that fails once it runs (not checked; [`RouteError`]'s alternative is).
    pub alternative: Option<Alternative>,
}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Route")
            .field("task", &self.task)
            .field("model", &self.model)
            .field("provider", &self.provider.id())
            .field("fallback_used", &self.fallback_used)
            .field("skipped", &self.skipped)
            .finish()
    }
}

impl Route {
    /// The task's effort and max_tokens, unless the request sets its own.
    pub fn apply(&self, mut req: LlmRequest) -> LlmRequest {
        if req.effort.is_none() {
            req.effort = self.effort.clone();
        }
        if let Some(n) = self.max_tokens
            && req.max_tokens == LlmRequest::DEFAULT_MAX_TOKENS
        {
            req.max_tokens = n;
        }
        req
    }
}

/// Per-call routing choices (nothing shared is changed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouteOptions {
    /// A model ref for this call only (an engine switch in the UI), tried
    /// before the user's saved override and the task's own order.
    pub override_ref: Option<String>,
    /// Only `override_ref` is tried: an explicit engine choice fails with
    /// the reason instead of silently falling back. Without `override_ref`
    /// it has no effect.
    pub strict: bool,
    /// How urgent a local-model call is (someone waits on screen: `Interactive`);
    /// `None` = the task's, else its class default.
    pub priority: Option<Priority>,
}

impl RouteOptions {
    /// This engine for this call, or an error (no fallback).
    pub fn only(model_ref: impl Into<String>) -> RouteOptions {
        RouteOptions { override_ref: Some(model_ref.into()), strict: true, priority: None }
    }
    /// This engine first, then the task's usual candidates.
    pub fn prefer(model_ref: impl Into<String>) -> RouteOptions {
        RouteOptions { override_ref: Some(model_ref.into()), strict: false, priority: None }
    }
    /// The same, at this local-model priority.
    pub fn with_priority(mut self, p: Priority) -> RouteOptions {
        self.priority = Some(p);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RouteError {
    #[error("沒有這個 LLM 任務：{0}")]
    UnknownTask(String),
    #[error("「{label}」不能使用 Google 模型")]
    AgyNotAllowed { task: String, label: String },
    #[error("「{label}」不能產生圖片")]
    ImageNotAllowed { task: String, label: String },
    #[error("「{label}」需要網路，現在離線，暫時無法使用")]
    NeedsNetwork { task: String, label: String },
    #[error("「{label}」目前沒有可用的模型：{}", list(.skipped))]
    Unavailable {
        task: String,
        label: String,
        skipped: Vec<Skip>,
        /// The other engine, when only one kind was allowed (a `cloud` / `local` route
        /// or a strict per-call choice) and the other one could run.
        alternative: Option<Box<Alternative>>,
    },
}

fn list(s: &[Skip]) -> String {
    s.iter().map(|k| format!("{}（{}）", k.model, k.reason)).collect::<Vec<_>>().join("；")
}

impl RouteError {
    /// The first reason a candidate was passed over (for a strict choice:
    /// why that engine cannot run), else the whole message.
    pub fn reason(&self) -> String {
        match self {
            RouteError::Unavailable { skipped, .. } if !skipped.is_empty() => skipped[0].reason.clone(),
            other => other.to_string(),
        }
    }

    /// The one-click alternative (「改用本機」／「改用 Claude」), when there is one.
    pub fn alternative(&self) -> Option<&Alternative> {
        match self {
            RouteError::Unavailable { alternative, .. } => alternative.as_deref(),
            _ => None,
        }
    }

    /// The JSON body for the UI: `{ "error": "…", "alternative": { engine, label, model_ref } }`
    /// (`alternative` only when there is one). `reason` = [`RouteError::reason`] instead of
    /// the whole message (an explicit choice).
    pub fn payload(&self, reason: bool) -> serde_json::Value {
        let mut v = serde_json::json!({ "error": if reason { self.reason() } else { self.to_string() } });
        if let Some(a) = self.alternative() {
            v["alternative"] = serde_json::to_value(a).unwrap_or_default();
        }
        v
    }
}

/// The candidates of one call, and what restricts them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    pub candidates: Vec<String>,
    /// Only this kind may run: a `cloud` / `local` route, or a strict per-call choice.
    pub only: Option<EngineKind>,
    /// The restriction comes from a route (not from a per-call choice).
    pub by_route: bool,
    /// Refs of the other kind, best first (for the alternative).
    pub others: Vec<String>,
    pub mode: RouteMode,
}

/// Resolve a `tier:<name>` alias against shared `engine.toml [tiers]` first, then
/// `model_tiers.toml` / bundled defaults; otherwise pass the trimmed ref through.
fn resolve_ref(r: &str, s: Option<&EngineSettings>, spec: Option<&TaskSpec>) -> String {
    let trimmed = r.trim();
    if let Some(name) = trimmed.strip_prefix(crate::model_tiers::PREFIX) {
        let name = name.trim();
        if let Some(m) = s.and_then(|st| st.tiers.get(name)).filter(|m| spec.is_none_or(|sp| sp.takes(m))) {
            return m.trim().to_string();
        }
        // Without this the Claude model picked in 模型 changes nothing: the tiers name their own. `fast` stays the small one.
        if matches!(name, "fallback-balanced" | "fallback-strong") && let Some(m) = s.and_then(|st| st.claude_model.as_deref()) {
            return format!("claude:{m}");
        }
    }
    crate::model_tiers::resolve(trimmed).unwrap_or_else(|_| trimmed.to_string())
}

/// The Claude tier a built-in tier goes on to when Antigravity cannot answer.
fn claude_tier(tier: &str) -> &'static str {
    match tier {
        "fast" => "tier:fallback-fast",
        "balanced" => "tier:fallback-balanced",
        _ => "tier:fallback-strong",
    }
}

/// The Claude model that answers for the built-in tier `tier` without Antigravity (what 模型 shows).
pub fn claude_for_tier(tier: &str, s: &EngineSettings) -> String {
    resolve_ref(claude_tier(tier), Some(s), None)
}

/// `tier:<name>` → concrete model ref (preferring shared `[tiers]`), `claude:selected` → the
/// shared Claude model, `claude:` → the shared way in.
fn rewrite(r: &str, s: &EngineSettings, spec: Option<&TaskSpec>) -> String {
    let r = resolve_ref(r, Some(s), spec);
    match ModelRef::parse(&r) {
        Ok(ModelRef::Claude { model, via }) => {
            let model = match &s.claude_model {
                Some(m) if model == CLAUDE_SELECTED => m.clone(),
                _ => model,
            };
            let via = match s.claude_via {
                Some(v) if via == ClaudeVia::Auto => v,
                _ => via,
            };
            ModelRef::Claude { model, via }.to_string()
        }
        Ok(ModelRef::Agy(m)) if m == AGY_SELECTED => match &s.google_model {
            Some(g) => ModelRef::Agy(g.clone()).to_string(),
            None => r,
        },
        Ok(ModelRef::Codex(m)) if m == SELECTED => match &s.codex_model {
            Some(c) => ModelRef::Codex(c.clone()).to_string(),
            None => r,
        },
        Ok(ModelRef::Key(m)) if m == SELECTED => match &s.key_model {
            Some(k) => ModelRef::Key(k.clone()).to_string(),
            None => r,
        },
        _ => r,
    }
}

fn push(out: &mut Vec<String>, r: String) {
    if !out.contains(&r) {
        out.push(r);
    }
}

/// Which refs to try for `task`, in order.
///
/// - A strict per-call choice: that ref only.
/// - No shared settings installed: per-call ref, saved override, default, fallback.
/// - Shared settings: the mode is the task's override, else its class route, else `auto`.
///   The per-call ref and the saved override come first, then default and fallback; a
///   task with a class (or a `cloud` / `local` mode) gets `claude:selected` /
///   `local:current` when it names no model of that kind. `auto` orders them by the
///   class ([`TaskClass::auto_order`]); `cloud` / `local` keep only that kind.
pub fn plan(task: &str, spec: &TaskSpec, saved: Option<String>, opts: &RouteOptions, settings: Option<&EngineSettings>) -> Plan {
    let rw = |r: &str| settings.map_or_else(|| resolve_ref(r, None, Some(spec)), |s| rewrite(r, s, Some(spec)));
    // Codex or the own key as the main engine also goes first where a step names Claude
    // outright (Claude stays behind it, for what that engine cannot do)
    let main = settings.and_then(|s| s.main_engine()).filter(|m| matches!(*m, "codex" | "key") && !spec.image);
    let order = |out: &mut Vec<String>, head: &[String], r: String| {
        if let Some(m) = main
            && r.starts_with("claude")
        {
            let first = rw(&format!("{m}:{SELECTED}"));
            if !head.contains(&first) {
                push(out, first);
            }
        }
        if !head.contains(&r) {
            push(out, r);
        }
    };
    // every ref the task could use, for the alternative
    let mut pool: Vec<String> = Vec::new();
    for r in [saved.clone(), Some(spec.default.clone()), spec.fallback.clone(), Some(format!("claude:{CLAUDE_SELECTED}")), Some(format!("local:{LOCAL_CURRENT}"))]
        .into_iter()
        .flatten()
    {
        push(&mut pool, rw(&r));
    }
    let of_kind = |v: &[String], k: EngineKind| v.iter().filter(|r| EngineKind::of(r) == k).cloned().collect::<Vec<_>>();
    if opts.strict
        && let Some(r) = &opts.override_ref
    {
        let r = rw(r);
        let k = EngineKind::of(&r);
        return Plan { candidates: vec![r], only: Some(k), by_route: false, others: of_kind(&pool, k.other()), mode: RouteMode::Auto };
    }
    // the author named a model for this task in the shared settings: that model only (a per-call
    // choice above still wins for its one call)
    if opts.override_ref.is_none()
        && let Some(r) = settings.and_then(|s| s.models.get(task))
    {
        let r = rw(r);
        let k = EngineKind::of(&r);
        return Plan { candidates: vec![r], only: Some(k), by_route: true, others: vec![], mode: RouteMode::Auto };
    }
    let mut head = Vec::new();
    for r in [opts.override_ref.clone(), saved].into_iter().flatten() {
        push(&mut head, rw(&r));
    }
    let mut rest = Vec::new();
    for r in [Some(spec.default.clone()), spec.fallback.clone()].into_iter().flatten() {
        order(&mut rest, &head, rw(&r));
    }
    // Without this a newcomer signed in to Claude alone gets no answer: the built-in tiers name Antigravity.
    if let Some(t) = spec.tier_id().filter(|t| settings.is_none_or(|s| !s.tiers.contains_key(*t))) {
        let first = rw(&spec.default);
        if first.starts_with("agy:") && !spec.image && !rest.iter().any(|r| r.starts_with("claude")) {
            let same = rw(claude_tier(t));
            let at = rest.iter().position(|r| *r == first).map_or(0, |i| i + 1);
            if !head.contains(&same) {
                rest.insert(at, same);
            }
        }
    }
    let Some(s) = settings else {
        head.extend(rest);
        return Plan { candidates: head, ..Default::default() };
    };
    let mode = s.mode_for(task, spec.class);
    if spec.class.is_some() || mode != RouteMode::Auto {
        for (k, fill) in [(EngineKind::Claude, format!("claude:{CLAUDE_SELECTED}")), (EngineKind::Local, format!("local:{LOCAL_CURRENT}"))] {
            if !head.iter().chain(&rest).any(|r| EngineKind::of(r) == k) {
                order(&mut rest, &head, rw(&fill));
            }
        }
    }
    if let (Some(c), RouteMode::Auto) = (spec.class, mode) {
        let order = c.auto_order();
        rest.sort_by_key(|r| order.iter().position(|k| *k == EngineKind::of(r)));
    }
    head.extend(rest);
    match mode.only() {
        None => Plan { candidates: head, mode, ..Default::default() },
        Some(k) => Plan { candidates: of_kind(&head, k), only: Some(k), by_route: true, others: of_kind(&head, k.other()), mode },
    }
}

pub struct Router<F: ProviderFactory> {
    tasks: BTreeMap<String, TaskSpec>,
    overrides: RwLock<BTreeMap<String, String>>,
    online: AtomicBool,
    /// Fixed shared settings; `None` = whatever [`shared::install`] provides, read per route.
    settings: Option<EngineSettings>,
    pub factory: F,
}

impl<F: ProviderFactory> Router<F> {
    pub fn new(table: TaskTable, factory: F) -> Router<F> {
        Router { tasks: table.task, overrides: RwLock::new(table.overrides), online: AtomicBool::new(true), settings: None, factory }
    }

    /// Route with these shared settings instead of the installed ones (tests, previews).
    pub fn with_settings(mut self, s: EngineSettings) -> Self {
        self.settings = Some(s);
        self
    }

    /// The shared settings this router follows now (`None` = the tasks' own order).
    pub fn settings(&self) -> Option<EngineSettings> {
        self.settings.clone().or_else(shared::installed)
    }

    /// [`plan`] for one call of `task` (`None` for an unknown task).
    pub fn plan(&self, task: &str, opts: &RouteOptions) -> Option<Plan> {
        let t = self.tasks.get(task)?;
        Some(plan(task, t, self.override_for(task), opts, self.settings().as_ref()))
    }

    pub fn task(&self, id: &str) -> Option<&TaskSpec> {
        self.tasks.get(id)
    }

    pub fn tasks(&self) -> impl Iterator<Item = (&String, &TaskSpec)> {
        self.tasks.iter()
    }

    /// The app's connectivity check feeds this (default: online).
    pub fn set_online(&self, online: bool) {
        self.online.store(online, Ordering::Relaxed);
    }

    pub fn is_online(&self) -> bool {
        self.online.load(Ordering::Relaxed)
    }

    /// The user's pick for a task (`None` = back to the default). Persisting
    /// it in the user's tasks.toml is the app's job.
    pub fn set_override(&self, task: &str, model: Option<&str>) -> Result<(), String> {
        if !self.tasks.contains_key(task) {
            return Err(format!("沒有這個 LLM 任務：{task}"));
        }
        let mut o = self.overrides.write().unwrap_or_else(|e| e.into_inner());
        match model {
            Some(m) => {
                let resolved = crate::model_tiers::resolve(m)?;
                if matches!(ModelRef::parse(&resolved)?, ModelRef::Agy(_)) && !self.tasks[task].agy {
                    return Err("這個任務不能使用 Google 模型".into());
                }
                o.insert(task.into(), resolved);
            }
            None => {
                o.remove(task);
            }
        }
        Ok(())
    }

    pub fn override_for(&self, task: &str) -> Option<String> {
        self.overrides.read().unwrap_or_else(|e| e.into_inner()).get(task).cloned()
    }

    /// Candidates in order: override, default, fallback (no repeats).
    pub fn candidates(&self, task: &str) -> Vec<String> {
        self.candidates_with(task, &RouteOptions::default())
    }

    /// Candidates for one call: the call's ref, then (unless strict) the
    /// saved override, default, fallback (no repeats).
    /// With shared settings installed, the class route and task overrides apply ([`plan`]).
    pub fn candidates_with(&self, task: &str, opts: &RouteOptions) -> Vec<String> {
        self.plan(task, opts).map(|p| p.candidates).unwrap_or_default()
    }

    /// The other engine of a restricted plan, when it could run now.
    async fn alternative(&self, plan: &Plan, spec: &TaskSpec, online: bool) -> Option<Alternative> {
        plan.only?;
        for raw in &plan.others {
            let Ok(r) = ModelRef::parse(raw) else { continue };
            if !online && r.needs_network() {
                continue;
            }
            if self.factory.check(&r, spec).await.is_ok() {
                return Some(Alternative::new(EngineKind::of(raw), raw.clone()));
            }
        }
        None
    }

    /// The engine for a task, or a clear reason why there is none.
    pub async fn provider_for(&self, task: &str) -> Result<Route, RouteError> {
        self.provider_for_with(task, &RouteOptions::default()).await
    }

    /// [`Router::provider_for`] with per-call choices: an engine picked for
    /// this call (`override_ref`) and whether it may fall back (`strict`).
    /// With `strict`, a failure is `RouteError::Unavailable` with one skip
    /// ([`RouteError::reason`] says why) or `NeedsNetwork` for a cloud
    /// choice while offline.
    pub async fn provider_for_with(&self, task: &str, opts: &RouteOptions) -> Result<Route, RouteError> {
        self.route(task, opts, false).await
    }

    /// The engine that draws for a task with `image = true` ([`crate::image`]): its `agy:`
    /// candidates only, every other ref is skipped with a reason. A task without `image = true`
    /// is refused ([`RouteError::ImageNotAllowed`]).
    pub async fn image_provider_for(&self, task: &str, opts: &RouteOptions) -> Result<Route, RouteError> {
        self.route(task, opts, true).await
    }

    async fn route(&self, task: &str, opts: &RouteOptions, image: bool) -> Result<Route, RouteError> {
        let spec = self.tasks.get(task).ok_or_else(|| RouteError::UnknownTask(task.into()))?;
        let mut eff = spec.clone();
        eff.priority = Some(opts.priority.or(spec.priority).unwrap_or_else(|| Priority::for_class(spec.class)));
        let spec = &eff;
        let label = spec.label.clone().unwrap_or_else(|| task.to_string());
        if image && !spec.image {
            return Err(RouteError::ImageNotAllowed { task: task.into(), label });
        }
        let online = self.is_online();
        let plan = plan(task, spec, self.override_for(task), opts, self.settings().as_ref());
        let refs: Vec<(String, Result<ModelRef, String>)> = plan.candidates.iter().map(|c| (c.clone(), ModelRef::parse(c))).collect();
        if !spec.agy && refs.iter().any(|(_, r)| matches!(r, Ok(ModelRef::Agy(_)))) {
            return Err(RouteError::AgyNotAllowed { task: task.into(), label });
        }
        let any_local = refs.iter().any(|(_, r)| r.as_ref().is_ok_and(|r| !r.needs_network()));
        if !online && (spec.offline == Some(false) || !any_local) {
            // `cloud` while offline: say so, with the local model one click away.
            if plan.by_route && spec.offline != Some(false) {
                let skipped = plan.candidates.iter().map(|c| Skip { model: c.clone(), reason: "離線".into() }).collect();
                let alternative = self.alternative(&plan, spec, online).await;
                return Err(RouteError::Unavailable { task: task.into(), label, skipped, alternative: alternative.map(Box::new) });
            }
            return Err(RouteError::NeedsNetwork { task: task.into(), label });
        }
        let mut skipped = Vec::new();
        for (i, (raw, parsed)) in refs.into_iter().enumerate() {
            let skip = |reason: String| Skip { model: raw.clone(), reason };
            let r = match parsed {
                Ok(r) => r,
                Err(e) => {
                    skipped.push(skip(e));
                    continue;
                }
            };
            if !online && r.needs_network() {
                skipped.push(skip("離線".into()));
                continue;
            }
            if image && !matches!(r, ModelRef::Agy(_)) {
                skipped.push(skip("只有 Google 模型（agy）能畫圖".into()));
                continue;
            }
            let p = match self.factory.make(&r, spec).await {
                Ok(p) => p,
                Err(why) => {
                    skipped.push(skip(why));
                    continue;
                }
            };
            let caps = p.capabilities();
            if let Some(why) = caps.shortfall(&spec.needs) {
                skipped.push(skip(why));
                continue;
            }
            if !online && caps.needs_network {
                skipped.push(skip("離線".into()));
                continue;
            }
            shared::record_used(task, &p.id());
            let alternative = plan.only.and_then(|_| plan.others.first()).map(|o| Alternative::new(EngineKind::of(o), o.clone()));
            return Ok(Route {
                task: task.into(),
                model: r,
                provider: p,
                fallback_used: i > 0,
                skipped,
                effort: spec.effort.clone(),
                max_tokens: spec.max_tokens,
                alternative,
            });
        }
        let alternative = self.alternative(&plan, spec, online).await;
        Err(RouteError::Unavailable { task: task.into(), label, skipped, alternative: alternative.map(Box::new) })
    }
}

// ── the standard factory ────────────────────────────────

/// Claude through an API key.
#[derive(Debug, Clone)]
pub struct ApiAccess {
    pub base_url: String,
    pub api_key: String,
    /// Server-side refusal fallbacks (skipped automatically for Haiku).
    pub fallbacks: bool,
}

/// Claude through the user's subscription (Claude Code).
#[derive(Clone)]
pub struct SubscriptionAccess {
    pub cli: Cli,
    pub cache: Arc<Cache>,
    /// Allow WebSearch for tasks that need the web.
    pub allow_web: bool,
    /// Temp-folder prefix (the app's name).
    pub temp_prefix: String,
}

/// A llama-server someone else runs (`[llama] url`).
#[derive(Debug, Clone)]
pub struct ExternalServer {
    /// Base URL ending in `/v1`.
    pub url: String,
    /// The catalog id it serves; `None` = whatever is asked.
    pub model: Option<String>,
}

/// Local models: an external server, or the machine's shared llama-server.
#[derive(Clone, Default)]
pub struct LocalAccess {
    /// Shared folder; `None` = `LOCAL_LLM_HOME`.
    pub home: Option<PathBuf>,
    /// Last resort for the folder: `engine.toml` `[local] home` (`Home::local_home`), for
    /// an app opened from Finder that has no `LOCAL_LLM_HOME`.
    pub fallback_home: Option<PathBuf>,
    /// The app's own folders instead of the shared layout of `home`
    /// (wins over `home` when set).
    pub layout: Option<Layout>,
    /// An app's own server (its config or environment, never `private/`); wins when set.
    pub external: Option<ExternalServer>,
    /// The machine's shared llama-server (this process's side of the protocol).
    pub shared: Option<Arc<SharedRuntime>>,
    /// `local:current`: `engine.toml` `[engine] model`.
    pub default_model: Option<String>,
    /// `engine.toml` `[engine] vision_model` (for a task that reads images).
    pub vision_model: Option<String>,
    /// Rewrite Chinese replies in Taiwan usage.
    pub zh_tw: bool,
    /// Allow abliterated models (L-Paper yes, household apps no).
    pub include_uncensored: bool,
}

impl LocalAccess {
    /// The external server as `local:current` (any model name; the catalog
    /// supplies vision/context when it knows the name, `local` when there is
    /// no name). `Err` without one (the shared server is [`StandardFactory::make`]'s).
    pub async fn current(&self, catalog: &Catalog) -> Result<OpenAiCompat, String> {
        let mut cfg = if let Some(ext) = &self.external {
            let m = ext.model.clone().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| "local".into());
            let mut c = OpenAiCompatConfig::llama_server(ext.url.clone(), m.clone());
            if let Some(entry) = catalog.get(&m) {
                c.vision = entry.vision;
                c.context = entry.context_or_default();
            }
            c
        } else {
            return Err("沒有連接本機模型".into());
        };
        cfg.zh_tw = self.zh_tw;
        Ok(OpenAiCompat::new(cfg))
    }
}

/// Builds Claude and local engines from the app's settings and the catalog.
pub struct StandardFactory {
    pub catalog: Catalog,
    /// `claude:` refs try the subscription before the API key (JELearner
    /// `[engine] kind = auto`).
    pub prefer_subscription: bool,
    pub api: Option<ApiAccess>,
    pub subscription: Option<SubscriptionAccess>,
    pub local: Option<LocalAccess>,
    /// The Claude model picked in the app's settings, for `claude:selected`
    /// (an alias or id; `None` = the catalog's `cloud.default`). An id that
    /// is not in the catalog is used as is, with a 200k context.
    pub selected_claude: Option<String>,
    /// An explicit `agy` binary (tests); `None` = [`crate::agy::binary`].
    pub agy_bin: Option<std::path::PathBuf>,
    /// The Google model picked in the app's settings, for `agy:selected` (`None` = the first model
    /// of the stored `agy models` list). When shared settings are installed their `[google] model`
    /// wins before this is read ([`crate::shared::EngineSettings::google_model`]).
    /// Where the stored `agy models` list is (tests); `None` = [`crate::agy::default_path`].
    pub agy_models_file: Option<std::path::PathBuf>,
    /// An explicit `codex` binary (tests); `None` = [`crate::codex::binary`].
    pub codex_bin: Option<std::path::PathBuf>,
    /// Where the own-key secret is read (the keychain; tests isolate it).
    pub own_key: lore_secrets::KeyStore,
    /// The own-key service and model (tests); `None` = the installed shared settings'.
    pub key_url: Option<String>,
    pub key_model: Option<String>,
}

impl StandardFactory {
    pub fn new(catalog: Catalog) -> StandardFactory {
        StandardFactory { catalog, prefer_subscription: true, api: None, subscription: None, local: None, selected_claude: None, agy_bin: None, agy_models_file: None, codex_bin: None, own_key: crate::own_key::store(), key_url: None, key_model: None }
    }

    /// The Claude model `claude:<model>` means: `selected` → the settings'
    /// pick, otherwise a catalog alias or id.
    pub fn claude_model(&self, model: &str) -> Result<CloudModel, String> {
        if model == CLAUDE_SELECTED {
            let pick = self.selected_claude.as_deref().map(str::trim).filter(|m| !m.is_empty()).unwrap_or(&self.catalog.cloud.default);
            return Ok(self.catalog.cloud_model(pick).cloned().unwrap_or_else(|| CloudModel {
                id: pick.to_string(),
                summary: String::new(),
                context: UNKNOWN_CLOUD_CONTEXT,
            }));
        }
        // A full id the catalog does not have yet (from the API's own listing, `claude_models`)
        // is used as is; any other unknown name is still refused (a typo of an alias).
        match self.catalog.cloud_model(model) {
            Some(m) => Ok(m.clone()),
            None if model.starts_with("claude-") && !model.contains(char::is_whitespace) => {
                Ok(CloudModel { id: model.to_string(), summary: String::new(), context: UNKNOWN_CLOUD_CONTEXT })
            }
            None => Err(format!("模型目錄裡沒有 Claude 模型「{model}」")),
        }
    }

    /// The catalog alias `claude:<model>` was asked for by (`None`: a full id, which stays exactly that model).
    fn cli_alias(&self, model: &str) -> Option<String> {
        let c = &self.catalog.cloud;
        let asked = match model {
            CLAUDE_SELECTED => self.selected_claude.as_deref().map(str::trim).filter(|m| !m.is_empty()),
            m => Some(m),
        };
        match asked {
            Some(m) => c.aliases.contains_key(m).then(|| m.to_string()),
            None => c.aliases.iter().find(|(_, id)| **id == c.default).map(|(a, _)| a.clone()),
        }
    }

    /// Where local models live: `LocalAccess.layout`, else the shared layout
    /// of its `home`, else `LOCAL_LLM_HOME`, else `fallback_home`.
    pub fn local_layout(&self) -> Option<Layout> {
        let la = self.local.as_ref()?;
        la.layout.clone().or_else(|| local::home_or(la.home.as_deref(), la.fallback_home.as_deref()).map(|h| Layout::shared(&h)))
    }

    /// The external server as `local:current` ([`LocalAccess::current`]). `Err` when there is none.
    pub async fn current_local(&self) -> Result<OpenAiCompat, String> {
        self.local.as_ref().ok_or("沒有設定本機模型")?.current(&self.catalog).await
    }

    /// The catalog model `local:current` means for `task` on the shared server.
    fn current_model(&self, task: &TaskSpec) -> Result<&crate::catalog::Model, String> {
        let la = self.local.as_ref().ok_or("沒有設定本機模型")?;
        let layout = self.local_layout();
        crate::shared_runtime::current_model(
            &self.catalog,
            layout.as_ref(),
            la.default_model.as_deref(),
            la.vision_model.as_deref(),
            task.needs.vision,
            la.include_uncensored,
        )
    }

    async fn claude(&self, model: &str, via: ClaudeVia, task: &TaskSpec) -> Result<Arc<dyn LlmProvider>, String> {
        let cm = self.claude_model(model)?;
        let effort = task.effort.clone().or_else(|| self.catalog.cloud.effort.clone());
        let order: &[ClaudeVia] = match via {
            ClaudeVia::Api => &[ClaudeVia::Api],
            ClaudeVia::Subscription => &[ClaudeVia::Subscription],
            ClaudeVia::Auto if self.prefer_subscription => &[ClaudeVia::Subscription, ClaudeVia::Api],
            ClaudeVia::Auto => &[ClaudeVia::Api, ClaudeVia::Subscription],
        };
        let mut why = Vec::new();
        for v in order {
            match v {
                ClaudeVia::Subscription => {
                    let Some(s) = &self.subscription else {
                        why.push("沒有設定 Claude 訂閱".to_string());
                        continue;
                    };
                    let mut p = ClaudeCode::new(s.cli.clone(), cm.id.clone(), effort.clone());
                    p.cli_model = self.cli_alias(model);
                    p.allow_web = s.allow_web;
                    p.context = cm.context;
                    p.temp_prefix = s.temp_prefix.clone();
                    if let Some(short) = p.capabilities().shortfall(&task.needs) {
                        why.push(format!("Claude 訂閱{short}"));
                        continue;
                    }
                    let st = s.cache.get(&s.cli, false).await;
                    if !st.installed {
                        why.push("找不到 Claude Code".into());
                    } else if !st.ready {
                        why.push("Claude 訂閱尚未登入".into());
                    } else {
                        return Ok(Arc::new(p));
                    }
                }
                ClaudeVia::Api => {
                    let Some(a) = &self.api else {
                        why.push("沒有 Claude API key".to_string());
                        continue;
                    };
                    let mut cfg = ClaudeApiConfig::new(cm.id.clone());
                    cfg.base_url = a.base_url.clone();
                    cfg.effort = effort.clone();
                    cfg.fallbacks = a.fallbacks;
                    cfg.context = cm.context;
                    return Ok(Arc::new(ClaudeApi::new(cfg, a.api_key.clone())));
                }
                ClaudeVia::Auto => unreachable!(),
            }
        }
        Err(why.join("、"))
    }

    /// Google through `agy`: only for a task that opted in, and only when the CLI is installed.
    fn agy(&self, model: &str, task: &TaskSpec) -> Result<Arc<dyn LlmProvider>, String> {
        if !task.agy {
            return Err("這個任務不能使用 Google 模型".into());
        }
        let model = if model == AGY_SELECTED {
            let file = self.agy_models_file.clone().or_else(crate::agy::default_path);
            let stored = file.as_deref().and_then(crate::agy::Stored::load);
            crate::agy::resolve_selected(None, stored.as_ref()).map_err(|e| e.to_string())?
        } else {
            model.to_string()
        };
        let mut p = Agy::new(model);
        p.bin = self.agy_bin.clone();
        p.vision = task.needs.vision;
        p.web = task.needs.web;
        if p.bin.is_none() && crate::agy::binary().is_none() || p.bin.as_ref().is_some_and(|b| !b.is_file()) {
            return Err("找不到 Antigravity CLI（agy）".into());
        }
        if let Some(short) = p.capabilities().shortfall(&task.needs) {
            return Err(format!("Google 模型{short}"));
        }
        Ok(Arc::new(p))
    }

    /// Chinese replies of the other cloud engines follow the app's Taiwan-usage choice too.
    fn zh_tw(&self) -> bool {
        self.local.as_ref().is_some_and(|l| l.zh_tw)
    }

    /// Codex CLI on the author's sign-in: installed, able, signed in.
    async fn codex(&self, model: &str, task: &TaskSpec) -> Result<Arc<dyn LlmProvider>, String> {
        let bin = crate::codex::binary(self.codex_bin.as_deref()).ok_or("找不到 Codex CLI")?;
        let model = Some(model.to_string()).filter(|m| m != SELECTED);
        let mut p = crate::codex::Codex::new(bin.clone(), model);
        p.zh_tw = self.zh_tw();
        if let Some(short) = p.capabilities().shortfall(&task.needs) {
            return Err(format!("Codex {short}"));
        }
        if !crate::codex::signed_in(&bin).await {
            return Err("Codex 尚未登入".into());
        }
        Ok(Arc::new(p))
    }

    /// The author's own service: its URL from the shared settings, the key from the keychain.
    async fn keyed(&self, model: &str, task: &TaskSpec) -> Result<Arc<dyn LlmProvider>, String> {
        let shared = shared::installed().unwrap_or_default();
        let url = self.key_url.clone().or(shared.key_url).ok_or("還沒設定自備金鑰的服務網址")?;
        let url = crate::own_key::check_url(&url)?;
        let model = if model == SELECTED { self.key_model.clone().or(shared.key_model).ok_or("還沒選模型")? } else { model.to_string() };
        // a keychain read can wait on a password prompt: off the async threads
        let store = self.own_key.clone();
        let key = tokio::task::spawn_blocking(move || crate::own_key::read(&store)).await.ok().flatten();
        if key.is_none() && !crate::own_key::is_loopback(&url) {
            return Err("還沒有輸入自備金鑰".into());
        }
        let p = crate::own_key::provider(&url, &model, key, self.zh_tw());
        if let Some(short) = p.capabilities().shortfall(&task.needs) {
            return Err(format!("自備金鑰的模型{short}"));
        }
        Ok(Arc::new(p))
    }

    async fn local(&self, r: &str, task: &TaskSpec) -> Result<Arc<dyn LlmProvider>, String> {
        let la = self.local.as_ref().ok_or("沒有設定本機模型")?;
        if r == LOCAL_CURRENT && (la.external.is_some() || la.shared.is_none()) {
            return Ok(Arc::new(self.current_local().await?));
        }
        let layout = self.local_layout();
        let on_disk = |m: &crate::catalog::Model| layout.as_ref().is_some_and(|l| l.find_model(m).is_some());
        let m = if r == LOCAL_CURRENT {
            self.current_model(task)?
        } else {
            self.catalog.resolve_local(r, on_disk).ok_or_else(|| format!("模型目錄裡沒有本機模型「{r}」"))?
        };
        if m.uncensored && !la.include_uncensored {
            return Err("這個 App 不使用移除拒答的模型".into());
        }
        if task.needs.vision && !m.vision {
            return Err(format!("{} 不能看圖", m.name));
        }
        if let Some(c) = task.needs.context
            && m.context_or_default() < c
        {
            return Err(format!("{} 的上下文只有 {}", m.name, m.context_or_default()));
        }
        if let Some(ext) = &la.external {
            if let Some(serving) = &ext.model
                && serving != &m.id
            {
                return Err(format!("外部 llama-server 跑的是 {serving}，不是 {}", m.id));
            }
            let mut c = OpenAiCompatConfig::llama_server(ext.url.clone(), m.id.clone());
            c.vision = m.vision;
            c.context = m.context_or_default();
            c.zh_tw = la.zh_tw;
            return Ok(Arc::new(OpenAiCompat::new(c)));
        }
        // the shared server: files checked now when the folder is known, the model acquired
        // per request (without the folder this app can use a server another app started)
        let rt = la.shared.clone().ok_or("沒有設定本機 llama-server")?;
        if let Some(why) = layout.as_ref().and_then(|l| l.missing(m)) {
            return Err(why);
        }
        let vision = m.vision && layout.as_ref().is_none_or(|l| l.find_mmproj(m).is_some());
        Ok(Arc::new(SharedLocal {
            rt,
            model: m.clone(),
            vision,
            layout,
            priority: task.priority.unwrap_or_else(|| Priority::for_class(task.class)),
            zh_tw: la.zh_tw,
        }))
    }
}

#[async_trait]
impl ProviderFactory for StandardFactory {
    async fn make(&self, model: &ModelRef, task: &TaskSpec) -> Result<Arc<dyn LlmProvider>, String> {
        match model {
            ModelRef::Claude { model, via } => self.claude(model, *via, task).await,
            ModelRef::Local(r) => self.local(r, task).await,
            ModelRef::Mock(_) => Err("mock 只在測試裡使用".into()),
            ModelRef::Agy(m) => self.agy(m, task),
            ModelRef::Codex(m) => self.codex(m, task).await,
            ModelRef::Key(m) => self.keyed(m, task).await,
        }
    }

    /// Claude: the same checks as [`make`](ProviderFactory::make) (nothing is started).
    /// Local: the external server, or the model (for `local:current`, the shared default)
    /// is on disk with llama.cpp; nothing is started.
    async fn check(&self, model: &ModelRef, task: &TaskSpec) -> Result<(), String> {
        match model {
            ModelRef::Claude { model, via } => self.claude(model, *via, task).await.map(|_| ()),
            ModelRef::Local(r) => {
                let la = self.local.as_ref().ok_or("沒有設定本機模型")?;
                if r == LOCAL_CURRENT && (la.external.is_some() || la.shared.is_none()) {
                    return self.current_local().await.map(|_| ());
                }
                let layout = self.local_layout();
                let on_disk = |m: &crate::catalog::Model| layout.as_ref().is_some_and(|l| l.find_model(m).is_some());
                let m = if r == LOCAL_CURRENT {
                    self.current_model(task)?
                } else {
                    self.catalog.resolve_local(r, on_disk).ok_or_else(|| format!("模型目錄裡沒有本機模型「{r}」"))?
                };
                match (&la.external, &layout) {
                    (Some(ext), _) => match &ext.model {
                        Some(serving) if serving != &m.id => Err(format!("外部 llama-server 跑的是 {serving}，不是 {}", m.id)),
                        _ => Ok(()),
                    },
                    (None, l) if la.shared.is_some() => l.as_ref().and_then(|l| l.missing(m)).map_or(Ok(()), Err),
                    _ => Err("沒有設定本機 llama-server".into()),
                }
            }
            ModelRef::Mock(_) => Err("mock 只在測試裡使用".into()),
            ModelRef::Agy(m) => self.agy(m, task).map(|_| ()),
            ModelRef::Codex(m) => self.codex(m, task).await.map(|_| ()),
            ModelRef::Key(m) => self.keyed(m, task).await.map(|_| ()),
        }
    }
}

/// A quick connectivity probe for [`Router::set_online`]: can a TCP
/// connection be opened to `host:port` within `timeout`?
pub async fn probe_online(host_port: &str, timeout: std::time::Duration) -> bool {
    tokio::time::timeout(timeout, tokio::net::TcpStream::connect(host_port)).await.is_ok_and(|r| r.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockProvider;
    use crate::types::Capabilities;

    fn caps(vision: bool, web: bool, net: bool, context: u32) -> Capabilities {
        Capabilities { json: true, vision, web, streaming: true, context, needs_network: net }
    }

    fn mock(name: &str, c: Capabilities) -> Arc<dyn LlmProvider> {
        Arc::new(MockProvider::new(vec![format!("from {name}")]).named(name).with_capabilities(c))
    }

    const TASKS: &str = r#"
[task.card]
label = "整理成知識卡"
needs = { json = true }
default = "claude:sonnet"
fallback = "local:qwen"
offline = true

[task.crop]
needs = { vision = true, json = true }
default = "claude:sonnet"
fallback = "local:gemma"

[task.web]
label = "搜尋文獻"
needs = { web = true }
default = "claude:sonnet"
offline = false

[task.long]
needs = { context = 32000 }
default = "local:small"
effort = "low"
max_tokens = 9000
"#;

    fn router(f: MockFactory) -> Router<MockFactory> {
        Router::new(TaskTable::parse(TASKS).unwrap(), f)
    }

    #[tokio::test]
    async fn default_first_then_fallback_with_reasons() {
        let f = MockFactory::default()
            .with("claude:sonnet", mock("claude", caps(true, true, true, 1_000_000)))
            .with("local:qwen", mock("qwen", caps(false, false, false, 32768)));
        let r = router(f);
        let route = r.provider_for("card").await.unwrap();
        assert_eq!(route.provider.id(), "claude");
        assert!(!route.fallback_used);

        r.set_online(false);
        let route = r.provider_for("card").await.unwrap();
        assert_eq!(route.provider.id(), "qwen");
        assert!(route.fallback_used);
        assert_eq!(route.skipped, vec![Skip { model: "claude:sonnet".into(), reason: "離線".into() }]);
    }

    #[tokio::test]
    async fn offline_tasks_explain_themselves() {
        let f = MockFactory::default().with("claude:sonnet", mock("claude", caps(true, true, true, 1_000_000)));
        let r = router(f);
        r.set_online(false);
        let e = r.provider_for("web").await.unwrap_err();
        assert_eq!(e, RouteError::NeedsNetwork { task: "web".into(), label: "搜尋文獻".into() });
        assert!(e.to_string().contains("需要網路"));
        assert!(matches!(r.provider_for("nope").await, Err(RouteError::UnknownTask(_))));
    }

    #[tokio::test]
    async fn needs_are_checked_against_capabilities() {
        // Only a text-only Claude (like the subscription) and a vision-less local model.
        let f = MockFactory::default()
            .with("claude:sonnet", mock("sub", caps(false, false, true, 1_000_000)))
            .with("local:gemma", mock("gemma", caps(false, false, false, 32768)));
        let r = router(f);
        let e = r.provider_for("crop").await.unwrap_err();
        let msg = e.to_string();
        assert!(msg.contains("claude:sonnet（不支援看圖）") && msg.contains("local:gemma（不支援看圖）"), "{msg}");

        let f = MockFactory::default().with("local:small", mock("small", caps(false, false, false, 16384)));
        let e = router(f).provider_for("long").await.unwrap_err();
        assert!(e.to_string().contains("32000"), "{e}");
    }

    #[tokio::test]
    async fn overrides_come_first_and_can_be_cleared() {
        let f = MockFactory::default()
            .with("claude:sonnet", mock("claude", caps(true, true, true, 1_000_000)))
            .with("claude:haiku", mock("haiku", caps(true, true, true, 1_000_000)))
            .with("local:qwen", mock("qwen", caps(false, false, false, 32768)));
        let r = router(f);
        r.set_override("card", Some("claude:haiku")).unwrap();
        assert_eq!(r.candidates("card"), vec!["claude:haiku", "claude:sonnet", "local:qwen"]);
        assert_eq!(r.provider_for("card").await.unwrap().provider.id(), "haiku");
        assert!(r.set_override("card", Some("bogus")).is_err());
        assert!(r.set_override("missing", Some("claude:haiku")).is_err());
        r.set_override("card", None).unwrap();
        assert_eq!(r.provider_for("card").await.unwrap().provider.id(), "claude");
    }

    #[tokio::test]
    async fn route_applies_task_effort_and_max_tokens() {
        let f = MockFactory::default().with("local:small", mock("small", caps(false, false, false, 65536)));
        let route = router(f).provider_for("long").await.unwrap();
        let req = route.apply(LlmRequest::prompt("s", "u"));
        assert_eq!(req.effort.as_deref(), Some("low"));
        assert_eq!(req.max_tokens, 9000);
        assert_eq!(route.provider.complete(&req).await.unwrap(), "from small");
        let own = route.apply(LlmRequest::prompt("s", "u").effort("high").max_tokens(100));
        assert_eq!((own.effort.as_deref(), own.max_tokens), (Some("high"), 100));
    }

    #[test]
    fn model_refs_round_trip() {
        for s in ["claude:sonnet", "claude-api:claude-opus-5-5", "claude-code:haiku", "local:gemma-4-12b", "mock:x", "agy:some-model"] {
            assert_eq!(ModelRef::parse(s).unwrap().to_string(), s);
        }
        assert_eq!(ModelRef::parse("claude-subscription:haiku").unwrap().to_string(), "claude-code:haiku");
        assert!(ModelRef::parse("sonnet").is_err() && ModelRef::parse("gpt:4").is_err() && ModelRef::parse("local:").is_err());
    }

    #[test]
    fn bundled_tasks_cover_the_design_and_parse() {
        let t = TaskTable::bundled();
        for id in ["kb-summarize-card", "sc-slide-content", "sc-crop-modules", "research-web", "pc-compose-paragraph", "kb-extract-terms", "reader-chat"] {
            assert!(t.task.contains_key(id), "{id}");
        }
        assert_eq!(t.task["research-web"].offline, Some(false));
        assert!(t.task["sc-crop-modules"].needs.vision);
        // Every local ref in the sample names a catalog brain.
        let cat = Catalog::bundled();
        for (id, spec) in &t.task {
            for r in [Some(&spec.default), spec.fallback.as_ref()].into_iter().flatten() {
                match ModelRef::parse(r).unwrap() {
                    ModelRef::Local(m) => assert!(m == LOCAL_CURRENT || cat.resolve_local(&m, |_| false).is_some(), "{id}: {r}"),
                    ModelRef::Claude { model, .. } => assert!(cat.cloud_model(&model).is_some(), "{id}: {r}"),
                    ModelRef::Agy(m) => assert!(!m.trim().is_empty() && spec.agy, "{id}: {r}"),
                    ModelRef::Mock(_) => panic!("no mocks in the sample"),
                    ModelRef::Codex(_) | ModelRef::Key(_) => panic!("the sample names no personal engine"),
                }
            }
        }
    }

    #[test]
    fn user_file_overrides_and_adds() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("tasks.toml");
        std::fs::write(&p, "[override]\nkb-summarize-card = \"claude:haiku\"\n\n[task.my-task]\ndefault = \"local:qwen3.5-4b-q8\"\n").unwrap();
        let t = TaskTable::load(TaskTable::bundled(), Some(&p)).unwrap();
        assert_eq!(t.overrides["kb-summarize-card"], "claude:haiku");
        assert!(t.task.contains_key("my-task") && t.task.contains_key("research-web"));
        std::fs::write(&p, "[override]\nx = \"nonsense\"\n").unwrap();
        assert!(TaskTable::load(TaskTable::bundled(), Some(&p)).is_err(), "broken user file is reported");
        assert!(TaskTable::load(TaskTable::bundled(), Some(&dir.path().join("none.toml"))).is_ok());
    }

    // ── StandardFactory (no network: fake CLI, mock HTTP, temp folders) ──

    fn spec(needs: Needs) -> TaskSpec {
        TaskSpec { label: None, needs, default: "claude:sonnet".into(), fallback: None, offline: None, effort: None, max_tokens: None, class: None, priority: None, agy: false, image: false, purpose: None }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn standard_factory_prefers_a_signed_in_subscription() {
        let dir = tempfile::tempdir().unwrap();
        let bin = crate::claude_code::fake::write(dir.path());
        let cli = Cli { bin: Some(bin), config_dir: Some(dir.path().join("ellrin")) };
        let mut f = StandardFactory::new(Catalog::bundled());
        f.subscription = Some(SubscriptionAccess { cli: cli.clone(), cache: Arc::new(Cache::default()), allow_web: false, temp_prefix: "test".into() });
        f.api = Some(ApiAccess { base_url: "http://127.0.0.1:9".into(), api_key: "test-key".into(), fallbacks: true });
        let sonnet = ModelRef::parse("claude:sonnet").unwrap();

        // Not signed in yet: the API key is used.
        let p = f.make(&sonnet, &spec(Needs::default())).await.unwrap();
        assert_eq!(p.id(), "claude:claude-sonnet-5-5");

        crate::claude_code::fake::sign_in(&dir.path().join("ellrin"), "ellrin@example.com");
        f.subscription.as_mut().unwrap().cache = Arc::new(Cache::default());
        let p = f.make(&sonnet, &spec(Needs::default())).await.unwrap();
        assert_eq!(p.id(), "claude-subscription:claude-sonnet-5-5");
        // Vision too: the subscription reads the images from its folder (Read only).
        let p = f.make(&sonnet, &spec(Needs { vision: true, ..Default::default() })).await.unwrap();
        assert_eq!(p.id(), "claude-subscription:claude-sonnet-5-5");
        let only = ModelRef::parse("claude-code:sonnet").unwrap();
        assert!(f.make(&only, &spec(Needs { vision: true, ..Default::default() })).await.unwrap().capabilities().vision);
        f.api = None;
        f.subscription = None;
        let e = f.make(&sonnet, &spec(Needs::default())).await.err().unwrap();
        assert!(e.contains("訂閱") && e.contains("API key"), "{e}");
        assert!(f.make(&ModelRef::parse("claude:gpt").unwrap(), &spec(Needs::default())).await.err().unwrap().contains("gpt"));
    }

    #[tokio::test]
    async fn standard_factory_local_reasons_and_external_server() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = StandardFactory::new(Catalog::bundled());
        let q = ModelRef::parse("local:qwen3.5-9b-q8").unwrap();
        assert!(f.make(&q, &spec(Needs::default())).await.err().unwrap().contains("本機"));

        f.local = Some(LocalAccess {
            home: Some(dir.path().to_path_buf()),
            external: None,
            shared: Some(SharedRuntime::new("t", dir.path().join("reg"), Default::default())),
            zh_tw: true,
            include_uncensored: false,
            ..Default::default()
        });
        let e = f.make(&q, &spec(Needs::default())).await.err().unwrap();
        assert!(e.contains("llama.cpp"), "nothing downloaded: {e}");
        let e = f.make(&ModelRef::parse("local:gemma-4-12b-abl-q4").unwrap(), &spec(Needs::default())).await.err().unwrap();
        assert!(e.contains("移除拒答"), "{e}");
        let e = f.make(&ModelRef::parse("local:qwen3.8-27b-q4").unwrap(), &spec(Needs { context: Some(32000), ..Default::default() })).await.err().unwrap();
        assert!(e.contains("16384"), "{e}");

        // An external llama-server: no files needed, the catalog supplies capabilities.
        f.local.as_mut().unwrap().external = Some(ExternalServer { url: "http://127.0.0.1:9/v1".into(), model: Some("qwen3.5-9b-q8".into()) });
        let p = f.make(&q, &spec(Needs { vision: true, ..Default::default() })).await.unwrap();
        assert_eq!(p.id(), "llama-server:qwen3.5-9b-q8");
        assert!(p.capabilities().vision && !p.capabilities().needs_network);
        let e = f.make(&ModelRef::parse("local:gemma-4-12b-q8").unwrap(), &spec(Needs::default())).await.err().unwrap();
        assert!(e.contains("外部"), "{e}");
    }

    #[tokio::test]
    async fn bundled_tasks_route_with_a_standard_factory() {
        let _g = crate::shared::TEST_GLOBAL.lock().await;
        let mut f = StandardFactory::new(Catalog::bundled());
        // Provider selection only. An inert file prevents host CLI discovery.
        let placeholder = tempfile::NamedTempFile::new().unwrap();
        f.agy_bin = Some(placeholder.path().to_owned());
        f.prefer_subscription = false;
        f.api = Some(ApiAccess { base_url: "http://127.0.0.1:9".into(), api_key: "k".into(), fallbacks: true });
        f.local = Some(LocalAccess {
            home: None,
            external: Some(ExternalServer { url: "http://127.0.0.1:9/v1".into(), model: None }),
            zh_tw: false,
            include_uncensored: false,
            ..Default::default()
        });
        let r = Router::new(TaskTable::bundled(), f);
        assert_eq!(r.provider_for("sc-crop-modules").await.unwrap().provider.id(), "claude:claude-opus-5-5");
        assert_eq!(r.provider_for("kb-summarize-card").await.unwrap().provider.id(), "agy:gemini-4-hydrogen-low");
        r.set_online(false);
        let route = r.provider_for("sc-slide-content").await.unwrap();
        assert_eq!(route.provider.id(), "llama-server:local");
        assert!(route.fallback_used);
        assert!(matches!(r.provider_for("research-web").await, Err(RouteError::NeedsNetwork { .. })));
        let jl = r.provider_for("jl-realtime").await.unwrap();
        assert_eq!(jl.effort.as_deref(), Some("low"));
    }

    #[test]
    fn a_model_named_in_the_settings_is_the_only_candidate() {
        let t = TaskTable::parse("[task.w]\ndefault = \"claude:opus\"\nfallback = \"local:current\"\nclass = \"create\"\nagy = true\n").unwrap();
        let spec = &t.task["w"];
        let mut s = EngineSettings::default();
        // nothing named: the task's own order
        assert_eq!(plan("w", spec, None, &RouteOptions::default(), Some(&s)).candidates.first().map(String::as_str), Some("claude:opus"));
        s.models.insert("w".into(), "agy:m-1".into());
        let p = plan("w", spec, None, &RouteOptions::default(), Some(&s));
        assert_eq!(p.candidates, vec!["agy:m-1".to_string()], "that model only: no fallback to another one");
        assert!(p.others.is_empty());
        // one call may still name its own
        assert_eq!(plan("w", spec, None, &RouteOptions::only("claude:haiku"), Some(&s)).candidates, vec!["claude:haiku".to_string()]);
        // another task is untouched
        assert_eq!(plan("other", spec, None, &RouteOptions::default(), Some(&s)).candidates.first().map(String::as_str), Some("claude:opus"));
        // shared `[tiers]` resolves `tier:<name>` live on every call; per-task `[overrides]` wins;
        // legacy `[purpose]` no longer hijacks tier routing.
        let t2 = TaskTable::parse("[task.a]\ndefault = \"tier:balanced\"\nagy = true\n[task.b]\ndefault = \"tier:deep\"\nagy = true\n[task.c]\ndefault = \"claude:haiku\"\nclass = \"ask\"\n").unwrap();
        assert_eq!((t2.task["a"].tier_id(), t2.task["b"].tier_id(), t2.task["c"].tier_id()), (Some("balanced"), Some("deep"), None));
        let mut s2 = EngineSettings::default();
        s2.purposes.insert("write".into(), "claude:fable".into());
        assert_ne!(plan("a", &t2.task["a"], None, &RouteOptions::default(), Some(&s2)).candidates.first().map(String::as_str), Some("claude:fable"), "legacy purpose does not hijack tier routing");
        s2.tiers.insert("balanced".into(), "agy:custom-balanced".into());
        s2.tiers.insert("deep".into(), "claude:opus".into());
        assert_eq!(plan("a", &t2.task["a"], None, &RouteOptions::default(), Some(&s2)).candidates.first().map(String::as_str), Some("agy:custom-balanced"));
        assert_eq!(plan("b", &t2.task["b"], None, &RouteOptions::default(), Some(&s2)).candidates.first().map(String::as_str), Some("claude:opus"));
        assert_eq!(plan("c", &t2.task["c"], None, &RouteOptions::default(), Some(&s2)).candidates.first().map(String::as_str), Some("claude:haiku"), "non-tier task untouched");
        s2.models.insert("a".into(), "claude:haiku".into());
        assert_eq!(plan("a", &t2.task["a"], None, &RouteOptions::default(), Some(&s2)).candidates, vec!["claude:haiku".to_string()], "the step's own override wins over [tiers]");
    }

    #[tokio::test]
    async fn agy_refs_only_for_a_task_that_opts_in() {
        let t = TaskTable::parse(
            "[task.plain]\ndefault = \"claude:sonnet\"\n[task.rewrite]\ndefault = \"claude:sonnet\"\nagy = true\n",
        )
        .unwrap();
        let f = MockFactory::default().with("claude:sonnet", mock("claude", caps(true, true, true, 1_000_000))).with("agy:m-1", mock("agy", caps(false, false, true, 128_000)));
        let r = Router::new(t, f).with_settings(EngineSettings::default());
        // by override, strict or not, and by saved override: refused with a one-line message
        for o in [RouteOptions::only("agy:m-1"), RouteOptions::prefer("agy:m-1")] {
            let e = r.provider_for_with("plain", &o).await.unwrap_err();
            assert_eq!(e, RouteError::AgyNotAllowed { task: "plain".into(), label: "plain".into() });
            assert_eq!(e.to_string(), "「plain」不能使用 Google 模型");
        }
        assert!(r.set_override("plain", Some("agy:m-1")).is_err());
        // the opted-in task takes it, and falls back to its own default otherwise
        assert_eq!(r.provider_for_with("rewrite", &RouteOptions::only("agy:m-1")).await.unwrap().provider.id(), "agy");
        assert_eq!(r.provider_for("rewrite").await.unwrap().provider.id(), "claude", "no request, no agy");
        // a task file that names it without the key does not load
        assert!(TaskTable::parse("[task.x]\ndefault = \"agy:m-1\"\n").is_err());
        assert!(TaskTable::parse("[task.x]\ndefault = \"agy:m-1\"\nagy = true\n").is_ok());
        // the real factory refuses too
        let f = StandardFactory::new(Catalog::bundled());
        let mut sp = spec(Needs::default());
        assert!(f.make(&ModelRef::parse("agy:m-1").unwrap(), &sp).await.err().unwrap().contains("Google"));
        sp.agy = true;
        let mut f = f;
        f.agy_bin = Some("/nonexistent/agy".into());
        assert!(f.make(&ModelRef::parse("agy:m-1").unwrap(), &sp).await.err().unwrap().contains("agy"));
    }

    // ── per-call choices, app-level refs ──

    #[tokio::test]
    async fn per_call_choices_are_strict_or_preferred_without_touching_overrides() {
        let f = MockFactory::default()
            .with("claude:sonnet", mock("claude", caps(true, true, true, 1_000_000)))
            .with("claude:haiku", mock("haiku", caps(true, true, true, 1_000_000)))
            .with("local:qwen", mock("qwen", caps(false, false, false, 32768)));
        let r = router(f);
        r.set_override("card", Some("claude:haiku")).unwrap();

        // Strict: that engine, or why not — never the task's own order.
        let route = r.provider_for_with("card", &RouteOptions::only("local:qwen")).await.unwrap();
        assert_eq!((route.provider.id().as_str(), route.fallback_used), ("qwen", false));
        let e = r.provider_for_with("card", &RouteOptions::only("local:gemma")).await.unwrap_err();
        assert!(matches!(&e, RouteError::Unavailable { skipped, .. } if skipped.len() == 1), "{e:?}");
        assert_eq!(e.reason(), "沒有設定");
        let e = r.provider_for_with("crop", &RouteOptions::only("local:qwen")).await.unwrap_err();
        assert!(e.reason().contains("看圖"), "{e}");
        assert_eq!(r.candidates_with("card", &RouteOptions::only("local:qwen")), vec!["local:qwen"]);

        // Preferred: the call's pick first, then override, default, fallback.
        let opts = RouteOptions::prefer("local:gemma");
        assert_eq!(r.candidates_with("card", &opts), vec!["local:gemma", "claude:haiku", "claude:sonnet", "local:qwen"]);
        let route = r.provider_for_with("card", &opts).await.unwrap();
        assert_eq!(route.provider.id(), "haiku");
        assert!(route.fallback_used);

        // The saved override is untouched; strict cloud choices offline say so.
        assert_eq!(r.override_for("card").as_deref(), Some("claude:haiku"));
        r.set_online(false);
        assert!(matches!(r.provider_for_with("card", &RouteOptions::only("claude:sonnet")).await, Err(RouteError::NeedsNetwork { .. })));
        assert_eq!(r.provider_for_with("card", &RouteOptions::default()).await.unwrap().provider.id(), "qwen");
    }

    #[tokio::test]
    async fn shared_factories_work_through_arc_and_references() {
        let f = Arc::new(MockFactory::default().with("claude:sonnet", mock("claude", caps(true, true, true, 1_000_000))));
        let r = Router::new(TaskTable::parse(TASKS).unwrap(), f.clone());
        assert_eq!(r.provider_for("web").await.unwrap().provider.id(), "claude");
        let by_ref = Router::new(TaskTable::parse(TASKS).unwrap(), &*f);
        assert_eq!(by_ref.provider_for("web").await.unwrap().provider.id(), "claude");
        let dynamic: Arc<dyn ProviderFactory> = f;
        assert!(Router::new(TaskTable::parse(TASKS).unwrap(), dynamic).provider_for("web").await.is_ok());
    }

    #[tokio::test]
    async fn claude_selected_follows_the_settings_pick() {
        let mut f = StandardFactory::new(Catalog::bundled());
        f.prefer_subscription = false;
        f.api = Some(ApiAccess { base_url: "http://127.0.0.1:9".into(), api_key: "test-key".into(), fallbacks: true });
        let sel = ModelRef::parse("claude-api:selected").unwrap();
        let p = f.make(&sel, &spec(Needs::default())).await.unwrap();
        assert_eq!(p.id(), format!("claude:{}", Catalog::bundled().cloud.default), "unset: the catalog default");
        f.selected_claude = Some("haiku".into());
        assert_eq!(f.make(&sel, &spec(Needs::default())).await.unwrap().id(), "claude:claude-haiku-5-5", "aliases resolve");
        // A model the catalog does not list yet (picked in settings) is used as is.
        f.selected_claude = Some("claude-next-test".into());
        let p = f.make(&sel, &spec(Needs::default())).await.unwrap();
        assert_eq!(p.id(), "claude:claude-next-test");
        assert_eq!(p.capabilities().context, 200_000);
        // A full id the catalog lacks (a model from the API listing) routes as is, aliases still resolve.
        let p = f.make(&ModelRef::parse("claude:claude-next-test").unwrap(), &spec(Needs::default())).await.unwrap();
        assert_eq!((p.id().as_str(), p.capabilities().context), ("claude:claude-next-test", 200_000));
        assert_eq!(f.make(&ModelRef::parse("claude:haiku").unwrap(), &spec(Needs::default())).await.unwrap().id(), "claude:claude-haiku-5-5");
        // Other names (a typo of an alias) still have to be in the catalog.
        assert!(f.make(&ModelRef::parse("claude:sonet").unwrap(), &spec(Needs::default())).await.is_err());
    }

    #[tokio::test]
    async fn local_current_is_the_external_server_or_the_shared_default() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = StandardFactory::new(Catalog::bundled());
        let cur = ModelRef::parse("local:current").unwrap();
        f.local = Some(LocalAccess { zh_tw: true, ..Default::default() });
        assert!(f.make(&cur, &spec(Needs::default())).await.err().unwrap().contains("沒有連接本機模型"));

        // An external server with a name the catalog does not know (Ollama, LM Studio).
        f.local.as_mut().unwrap().external = Some(ExternalServer { url: "http://127.0.0.1:9/v1".into(), model: Some("my-model:7b".into()) });
        let p = f.make(&cur, &spec(Needs::default())).await.unwrap();
        assert_eq!(p.id(), "llama-server:my-model:7b");
        assert!(!p.capabilities().vision);
        // No name: "local". A catalog name: the catalog's capabilities.
        f.local.as_mut().unwrap().external = Some(ExternalServer { url: "http://127.0.0.1:9/v1".into(), model: None });
        assert_eq!(f.current_local().await.unwrap().id(), "llama-server:local");
        f.local.as_mut().unwrap().external = Some(ExternalServer { url: "http://127.0.0.1:9/v1".into(), model: Some("qwen3.5-9b-q8".into()) });
        assert!(f.current_local().await.unwrap().capabilities().vision);
        assert!(f.current_local().await.unwrap().config().zh_tw);

        // No external server: the shared default model, acquired per request (nothing starts here).
        let home = dir.path();
        let la = f.local.as_mut().unwrap();
        la.external = None;
        la.home = Some(home.to_path_buf());
        la.shared = Some(SharedRuntime::new("t", home.join("reg"), Default::default()));
        assert!(f.make(&cur, &spec(Needs::default())).await.err().unwrap().contains("還沒選"), "no model chosen");
        f.local.as_mut().unwrap().default_model = Some("gemma-4-12b-q8".into());
        let e = f.make(&cur, &spec(Needs::default())).await.err().unwrap();
        assert!(e.contains("llama.cpp"), "nothing on disk: {e}");
        let m = Catalog::bundled().get("gemma-4-12b-q8").unwrap().clone();
        for p in [home.join("runtimes/llama.cpp/llama-server"), home.join("gguf").join(&m.repo).join(&m.file_suffix)] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        assert!(f.check(&cur, &spec(Needs::default())).await.is_ok());
        let p = f.make(&cur, &spec(Needs::default())).await.unwrap();
        assert_eq!(p.id(), "llama-server:gemma-4-12b-q8");
        assert_eq!(p.capabilities().context, m.context_or_default());
        assert!(!p.capabilities().vision, "no projector on disk");
        assert!(!home.join("reg").join(crate::shared_runtime::REGISTRY).exists(), "routing starts and registers nothing");
        let e = f.make(&cur, &spec(Needs { vision: true, ..Default::default() })).await.err().unwrap();
        assert!(e.contains("不能看圖"), "{e}");
    }

    #[tokio::test]
    async fn an_app_layout_replaces_the_shared_folder() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let cat = Catalog::bundled();
        let m = cat.get("qwen3.5-9b-q8").unwrap().clone();
        let mut f = StandardFactory::new(cat);
        f.local = Some(LocalAccess {
            home: Some(data.join("unused")),
            layout: Some(Layout::new(data.join("models"), data.join("llama.cpp"))),
            shared: Some(SharedRuntime::new("t", data.join("reg"), Default::default())),
            ..Default::default()
        });
        assert_eq!(f.local_layout().unwrap().gguf, data.join("models"));
        let e = f.make(&ModelRef::parse("local:qwen3.5-9b-q8").unwrap(), &spec(Needs::default())).await.err().unwrap();
        assert!(e.contains(&data.join("llama.cpp").display().to_string()), "{e}");
        std::fs::create_dir_all(data.join("llama.cpp")).unwrap();
        std::fs::write(data.join("llama.cpp/llama-server"), "").unwrap();
        let e = f.make(&ModelRef::parse("local:qwen3.5-9b-q8").unwrap(), &spec(Needs::default())).await.err().unwrap();
        assert!(e.contains("hf download") && e.contains(&data.join("models").join(&m.repo).display().to_string()), "{e}");
    }

    #[tokio::test]
    async fn tier_refs_resolve_in_task_table_and_enforce_agy_opt_in() {
        // Default, fallback, and overrides all resolve to concrete refs.
        let t = TaskTable::parse(
            r#"
[task.write]
agy = true
default = "tier:balanced"
fallback = "tier:fallback-balanced"

[task.plain]
default = "tier:fallback-fast"

[override]
write = "tier:strong"
"#,
        )
        .unwrap();
        // Tier refs stay symbolic in TaskTable so live `[tiers]` updates in engine.toml take
        // effect on every subsequent call, while `plan()` resolves them against active tiers.
        assert_eq!(t.task["write"].default, "tier:balanced");
        assert_eq!(t.task["write"].fallback.as_deref(), Some("tier:fallback-balanced"));
        assert_eq!(t.task["plain"].default, "tier:fallback-fast");
        assert_eq!(t.overrides["write"], "tier:strong");
        assert_eq!(
            plan("write", &t.task["write"], None, &RouteOptions::default(), Some(&EngineSettings::default())).candidates,
            vec!["agy:gemini-4-hydrogen-medium".to_string(), "claude:sonnet".to_string()]
        );
        assert_eq!(
            plan("plain", &t.task["plain"], None, &RouteOptions::default(), Some(&EngineSettings::default())).candidates,
            vec!["claude:haiku".to_string()]
        );

        // A tier that resolves to agy:* is refused when agy = false.
        let err = TaskTable::parse("[task.no_agy]\ndefault = \"tier:balanced\"\n").unwrap_err();
        assert!(err.contains("Google 模型"), "{err}");

        // Unknown tier is rejected cleanly.
        let err = TaskTable::parse("[task.bad]\nagy = true\ndefault = \"tier:nonexistent\"\n").unwrap_err();
        assert!(err.contains("不認得的模型分級"), "{err}");

        // ModelRef::parse and TaskSpec::takes understand tier:* directly.
        assert_eq!(ModelRef::parse("tier:deep").unwrap(), ModelRef::Agy("gemini-4-neon-medium".into()));
        assert!(t.task["write"].takes("tier:balanced"));
        assert!(!t.task["plain"].takes("tier:balanced"));
        assert!(t.task["plain"].takes("tier:fallback-balanced"));

        // Per-call RouteOptions::only("tier:...") and Router::set_override resolve and enforce agy.
        let f = MockFactory::default()
            .with("agy:gemini-4-hydrogen-low", mock("agy-fast", caps(false, false, true, 128_000)))
            .with("claude:haiku", mock("haiku", caps(true, true, true, 200_000)));
        let r = Router::new(t, f).with_settings(EngineSettings::default());
        assert_eq!(r.provider_for_with("write", &RouteOptions::only("tier:fast")).await.unwrap().provider.id(), "agy-fast");
        assert!(matches!(
            r.provider_for_with("plain", &RouteOptions::only("tier:fast")).await,
            Err(RouteError::AgyNotAllowed { .. })
        ));
        assert!(r.set_override("plain", Some("tier:fast")).is_err());
        r.set_override("write", Some("tier:fast")).unwrap();
        assert_eq!(r.override_for("write").as_deref(), Some("agy:gemini-4-hydrogen-low"));
    }

    // ── codex and the own key ───────────────────────────

    const PERSONAL: &str = r#"
[task.plain]
default = "claude:haiku"
fallback = "local:current"

[task.tiered]
agy = true
default = "tier:balanced"
fallback = "tier:fallback-balanced"
class = "create"

[task.web]
default = "claude:sonnet"
needs = { web = true }

[task.draw]
default = "tier:balanced"
image = true

[task.private]
default = "local:current"
"#;

    /// What `PUT { main }` leaves in the shared settings.
    fn everything_on(main: &str) -> EngineSettings {
        let tiers: BTreeMap<String, String> = crate::shared::ALL_TIER_KEYS.iter().map(|t| (t.to_string(), format!("{main}:selected"))).collect();
        EngineSettings::default().with_tiers(&tiers)
    }

    fn candidates(task: &str, s: &EngineSettings, opts: &RouteOptions) -> Vec<String> {
        let t = TaskTable::parse(PERSONAL).unwrap();
        plan(task, &t.task[task], None, opts, Some(s)).candidates
    }

    #[test]
    fn a_built_in_tier_goes_on_to_claude_and_a_chosen_one_does_not() {
        let t = TaskTable::parse("[task.chat]\nagy = true\nclass = \"ask\"\ndefault = \"tier:balanced\"\nfallback = \"local:current\"\n[task.draw]\nagy = true\nimage = true\ndefault = \"tier:balanced\"\n").unwrap();
        let go = |id: &str, s: Option<&EngineSettings>| plan(id, &t.task[id], None, &RouteOptions::default(), s).candidates;
        for s in [None, Some(&EngineSettings::default())] {
            let c = go("chat", s);
            assert!(c[0].starts_with("agy:"), "{c:?}");
            assert_eq!(c[1..], ["claude:sonnet".to_string(), "local:current".into()]);
        }
        let picked = EngineSettings { claude_model: Some("opus".into()), ..Default::default() };
        assert_eq!(go("chat", Some(&picked))[1], "claude:opus", "the Claude model he picked answers");
        assert_eq!((claude_for_tier("fast", &picked), claude_for_tier("deep", &picked)), ("claude:haiku".into(), "claude:opus".into()));
        let mine = EngineSettings::default().with_tiers(&BTreeMap::from([("balanced".to_string(), "agy:mine".to_string())]));
        assert_eq!(go("chat", Some(&mine)), ["agy:mine", "local:current"], "the user's own tier stays as chosen");
        assert!(!go("draw", None).iter().any(|r| r.starts_with("claude")), "only Antigravity draws");
    }

    #[test]
    fn codex_and_key_refs_are_cloud_and_selected_follows_the_settings() {
        for r in ["codex:m-1", "codex:selected", "key:m-2", "key:selected"] {
            let m = ModelRef::parse(r).unwrap();
            assert_eq!(m.to_string(), r);
            assert!(m.needs_network(), "{r}");
            assert_eq!(EngineKind::of(r), EngineKind::Claude, "a cloud ref: {r}");
            assert!(crate::shared::is_model_ref(r));
        }
        let s = everything_on("codex").with_codex_and_key(Some("m-1"), Some("https://x.test/v1"), Some("m-2"));
        assert_eq!(rewrite("codex:selected", &s, None), "codex:m-1");
        assert_eq!(rewrite("key:selected", &s, None), "key:m-2");
        assert_eq!(rewrite("codex:selected", &EngineSettings::default(), None), "codex:selected");
        assert_eq!(crate::shared::Alternative::new(EngineKind::Claude, "codex:selected").label, "改用 Codex");
    }

    #[test]
    fn a_main_engine_runs_the_steps_that_name_claude_too_and_leaves_private_and_picture_steps() {
        for main in ["codex", "key"] {
            let s = everything_on(main);
            let me = format!("{main}:selected");
            assert_eq!(s.main_engine(), Some(main));
            let auto = RouteOptions::default();
            assert_eq!(candidates("tiered", &s, &auto), [me.clone(), "local:current".into()]);
            assert_eq!(candidates("plain", &s, &auto), [me.clone(), "claude:haiku".into(), "local:current".into()]);
            assert_eq!(candidates("web", &s, &auto), [me.clone(), "claude:sonnet".into()]);
            assert_eq!(candidates("private", &s, &auto), ["local:current"], "a local-only step stays local");
            assert!(candidates("draw", &s, &auto)[0].starts_with("agy:"), "pictures stay with Antigravity");
            assert_eq!(candidates("plain", &s, &RouteOptions::only("claude:haiku")), ["claude:haiku"], "a named model: no other");
        }
        let mut mixed = everything_on("codex");
        mixed.tiers.insert("deep".into(), "claude:opus".into());
        assert_eq!(mixed.main_engine(), None);
        assert_eq!(candidates("plain", &mixed, &RouteOptions::default()), ["claude:haiku", "local:current"]);
    }

    /// Built as the apps' `llm.rs` build it (L-Reader, L-Echo): `StandardFactory::new`, their
    /// Claude and local parts, and nothing about codex or the key.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_apps_factory_serves_codex_and_the_key_without_changes() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("codex");
        std::fs::write(&bin, "#!/bin/sh\ntrue\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut f = StandardFactory::new(Catalog::bundled());
        f.subscription = Some(SubscriptionAccess { cli: Cli { bin: Some(d.path().join("no-claude")), config_dir: None }, cache: Arc::new(Cache::default()), allow_web: true, temp_prefix: "t".into() });
        f.local = Some(LocalAccess::default());
        f.codex_bin = Some(bin);
        f.own_key.use_keychain = false;
        f.own_key.app_dir = Some(d.path().join("keys"));
        let s = everything_on("codex");
        let r = Router::new(TaskTable::parse(PERSONAL).unwrap(), f).with_settings(s);
        let route = r.provider_for("tiered").await.unwrap();
        assert_eq!((route.model.to_string().as_str(), route.provider.id().as_str()), ("codex:selected", "codex:default"));
        // no web search: the reason in Chinese, then Claude's own
        let e = r.provider_for("web").await.unwrap_err().to_string();
        assert!(e.contains("Codex 不支援網路搜尋") && e.contains("找不到 Claude Code"), "{e}");

        let mut f = r.factory;
        let task = TaskTable::parse(PERSONAL).unwrap().task["plain"].clone();
        let key = |m: &str| ModelRef::Key(m.into());
        assert_eq!(f.make(&key("m-1"), &task).await.err().unwrap(), "還沒設定自備金鑰的服務網址");
        f.key_url = Some("https://x.test/v1".into());
        assert_eq!(f.make(&key("selected"), &task).await.err().unwrap(), "還沒選模型");
        assert_eq!(f.make(&key("m-1"), &task).await.err().unwrap(), "還沒有輸入自備金鑰");
        f.own_key.save("sk-test-000", &lore_secrets::Account::Single).unwrap();
        assert_eq!(f.make(&key("m-1"), &task).await.unwrap().id(), "key:m-1");
        // a server on this machine may need no key
        f.own_key.save("", &lore_secrets::Account::Single).unwrap();
        f.key_url = Some("http://127.0.0.1:9/v1".into());
        assert!(f.make(&key("m-1"), &task).await.is_ok());
    }
}
