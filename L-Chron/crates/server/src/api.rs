//! Errors, id extractors and small helpers shared by every route.

use axum::extract::FromRequestParts;
use axum::http::{StatusCode, request::Parts};
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use serde_json::{Value, json};
use std::collections::HashMap;

/// A failed request: status and the body `{"error": "繁體中文訊息"}` (+ `issues` for 422).
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub body: Value,
}

impl ApiError {
    fn new(status: StatusCode, msg: impl Into<String>) -> ApiError {
        ApiError { status, body: json!({ "error": msg.into() }) }
    }
    /// 400: the parameters are wrong.
    pub fn bad(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::BAD_REQUEST, msg)
    }
    /// 404.
    pub fn not_found(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::NOT_FOUND, msg)
    }
    /// 409: changed outside, or the write lock is taken.
    pub fn conflict(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::CONFLICT, msg)
    }
    /// 422: the content did not validate; `issues` say why.
    pub fn unprocessable(msg: impl Into<String>, issues: Vec<String>) -> ApiError {
        ApiError { status: StatusCode::UNPROCESSABLE_ENTITY, body: json!({ "error": msg.into(), "issues": issues }) }
    }
    /// 503: the model or another app cannot be used.
    pub fn unavailable(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, msg)
    }
    pub fn internal(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, msg)
    }
}

/// The status a core error answers with (docs/l-chron-api.md 通則).
pub fn status_of(e: &lore_chron::Error) -> StatusCode {
    use lore_chron::Error as E;
    match e {
        E::NotFound(_) => StatusCode::NOT_FOUND,
        E::Invalid(_) => StatusCode::BAD_REQUEST,
        // a file somebody edited outside the app no longer parses
        E::Format { .. } => StatusCode::CONFLICT,
        E::Io(io) if io.kind() == std::io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
        E::Io(_) | E::Index(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl From<lore_chron::Error> for ApiError {
    fn from(e: lore_chron::Error) -> ApiError {
        ApiError::new(status_of(&e), e.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, axum::Json(self.body)).into_response()
    }
}

pub type Res<T> = Result<T, ApiError>;

/// A model that cannot run is 503.
pub fn model_failed(msg: String) -> ApiError {
    ApiError::unavailable(msg)
}

/// A model answer that does not parse is a content problem (422).
pub fn answer_unusable(e: lore_chron::Error) -> ApiError {
    ApiError::unprocessable(format!("模型的回答不能用：{e}"), vec![e.to_string()])
}

/// The ids of the path (`pid`, `sid`, `eid`, `lid`, `mid`, `id`), each checked as a file name
/// before anything touches the disk.
pub struct P(pub HashMap<String, String>);

impl P {
    pub fn pid(&self) -> &str {
        self.get("pid")
    }
    pub fn get(&self, k: &str) -> &str {
        self.0.get(k).map(String::as_str).unwrap_or("")
    }
}

impl<S: Send + Sync> FromRequestParts<S> for P {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<P, ApiError> {
        let axum::extract::Path(m) = axum::extract::Path::<HashMap<String, String>>::from_request_parts(parts, state).await.map_err(|e| ApiError::bad(e.to_string()))?;
        for (k, v) in &m {
            if !lore_chron::ids::valid(v) {
                return Err(ApiError::bad(format!("編號不對（{k}）：{v}")));
            }
        }
        Ok(P(m))
    }
}

/// JSON body that reports a bad body as 400 in our error format.
pub struct Body<T>(pub T);

impl<T: serde::de::DeserializeOwned, S: Send + Sync> axum::extract::FromRequest<S> for Body<T> {
    type Rejection = ApiError;
    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Body<T>, ApiError> {
        let bytes = axum::body::Bytes::from_request(req, state).await.map_err(|e| ApiError::bad(e.to_string()))?;
        serde_json::from_slice(&bytes).map(Body).map_err(|e| ApiError::bad(format!("內容格式不對：{e}")))
    }
}

/// Query string that reports a bad one as 400 in our error format.
pub struct Q<T>(pub T);

impl<T: serde::de::DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Q<T> {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Q<T>, ApiError> {
        let uri: axum::http::Uri = format!("/?{}", parts.uri.query().unwrap_or("")).parse().map_err(|_| ApiError::bad("網址參數不對"))?;
        axum::extract::Query::<T>::try_from_uri(&uri).map(|q| Q(q.0)).map_err(|e| ApiError::bad(format!("網址參數不對：{e}")))
    }
}

/// Today on this machine.
pub fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

/// A plain folder name (feed folders): no separators, no `..`, not empty.
pub fn plain_name(s: &str) -> bool {
    !s.trim().is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', '\0']) && s.chars().count() <= 80
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_mapping_status_codes() {
        use lore_chron::Error as E;
        assert_eq!(status_of(&E::NotFound("p_x".into())), StatusCode::NOT_FOUND);
        assert_eq!(status_of(&E::Invalid("x".into())), StatusCode::BAD_REQUEST);
        assert_eq!(status_of(&E::Format { file: "a.toml".into(), message: "m".into() }), StatusCode::CONFLICT);
        assert_eq!(status_of(&E::Index("x".into())), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(status_of(&E::Io(std::io::Error::new(std::io::ErrorKind::NotFound, "x"))), StatusCode::NOT_FOUND);
        assert_eq!(status_of(&E::Io(std::io::Error::other("x"))), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(ApiError::unavailable("x").status, StatusCode::SERVICE_UNAVAILABLE);
        let e = ApiError::unprocessable("驗證沒過", vec!["a".into()]);
        assert_eq!(e.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(e.body["issues"][0], "a");
        assert_eq!(ApiError::from(E::NotFound("找不到".into())).body["error"], "找不到：找不到");
        assert_eq!(ApiError::conflict("鎖").status, StatusCode::CONFLICT);
    }

    #[test]
    fn plain_names_reject_paths() {
        assert!(plain_name("新聞"));
        assert!(!plain_name("../x") && !plain_name("a/b") && !plain_name("..") && !plain_name(" "));
    }
}
