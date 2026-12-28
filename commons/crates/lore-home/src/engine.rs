//! The engines every LoreForge app uses, chosen once: `private/shared/engine.toml`
//!
//! ```toml
//! [engine]                           # the shared local model (catalog ids only; never a URL)
//! model = "qwen3.5-9b-q8"            # the default every app asks the shared llama-server for
//! vision_model = "gemma-4-12b-q8"    # optional: loaded instead for a task that reads images
//!
//! [local]                            # this machine's model folder (LOCAL_LLM_HOME), written by
//! home = "/path/to/llm-home"         # L-Paper so apps opened from Finder find the model
//!
//! [claude]                           # the Claude connection (never a key: keys are in the keychain)
//! via = "subscription"               # subscription | api
//! model = "sonnet"                   # catalog alias or id
//!
//! [google]                           # the Google model (Antigravity CLI `agy models` id) `agy:selected` means
//! model = "some-model-id"
//!
//! [codex]                            # the model `codex:selected` means (none = the CLI's own)
//! model = "some-model-id"
//!
//! [key]                              # the author's own OpenAI-compatible service (`key:selected`);
//! url = "https://host/v1"            # the secret is in the keychain only
//! model = "some-model-id"
//!
//! [route]                            # per task class: auto | cloud | local
//! create = "auto"                    # 創作與審稿
//! tidy = "auto"                      # 整理與格式
//! ask = "auto"                       # 問答
//!
//! [overrides]                        # per task id, wins over its class
//! pc-draft-turn = "local"
//!
//! [updates]                          # CLIs that update themselves (missing = only told about)
//! claude = true
//! ```
//!
//! Where the running llama-server is (its URL, who uses it) is runtime data, kept by
//! lore-llm's `shared_runtime` in the cache folder, never here (docs/local-models.md).
//! An old `[engine] url` is ignored when read and dropped at the next write of the
//! table ([`Home::set_engine_model`], [`Home::forget_engine_url`]). Never holds keys.
//! Every setter keeps the other tables (and unknown keys) of the file.

use crate::Home;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The file in `private/shared` that holds the shared engine.
pub const FILE: &str = "engine.toml";

/// Ways into Claude (`[claude] via`).
pub const VIAS: [&str; 2] = ["subscription", "api"];
/// Task classes (`[route]` keys): 創作與審稿, 整理與格式, 問答.
pub const CLASSES: [&str; 3] = ["create", "tidy", "ask"];
/// Routes of a class or a task: `auto` (the class order), `cloud` (Claude only), `local` (local only).
pub const ROUTES: [&str; 3] = ["auto", "cloud", "local"];
/// What a step is for (`[purpose]` keys, deprecated — kept only so old engine.toml files parse cleanly).
pub const PURPOSES: [&str; 6] = ["plan", "write", "chat", "tidy", "see", "web"];
/// Shared semantic model tiers (`[tiers]` keys), synced across every Lore app.
pub const TIERS: [&str; 7] = ["fast", "balanced", "strong", "deep", "fallback-fast", "fallback-balanced", "fallback-strong"];

/// A named model, `kind:name` (lore-llm knows which kinds exist).
pub fn named_model(v: &str) -> bool {
    v.split_once(':').is_some_and(|(k, n)| !k.trim().is_empty() && !n.trim().is_empty())
}

/// `[engine]` of [`FILE`]: catalog ids only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SharedEngine {
    /// The shared default local model (`local:current`).
    pub model: Option<String>,
    /// The model to load for a task that reads images when `model` cannot.
    pub vision_model: Option<String>,
}

/// `[claude]` of [`FILE`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct ClaudeChoice {
    /// `subscription` | `api`; `None` = the app decides.
    pub via: Option<String>,
    /// Catalog alias or id; `None` = the app's own pick.
    pub model: Option<String>,
}

/// `[google]` of [`FILE`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct GoogleChoice {
    /// An id `agy models` lists; `None` = the first listed one.
    pub model: Option<String>,
}

/// `[codex]` of [`FILE`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct CodexChoice {
    /// `None` = let the CLI use its own default.
    pub model: Option<String>,
}

