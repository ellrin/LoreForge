//! Shared by the route tests: the whole router over a temp data folder, a scripted model, no
//! Lore, no network (the crawler's HTTP is a canned [`MockHttp`] with no gap between requests).

#![allow(dead_code)]

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use ch_crawl::{Crawler, Policy};
use ch_server::Deps;
use ch_server::llm::Models;
use http_body_util::BodyExt;
use lore_chron::lore::NoLore;
use lore_research::http::{Http, MockHttp, Request as HttpRequest, Response};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;

/// The crawler's HTTP: the test keeps a handle to read the requests back.
pub struct SharedHttp(pub Arc<MockHttp>);

#[async_trait]
impl Http for SharedHttp {
    async fn send(&self, req: HttpRequest) -> Result<Response, lore_research::Error> {
        self.0.send(req).await
    }
}

pub struct App {
    pub router: Router,
    pub shared: ch_server::Shared,
    pub dir: tempfile::TempDir,
    pub http: Arc<MockHttp>,
    /// Stands for `~/Library/LaunchAgents`.
    pub launch_agents: PathBuf,
}

pub fn app_with(models: Models) -> App {
    app_with_http(models, MockHttp::new())
}

pub fn app_with_http(models: Models, http: MockHttp) -> App {
    let dir = tempfile::tempdir().unwrap();
    let (data, cache, web) = (dir.path().join("data"), dir.path().join("cache"), dir.path().join("web"));
    let launch_agents = dir.path().join("LaunchAgents");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::create_dir_all(&launch_agents).unwrap();
    let http = Arc::new(http);
    let crawler = Crawler::new(Box::new(SharedHttp(http.clone())), &cache, Policy { min_gap: std::time::Duration::ZERO, ..Policy::default() });
    let deps = Deps { models: Arc::new(models), lore: Some(Box::new(NoLore)), crawler, launch_agents: Some(launch_agents.clone()), isolated: true };
    let shared = ch_server::state_with(None, data, cache, web, deps);
    App { router: ch_server::router(shared.clone()), shared, dir, http, launch_agents }
}

impl App {
    pub async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(path);
        let body = match body {
            Some(b) => {
                req = req.header("content-type", "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let resp = self.router.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }
    pub async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(Method::GET, path, None).await
    }
    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, path, Some(body)).await
    }
    pub async fn put(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::PUT, path, Some(body)).await
    }
    pub async fn delete(&self, path: &str) -> (StatusCode, Value) {
        self.call(Method::DELETE, path, None).await
    }
    pub fn store(&self) -> lore_chron::store::Store {
        self.shared.store().unwrap()
    }
    pub async fn new_project(&self, name: &str) -> String {
        let (st, p) = self.post("/api/projects", json!({ "project": { "name": name, "summary": "測試" } })).await;
        assert_eq!(st, StatusCode::OK, "{p}");
        p["id"].as_str().unwrap().to_string()
    }
    /// Copy a starter folder into the data folder's `starters/` (where the route looks).
    pub fn install_starter(&self, from: &std::path::Path, id: &str) {
        copy_dir(from, &self.dir.path().join("data/starters").join(id));
    }
}

pub fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

/// `private-example/LoreChron/starters` of this checkout.
pub fn example_starters() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreChron/starters")
}
