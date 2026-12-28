//! Connecting an engine from any app: the `codex` and `key` parts of the GET body, "one press
//! makes everything run on this engine" (`main`), saving a key (`POST /api/engines/key`) and
//! opening a CLI's sign-in (`POST /api/engines/login`).

use crate::Engines;
use lore_llm::router::{ClaudeVia, LOCAL_CURRENT, SELECTED};
use lore_llm::secrets::Account;
use lore_llm::shared::{self, EngineSettings};
use lore_llm::{agy, claude_code, codex, claude_models, model_tiers, own_key};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;

/// Opens a shell line in a terminal window: `(engine, line)` (replaced in tests).
pub type Terminal = Arc<dyn Fn(&str, &str) -> Result<(), String> + Send + Sync>;

/// A failed `POST`: the message, and the install command when the CLI is missing.
pub struct Refused {
    pub error: String,
    pub install: Option<&'static str>,
}

impl From<String> for Refused {
    fn from(error: String) -> Refused {
        Refused { error, install: None }
    }
}

impl From<&str> for Refused {
    fn from(error: &str) -> Refused {
        error.to_string().into()
    }
}

/// The main engines `PUT { main }` takes (besides `auto`).
const MAINS: [&str; 5] = ["claude", "agy", "codex", "key", "local"];