/// `[key]` of [`FILE`]: the author's own OpenAI-compatible service (never the key).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct KeyChoice {
    /// Base URL, e.g. ending in `/v1`.
    pub url: Option<String>,
    pub model: Option<String>,
}

/// Everything in [`FILE`], checked: unknown values are dropped (with a note on stderr).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EngineSettings {
    pub engine: Option<SharedEngine>,
    pub claude: ClaudeChoice,
    /// The Google model `agy:selected` means.
    pub google: GoogleChoice,
    /// The Codex model `codex:selected` means.
    pub codex: CodexChoice,
    /// The own-key service `key:selected` asks.
    pub key: KeyChoice,
    /// Class → route; a missing class is `auto`.
    pub route: BTreeMap<String, String>,
    /// Task id → route, or a named model (`auto` is never kept: it means "follow the class").
    pub overrides: BTreeMap<String, String>,
    /// Purpose → deprecated; kept only for backward-compatible parsing.
    pub purpose: BTreeMap<String, String>,
    /// Semantic tier (`fast`, `balanced`, `strong`, `deep`, …) → concrete model ref, synced across all Lore apps.
    pub tiers: BTreeMap<String, String>,
    /// CLIs that update themselves. Off unless chosen: a new CLI can bring a new model in the middle of a paper.
    pub updates: std::collections::BTreeSet<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EngineFile {
    engine: SharedEngine,
    claude: ClaudeChoice,
    google: GoogleChoice,
    codex: CodexChoice,
    key: KeyChoice,
    route: BTreeMap<String, String>,
    overrides: BTreeMap<String, String>,
    purpose: BTreeMap<String, String>,
    tiers: BTreeMap<String, String>,
    /// Any value: a slip in this table must not take the model choices above with it.
    updates: Option<toml::Value>,
}

fn clean(v: Option<String>) -> Option<String> {
    v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn routes(m: BTreeMap<String, String>, table: &str, keys: Option<&[&str]>) -> BTreeMap<String, String> {
    m.into_iter()
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, v)| {
            // a task's line may also name a model; a class's line is a route word only
            let ok = (ROUTES.contains(&v.as_str()) || (keys.is_none() && named_model(v))) && keys.is_none_or(|ks| ks.contains(&k.as_str()));
            if !ok {
                eprintln!("lore-home: {FILE}: [{table}] {k} = \"{v}\" ignored");
            }
            ok
        })
        .collect()
}

impl Home {
    fn engine_file(&self) -> Option<PathBuf> {
        self.shared_dir().map(|d| d.join(FILE))
    }

    fn read_engine_file(&self) -> Option<EngineFile> {
        let s = std::fs::read_to_string(self.engine_file()?).ok()?;
        toml::from_str(&s).map_err(|e| eprintln!("lore-home: {FILE}: {e}")).ok()
    }

    /// The shared local model choice, when one is set (`model` or `vision_model`).
    pub fn engine(&self) -> Option<SharedEngine> {
        let f = self.read_engine_file()?;
        let e = SharedEngine { model: clean(f.engine.model), vision_model: clean(f.engine.vision_model) };
        (e.model.is_some() || e.vision_model.is_some()).then_some(e)
    }

