//! Any OpenAI-compatible `/v1/chat/completions` server: llama.cpp
//! `llama-server` (the local engine, design §9), LM Studio, Ollama.
//!
//! - JSON output is constrained with `response_format: json_schema`
//!   ([`crate::json::complete_json`] then validates it and retries once).
//! - Images go in as `image_url` data URLs (needs a model started with its
//!   `--mmproj`; the catalog says which have one).
//! - Streaming reads `data:` lines until `[DONE]`.
//! - `temperature` / `top_p` from the request are sent when set (Claude
//!   engines leave them out).
//! - `zh_tw`: Chinese replies are rewritten in Taiwan usage (local models
//!   write mainland vocabulary; L-Paper `zhtw.rs`).
//!
//! Tested against mock servers only; real llama-server checks are `#[ignore]`
//! tests (**not tested on real hardware** from this crate).

use crate::error::LlmError;
use crate::provider::{LlmProvider, OnEvent, check_request};
use crate::sse::SseParser;
use crate::types::{Capabilities, LlmRequest, LlmResponse, Message, Part, StreamEvent, Usage};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct OpenAiCompatConfig {
    /// Base URL ending in `/v1`, e.g. `http://127.0.0.1:8080/v1`.
    pub url: String,
    /// Model name sent in the request (a catalog id for llama-server).
    pub model: String,
    /// Bearer token for hosted compatible servers; `None` for llama-server.
    pub api_key: Option<String>,
    /// The loaded model reads images (started with `--mmproj`).
    pub vision: bool,
    pub context: u32,
    /// Rewrite Chinese replies in Taiwan usage (needs the `zhtw` feature).
    pub zh_tw: bool,
    /// Shown in errors and in the provider id.
    pub label: String,
    /// The server is somewhere on the internet (not this machine / LAN).
    pub needs_network: bool,
    pub timeout: Duration,
    /// Extra request headers sent with every call (a proxy in front of the server);
    /// empty for a plain server.
    pub headers: Vec<(String, String)>,
}

impl OpenAiCompatConfig {
    /// A local llama-server.
    pub fn llama_server(url: impl Into<String>, model: impl Into<String>) -> OpenAiCompatConfig {
        OpenAiCompatConfig {
            url: url.into(),
            model: model.into(),
            api_key: None,
            vision: false,
            // External servers (oMLX, llama-server, LM Studio) default to 32k so 32k tasks (L-Council, slides, paper) are not rejected.
            context: 32768,
            zh_tw: false,
            label: "llama-server".into(),
            needs_network: false,
            timeout: Duration::from_secs(600),
            headers: Vec::new(),
        }
    }
}

pub struct OpenAiCompat {
    http: reqwest::Client,
    cfg: OpenAiCompatConfig,
    /// Somebody's hosted service with the user's key ([`OpenAiCompat::hosted`]).
    hosted: bool,
}

/// JELearner / L-Paper names.
pub type LlamaServer = OpenAiCompat;
pub type LlamaServerConfig = OpenAiCompatConfig;

fn message_json(m: &Message) -> Value {
    if !m.has_images() {
        return json!({ "role": m.role, "content": m.text() });
    }
    let parts: Vec<Value> = m
        .content
        .iter()
        .map(|p| match p {
            Part::Text { text } => json!({ "type": "text", "text": text }),
            Part::Image(img) => json!({ "type": "image_url", "image_url": { "url": img.data_url() } }),
        })
        .collect();
    json!({ "role": m.role, "content": parts })
}

impl OpenAiCompat {
    pub fn new(cfg: OpenAiCompatConfig) -> OpenAiCompat {
        let http = reqwest::Client::builder().timeout(cfg.timeout).build().expect("http client");
        OpenAiCompat { http, cfg, hosted: false }
    }

    /// The user's own service and key: id `key:<model>`, no redirects (the key goes to that
    /// URL only), errors in Chinese with the key removed, and a request the service refuses
    /// for one parameter is sent again without it.
    pub fn hosted(cfg: OpenAiCompatConfig) -> OpenAiCompat {
        let http = reqwest::Client::builder().timeout(cfg.timeout).redirect(reqwest::redirect::Policy::none()).build().expect("http client");
        OpenAiCompat { http, cfg, hosted: true }
    }

