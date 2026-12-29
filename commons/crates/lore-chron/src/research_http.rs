//! `/api/research…`: the same routes in every app, over the shared files ([`crate::research`]).
//! An app mounts them once, `.merge(research_http::router(At::home(&home)))`, and adds its own
//! work under the same prefix (`/api/research/{pid}/find` in L-Reader) with the same [`At`] as an
//! `Extension`. Tests give a temporary folder ([`At::dir`]) or none ([`At::none`]).
//!
//! | route | body → answer |
//! |---|---|
//! | `GET /api/research` | → `{ research: [Card] }` |
//! | `POST /api/research` | [`New`] → [`View`] |
//! | `GET /api/research/of?app=&key=` | → `{ research: [Card] }`, what a document belongs to |
//! | `GET /api/research/{pid}` | → [`View`] |
//! | `PUT /api/research/{pid}` | `{ question?, keywords? }` → [`View`] |
//! | `POST /api/research/{pid}/adopt` | `{ question?, keywords? }` → [`View`] (a project he already has) |
//! | `POST /api/research/{pid}/links` | `{ app, key, title, stage, url }` → [`View`] |
//! | `DELETE /api/research/{pid}/links?app=&key=` | → [`View`] |
//! | `POST /api/research/{pid}/topics` | `{ topics: [Topic] }` (merged) → [`View`] |
//! | `PUT /api/research/{pid}/topics` | `{ term, state }`, his own word → [`View`] |
//! | `DELETE /api/research/{pid}/topics?term=` | → [`View`] |
//! | `PUT /api/research/{pid}/papers` | `{ id, pick }` → [`View`] |
//! | `PUT /api/research/{pid}/stages` | `{ stage, done?, due? }`, his own word → [`View`] |
//!
//! An error is `{ error }` in one line he can read.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use chrono::{Local, NaiveDate};
use serde::Deserialize;
use serde_json::json;

use crate::Error;
use crate::research::{Known, Link, New, Pick, Research, Stage, Topic, View, data_dir};

/// An error as every app answers it.
pub struct Fail(pub StatusCode, pub String);

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}
impl From<Error> for Fail {
    fn from(e: Error) -> Fail {
        let code = match &e {
            Error::NotFound(_) => StatusCode::NOT_FOUND,
            Error::Invalid(_) => StatusCode::BAD_REQUEST,
            Error::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Fail(code, e.to_string())
    }
}
type Answer<T> = Result<Json<T>, Fail>;

/// Which data folder the routes work on.
#[derive(Clone)]
pub struct At(Arc<Place>);

enum Place {
    Home(lore_home::Home),
    Dir(PathBuf),
    None,
}

impl At {
    /// The author's own data ([`data_dir`], looked up when a route is called).
    pub fn home(home: &lore_home::Home) -> At {
        At(Arc::new(Place::Home(home.clone())))
    }
    /// The data folder at `dir` (tests, or an app that was given one).
    pub fn dir(dir: impl Into<PathBuf>) -> At {
        At(Arc::new(Place::Dir(dir.into())))
    }
    /// No data: every route answers 503 (isolated tests that do not need research).
    pub fn none() -> At {
        At(Arc::new(Place::None))
    }
    /// The research files; 503 when this machine has no L-Chron data.
    pub fn open(&self) -> Result<Research, Fail> {
        let dir = match self.0.as_ref() {
            Place::Home(h) => data_dir(h),
            Place::Dir(d) => Some(d.clone()),
            Place::None => None,
        };
        match dir {
            Some(d) => Ok(Research::at(&d)?),
            None => Err(Fail(StatusCode::SERVICE_UNAVAILABLE, "找不到 L-Chron 的資料夾".into())),
        }
    }
}

pub fn router<S: Clone + Send + Sync + 'static>(at: At) -> Router<S> {
    Router::new()
        .route("/api/research", get(list).post(create))
        .route("/api/research/of", get(of))
        .route("/api/research/{pid}", get(view).put(describe))
        .route("/api/research/{pid}/adopt", post(adopt))
        .route("/api/research/{pid}/links", post(link).delete(unlink))
        .route("/api/research/{pid}/topics", post(put_topics).put(set_topic).delete(drop_topic))
        .route("/api/research/{pid}/papers", put(set_paper))
        .route("/api/research/{pid}/stages", put(close))
        .layer(Extension(at))
}

