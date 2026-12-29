//! OpenAI models through the Codex CLI on the user's own ChatGPT sign-in.
//!
//! - [`Codex`]: the [`LlmProvider`] behind `codex:<model>` refs. Each call runs in an empty
//!   temporary folder, read-only sandbox, shell / plugins / memories / web search off, the
//!   prompt on stdin, the environment cleaned. No web search and no pictures.
//! - [`structured`]: the older explicit one-shot JSON handoff (the caller supplies an empty,
//!   disposable working directory).
//! - [`binary`], [`signed_in`] / [`cached_sign_in`] (`codex login status`), [`models`] (the
//!   list the CLI keeps in `$CODEX_HOME/models_cache.json`).
//!
//! Tested with a fake `codex` script only (**not tested on the real CLI**).

use crate::error::LlmError;
use crate::provider::{LlmProvider, check_request};
use crate::types::{Capabilities, LlmRequest, LlmResponse, Usage};
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::{io::AsyncWriteExt, process::Command};

const NAME: &str = "Codex";
/// Context window reported to the router.
const CONTEXT: u32 = 128_000;

/// `LORE_CODEX_BIN`, then PATH, then the installers' usual folders (a GUI app has a short
/// PATH). `explicit` wins and is not searched for elsewhere.
pub fn binary(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return p.is_file().then(|| p.to_path_buf());
    }
    if let Some(p) = std::env::var_os("LORE_CODEX_BIN").filter(|v| !v.is_empty()).map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    let exe = if cfg!(windows) { "codex.cmd" } else { "codex" };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from) {
        dirs.push(home.join(".local/bin"));
    }
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.into_iter().map(|d| d.join(exe)).find(|p| p.is_file())
}

fn command(bin: &Path) -> Command {
    let mut c = Command::new(bin);
    c.env_clear();
    for key in ["HOME", "PATH", "LANG", "TMPDIR", "CODEX_HOME"] {
        if let Some(value) = std::env::var_os(key) {
            c.env(key, value);
        }
    }
    // an npm install is a `node` script: the usual places are on PATH too
    let mut path: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    path.extend(bin.parent().map(Path::to_path_buf));
    path.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    if let Ok(p) = std::env::join_paths(path) {
        c.env("PATH", p);
    }
    c.stdin(Stdio::null()).kill_on_drop(true);
    c
}

/// The flags of every call: nothing of the user's setup, no tools, nothing written.
fn exec_args(model: Option<&str>, schema: bool) -> Vec<String> {
    let mut a: Vec<String> = [
        "exec",
        "--ephemeral",
        "--ignore-user-config",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "--disable",
        "shell_tool",
        "--disable",
        "unified_exec",
        "--disable",
        "plugins",
        "--disable",
        "memories",
        "-c",
        "web_search=\"disabled\"",
    ]
    .map(String::from)
    .to_vec();
    if let Some(m) = model {
        a.extend(["--model".into(), m.into()]);
    }
    if schema {
        a.extend(["--output-schema", "schema.json"].map(String::from));
    }
    a.extend(["--output-last-message", "result.json", "-"].map(String::from));
    a
}

/// A model id safe to pass as an argument.
pub fn valid_model(model: &str) -> bool {
    !model.is_empty() && !model.starts_with('-') && model.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
}

// ── sign-in ─────────────────────────────────────────────

static SIGN_IN: Mutex<Option<HashMap<PathBuf, (Instant, bool)>>> = Mutex::new(None);

/// The last `codex login status` answer and whether it is still fresh (a minute when signed
/// in, a few seconds when not, so a new sign-in shows soon). Never runs anything.
pub fn cached_sign_in(bin: &Path) -> Option<(bool, bool)> {
    let c = SIGN_IN.lock().unwrap_or_else(|e| e.into_inner());
    let (at, ok) = *c.as_ref()?.get(bin)?;
    Some((ok, at.elapsed() < Duration::from_secs(if ok { 60 } else { 5 })))
}

/// Ask the CLI now (`codex login status` succeeds when signed in) and remember the answer.
pub async fn check_sign_in(bin: &Path) -> bool {
    let mut c = command(bin);
    c.args(["login", "status"]).stdout(Stdio::null()).stderr(Stdio::null());
    let ok = tokio::time::timeout(Duration::from_secs(20), c.status()).await.is_ok_and(|r| r.is_ok_and(|s| s.success()));
    SIGN_IN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(bin.to_path_buf(), (Instant::now(), ok));
    ok
}