    pub(crate) fn managed(cfg: OpenAiCompatConfig) -> Result<Self, LlmError> {
        // This exact URL is produced by the shared runtime. Never trust a persisted
        // address, environment proxies or redirects with a local-only prompt.
        let port = cfg.url.strip_prefix("http://127.0.0.1:").and_then(|s| s.strip_suffix("/v1"));
        if !port.is_some_and(|p| p.parse::<u16>().is_ok_and(|n| n > 0 && n.to_string() == p)) {
            return Err(LlmError::NotConfigured("本機模型位址無效，請重新啟動模型".into()));
        }
        let http = reqwest::Client::builder().timeout(cfg.timeout).no_proxy()
            .redirect(reqwest::redirect::Policy::none()).build()
            .map_err(|_| LlmError::NotConfigured("無法建立本機連線".into()))?;
        Ok(Self { http, cfg, hosted: false })
    }

    /// A private second reader. Never pass the manuscript to a proxy or
    /// follow a redirect, even to another port on the same machine.
    pub fn loopback(port: u16, model: &str, timeout: Duration) -> Result<Self, String> {
        if port == 0 || model.trim().is_empty() || timeout.is_zero() {
            return Err("請設定本機查證模型與連接埠".into());
        }
        let mut cfg = OpenAiCompatConfig::llama_server(format!("http://127.0.0.1:{port}/v1"), model.trim());
        cfg.timeout = timeout;
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout)
            .build()
            .map_err(|_| "無法初始化本機連線".to_owned())?;
        Ok(Self { http, cfg, hosted: false })
    }

    pub fn config(&self) -> &OpenAiCompatConfig {
        &self.cfg
    }

    /// The request body; public so tests can check its shape.
    pub fn body(&self, req: &LlmRequest) -> Value {
        let mut messages = vec![json!({ "role": "system", "content": req.system })];
        messages.extend(req.messages.iter().map(message_json));
        let mut body = json!({ "model": self.cfg.model, "max_tokens": req.max_tokens, "messages": messages });
        if let Some(schema) = &req.json_schema {
            body["response_format"] = json!({ "type": "json_schema", "json_schema": { "name": "reply", "schema": schema } });
        }
        if let Some(t) = req.temperature {
            body["temperature"] = json!(t);
        }
        if let Some(p) = req.top_p {
            body["top_p"] = json!(p);
        }
        body
    }

    /// The server answers `/models` (used to wait for a starting llama-server
    /// and for the status light).
    pub async fn ping(&self) -> bool {
        self.http
            .get(format!("{}/models", self.cfg.url.trim_end_matches('/')))
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
    }

    async fn post(&self, body: &Value) -> Result<reqwest::Response, LlmError> {
        let mut body = body.clone();
        // at most one retry per adjustable parameter
        for _ in 0..4 {
            let mut rb = self.http.post(format!("{}/chat/completions", self.cfg.url.trim_end_matches('/'))).json(&body);
            if let Some(k) = &self.cfg.api_key {
                rb = rb.bearer_auth(k);
            }
            for (k, v) in &self.cfg.headers {
                rb = rb.header(k.as_str(), v.as_str());
            }
            let resp = rb.send().await.map_err(|e| LlmError::Network(self.cfg.label.clone(), e.without_url().to_string()))?;
            let status = resp.status();
            if status.is_success() {
                return Ok(resp);
            }
            let v: Value = resp.json().await.unwrap_or_default();
            // OpenAI's shape, or a list holding it (Gemini's compatible endpoint)
            let msg = v["error"]["message"].as_str().or_else(|| v[0]["error"]["message"].as_str()).unwrap_or("").to_string();
            if self.hosted && status.as_u16() == 400 && adapt(&mut body, &msg) {
                continue;
            }
            let msg = if self.hosted { hosted_error(status.as_u16(), &msg, self.cfg.api_key.as_deref()) } else { msg };
            return Err(LlmError::Api(self.cfg.label.clone(), status.as_u16(), msg));
        }
        Err(LlmError::Api(self.cfg.label.clone(), 400, "服務不接受這個請求".into()))
    }

    fn polish(&self, text: String) -> String {
        #[cfg(feature = "zhtw")]
        if self.cfg.zh_tw {
            return crate::zhtw::to_taiwan(&text);
        }
        text
    }
}

