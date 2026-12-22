//! Only this machine may name an app: a website can point its own domain at 127.0.0.1 (DNS rebinding)
//! and then talks to the app as if it were the app's page. Its requests carry that domain as `Host`.

use axum::Router;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};

fn this_machine(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    ["127.0.0.1", "localhost", "[::1]", "tauri.localhost"].iter().any(|h| name.eq_ignore_ascii_case(h))
}

async fn check(req: Request, next: Next) -> Response {
    // no Host at all is not a browser
    let named = req.headers().get(header::HOST).map(|h| h.to_str().unwrap_or("").to_owned()).or_else(|| req.uri().authority().map(|a| a.to_string()));
    match named {
        Some(h) if !this_machine(&h) => StatusCode::MISDIRECTED_REQUEST.into_response(),
        _ => next.run(req).await,
    }
}

/// The app with every route behind that check. Call it last, where the server starts.
pub fn this_machine_only(app: Router) -> Router {
    app.layer(from_fn(check))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::post;
    use tower::ServiceExt;

    #[tokio::test]
    async fn a_website_that_points_its_domain_here_is_refused() {
        let app = this_machine_only(Router::new().route("/x", post(|| async { "ok" })).fallback(|| async { "page" }));
        let ask = async |host: Option<&str>, path: &str| {
            let mut b = Request::builder().method("POST").uri(path);
            if let Some(h) = host {
                b = b.header(header::HOST, h);
            }
            app.clone().oneshot(b.body(Body::empty()).unwrap()).await.unwrap().status()
        };
        for ok in [None, Some("127.0.0.1:7700"), Some("localhost:7700"), Some("LOCALHOST"), Some("[::1]:7700"), Some("tauri.localhost")] {
            assert_eq!(ask(ok, "/x").await, StatusCode::OK, "{ok:?}");
        }
        for bad in ["evil.example:7700", "127.0.0.1.evil.example", "localhost.evil.example:7700", "evil.example:127.0.0.1", ""] {
            assert_eq!(ask(Some(bad), "/x").await, StatusCode::MISDIRECTED_REQUEST, "{bad}");
            assert_eq!(ask(Some(bad), "/other").await, StatusCode::MISDIRECTED_REQUEST, "{bad}");
        }
    }
}