/// [`check_sign_in`] unless a fresh answer is kept.
pub async fn signed_in(bin: &Path) -> bool {
    match cached_sign_in(bin) {
        Some((ok, true)) => ok,
        _ => check_sign_in(bin).await,
    }
}

// ── models ──────────────────────────────────────────────

/// `$CODEX_HOME/models_cache.json`, else `~/.codex/models_cache.json`.
pub fn models_file() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")))
        .map(|d| d.join("models_cache.json"))
}

/// The models the CLI offers, best first (empty when it has not listed any yet).
pub fn models(file: &Path) -> Vec<crate::agy::ModelInfo> {
    let v: Value = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let mut list: Vec<&Value> = v["models"].as_array().map(|a| a.iter().filter(|m| m["visibility"] == "list").collect()).unwrap_or_default();
    list.sort_by_key(|m| m["priority"].as_i64().unwrap_or(i64::MAX));
    list.into_iter()
        .filter_map(|m| {
            let id = m["slug"].as_str().filter(|s| valid_model(s))?;
            Some(crate::agy::ModelInfo { id: id.into(), label: m["display_name"].as_str().unwrap_or(id).into() })
        })
        .collect()
}

// ── the provider ────────────────────────────────────────

pub struct Codex {
    pub bin: PathBuf,
    /// `None` = the CLI's own default (no `--model`).
    pub model: Option<String>,
    pub timeout: Duration,
    /// Rewrite Chinese replies in Taiwan usage.
    pub zh_tw: bool,
}

/// Why one run failed.
struct Failed {
    said: String,
    /// The service refused the output schema itself.
    schema: bool,
}

impl Codex {
    pub fn new(bin: PathBuf, model: Option<String>) -> Codex {
        Codex { bin, model, timeout: Duration::from_secs(600), zh_tw: false }
    }

