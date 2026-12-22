//! The user's own key for any OpenAI-compatible service (`key:<model>` refs): where the key
//! is kept (the OS keychain only, service `LoreForge`, account `own-key`), which URLs it may
//! go to, the service's model list, and the provider ([`OpenAiCompat::hosted`]).
//! The key is never written to a file, logged or put in an error text.
//!
//! Tested against mock servers on 127.0.0.1 only.

use crate::agy::ModelInfo;
use crate::openai::{OpenAiCompat, OpenAiCompatConfig};
use crate::secrets::{Account, KeyStore, SHARED_SERVICE};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The keychain account of the secret.
pub const ACCOUNT: &str = "own-key";
/// Context assumed for a service's model.
pub const CONTEXT: u32 = 128_000;
/// The cached model list, in the cache folder.
pub const FILE: &str = "key-models.json";

/// The keychain item (no file fallback: without a keychain the key cannot be saved).
pub fn store() -> KeyStore {
    let mut s = KeyStore::anthropic(SHARED_SERVICE, None);
    s.env_var = None;
    s.account = ACCOUNT.into();
    s.file_key = "own_key".into();
    s
}

/// The saved key (blocking: a keychain read can wait on a password prompt).
pub fn read(store: &KeyStore) -> Option<String> {
    store.get(None, &Account::Single).map(|(k, _)| k)
}

fn host(url: &reqwest::Url) -> &str {
    url.host_str().unwrap_or("")
}

fn local_host(h: &str) -> bool {
    h == "localhost" || h == "[::1]" || h.parse::<std::net::Ipv4Addr>().is_ok_and(|a| a.is_loopback())
}

/// A server on this machine: it may need no key, and may be spoken to without TLS.
pub fn is_loopback(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| local_host(host(&u)))
}

/// A service base URL as it is kept: `https://…`, or `http://` on this machine only (the key
/// travels with every request); no user, query or fragment; no trailing slash.
pub fn check_url(url: &str) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/');
    let bad = || "服務網址要像 https://主機/v1".to_string();
    let u = reqwest::Url::parse(url).map_err(|_| bad())?;
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) || !u.username().is_empty() || u.password().is_some() || u.query().is_some() || u.fragment().is_some() || u.host_str().is_none() {
        return Err(bad());
    }
    match u.scheme() {
        "https" => Ok(url.to_string()),
        "http" if local_host(host(&u)) => Ok(url.to_string()),
        "http" => Err("這台電腦以外的服務要用 https".into()),
        _ => Err(bad()),
    }
}

/// The same service (scheme, host and port): a key saved for one address may go to the other.
pub fn same_service(a: &str, b: &str) -> bool {
    matches!((reqwest::Url::parse(a), reqwest::Url::parse(b)), (Ok(a), Ok(b)) if a.origin() == b.origin())
}

/// The provider for one model of the service.
pub fn provider(url: &str, model: &str, key: Option<String>, zh_tw: bool) -> OpenAiCompat {
    let mut c = OpenAiCompatConfig::llama_server(url, model);
    c.api_key = key;
    c.vision = true;
    c.context = CONTEXT;
    c.zh_tw = zh_tw;
    c.label = "自備金鑰服務".into();
    c.needs_network = true;
    OpenAiCompat::hosted(c)
}

/// Lists a service's models (`GET <url>/models`); replaced by a fake in tests.
#[async_trait]
pub trait KeyLister: Send + Sync {
    async fn list(&self, url: &str, key: Option<&str>) -> Result<Vec<ModelInfo>, String>;
}

#[derive(Debug, Clone, Default)]
pub struct HttpKeyLister;

#[async_trait]
impl KeyLister for HttpKeyLister {
    async fn list(&self, url: &str, key: Option<&str>) -> Result<Vec<ModelInfo>, String> {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).redirect(reqwest::redirect::Policy::none()).build().map_err(|_| "無法建立連線".to_string())?;
        let mut rb = http.get(format!("{}/models", url.trim_end_matches('/')));
        if let Some(k) = key {
            rb = rb.bearer_auth(k);
        }
        let resp = rb.send().await.map_err(|_| "連不到這個服務，請檢查網址和網路".to_string())?;
        match resp.status().as_u16() {
            200..=299 => {}
            400 | 401 | 403 => return Err("服務不接受這把金鑰".into()),
            404 => return Err("這個網址沒有模型清單，請檢查網址（通常以 /v1 結尾）".into()),
            s => return Err(format!("服務回傳 {s}，請稍後再試")),
        }
        let v: Value = resp.json().await.map_err(|_| "服務回的不是模型清單".to_string())?;
        let data = v["data"].as_array().or_else(|| v.as_array()).ok_or("服務回的不是模型清單")?;
        let mut out: Vec<ModelInfo> = Vec::new();
        for m in data {
            let Some(id) = m["id"].as_str().map(str::trim).filter(|i| !i.is_empty()) else { continue };
            if !out.iter().any(|o| o.id == id) {
                let label = m["display_name"].as_str().or_else(|| m["name"].as_str()).map(str::trim).filter(|l| !l.is_empty()).unwrap_or(id);
                out.push(ModelInfo { id: id.into(), label: label.into() });
            }
        }
        Ok(out)
    }
}