    /// The whole file: local engine, Claude choice, class routes and task overrides.
    /// A missing or broken file is the defaults (nothing chosen, every route `auto`).
    pub fn engine_settings(&self) -> EngineSettings {
        let Some(f) = self.read_engine_file() else { return EngineSettings::default() };
        let engine = Some(SharedEngine { model: clean(f.engine.model), vision_model: clean(f.engine.vision_model) })
            .filter(|e| e.model.is_some() || e.vision_model.is_some());
        let via = clean(f.claude.via).filter(|v| {
            let ok = VIAS.contains(&v.as_str());
            if !ok {
                eprintln!("lore-home: {FILE}: [claude] via = \"{v}\" ignored");
            }
            ok
        });
        let mut overrides = routes(f.overrides, "overrides", None);
        overrides.retain(|_, v| v != "auto");
        EngineSettings {
            engine,
            claude: ClaudeChoice { via, model: clean(f.claude.model) },
            google: GoogleChoice { model: clean(f.google.model) },
            codex: CodexChoice { model: clean(f.codex.model) },
            key: KeyChoice { url: clean(f.key.url), model: clean(f.key.model) },
            route: routes(f.route, "route", Some(&CLASSES)),
            overrides,
            purpose: f.purpose.into_iter().map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).filter(|(k, v)| PURPOSES.contains(&k.as_str()) && named_model(v)).collect(),
            tiers: f.tiers.into_iter().map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).filter(|(k, v)| TIERS.contains(&k.as_str()) && named_model(v)).collect(),
            updates: f.updates.as_ref().and_then(toml::Value::as_table).into_iter().flatten().filter(|(_, on)| on.as_bool() == Some(true)).map(|(k, _)| k.clone()).collect(),
        }
    }

    /// Change the file as a TOML table and write it back atomically.
    fn edit_engine_file(&self, f: impl FnOnce(&mut toml::Table)) -> std::io::Result<()> {
        let path = self.engine_file().ok_or_else(|| std::io::Error::other("no shared settings folder"))?;
        // two saves of one process at the same moment: the second would undo the first
        static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let mut t: toml::Table = match std::fs::read_to_string(&path) {
            // a typo in the file: saving over it would erase every app's model choices
            Ok(s) => s.parse().map_err(|_| std::io::Error::other(format!("{FILE} 的格式有錯，先修好它（設定沒有改動）")))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
            Err(e) => return Err(e),
        };
        f(&mut t);
        let dir = path.parent().ok_or_else(|| std::io::Error::other("no shared settings folder"))?;
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, t.to_string())?;
        std::fs::rename(&tmp, &path)
    }

    /// `[engine] model` = the shared default local model (`None` or empty removes it).
    /// An old `url` in the table is dropped; other keys and tables stay.
    pub fn set_engine_model(&self, model: Option<&str>) -> std::io::Result<()> {
        self.set_engine_key("model", model)
    }

    /// `[local] home` = this machine's model folder (`LOCAL_LLM_HOME` layout), when set.
    /// A machine path: it lives in `private/shared`, never in the repo.
    pub fn local_home(&self) -> Option<PathBuf> {
        let t: toml::Table = std::fs::read_to_string(self.engine_file()?).ok()?.parse().ok()?;
        let h = t.get("local")?.get("home")?.as_str()?.trim();
        (!h.is_empty()).then(|| PathBuf::from(h))
    }

    /// Write `[local] home` (`None` or empty removes it). Nothing is written when the
    /// value is already that, so calling it at every start does not touch the file.
    pub fn set_local_home(&self, path: Option<&std::path::Path>) -> std::io::Result<()> {
        let v = path.map(|p| p.to_string_lossy().trim().to_string()).filter(|v| !v.is_empty());
        if self.local_home().map(|p| p.to_string_lossy().into_owned()) == v {
            return Ok(());
        }
        self.edit_engine_file(|t| set_in(t, "local", "home", v.as_deref()))
    }

    /// `[engine] vision_model` (`None` or empty removes it).
    pub fn set_vision_model(&self, model: Option<&str>) -> std::io::Result<()> {
        self.set_engine_key("vision_model", model)
    }

    fn set_engine_key(&self, key: &str, value: Option<&str>) -> std::io::Result<()> {
        let value = value.map(str::trim).filter(|m| !m.is_empty());
        self.edit_engine_file(|t| {
            set_in(t, "engine", key, value);
            if let Some(e) = t.get_mut("engine").and_then(toml::Value::as_table_mut) {
                e.remove("url");
            }
        })
    }

    /// Drop an old `[engine] url` (runtime data that no longer lives here). Nothing is
    /// written when there is none. Returns whether one was removed.
    pub fn forget_engine_url(&self) -> std::io::Result<bool> {
        let had = self
            .engine_file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| s.parse::<toml::Table>().ok())
            .is_some_and(|t| t.get("engine").and_then(|e| e.get("url")).is_some());
        if had {
            self.edit_engine_file(|t| {
                if let Some(e) = t.get_mut("engine").and_then(toml::Value::as_table_mut) {
                    e.remove("url");
                }
            })?;
        }
        Ok(had)
    }

    /// Set `[claude] via` and/or `model`: `None` leaves a value as it is, `Some("")`
    /// removes it. `via` must be one of [`VIAS`].
    pub fn set_claude(&self, via: Option<&str>, model: Option<&str>) -> std::io::Result<()> {
        if let Some(v) = via.map(str::trim).filter(|v| !v.is_empty())
            && !VIAS.contains(&v)
        {
            return Err(std::io::Error::other(format!("unknown Claude connection: {v}")));
        }
        self.edit_engine_file(|t| {
            for (k, v) in [("via", via), ("model", model)] {
                match v.map(str::trim) {
                    Some("") => set_in(t, "claude", k, None),
                    Some(v) => set_in(t, "claude", k, Some(v)),
                    None => {}
                }
            }
        })
    }

    /// `[google] model` = the Google model `agy:selected` means (`None` or empty removes it).
    pub fn set_google_model(&self, model: Option<&str>) -> std::io::Result<()> {
        let v = model.map(str::trim).filter(|m| !m.is_empty());
        self.edit_engine_file(|t| set_in(t, "google", "model", v))
    }

    /// `[codex] model` (`None` or empty removes it).
    pub fn set_codex_model(&self, model: Option<&str>) -> std::io::Result<()> {
        let v = model.map(str::trim).filter(|m| !m.is_empty());
        self.edit_engine_file(|t| set_in(t, "codex", "model", v))
    }

    /// `[key] url` and/or `model`: `None` leaves a value as it is, `Some("")` removes it.
    pub fn set_key_service(&self, url: Option<&str>, model: Option<&str>) -> std::io::Result<()> {
        self.edit_engine_file(|t| {
            for (k, v) in [("url", url), ("model", model)] {
                if let Some(v) = v.map(str::trim) {
                    set_in(t, "key", k, Some(v).filter(|v| !v.is_empty()));
                }
            }
        })
    }

    /// Many `[tiers]` lines in one write; `None` removes a line. Nothing is written when one is bad.
    pub fn set_tiers(&self, lines: &[(&str, Option<String>)]) -> std::io::Result<()> {
        if let Some((tier, model)) = lines.iter().find(|(t, m)| !TIERS.contains(t) || m.as_deref().is_some_and(|m| !named_model(m))) {
            return Err(std::io::Error::other(format!("unknown tier or model: {tier} = {model:?}")));
        }
        self.edit_engine_file(|t| lines.iter().for_each(|(tier, m)| set_in(t, "tiers", tier, m.as_deref())))
    }

    /// `[route] <class> = <route>` (one of [`CLASSES`] and of [`ROUTES`]).
    pub fn set_route(&self, class: &str, route: &str) -> std::io::Result<()> {
        if !CLASSES.contains(&class) || !ROUTES.contains(&route) {
            return Err(std::io::Error::other(format!("unknown class or route: {class} = {route}")));
        }
        self.edit_engine_file(|t| set_in(t, "route", class, Some(route)))
    }

    /// `[purpose] <purpose> = <model>`; `None` removes the line (deprecated).
    pub fn set_purpose(&self, purpose: &str, model: Option<&str>) -> std::io::Result<()> {
        if !PURPOSES.contains(&purpose) || model.is_some_and(|m| !named_model(m)) {
            return Err(std::io::Error::other(format!("unknown purpose or model: {purpose} = {model:?}")));
        }
        self.edit_engine_file(|t| set_in(t, "purpose", purpose, model))
    }

    /// `[tiers] <tier> = <model>`; `None` removes the line (back to bundled `model_tiers.toml` default).
    pub fn set_tier(&self, tier: &str, model: Option<&str>) -> std::io::Result<()> {
        if !TIERS.contains(&tier) || model.is_some_and(|m| !named_model(m)) {
            return Err(std::io::Error::other(format!("unknown tier or model: {tier} = {model:?}")));
        }
        self.edit_engine_file(|t| set_in(t, "tiers", tier, model))
    }

    /// `[updates] <cli> = true`: this CLI updates itself; off removes the line.
    pub fn set_auto_update(&self, cli: &str, on: bool) -> std::io::Result<()> {
        self.edit_engine_file(|t| {
            set_in(t, "updates", cli, None);
            if on && let Some(u) = t.get_mut("updates").and_then(|u| u.as_table_mut()) {
                u.insert(cli.into(), toml::Value::Boolean(true));
            }
        })
    }

    /// `[overrides] <task> = <route>`; `auto` or `None` removes the task's line (back to its class).
    pub fn set_override(&self, task: &str, route: Option<&str>) -> std::io::Result<()> {
        let task = task.trim();
        // a route word, or a named model (`kind:name`: lore-llm checks which kinds exist)
        if task.is_empty() || route.is_some_and(|r| !ROUTES.contains(&r) && !named_model(r)) {
            return Err(std::io::Error::other(format!("unknown task or route: {task} = {route:?}")));
        }
        self.edit_engine_file(|t| set_in(t, "overrides", task, route.filter(|r| *r != "auto")))
    }
}

