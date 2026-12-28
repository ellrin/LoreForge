//! Google models through the Antigravity CLI (`agy -p`) the user installed and signed into
//! with their own account (subscription), for ONE job only: rewriting a passage (task
//! `polish`; the router refuses `agy:` refs for any task without `agy = true`).
//!
//! - The official `agy` binary does the work; this crate never reads or forwards credentials.
//! - `agy -p` takes its prompt as the flag's own value (`-p=<prompt>`), not on stdin, so the
//!   prompt is one argv element (no shell). The system prompt is written in front of it.
//! - Every call runs in an empty temporary folder, with slash commands off, and the child
//!   starts from the same environment allowlist as the Claude engine.
//! - Every call is `--mode plan`: the CLI is an agent with tools, and this is what denies them
//!   (see [`Agy::args`]); a reply that tried a tool is an error, never a half answer.
//! - No streaming, no web (capabilities say so). Images only when the task opted in with
//!   `agy = true` and `needs.vision = true` ([`Agy::vision`]): they are copied into the empty
//!   folder and named in the prompt (still `--mode plan`, see [`VISION_EXTRA_ARGS`]).
//! - Picture output ([`Agy::generate_image_impl`], task `image = true`): [`IMAGE_MODE`] instead of
//!   plan, the model is asked to save `out.png` in the empty folder, which is collected afterwards.
//! - `agy:selected` ([`resolve_selected`]): the Google model chosen in 模型 settings.
//! - [`ModelLister`] / [`CliLister`]: `agy models`; [`Stored`]: the last list in the cache
//!   folder (`agy-models.json`, wipeable runtime data). Model ids are never hard-coded.
//!
//! Output of `agy -p --output-format json` (observed): `conversation_id`, `status`
//! (`SUCCESS`), `response`, `duration_seconds`, `num_turns`, `usage { input_tokens,
//! output_tokens, thinking_tokens, cache_read_tokens, total_tokens }`. With `--json-schema`
//! the shape was not observed; a `structured_output` object, else `response`, is used.
//!
//! Tested with a fake `agy` executable only ([`fake`]).

use crate::claude_code::ALLOW_ENV;
use crate::error::LlmError;
use crate::image::{self, ImageRequest, ImageResult};
use crate::provider::{LlmProvider, check_request};
use crate::types::{Capabilities, Image, LlmRequest, LlmResponse, Part, Usage};
use base64::Engine as _;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

const NAME: &str = "Google 模型（agy）";

// ── flags that must be verified on a real Mac ───────────
// Everything below is a guess from third-party reports; the CLI could not be run where this was
// written. Adjust here only; nothing else in the crate names these flags.

/// Extra flags a vision call needs so plan mode may read the image files in its own folder
/// (empty = plan mode already allows reading them). Verify on real Mac.
pub const VISION_EXTRA_ARGS: &[&str] = &[];
/// `--mode` of a picture-drawing call: must allow the CLI's image tool and file writing in the
/// working folder. Verify on real Mac.
pub const IMAGE_MODE: &str = "agent";
/// Extra flags a picture call needs (e.g. an auto-approve flag for the image tool); empty until
/// checked. Verify on real Mac.
pub const IMAGE_EXTRA_ARGS: &[&str] = &[];
/// The file the model is asked to write.
pub const IMAGE_OUT_NAME: &str = "out.png";

/// The model name of `agy:selected`.
pub const SELECTED: &str = "selected";

/// `agy:selected`: the saved choice, else the first model of the stored `agy models` list, else
/// a Chinese [`LlmError::NotConfigured`].
pub fn resolve_selected(saved: Option<&str>, stored: Option<&Stored>) -> Result<String, LlmError> {
    if let Some(m) = saved.map(str::trim).filter(|m| !m.is_empty() && *m != SELECTED) {
        return Ok(m.to_string());
    }
    stored
        .and_then(|s| s.models.first())
        .map(|m| m.id.clone())
        .ok_or_else(|| LlmError::NotConfigured("還沒有選 Google 模型，也沒有 agy 的模型清單；請先在「模型」設定選一個".into()))
}

/// The prompt is an argument; keep well under the OS limit.
const MAX_PROMPT_BYTES: usize = 800_000;

/// Binary discovery: `LORE_AGY_BIN`, then PATH, then `~/.local/bin/agy`.
pub fn binary() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LORE_AGY_BIN").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let exe = if cfg!(windows) { "agy.exe" } else { "agy" };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from) {
        dirs.push(home.join(".local/bin"));
    }
    dirs.into_iter().map(|d| d.join(exe)).find(|p| p.is_file())
}

fn command(bin: &Path) -> Command {
    let mut c = Command::new(bin);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    c.env_clear();
    for k in ALLOW_ENV {
        if let Some(v) = std::env::var_os(k) {
            c.env(k, v);
        }
    }
    c.stdin(Stdio::null()).kill_on_drop(true);
    c
}

fn unique() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

fn not_found() -> LlmError {
    LlmError::NotConfigured("找不到 Antigravity CLI（agy），請先安裝並登入".into())
}

pub struct Agy {
    /// Explicit binary (tests); `None` = [`binary`].
    pub bin: Option<PathBuf>,
    /// A model id as `agy models` lists it.
    pub model: String,
    pub effort: Option<String>,
    pub timeout: Duration,
    pub context: u32,
    pub temp_prefix: String,
    /// May read images (still `--mode plan`); set by the router for a task with `needs.vision`.
    pub vision: bool,
    /// May search the web (`--mode auto --sandbox` inside the empty temp folder); set by the
    /// router for a task with `agy = true` and `needs.web = true`.
    pub web: bool,
    /// Timeout of a picture call (default [`image::DEFAULT_TIMEOUT`]).
    pub image_timeout: Duration,
    /// Biggest picture taken (default [`image::MAX_IMAGE_BYTES`]).
    pub max_image_bytes: usize,
    /// Backoff delays between retries on transient network / connection-drop errors.
    /// Empty = no retries; default is `[2s, 5s]` (up to 2 retries).
    pub retry_delays: Vec<Duration>,
}

