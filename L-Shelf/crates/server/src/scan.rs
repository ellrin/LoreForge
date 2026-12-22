//! The first scan from the page: `POST /api/scan {"folders":["downloads","desktop","documents"]}`
//! runs the same scan as `loreshelf-cli scan` in the background (read-only for the author's files),
//! `GET /api/scan` → `{running, files, done, error}`. The page names folders by id, never by path.

use crate::{Shared, err};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use lore_catalog::{CatalogError, Guard, ScanConfig};
use serde_json::json;

const DENIED: &str = "到 系統設定 → 隱私權與安全性 → 檔案與檔案夾 允許 L-Shelf";

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Status {
    pub running: bool,
    /// Files in the finished scan (the scan gives no count while it runs: 0 until then).
    pub files: u64,
    pub done: bool,
    pub error: Option<String>,
}

pub fn router(shared: Shared) -> Router {
    Router::new().route("/api/scan", get(status).post(start)).with_state(shared)
}

fn folder(id: &str) -> Option<&'static str> {
    match id {
        "downloads" => Some("Downloads"),
        "desktop" => Some("Desktop"),
        "documents" => Some("Documents"),
        _ => None,
    }
}

fn explain(e: &CatalogError) -> String {
    match e {
        CatalogError::Root { source, .. } if source.kind() == std::io::ErrorKind::PermissionDenied => DENIED.into(),
        e => format!("掃描失敗，請再按一次開始掃描（{e}）"),
    }
}

async fn status(State(s): State<Shared>) -> Json<Status> {
    Json(s.scan.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

#[derive(serde::Deserialize)]
struct Start {
    folders: Vec<String>,
}

async fn start(State(s): State<Shared>, Json(req): Json<Start>) -> Response {
    let Some(names) = req.folders.iter().map(|f| folder(f)).collect::<Option<Vec<_>>>().filter(|n| !n.is_empty()) else {
        return err(StatusCode::BAD_REQUEST, "未知的資料夾");
    };
    let Some(cache_dir) = s.thumbs.parent().map(Into::into) else { return err(StatusCode::INTERNAL_SERVER_ERROR, "找不到快取位置") };
    let roots: Vec<_> = names.iter().map(|n| s.user_dir.join(n)).filter(|p| p.exists()).collect();
    if roots.is_empty() {
        return err(StatusCode::BAD_REQUEST, "找不到這些資料夾");
    }
    {
        let mut st = s.scan.lock().unwrap_or_else(|e| e.into_inner());
        if st.running {
            return err(StatusCode::CONFLICT, "正在掃描中");
        }
        *st = Status { running: true, ..Status::default() };
    }
    let cfg = ScanConfig { roots, catalog_dir: s.catalog.clone(), cache_dir, guard: Guard::default() };
    tokio::spawn(async move {
        let r = tokio::task::spawn_blocking(move || lore_catalog::scan(&cfg).map(|o| o.report.files as u64).map_err(|e| explain(&e))).await;
        let r = r.unwrap_or_else(|_| Err("掃描中斷，請再按一次開始掃描".into()));
        let mut st = s.scan.lock().unwrap_or_else(|e| e.into_inner());
        *st = match r {
            Ok(files) => Status { files, done: true, ..Status::default() },
            Err(e) => Status { done: true, error: Some(e), ..Status::default() },
        };
    });
    (StatusCode::ACCEPTED, Json(json!({ "running": true }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppState, SystemRunner, router};
    use axum::body::Body;
    use axum::http::{Request, header};
    use http_body_util::BodyExt;
    use serde_json::Value;
    use std::sync::Arc;
    use tower::ServiceExt;

    /// A temp folder standing in for the user's home, with one file in Downloads.
    fn app() -> (tempfile::TempDir, Router) {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().canonicalize().unwrap();
        std::fs::create_dir_all(base.join("user/Downloads")).unwrap();
        std::fs::write(base.join("user/Downloads/street-trees.txt"), b"shade").unwrap();
        let mut shared = AppState::new(lore_home::Home::at(base.join("lf")), base.join("web"), base.join("catalog"), base.join("cache"), Arc::new(SystemRunner));
        Arc::get_mut(&mut shared).unwrap().user_dir = base.join("user");
        let app = router(shared);
        (t, app)
    }

    async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut b = Request::builder().method(method).uri(uri);
        if body.is_some() {
            b = b.header(header::CONTENT_TYPE, "application/json");
        }
        let req = b.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn finished(app: &Router) -> Value {
        for _ in 0..200 {
            let (_, v) = call(app, "GET", "/api/scan", None).await;
            if v["running"] == false {
                return v;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!("the scan did not finish");
    }

    #[tokio::test]
    async fn scan_refuses_an_unknown_id_or_a_path() {
        let (_t, app) = app();
        for folders in [json!(["music"]), json!(["downloads", "/etc"]), json!([])] {
            let (s, _) = call(&app, "POST", "/api/scan", Some(json!({ "folders": folders }))).await;
            assert_eq!(s, StatusCode::BAD_REQUEST);
        }
        assert_eq!(call(&app, "GET", "/api/scan", None).await.1["done"], false);
    }

    #[tokio::test]
    async fn scan_fills_the_catalog_one_at_a_time() {
        let (_t, app) = app();
        assert_eq!(call(&app, "GET", "/api/files", None).await.1, json!([]));
        let body = json!({ "folders": ["downloads", "desktop", "documents"] });
        assert_eq!(call(&app, "POST", "/api/scan", Some(body.clone())).await.0, StatusCode::ACCEPTED);
        assert_eq!(call(&app, "POST", "/api/scan", Some(body)).await.0, StatusCode::CONFLICT);
        let v = finished(&app).await;
        assert_eq!((v["done"].as_bool(), v["files"].as_u64(), v["error"].is_null()), (Some(true), Some(1), true), "{v}");
        assert_eq!(call(&app, "GET", "/api/files", None).await.1[0]["name"], "street-trees.txt");
    }

    #[test]
    fn a_refused_folder_says_where_to_allow_it() {
        let e = CatalogError::Root { path: "x".into(), source: std::io::ErrorKind::PermissionDenied.into() };
        assert_eq!(explain(&e), DENIED);
    }
}