/// `t[table][key] = value` (`None` removes the key), making `table` a table if it is not one.
fn set_in(t: &mut toml::Table, table: &str, key: &str, value: Option<&str>) {
    let e = t.entry(table).or_insert_with(|| toml::Value::Table(toml::Table::new()));
    if !e.is_table() {
        *e = toml::Value::Table(toml::Table::new());
    }
    let e = e.as_table_mut().expect("a table");
    match value {
        Some(v) => {
            e.insert(key.into(), toml::Value::String(v.into()));
        }
        None => {
            e.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_a_typo_is_never_saved_over() {
        let d = tempfile::tempdir().unwrap();
        let h = Home::at(d.path());
        h.set_tier("deep", Some("claude:opus")).unwrap();
        let path = h.engine_file().unwrap();
        let broken = "[tiers]\ndeep = \"claude:opus\"\nfast = agy\n";
        std::fs::write(&path, broken).unwrap();
        assert!(h.set_tier("fast", Some("claude:haiku")).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    }

    #[test]
    fn a_named_model_for_a_task_or_a_purpose_is_kept() {
        // regression guard: the reader dropped every override that was not auto / cloud / local,
        // so a model named for a step was saved and then never applied
        let d = tempfile::tempdir().unwrap();
        let h = Home::at(d.path());
        h.set_override("pc-draft-skeleton", Some("claude:fable")).unwrap();
        h.set_override("le-chat", Some("local")).unwrap();
        h.set_purpose("plan", Some("agy:m-1")).unwrap();
        let s = h.engine_settings();
        assert_eq!(s.overrides.get("pc-draft-skeleton").map(String::as_str), Some("claude:fable"));
        assert_eq!(s.overrides.get("le-chat").map(String::as_str), Some("local"));
        assert_eq!(s.purpose.get("plan").map(String::as_str), Some("agy:m-1"));
        assert!(h.set_purpose("nonsense", Some("claude:opus")).is_err() && h.set_purpose("plan", Some("cloud")).is_err());
        h.set_purpose("plan", None).unwrap();
        assert!(h.engine_settings().purpose.is_empty());
        h.set_tier("balanced", Some("agy:gemini-4-hydrogen-medium")).unwrap();
        h.set_tier("deep", Some("agy:gemini-4-neon-medium")).unwrap();
        let s2 = h.engine_settings();
        assert_eq!(s2.tiers.get("balanced").map(String::as_str), Some("agy:gemini-4-hydrogen-medium"));
        assert_eq!(s2.tiers.get("deep").map(String::as_str), Some("agy:gemini-4-neon-medium"));
        assert!(h.set_tier("bogus", Some("claude:opus")).is_err() && h.set_tier("fast", Some("cloud")).is_err());
        h.set_tier("balanced", None).unwrap();
        assert!(h.engine_settings().tiers.get("balanced").is_none());
    }

    #[test]
    fn codex_and_key_round_trip_and_keep_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let h = Home::at(d.path());
        h.set_claude(Some("api"), None).unwrap();
        h.set_codex_model(Some(" c-1 ")).unwrap();
        h.set_key_service(Some("https://example.test/v1"), Some("k-1")).unwrap();
        let s = h.engine_settings();
        assert_eq!(s.codex.model.as_deref(), Some("c-1"));
        assert_eq!(s.key, KeyChoice { url: Some("https://example.test/v1".into()), model: Some("k-1".into()) });
        assert_eq!(s.claude.via.as_deref(), Some("api"));
        h.set_key_service(None, Some("")).unwrap();
        h.set_codex_model(None).unwrap();
        let s = h.engine_settings();
        assert_eq!((s.codex.model, s.key.model, s.key.url.as_deref()), (None, None, Some("https://example.test/v1")));
        h.set_tiers(&[("fast", Some("codex:selected".into())), ("deep", Some("key:selected".into()))]).unwrap();
        assert_eq!(h.engine_settings().tiers.len(), 2);
        assert!(h.set_tiers(&[("fast", None), ("bogus", None)]).is_err());
        assert_eq!(h.engine_settings().tiers.len(), 2, "a bad line writes nothing");
        h.set_tiers(&[("fast", None), ("deep", None)]).unwrap();
        assert!(h.engine_settings().tiers.is_empty());
    }

    #[test]
    fn local_home_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let home = Home::at(d.path());
        assert_eq!(home.local_home(), None);
        home.set_local_home(Some(std::path::Path::new("/tmp/llm-home-test"))).unwrap();
        assert_eq!(home.local_home(), Some(PathBuf::from("/tmp/llm-home-test")));
        home.set_engine_model(Some("x")).unwrap();
        assert_eq!(home.local_home(), Some(PathBuf::from("/tmp/llm-home-test")), "other setters keep it");
        home.set_local_home(None).unwrap();
        assert_eq!(home.local_home(), None);
    }

    #[test]
    fn engine_round_trip_and_empty_values() {
        let d = tempfile::tempdir().unwrap();
        let home = Home::at(d.path());
        assert_eq!(home.engine(), None);
        home.set_engine_model(Some("qwen3.5-4b-q8")).unwrap();
        assert_eq!(home.engine(), Some(SharedEngine { model: Some("qwen3.5-4b-q8".into()), vision_model: None }));
        home.set_vision_model(Some("gemma-4-12b-q8")).unwrap();
        assert_eq!(home.engine().unwrap().vision_model.as_deref(), Some("gemma-4-12b-q8"));
        let f = d.path().join("private/shared/engine.toml");
        // an old file with a url: the url is ignored, then dropped by the next write
        std::fs::write(&f, "note = \"kept\"\n[engine]\nurl = \"http://127.0.0.1:8123/v1\"\nmodel = \"  \"\n").unwrap();
        assert_eq!(home.engine(), None, "a url alone is no engine");
        home.set_engine_model(Some("x")).unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("note = \"kept\"") && !text.contains("url"), "{text}");
        assert_eq!(home.engine().unwrap().model.as_deref(), Some("x"));
        std::fs::write(&f, "[engine]\nurl = \"http://127.0.0.1:9/v1\"\nmodel = \"y\"\n").unwrap();
        assert!(home.forget_engine_url().unwrap());
        assert!(!home.forget_engine_url().unwrap(), "nothing left to drop");
        assert!(!std::fs::read_to_string(&f).unwrap().contains("url"));
        assert_eq!(home.engine().unwrap().model.as_deref(), Some("y"));
        home.set_engine_model(None).unwrap();
        assert_eq!(home.engine(), None);
        std::fs::write(&f, "[engine]\nmodel = 3\n").unwrap();
        assert_eq!(home.engine(), None, "a broken file is no engine");
    }

    #[test]
    fn claude_routes_and_overrides_round_trip_and_keep_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let home = Home::at(d.path());
        assert_eq!(home.engine_settings(), EngineSettings::default());
        home.set_engine_model(Some("qwen3.5-4b-q8")).unwrap();
        home.set_claude(Some("api"), Some("sonnet")).unwrap();
        home.set_route("create", "cloud").unwrap();
        home.set_route("ask", "local").unwrap();
        home.set_override("pc-draft-turn", Some("local")).unwrap();
        home.set_override("lr-chat", Some("cloud")).unwrap();
        let s = home.engine_settings();
        assert_eq!(s.engine.unwrap().model.as_deref(), Some("qwen3.5-4b-q8"));
        assert_eq!(s.claude, ClaudeChoice { via: Some("api".into()), model: Some("sonnet".into()) });
        assert_eq!(s.route.get("create").map(String::as_str), Some("cloud"));
        assert_eq!(s.overrides.len(), 2);

        // auto removes an override; the engine table survives the other setters
        home.set_override("lr-chat", Some("auto")).unwrap();
        home.set_override("pc-draft-turn", None).unwrap();
        home.set_claude(None, Some("")).unwrap();
        home.set_engine_model(Some("qwen3.5-9b-q8")).unwrap();
        let s = home.engine_settings();
        assert!(s.overrides.is_empty());
        assert_eq!(s.claude, ClaudeChoice { via: Some("api".into()), model: None });
        assert_eq!(s.route.len(), 2, "set_engine_model keeps the routes");

        // the Google choice is its own table and keeps the rest
        home.set_google_model(Some(" m-2 ")).unwrap();
        assert_eq!(home.engine_settings().google.model.as_deref(), Some("m-2"));
        assert_eq!(home.engine_settings().claude.via.as_deref(), Some("api"));
        home.set_google_model(Some("")).unwrap();
        assert_eq!(home.engine_settings().google, GoogleChoice::default());

        // bad values are refused when written and dropped when read
        assert!(home.set_claude(Some("carrier-pigeon"), None).is_err());
        assert!(home.set_route("draw", "auto").is_err() && home.set_route("tidy", "sky").is_err());
        assert!(home.set_override("x", Some("nope")).is_err());
        let f = d.path().join("private/shared/engine.toml");
        std::fs::write(&f, "[overrides]\nc = 3\n").unwrap();
        assert_eq!(home.engine_settings(), EngineSettings::default(), "a broken file is the defaults");
        std::fs::write(&f, "[claude]\nvia = \"pigeon\"\n[route]\ncreate = \"sky\"\ntidy = \"local\"\nother = \"cloud\"\n[overrides]\na = \"auto\"\nb = \"cloud\"\n").unwrap();
        let s = home.engine_settings();
        assert_eq!(s.claude.via, None);
        assert_eq!(s.route.into_iter().collect::<Vec<_>>(), vec![("tidy".to_string(), "local".to_string())]);
        assert_eq!(s.overrides.into_iter().collect::<Vec<_>>(), vec![("b".to_string(), "cloud".to_string())]);
    }

    #[test]
    fn auto_update_never_touches_the_model_choices() {
        let d = tempfile::tempdir().unwrap();
        let home = Home::at(d.path());
        let f = d.path().join("private/shared/engine.toml");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        let old = "[engine]\nmodel = \"q\"\n[local]\nhome = \"/models\"\n[claude]\nmodel = \"opus\"\n[key]\nurl = \"https://x/v1\"\n[tiers]\nstrong = \"claude:opus\"\n[overrides]\nlr-chat = \"local\"\n[later]\nx = 1\n";
        std::fs::write(&f, old).unwrap();
        let (before, table) = (home.engine_settings(), old.parse::<toml::Table>().unwrap());
        home.set_auto_update("claude", true).unwrap();
        let on = home.engine_settings();
        assert!(on.updates.contains("claude"));
        assert_eq!(EngineSettings { updates: Default::default(), ..on }, before);
        // every other setter keeps the choice, and off leaves the rest as it was
        home.set_claude(None, Some("sonnet")).unwrap();
        home.set_tier("strong", Some("claude:sonnet")).unwrap();
        home.set_override("lr-chat", None).unwrap();
        assert!(home.engine_settings().updates.contains("claude"));
        std::fs::write(&f, old).unwrap();
        home.set_auto_update("claude", true).unwrap();
        home.set_auto_update("claude", false).unwrap();
        let mut now = std::fs::read_to_string(&f).unwrap().parse::<toml::Table>().unwrap();
        now.remove("updates");
        assert_eq!(now, table);
        for bad in ["[updates]\nclaude = \"yes\"\n", "[updates]\nclaude = 1\ncodex = true\n"] {
            std::fs::write(&f, format!("{old}{bad}")).unwrap();
            let s = home.engine_settings();
            assert_eq!(s.updates.contains("codex"), bad.contains("codex"));
            assert_eq!(EngineSettings { updates: Default::default(), ..s }, before, "a slip in [updates] costs only itself");
        }
    }
}