#[derive(Deserialize)]
struct Doc {
    app: String,
    key: String,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct About {
    question: Option<String>,
    keywords: Option<Vec<String>>,
}
#[derive(Deserialize)]
struct NewLink {
    app: String,
    key: String,
    title: String,
    stage: Stage,
    url: String,
}
#[derive(Deserialize)]
struct Topics {
    topics: Vec<Topic>,
}
#[derive(Deserialize)]
struct Says {
    term: String,
    state: Known,
}
#[derive(Deserialize)]
struct Term {
    term: String,
}
#[derive(Deserialize)]
struct Close {
    stage: Stage,
    done: Option<bool>,
    due: Option<NaiveDate>,
}
#[derive(Deserialize)]
struct Choice {
    id: String,
    pick: Pick,
}

async fn list(Extension(at): Extension<At>) -> Answer<serde_json::Value> {
    Ok(Json(json!({ "research": at.open()?.list()? })))
}
async fn create(Extension(at): Extension<At>, Json(new): Json<New>) -> Answer<View> {
    let r = at.open()?;
    let p = r.create(&new, Local::now().date_naive())?;
    Ok(Json(r.view(&p.id)?))
}
async fn of(Extension(at): Extension<At>, Query(d): Query<Doc>) -> Answer<serde_json::Value> {
    let r = at.open()?;
    let ids = r.of(&d.app, &d.key)?;
    let cards: Vec<_> = r.list()?.into_iter().filter(|c| ids.contains(&c.id)).collect();
    Ok(Json(json!({ "research": cards })))
}
async fn view(Extension(at): Extension<At>, Path(pid): Path<String>) -> Answer<View> {
    Ok(Json(at.open()?.view(&pid)?))
}
async fn describe(Extension(at): Extension<At>, Path(pid): Path<String>, Json(b): Json<About>) -> Answer<View> {
    let r = at.open()?;
    r.describe(&pid, b.question.as_deref(), b.keywords.as_deref())?;
    Ok(Json(r.view(&pid)?))
}
async fn adopt(Extension(at): Extension<At>, Path(pid): Path<String>, Json(b): Json<About>) -> Answer<View> {
    let r = at.open()?;
    r.adopt(&pid, b.question.as_deref().unwrap_or(""), b.keywords.as_deref().unwrap_or(&[]), Local::now().date_naive())?;
    Ok(Json(r.view(&pid)?))
}
async fn link(Extension(at): Extension<At>, Path(pid): Path<String>, Json(l): Json<NewLink>) -> Answer<View> {
    let r = at.open()?;
    r.link(&pid, Link { app: l.app, key: l.key, title: l.title, stage: l.stage, url: l.url, added: Local::now().date_naive() })?;
    Ok(Json(r.view(&pid)?))
}
async fn unlink(Extension(at): Extension<At>, Path(pid): Path<String>, Query(d): Query<Doc>) -> Answer<View> {
    let r = at.open()?;
    r.unlink(&pid, &d.app, &d.key)?;
    Ok(Json(r.view(&pid)?))
}
async fn put_topics(Extension(at): Extension<At>, Path(pid): Path<String>, Json(b): Json<Topics>) -> Answer<View> {
    let r = at.open()?;
    r.put_topics(&pid, &b.topics)?;
    Ok(Json(r.view(&pid)?))
}
async fn set_topic(Extension(at): Extension<At>, Path(pid): Path<String>, Json(b): Json<Says>) -> Answer<View> {
    let r = at.open()?;
    r.set_topic(&pid, &b.term, b.state)?;
    Ok(Json(r.view(&pid)?))
}
async fn drop_topic(Extension(at): Extension<At>, Path(pid): Path<String>, Query(t): Query<Term>) -> Answer<View> {
    let r = at.open()?;
    r.drop_topic(&pid, &t.term)?;
    Ok(Json(r.view(&pid)?))
}
async fn set_paper(Extension(at): Extension<At>, Path(pid): Path<String>, Json(c): Json<Choice>) -> Answer<View> {
    let r = at.open()?;
    r.set_paper(&pid, &c.id, Some(c.pick), None)?;
    Ok(Json(r.view(&pid)?))
}

async fn close(Extension(at): Extension<At>, Path(pid): Path<String>, Json(c): Json<Close>) -> Answer<View> {
    let r = at.open()?;
    if let Some(done) = c.done {
        r.close(&pid, c.stage, done, Local::now().date_naive())?;
    }
    if let Some(due) = c.due {
        r.set_dates(&pid, &[(c.stage, due)])?;
    }
    Ok(Json(r.view(&pid)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use serde_json::Value;
    use tower::ServiceExt;

    async fn call(app: &Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let st = res.status();
        (st, serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn one_research_through_every_shared_route() {
        let d = tempfile::tempdir().unwrap();
        let app: Router = router(At::dir(d.path()));
        let (st, v) = call(&app, "POST", "/api/research", json!({ "name": "街樹降溫", "question": "降溫多少？", "keywords": ["street tree"] })).await;
        assert_eq!((st, v["stages"].as_array().map(Vec::len)), (StatusCode::OK, Some(7)), "{v}");
        let id = v["id"].as_str().unwrap().to_string();
        let at = format!("/api/research/{id}");
        let (_, l) = call(&app, "GET", "/api/research", Value::Null).await;
        assert_eq!(l["research"][0]["id"], id);
        let doc = json!({ "app": "pc", "key": "/t/main.tex", "title": "初稿", "stage": "paper", "url": "lore-pc://open?path=/t/main.tex" });
        let (_, v) = call(&app, "POST", &format!("{at}/links"), doc).await;
        assert_eq!(v["stages"][5]["links"][0]["title"], "初稿");
        let (_, l) = call(&app, "GET", "/api/research/of?app=pc&key=%2Ft%2Fmain.tex", Value::Null).await;
        assert_eq!(l["research"][0]["name"], "街樹降溫");
        let (_, v) = call(&app, "DELETE", &format!("{at}/links?app=pc&key=%2Ft%2Fmain.tex"), Value::Null).await;
        assert_eq!(v["stages"][5]["links"], json!([]));
        let (_, v) = call(&app, "POST", &format!("{at}/topics"), json!({ "topics": [{ "term": "Albedo", "zh": "反照率" }] })).await;
        assert_eq!((&v["topics"][0]["state"], &v["topics"][0]["by_author"]), (&json!("unknown"), &json!(false)));
        let (_, v) = call(&app, "PUT", &format!("{at}/topics"), json!({ "term": "albedo", "state": "known" })).await;
        assert_eq!((&v["topics"][0]["state"], &v["topics"][0]["by_author"]), (&json!("known"), &json!(true)));
        let (_, v) = call(&app, "DELETE", &format!("{at}/topics?term=Albedo"), Value::Null).await;
        assert_eq!(v["topics"], json!([]));
        let (_, v) = call(&app, "PUT", &at, json!({ "keywords": ["shade", "Shade"] })).await;
        assert_eq!((&v["keywords"], &v["question"]), (&json!(["shade"]), &json!("降溫多少？")));
        let (_, v) = call(&app, "PUT", &format!("{at}/stages"), json!({ "stage": "deck", "done": true, "due": "2099-05-01" })).await;
        assert_eq!(v["stages"][6]["due"], "2099-05-01");
        assert_eq!((&v["stages"][6]["pct"], &v["stages"][6]["doing"]), (&json!(100.0), &json!("做簡報")));
        let (st, e) = call(&app, "PUT", &format!("{at}/papers"), json!({ "id": "doi:x", "pick": "picked" })).await;
        assert_eq!((st, e["error"].is_string()), (StatusCode::NOT_FOUND, true));
    }

    #[tokio::test]
    async fn no_data_folder_and_a_bad_id_say_so() {
        let app: Router = router(At::none());
        assert_eq!(call(&app, "GET", "/api/research", Value::Null).await.0, StatusCode::SERVICE_UNAVAILABLE);
        let d = tempfile::tempdir().unwrap();
        let app: Router = router(At::dir(d.path()));
        let (st, v) = call(&app, "GET", "/api/research/..%2F..", Value::Null).await;
        assert_eq!((st, v["error"].is_string()), (StatusCode::BAD_REQUEST, true), "{v}");
    }

    #[tokio::test]
    async fn lock_timeout_maps_to_service_unavailable() {
        let fail = Fail::from(Error::Io(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "資料夾正被另一個程式寫入，請稍後再試",
        )));
        assert_eq!(fail.0, StatusCode::SERVICE_UNAVAILABLE);
        let res = fail.into_response();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(body["error"], "資料夾正被另一個程式寫入，請稍後再試");
        let other = Fail::from(Error::Io(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied")));
        assert_eq!(other.0, StatusCode::INTERNAL_SERVER_ERROR);
    }
}