/// A call's temporary folder, removed when dropped (every path out of a call).
struct Scratch(PathBuf);

impl Scratch {
    fn new(prefix: &str) -> Result<Scratch, LlmError> {
        let dir = std::env::temp_dir().join(format!("{}-{}-{}", prefix, std::process::id(), unique()));
        std::fs::create_dir_all(&dir).map_err(|e| LlmError::Network(NAME.into(), e.to_string()))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ext_of(media_type: &str) -> &'static str {
    match media_type {
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "png",
    }
}

/// The images of a request, in order, as `(file name, image)`: `img1.png`, `img2.jpg`, …
fn request_images(req: &LlmRequest) -> Vec<(String, &Image)> {
    let imgs = req.messages.iter().flat_map(|m| m.content.iter()).filter_map(|p| if let Part::Image(i) = p { Some(i) } else { None });
    imgs.enumerate().map(|(i, img)| (format!("img{}.{}", i + 1, ext_of(&img.media_type)), img)).collect()
}

/// Copy the images into `dir`.
fn write_images(dir: &Path, imgs: &[(String, &Image)]) -> Result<(), LlmError> {
    for (name, img) in imgs {
        let bytes = base64::engine::general_purpose::STANDARD.decode(img.data.as_bytes()).map_err(|e| LlmError::Parse(NAME.into(), format!("圖片資料壞了：{e}")))?;
        std::fs::write(dir.join(name), bytes).map_err(|e| LlmError::Network(NAME.into(), e.to_string()))?;
    }
    Ok(())
}

/// The sentence that points the model at the image files.
fn image_note(imgs: &[(String, &Image)]) -> String {
    let names: Vec<String> = imgs.iter().map(|(n, _)| format!("./{n}")).collect();
    format!("The images for this request are files in the working folder: {}. Read each one (in this order) before answering.", names.join(", "))
}

impl Agy {
    pub fn new(model: impl Into<String>) -> Agy {
        Agy {
            bin: None,
            model: model.into(),
            effort: None,
            timeout: Duration::from_secs(600),
            context: 1_000_000,
            temp_prefix: "lore-llm-agy".into(),
            vision: false,
            web: false,
            image_timeout: image::DEFAULT_TIMEOUT,
            max_image_bytes: image::MAX_IMAGE_BYTES,
            retry_delays: vec![Duration::from_secs(2), Duration::from_secs(5)],
        }
    }

    /// Command-line arguments for one call. The prompt is the value of `-p=`.
    ///
    /// `--mode plan` is what makes this a model and not an agent: `agy -p` has tools (read and
    /// write files, shell commands, the web) and without it uses them unasked, on any path, also
    /// with `--sandbox`. In plan mode a print-mode call cannot ask for permission, so every tool
    /// is denied (`denied_actions` in the output, read by [`parse_output`]). Checked on the real
    /// CLI: reading a file outside the folder, writing one, listing a folder, a shell command and
    /// a web fetch were each denied, a plain answer and a `--json-schema` answer were not affected.
    pub fn args(&self, req: &LlmRequest) -> Vec<String> {
        let mut prompt = if req.system.trim().is_empty() { req.flatten() } else { format!("{}\n\n{}", req.system.trim(), req.flatten()) };
        let imgs = if self.vision { request_images(req) } else { vec![] };
        if !imgs.is_empty() {
            prompt = format!("{}\n\n{prompt}", image_note(&imgs));
        }
        let mode = if self.web && req.web_search { "auto" } else { "plan" };
        let mut a = self.base_args(prompt, mode);
        if self.web && req.web_search {
            a.push("--sandbox".into());
        }
        if self.vision {
            a.extend(VISION_EXTRA_ARGS.iter().map(|x| x.to_string()));
        }
        // AGY model IDs like `gemini-4-neon-low` / `gemini-4-hydrogen-medium` already encode
        // their effort level; passing `--effort` alongside them causes `agy` to reject the call.
        let model_has_effort = ["-low", "-medium", "-high", "-xhigh", "-max"].iter().any(|s| self.model.ends_with(s));
        if !model_has_effort
            && let Some(e) = req.effort.as_ref().or(self.effort.as_ref())
        {
            a.extend(["--effort".into(), e.clone()]);
        }
        if let Some(schema) = &req.json_schema {
            a.push(format!("--json-schema={schema}"));
        }
        a
    }

    fn base_args(&self, prompt: String, mode: &str) -> Vec<String> {
        vec![format!("-p={prompt}"), "--output-format".into(), "json".into(), "--disable-slash-commands".into(), "--mode".into(), mode.into(), "--model".into(), self.model.clone()]
    }

    fn binary_or_err(&self) -> Result<PathBuf, LlmError> {
        self.bin.clone().filter(|p| p.is_file()).or_else(|| if self.bin.is_none() { binary() } else { None }).ok_or_else(not_found)
    }

    /// Run the CLI in `dir`; stdout, stderr, success.
    async fn run(&self, bin: &Path, dir: &Path, args: Vec<String>, timeout: Duration) -> Result<(Vec<u8>, Vec<u8>, bool), LlmError> {
        let mut c = command(bin);
        c.current_dir(dir).args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = c.spawn().map_err(|e| LlmError::Network(NAME.into(), format!("無法啟動 agy：{e}")))?;
        let out = tokio::time::timeout(timeout, child.wait_with_output())
            .await
            .map_err(|_| LlmError::Network(NAME.into(), format!("超過 {} 秒沒有回應", timeout.as_secs())))?
            .map_err(|e| LlmError::Network(NAME.into(), e.to_string()))?;
        Ok((out.stdout, out.stderr, out.status.success()))
    }

