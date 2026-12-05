//! Errors and small request helpers shared by every route.

use axum::extract::FromRequestParts;
use axum::http::{StatusCode, request::Parts};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// A failed request: status and the body `{"error": "繁體中文訊息"}`.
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
    pub fn not_found(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::NOT_FOUND, msg)
    }
    /// 409: changed meanwhile, or already there.
    pub fn conflict(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::CONFLICT, msg)
    }
    /// 502: another app said no.
    pub fn refused(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::BAD_GATEWAY, msg)
    }
    /// 503: a model or another app cannot be used.
    pub fn unavailable(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, msg)
    }
    pub fn internal(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, msg)
    }
    /// 501: the route is in the table but its package has not landed (W0).
    pub fn todo() -> ApiError {
        ApiError::new(StatusCode::NOT_IMPLEMENTED, "這個功能還沒做好")
    }
}

/// The status a core error answers with.
pub fn status_of(e: &lc_core::Error) -> StatusCode {
    use lc_core::Error as E;
    match e {
        E::NotFound(_) => StatusCode::NOT_FOUND,
        E::Invalid(_) => StatusCode::BAD_REQUEST,
        E::Conflict(_) | E::Format { .. } => StatusCode::CONFLICT,
        E::Refused(_) => StatusCode::BAD_GATEWAY,
        E::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        E::Io(io) if io.kind() == std::io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
        E::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl From<lc_core::Error> for ApiError {
    fn from(e: lc_core::Error) -> ApiError {
        ApiError::new(status_of(&e), e.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, axum::Json(self.body)).into_response()
    }
}

pub type Res<T> = Result<T, ApiError>;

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