/// The last list, and whose it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub url: String,
    /// Unix seconds.
    pub checked: u64,
    pub models: Vec<ModelInfo>,
}

impl Listed {
    /// The kept list of `url` (another service's list is not this one's).
    pub fn load(file: &Path, url: &str) -> Option<Listed> {
        let l: Listed = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        (l.url == url).then_some(l)
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(&tmp, file)
    }
}

/// `<cache>/LoreForge/key-models.json` (`LOREFORGE_CACHE` moves it).
pub fn default_path() -> Option<PathBuf> {
    lore_home::ports::cache_dir().map(|d| d.join(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::LlmProvider;
    use crate::types::LlmRequest;
    use axum::{Json, Router, http::HeaderMap, http::StatusCode, routing::get, routing::post};
    use serde_json::json;

    async fn serve(app: Router) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}/v1")
    }

    #[test]
    fn the_key_only_goes_to_https_or_this_machine() {
        assert_eq!(check_url(" https://example.test/v1/ ").unwrap(), "https://example.test/v1");
        assert!(check_url("http://127.0.0.1:1234/v1").is_ok() && check_url("http://localhost/v1").is_ok());
        for bad in ["http://example.test/v1", "ftp://x/v1", "example.test/v1", "https://u:p@x.test/v1", "https://x.test/v1?k=1", ""] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
        assert!(is_loopback("http://[::1]:8/v1") && !is_loopback("https://example.test/v1"));
        let s = store();
        assert_eq!((s.service.as_str(), s.account.as_str(), s.env_var, s.app_dir), ("LoreForge", "own-key", None, None));
    }

    #[tokio::test]
    async fn a_refused_parameter_is_dropped_and_the_key_stays_out_of_errors() {
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|h: HeaderMap, Json(b): Json<Value>| async move {
                let no = |m: &str| (StatusCode::BAD_REQUEST, Json(json!({ "error": { "message": m } })));
                if h.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer sk-test-1") {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": { "message": "bad key sk-wrong" } })));
                }
                if b["model"] == "echo" {
                    return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": { "message": "seen sk-test-1" } })));
                }
                if b.get("max_tokens").is_some() {
                    return no("Use 'max_completion_tokens' instead");
                }
                if b.get("temperature").is_some() {
                    return no("temperature is not supported");
                }
                if b.get("response_format").is_some() {
                    return no("response_format is not available");
                }
                assert!(b["messages"][0]["content"].as_str().unwrap().contains("JSON Schema"));
                (StatusCode::OK, Json(json!({ "choices": [{ "message": { "content": "{}" }, "finish_reason": "stop" }] })))
            }),
        );
        let url = serve(app).await;
        let p = provider(&url, "m-1", Some("sk-test-1".into()), false);
        assert_eq!(p.id(), "key:m-1");
        assert!(p.capabilities().needs_network && p.capabilities().vision && !p.capabilities().web);
        let r = p.send(&LlmRequest::prompt("s", "u").temperature(0.2).json(json!({ "type": "object" }))).await.unwrap();
        assert_eq!((r.text.as_str(), r.provider.as_str()), ("{}", "key:m-1"));
        for (model, key) in [("m-1", "sk-wrong"), ("echo", "sk-test-1")] {
            let e = provider(&url, model, Some(key.into()), false).send(&LlmRequest::prompt("s", "u")).await.unwrap_err().to_string();
            assert!(!e.contains(key), "{e}");
        }
    }

    #[tokio::test]
    async fn the_model_list_and_its_cache() {
        let app = Router::new().route(
            "/v1/models",
            get(|h: HeaderMap| async move {
                match h.get("authorization").and_then(|v| v.to_str().ok()) {
                    Some("Bearer good") => (StatusCode::OK, Json(json!({ "data": [{ "id": "m-a", "name": "A" }, { "id": "m-b" }, { "id": "m-a" }] }))),
                    _ => (StatusCode::UNAUTHORIZED, Json(json!({}))),
                }
            }),
        );
        let url = serve(app).await;
        let list = HttpKeyLister.list(&url, Some("good")).await.unwrap();
        assert_eq!(list.iter().map(|m| (m.id.as_str(), m.label.as_str())).collect::<Vec<_>>(), [("m-a", "A"), ("m-b", "m-b")]);
        assert_eq!(HttpKeyLister.list(&url, Some("bad")).await.unwrap_err(), "服務不接受這把金鑰");
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join(FILE);
        Listed { url: url.clone(), checked: 5, models: list }.save(&f).unwrap();
        assert_eq!(Listed::load(&f, &url).unwrap().models.len(), 2);
        assert!(Listed::load(&f, "https://other.test/v1").is_none());
    }
}
