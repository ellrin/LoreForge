//! The wire side of [`super::LPaper`]: L-Paper's address, the requests its routes take and what
//! it answers when it says no. Nothing here knows about meetings; nothing here writes a file.

use super::Base;
use lc_core::{Error, Picture, Result};
use lore_research::{Http, Method, Request, Response};
use serde_json::Value;
use std::sync::Arc;

/// The method of the section save (`PUT /api/papers/{name}/sections/{file}`).
pub(super) const SAVE_METHOD: Method = Method::Put;

/// A figure's file may be this big at most (20 MB); the answer is cut off and refused past it.
pub(super) const MAX_PICTURE: u64 = 20 * 1024 * 1024;

pub(super) struct Wire {
    http: Arc<dyn Http>,
    base: Base,
    /// Starts L-Paper when it is not running ([`super::Opener`]); `None` = never (tests, a trial server).
    pub(super) open: Option<super::Opener>,
}

impl Wire {
    pub(super) fn new(http: Arc<dyn Http>, base: Base) -> Wire {
        Wire { http, base, open: None }
    }

    /// `base` + `path`. When L-Paper is not running it is started in the background (where an
    /// opener was given) and waited for; only when it does not come up is it `Unavailable`, with
    /// what to do.
    async fn url(&self, path: &str) -> Result<String> {
        let tidy = |b: String| Some(b.trim().trim_end_matches('/').to_string()).filter(|b| !b.is_empty());
        let mut base = (self.base)().and_then(tidy);
        if base.is_none()
            && let Some(open) = self.open.clone()
        {
            // the opener waits for the app (seconds): off the async threads
            base = match tokio::task::spawn_blocking(move || open()).await {
                Ok(Ok(b)) => tidy(b),
                Ok(Err(why)) => return Err(Error::Unavailable(format!("L-Paper 開不起來：{why}"))),
                Err(_) => None,
            };
        }
        match base {
            Some(b) => Ok(format!("{b}{path}")),
            None => Err(Error::Unavailable("L-Paper 沒有開著，請先打開 L-Paper。".into())),
        }
    }

    async fn send(&self, req: Request) -> Result<Response> {
        self.http.send(req).await.map_err(|_| no_contact())
    }

    /// A GET whose answer is a file (a figure), handed back whatever its status so that the caller
    /// reads it. A body past `max` bytes is stopped while it is read: `Invalid("這張圖太大")`.
    pub(super) async fn get_file(&self, path: &str, max: u64) -> Result<Response> {
        let req = Request { max_body: Some(max), ..Request::get(self.url(path).await?) };
        match self.http.send(req).await {
            Ok(res) => Ok(res),
            Err(lore_research::Error::TooLarge { .. }) => Err(Error::Invalid("這張圖太大".into())),
            Err(_) => Err(no_contact()),
        }
    }

    /// A GET whose answer is JSON. `doc`: the paper it is about (a 404 says which one is missing).
    pub(super) async fn get(&self, path: &str, doc: Option<&str>) -> Result<Value> {
        let res = self.send(Request::get(self.url(path).await?)).await?;
        json_of(res, doc)
    }

    /// A POST with a JSON body whose answer is JSON.
    pub(super) async fn post(&self, path: &str, body: &Value, doc: Option<&str>) -> Result<Value> {
        let res = self.send(Request::post_json(self.url(path).await?, body)).await?;
        json_of(res, doc)
    }

    /// The section save: the status is handed back as it is (409 is the caller's to read).
    pub(super) async fn save(&self, path: &str, body: &Value) -> Result<Response> {
        let req = Request {
            method: SAVE_METHOD,
            url: self.url(path).await?,
            headers: vec![("content-type".into(), "application/json".into())],
            body: Some(serde_json::to_vec(body).unwrap_or_default()),
            max_body: None,
        };
        self.send(req).await
    }
}

/// L-Paper did not answer at all.
fn no_contact() -> Error {
    Error::Unavailable("連不上 L-Paper，請確認它還開著。".into())
}

/// The answer to a figure's GET as a picture. 404 is a figure that is not there; 400 a name
/// L-Paper does not take; 415 a PDF or EPS it has no tool to turn into a picture; anything else
/// as [`failed`] says it. `file` is the name that was asked for.
pub(super) fn picture_of(res: Response, file: &str) -> Result<Picture> {
    match res.status {
        200..=299 => {}
        404 => return Err(Error::NotFound(format!("圖 {file}"))),
        400 => return Err(Error::Invalid(format!("圖的路徑不對：{file}"))),
        415 => return Err(Error::Invalid(format!("L-Paper 轉不出這張圖，請把 {file} 另存成 PNG。"))),
        _ => return Err(failed(&res, None)),
    }
    let Some(mime) = media_type(&res) else { return Err(unreadable()) };
    if res.body.is_empty() {
        return Err(unreadable());
    }
    Ok(Picture { mime, bytes: res.body })
}

/// What the picture is: the `content-type` L-Paper gave (without its parameters), or, when it
/// gave none that names a picture, what the first bytes say.
fn media_type(res: &Response) -> Option<String> {
    let said = res.header("content-type").map(|t| t.split(';').next().unwrap_or_default().trim().to_ascii_lowercase());
    said.filter(|t| t.starts_with("image/") || t == "application/pdf").or_else(|| sniff(&res.body).map(str::to_string))
}

/// The media type of a file by its first bytes: the kinds a figure can be.
fn sniff(b: &[u8]) -> Option<&'static str> {
    match b {
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        [b'%', b'P', b'D', b'F', b'-', ..] => Some("application/pdf"),
        _ => None,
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