    /// Draw a picture: the call runs in an empty temp folder ([`IMAGE_MODE`]), the model is asked
    /// to save [`IMAGE_OUT_NAME`] there, and the picture is collected afterwards (`out.png`, else the
    /// largest one). The folder is always removed. **Not tested on real hardware.**
    pub async fn generate_image_impl(&self, req: &ImageRequest) -> Result<ImageResult, LlmError> {
        let bin = self.binary_or_err()?;
        let prompt = format!("{}\n\nDraw this picture with your image tool and save it as {IMAGE_OUT_NAME} in the current working folder. Do not write any other file.", req.prompt.trim());
        if prompt.len() > MAX_PROMPT_BYTES {
            return Err(LlmError::Unsupported(NAME.into(), "這麼長的文字".into()));
        }
        let mut args = self.base_args(prompt, IMAGE_MODE);
        args.extend(IMAGE_EXTRA_ARGS.iter().map(|x| x.to_string()));
        let _using = crate::cli_updates::using("agy", 2 * self.image_timeout);
        self.with_retry(|| {
            let bin = bin.clone();
            let args = args.clone();
            async move {
                let scratch = Scratch::new(&self.temp_prefix)?;
                let (stdout, stderr, ok) = self.run(&bin, &scratch.0, args, self.image_timeout).await?;
                // tool denials are not an error here: the pictures decide
                let (text, _) = parse_output_with(&stdout, &stderr, ok, false)?;
                match collect_images(&scratch.0, self.max_image_bytes)? {
                    Some((bytes, mime)) => Ok(ImageResult { bytes, mime: mime.into() }),
                    None => {
                        let said: String = text.trim().chars().take(300).collect();
                        Err(LlmError::Parse(NAME.into(), if said.is_empty() { "沒有產生圖片檔".into() } else { format!("沒有產生圖片檔；agy 回覆：{said}") }))
                    }
                }
            }
        })
        .await
    }

    /// Run `op` and retry transient network / connection-drop errors with exponential backoff.
    async fn with_retry<T, F, Fut>(&self, mut op: F) -> Result<T, LlmError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, LlmError>>,
    {
        let mut attempt = 0;
        loop {
            match op().await {
                Ok(v) => return Ok(v),
                Err(err) => {
                    let Some(&delay) = self.retry_delays.get(attempt) else {
                        return Err(err);
                    };
                    if !is_retryable_error(&err) {
                        return Err(err);
                    }
                    attempt += 1;
                    tokio::time::sleep(delay).await;
                }
            }
        }
    }
}

/// The picture a call left in `dir`: `out.png`, else the largest png / jpg / webp. Over `cap` bytes is an error.
fn collect_images(dir: &Path, cap: usize) -> Result<Option<(Vec<u8>, &'static str)>, LlmError> {
    let io = |e: std::io::Error| LlmError::Network(NAME.into(), e.to_string());
    let mut best: Option<((bool, u64), PathBuf, &'static str)> = None;
    for e in std::fs::read_dir(dir).map_err(io)?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(mime) = image::mime_of_name(&name) else { continue };
        let Ok(md) = e.metadata() else { continue };
        if !md.is_file() || md.len() == 0 {
            continue;
        }
        let key = (name == IMAGE_OUT_NAME, md.len());
        if best.as_ref().is_none_or(|b| key > b.0) {
            best = Some((key, e.path(), mime));
        }
    }
    let Some(((_, len), path, mime)) = best else { return Ok(None) };
    if len as usize > cap {
        return Err(LlmError::Parse(NAME.into(), format!("圖片超過 {} MB 上限", cap / (1024 * 1024))));
    }
    Ok(Some((std::fs::read(path).map_err(io)?, mime)))
}

#[async_trait]
impl LlmProvider for Agy {
    fn id(&self) -> String {
        format!("agy:{}", self.model)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { json: true, vision: self.vision, web: self.web, streaming: false, context: self.context, needs_network: true }
    }

    async fn send(&self, req: &LlmRequest) -> Result<LlmResponse, LlmError> {
        check_request(NAME, &self.capabilities(), req)?;
        let bin = self.binary_or_err()?;
        let args = self.args(req);
        if args[0].len() > MAX_PROMPT_BYTES {
            return Err(LlmError::Unsupported(NAME.into(), "這麼長的文字".into()));
        }
        let _using = crate::cli_updates::using("agy", 2 * self.timeout);
        let imgs = if self.vision { request_images(req) } else { vec![] };
        let strict = !(self.web && req.web_search);
        self.with_retry(|| {
            let bin = bin.clone();
            let args = args.clone();
            let imgs = &imgs;
            async move {
                let scratch = Scratch::new(&self.temp_prefix)?;
                if !imgs.is_empty() {
                    write_images(&scratch.0, imgs)?;
                }
                let (stdout, stderr, ok) = self.run(&bin, &scratch.0, args, self.timeout).await?;
                let (text, usage) = parse_output_with(&stdout, &stderr, ok, strict)?;
                let sources = if self.web && req.web_search { extract_web_sources(&text) } else { vec![] };
                Ok(LlmResponse { text, provider: self.id(), sources, usage })
            }
        })
        .await
    }

