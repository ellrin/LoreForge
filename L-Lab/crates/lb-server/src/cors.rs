//! Which pages may call this server: its own, the other Lore apps on this Mac, the desktop shells
//! and L-Deck's widgets. A request from any other page is refused, so that a website cannot even
//! send a command it will not get to read.

use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

fn allowed(origin: &str) -> bool {
    let local = ["http://127.0.0.1:", "http://localhost:"].iter().any(|p| origin.strip_prefix(p).is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())));
    local || origin.starts_with("deck://") || ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"].contains(&origin)
}

pub async fn origins(req: Request, next: Next) -> Response {
    let Some(origin) = req.headers().get(header::ORIGIN).cloned() else {
        return next.run(req).await;
    };
    if !origin.to_str().is_ok_and(allowed) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let preflight = req.method() == Method::OPTIONS && req.headers().contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    let mut res = if preflight { StatusCode::NO_CONTENT.into_response() } else { next.run(req).await };
    let h = res.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    h.append(header::VARY, HeaderValue::from_static("origin"));
    if preflight {
        h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, PUT, DELETE"));
        h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("content-type"));
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_that_may_call() {
        for ok in ["deck://app", "http://127.0.0.1:7880", "http://localhost:7920", "tauri://localhost", "https://tauri.localhost"] {
            assert!(allowed(ok), "{ok}");
        }
        for bad in ["null", "file://", "https://example.com", "http://127.0.0.1.example.com", "http://127.0.0.1:80.example.com", "http://localhost:"] {
            assert!(!allowed(bad), "{bad}");
        }
    }
}