    async fn run(&self, prompt: &str, schema: Option<&Value>) -> Result<Result<(String, Option<Usage>), Failed>, LlmError> {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let io = |e: std::io::Error| LlmError::Network(NAME.into(), format!("無法啟動 Codex：{e}"));
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = Scratch(std::env::temp_dir().join(format!("lore-llm-codex-{}-{stamp}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed))));
        std::fs::create_dir_all(&dir.0).map_err(io)?;
        if let Some(s) = schema {
            std::fs::write(dir.0.join("schema.json"), s.to_string()).map_err(io)?;
        }
        let mut args = exec_args(self.model.as_deref(), schema.is_some());
        // events on stdout: the usage and what went wrong
        args.insert(1, "--json".into());
        let mut child = command(&self.bin).current_dir(&dir.0).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(io)?;
        let out = tokio::time::timeout(self.timeout, async {
            if let Some(mut stdin) = child.stdin.take() {
                // a CLI that fails before reading says why on its own
                let _ = stdin.write_all(prompt.as_bytes()).await;
            }
            child.wait_with_output().await
        })
        .await
        .map_err(|_| LlmError::Network(NAME.into(), format!("超過 {} 秒沒有回應", self.timeout.as_secs())))?
        .map_err(io)?;
        let (usage, mut said) = events(&out.stdout);
        if !out.status.success() {
            said.push_str(&String::from_utf8_lossy(&out.stderr));
            let schema = schema.is_some() && (said.contains("invalid_json_schema") || said.contains("Invalid schema"));
            return Ok(Err(Failed { said, schema }));
        }
        let text = std::fs::read_to_string(dir.0.join("result.json")).unwrap_or_default();
        if text.trim().is_empty() {
            return Err(LlmError::Parse(NAME.into(), "沒有文字內容".into()));
        }
        Ok(Ok((text, usage)))
    }
}

/// Removes the call's folder on every way out.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The `--json` event lines: token usage, and the error messages.
fn events(stdout: &[u8]) -> (Option<Usage>, String) {
    let (mut usage, mut said) = (None, String::new());
    for line in String::from_utf8_lossy(stdout).lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v["type"] == "turn.completed" && v["usage"].is_object() {
            let n = |k: &str| v["usage"][k].as_u64().unwrap_or(0);
            usage = Some(Usage { input_tokens: n("input_tokens"), output_tokens: n("output_tokens") });
        }
        if let Some(m) = v["error"]["message"].as_str().or_else(|| v["message"].as_str()).filter(|_| v["type"] == "error" || v["type"] == "turn.failed") {
            said.push_str(m);
            said.push('\n');
        }
    }
    (usage, said)
}

/// The CLI's words as one Chinese line.
fn explain(said: &str) -> LlmError {
    let low = said.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if has(&["not logged in", "401", "unauthorized", "codex login", "sign in again"]) {
        return LlmError::NotConfigured("Codex 尚未登入，請在模型設定按登入".into());
    }
    if has(&["usage limit", "rate limit", "429", "quota"]) {
        return LlmError::Api(NAME.into(), 429, "用量已到上限，請稍後再試".into());
    }
    let line = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("請檢查登入、CLI 版本與模型權限");
    LlmError::Api(NAME.into(), 0, line.chars().take(200).collect())
}

/// Whether the service's strict schema mode takes `schema` as written: every object is
/// closed and requires all its properties.
fn strict(schema: &Value) -> bool {
    match schema {
        Value::Object(o) => {
            if let Some(p) = o.get("properties").and_then(Value::as_object) {
                let required: Vec<&str> = o.get("required").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                if o.get("additionalProperties") != Some(&Value::Bool(false)) || !p.keys().all(|k| required.contains(&k.as_str())) {
                    return false;
                }
            } else if o.get("type").is_some_and(|t| t == "object") {
                return false;
            }
            o.values().all(strict)
        }
        Value::Array(a) => a.iter().all(strict),
        _ => true,
    }
}

#[async_trait]
impl LlmProvider for Codex {
    fn id(&self) -> String {
        format!("codex:{}", self.model.as_deref().unwrap_or("default"))
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { json: true, vision: false, web: false, streaming: false, context: CONTEXT, needs_network: true }
    }

    async fn send(&self, req: &LlmRequest) -> Result<LlmResponse, LlmError> {
        check_request(NAME, &self.capabilities(), req)?;
        if self.model.as_deref().is_some_and(|m| !valid_model(m)) {
            return Err(LlmError::NotConfigured("請提供有效的 Codex 模型 ID".into()));
        }
        let _using = crate::cli_updates::using("codex", 2 * self.timeout);
        let prompt = if req.system.trim().is_empty() { req.flatten() } else { format!("{}\n\n{}", req.system.trim(), req.flatten()) };
        let schema = req.json_schema.as_ref();
        let worded = |s: &Value| format!("{prompt}\n\nReply with exactly one JSON value matching this JSON Schema, and nothing else:\n{s}");
        let native = schema.filter(|s| strict(s));
        let first = match (schema, native) {
            (Some(s), None) => self.run(&worded(s), None).await?,
            _ => self.run(&prompt, native).await?,
        };
        let done = match (first, schema) {
            (Err(f), Some(s)) if f.schema => self.run(&worded(s), None).await?,
            (r, _) => r,
        };
        let (text, usage) = done.map_err(|f| explain(&f.said))?;
        #[cfg(feature = "zhtw")]
        let text = if self.zh_tw && req.json_schema.is_none() { crate::zhtw::to_taiwan(&text) } else { text };
        Ok(LlmResponse { text, provider: self.id(), sources: vec![], usage })
    }
}

// ── the one-shot handoff ────────────────────────────────

pub async fn structured(
    dir: &Path,
    model: &str,
    prompt: &str,
    schema: &Value,
) -> Result<Value, String> {
    run(Path::new("codex"), dir, model, prompt, schema).await
}

async fn run(
    bin: &Path,
    dir: &Path,
    model: &str,
    prompt: &str,
    schema: &Value,
) -> Result<Value, String> {
    let io_error = || "無法啟動 Codex，請檢查 CLI 和暫存目錄".to_owned();
    if !valid_model(model) {
        return Err("請提供有效的 Codex 模型 ID".into());
    }
    let dir = dir.canonicalize().map_err(|_| io_error())?;
    if dir.read_dir().map_err(|_| io_error())?.next().is_some() {
        return Err("Codex 只接受空白暫存目錄".into());
    }
    let mut file = std::fs::File::create_new(dir.join("schema.json")).map_err(|_| io_error())?;
    serde_json::to_writer(&mut file, schema).map_err(|_| io_error())?;
    drop(file);
    let _using = crate::cli_updates::using("codex", Duration::from_secs(180));
    let mut child = command(bin)
        .current_dir(&dir)
        .args(exec_args(Some(model), true))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| io_error())?;
    let status = tokio::time::timeout(Duration::from_secs(180), async {
        let mut stdin = child.stdin.take().ok_or_else(io_error)?;
        stdin
            .write_all(prompt.as_bytes())
            .await
            .map_err(|_| io_error())?;
        drop(stdin);
        child.wait().await.map_err(|_| io_error())
    })
    .await
    .map_err(|_| "Codex 逾時，沒有切換模型")??;
    if !status.success() {
        return Err("Codex 未完成，請檢查登入狀態、CLI 版本與模型權限".into());
    }
    let raw = std::fs::read(dir.join("result.json")).map_err(|_| "Codex 沒有輸出")?;
    let result = serde_json::from_slice(&raw).map_err(|_| "Codex 回覆不是 JSON")?;
    crate::json::validate(&result, schema).map_err(|_| "Codex 回覆不符合格式")?;
    Ok(result)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[tokio::test]
    async fn isolated_stdin_and_strict_schema() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("fake");
        fs::write(
            &bin,
            r#"#!/bin/sh
set -eu
case "$*" in *sample_input*) exit 1 ;; esac
test -f schema.json
test ! -e result.json
test "$(cat)" = sample_input
printf '{"ok":true}' > result.json
"#,
        )
        .unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        for (ty, ok) in [("boolean", true), ("integer", false)] {
            let tmp = tempfile::tempdir().unwrap();
            let schema = serde_json::json!({"type":"object","properties":{"ok":{"type":ty}},"required":["ok"]});
            assert_eq!(
                run(&bin, tmp.path(), "demo", "sample_input", &schema)
                    .await
                    .is_ok(),
                ok
            );
            assert!(
                run(&bin, tmp.path(), "demo", "sample_input", &schema)
                    .await
                    .is_err()
            );
        }
    }

    /// A fake `codex`: `login status` succeeds when `signed-in` exists beside it; `exec` leaves
    /// its arguments and stdin there, then plays `mode`.
    fn fake(dir: &Path, mode: &str) -> PathBuf {
        let d = dir.display();
        let body = format!(
            r#"#!/bin/sh
if [ "$1" = login ]; then test -f '{d}/signed-in'; exit $?; fi
printf '%s\n' "$*" >> '{d}/args'
cat > '{d}/stdin'
ls > '{d}/cwd'
env > '{d}/env'
{mode}
"#
        );
        let bin = dir.join("codex");
        fs::write(&bin, body).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        bin
    }

    const OK: &str = r#"printf '{"a":1}' > result.json
printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":7,"output_tokens":3}}'"#;

    #[tokio::test]
    async fn provider_runs_in_an_empty_folder_read_only_and_reports_usage() {
        let d = tempfile::tempdir().unwrap();
        let p = Codex::new(fake(d.path(), OK), None);
        let r = p.send(&LlmRequest::prompt("be brief", "hello")).await.unwrap();
        assert_eq!(r.text, "{\"a\":1}");
        assert_eq!(r.provider, "codex:default");
        assert_eq!(r.usage.unwrap().output_tokens, 3);
        let args = fs::read_to_string(d.path().join("args")).unwrap();
        assert!(args.starts_with("exec --json --ephemeral --ignore-user-config"), "{args}");
        assert!(args.contains("--sandbox read-only") && !args.contains("--model") && !args.contains("--output-schema"), "{args}");
        assert_eq!(fs::read_to_string(d.path().join("stdin")).unwrap(), "be brief\n\nhello");
        assert_eq!(fs::read_to_string(d.path().join("cwd")).unwrap(), "", "an empty folder");
        assert!(!fs::read_to_string(d.path().join("env")).unwrap().contains("CARGO"), "environment cleaned");
        assert!(matches!(p.send(&LlmRequest::prompt("s", "u").web(true)).await, Err(LlmError::Unsupported(..))));
    }

    #[tokio::test]
    async fn provider_passes_a_strict_schema_and_words_any_other() {
        let d = tempfile::tempdir().unwrap();
        let p = Codex::new(fake(d.path(), OK), Some("m-1".into()));
        let closed = serde_json::json!({"type":"object","properties":{"a":{"type":"integer"}},"required":["a"],"additionalProperties":false});
        let open = serde_json::json!({"type":"object","properties":{"a":{"type":"integer"}}});
        p.send(&LlmRequest::prompt("s", "u").json(closed.clone())).await.unwrap();
        let args = fs::read_to_string(d.path().join("args")).unwrap();
        assert!(args.contains("--model m-1 --output-schema schema.json"), "{args}");
        fs::remove_file(d.path().join("args")).unwrap();
        p.send(&LlmRequest::prompt("s", "u").json(open)).await.unwrap();
        assert!(!fs::read_to_string(d.path().join("args")).unwrap().contains("--output-schema"));
        assert!(fs::read_to_string(d.path().join("stdin")).unwrap().contains("matching this JSON Schema"));
        // a schema the service refuses is asked again in words
        let refuse = r#"case "$*" in *--output-schema*) printf '%s\n' '{"type":"error","message":"invalid_json_schema"}'; exit 1;; esac
printf '{"a":1}' > result.json"#;
        let p = Codex::new(fake(d.path(), refuse), None);
        assert_eq!(p.send(&LlmRequest::prompt("s", "u").json(closed)).await.unwrap().text, "{\"a\":1}");
    }

    #[tokio::test]
    async fn provider_errors_are_chinese() {
        let d = tempfile::tempdir().unwrap();
        for (mode, want) in [
            (r#"echo 'Error: Not logged in' >&2; exit 1"#, "Codex 尚未登入"),
            (r#"printf '%s\n' '{"type":"turn.failed","error":{"message":"You have hit your usage limit"}}'; exit 1"#, "用量已到上限"),
            ("exit 0", "沒有文字內容"),
        ] {
            let p = Codex::new(fake(d.path(), mode), None);
            let e = p.send(&LlmRequest::prompt("s", "u")).await.unwrap_err().to_string();
            assert!(e.contains(want), "{e}");
        }
        let mut p = Codex::new(fake(d.path(), "sleep 5"), None);
        p.timeout = Duration::from_millis(100);
        assert!(p.send(&LlmRequest::prompt("s", "u")).await.unwrap_err().to_string().contains("沒有回應"));
    }

    #[tokio::test]
    async fn sign_in_is_asked_once_and_models_come_from_the_cli_file() {
        let d = tempfile::tempdir().unwrap();
        let bin = fake(d.path(), OK);
        assert_eq!(cached_sign_in(&bin), None);
        assert!(!signed_in(&bin).await);
        fs::write(d.path().join("signed-in"), "").unwrap();
        assert!(check_sign_in(&bin).await);
        assert_eq!(cached_sign_in(&bin), Some((true, true)));
        let f = d.path().join("models_cache.json");
        assert!(models(&f).is_empty());
        fs::write(&f, r#"{"models":[{"slug":"m-b","display_name":"B","visibility":"list","priority":2},{"slug":"m-x","visibility":"hide"},{"slug":"m-a","visibility":"list","priority":1}]}"#).unwrap();
        let list: Vec<(String, String)> = models(&f).into_iter().map(|m| (m.id, m.label)).collect();
        assert_eq!(list, [("m-a".into(), "m-a".into()), ("m-b".into(), "B".into())]);
    }

    #[cfg(feature = "zhtw")]
    #[tokio::test]
    async fn zh_tw_skips_json_schema_responses() {
        let d = tempfile::tempdir().unwrap();
        let raw = r#"{"path":"/Users/a/视频/文件夹","tag":"数据"}"#;
        let mode = format!("printf '%s' '{raw}' > result.json");
        let mut p = Codex::new(fake(d.path(), &mode), None);
        p.zh_tw = true;
        let schema = serde_json::json!({
            "type": "object",
            "properties": { "path": { "type": "string" }, "tag": { "type": "string" } },
            "required": ["path", "tag"],
            "additionalProperties": false
        });
        let structured = p.send(&LlmRequest::prompt("s", "u").json(schema)).await.unwrap();
        assert_eq!(structured.text, raw);
        let plain = p.send(&LlmRequest::prompt("s", "u")).await.unwrap();
        assert!(plain.text.contains("影片") && plain.text.contains("資料夾") && plain.text.contains("資料"), "{}", plain.text);
    }
}