    async fn generate_image(&self, req: &ImageRequest) -> Result<ImageResult, LlmError> {
        self.generate_image_impl(req).await
    }
}

/// Extract `WebSource` entries from an AGY web-search reply (JSON `pages` / `sources` array,
/// or fallback `https://` URLs in text) so `complete_json_web` receives verified sources.
fn extract_web_sources(text: &str) -> Vec<crate::types::WebSource> {
    let mut out: Vec<crate::types::WebSource> = Vec::new();
    fn push(out: &mut Vec<crate::types::WebSource>, url: &str, title: &str) {
        let u = url.trim().trim_end_matches(|c: char| matches!(c, ')' | ']' | ',' | '.' | '"' | '\''));
        if (u.starts_with("https://") || u.starts_with("http://")) && !out.iter().any(|x| x.url == u) {
            out.push(crate::types::WebSource { url: u.to_string(), title: title.trim().to_string() });
        }
    }
    if let Some(v) = crate::json::extract_json(text) {
        for key in ["pages", "sources"] {
            if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
                for item in arr {
                    if let Some(u) = item.as_str() {
                        push(&mut out, u, "");
                    } else if let Some(u) = item.get("url").and_then(|x| x.as_str()) {
                        let t = item.get("title").and_then(|x| x.as_str()).unwrap_or("");
                        push(&mut out, u, t);
                    }
                }
            }
        }
    }
    if out.is_empty() {
        for tok in text.split_whitespace() {
            if let Some(i) = tok.find("https://").or_else(|| tok.find("http://")) {
                push(&mut out, &tok[i..], "");
            }
        }
    }
    out
}

/// The `--output-format json` result.
pub fn parse_output(stdout: &[u8], stderr: &[u8], ok: bool) -> Result<(String, Option<Usage>), LlmError> {
    parse_output_with(stdout, stderr, ok, true)
}

fn is_auth_message(low: &str) -> bool {
    ["login", "sign in", "sign-in", "not logged in", "auth", "unauthorized", "unauthenticated"]
        .iter()
        .any(|k| low.contains(k))
}

fn is_cancel_message(low: &str) -> bool {
    ["cancel", "interrupted", "sigint", "aborted by user", "user abort"]
        .iter()
        .any(|k| low.contains(k))
}

fn is_connection_drop_message(low: &str) -> bool {
    [
        "connection reset",
        "connection refused",
        "connection closed",
        "connection dropped",
        "connection lost",
        "connection aborted",
        "connection timed out",
        "econnreset",
        "econnrefused",
        "etimedout",
        "enotfound",
        "epipe",
        "ehostunreach",
        "enetunreach",
        "eai_again",
        "socket hang up",
        "broken pipe",
        "unexpected eof",
        "early eof",
        "network error",
        "network is unreachable",
        "fetch failed",
        "timed out",
        "timeout",
        "disconnected",
        "stream closed",
        "reset by peer",
        "transport error",
        "service unavailable",
        "bad gateway",
        "gateway timeout",
        "502",
        "503",
        "504",
        "429",
    ]
    .iter()
    .any(|k| low.contains(k))
}

fn is_retryable_error(err: &LlmError) -> bool {
    match err {
        LlmError::Network(_, msg) => {
            let low = msg.to_lowercase();
            !is_auth_message(&low) && !is_cancel_message(&low)
        }
        LlmError::Api(_, status, msg) => {
            let low = msg.to_lowercase();
            !is_auth_message(&low)
                && !is_cancel_message(&low)
                && (*status == 429 || *status == 529 || *status >= 500 || is_connection_drop_message(&low))
        }
        _ => false,
    }
}

/// [`parse_output`]; with `strict` false a reply that tried a tool, or has no text, is not an
/// error (a picture call: the files decide).
pub fn parse_output_with(stdout: &[u8], stderr: &[u8], ok: bool, strict: bool) -> Result<(String, Option<Usage>), LlmError> {
    let err_text = || {
        let e = String::from_utf8_lossy(stderr);
        let e = e.trim();
        if e.is_empty() { String::from_utf8_lossy(stdout).trim().chars().take(300).collect::<String>() } else { e.chars().take(300).collect() }
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(stdout) else {
        let e = err_text();
        let low = e.to_lowercase();
        if is_auth_message(&low) {
            return Err(LlmError::NotConfigured("Antigravity CLI（agy）尚未登入".into()));
        }
        if is_cancel_message(&low) {
            return Err(LlmError::Api(NAME.into(), 0, e));
        }
        if is_connection_drop_message(&low) || (!ok && e.is_empty()) {
            return Err(LlmError::Network(NAME.into(), if e.is_empty() { "agy 連線中斷（沒有回傳結果）".into() } else { e }));
        }
        return Err(LlmError::Parse(NAME.into(), if e.is_empty() { "agy 沒有回傳結果".into() } else { e }));
    };
    let status = v.get("status").and_then(|s| s.as_str()).unwrap_or("SUCCESS");
    let response = v.get("response").and_then(|r| r.as_str()).unwrap_or_default().to_string();
    if !ok || !status.eq_ignore_ascii_case("SUCCESS") {
        let msg = if response.is_empty() { v.get("error").and_then(|e| e.as_str()).map(String::from).unwrap_or_else(|| status.to_string()) } else { response };
        let low = msg.to_lowercase();
        if is_auth_message(&low) {
            return Err(LlmError::NotConfigured("Antigravity CLI（agy）尚未登入".into()));
        }
        if !is_cancel_message(&low) && is_connection_drop_message(&low) {
            return Err(LlmError::Network(NAME.into(), msg));
        }
        return Err(LlmError::Api(NAME.into(), 0, msg));
    }
    // the model tried a tool (a file, a command, the web) and was refused: no answer of its own
    if let Some(denied) = v.get("denied_actions").and_then(|d| d.as_array()).filter(|d| strict && !d.is_empty()) {
        let what: Vec<&str> = denied.iter().filter_map(|a| a.get("action").and_then(|x| x.as_str())).collect();
        return Err(LlmError::Api(NAME.into(), 0, format!("模型想使用工具（{}），已拒絕；Google 模型在這裡只能回答文字", what.join("、"))));
    }
    let usage = v.get("usage").map(|u| Usage {
        input_tokens: u.get("input_tokens").and_then(|n| n.as_u64()).unwrap_or(0),
        output_tokens: u.get("output_tokens").and_then(|n| n.as_u64()).unwrap_or(0),
    });
    if let Some(s) = v.get("structured_output").filter(|s| s.is_object() || s.is_array()) {
        return Ok((s.to_string(), usage));
    }
    if strict && response.trim().is_empty() {
        return Err(LlmError::Parse(NAME.into(), "沒有文字內容".into()));
    }
    Ok((response, usage))
}

// ── the model list ──────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub label: String,
}

