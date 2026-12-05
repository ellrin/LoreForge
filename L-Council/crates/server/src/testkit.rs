//! What a package's tests start from (owned by the main line): the fakes of every seam over the
//! sample meeting, an isolated server state in a temp folder, and small request helpers. Nothing
//! here reaches a real model, the keychain, the network, another app or the real `private/`.

use crate::{AppState, Deps, Shared, llm};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use lc_core::fake::Fakes;
use serde_json::Value;
use std::sync::Arc;

/// An isolated server over a temp folder. `fakes` are the seams the state was built with; keep
/// the kit alive for as long as the state is used (dropping it removes the folder).
pub struct Kit {
    pub dir: tempfile::TempDir,
    pub fakes: Fakes,
    pub shared: Shared,
}

impl Kit {
    /// The sample meeting (40 utterances, small buffers), no model that can run.
    pub fn new() -> Kit {
        Kit::with(Fakes::sample(40, 2_000), llm::Models::scripted(&[]))
    }

    /// With these fakes and these (scripted) models.
    pub fn with(fakes: Fakes, models: llm::Models) -> Kit {
        Kit::build(fakes, models, |d| d)
    }

    /// [`Kit::with`], then `change` the deps before the state is built (a package puts its real
    /// part in place of a fake: `|mut d| { d.room = …; d }`).
    pub fn build(fakes: Fakes, models: llm::Models, change: impl FnOnce(Deps) -> Deps) -> Kit {
        let dir = tempfile::tempdir().expect("temp dir");
        let deps = change(Deps {
            models: Arc::new(models),
            cx: fakes.ctx(),
            room: fakes.room.clone(),
            hub: Arc::new(crate::events::Hub::new()),
            http: Arc::new(lore_research::MockHttp::new()),
            voice: lore_voice::Voice::unavailable("這裡沒有語音"),
            isolated: true,
        });
        let shared = crate::state_with(None, dir.path().join("data"), dir.path().join("cache"), dir.path().join("web"), deps);
        Kit { dir, fakes, shared }
    }

    pub fn state(&self) -> &AppState {
        &self.shared
    }

    /// The whole app (every route) over this state.
    pub fn app(&self) -> Router {
        crate::router(self.shared.clone())
    }
}

impl Default for Kit {
    fn default() -> Self {
        Kit::new()
    }
}

/// One request to `app`: the status and the JSON body (`Null` when the body is not JSON).
pub async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let (status, bytes) = call_raw(app, method, uri, body).await;
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// One request to `app`: the status and the body as it is.
pub async fn call_raw(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Vec<u8>) {
    use tower::ServiceExt;
    let req = Request::builder().method(method).uri(uri);
    let req = match body {
        Some(v) => req.header("content-type", "application/json").body(Body::from(v.to_string())),
        None => req.body(Body::empty()),
    }
    .expect("request");
    let res = app.clone().oneshot(req).await.expect("response");
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 64 << 20).await.expect("body").to_vec();
    (status, bytes)
}