/// One line, without the key.
fn scrub(message: &str, key: &str) -> String {
    let line = message.lines().next().unwrap_or("");
    if key.is_empty() { line.to_string() } else { line.replace(key, "•••") }
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// macOS: a `.command` file in the cache folder, opened in the terminal.
pub fn os_terminal(engine: &str, line: &str) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("這台電腦要自己打指令".into());
    }
    let dir = lore_home::ports::cache_dir().ok_or("沒有可存放的快取資料夾")?;
    let file = dir.join(format!("login-{engine}.command"));
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&file, format!("#!/bin/sh\n{line}\n"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    };
    write().map_err(|e| format!("無法準備登入指令：{e}"))?;
    let mut child = std::process::Command::new("open").arg(&file).stdin(std::process::Stdio::null()).spawn().map_err(|e| format!("無法打開終端機：{e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

impl Engines {
    /// The installed binary of an updatable CLI.
    pub(crate) fn cli_bin(&self, cli: &str) -> Option<PathBuf> {
        match cli {
            "claude" => claude_code::binary(self.cli.bin.as_deref()),
            "codex" => self.codex_cli(),
            "agy" => self.agy_bin.clone().filter(|p| p.is_file()).or_else(|| self.agy_bin.is_none().then(agy::binary).flatten()),
            _ => None,
        }
    }

    /// The `codex` CLI. An app that keeps off the process routing (its tests) only ever uses
    /// one it was given.
    fn codex_cli(&self) -> Option<PathBuf> {
        if self.codex_bin.is_none() && !self.install_routing {
            return None;
        }
        codex::binary(self.codex_bin.as_deref())
    }

    /// Ask `codex login status` in the background (one at a time).
    pub(crate) fn probe_codex(&self) {
        let Some(bin) = self.codex_cli() else { return };
        if codex::cached_sign_in(&bin).is_some_and(|(_, fresh)| fresh) || tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        if self.codex_busy.swap(true, SeqCst) {
            return;
        }
        let busy = self.codex_busy.clone();
        tokio::spawn(async move {
            codex::check_sign_in(&bin).await;
            busy.store(false, SeqCst);
        });
    }

    /// The `codex` part of the GET body (the kept sign-in answer: never waits for the CLI).
    pub(crate) fn codex_state(&self, s: &EngineSettings) -> Value {
        let bin = self.codex_cli();
        self.probe_codex();
        let ready = bin.as_deref().and_then(codex::cached_sign_in).is_some_and(|(ok, _)| ok);
        let models = self.codex_models_file.as_deref().map(codex::models).unwrap_or_default();
        json!({ "installed": bin.is_some(), "ready": ready, "model": s.codex_model, "models": models })
    }

    /// The saved own key (read off the async threads).
    async fn own(&self) -> Option<String> {
        let store = self.own_key.clone();
        tokio::task::spawn_blocking(move || own_key::read(&store)).await.ok().flatten()
    }

    fn key_listed(&self, url: &str) -> Option<own_key::Listed> {
        self.key_file.as_deref().and_then(|f| own_key::Listed::load(f, url))
    }

    fn keep_key_list(&self, url: &str, models: Vec<agy::ModelInfo>) {
        if let Some(f) = &self.key_file
            && let Err(e) = (own_key::Listed { url: url.into(), checked: agy::now(), models }).save(f)
        {
            eprintln!("lore-engines: key model list: {e}");
        }
    }

    /// List the own-key service's models now. Nothing to do without a URL, or without a key
    /// for a service that is not on this machine.
    pub async fn refresh_key(&self) -> Result<(), String> {
        let Some(url) = self.settings().key_url else { return Ok(()) };
        let url = own_key::check_url(&url)?;
        let key = self.own().await;
        if key.is_none() && !own_key::is_loopback(&url) {
            return Ok(());
        }
        if self.key_busy.swap(true, SeqCst) {
            return Ok(());
        }
        self.key_tried.store(agy::now(), SeqCst);
        let r = self.key_lister.list(&url, key.as_deref()).await.map_err(|m| scrub(&m, key.as_deref().unwrap_or("")));
        let r = r.map(|models| self.keep_key_list(&url, models));
        *self.key_error.lock().unwrap_or_else(|e| e.into_inner()) = r.as_ref().err().cloned();
        self.key_busy.store(false, SeqCst);
        r
    }

    /// The `key` part of the GET body.
    pub(crate) async fn key_state(&self, s: &EngineSettings) -> Value {
        let url = s.key_url.clone();
        // no URL: the keychain is not even asked
        let has_key = url.is_some() && self.own().await.is_some();
        let usable = url.as_deref().is_some_and(|u| has_key || own_key::is_loopback(u));
        let listed = url.as_deref().and_then(|u| self.key_listed(u));
        let now = agy::now();
        let due = usable && listed.as_ref().is_none_or(|l| now.saturating_sub(l.checked) >= crate::AGY_MAX_AGE) && now.saturating_sub(self.key_tried.load(SeqCst)) >= crate::AGY_RETRY;
        if due && self.key_file.is_some() {
            let me = self.clone();
            tokio::spawn(async move {
                let _ = me.refresh_key().await;
            });
        }
        let mut v = json!({
            "url": url,
            "model": s.key_model,
            "has_key": has_key,
            "ready": usable && s.key_model.is_some(),
            "models": listed.map(|l| l.models).unwrap_or_default(),
        });
        if let Some(e) = self.key_error.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            v["error"] = e.into();
        }
        v
    }

    /// Why `engine` cannot be the main one now (`None` = it can). `key_url` / `key_model` /
    /// `local` / `via` are what the same request is about to save.
    pub(crate) async fn not_ready(&self, engine: &str, key_url: Option<String>, key_model: Option<String>, local: Option<&str>, via: Option<&str>) -> Option<String> {
        let s = self.settings();
        match engine {
            "claude" => {
                let subscription = self.cc.get(&self.cli, false).await.ready;
                let keys = self.keys.clone();
                let api = tokio::task::spawn_blocking(move || keys.get(None, &Account::Single).is_some()).await.unwrap_or(false);
                let via = match via {
                    Some("api") => Some(ClaudeVia::Api),
                    Some("subscription") => Some(ClaudeVia::Subscription),
                    _ => s.claude_via,
                };
                let ready = match via {
                    Some(ClaudeVia::Api) => api,
                    Some(ClaudeVia::Subscription) => subscription,
                    _ => subscription || api,
                };
                (!ready).then(|| "Claude 還沒登入，也沒有 API key".into())
            }
            "agy" if !self.agy_lister.installed() => Some("找不到 Antigravity CLI（agy）".into()),
            "agy" => self.stored().is_none_or(|s| s.models.is_empty()).then(|| "Antigravity 還沒有模型清單，請先登入".into()),
            "codex" => match self.codex_cli() {
                None => Some("還沒安裝 Codex".into()),
                Some(bin) => (!codex::check_sign_in(&bin).await).then(|| "Codex 還沒登入".into()),
            },
            "key" => {
                let Some(url) = key_url else { return Some("請先填自備金鑰的服務網址".into()) };
                if !own_key::is_loopback(&url) && self.own().await.is_none() {
                    Some("請先輸入自備金鑰".into())
                } else {
                    key_model.is_none().then(|| "還沒選模型".into())
                }
            }
            _ => {
                if self.external.is_some() {
                    return None;
                }
                let chosen = self.home.engine().and_then(|e| e.model);
                let default = local.map(String::from).or(chosen);
                let found = self.layout.as_ref().is_some_and(|l| {
                    lore_llm::shared_runtime::current_model(&self.catalog, Some(l), default.as_deref(), None, false, self.include_uncensored).is_ok_and(|m| l.missing(m).is_none())
                });
                (!found).then(|| "本機模型還沒下載好".into())
            }
        }
    }

    /// The `[tiers]` lines that make `engine` run everything (`auto` removes them).
    pub(crate) fn main_lines(engine: &str) -> Vec<(&'static str, Option<String>)> {
        let table = match engine {
            "claude" => Some(model_tiers::claude()),
            "agy" => Some(model_tiers::bundled()),
            _ => None,
        };
        shared::ALL_TIER_KEYS
            .iter()
            .map(|tier| {
                let model = match engine {
                    "codex" | "key" => Some(format!("{engine}:{SELECTED}")),
                    "local" => Some(format!("local:{LOCAL_CURRENT}")),
                    _ => table.as_ref().and_then(|t| t.get(*tier).cloned()),
                };
                (*tier, model)
            })
            .collect()
    }

    pub(crate) fn main_choice(main: &str) -> Result<(), String> {
        if main == "auto" || MAINS.contains(&main) { Ok(()) } else { Err(format!("不認得的引擎「{main}」")) }
    }

    /// `POST /api/engines/key`: check by listing the models once, then keep the key in the
    /// keychain. An empty key removes it.
    pub async fn set_key(&self, body: &Value) -> Result<(), Refused> {
        let engine = body["engine"].as_str().unwrap_or("");
        let key = body["key"].as_str().ok_or("key 要是文字")?.trim().to_string();
        if key.len() > 4096 || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("金鑰格式不對".into());
        }
        let url = body["url"].as_str().map(str::trim).filter(|u| !u.is_empty());
        let store_error = |m: String| Refused::from(scrub(&m, &key));
        let save = |store: lore_llm::secrets::KeyStore, key: String| tokio::task::spawn_blocking(move || store.save(&key, &Account::Single).map(|_| ()));
        match engine {
            "claude" => {
                if !key.is_empty() {
                    let models = self.claude_lister.list(&key).await.map_err(store_error)?;
                    if let Some(f) = &self.claude_file
                        && let Err(e) = claude_models::after(agy::Stored::load(f).as_ref(), models, agy::now()).save(f)
                    {
                        eprintln!("lore-engines: claude model list: {e}");
                    }
                }
                save(self.keys.main.clone(), key.clone()).await.map_err(|_| "金鑰沒有存好")?.map_err(store_error)?;
                *self.api_known.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
            "key" => {
                let url = match url {
                    Some(u) => Some(own_key::check_url(u)?),
                    None => self.settings().key_url,
                };
                let mut listed = None;
                if !key.is_empty() {
                    let url = url.as_deref().ok_or("請填服務網址")?;
                    let url = own_key::check_url(url)?;
                    let models = self.key_lister.list(&url, Some(&key)).await.map_err(store_error)?;
                    listed = Some((url, models));
                }
                save(self.own_key.clone(), key.clone()).await.map_err(|_| "金鑰沒有存好")?.map_err(store_error)?;
                if let Some(u) = &url {
                    self.home.set_key_service(Some(u), None).map_err(|e| format!("無法儲存設定：{e}"))?;
                }
                if let Some((url, models)) = listed {
                    self.keep_key_list(&url, models);
                }
                *self.key_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
            _ => return Err("這個引擎不用金鑰".into()),
        }
        Ok(())
    }

    /// `POST /api/engines/login`: open the CLI's own sign-in in a terminal window; the answer
    /// is the command to type by hand.
    pub async fn login(&self, body: &Value) -> Result<Value, Refused> {
        let engine = body["engine"].as_str().unwrap_or("");
        let (bin, args, command, name, install): (Option<PathBuf>, &str, &str, &str, Option<&'static str>) = match engine {
            "claude" => (claude_code::binary(self.cli.bin.as_deref()), "auth login --claudeai", "claude auth login --claudeai", "Claude Code", Some("npm install -g @anthropic-ai/claude-code")),
            "codex" => (self.codex_cli(), "login", "codex login", "Codex", Some("npm install -g @openai/codex")),
            "agy" => {
                let bin = match &self.agy_bin {
                    Some(p) => p.is_file().then(|| p.clone()),
                    None => agy::binary(),
                };
                (bin, "login", "agy login", "Antigravity CLI（agy）", None)
            }
            _ => return Err("這個引擎不用登入".into()),
        };
        let Some(bin) = bin else {
            return Err(Refused { error: format!("還沒安裝 {name}"), install });
        };
        let mut line = format!("{} {args}", quote(&bin.to_string_lossy()));
        if engine == "claude"
            && let Some(dir) = &self.cli.config_dir
        {
            line = format!("CLAUDE_CONFIG_DIR={} {line}", quote(&dir.to_string_lossy()));
        }
        let (terminal, engine) = (self.terminal.clone(), engine.to_string());
        // no window: the command in the answer is the way in
        if let Ok(Err(e)) = tokio::task::spawn_blocking(move || terminal(&engine, &line)).await {
            eprintln!("lore-engines: {e}");
        }
        Ok(json!({ "command": command }))
    }

    /// `POST /api/engines/update` `{ engine }`: the CLI's own `update`, because new models come with
    /// a new CLI. Answers `{ before, after }`, the versions; the model lists are read again.
    pub async fn update_cli(&self, body: &Value) -> Result<Value, Refused> {
        let engine = body["engine"].as_str().unwrap_or("");
        if !lore_llm::cli_updates::CLIS.contains(&engine) {
            return Err("這個引擎不用更新".into());
        }
        let bin = self.cli_bin(engine).ok_or("還沒安裝")?;
        // one update at a time: two of them write the same files
        let _one = self.updating.try_lock().map_err(|_| "正在更新，等它完成")?;
        let before = cli_version(&bin).await;
        run_cli(&bin, "update", 300).await.map_err(|e| Refused::from(format!("沒有更新成功：{e}")))?;
        let after = cli_version(&bin).await;
        self.note_version(engine, &after);
        let _ = tokio::join!(self.refresh_google(), self.refresh_claude());
        Ok(json!({ "before": before, "after": after }))
    }
}

/// Run `<bin> <arg>` with nothing to type into; its last line is the error.
async fn run_cli(bin: &std::path::Path, arg: &str, secs: u64) -> Result<String, String> {
    // an app opened from the Finder has a bare PATH, where an npm-installed CLI does not find node
    let dir = bin.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let path = format!("{dir}:/opt/homebrew/bin:/usr/local/bin:{}", std::env::var("PATH").unwrap_or_default());
    let mut c = tokio::process::Command::new(bin);
    c.arg(arg).env("PATH", path).stdin(std::process::Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(std::time::Duration::from_secs(secs), c.output()).await.map_err(|_| "等太久了".to_string())?.map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
    }
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Err(text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("沒有說明原因").chars().take(200).collect())
}

/// The version number a CLI prints (`2.1.316`), "" when it says none.
pub(crate) async fn cli_version(bin: &std::path::Path) -> String {
    let said = run_cli(bin, "--version", 20).await.unwrap_or_default();
    said.split_whitespace().find(|w| w.starts_with(|c: char| c.is_ascii_digit()) && w.contains('.')).unwrap_or("").to_string()
}

/// `private/shared/engine.toml`'s Codex and own-key lines on top of the routing settings.
pub(crate) fn with_personal(s: EngineSettings, file: &lore_home::engine::EngineSettings) -> EngineSettings {
    s.with_codex_and_key(file.codex.model.as_deref(), file.key.url.as_deref(), file.key.model.as_deref())
}