/// `<id>\t<label>` lines; anything else (the "Fetching…" line) is skipped.
pub fn parse_models(stdout: &str) -> Vec<ModelInfo> {
    let mut out: Vec<ModelInfo> = Vec::new();
    for line in stdout.lines() {
        let Some((id, label)) = line.split_once('\t') else { continue };
        let (id, label) = (id.trim(), label.trim());
        if id.is_empty() || id.contains(char::is_whitespace) || out.iter().any(|m| m.id == id) {
            continue;
        }
        out.push(ModelInfo { id: id.into(), label: if label.is_empty() { id.into() } else { label.into() } });
    }
    out
}

/// Runs `agy models` (replaced by a fake in tests).
#[async_trait]
pub trait ModelLister: Send + Sync {
    /// Is the CLI installed.
    fn installed(&self) -> bool;
    async fn list(&self) -> Result<Vec<ModelInfo>, String>;
}

/// The real CLI.
#[derive(Debug, Clone, Default)]
pub struct CliLister {
    /// Explicit binary; `None` = [`binary`].
    pub bin: Option<PathBuf>,
}

impl CliLister {
    fn bin(&self) -> Option<PathBuf> {
        self.bin.clone().filter(|p| p.is_file()).or_else(|| if self.bin.is_none() { binary() } else { None })
    }
}

#[async_trait]
impl ModelLister for CliLister {
    fn installed(&self) -> bool {
        self.bin().is_some()
    }

    async fn list(&self) -> Result<Vec<ModelInfo>, String> {
        let bin = self.bin().ok_or("找不到 Antigravity CLI（agy）")?;
        let mut c = command(&bin);
        c.arg("models").stdout(Stdio::piped()).stderr(Stdio::piped());
        let out = tokio::time::timeout(Duration::from_secs(60), c.output())
            .await
            .map_err(|_| "agy models 超過 60 秒沒有回應".to_string())?
            .map_err(|e| format!("無法啟動 agy：{e}"))?;
        let models = parse_models(&String::from_utf8_lossy(&out.stdout));
        if !out.status.success() || models.is_empty() {
            let e = String::from_utf8_lossy(&out.stderr);
            return Err(if e.trim().is_empty() { "agy 沒有列出模型，請確認已登入".into() } else { e.trim().chars().take(200).collect() });
        }
        Ok(models)
    }
}

/// The last listing, kept in the cache folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    /// Unix seconds of the listing.
    pub checked: u64,
    pub models: Vec<ModelInfo>,
    /// Ids that were not in the list before this one.
    #[serde(default)]
    pub new: Vec<String>,
}

pub const FILE: &str = "agy-models.json";

/// `<cache>/LoreForge/agy-models.json` (`LOREFORGE_CACHE` moves it).
pub fn default_path() -> Option<PathBuf> {
    lore_home::ports::cache_dir().map(|d| d.join(FILE))
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Stored {
    pub fn load(path: &Path) -> Option<Stored> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let dir = path.parent().ok_or_else(|| std::io::Error::other("no cache folder"))?;
        std::fs::create_dir_all(dir)?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(FILE);
        let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, path)
    }

    /// The listing after `fresh` came back: `new` = ids absent from `previous` (nothing is
    /// new when there was no previous list).
    pub fn after(previous: Option<&Stored>, fresh: Vec<ModelInfo>, at: u64) -> Stored {
        let new = match previous {
            Some(p) => fresh.iter().filter(|m| !p.models.iter().any(|o| o.id == m.id)).map(|m| m.id.clone()).collect(),
            None => vec![],
        };
        Stored { checked: at, models: fresh, new }
    }

    /// Older than `max_age` seconds at `at`.
    pub fn stale(&self, at: u64, max_age: u64) -> bool {
        at.saturating_sub(self.checked) >= max_age
    }
}

/// A stand-in `agy` for offline tests (Unix shells only). `models` prints `models.txt` (or fails
/// without it); `-p` records its arguments in `last-args` and the working folder's entry count in
/// `cwd-entries` (their names and sizes in `cwd-list`, the folder in `last-cwd`), drops the files
/// listed in `drop-files.txt` (`<name> <bytes>` lines) into it, then prints `reply.json` (default: an `OK` reply).
#[cfg(unix)]
pub mod fake {
    use std::path::{Path, PathBuf};