/// What of a streamed reply may be shown. With `zh_tw` a piece is held until its clause ends
/// (`zhtw::Clauses`): a character or half a word converted alone comes out wrong (发 of 头发,
/// 数 of 数据), and what was shown cannot be taken back.
struct Relay {
    #[cfg(feature = "zhtw")]
    clauses: Option<crate::zhtw::Clauses>,
}

impl Relay {
    fn new(zh_tw: bool) -> Relay {
        let _ = zh_tw;
        Relay {
            #[cfg(feature = "zhtw")]
            clauses: zh_tw.then(crate::zhtw::Clauses::default),
        }
    }

    fn push(&mut self, piece: &str) -> String {
        #[cfg(feature = "zhtw")]
        if let Some(c) = &mut self.clauses {
            return c.push(piece);
        }
        piece.to_string()
    }

    /// The end: what was still held, and the whole reply (`all` as it came, or as it was shown).
    fn finish(&mut self, all: String) -> (String, String) {
        #[cfg(feature = "zhtw")]
        if let Some(c) = &mut self.clauses {
            return c.finish();
        }
        (String::new(), all)
    }
}

/// A hosted service that refuses one parameter: change the body so it can be sent again.
fn adapt(body: &mut Value, msg: &str) -> bool {
    let Some(b) = body.as_object_mut() else { return false };
    if msg.contains("max_completion_tokens") && b.contains_key("max_tokens") {
        let n = b.remove("max_tokens").unwrap_or_default();
        b.insert("max_completion_tokens".into(), n);
        return true;
    }
    for p in ["temperature", "top_p"] {
        if msg.contains(p) && b.remove(p).is_some() {
            return true;
        }
    }
    // no schema mode: ask for the JSON in words (the caller validates the reply anyway)
    if (msg.contains("response_format") || msg.contains("json_schema"))
        && let Some(f) = b.remove("response_format")
    {
        let ask = format!("\n\nReply with exactly one JSON value matching this JSON Schema, and nothing else:\n{}", f["json_schema"]["schema"]);
        if let Some(system) = b.get_mut("messages").and_then(|m| m.get_mut(0)) {
            let text = system["content"].as_str().unwrap_or("").to_string() + &ask;
            system["content"] = json!(text);
        }
        return true;
    }
    false
}

/// What a hosted service's failure says to the user; never the key.
fn hosted_error(status: u16, msg: &str, key: Option<&str>) -> String {
    match status {
        401 | 403 => "服務不接受這把金鑰".into(),
        402 | 429 => "用量或額度已到上限，請稍後再試".into(),
        404 => "找不到這個模型或服務網址".into(),
        _ => {
            let line = msg.lines().next().unwrap_or("");
            let line = key.filter(|k| !k.is_empty()).map_or_else(|| line.to_string(), |k| line.replace(k, "•••"));
            line.chars().take(200).collect()
        }
    }
}

