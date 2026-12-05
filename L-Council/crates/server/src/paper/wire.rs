//! The wire side of [`super::LPaper`]: L-Paper's address, the requests its routes take and what
//! it answers when it says no. Nothing here knows about meetings; nothing here writes a file.

use super::Base;
use lc_core::{Error, Result};
use lore_research::{Http, Method, Request, Response};
use serde_json::Value;
use std::sync::Arc;

/// The method of the section save (`PUT /api/papers/{name}/sections/{file}`).
///
/// GAP: `lore_research::Method` has only `Get` and `Post`, so a PUT cannot be sent today. L-Paper
/// answers a POST on that route with 405, and 405 is shown as a refusal: nothing is written. When
/// `Method::Put` exists (and `ReqwestHttp::send` sends it), this is the one line to change.
pub(super) const SAVE_METHOD: Method = Method::Post;

pub(super) struct Wire {
    http: Arc<dyn Http>,
    base: Base,
}

impl Wire {
    pub(super) fn new(http: Arc<dyn Http>, base: Base) -> Wire {
        Wire { http, base }
    }

    /// `base` + `path`; L-Paper not running is `Unavailable` with what to do.
    fn url(&self, path: &str) -> Result<String> {
        let base = (self.base)().map(|b| b.trim().trim_end_matches('/').to_string()).filter(|b| !b.is_empty());
        match base {
            Some(b) => Ok(format!("{b}{path}")),
            None => Err(Error::Unavailable("L-Paper 沒有開著，請先打開 L-Paper。".into())),
        }
    }

    async fn send(&self, req: Request) -> Result<Response> {
        self.http.send(req).await.map_err(|_| Error::Unavailable("連不上 L-Paper，請確認它還開著。".into()))
    }

    /// A GET whose answer is JSON. `doc`: the paper it is about (a 404 says which one is missing).
    pub(super) async fn get(&self, path: &str, doc: Option<&str>) -> Result<Value> {
        let res = self.send(Request::get(self.url(path)?)).await?;
        json_of(res, doc)
    }

    /// A POST with a JSON body whose answer is JSON.
    pub(super) async fn post(&self, path: &str, body: &Value, doc: Option<&str>) -> Result<Value> {
        let res = self.send(Request::post_json(self.url(path)?, body)).await?;
        json_of(res, doc)
    }

    /// The section save: the status is handed back as it is (409 is the caller's to read).
    pub(super) async fn save(&self, path: &str, body: &Value) -> Result<Response> {
        let req = Request {
            method: SAVE_METHOD,
            url: self.url(path)?,
            headers: vec![("content-type".into(), "application/json".into())],
            body: Some(serde_json::to_vec(body).unwrap_or_default()),
            max_body: None,
        };
        self.send(req).await
    }
}

/// A 2xx answer as JSON; anything else is the error L-Paper's own message makes.
pub(super) fn json_of(res: Response, doc: Option<&str>) -> Result<Value> {
    if !(200..300).contains(&res.status) {
        return Err(failed(&res, doc));
    }
    serde_json::from_slice(&res.body).map_err(|_| unreadable())
}

/// What an answer that is not 2xx means. 404 names the paper; 502 is L-Paper's model not
/// answering; everything else is L-Paper saying no, in its own words.
pub(super) fn failed(res: &Response, doc: Option<&str>) -> Error {
    match (res.status, doc) {
        (404, Some(doc)) => Error::NotFound(format!("論文 {doc}")),
        (502, _) => Error::Unavailable(message(res)),
        _ => refused(res),
    }
}

/// L-Paper said no: its own words, after one fixed line saying who said it.
pub(super) fn refused(res: &Response) -> Error {
    Error::Refused(format!("L-Paper 拒絕：{}", message(res)))
}

/// An answer that is not what this version of L-Paper is known to send.
pub(super) fn unreadable() -> Error {
    Error::Unavailable("看不懂 L-Paper 的回應，請把 L-Paper 更新到同一版。".into())
}

/// L-Paper's own words for a failure, never empty: the `error` of a JSON body (潤飾), else the
/// plain text body (its other routes), else the status.
pub(super) fn message(res: &Response) -> String {
    let text = res.text();
    let said = match serde_json::from_str::<Value>(&text) {
        Ok(v) => v.get("error").or_else(|| v.get("message")).and_then(|m| m.as_str()).unwrap_or("").to_string(),
        Err(_) => text,
    };
    let said = said.trim();
    if said.is_empty() {
        return format!("L-Paper 回應 {}", res.status);
    }
    said.chars().take(300).collect()
}

/// A name or a file as one URL path segment: everything but letters, digits and `-_.~` is `%XX`
/// (so `/` and spaces are encoded too).
pub(super) fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_one_path_segment() {
        assert_eq!(enc("street-trees_1.v2~"), "street-trees_1.v2~");
        assert_eq!(enc("a b/c"), "a%20b%2Fc");
        assert_eq!(enc("論文"), "%E8%AB%96%E6%96%87");
    }

    #[test]
    fn a_failure_is_never_an_empty_message() {
        let r = |status, body: &str| Response::status(status, body.as_bytes().to_vec());
        assert_eq!(message(&r(400, "invalid section file\n")), "invalid section file");
        assert_eq!(message(&r(400, r#"{"error":"說說要怎麼改"}"#)), "說說要怎麼改");
        assert_eq!(message(&r(405, "")), "L-Paper 回應 405");
        assert_eq!(message(&r(500, "{}")), "L-Paper 回應 500");
        assert!(matches!(failed(&r(404, "paper not found"), Some("a")), Error::NotFound(m) if m == "論文 a"));
        assert!(matches!(failed(&r(502, r#"{"error":"模型沒有回答"}"#), None), Error::Unavailable(m) if m == "模型沒有回答"));
        assert!(matches!(failed(&r(400, "x"), None), Error::Refused(m) if m == "L-Paper 拒絕：x"));
    }
}