    pub fn write(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        let d = dir.display();
        let script = format!(
            r#"#!/bin/sh
D="{d}"
if [ "$1" = "models" ]; then
  [ -f "$D/models.txt" ] || {{ echo "not signed in" >&2; exit 1; }}
  echo "Fetching available models..."; cat "$D/models.txt"; exit 0
fi
printf '%s\n' "$@" > "$D/last-args"
ls -A | wc -l | tr -d ' ' > "$D/cwd-entries"
for f in * .[!.]*; do [ -f "$f" ] && printf '%s %s\n' "$f" "$(wc -c < "$f" | tr -d ' ')"; done > "$D/cwd-list"
pwd > "$D/last-cwd"
if [ -f "$D/drop-files.txt" ]; then
  while read -r n sz; do {{ printf '\211PNG\r\n'; head -c "$sz" /dev/zero; }} > "$n"; done < "$D/drop-files.txt"
fi
env | cut -d= -f1 | sort > "$D/last-env-names"
if [ -f "$D/reply.json" ]; then cat "$D/reply.json"; else
  printf '{{"conversation_id":"x","status":"SUCCESS","response":"OK\\n","num_turns":1,"usage":{{"input_tokens":3,"output_tokens":1}}}}'
fi
"#
        );
        // Never let a PATH scan mistake a test fixture for the installed CLI.
        let path = dir.join("lore-test-google-cli");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_reply_that_tried_a_tool_is_an_error() {
        let out = br#"{"status":"SUCCESS","response":"","denied_actions":[{"action":"read_file","display_name":"ReadFile"}]}"#;
        let e = parse_output(out, b"", true).unwrap_err().to_string();
        assert!(e.contains("read_file") && e.contains("已拒絕"), "{e}");
        let ok = br#"{"status":"SUCCESS","response":"fine","denied_actions":[]}"#;
        assert_eq!(parse_output(ok, b"", true).unwrap().0, "fine");
    }

    #[test]
    fn args_pass_the_prompt_as_one_argument_and_the_schema() {
        let mut p = Agy::new("some-model");
        p.effort = Some("low".into());
        let req = LlmRequest::prompt("sys", "text with $(rm -rf x) and \"quotes\"").json(json!({"type":"object"}));
        let a = p.args(&req);
        assert_eq!(a[0], "-p=sys\n\ntext with $(rm -rf x) and \"quotes\"");
        let has = |k: &str, v: &str| a.windows(2).any(|w| w[0] == k && w[1] == v);
        assert!(has("--output-format", "json") && has("--model", "some-model") && has("--effort", "low"));
        assert!(a.contains(&"--disable-slash-commands".to_string()));
        // regression guard: without plan mode the CLI reads files and runs commands unasked
        assert!(has("--mode", "plan"), "every call denies the CLI's tools");
        assert!(!a.iter().any(|x| x == "--dangerously-skip-permissions" || x == "--add-dir" || x.starts_with("--add-dir=")));
        assert!(a.contains(&r#"--json-schema={"type":"object"}"#.to_string()));
        assert!(!p.args(&LlmRequest::prompt("", "u")).iter().any(|x| x.starts_with("--json-schema")));
    }

    #[test]
    fn capabilities_say_no_to_images_web_and_streaming() {
        let c = Agy::new("m").capabilities();
        assert!(c.json && !c.vision && !c.web && !c.streaming && c.needs_network);
    }

    #[test]
    fn reads_the_observed_output_shape_and_errors() {
        let ok = br#"{"conversation_id":"c","status":"SUCCESS","response":"OK\n","duration_seconds":2.6,"num_turns":1,"usage":{"input_tokens":9406,"output_tokens":1,"thinking_tokens":0,"cache_read_tokens":0,"total_tokens":9407}}"#;
        let (t, u) = parse_output(ok, b"", true).unwrap();
        assert_eq!(t, "OK\n");
        assert_eq!(u, Some(Usage { input_tokens: 9406, output_tokens: 1 }));
        assert!(parse_output(br#"{"status":"ERROR","response":"quota"}"#, b"", true).unwrap_err().to_string().contains("quota"));
        assert!(matches!(parse_output(b"", b"please sign in first", false), Err(LlmError::NotConfigured(_))));
        assert!(matches!(parse_output(b"garbage", b"boom", false), Err(LlmError::Parse(..))));
        assert_eq!(parse_output(br#"{"status":"SUCCESS","response":"","structured_output":{"a":1}}"#, b"", true).unwrap().0, r#"{"a":1}"#);
    }

    #[test]
    fn parses_the_model_list() {
        let m = parse_models("Fetching available models...\nalpha-1\tAlpha One\nbeta-2\tBeta (High)\nalpha-1\tdup\n\n");
        assert_eq!(m, vec![ModelInfo { id: "alpha-1".into(), label: "Alpha One".into() }, ModelInfo { id: "beta-2".into(), label: "Beta (High)".into() }]);
    }

    #[test]
    fn new_ids_are_those_missing_from_the_previous_list() {
        let m = |id: &str| ModelInfo { id: id.into(), label: id.into() };
        let first = Stored::after(None, vec![m("a")], 10);
        assert!(first.new.is_empty(), "the first list has no previous one");
        let second = Stored::after(Some(&first), vec![m("a"), m("b")], 20);
        assert_eq!(second.new, ["b"]);
        assert!(second.stale(20 + 86_400, 86_400) && !second.stale(21, 86_400));
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub").join(FILE);
        second.save(&p).unwrap();
        assert_eq!(Stored::load(&p), Some(second));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn fake_cli_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake::write(dir.path());
        let lister = CliLister { bin: Some(bin.clone()) };
        assert!(lister.installed());
        assert!(lister.list().await.is_err(), "not signed in: no list");
        std::fs::write(dir.path().join("models.txt"), "m-1\tModel One\nm-2\tModel Two\n").unwrap();
        assert_eq!(lister.list().await.unwrap().len(), 2);

        let mut p = Agy::new("m-1");
        p.bin = Some(bin);
        let r = p.send(&LlmRequest::prompt("sys", "the passage")).await.unwrap();
        assert_eq!((r.text.as_str(), r.provider.as_str()), ("OK\n", "agy:m-1"));
        assert_eq!(r.usage, Some(Usage { input_tokens: 3, output_tokens: 1 }));
        assert_eq!(std::fs::read_to_string(dir.path().join("cwd-entries")).unwrap().trim(), "0", "runs in an empty folder");
        let names = std::fs::read_to_string(dir.path().join("last-env-names")).unwrap();
        for n in names.lines() {
            assert!(ALLOW_ENV.contains(&n) || ["PWD", "SHLVL", "_", "OLDPWD"].contains(&n), "{n} reached agy");
        }
    }

    #[tokio::test]
    async fn missing_cli_and_unsupported_requests_are_refused_before_spawning() {
        let mut p = Agy::new("m");
        p.bin = Some("/nonexistent/agy".into());
        assert!(matches!(p.send(&LlmRequest::prompt("s", "u")).await, Err(LlmError::NotConfigured(_))));
        assert!(matches!(p.send(&LlmRequest::prompt("s", "u").web(true)).await, Err(LlmError::Unsupported(..))));
    }

    // ── agy:selected, vision, web ───────────────────────

    fn listed(ids: &[&str]) -> Stored {
        Stored { checked: 1, models: ids.iter().map(|i| ModelInfo { id: (*i).into(), label: (*i).into() }).collect(), new: vec![] }
    }

    /// A factory over a fake agy and a stored model list in `dir`.
    #[cfg(unix)]
    fn factory(dir: &Path, ids: &[&str]) -> crate::router::StandardFactory {
        let mut f = crate::router::StandardFactory::new(crate::Catalog::bundled());
        f.agy_bin = Some(fake::write(dir));
        if !ids.is_empty() {
            let file = dir.join("agy-models.json");
            listed(ids).save(&file).unwrap();
            f.agy_models_file = Some(file);
        } else {
            f.agy_models_file = Some(dir.join("none.json"));
        }
        f
    }

    #[cfg(unix)]
    fn spec_for(agy: bool, needs: crate::types::Needs) -> crate::router::TaskSpec {
        let mut t = crate::router::TaskTable::parse("[task.t]\ndefault = \"claude:sonnet\"\nagy = true\n").unwrap().task.remove("t").unwrap();
        t.agy = agy;
        t.needs = needs;
        t
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agy_selected_resolution() {
        use crate::router::{ModelRef, ProviderFactory};
        // the pure rule: the saved pick wins (also when the list does not show it), else the first listed
        assert_eq!(resolve_selected(Some(" m-2 "), Some(&listed(&["m-1", "m-2"]))).unwrap(), "m-2");
        assert_eq!(resolve_selected(Some("gone"), Some(&listed(&["m-1"]))).unwrap(), "gone");
        assert_eq!(resolve_selected(Some("  "), Some(&listed(&["z-9", "a-1"]))).unwrap(), "z-9", "list order; a blank pick is no pick");
        assert!(matches!(resolve_selected(None, None), Err(LlmError::NotConfigured(_))));
        assert!(matches!(resolve_selected(None, Some(&listed(&[]))), Err(LlmError::NotConfigured(_))));
        // the factory: the stored list's first model, none = not configured
        let sel = ModelRef::parse("agy:selected").unwrap();
        let d = tempfile::tempdir().unwrap();
        let f = factory(d.path(), &["m-1", "m-2"]);
        assert_eq!(f.make(&sel, &spec_for(true, Default::default())).await.unwrap().id(), "agy:m-1");
        let d2 = tempfile::tempdir().unwrap();
        let e = factory(d2.path(), &[]).make(&sel, &spec_for(true, Default::default())).await.err().unwrap();
        assert!(e.contains("尚未設定") && e.contains("Google"), "{e}");
        // the shared settings' pick is written into the ref before the factory sees it
        let s = crate::shared::EngineSettings::default().with_google_model(Some("m-2"));
        let plan = crate::router::plan("t", &spec_for(true, Default::default()), Some("agy:selected".into()), &crate::router::RouteOptions::default(), Some(&s));
        assert_eq!(plan.candidates[0], "agy:m-2");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agy_vision_allowed_only_with_opt_in() {
        use crate::router::{RouteError, RouteOptions, Router, TaskTable};
        let d = tempfile::tempdir().unwrap();
        let t = TaskTable::parse(
            "[task.plain]\ndefault = \"claude:sonnet\"\nneeds = { vision = true }\n\
             [task.see]\ndefault = \"claude:sonnet\"\nagy = true\nneeds = { vision = true }\n\
             [task.text]\ndefault = \"claude:sonnet\"\nagy = true\n",
        )
        .unwrap();
        let r = Router::new(t, factory(d.path(), &["m-1"])).with_settings(crate::shared::EngineSettings::default());
        let only = RouteOptions::only("agy:m-1");
        // no opt-in: still refused
        assert!(matches!(r.provider_for_with("plain", &only).await.unwrap_err(), RouteError::AgyNotAllowed { .. }));
        assert!(!r.task("plain").unwrap().takes("agy:m-1"));
        // agy = true + needs.vision: reads images
        let p = r.provider_for_with("see", &only).await.unwrap().provider;
        assert!(p.capabilities().vision && p.id() == "agy:m-1");
        assert!(r.task("see").unwrap().takes("agy:m-1"));
        // agy = true without needs.vision: still text only, and a request with an image is refused
        let p = r.provider_for_with("text", &only).await.unwrap().provider;
        assert!(!p.capabilities().vision);
        let req = LlmRequest::prompt("s", "u").image(Image::from_bytes("image/png", b"x"));
        assert!(matches!(p.send(&req).await, Err(LlmError::Unsupported(..))));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agy_vision_copies_images_into_temp_dir() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Agy::new("m-1");
        p.bin = Some(fake::write(dir.path()));
        p.vision = true;
        let req = LlmRequest::prompt("sys", "what is in them?").image(Image::from_bytes("image/jpeg", b"defgh")).image(Image::from_bytes("image/png", b"abc"));
        p.send(&req).await.unwrap();
        let list = std::fs::read_to_string(dir.path().join("cwd-list")).unwrap();
        let mut lines: Vec<&str> = list.lines().collect();
        lines.sort();
        // images keep the order they were added in
        assert_eq!(lines, ["img1.jpg 5", "img2.png 3"], "the call's folder held the images");
        let args = std::fs::read_to_string(dir.path().join("last-args")).unwrap();
        assert!(args.contains("./img1.jpg, ./img2.png") && args.contains("what is in them?"), "{args}");
        let has = |k: &str, v: &str| args.lines().collect::<Vec<_>>().windows(2).any(|w| w[0] == k && w[1] == v);
        assert!(has("--mode", "plan"), "still plan mode: {args}");
        let cwd = std::fs::read_to_string(dir.path().join("last-cwd")).unwrap();
        assert!(!Path::new(cwd.trim()).exists(), "the folder is removed");
        // without vision nothing is copied and the prompt is untouched
        let mut q = Agy::new("m-1");
        q.bin = p.bin.clone();
        q.send(&LlmRequest::prompt("sys", "plain")).await.unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("cwd-entries")).unwrap().trim(), "0");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agy_web_requires_opt_in_and_uses_sandboxed_auto_mode() {
        use crate::router::{RouteOptions, Router, TaskTable};
        let d = tempfile::tempdir().unwrap();
        let t = TaskTable::parse("[task.net]\ndefault = \"claude:sonnet\"\nagy = true\nneeds = { vision = true, web = true }\n").unwrap();
        let r = Router::new(t, factory(d.path(), &["m-1"])).with_settings(crate::shared::EngineSettings::default());
        assert!(r.task("net").unwrap().takes("agy:m-1"), "a web task with agy = true accepts agy");
        let chosen = r.provider_for_with("net", &RouteOptions::only("agy:m-1")).await.unwrap();
        assert!(chosen.provider.capabilities().web);
        // default Agy::new still refuses web_search until enabled
        let mut p = Agy::new("m");
        p.vision = true;
        p.bin = Some(fake::write(d.path()));
        assert!(matches!(p.send(&LlmRequest::prompt("s", "u").web(true)).await, Err(LlmError::Unsupported(..))));
        assert!(!p.capabilities().web);
        // when web is enabled, args switch to --mode auto --sandbox
        p.web = true;
        let args = p.args(&LlmRequest::prompt("s", "u").web(true));
        assert!(args.windows(2).any(|w| w == ["--mode", "auto"]) && args.iter().any(|x| x == "--sandbox"), "{args:?}");
    }

    #[cfg(unix)]
    fn write_script(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("agy-retry-test");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn retries_transient_network_and_connection_drops_then_succeeds() {
        let d = tempfile::tempdir().unwrap();
        let count_file = d.path().join("calls");
        let bin = write_script(
            d.path(),
            &format!(
                "#!/bin/sh\n\
                 C=$(($(cat \"{cf}\" 2>/dev/null || echo 0) + 1))\n\
                 printf '%s' \"$C\" > \"{cf}\"\n\
                 if [ \"$C\" -le 2 ]; then\n\
                   echo \"connection reset by peer\" >&2\n\
                   exit 1\n\
                 fi\n\
                 printf '{{\"status\":\"SUCCESS\",\"response\":\"recovered\",\"num_turns\":1}}'\n",
                cf = count_file.display()
            ),
        );
        let mut p = Agy::new("m-1");
        assert_eq!(p.retry_delays, vec![Duration::from_secs(2), Duration::from_secs(5)]);
        p.bin = Some(bin);
        p.retry_delays = vec![Duration::from_millis(10), Duration::from_millis(20)];
        let r = p.send(&LlmRequest::prompt("s", "u")).await.unwrap();
        assert_eq!(r.text, "recovered");
        assert_eq!(std::fs::read_to_string(&count_file).unwrap(), "3");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stops_after_max_retries_on_persistent_network_failure() {
        let d = tempfile::tempdir().unwrap();
        let count_file = d.path().join("calls");
        let bin = write_script(
            d.path(),
            &format!(
                "#!/bin/sh\n\
                 C=$(($(cat \"{cf}\" 2>/dev/null || echo 0) + 1))\n\
                 printf '%s' \"$C\" > \"{cf}\"\n\
                 echo \"ECONNRESET socket hang up\" >&2\n\
                 exit 1\n",
                cf = count_file.display()
            ),
        );
        let mut p = Agy::new("m-1");
        p.bin = Some(bin);
        p.retry_delays = vec![Duration::from_millis(10), Duration::from_millis(20)];
        let err = p.send(&LlmRequest::prompt("s", "u")).await.unwrap_err();
        assert!(matches!(err, LlmError::Network(..)), "{err:?}");
        assert_eq!(std::fs::read_to_string(&count_file).unwrap(), "3", "1 initial + 2 retries");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn does_not_retry_auth_cancellation_or_permanent_errors() {
        for (label, stderr, stdout, check_auth) in [
            ("auth", "please sign in first", "", true),
            ("cancel", "cancelled by user", "", false),
            ("quota", "", r#"{"status":"ERROR","response":"quota exceeded"}"#, false),
        ] {
            let d = tempfile::tempdir().unwrap();
            let count_file = d.path().join("calls");
            let bin = write_script(
                d.path(),
                &format!(
                    "#!/bin/sh\n\
                     C=$(($(cat \"{cf}\" 2>/dev/null || echo 0) + 1))\n\
                     printf '%s' \"$C\" > \"{cf}\"\n\
                     printf '%s' '{stderr}' >&2\n\
                     printf '%s' '{stdout}'\n\
                     exit 1\n",
                    cf = count_file.display()
                ),
            );
            let mut p = Agy::new("m-1");
            p.bin = Some(bin);
            p.retry_delays = vec![Duration::from_millis(10), Duration::from_millis(20)];
            let err = p.send(&LlmRequest::prompt("s", "u")).await.unwrap_err();
            if check_auth {
                assert!(matches!(err, LlmError::NotConfigured(_)), "{label}: {err:?}");
            }
            assert_eq!(std::fs::read_to_string(&count_file).unwrap(), "1", "{label} must not retry");
        }
    }
}