#[async_trait]
impl LlmProvider for OpenAiCompat {
    fn id(&self) -> String {
        if self.hosted {
            return format!("key:{}", self.cfg.model);
        }
        format!("{}:{}", self.cfg.label, self.cfg.model)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            json: true,
            vision: self.cfg.vision,
            web: false,
            streaming: true,
            context: self.cfg.context,
            needs_network: self.cfg.needs_network,
        }
    }

    async fn send(&self, req: &LlmRequest) -> Result<LlmResponse, LlmError> {
        let name = self.cfg.label.clone();
        check_request(&name, &self.capabilities(), req)?;
        let v: Value = self.post(&self.body(req)).await?.json().await.map_err(|e| LlmError::Parse(name.clone(), e.to_string()))?;
        if v["choices"][0]["finish_reason"] == "length" {
            return Err(LlmError::Truncated(name));
        }
        let text = v["choices"][0]["message"]["content"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| LlmError::Parse(name.clone(), "沒有 choices[0].message.content".into()))?;
        let usage = v["usage"].is_object().then(|| Usage {
            input_tokens: v["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
            output_tokens: v["usage"]["completion_tokens"].as_u64().unwrap_or(0),
        });
        let text = if req.json_schema.is_some() { text } else { self.polish(text) };
        Ok(LlmResponse { text, provider: self.id(), sources: vec![], usage })
    }

    async fn stream(&self, req: &LlmRequest, on: OnEvent<'_>) -> Result<LlmResponse, LlmError> {
        let name = self.cfg.label.clone();
        check_request(&name, &self.capabilities(), req)?;
        let mut body = self.body(req);
        body["stream"] = json!(true);
        let resp = self.post(&body).await?;
        let mut parser = SseParser::new();
        let mut text = String::new();
        let mut finish = Value::Null;
        let mut relay = Relay::new(self.cfg.zh_tw && req.json_schema.is_none());
        let mut handle = |data: &str, text: &mut String, relay: &mut Relay| {
            if data == "[DONE]" {
                return;
            }
            let Ok(v) = serde_json::from_str::<Value>(data) else { return };
            if let Some(d) = v["choices"][0]["delta"]["content"].as_str()
                && !d.is_empty()
            {
                text.push_str(d);
                let show = relay.push(d);
                if !show.is_empty() {
                    on(StreamEvent::Text { text: show });
                }
            }
            if !v["choices"][0]["finish_reason"].is_null() {
                finish = v["choices"][0]["finish_reason"].clone();
            }
        };
        let mut bytes = resp.bytes_stream();
        while let Some(chunk) = bytes.next().await {
            let chunk = chunk.map_err(|e| LlmError::Network(name.clone(), e.to_string()))?;
            for ev in parser.push(&chunk) {
                handle(&ev.data, &mut text, &mut relay);
            }
        }
        for ev in parser.finish() {
            handle(&ev.data, &mut text, &mut relay);
        }
        let (rest, text) = relay.finish(text);
        if !rest.is_empty() {
            on(StreamEvent::Text { text: rest });
        }
        if finish == "length" {
            return Err(LlmError::Truncated(name));
        }
        Ok(LlmResponse { text, provider: self.id(), sources: vec![], usage: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Image;
    use axum::{Json, Router, routing::post};

    async fn serve(app: Router) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn private_reader_refuses_redirection() {
        use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
        let touched = Arc::new(AtomicBool::new(false));
        let hit = touched.clone();
        let app = Router::new()
            .route("/v1/chat/completions", post(|| async { axum::response::Redirect::temporary("/elsewhere") }))
            .route("/elsewhere", post(move || async move { hit.store(true, Ordering::SeqCst); "unexpected" }));
        let base = serve(app).await;
        let port = base.rsplit(':').next().unwrap().parse().unwrap();
        let p = OpenAiCompat::loopback(port, "reader", Duration::from_secs(3)).unwrap();
        assert_eq!(p.config().url, format!("{base}/v1"));
        assert!(p.send(&LlmRequest::prompt("test", "synthetic")).await.is_err());
        assert!(!touched.load(Ordering::SeqCst));
        assert!(OpenAiCompat::loopback(0, "reader", Duration::from_secs(3)).is_err());
    }

    #[tokio::test]
    async fn chat_completions_with_json_schema() {
        let app = Router::new()
            .route(
                "/v1/chat/completions",
                post(|Json(b): Json<Value>| async move {
                    assert_eq!(b["response_format"]["type"], "json_schema");
                    assert_eq!(b["messages"][0]["role"], "system");
                    assert!(b.get("temperature").is_none());
                    if b["max_tokens"] == 1 {
                        return Json(json!({"choices": [{"message": {"content": "{"}, "finish_reason": "length"}]}));
                    }
                    Json(json!({"choices": [{"message": {"content": "{\"a\":1}"}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 3, "completion_tokens": 2}}))
                }),
            )
            .route("/v1/models", axum::routing::get(|| async { Json(json!({"data": []})) }));
        let base = serve(app).await;
        let p = OpenAiCompat::new(OpenAiCompatConfig::llama_server(format!("{base}/v1"), "gemma-4-12b-q8"));
        assert!(p.ping().await);
        let req = LlmRequest::prompt("s", "u").json(json!({"type":"object"}));
        let r = p.send(&req).await.unwrap();
        assert_eq!(r.text, "{\"a\":1}");
        assert_eq!(r.usage.unwrap().output_tokens, 2);
        assert_eq!(p.id(), "llama-server:gemma-4-12b-q8");
        assert!(matches!(p.send(&req.clone().max_tokens(1)).await, Err(LlmError::Truncated(_))));
    }

    #[tokio::test]
    async fn extra_headers_are_sent() {
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|h: axum::http::HeaderMap| async move {
                let v = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                Json(json!({"choices": [{"message": {"content": format!("{}|{}", v("x-lore-app"), v("x-lore-priority"))}, "finish_reason": "stop"}]}))
            }),
        );
        let base = serve(app).await;
        let mut cfg = OpenAiCompatConfig::llama_server(format!("{base}/v1"), "m");
        assert_eq!(OpenAiCompat::new(cfg.clone()).complete(&LlmRequest::prompt("s", "u")).await.unwrap(), "|", "none by default");
        cfg.headers = vec![("X-Lore-App".into(), "pc".into()), ("X-Lore-Priority".into(), "interactive".into())];
        assert_eq!(OpenAiCompat::new(cfg).complete(&LlmRequest::prompt("s", "u")).await.unwrap(), "pc|interactive");
    }

    #[test]
    fn images_become_data_urls_only_with_vision() {
        let mut cfg = OpenAiCompatConfig::llama_server("http://x/v1", "m");
        let req = LlmRequest::prompt("s", "what?").image(Image::from_bytes("image/png", b"hi"));
        let b = OpenAiCompat::new(cfg.clone()).body(&req);
        assert_eq!(b["messages"][1]["content"][0]["type"], "image_url");
        assert_eq!(b["messages"][1]["content"][0]["image_url"]["url"], "data:image/png;base64,aGk=");
        assert_eq!(b["messages"][1]["content"][1]["text"], "what?");
        // Text-only turns stay plain strings (widest server support).
        assert_eq!(OpenAiCompat::new(cfg.clone()).body(&LlmRequest::prompt("s", "u"))["messages"][1]["content"], "u");
        // Sampling params go to local engines when the request sets them.
        let b = OpenAiCompat::new(cfg.clone()).body(&LlmRequest::prompt("s", "u").temperature(0.2).top_p(0.9));
        assert!((b["temperature"].as_f64().unwrap() - 0.2).abs() < 1e-6);
        assert!((b["top_p"].as_f64().unwrap() - 0.9).abs() < 1e-6);
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        assert!(matches!(rt.block_on(OpenAiCompat::new(cfg.clone()).send(&req)), Err(LlmError::Unsupported(..))));
        cfg.vision = true;
        assert!(OpenAiCompat::new(cfg).capabilities().vision);
    }

    #[tokio::test]
    async fn streams_deltas_until_done() {
        let sse = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
        let app = Router::new().route("/v1/chat/completions", post(move || async move { sse }));
        let base = serve(app).await;
        let p = OpenAiCompat::new(OpenAiCompatConfig::llama_server(format!("{base}/v1"), "m"));
        let got = std::sync::Mutex::new(Vec::new());
        let r = p.stream(&LlmRequest::prompt("s", "u"), &|e| got.lock().unwrap().push(e)).await.unwrap();
        assert_eq!(r.text, "Hello");
        assert_eq!(got.into_inner().unwrap(), vec![StreamEvent::Text { text: "Hel".into() }, StreamEvent::Text { text: "lo".into() }]);
    }

    /// Deltas cut inside a word (头|发, 数|据): what is shown is held to the end of the clause,
    /// so the pieces shown are the whole reply converted, and the reply returned is what was shown.
    #[cfg(feature = "zhtw")]
    #[tokio::test]
    async fn a_zh_tw_stream_is_converted_clause_by_clause() {
        let pieces = ["头", "发的数", "据不", "够，", "风向明", "显改变。"];
        let mut sse = String::new();
        for p in pieces {
            sse.push_str(&format!("data: {}\n\n", json!({"choices": [{"delta": {"content": p}}]})));
        }
        sse.push_str("data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n");
        let app = Router::new().route("/v1/chat/completions", post(move || async move { sse }));
        let base = serve(app).await;
        let mut cfg = OpenAiCompatConfig::llama_server(format!("{base}/v1"), "m");
        cfg.zh_tw = true;
        let got = std::sync::Mutex::new(Vec::new());
        let r = OpenAiCompat::new(cfg).stream(&LlmRequest::prompt("s", "u"), &|e| got.lock().unwrap().push(e)).await.unwrap();
        assert_eq!(r.text, "頭髮的資料不夠，風向明顯改變。");
        assert_eq!(got.into_inner().unwrap(), vec![StreamEvent::Text { text: "頭髮的資料不夠，".into() }, StreamEvent::Text { text: "風向明顯改變。".into() }]);
    }

    #[cfg(feature = "zhtw")]
    #[tokio::test]
    async fn zh_tw_rewrites_mainland_terms() {
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|| async { Json(json!({"choices": [{"message": {"content": "{\"reason\": \"引用的數據不足\"}"}, "finish_reason": "stop"}]})) }),
        );
        let base = serve(app).await;
        let mut cfg = OpenAiCompatConfig::llama_server(format!("{base}/v1"), "m");
        cfg.zh_tw = true;
        assert_eq!(OpenAiCompat::new(cfg).complete(&LlmRequest::prompt("s", "u")).await.unwrap(), "{\"reason\": \"引用的資料不足\"}");
    }

    #[cfg(feature = "zhtw")]
    #[tokio::test]
    async fn zh_tw_skips_json_schema_responses() {
        let raw = r#"{"path":"/Users/a/视频/文件夹","tag":"数据"}"#;
        let sse = format!(
            "data: {}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\ndata: [DONE]\n\n",
            json!({"choices": [{"delta": {"content": raw}}]})
        );
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(b): Json<Value>| {
                let sse = sse.clone();
                async move {
                    if b.get("stream") == Some(&json!(true)) {
                        return axum::response::IntoResponse::into_response(sse);
                    }
                    axum::response::IntoResponse::into_response(Json(json!({
                        "choices": [{"message": {"content": raw}, "finish_reason": "stop"}]
                    })))
                }
            }),
        );
        let base = serve(app).await;
        let mut cfg = OpenAiCompatConfig::llama_server(format!("{base}/v1"), "m");
        cfg.zh_tw = true;
        let p = OpenAiCompat::new(cfg);
        let schema = json!({"type":"object","properties":{"path":{"type":"string"},"tag":{"type":"string"}},"required":["path","tag"]});
        let req = LlmRequest::prompt("s", "u").json(schema);
        assert_eq!(p.send(&req).await.unwrap().text, raw);
        let got = std::sync::Mutex::new(Vec::new());
        let streamed = p.stream(&req, &|e| got.lock().unwrap().push(e)).await.unwrap();
        assert_eq!(streamed.text, raw);
        assert_eq!(got.into_inner().unwrap(), vec![StreamEvent::Text { text: raw.into() }]);
        // plain text (no json_schema) still converts
        let plain = p.send(&LlmRequest::prompt("s", "u")).await.unwrap().text;
        assert!(plain.contains("影片") && plain.contains("資料夾") && plain.contains("資料"), "{plain}");
    }
}

#[test]
fn managed_local_only_accepts_runtime_addresses() {
    let build = |url: &str| OpenAiCompat::managed(OpenAiCompatConfig::llama_server(url, "test"));
    assert!(build("http://127.0.0.1:12345/v1").is_ok());
    for url in ["http://example.org:12345/v1", "http://127.0.0.1:12@example.org/v1", "http://127.0.0.1:0/v1"] {
        assert!(build(url).is_err());
    }
    assert!(!OpenAiCompat::new(OpenAiCompatConfig::llama_server("http://127.0.0.1:12345/v1", "test")).managed_local());
}
